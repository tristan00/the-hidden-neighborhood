use crate::register::{Corr, Expr, RegDef};
use anyhow::Result;
use geo::{BoundingRect, MultiPolygon};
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
    pub kind: String,
    pub moving: String,
    pub reference: String,
    pub reference_expr: String,
    pub min_claims: usize,
    pub edge_m: f64,
}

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

fn claim_boxes(claims: &[&Claim], pad: f64) -> Vec<[f64; 4]> {
    claims
        .iter()
        .filter_map(|c| match &c.geom {
            Geom::Point(p) => Some([p.x - pad, p.y - pad, p.x + pad, p.y + pad]),
            Geom::Line(l) => geo::LineString::new(l.clone()).bounding_rect().map(|r| [r.min().x - pad, r.min().y - pad, r.max().x + pad, r.max().y + pad]),
            Geom::Area(mp) => mp.bounding_rect().map(|r| [r.min().x - pad, r.min().y - pad, r.max().x + pad, r.max().y + pad]),
        })
        .collect()
}

fn near_boxes(boxes: &[[f64; 4]], p: P) -> bool {
    boxes.iter().any(|b| p.x >= b[0] && p.x <= b[2] && p.y >= b[1] && p.y <= b[3])
}

pub fn run(facts: &mut [Claim], rasters: &[Raster], half: f64, ledger: &mut Ledger) -> Result<()> {
    let d: RegDef = map::defs::load("registration")?;
    let k = (d.max_shift_m / d.step_m).round() as i64;
    let inner = Grid { n: (half / d.step_m).floor() as i64, step: d.step_m };
    let outer = Grid { n: inner.n + k, step: d.step_m };
    for pair in &d.vectors {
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
        let outer_side = outer.side();
        let mut by_source: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (i, c) in facts.iter().enumerate().filter(|(_, c)| c.kind == pair.kind) {
            by_source.entry(c.source.clone()).or_default().push(i);
        }
        for (source, ids) in by_source.into_iter().filter(|(_, ids)| ids.len() >= pair.min_claims) {
            let claims: Vec<&Claim> = ids.iter().map(|&i| &facts[i]).collect();
            let boxes = claim_boxes(&claims, d.max_shift_m + pair.edge_m);
            let local_ref: Vec<(i64, i64, f64)> = ref_pts.iter().copied().filter(|&(i, j, _)| near_boxes(&boxes, inner.p(i, j))).collect();
            let local_coarse: Vec<(i64, i64, f64)> = local_ref.iter().copied().filter(|(i, j, _)| i.rem_euclid(stride) == 0 && j.rem_euclid(stride) == 0).collect();
            let mv = mask(&claims, &pair.moving, &outer, pair.edge_m);
            let score = |sx: i64, sy: i64, coarse: bool| {
                let mut c = Corr::default();
                let pts = if coarse && stride > 1 { &local_coarse } else { &local_ref };
                for &(i, j, rv) in pts {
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
            let apply = best.0 >= d.min_corr && best.0 - c0 >= d.min_gain;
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
    use map::gx;

    #[test]
    fn claim_boxes_filters_to_local_neighbourhood() {
        let poly = gx::mp(gx::rect_poly(10.0, 20.0, 20.0, 30.0));
        let c = Claim { source: "osm".into(), unit: "osm".into(), fid: "1".into(), kind: "building".into(), geom: Geom::Area(poly), attrs: Default::default(), priority: 50, attrs_only: false };
        let boxes = claim_boxes(&[&c], 10.0);
        assert!(near_boxes(&boxes, P { x: 15.0, y: 25.0 }));
        assert!(near_boxes(&boxes, P { x: 0.0, y: 10.0 }));
        assert!(!near_boxes(&boxes, P { x: -50.0, y: -50.0 }));
    }
}
