//! Lots: every lot reaches a street, lot topology (invalid rings, overlaps, corners), homes in a
//! lot, lots over carriageways, and driveways reaching the carriageway.

use super::grid::{BLD, NONE, STREET, THROUGH};
use super::scene::{at_poly, Scene};
use super::{Check, Def};
use map::claims::matches;
use map::gx::{self, P};
use geo::{Area, BooleanOps, Contains, Distance, Euclidean, Intersects, MultiPolygon};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LotsDef {
    /// a lot must come this close (m) to a street's outer edge (property line)
    pub lot_reach: f64,
    /// two drivable surfaces this close (m) connect
    pub drive_reach: f64,
    /// lot sources that are a land register's parcels
    pub register: String,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    vec![reach(s, d), topology(s, d), homes_in_lots(s, d), over_streets(s, d), driveways(s, d)]
}

/// every lot reaches a street: it meets the street's property line, or one can walk to it from a
/// street without crossing a building or another built lot (common land, a parent parcel around its
/// lots, and verges are open; shared drives cross lots), or a building standing on it also stands on
/// land one walks to (one structure over several parcels is entered from that land). A lot cut by
/// the map's edge may be reached from beyond it: such a lot not reached here is flagged, not failed.
fn reach(s: &Scene, d: &Def) -> Check {
    let g = &s.grid;
    let map = s.map;
    let mut k = Check::new("lots reach a street", format!("hard: not within {} m of a property line and no walk reaches it (soft when cut by the map's edge)", d.lots.lot_reach));
    let open = g.flood((0..g.n * g.n).filter(|&i| g.has(i, STREET)), |i| !g.has(i, BLD) && (g.lot[i] == NONE || g.has(i, STREET) || g.has(i, THROUGH)));
    let beside_open = |i: usize| g.neighbours(i).any(|j| open[j]);
    let mut entered = vec![false; map.buildings.len()];
    for i in 0..g.n * g.n {
        if g.bld[i] != NONE && !entered[g.bld[i] as usize] && beside_open(i) {
            entered[g.bld[i] as usize] = true;
        }
    }
    let mut cells_of: Vec<Vec<usize>> = vec![vec![]; map.lots.len()];
    for (j, l) in map.lots.iter().enumerate() {
        g.cells(&l.rings, |i| cells_of[j].push(i));
    }
    let tested: Vec<usize> = (0..map.lots.len()).filter(|&li| !s.lot_polys[li].0.is_empty()).collect();
    let mut reached = vec![false; map.lots.len()];
    for &li in &tested {
        reached[li] = Euclidean.distance(&s.lot_polys[li], &s.outer) <= d.lots.lot_reach || cells_of[li].iter().any(|&i| open[i] || beside_open(i));
    }
    // a building on a reached lot is entered; a lot with an entered building on it is reached
    loop {
        for li in 0..map.lots.len() {
            if reached[li] {
                for &i in &cells_of[li] {
                    if g.bld[i] != NONE {
                        entered[g.bld[i] as usize] = true;
                    }
                }
            }
        }
        let mut changed = false;
        for &li in &tested {
            if !reached[li] && cells_of[li].iter().any(|&i| g.bld[i] != NONE && entered[g.bld[i] as usize]) {
                reached[li] = true;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for &li in &tested {
        k.tested += 1;
        if !reached[li] {
            let l = &map.lots[li];
            let txt = format!("lot {} ({}) at {:.0} m from a street, {}", l.id, l.land_use, Euclidean.distance(&s.lot_polys[li], &s.outer), at_poly(&s.lot_polys[li]));
            if s.cut_by_edge(&s.lot_polys[li]) {
                k.flagged.push(format!("{txt}, cut by the map's edge"));
            } else {
                k.failed.push(txt);
            }
        }
    }
    k
}

/// whether a ring crosses itself (two segments that are not neighbours meet)
fn self_crossing(r: &[[f64; 2]]) -> bool {
    let p: Vec<P> = r.iter().map(|q| P { x: q[0], y: q[1] }).collect();
    let n = p.len().saturating_sub(1);
    (0..n).any(|i| (i + 2..n).any(|j| !(i == 0 && j == n - 1) && gx::seg_cross(p[i], p[i + 1], p[j], p[j + 1]).is_some()))
}

/// lot topology: rings that are not simple polygons, lots overlapping each other; corners measured
fn topology(s: &Scene, d: &Def) -> Check {
    let c = &d.common;
    let mut k = Check::new("lots are simple and do not overlap", format!("hard: a ring that is open, degenerate or crosses itself; two lots sharing more than {} m²", c.overlap_area));
    let map = s.map;
    let mut corners = vec![];
    let mut total = 0.0;
    for (i, l) in map.lots.iter().enumerate() {
        k.tested += 1;
        for r in &l.rings {
            corners.push(r.len().saturating_sub(1));
            let closed = r.first() == r.last();
            let area: f64 = r.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum::<f64>() / 2.0;
            if r.len() < 4 || !closed || area == 0.0 || self_crossing(r) {
                k.failed.push(format!("lot {} has an invalid ring ({} points{}{})", l.id, r.len(), if closed { "" } else { ", open" }, if self_crossing(r) { ", crosses itself" } else { "" }));
            }
        }
        let bi = geo::BoundingRect::bounding_rect(&s.lot_polys[i]);
        for j in i + 1..map.lots.len() {
            let (Some(a), Some(b)) = (bi, geo::BoundingRect::bounding_rect(&s.lot_polys[j])) else { continue };
            if !a.intersects(&b) {
                continue;
            }
            let o = s.lot_polys[i].intersection(&s.lot_polys[j]).unsigned_area();
            total += o;
            if o > c.overlap_area {
                k.failed.push(format!("lots {} and {} share {:.1} m² at {}", l.id, map.lots[j].id, o, at_poly(&s.lot_polys[i].intersection(&s.lot_polys[j]))));
            }
        }
    }
    corners.sort();
    if !corners.is_empty() {
        let q = |f: f64| corners[((corners.len() - 1) as f64 * f) as usize];
        k.info.push(format!("corners per ring: median {}, p90 {}, most {}", q(0.5), q(crate::P90), corners[corners.len() - 1]));
    }
    k.info.push(format!("lot overlap in all: {total:.1} m²"));
    k
}

/// every home stands in one lot (in none fails; in several is flagged)
fn homes_in_lots(s: &Scene, d: &Def) -> Check {
    let mut k = Check::new("homes stand in one lot", "hard: a home in no lot; soft: in more than one".into());
    for (bi, b) in s.map.buildings.iter().enumerate().filter(|(_, b)| matches(Some(&b.class), &d.common.home_classes)) {
        let Some(p) = geo::InteriorPoint::interior_point(&s.bpolys[bi]) else { continue };
        if !s.inside(p.0) {
            continue;
        }
        k.tested += 1;
        let n = s.lot_polys.iter().filter(|m| m.contains(&p)).count();
        if n == 0 {
            k.failed.push(format!("building {} ({}) at {} in no lot", b.id, b.class, at_poly(&s.bpolys[bi])));
        } else if n > 1 {
            k.flagged.push(format!("building {} ({}) at {} in {n} lots", b.id, b.class, at_poly(&s.bpolys[bi])));
        }
    }
    k
}

/// a lot stays off the carriageways (a register's parcel over one points at the carriageway's width:
/// flagged; a lot the builder drew over one fails)
fn over_streets(s: &Scene, d: &Def) -> Check {
    let c = &d.common;
    let mut k = Check::new("lots clear of carriageways", format!("hard (drawn lots) / soft (register parcels): more than {} m² on a carriageway, its edge slack aside", c.overlap_area));
    for (i, l) in s.map.lots.iter().enumerate() {
        k.tested += 1;
        let m = &s.lot_polys[i];
        let o = m.intersection(&gx::parts_near(&s.deep, m)).unsigned_area();
        if o > c.overlap_area {
            let txt = format!("lot {} ({}) has {:.1} m² on a carriageway at {}", l.id, l.source, o, at_poly(m));
            if matches(Some(&l.source), &d.lots.register) { k.flagged.push(txt) } else { k.failed.push(txt) }
        }
    }
    k
}

/// driveways reach the carriageway, directly or through other drivable surfaces (one cut by the
/// map's edge may reach it beyond: flagged)
fn driveways(s: &Scene, d: &Def) -> Check {
    let (c, st) = (&d.common, &d.streets);
    let mut k = Check::new("driveways reach the carriageway", format!("hard: no chain of drivable surfaces {} m apart joins it to a carriageway (soft when cut by the map's edge)", d.lots.drive_reach));
    let map = s.map;
    let drivable: Vec<(usize, MultiPolygon)> = map.surfaces.iter().enumerate().filter(|(_, f)| matches(Some(&f.kind), &c.drivable_surfaces)).map(|(i, f)| (i, gx::poly_of(&f.rings))).collect();
    let mut reach = vec![false; drivable.len()];
    let mut queue: Vec<usize> = vec![];
    for (j, (_, m)) in drivable.iter().enumerate() {
        if m.intersects(&s.carriage) || Euclidean.distance(m, &s.carriage) <= d.lots.drive_reach {
            reach[j] = true;
            queue.push(j);
        }
    }
    while let Some(j) = queue.pop() {
        for i in 0..drivable.len() {
            if !reach[i] && Euclidean.distance(&drivable[j].1, &drivable[i].1) <= d.lots.drive_reach {
                reach[i] = true;
                queue.push(i);
            }
        }
    }
    for (j, (i, m)) in drivable.iter().enumerate() {
        if !matches(Some(&map.surfaces[*i].kind), &st.driveway) {
            continue;
        }
        k.tested += 1;
        if !reach[j] {
            let txt = format!("driveway {i} at {}", at_poly(m));
            if s.cut_by_edge(m) { k.flagged.push(format!("{txt}, cut by the map's edge")) } else { k.failed.push(txt) }
        }
    }
    k
}
