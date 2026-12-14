//! Water: mapped water areas and pools, waterways as strips, the sea from the coastline, and water
//! the lidar sees that no source maps. Each is a `water` surface and a body drawn flat at its
//! measured level over the terrain datum (the terrain is never carved).
//!
//! - Levels: the median ground along the shoreline (lidar ground beside water is dry land at the
//!   water's edge); a waterway's level is its bed, the lowest ground near its mapped line.
//! - Waterways: the stated width, else the width measured in the lidar ground across the line every
//!   few metres: the bed is the lowest ground within the kind's own half width of the line (the line
//!   is not moved), each bank where the ground first rises a step over the bed (the step the
//!   surveys' vertical accuracy can tell), searched out to twice the kind's width; with too few
//!   sections that find both banks, the kind's width from the definition, marked inferred.
//!   Culverted and tunnelled stretches are not seen.
//! - Sea: cells right of the nearest coastline segment (OSM draws land on the left), islands too.
//! - Unseen water: an area of cells with no lidar return at all (water swallows the pulses), wider
//!   than scan gaps (an opening) and large enough to hold a level, off footprints, carriageways and
//!   mapped water, that the imagery sees as water over most of it (the aerial cover's water class):
//!   a hole alone is not water (glass roofs, dark roofs and moving cars return no pulses either).
//!   Without a near-infrared image to tell, holes are not drawn and the ledger says so.

use map::claims::matches;
use map::gx::{self, P};
use map::land::Water;
use map::raster::Raster;
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains, Intersects, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AreaRule {
    kind: String,
    #[serde(default)]
    when: BTreeMap<String, String>,
    /// the body's kind (pond, pool, river ...): this attribute's value, else `water`
    #[serde(default)]
    kind_attr: String,
    water: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    kind: String,
    #[serde(default)]
    when: BTreeMap<String, String>,
    /// the attribute naming the body's kind
    kind_attr: String,
    /// the attribute stating the width (m)
    width_attr: String,
    /// the width (m) when none is stated or measured
    width: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    area: Vec<AreaRule>,
    line: Vec<Line>,
    /// the lidar raster and its ground and return-count bands
    lidar: String,
    dtm_band: String,
    density_band: String,
    /// ground this far (m) over the bed is a bank
    rise: f64,
    /// spacing (m) of cross-sections and of shoreline samples
    step: f64,
    /// cross-sections with both banks needed to measure a waterway's width
    min_sections: usize,
    /// coastline claims and the cell (m) the sea is found on
    coast: String,
    coast_cell: f64,
    /// unseen water: opening radius (cells) and the smallest area (m2)
    open_cells: usize,
    min_area: f64,
    /// the aerial cover's water index layer and water class confirming a hole
    imagery_layer: String,
    imagery_class: String,
    surface: String,
}

/// ground (m over the terrain datum) at a point: the lidar ground where present, else the terrain
fn ground(w: &World, lidar: Option<(&Raster, usize)>, p: P) -> Option<f64> {
    let datum = w.map.terrain.as_ref().map(|t| t.datum)?;
    if let Some(v) = lidar.and_then(|(r, b)| r.at(b, p)).filter(|v| v.is_finite()) {
        return Some(v as f64 - datum);
    }
    w.map.terrain.as_ref().map(|t| t.at([p.x, p.y]))
}

/// the median ground along a body's outline; None with no terrain
fn shore(w: &World, lidar: Option<(&Raster, usize)>, m: &MultiPolygon, step: f64) -> Option<f64> {
    let mut v = vec![];
    for poly in &m.0 {
        for ring in std::iter::once(poly.exterior()).chain(poly.interiors()) {
            let l: Vec<P> = ring.0.clone();
            let len = gx::length(&l);
            let k = (len / step).ceil().max(1.0) as usize;
            for i in 0..k {
                if let Some(g) = ground(w, lidar, gx::along(&l, i as f64 * step).0) {
                    v.push(g);
                }
            }
        }
    }
    crate::plants::median(&mut v)
}

/// a waterway's half-widths (left, right) and bed measured in cross-sections; None when too few
/// sections find both banks
fn sections(w: &World, lidar: (&Raster, usize), l: &[P], width: f64, d: &Def) -> Option<(f64, f64, f64)> {
    let px = lidar.0.pixel_m();
    let search = 2.0 * width;
    let near = width / 2.0;
    let len = gx::length(l);
    let k = (len / d.step).floor() as usize;
    let (mut left, mut right, mut beds) = (vec![], vec![], vec![]);
    for i in 0..=k {
        let (p, dir) = gx::along(l, i as f64 * d.step);
        if !w.in_bounds(p) {
            continue;
        }
        let n = gx::perp(gx::norm(dir));
        let m = (search / px).ceil() as i64;
        let g: Vec<(f64, Option<f64>)> = (-m..=m).map(|s| {
            let t = s as f64 * px;
            (t, ground(w, Some(lidar), gx::add(p, gx::mul(n, t))))
        }).collect();
        let Some((tb, bed)) = g.iter().filter(|(t, _)| t.abs() <= near).filter_map(|(t, v)| v.map(|v| (*t, v))).min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        let up = g.iter().filter(|(t, _)| *t > tb).find(|(_, v)| v.is_some_and(|v| v >= bed + d.rise)).map(|x| x.0);
        let down = g.iter().rev().filter(|(t, _)| *t < tb).find(|(_, v)| v.is_some_and(|v| v >= bed + d.rise)).map(|x| x.0);
        if let (Some(a), Some(b)) = (up, down) {
            left.push(a.max(0.0));
            right.push((-b).max(0.0));
            beds.push(bed);
        }
    }
    if beds.len() < d.min_sections {
        return None;
    }
    let med = crate::plants::median;
    Some((med(&mut left)?, med(&mut right)?, med(&mut beds)?))
}

/// sea cells: right of the nearest coastline segment
fn sea(w: &World, lines: &[Vec<P>], cell: f64) -> MultiPolygon {
    let segs: Vec<(P, P)> = lines.iter().flat_map(|l| l.windows(2).map(|s| (s[0], s[1]))).collect();
    if segs.is_empty() {
        return gx::empty();
    }
    let n = (2.0 * w.half / cell).ceil() as usize;
    let mut m = map::grid::Mask::empty(n, n, -w.half, -w.half, cell);
    for j in 0..n {
        for i in 0..n {
            let p = P { x: -w.half + (i as f64 + 0.5) * cell, y: -w.half + (j as f64 + 0.5) * cell };
            let (a, b) = segs.iter().min_by(|x, y| gx::seg_dist(p, x.0, x.1).total_cmp(&gx::seg_dist(p, y.0, y.1))).unwrap();
            // the side of the nearest point's segment; at a shared vertex the nearer of the two
            // segments' sides is that of the one the point is more squarely beside
            m.v[j * n + i] = gx::cross(gx::sub(*b, *a), gx::sub(p, *a)) < 0.0;
        }
    }
    m.polys(cell / 2.0)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("water")?;
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let lidar_r = w.raster(&d.lidar).cloned();
    let lidar = lidar_r.as_ref().and_then(|r| Some((r, r.band(&d.dtm_band)?)));
    let mut bodies: Vec<(MultiPolygon, String, Option<f64>, &str, String, bool)> = vec![];
    // mapped areas
    for a in &d.area {
        for c in w.facts.get(&a.kind) {
            let Some(m) = c.area() else { continue };
            if !m.intersects(&w.bounds) || !a.when.iter().all(|(k, p)| matches(c.s(k), p)) {
                continue;
            }
            let kind = c.s(&a.kind_attr).unwrap_or(&a.water).to_string();
            bodies.push((gx::minus(m, &blds), kind, None, "shore", c.source.clone(), false));
        }
    }
    let mapped_areas = bodies.len();
    // waterways
    let (mut measured, mut stated, mut defaulted) = (0, 0, 0);
    for ln in &d.line {
        for c in w.facts.get(&ln.kind) {
            let Some(l) = c.line() else { continue };
            if !ln.when.iter().all(|(k, p)| matches(c.s(k), p)) {
                continue;
            }
            let kind = c.s(&ln.kind_attr).unwrap_or("waterway").to_string();
            let (half, bed, inferred) = match (c.f(&ln.width_attr).filter(|v| *v > 0.0), lidar.and_then(|li| sections(w, li, l, ln.width, &d))) {
                (Some(s), m) => {
                    stated += 1;
                    ((s / 2.0, s / 2.0), m.map(|x| x.2), false)
                }
                (None, Some((a, b, bed))) => {
                    measured += 1;
                    ((a, b), Some(bed), false)
                }
                (None, None) => {
                    defaulted += 1;
                    ((ln.width / 2.0, ln.width / 2.0), None, true)
                }
            };
            // a road crosses over a stream on a bridge or a culvert the source may not tag
            let a = gx::minus(&gx::strip(l, half.0, half.1), &w.net.carriage);
            if a.intersects(&w.bounds) {
                bodies.push((a, kind, bed, "bed", c.source.clone(), inferred));
            }
        }
    }
    w.ledger.observe("waterway widths measured across the lidar ground", measured);
    w.ledger.observe("waterway widths stated", stated);
    w.ledger.infer("waterway widths from the definition (none stated or measured)", defaulted);
    // the sea
    let coast: Vec<Vec<P>> = w.facts.get(&d.coast).iter().filter_map(|c| c.line().cloned()).collect();
    if !coast.is_empty() {
        let s = sea(w, &coast, d.coast_cell);
        if !s.0.is_empty() {
            bodies.push((s, "sea".into(), None, "shore", d.coast.clone(), false));
        }
    }
    // water no source maps: no returns at all over an area
    let (mut unseen, mut dry, mut unconfirmed) = (0, 0, 0);
    if let Some(r) = &lidar_r {
        if let Some(db) = r.band(&d.density_band) {
            let empty: Vec<bool> = (0..r.w * r.h).map(|i| r.data[db].get(i) <= 0.0).collect();
            let open = crate::plants::morph(&crate::plants::morph(&empty, r.w, r.h, d.open_cells, false), r.w, r.h, d.open_cells, true);
            let taken = gx::union_all(&[blds.clone(), w.net.carriage.clone(), gx::union_all(&bodies.iter().map(|b| b.0.clone()).collect::<Vec<_>>())]);
            let px = r.pixel_m();
            let mut cells = vec![];
            for (i, o) in open.iter().enumerate() {
                if *o {
                    let p = r.at_px((i % r.w) as f64, (i / r.w) as f64);
                    if w.in_bounds(p) && !taken.contains(&geo::Point(p)) {
                        cells.push(p);
                    }
                }
            }
            if !cells.is_empty() {
                let n = (2.0 * w.half / px).ceil() as usize;
                let mut m = map::grid::Mask::empty(n, n, -w.half, -w.half, px);
                for p in cells {
                    let (i, j) = (((p.x + w.half) / px) as usize, ((p.y + w.half) / px) as usize);
                    m.v[j.min(n - 1) * n + i.min(n - 1)] = true;
                }
                let cover = w.cover.as_ref().filter(|c| c.layers.contains_key(&d.imagery_layer));
                for poly in m.polys(px / 2.0).0 {
                    if poly.unsigned_area() < d.min_area {
                        continue;
                    }
                    let poly = gx::mp(poly);
                    match cover.map(|c| c.shares(&poly).0.get(&d.imagery_class).copied().unwrap_or(0.0)) {
                        Some(s) if s >= 0.5 => {
                            unseen += 1;
                            bodies.push((poly, "water".into(), None, "shore", d.lidar.clone(), false));
                        }
                        Some(_) => dry += 1,
                        None => unconfirmed += 1,
                    }
                }
            }
        }
    }
    w.ledger.observe("water areas mapped", mapped_areas);
    w.ledger.observe("water areas no source maps: no lidar returns and water in the imagery", unseen);
    w.ledger.observe("lidar holes the imagery does not see as water (not drawn)", dry);
    if unconfirmed > 0 {
        w.ledger.gap("lidar holes as water", &format!("{unconfirmed} holes not drawn: no near-infrared image here to see water in"));
    }
    let mut out = vec![];
    for (m, kind, bed, how, source, inferred) in bodies {
        let m = gx::clean(gx::minus(&gx::inter(&m, &w.bounds), &w.mapped));
        if m.0.is_empty() {
            continue;
        }
        let (level, from) = match (bed, shore(w, lidar, &m, d.step)) {
            (Some(b), _) => (b, how),
            (None, Some(s)) => (s, "shore"),
            (None, None) => (0.0, "datum"),
        };
        w.surface(&d.surface.clone(), &m, None, inferred, &source);
        w.mapped = gx::union_all(&[w.mapped.clone(), m.clone()]);
        out.push(Water { rings: gx::rings_of(&m), kind, level: gx::round_pt(P { x: level, y: 0.0 })[0], level_from: from.into(), source, inferred });
    }
    w.ledger.observe("water bodies drawn flat at a measured level", out.iter().filter(|x| x.level_from != "datum").count());
    w.map.water = out;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::ByKind;
    use map::ledger::Ledger;
    use observe::world::Place;

    #[test]
    fn land_left_sea_right() {
        map::defs::init(&map::defs::test_root());
        let w = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: String::new() }, ByKind::new(vec![]), vec![], Ledger::default());
        // a coast running north along x = 0: land on its left (west), sea east; an island in the sea
        let coast = vec![P { x: 0.0, y: -30.0 }, P { x: 0.0, y: 30.0 }];
        let island = vec![P { x: 10.0, y: -2.0 }, P { x: 14.0, y: -2.0 }, P { x: 14.0, y: 2.0 }, P { x: 10.0, y: 2.0 }, P { x: 10.0, y: -2.0 }];
        let s = sea(&w, &[coast, island], 1.0);
        assert!(s.contains(&geo::Point(P { x: 5.0, y: 10.0 })));
        assert!(!s.contains(&geo::Point(P { x: -5.0, y: 10.0 })));
        assert!(!s.contains(&geo::Point(P { x: 12.0, y: 0.0 })), "the island is land");
    }
}
