//! Vector sources registered as a whole (BLD5, LOT19, EVL-084): each source's claims of a kind are
//! drawn on a grid as a mask (inside their outlines, or along their lines and outlines) and shifted by
//! the offset that best correlates the mask with a reference: a raster expression (the lidar's
//! heights: footprints onto the roofs they outline) or another kind's claims (parcel lines off the
//! footprints' insides). The shift is measured from the data alone, applied to every claim of that
//! source and kind before fusion, and recorded in the ledger with the correlations either side.
//! Settings in defs/registration.toml [[vectors]].

use crate::register::{corr, read, RegDef};
use anyhow::Result;
use geo::{BoundingRect, Contains, MultiPolygon};
use map::claims::{Claim, Geom};
use map::gx::{SegIndex, P};
use map::ledger::Ledger;
use map::raster::Raster;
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
    fn idx(&self, i: i64, j: i64) -> Option<usize> {
        (i.abs() <= self.n && j.abs() <= self.n).then(|| ((j + self.n) as usize) * self.side() + (i + self.n) as usize)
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
            for j in -g.n..=g.n {
                for i in -g.n..=g.n {
                    if idx.near(g.p(i, j), edge_m).is_some() {
                        m[g.idx(i, j).expect("on the grid")] = 1.0;
                    }
                }
            }
        }
    }
    m
}

/// set the cells inside an outline to 1
fn fill(m: &mut [f64], mp: &MultiPolygon, g: &Grid) {
    let Some(b) = mp.bounding_rect() else { return };
    let cell = |v: f64| (v / g.step).round() as i64;
    for j in cell(b.min().y).max(-g.n)..=cell(b.max().y).min(g.n) {
        for i in cell(b.min().x).max(-g.n)..=cell(b.max().x).min(g.n) {
            if mp.contains(&geo::Point(g.p(i, j))) {
                m[g.idx(i, j).expect("clamped to the grid")] = 1.0;
            }
        }
    }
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
        // the reference on the inner grid
        let reference: Vec<Option<f64>> = match pair.reference.strip_prefix("claims:") {
            Some(kind) => {
                let refs: Vec<&Claim> = facts.iter().filter(|c| c.kind == kind).collect();
                if refs.is_empty() {
                    continue;
                }
                mask(&refs, &pair.reference_expr, &inner, pair.edge_m).into_iter().map(Some).collect()
            }
            None => {
                let Some(r) = rasters.iter().find(|r| r.source == pair.reference) else { continue };
                (-inner.n..=inner.n).flat_map(|j| (-inner.n..=inner.n).map(move |i| (i, j))).map(|(i, j)| read(r, &pair.reference_expr, inner.p(i, j))).collect()
            }
        };
        let mut by_source: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, c) in facts.iter().enumerate().filter(|(_, c)| c.kind == pair.kind) {
            by_source.entry(c.source.clone()).or_default().push(i);
        }
        for (source, ids) in by_source.into_iter().filter(|(_, ids)| ids.len() >= pair.min_claims) {
            let claims: Vec<&Claim> = ids.iter().map(|&i| &facts[i]).collect();
            let mv = mask(&claims, &pair.moving, &outer, pair.edge_m);
            let score = |sx: i64, sy: i64| {
                let (mut a, mut b) = (vec![], vec![]);
                for j in -inner.n..=inner.n {
                    for i in -inner.n..=inner.n {
                        let Some(rv) = reference[inner.idx(i, j).expect("inner")] else { continue };
                        // the mask shifted by s reads its unshifted value at p - s
                        if let Some(m) = outer.idx(i - sx, j - sy) {
                            a.push(mv[m]);
                            b.push(rv);
                        }
                    }
                }
                corr(&a, &b)
            };
            use rayon::prelude::*;
            let cands: Vec<(i64, i64)> = (-k..=k).flat_map(|sy| (-k..=k).map(move |sx| (sx, sy))).collect();
            let best = cands.par_iter().map(|&(sx, sy)| (score(sx, sy), sx, sy)).collect::<Vec<_>>().into_iter().fold((f64::NEG_INFINITY, 0i64, 0i64), |b, c| {
                if c.0 > b.0 + f64::EPSILON || (c.0 == b.0 && c.1.abs() + c.2.abs() < b.1.abs() + b.2.abs()) {
                    c
                } else {
                    b
                }
            });
            let c0 = score(0, 0);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shifted_square_is_found() {
        let g = Grid { n: 20, step: 1.0 };
        let sq = |x: f64| geo::MultiPolygon::new(vec![geo::Polygon::new(geo::LineString::from(vec![(x, -5.0), (x + 10.0, -5.0), (x + 10.0, 5.0), (x, 5.0), (x, -5.0)]), vec![])]);
        let c = |mp| Claim { source: "s".into(), unit: String::new(), fid: String::new(), kind: "building".into(), geom: Geom::Area(mp), attrs: Default::default(), priority: 0, attrs_only: false };
        let (truth, off) = (c(sq(-5.0)), c(sq(-2.0)));
        let (a, b) = (mask(&[&truth], "inside", &g, 1.0), mask(&[&off], "inside", &g, 1.0));
        // b shifted by -3 m in x lies on a
        let at = |m: &[f64], i: i64, j: i64| g.idx(i, j).map_or(0.0, |x| m[x]);
        let score = |s: i64| {
            let pts: Vec<(i64, i64)> = (-15..=15).flat_map(|j| (-15..=15).map(move |i| (i, j))).collect();
            let x: Vec<f64> = pts.iter().map(|&(i, j)| at(&b, i - s, j)).collect();
            let y: Vec<f64> = pts.iter().map(|&(i, j)| at(&a, i, j)).collect();
            corr(&x, &y)
        };
        let best = (-5..=5).max_by(|p, q| score(*p).total_cmp(&score(*q))).unwrap();
        assert_eq!(best, -3);
    }
}
