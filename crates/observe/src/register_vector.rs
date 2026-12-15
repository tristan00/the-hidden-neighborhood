//! Vector sources registered as a whole (BLD5, LOT19, EVL-084): each source's claims of a kind are
//! drawn on a grid as a mask (inside their outlines, or along their lines and outlines) and shifted by
//! the offset that best correlates the mask with a reference: a raster expression (the lidar's
//! heights: footprints onto the roofs they outline) or another kind's claims (parcel lines off the
//! footprints' insides). The shift is measured from the data alone, applied to every claim of that
//! source and kind before fusion, and recorded in the ledger with the correlations either side.
//! Settings in defs/registration.toml [[vectors]].

use crate::register::{Corr, Expr, RegDef};
use anyhow::Result;
use geo::MultiPolygon;
use map::claims::{Claim, Geom};
use map::gx::{SegIndex, P};
use map::ledger::Ledger;
use map::raster::Raster;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VectorPair {
    /// the claim kind moved, source by source
    pub kind: String,
    /// "inside" (1 inside an outline) or "edge" (1 within `edge_m` of a line or outline)
    pub moving: String,
    /// a raster's name, or "claims:<kind>" (every source's claims of that kind)
    pub reference: String,
    /// read from a raster (register.rs read), or "inside", "outside", "edge" of the claims
    pub reference_expr: String,
    /// a source is moved only when it has at least this many claims of the kind
    pub min_claims: usize,
    pub edge_m: f64,
}

/// a grid of cells `step` apart, centred on the place, `n` cells either side
#[derive(Clone, Copy)]
struct Grid {
    n: i64,
    step: f64,
}

impl Grid {
    fn p(&self, i: i64, j: i64) -> P {
        P { x: i as f64 * self.step, y: j as f64 * self.step }
    }
    fn side(&self) -> usize {
        (2 * self.n + 1) as usize
    }
}

/// the claims' mask on the grid: "inside" their outlines, "outside" them, or along their "edge"s
fn mask(claims: &[&Claim], how: &str, g: &Grid, edge_m: f64) -> Vec<f64> {
    let mut m = vec![0.0; g.side() * g.side()];
    match how {
        "inside" | "outside" => {
            for c in claims {
                let Geom::Area(mp) = &c.geom else { continue };
                fill(&mut m, mp, g);
            }
            if how == "outside" {
                m.iter_mut().for_each(|v| *v = 1.0 - *v);
            }
        }
        _ => {
            let mut idx = SegIndex::new();
            for c in claims {
                match &c.geom {
                    Geom::Line(l) => idx.add_line(l, 0),
                    Geom::Area(mp) => mp.0.iter().for_each(|poly| idx.add_line(&poly.exterior().0, 0)),
                    Geom::Point(_) => {}
                }
            }
            let side = g.side();
            m.par_chunks_mut(side).enumerate().for_each(|(row_i, row)| {
                let j = row_i as i64 - g.n;
                for (col_i, dst) in row.iter_mut().enumerate() {
                    let i = col_i as i64 - g.n;
                    if idx.near(g.p(i, j), edge_m).is_some() {
                        *dst = 1.0;
                    }
                }
            });
        }
    }
    m
}

/// set the cells inside an outline to 1
fn fill(m: &mut [f64], mp: &MultiPolygon, g: &Grid) {
    let side = g.side();
    let x0 = (-g.n as f64 - 0.5) * g.step;
    map::scan::scan_mp(mp, x0, x0, g.step, side, side, |i, j| {
        m[j * side + i] = 1.0;
    });
}

fn translate(c: &mut Claim, s: P) {
    let mv = |q: &mut P| {
        q.x += s.x;
        q.y += s.y;
    };
    match &mut c.geom {
        Geom::Point(q) => mv(q),
        Geom::Line(l) => l.iter_mut().for_each(mv),
        Geom::Area(mp) => {
            use geo::MapCoordsInPlace;
            mp.map_coords_in_place(|q| P { x: q.x + s.x, y: q.y + s.y });
        }
    }
}

/// shift each source's claims of each listed kind onto its reference
pub fn run(facts: &mut [Claim], rasters: &[Raster], half: f64, ledger: &mut Ledger) -> Result<()> {
    let d: RegDef = map::defs::load("registration")?;
    let k = (d.max_shift_m / d.step_m).round() as i64;
    let inner = Grid { n: (half / d.step_m).floor() as i64, step: d.step_m };
    let outer = Grid { n: inner.n + k, step: d.step_m };
    for pair in &d.vectors {
        // the reference on the inner grid: finite (i, j, value) samples
        let ref_pts: Vec<(i64, i64, f64)> = match pair.reference.strip_prefix("claims:") {
            Some(kind) => {
                let refs: Vec<&Claim> = facts.iter().filter(|c| c.kind == kind).collect();
                if refs.is_empty() {
                    continue;
                }
                let raw = mask(&refs, &pair.reference_expr, &inner, pair.edge_m);
                let side = inner.side();
                (-inner.n..=inner.n)
                    .flat_map(|j| {
                        let base = (j + inner.n) as usize * side;
                        let raw = &raw;
                        (-inner.n..=inner.n).map(move |i| (i, j, raw[base + (i + inner.n) as usize]))
                    })
                    .collect()
            }
            None => {
                let Some(r) = rasters.iter().find(|r| r.source == pair.reference) else { continue };
                match Expr::resolve(r, &pair.reference_expr) {
                    Some(e) => {
                        let side = inner.side();
                        e.eval_grid(r, inner.n, inner.step)
                            .into_iter()
                            .enumerate()
                            .filter_map(|(idx, v)| v.map(|v| ((idx % side) as i64 - inner.n, (idx / side) as i64 - inner.n, v)))
                            .collect()
                    }
                    None => vec![],
                }
            }
        };
        let stride = ((d.coarse_sample_m / d.step_m).round() as i64).max(1);
        let ref_coarse: Vec<(i64, i64, f64)> = ref_pts.iter().copied().filter(|(i, j, _)| i.rem_euclid(stride) == 0 && j.rem_euclid(stride) == 0).collect();
        let outer_side = outer.side();
        let mut by_source: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, c) in facts.iter().enumerate().filter(|(_, c)| c.kind == pair.kind) {
            by_source.entry(c.source.clone()).or_default().push(i);
        }
        for (source, ids) in by_source.into_iter().filter(|(_, ids)| ids.len() >= pair.min_claims) {
            let claims: Vec<&Claim> = ids.iter().map(|&i| &facts[i]).collect();
            let mv = mask(&claims, &pair.moving, &outer, pair.edge_m);
            let score = |sx: i64, sy: i64, coarse: bool| {
                let mut c = Corr::default();
                let pts = if coarse && stride > 1 { &ref_coarse } else { &ref_pts };
                for &(i, j, rv) in pts {
                    // the mask shifted by s reads its unshifted value at p - s
                    let mi = (i - sx + outer.n) as usize;
                    let mj = (j - sy + outer.n) as usize;
                    c.push(mv[mj * outer_side + mi], rv);
                }
                c.finish()
            };
            let search = |cands: Vec<(i64, i64)>, coarse: bool| {
                cands
                    .par_iter()
                    .map(|&(sx, sy)| (score(sx, sy, coarse), sx, sy))
                    .collect::<Vec<_>>()
                    .into_iter()
                    .fold((f64::NEG_INFINITY, 0i64, 0i64), |b, c| {
                        if c.0 > b.0 + f64::EPSILON || (c.0 == b.0 && (c.1.abs() + c.2.abs()) < (b.1.abs() + b.2.abs())) {
                            c
                        } else {
                            b
                        }
                    })
            };
            let coarse = search((-k..=k).flat_map(|sy| (-k..=k).map(move |sx| (sx, sy))).collect(), true);
            let r = d.refine_steps;
            let best = search((-r..=r).flat_map(|dy| (-r..=r).map(move |dx| (coarse.1 + dx, coarse.2 + dy))).filter(|(x, y)| x.abs() <= k && y.abs() <= k).collect(), false);
            let c0 = score(0, 0, false);
            let apply = best.0 - c0 >= d.min_gain;
            let shift = if apply { P { x: best.1 as f64 * d.step_m, y: best.2 as f64 * d.step_m } } else { P { x: 0.0, y: 0.0 } };
            if apply {
                for &i in &ids {
                    translate(&mut facts[i], shift);
                }
            }
            let key = format!("registration.{}.{}", pair.kind, source);
            ledger.param(&format!("{key}.shift_m"), serde_json::json!([shift.x, shift.y]), apply, ids.len());
            ledger.param(&format!("{key}.correlation"), serde_json::json!({"reference": pair.reference, "unshifted": c0, "best": best.0}), true, ids.len());
        }
    }
    Ok(())
}
