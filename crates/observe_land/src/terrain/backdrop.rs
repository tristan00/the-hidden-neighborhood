//! The land beyond the map square, from real data, at reduced detail, out to where the sources
//! were fetched (the square plus the build's margin): the ground on a coarse grid from the terrain's
//! raster (relative to the map's datum), building footprints with their stated or lidar-measured
//! heights (else the place's median, marked inferred), canopy as one tree per block where the canopy
//! is a tree tall (at the block's highest cell, as wide as the canopy in it), and roads at their
//! stated width, else the median width of the map's streets of their class, else of all. Beyond it,
//! out to the horizon, the ground in rings from a coarse wide elevation raster (`horizon`).

use map::gx::{self, P};
use map::land::{Backdrop, FarBuilding, FarRoad, FarTree, Horizon};
use map::schema::Terrain;
use observe::world::World;
use super::elevation::{bilinear, boxed, fill};
use anyhow::Result;
use geo::{Area, BooleanOps, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// terrain rasters, finest first (as the terrain concept's), and the backdrop's node spacing (m)
    terrain: Vec<(String, String)>,
    cell: f64,
    /// the lidar raster and its band of height over the ground (buildings' heights)
    lidar: String,
    height_band: String,
    /// stated building height attribute (m)
    height_attr: String,
    /// canopy raster, block side (m) and the height (m) a tree reaches
    canopy: String,
    tree_block: f64,
    tree_min: f64,
    /// road claims and their stated width attribute
    road: String,
    width_attr: String,
    /// the wide coarse elevation raster and band, its rings' count and the farthest (m), and the
    /// bearings per ring
    horizon: (String, String),
    rings: usize,
    far: f64,
    bins: usize,
}

/// the ground on rings from the backdrop's corner out to `far`, spaced evenly in the log of the
/// distance (a ring's spacing grows with its distance, as its detail shrinks in a view from the map)
fn horizon(w: &mut World, d: &Def, reach: f64, datum: f64) -> Option<Horizon> {
    let Some((r, bi)) = w.raster(&d.horizon.0).and_then(|r| Some((r, r.band(&d.horizon.1)?))) else {
        w.ledger.gap("horizon", "no wide elevation raster here");
        return None;
    };
    let near = reach * std::f64::consts::SQRT_2;
    let rings: Vec<f64> = (0..d.rings).map(|k| near * (d.far / near).powf(k as f64 / (d.rings - 1).max(1) as f64)).map(|v| v.round()).collect();
    let mut h = Horizon { rings, bins: d.bins, z: vec![0.0; d.rings * d.bins], filled: vec![] };
    let at: Vec<P> = (0..h.z.len()).map(|k| h.node(k / d.bins, k % d.bins)).map(|[x, y, _]| P { x, y }).collect();
    h.z = at.into_iter().map(|p| bilinear(r, bi, p).map_or(f32::NAN, |v| (v - datum) as f32)).collect();
    if !h.z.iter().any(|v| v.is_finite()) {
        w.ledger.gap("horizon", "the wide elevation raster misses the rings");
        return None;
    }
    h.filled = fill(&mut h.z, d.bins, d.rings);
    w.ledger.observe("horizon ring nodes", h.z.len() - h.filled.len());
    w.ledger.infer("horizon ring nodes beyond the raster, filled from their neighbours", h.filled.len());
    Some(h)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("backdrop")?;
    let b: observe::build::BuildDef = map::defs::load("build")?;
    let reach = w.half + b.margin;
    let mut back = Backdrop { reach, ..Default::default() };
    // ground: the first terrain raster present, over the backdrop square
    let datum = w.map.terrain.as_ref().map(|t| t.datum);
    if let (Some(datum), Some((r, bi))) = (datum, d.terrain.iter().find_map(|(rs, band)| w.raster(rs).and_then(|r| Some((r, r.band(band)?))))) {
        let n = (2.0 * reach / d.cell).round() as usize + 1;
        let smooth = r.pixel_m() > d.cell;
        let mut z: Vec<f32> = (0..n * n)
            .map(|k| {
                let p = P { x: -reach + (k % n) as f64 * d.cell, y: -reach + (k / n) as f64 * d.cell };
                let v = if smooth { bilinear(r, bi, p) } else { boxed(r, bi, p, d.cell) };
                v.map_or(f32::NAN, |v| (v - datum) as f32)
            })
            .collect();
        if z.iter().any(|v| v.is_finite()) {
            let filled = fill(&mut z, n, n);
            w.ledger.infer("backdrop terrain nodes beyond the raster, filled from their neighbours", filled.len());
            back.terrain = Some(Terrain { cell: d.cell, x0: -reach, y0: -reach, nx: n, ny: n, datum, z, filled });
        }
    } else {
        w.ledger.gap("backdrop terrain", "no terrain raster here");
    }
    let outside = |m: &geo::MultiPolygon| m.difference(&w.bounds).unsigned_area() > 0.5 * m.unsigned_area();
    let ring = gx::mp(gx::rect_poly(-reach, -reach, reach, reach));
    // buildings beyond the square
    let lidar = w.raster(&d.lidar).and_then(|r| Some((r, r.band(&d.height_band)?)));
    let mut map_h: Vec<f64> = w.map.buildings.iter().map(|b| b.ridge).filter(|h| *h > 0.0).collect();
    let place_h = crate::plants::median(&mut map_h).unwrap_or(0.0);
    let (mut stated, mut measured, mut guessed) = (0, 0, 0);
    for c in w.facts.get("building") {
        let Some(a) = c.area() else { continue };
        if !a.intersects(&ring) || !outside(a) {
            continue;
        }
        let a = gx::inter(a, &ring);
        let lid = lidar.and_then(|(r, hb)| {
            let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(&a).iter().map(|ring| ring.iter().map(|q| r.px(P { x: q[0], y: q[1] })).collect()).collect();
            let mut v = vec![];
            map::scan::scan_fill(&rings, r.w as i64, r.h as i64, |x, y| v.push(r.get(hb, x as usize, y as usize) as f64));
            crate::plants::median(&mut v).filter(|h| *h > 0.0)
        });
        let (height, inferred) = match (c.f(&d.height_attr), lid) {
            (Some(h), _) => {
                stated += 1;
                (h, false)
            }
            (None, Some(h)) => {
                measured += 1;
                (h, false)
            }
            _ => {
                guessed += 1;
                (place_h, true)
            }
        };
        back.buildings.push(FarBuilding { rings: gx::rings_of(&a), height: gx::round_pt(P { x: height, y: 0.0 })[0], inferred });
    }
    w.ledger.observe("backdrop buildings with a stated height", stated);
    w.ledger.observe("backdrop buildings with a lidar height", measured);
    w.ledger.infer("backdrop buildings given the place's median height", guessed);
    // canopy beyond the square, one tree per block
    if let Some(r) = w.raster(&d.canopy) {
        let hb = r.band("height").unwrap_or(0);
        let k = (2.0 * reach / d.tree_block).ceil() as usize;
        let px = r.pixel_m();
        let per = (d.tree_block / px).ceil() as usize;
        for j in 0..k {
            for i in 0..k {
                let (x0, y0) = (-reach + i as f64 * d.tree_block, -reach + j as f64 * d.tree_block);
                let c = P { x: x0 + d.tree_block / 2.0, y: y0 + d.tree_block / 2.0 };
                if w.in_bounds(c) {
                    continue;
                }
                let (mut top, mut at, mut n) = (0.0, c, 0);
                for bb in 0..per {
                    for aa in 0..per {
                        let p = P { x: x0 + (aa as f64 + 0.5) * px, y: y0 + (bb as f64 + 0.5) * px };
                        let h = r.at(hb, p).unwrap_or(0.0) as f64;
                        if h >= d.tree_min {
                            n += 1;
                            if h > top {
                                (top, at) = (h, p);
                            }
                        }
                    }
                }
                if n > 0 {
                    let crown = 2.0 * (n as f64 * px * px / std::f64::consts::PI).sqrt();
                    back.trees.push(FarTree { p: gx::round_pt(at), height: gx::round_pt(P { x: top, y: 0.0 })[0], crown: gx::round_pt(P { x: crown, y: 0.0 })[0] });
                }
            }
        }
    }
    // roads beyond the square
    let mut by_class: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for s in &w.map.streets {
        by_class.entry(s.class.clone()).or_default().push(s.half[0] + s.half[1]);
    }
    let mut all: Vec<f64> = by_class.values().flatten().copied().collect();
    let all_w = crate::plants::median(&mut all);
    let widths: BTreeMap<String, f64> = by_class.into_iter().filter_map(|(k, mut v)| Some((k, crate::plants::median(&mut v)?))).collect();
    for c in w.facts.get(&d.road) {
        let Some(l) = c.line() else { continue };
        if !l.iter().any(|p| !w.in_bounds(*p) && p.x.abs() <= reach && p.y.abs() <= reach) {
            continue;
        }
        let width = c.f(&d.width_attr).or_else(|| c.s("class").and_then(|k| widths.get(k).copied())).or(all_w);
        if let Some(width) = width {
            back.roads.push(FarRoad { line: gx::line_of(l), width: gx::round_pt(P { x: width, y: 0.0 })[0] });
        }
    }
    w.ledger.observe("backdrop trees (canopy blocks beyond the square)", back.trees.len());
    w.ledger.observe("backdrop roads", back.roads.len());
    if let Some(datum) = datum {
        back.horizon = horizon(w, &d, reach, datum);
    }
    w.map.backdrop = Some(back);
    Ok(())
}
