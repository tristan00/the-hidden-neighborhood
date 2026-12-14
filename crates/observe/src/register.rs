//! Registration: rasters made from satellite imagery can sit metres off the ground. Each listed
//! raster is shifted onto a reference raster by the offset that best correlates the two, measured
//! from the two rasters alone (never from map objects or held-out data).

use map::defs;
use map::gx::P;
use map::ledger::Ledger;
use map::raster::Raster;
use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    moving: String,
    /// expression read from the moving raster: a band name, or "luma"
    moving_expr: String,
    reference: String,
    /// "ndvi" (nir, red), "luma" (red, green, blue) or a band name
    reference_expr: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RegDef {
    pairs: Vec<Pair>,
    /// vector sources registered onto a raster or another kind's claims (register_vector.rs)
    pub(crate) vectors: Vec<crate::register_vector::VectorPair>,
    pub(crate) max_shift_m: f64,
    pub(crate) step_m: f64,
    /// a shift is applied only when it raises the correlation by at least this much
    pub(crate) min_gain: f64,
    /// the coarse search scores shifts on samples this far apart, then refines around the best
    pub(crate) coarse_sample_m: f64,
    /// refinement looks this many steps around the coarse best
    pub(crate) refine_steps: i64,
}

/// an expression read from a raster at p: "ndvi", "luma", a band name, or any of those with
/// ":edge", the size of its gradient over one pixel (edges: roof outlines in a height raster, kerbs
/// and walls in an image) (SRC17)
pub(crate) fn read(r: &Raster, expr: &str, p: P) -> Option<f64> {
    if let Some(base) = expr.strip_suffix(":edge") {
        let h = r.pixel_m();
        let at = |dx: f64, dy: f64| read(r, base, P { x: p.x + dx, y: p.y + dy });
        let gx = (at(h, 0.0)? - at(-h, 0.0)?) / (2.0 * h);
        let gy = (at(0.0, h)? - at(0.0, -h)?) / (2.0 * h);
        return Some((gx * gx + gy * gy).sqrt());
    }
    let b = |n: &str| r.band(n).and_then(|i| r.at(i, p)).map(|v| v as f64);
    match expr {
        "ndvi" => {
            let (n, red) = (b("nir")?, b("red")?);
            (n + red > 0.0).then(|| (n - red) / (n + red))
        }
        "luma" => Some((b("red")? + b("green")? + b("blue")?) / 3.0),
        name => b(name),
    }
}

pub(crate) fn corr(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for i in 0..a.len() {
        let (x, y) = (a[i] - ma, b[i] - mb);
        sab += x * y;
        saa += x * x;
        sbb += y * y;
    }
    if saa <= 0.0 || sbb <= 0.0 {
        0.0
    } else {
        sab / (saa * sbb).sqrt()
    }
}

pub fn run(rasters: &mut [Raster], half: f64, ledger: &mut Ledger) -> Result<()> {
    let d: RegDef = defs::load("registration")?;
    for pair in &d.pairs {
        let (Some(mi), Some(ri)) = (rasters.iter().position(|r| r.source == pair.moving), rasters.iter().position(|r| r.source == pair.reference)) else { continue };
        let k = (d.max_shift_m / d.step_m).round() as i64;
        let n = (half / d.step_m).floor() as i64;
        // reference on the grid inside the square, moving on the grid extended by the largest shift
        let reff = &rasters[ri];
        let mov = &rasters[mi];
        let gp = |i: i64, j: i64| P { x: i as f64 * d.step_m, y: j as f64 * d.step_m };
        let side = (2 * (n + k) + 1) as usize;
        let mv: Vec<Option<f64>> = (-(n + k)..=(n + k)).flat_map(|j| (-(n + k)..=(n + k)).map(move |i| (i, j))).map(|(i, j)| read(mov, &pair.moving_expr, gp(i, j))).collect();
        let rv: Vec<(i64, i64, f64)> = (-n..=n).flat_map(|j| (-n..=n).map(move |i| (i, j))).filter_map(|(i, j)| read(reff, &pair.reference_expr, gp(i, j)).map(|v| (i, j, v))).collect();
        let at = |i: i64, j: i64| mv[((j + n + k) as usize) * side + (i + n + k) as usize];
        let stride = ((d.coarse_sample_m / d.step_m).round() as i64).max(1);
        let rv_coarse: Vec<(i64, i64, f64)> = rv.iter().copied().filter(|(i, j, _)| i.rem_euclid(stride) == 0 && j.rem_euclid(stride) == 0).collect();
        let score = |sx: i64, sy: i64, stride: i64| {
            let (mut a, mut b) = (vec![], vec![]);
            for &(i, j, v) in if stride > 1 { &rv_coarse } else { &rv } {
                // the moving raster shifted by s reads its value at p - s
                if let Some(m) = at(i - sx, j - sy) {
                    a.push(m);
                    b.push(v);
                }
            }
            corr(&a, &b)
        };
        let search = |cands: Vec<(i64, i64)>, stride: i64| {
            use rayon::prelude::*;
            let scored: Vec<(f64, i64, i64)> = cands.par_iter().map(|&(sx, sy)| (score(sx, sy, stride), sx, sy)).collect();
            // best correlation; ties go to the smaller shift, then the first in order
            scored.into_iter().fold((f64::NEG_INFINITY, 0i64, 0i64), |b, c| if c.0 > b.0 + f64::EPSILON || (c.0 == b.0 && (c.1.abs() + c.2.abs()) < (b.1.abs() + b.2.abs())) { c } else { b })
        };
        let coarse = search((-k..=k).flat_map(|sy| (-k..=k).map(move |sx| (sx, sy))).collect(), stride);
        let r = d.refine_steps;
        let best = search((-r..=r).flat_map(|dy| (-r..=r).map(move |dx| (coarse.1 + dx, coarse.2 + dy))).filter(|(x, y)| x.abs() <= k && y.abs() <= k).collect(), 1);
        let c0 = score(0, 0, 1);
        let apply = best.0 - c0 >= d.min_gain;
        let shift = if apply { P { x: best.1 as f64 * d.step_m, y: best.2 as f64 * d.step_m } } else { P { x: 0.0, y: 0.0 } };
        let m = rasters.get_mut(mi).context("moving raster")?;
        m.shift = shift;
        ledger.param(&format!("registration.{}.shift_m", pair.moving), serde_json::json!([shift.x, shift.y]), apply, rv.len());
        ledger.param(&format!("registration.{}.correlation", pair.moving), serde_json::json!({"unshifted": c0, "best": best.0}), true, rv.len());
    }
    Ok(())
}
