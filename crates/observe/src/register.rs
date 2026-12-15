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

/// a compiled raster expression (band indices resolved once)
pub(crate) enum Expr {
    Ndvi(usize, usize),
    Luma(usize, usize, usize),
    Band(usize),
    Edge(Box<Expr>, f64),
}

impl Expr {
    pub(crate) fn resolve(r: &Raster, expr: &str) -> Option<Expr> {
        if let Some(base) = expr.strip_suffix(":edge") {
            return Some(Expr::Edge(Box::new(Self::resolve(r, base)?), r.pixel_m()));
        }
        match expr {
            "ndvi" => Some(Expr::Ndvi(r.band("nir")?, r.band("red")?)),
            "luma" => Some(Expr::Luma(r.band("red")?, r.band("green")?, r.band("blue")?)),
            name => Some(Expr::Band(r.band(name)?)),
        }
    }

    #[inline]
    pub(crate) fn eval(&self, r: &Raster, p: P) -> Option<f64> {
        match self {
            Expr::Edge(base, h) => {
                let h = *h;
                let gx = (base.eval(r, P { x: p.x + h, y: p.y })? - base.eval(r, P { x: p.x - h, y: p.y })?) / (2.0 * h);
                let gy = (base.eval(r, P { x: p.x, y: p.y + h })? - base.eval(r, P { x: p.x, y: p.y - h })?) / (2.0 * h);
                Some((gx * gx + gy * gy).sqrt())
            }
            Expr::Ndvi(ni, ri) => {
                let (n, red) = (r.at(*ni, p)? as f64, r.at(*ri, p)? as f64);
                (n + red > 0.0).then(|| (n - red) / (n + red))
            }
            Expr::Luma(ri, gi, bi) => Some((r.at(*ri, p)? as f64 + r.at(*gi, p)? as f64 + r.at(*bi, p)? as f64) / 3.0),
            Expr::Band(i) => r.at(*i, p).map(|v| v as f64),
        }
    }
}

/// single-pass zero-allocation Pearson correlation shifted by the first sample for numerical stability
#[derive(Default)]
pub(crate) struct Corr {
    n: usize,
    a0: f64,
    b0: f64,
    sa: f64,
    sb: f64,
    saa: f64,
    sbb: f64,
    sab: f64,
}

impl Corr {
    #[inline]
    pub(crate) fn push(&mut self, a: f64, b: f64) {
        if self.n == 0 {
            self.a0 = a;
            self.b0 = b;
            self.n = 1;
            return;
        }
        let x = a - self.a0;
        let y = b - self.b0;
        self.n += 1;
        self.sa += x;
        self.sb += y;
        self.saa += x * x;
        self.sbb += y * y;
        self.sab += x * y;
    }

    pub(crate) fn finish(self) -> f64 {
        if self.n < 2 {
            return 0.0;
        }
        let n = self.n as f64;
        let saa = self.saa - self.sa * self.sa / n;
        let sbb = self.sbb - self.sb * self.sb / n;
        if saa <= 0.0 || sbb <= 0.0 {
            0.0
        } else {
            let sab = self.sab - self.sa * self.sb / n;
            sab / (saa * sbb).sqrt()
        }
    }
}

pub fn run(rasters: &mut [Raster], half: f64, ledger: &mut Ledger) -> Result<()> {
    use rayon::prelude::*;
    let d: RegDef = defs::load("registration")?;
    for pair in &d.pairs {
        let (Some(mi), Some(ri)) = (rasters.iter().position(|r| r.source == pair.moving), rasters.iter().position(|r| r.source == pair.reference)) else { continue };
        let k = (d.max_shift_m / d.step_m).round() as i64;
        let n = (half / d.step_m).floor() as i64;
        // reference on the grid inside the square, moving on the grid extended by the largest shift
        let reff = &rasters[ri];
        let mov = &rasters[mi];
        let step = d.step_m;
        let side = (2 * (n + k) + 1) as usize;
        let mov_ex = Expr::resolve(mov, &pair.moving_expr);
        let ref_ex = Expr::resolve(reff, &pair.reference_expr);
        let mv: Vec<f64> = (-(n + k)..=(n + k))
            .into_par_iter()
            .flat_map_iter(|j| {
                let y = j as f64 * step;
                let mov_ex = &mov_ex;
                (-(n + k)..=(n + k)).map(move |i| {
                    mov_ex.as_ref().and_then(|e| e.eval(mov, P { x: i as f64 * step, y })).unwrap_or(f64::NAN)
                })
            })
            .collect();
        let rv: Vec<(i64, i64, f64)> = (-n..=n)
            .into_par_iter()
            .flat_map_iter(|j| {
                let y = j as f64 * step;
                let ref_ex = &ref_ex;
                (-n..=n).filter_map(move |i| {
                    ref_ex.as_ref().and_then(|e| e.eval(reff, P { x: i as f64 * step, y })).map(|v| (i, j, v))
                })
            })
            .collect();
        let at = |i: i64, j: i64| mv[((j + n + k) as usize) * side + (i + n + k) as usize];
        let stride = ((d.coarse_sample_m / d.step_m).round() as i64).max(1);
        let rv_coarse: Vec<(i64, i64, f64)> = rv.iter().copied().filter(|(i, j, _)| i.rem_euclid(stride) == 0 && j.rem_euclid(stride) == 0).collect();
        let score = |sx: i64, sy: i64, stride: i64| {
            let mut c = Corr::default();
            for &(i, j, v) in if stride > 1 { &rv_coarse } else { &rv } {
                // the moving raster shifted by s reads its value at p - s
                let m = at(i - sx, j - sy);
                if !m.is_nan() {
                    c.push(m, v);
                }
            }
            c.finish()
        };
        let search = |cands: Vec<(i64, i64)>, stride: i64| {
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
