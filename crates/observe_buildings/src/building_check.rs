//! Footprints the evidence contradicts.
//!
//! The current imagery: a footprint whose ground the newest imagery shows as open (paved,
//! vegetation, bare) and almost never as roof is a stale record (a demolished building, or one never
//! built) and is left out; each one is logged. Footprints under tree crowns are kept: a crown hides
//! a roof, it does not contradict it. An aerial photo shows a roof shifted away from its footprint by
//! relief displacement (the roof leans out from the photo's centre by height x tan(off-nadir angle)),
//! so before judging, the footprint is moved by up to that much in every direction and judged where
//! it finds the most roof. Where a height raster (lidar) covers the place, a footprint it shows
//! standing is kept whatever the cover says: a height is measured, a roof colour is classified.
//!
//! The mapped roads: a footprint traced by a model from imagery (machine-learning footprints) that
//! several points of a mapped road run through is a ghost (a road's paving or a row of parked cars
//! traced as a roof) and is left out; roads in tunnels or under cover pass beneath buildings.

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
    /// contradicted: roof share below this ...
    max_roof: f64,
    /// ... and open share above this
    min_open: f64,
    /// footprints with fewer cover cells than this are not judged
    min_cells: usize,
    #[serde(default)]
    height: Option<Height>,
    lean: Lean,
    ghost: Ghost,
}

/// a footprint stands when this share of it is at least `min` high in the raster
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Height {
    raster: String,
    band: String,
    min: f64,
    share: f64,
    /// sample spacing over the footprint (m)
    sample: f64,
}

/// relief displacement allowed for
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lean {
    /// the largest angle (degrees) off the vertical at which the orthophoto sees a roof
    max_off_nadir: f64,
    /// shifts tried this far apart (m)
    step: f64,
}

/// machine-learning footprints crossed by mapped roads
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ghost {
    /// the sources whose footprints a model traced
    sources: String,
    /// the road lines, sampled every `step` m; a footprint holding at least `min_points` of them goes
    road_kind: String,
    step: f64,
    min_points: usize,
    /// roads with any of these attributes set to yes run beneath buildings
    under: Vec<String>,
}

/// shifts to try: a square grid of the cover's cell over the disc of radius `cap`, nearest first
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
    // share of the footprint the height raster shows standing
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
            // the roof may lean off the footprint in the photo: judge where it finds the most roof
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

/// machine-learning footprints a mapped road runs through are left out
fn ghosts(w: &mut World, g: &Ghost) {
    let roads: Vec<Vec<P>> = w
        .facts
        .get(&g.road_kind)
        .iter()
        .filter(|c| !g.under.iter().any(|k| c.s(k).is_some_and(|v| !v.eq_ignore_ascii_case("no"))))
        .filter_map(|c| c.line().cloned())
        .collect();
    // road samples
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

#[cfg(test)]
mod tests {
    #[test]
    fn shifts_cover_the_disc_nearest_first() {
        let s = super::shifts(1.0, 0.25);
        assert_eq!((s[0].x, s[0].y), (0.0, 0.0));
        assert!(s.iter().all(|p| map::gx::len(*p) <= 1.0));
        assert!(s.windows(2).all(|w| map::gx::len(w[0]) <= map::gx::len(w[1])));
        // a 9x9 grid of 0.25 m steps inside the unit disc
        assert_eq!(s.len(), 49);
    }
}
