//! A place's rasters and claims written the way the trainer reads them (tools/trainlib/dump.py):
//! every raster resampled onto one north-up grid of n x n cells of `px` metres over the square, and
//! every claim with its geometry in local metres. `mapmaker dump` writes training sites with it, and
//! the `trained` adapter writes the place a trained model runs on, so a model sees in a build exactly
//! what it learnt from.
//!
//!   <raster>.f32 the raster's bands, each n*n float32 little-endian, row 0 north, NaN outside it
//!   rasters.json [{name, bands, file, pixel_m}]
//!   claims.json  [{source, unit, fid, kind, priority, attrs, geom: {type, coords}}]

use anyhow::Result;
use map::claims::{Claim, Geom};
use map::gx::P;
use map::raster::Raster;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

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

/// writes the rasters and claims into `out`; returns the count of rasters written
pub fn write(out: &Path, rasters: &[Raster], claims: &[&Claim], half: f64, px: f64, n: usize) -> Result<usize> {
    let mut listed = vec![];
    for r in rasters {
        let v = resample(r, half, px, n);
        let file = format!("{}.f32", r.source);
        let mut w = std::io::BufWriter::new(std::fs::File::create(out.join(&file))?);
        for x in v {
            w.write_all(&x.to_le_bytes())?;
        }
        listed.push(json!({"name": r.source, "bands": r.bands, "file": file, "pixel_m": r.pixel_m()}));
    }
    let cs: Vec<Value> = claims.iter().map(|c| claim(c)).collect();
    std::fs::write(out.join("rasters.json"), serde_json::to_vec_pretty(&listed)?)?;
    std::fs::write(out.join("claims.json"), serde_json::to_vec(&cs)?)?;
    Ok(listed.len())
}
