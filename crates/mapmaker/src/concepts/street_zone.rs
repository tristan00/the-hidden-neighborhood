//! Street zones: a guessed cross-section first yields to the walls (building walls, mapped walls
//! and fences) beside it (observed beats
//! guessed; observed parts never shrink), then the carriageway, kerbside (carriageway + verge) and
//! outer edge (property line side of the sidewalk) are drawn as areas. Curb corners are rounded
//! only at real joints, concentric across the zones; streets end square where mapped to end, or in
//! a turning circle where one is mapped.

use crate::core::gx::{self, P};
use crate::core::world::{Edge, World};
use anyhow::Result;
use geo::{Contains, Intersects, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WallFit {
    sample: f64,
    /// mapped barrier types that stand on the property line as walls do (not gates or kerbs)
    barriers: String,
    /// the type of a mapped barrier whose source states none
    untyped: String,
    /// walls are looked for this far beyond the street's widest guess
    reach: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    wall: WallFit,
    /// curb radius at a joint, as a multiple of the narrowest carriageway half-width there
    curb_ratio: f64,
    curb_height: f64,
    /// disc reach around a joint for local corner rounding, as a multiple of the widest outer offset
    joint_reach: f64,
    turning_circle_radius: f64,
    node_snap: f64,
}

fn key(p: P, snap: f64) -> (i64, i64) {
    ((p.x / snap).round() as i64, (p.y / snap).round() as i64)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("street_zone")?;
    let mut edges = std::mem::take(&mut w.net.edges);
    // building walls, then mapped walls and fences (tags past the buildings)
    let nb = w.bld.len();
    let lines: Vec<Vec<P>> = w
        .facts
        .get("barrier")
        .iter()
        .filter(|c| crate::core::claims::matches(Some(&c.s("type").unwrap_or(&d.wall.untyped).to_lowercase()), &d.wall.barriers))
        .filter_map(|c| c.line().cloned())
        .collect();
    let walls = {
        let mut idx = gx::SegIndex::new();
        for (bi, b) in w.bld.iter().enumerate() {
            idx.add_mp(&b.poly, bi);
        }
        for (li, l) in lines.iter().enumerate() {
            idx.add_line(l, nb + li);
        }
        idx
    };
    let mut narrowed = 0;
    let mut walled = 0;
    for e in edges.iter_mut() {
        let st = &mut w.map.streets[e.street];
        let line = geo::LineString::new(e.pts.clone());
        // building corners beside the line (rays across it miss a corner at a bend): distance to
        // the line on their side, where they face its middle and not past an end
        let mut corner = [f64::INFINITY; 2];
        let far = e.outer(0).max(e.outer(1)) + d.wall.reach;
        let lb = geo::BoundingRect::bounding_rect(&line);
        let total_len = gx::length(&e.pts);
        for b in w.bld.iter() {
            let near = match (lb, geo::BoundingRect::bounding_rect(&b.poly)) {
                (Some(a), Some(c)) => a.min().x - far <= c.max().x && c.min().x <= a.max().x + far && a.min().y - far <= c.max().y && c.min().y <= a.max().y + far,
                _ => false,
            };
            if !near || b.poly.intersects(&line) {
                continue;
            }
            for v in b.poly.0.iter().flat_map(|p| p.exterior().0.iter()) {
                let (q, along, i) = gx::line_closest(*v, &e.pts);
                let dv = gx::dist(*v, q);
                if dv > far || along <= 0.0 || along >= total_len {
                    continue;
                }
                let dir = gx::sub(e.pts[i + 1], e.pts[i]);
                let side = if dir.x * (v.y - q.y) - dir.y * (v.x - q.x) > 0.0 { 0 } else { 1 };
                corner[side] = corner[side].min(dv);
            }
        }
        for s in 0..2 {
            let reach = e.outer(s) + d.wall.reach;
            let mut clear = corner[s];
            let mut clear_bld = corner[s];
            let total = gx::length(&e.pts);
            let n = (total / d.wall.sample).ceil() as usize;
            for k in 0..=n {
                let at = k as f64 * total / n.max(1) as f64;
                let (p, dir) = gx::along(&e.pts, at);
                let side = if s == 0 { gx::perp(dir) } else { gx::mul(gx::perp(dir), -1.0) };
                if let Some((t, bi)) = walls.ray(p, side, reach) {
                    // a building or barrier the centreline runs through here (within a sample) is a
                    // source conflict (or a gate line across the road), not a wall beside it; where
                    // the line runs clear of it, it is a wall
                    let here = geo::Line::new(gx::along(&e.pts, (at - d.wall.sample).max(0.0)).0, gx::along(&e.pts, (at + d.wall.sample).min(total)).0);
                    let crosses = if bi < nb { w.bld[bi].poly.intersects(&here) } else { geo::LineString::new(lines[bi - nb].clone()).intersects(&here) };
                    if !crosses {
                        clear = clear.min(t);
                        if bi < nb {
                            clear_bld = clear_bld.min(t);
                        }
                    }
                }
            }
            // a building wall inside even a measured carriageway bounds it (one width per edge: the
            // reading's median can run past a wall standing at one spot); a footprint is seen whole,
            // so it bounds the carriageway even below a lane's width (the centreline is hand-traced)
            if clear_bld < e.hw[s] && !e.width_inferred {
                e.hw[s] = clear_bld;
                walled += 1;
                st.half = e.hw;
            }
            if clear >= e.outer(s) {
                continue;
            }
            let guessed = |n: &str| st.inferred.iter().any(|x| x == n);
            let mut excess = e.outer(s) - clear;
            let side_name = if s == 0 { "left" } else { "right" };
            if guessed(&format!("verge_{side_name}")) {
                let cut = excess.min(e.verge[s]);
                e.verge[s] -= cut;
                excess -= cut;
            }
            if excess > 0.0 && guessed(&format!("sidewalk_{side_name}")) {
                let cut = excess.min(e.walk[s]);
                e.walk[s] -= cut;
                excess -= cut;
            }
            if excess > 0.0 && e.width_inferred {
                // a guessed width keeps a lane's width against fences and walls, not against a building
                let floor = e.floor_hw.min(clear_bld);
                let cut = excess.min((e.hw[s] - floor).max(0.0));
                e.hw[s] -= cut;
            }
            narrowed += 1;
            st.half = e.hw;
            st.verge = e.verge;
            st.sidewalk = e.walk;
        }
    }
    w.ledger.infer("street sides whose guessed cross-section was narrowed to the walls beside them", narrowed);
    w.ledger.infer("street sides whose measured carriageway was cut back to a building wall", walled);
    let tc: Vec<P> = w.facts.get("turning_circle").iter().filter_map(|c| c.point()).collect();
    let mut at: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (ei, e) in edges.iter().enumerate() {
        at.entry(key(e.pts[0], d.node_snap)).or_default().push(ei);
        at.entry(key(*e.pts.last().unwrap(), d.node_snap)).or_default().push(ei);
    }
    let zone = |off: &dyn Fn(&Edge, usize) -> f64| -> MultiPolygon {
        let mut parts: Vec<MultiPolygon> = edges.iter().map(|e| gx::strip(&e.pts, off(e, 0), off(e, 1))).collect();
        for (k, es) in &at {
            let p = P { x: k.0 as f64 * d.node_snap, y: k.1 as f64 * d.node_snap };
            let is_tc = tc.iter().any(|q| gx::dist(*q, p) <= d.node_snap);
            if es.len() < 2 && !is_tc {
                continue;
            }
            let min_hw = es.iter().map(|&i| edges[i].hw[0].min(edges[i].hw[1])).fold(f64::INFINITY, f64::min);
            let max_off = es.iter().map(|&i| off(&edges[i], 0).max(off(&edges[i], 1))).fold(0.0, f64::max);
            let min_off = es.iter().map(|&i| off(&edges[i], 0).min(off(&edges[i], 1))).fold(f64::INFINITY, f64::min);
            if is_tc && es.len() == 1 {
                parts.push(geo::Buffer::buffer(&geo::Point(p), d.turning_circle_radius + (min_off - min_hw)));
                continue;
            }
            // concentric corners: each zone's radius is the curb's plus its own offset from the curb
            let r = d.curb_ratio * min_hw + (min_off - min_hw);
            let disc = geo::Buffer::buffer(&geo::Point(p), d.joint_reach * (max_off + r));
            let local = gx::union_all(&es.iter().map(|&i| gx::strip(&edges[i].pts, off(&edges[i], 0), off(&edges[i], 1))).collect::<Vec<_>>());
            let joint = gx::union_all(&[local, geo::Buffer::buffer(&geo::Point(p), min_off)]);
            parts.push(gx::inter(&gx::close(&gx::inter(&joint, &disc), r), &disc));
        }
        gx::clean(gx::union_all(&parts))
    };
    let carriage = zone(&|e, s| e.hw[s]);
    let kerbside = gx::union_all(&[carriage.clone(), zone(&|e, s| e.hw[s] + e.verge[s])]);
    let outer = gx::union_all(&[kerbside.clone(), zone(&|e, s| e.outer(s))]);
    w.map.meta.curb_height = d.curb_height;
    // a turning circle mapped where no street ends is reported, not drawn
    let unplaced = tc.iter().filter(|q| !carriage.contains(&geo::Point(**q))).count();
    w.ledger.observe("turning circles mapped off any carriageway", unplaced);
    w.net.edges = edges;
    w.net.carriage = carriage;
    w.net.kerbside = kerbside;
    w.net.outer = outer;
    Ok(())
}
