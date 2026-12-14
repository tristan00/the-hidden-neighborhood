//! mapmaker dump <place args> --px M [--sources a,b,c] [--out DIR] [--progress]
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
use map::claims::Claim;
use map::ledger::Ledger;
use map::proj::Proj;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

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
    // --progress prints each source's outcome and time as `build --progress` does
    let mut ledger = Ledger { progress: args.iter().any(|a| a == "--progress"), ..Default::default() };
    // fetched as a build fetches (its square and margin), so a built place's cache answers
    let bd: observe::build::BuildDef = map::defs::load("build")?;
    let mut f = sources::fetch_all(&mdir, &proj, place.half + bd.margin, &mut ledger)?;
    observe::register::run(&mut f.rasters, place.half + bd.margin, &mut ledger)?;
    let claims: Vec<&Claim> = f.facts.iter().chain(&f.evidence).collect();
    let listed = sources::dump::write(&out, &f.rasters, &claims, half, px, n)?;
    let status = serde_json::to_value(&ledger)?;
    std::fs::write(out.join("place.json"), serde_json::to_vec_pretty(&json!({"lat": place.lat, "lon": place.lon, "half": half, "px": px, "n": n, "manifests": picked, "ledger": status}))?)?;
    let _ = std::fs::remove_dir_all(&mdir);
    eprintln!("dump: {listed} rasters, {} claims, {n}x{n} cells of {px} m -> {}", claims.len(), out.display());
    Ok(())
}
