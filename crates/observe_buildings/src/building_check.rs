use observe::world::{Bld, World};
use map::claims::matches;
use map::gx::{self, P};
use anyhow::Result;
use geo::{BoundingRect, Contains};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    roof: String,
    open: Vec<String>,
    max_roof: f64,
    min_open: f64,
    min_cells: usize,
    #[serde(default)]
    height: Option<Height>,
    lean: Lean,
    ghost: Ghost,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Height {
    raster: String,
    band: String,
    min: f64,
    share: f64,
    sample: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lean {
    max_off_nadir: f64,
    step: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ghost {
    sources: String,
    road_kind: String,
    step: f64,
    min_points: usize,
    under: Vec<String>,
}

fn shifts(cap: f64, cell: f64) -> Vec<P> {
    let n = (cap / cell).floor() as i64;
    let mut v: Vec<P> = (-n..=n).flat_map(|i| (-n..=n).map(move |j| P { x: i as f64 * cell, y: j as f64 * cell })).filter(|p| gx::len(*p) <= cap).collect();
    v.sort_by(|a, b| gx::len(*a).total_cmp(&gx::len(*b)));
    v
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_check")?;
    ghosts(w, &d.ghost);
    let Some(cov) = w.cover.clone() else {
        w.ledger.gap("footprint check against imagery", "no aerial cover here");
        return Ok(());
    };
    let height = d.height.as_ref().and_then(|h| w.raster(&h.raster).and_then(|r| r.band(&h.band).map(|b| (h, r.clone(), b))));
    let standing = |poly: &geo::MultiPolygon| -> Option<f64> {
        let (h, r, b) = height.as_ref()?;
        let bb = poly.bounding_rect()?;
        let (mut n, mut up) = (0usize, 0usize);
        let mut y = bb.min().y + h.sample / 2.0;
        while y < bb.max().y {
            let mut x = bb.min().x + h.sample / 2.0;
            while x < bb.max().x {
                let p = P { x, y };
                if poly.contains(&geo::Point(p)) {
                    if let Some(v) = r.at(*b, p) {
                        n += 1;
                        up += (v as f64 >= h.min) as usize;
                    }
                }
                x += h.sample;
            }
            y += h.sample;
        }
        (n > 0).then(|| up as f64 / n as f64)
    };
    let tan = d.lean.max_off_nadir.to_radians().tan();
    let judge = |poly: &geo::MultiPolygon| -> (f64, f64, usize) {
        let (sh, n) = cov.shares(poly);
        (sh.get(&d.roof).copied().unwrap_or(0.0), d.open.iter().map(|k| sh.get(k).copied().unwrap_or(0.0)).sum(), n)
    };
    let contradicted = |roof: f64, open: f64, n: usize| n >= d.min_cells && roof < d.max_roof && open > d.min_open;
    let mut keep = vec![];
    let (mut dropped, mut upheld, mut leaned) = (0, 0, 0);
    for b in std::mem::take(&mut w.bld) {
        let (roof, open, n) = judge(&b.poly);
        if contradicted(roof, open, n) {
            let top = b.claim.f("height").unwrap_or(b.b.eave - b.b.base).max(0.0);
            let best = shifts(top * tan, d.lean.step)
                .into_iter()
                .skip(1)
                .map(|s| judge(&geo::Translate::translate(&b.poly, s.x, s.y)))
                .max_by(|a, c| a.0.total_cmp(&c.0));
            if let Some((r2, o2, n2)) = best.filter(|(r2, ..)| *r2 > roof) {
                if !contradicted(r2, o2, n2) {
                    leaned += 1;
                    keep.push(b);
                    continue;
                }
            }
            if let (Some(sh), Some((h, _, _))) = (standing(&b.poly), height.as_ref()) {
                if sh >= h.share {
                    upheld += 1;
                    keep.push(b);
                    continue;
                }
            }
            w.ledger.conflicts.push(format!("building {} left out: the imagery shows {:.0}% open ground and {:.0}% roof on its footprint", b.claim.key(), open * 100.0, roof * 100.0));
            dropped += 1;
            continue;
        }
        keep.push(b);
    }
    w.ledger.observe("footprints left out because the current imagery shows open ground", dropped);
    w.ledger.observe("footprints kept because their roof shows in the imagery displaced by its lean (relief displacement)", leaned);
    w.ledger.observe("footprints the cover reads as open ground, kept because the lidar shows them standing", upheld);
    w.bld = keep;
    Ok(())
}

fn ghosts(w: &mut World, g: &Ghost) {
    let roads: Vec<Vec<P>> = w
        .facts
        .get(&g.road_kind)
        .iter()
        .filter(|c| !g.under.iter().any(|k| c.s(k).is_some_and(|v| !v.eq_ignore_ascii_case("no"))))
        .filter_map(|c| c.line().cloned())
        .collect();
    let mut pts: Vec<P> = vec![];
    for l in &roads {
        let n = (gx::length(l) / g.step).floor() as usize;
        pts.extend((0..=n).map(|k| gx::along(l, k as f64 * g.step).0));
    }
    let is_ml = |b: &Bld| matches(Some(&b.claim.source), &g.sources);
    let before = w.bld.len();
    let mut left = vec![];
    w.bld.retain(|b| {
        if !is_ml(b) {
            return true;
        }
        let Some(bb) = b.poly.bounding_rect() else { return true };
        let inside = pts.iter().filter(|p| p.x >= bb.min().x && p.x <= bb.max().x && p.y >= bb.min().y && p.y <= bb.max().y && b.poly.contains(&geo::Point(**p))).count();
        if inside >= g.min_points {
            left.push(b.claim.key());
            return false;
        }
        true
    });
    for k in &left {
        w.ledger.conflicts.push(format!("building {k} left out: a model-traced footprint that a mapped road runs through"));
    }
    w.ledger.observe("model-traced footprints left out because a mapped road runs through them", before - w.bld.len());
}
