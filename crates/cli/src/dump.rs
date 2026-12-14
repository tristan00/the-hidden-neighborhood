//! mapmaker dump <place args> --px M [--sources a,b,c] [--out DIR]
//!
//! What the sources give over a place, written for training (tools/labels.py reads it): every
//! raster resampled onto one north-up grid over the place's square, and every claim with its
//! geometry in the map's local metres. The same manifests, cache and registration as a build, so
//! a model learns from exactly what the build will feed it.
//!
//! --sources: only the manifests whose id starts with, or whose `provides` equals, one of these
//! (with the manifests they take rules from); all manifests when absent.
//!
//! Out (in DIR, default out/train/dump/<place folder>):
//!   place.json   {lat, lon, half, px, n, sources: {id: status}}
//!   <raster>.f32 the raster's bands, each n*n float32 little-endian, row 0 north, NaN outside it
//!   rasters.json [{name, bands, file, pixel_m}]
//!   claims.json  [{source, unit, fid, kind, priority, attrs, geom: {type, coords}}]

use crate::{arg, build::place_of};
use anyhow::{bail, Context, Result};
use map::claims::{Claim, Geom};
use map::gx::P;
use map::ledger::Ledger;
use map::proj::Proj;
use map::raster::Raster;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

/// bilinear value of band `b` at fractional pixel (fx, fy) (pixel centres at +0.5); NaN outside
fn bilinear(r: &Raster, b: usize, fx: f64, fy: f64) -> f32 {
    let (x, y) = (fx - 0.5, fy - 0.5);
    if x < -0.5 || y < -0.5 || x > r.w as f64 - 0.5 || y > r.h as f64 - 0.5 {
        return f32::NAN;
    }
    let (x0, y0) = (x.floor().max(0.0) as usize, y.floor().max(0.0) as usize);
    let (x1, y1) = ((x0 + 1).min(r.w - 1), (y0 + 1).min(r.h - 1));
    let (tx, ty) = ((x - x0 as f64).clamp(0.0, 1.0) as f32, (y - y0 as f64).clamp(0.0, 1.0) as f32);
    let g = |xx, yy| r.get(b, xx, yy);
    let top = g(x0, y0) * (1.0 - tx) + g(x1, y0) * tx;
    let bot = g(x0, y1) * (1.0 - tx) + g(x1, y1) * tx;
    top * (1.0 - ty) + bot * ty
}

/// the raster's bands on the dump grid: n x n cells of `px` metres over [-half, half]
fn resample(r: &Raster, half: f64, px: f64, n: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(r.bands.len() * n * n);
    let at: Vec<(f64, f64)> = (0..n * n)
        .map(|i| {
            let (c, row) = ((i % n) as f64, (i / n) as f64);
            r.px(P { x: -half + (c + 0.5) * px, y: half - (row + 0.5) * px })
        })
        .collect();
    for b in 0..r.bands.len() {
        out.extend(at.iter().map(|&(fx, fy)| bilinear(r, b, fx, fy)));
    }
    out
}

fn coords(l: &[geo::Coord]) -> Value {
    Value::Array(l.iter().map(|c| json!([c.x, c.y])).collect())
}

fn geom(g: &Geom) -> Value {
    match g {
        Geom::Point(p) => json!({"type": "point", "coords": [p.x, p.y]}),
        Geom::Line(l) => json!({"type": "line", "coords": coords(l)}),
        Geom::Area(mp) => {
            let polys: Vec<Value> = mp.0.iter().map(|p| Value::Array(std::iter::once(p.exterior()).chain(p.interiors()).map(|r| coords(&r.0)).collect())).collect();
            json!({"type": "area", "coords": polys})
        }
    }
}

fn claim(c: &Claim) -> Value {
    json!({"source": c.source, "unit": c.unit, "fid": c.fid, "kind": c.kind, "priority": c.priority, "attrs_only": c.attrs_only, "attrs": c.attrs, "geom": geom(&c.geom)})
}

/// the manifests a dump fetches, written to `dir` (the sources crate reads a folder of manifests)
fn select(root: &Path, want: Option<&str>, dir: &Path) -> Result<usize> {
    let src = root.join("sources");
    let all = sources::manifest::load_all(&src)?;
    let keep = |id: &str, provides: Option<&String>| match want {
        None => true,
        Some(w) => w.split(',').map(str::trim).any(|k| id.starts_with(k) || provides.is_some_and(|p| p == k)),
    };
    let mut ids: Vec<String> = all.iter().filter(|m| keep(&m.id, m.provides.as_ref())).map(|m| m.id.clone()).collect();
    let from: Vec<String> = all.iter().filter(|m| ids.contains(&m.id)).filter_map(|m| m.rules_from.clone()).collect();
    ids.extend(from);
    if ids.is_empty() {
        bail!("no manifest matches --sources {}", want.unwrap_or(""));
    }
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let mut n = 0;
    for e in std::fs::read_dir(&src)?.flatten() {
        let p = e.path();
        if p.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p)?).with_context(|| format!("manifest {}", p.display()))?;
        if v["id"].as_str().is_some_and(|id| ids.iter().any(|i| i == id)) {
            std::fs::copy(&p, dir.join(e.file_name()))?;
            n += 1;
        }
    }
    Ok(n)
}

pub fn run(args: &[String], root: &Path) -> Result<()> {
    let px: f64 = arg(args, "--px").context("--px (grid cell, metres) missing")?.parse()?;
    // place_of makes out/<place folder>; a dump goes under out/train/dump unless --out says
    let mut a = args.to_vec();
    let given = arg(args, "--out");
    if given.is_none() {
        a.extend(["--out".into(), root.join("out").join("train").join("dump").join("_place").to_string_lossy().into()]);
    }
    let (place, mut out) = place_of(&a, root)?;
    if given.is_none() {
        let _ = std::fs::remove_dir(&out);
        let id = arg(args, "--site").or_else(|| arg(args, "--place")).unwrap_or_else(|| format!("{:.5}_{:.5}", place.lat, place.lon));
        out = root.join("out").join("train").join("dump").join(id);
    }
    std::fs::create_dir_all(&out)?;
    let n = (2.0 * place.half / px).round() as usize;
    let half = n as f64 * px / 2.0;
    let mdir: PathBuf = out.join("manifests");
    let picked = select(root, arg(args, "--sources").as_deref(), &mdir)?;
    let proj = Proj::new(place.lat, place.lon);
    let mut ledger = Ledger::default();
    // fetched as a build fetches (its square and margin), so a built place's cache answers
    let bd: observe::build::BuildDef = map::defs::load("build")?;
    let mut f = sources::fetch_all(&mdir, &proj, place.half + bd.margin, &mut ledger)?;
    observe::register::run(&mut f.rasters, place.half + bd.margin, &mut ledger)?;
    let mut listed = vec![];
    for r in &f.rasters {
        let v = resample(r, half, px, n);
        let file = format!("{}.f32", r.source);
        let mut w = std::io::BufWriter::new(std::fs::File::create(out.join(&file))?);
        for x in v {
            w.write_all(&x.to_le_bytes())?;
        }
        listed.push(json!({"name": r.source, "bands": r.bands, "file": file, "pixel_m": r.pixel_m()}));
    }
    let claims: Vec<Value> = f.facts.iter().chain(&f.evidence).map(claim).collect();
    std::fs::write(out.join("rasters.json"), serde_json::to_vec_pretty(&listed)?)?;
    std::fs::write(out.join("claims.json"), serde_json::to_vec(&claims)?)?;
    let status = serde_json::to_value(&ledger)?;
    std::fs::write(out.join("place.json"), serde_json::to_vec_pretty(&json!({"lat": place.lat, "lon": place.lon, "half": half, "px": px, "n": n, "manifests": picked, "ledger": status}))?)?;
    let _ = std::fs::remove_dir_all(&mdir);
    eprintln!("dump: {} rasters, {} claims, {n}x{n} cells of {px} m -> {}", listed.len(), claims.len(), out.display());
    Ok(())
}
