//! Street zones: a guessed cross-section first yields to the walls (building walls, mapped walls
//! and fences) beside it (observed beats guessed; observed parts never shrink for a guess). A
//! carriageway a mapped kerb shows stays as mapped, and a building wall inside it is logged as a
//! conflict. A width a tag states, or the imagery measures, is one number for the whole edge; a
//! footprint seen whole standing inside it is the more local observation and bounds it there (a
//! stated width so bounded is logged as a conflict between the two sources), then the carriageway, kerbside (carriageway + verge) and
//! outer edge (property line side of the sidewalk) are drawn as areas. Curb corners are rounded
//! only at real joints, concentric across the zones; streets end square where mapped to end, or in
//! a turning circle where one is mapped.
//!
//! Before the walls, other evidence bounds a guessed sidewalk and verge (never an observed one):
//! a row of street-tree trunks along a side sets its verge (trunks stand in the middle of it), and
//! the surveyed parcels' front line (the median distance at which a ray across the side meets a
//! parcel boundary) is the right of way's edge. The street-wall descriptor (setback of the nearest
//! building beyond the property line, and the share of stations with one within reach) is kept on
//! the street record for the models and the frontage.

use map::gx::{self, P};
use observe::world::{Edge, World};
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
    /// a stated turning-circle diameter is read within these bounds (m)
    diameter_valid: [f64; 2],
    /// pieces of a pedestrian street's zone thinner than twice this (m) are slivers between zones
    sliver: f64,
    node_snap: f64,
    bounds: Bounds,
}

/// right-of-way evidence beyond the walls
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bounds {
    tree_kind: String,
    parcel_kind: String,
    /// at least this many trunks along a side make a row; they are looked for this far past the outer edge
    min_trunks: usize,
    reach: f64,
    /// a verge narrower than this (m) is not set from trunks
    min_verge: f64,
    /// a parcel front line needs hits on this share of the stations
    parcel_share: f64,
    /// street-wall descriptor: buildings looked for this far (m) beyond the property line
    wall_reach: f64,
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
        .filter(|c| map::claims::matches(Some(&c.s("type").unwrap_or(&d.wall.untyped).to_lowercase()), &d.wall.barriers))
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
    let trunks: Vec<P> = w.facts.get(&d.bounds.tree_kind).iter().filter_map(|c| c.point()).collect();
    let parcels = {
        let mut idx = gx::SegIndex::new();
        for (i, c) in w.facts.get(&d.bounds.parcel_kind).iter().enumerate() {
            if let Some(a) = c.area() {
                idx.add_mp(a, i);
            }
        }
        idx
    };
    let bld_idx = {
        let mut idx = gx::SegIndex::new();
        for (bi, b) in w.bld.iter().enumerate() {
            idx.add_mp(&b.poly, bi);
        }
        idx
    };
    let (mut by_trunks, mut by_parcels, mut described) = (0, 0, 0);
    {
        use rayon::prelude::*;
        let streets = &w.map.streets;
        let res: Vec<([f64; 2], [f64; 2], Vec<(String, String)>, usize, usize, usize)> = edges
            .par_iter()
            .map(|e| {
                let st = &streets[e.street];
                let mut verge = e.verge;
                let mut walk = e.walk;
                let mut attrs_out: Vec<(String, String)> = Vec::with_capacity(4);
                let (mut bt, mut bp, mut desc) = (0, 0, 0);
                let total = gx::length(&e.pts);
                let n = (total / d.wall.sample).ceil().max(1.0) as usize;
                let e_bb = e.pts.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]);
                for s in 0..2 {
                    let side_name = if s == 0 { "left" } else { "right" };
                    let sg = if s == 0 { 1.0 } else { -1.0 };
                    let guessed = |k: &str| st.inferred.iter().any(|x| *x == format!("{k}_{side_name}"));
                    // a trunk row: trunks beside this side past the kerb, within the reach
                    if guessed("verge") && walk[s] + verge[s] > 0.0 {
                        let reach = e.hw[s] + verge[s] + walk[s] + d.bounds.reach;
                        let mut offs: Vec<f64> = trunks
                            .iter()
                            .filter(|t| t.x >= e_bb[0] - reach && t.x <= e_bb[2] + reach && t.y >= e_bb[1] - reach && t.y <= e_bb[3] + reach)
                            .filter_map(|t| {
                                let (q, along, i) = gx::line_closest(*t, &e.pts);
                                let dir = gx::sub(e.pts[(i + 1).min(e.pts.len() - 1)], e.pts[i]);
                                let side = if gx::cross(dir, gx::sub(*t, q)) > 0.0 { 0 } else { 1 };
                                let off = gx::dist(*t, q) - e.hw[s];
                                (side == s && along > 0.0 && along < total && off > 0.0 && off <= verge[s] + walk[s] + d.bounds.reach).then_some(off)
                            })
                            .collect();
                        if offs.len() >= d.bounds.min_trunks {
                            offs.sort_by(|a, b| a.total_cmp(b));
                            let v = 2.0 * offs[offs.len() / 2];
                            if v >= d.bounds.min_verge {
                                verge[s] = v;
                                bt += 1;
                            }
                        }
                    }
                    let outer_s = e.hw[s] + verge[s] + walk[s];
                    // the parcels' front line across this side
                    let mut hits: Vec<f64> = vec![];
                    let mut fronts: Vec<f64> = vec![];
                    for k in 0..=n {
                        let (p, dir) = gx::along(&e.pts, total * k as f64 / n as f64);
                        let ray = gx::mul(gx::perp(dir), sg);
                        if let Some((t, _)) = parcels.ray(p, ray, outer_s + d.wall.reach) {
                            hits.push(t);
                        }
                        if let Some((t, _)) = bld_idx.ray(gx::add(p, gx::mul(ray, outer_s)), ray, d.bounds.wall_reach) {
                            fronts.push(t);
                        }
                    }
                    if hits.len() as f64 >= d.bounds.parcel_share * (n + 1) as f64 {
                        hits.sort_by(|a, b| a.total_cmp(b));
                        let front = hits[hits.len() / 2];
                        let mut excess = outer_s - front;
                        if excess > 0.0 && front > e.hw[s] {
                            if guessed("verge") {
                                let cut = excess.min(verge[s]);
                                verge[s] -= cut;
                                excess -= cut;
                            }
                            if guessed("sidewalk") {
                                walk[s] -= excess.min(walk[s]);
                            }
                            bp += 1;
                        }
                    }
                    // street-wall descriptor
                    if !fronts.is_empty() {
                        fronts.sort_by(|a, b| a.total_cmp(b));
                        attrs_out.push((format!("setback_{side_name}"), format!("{:.1}", fronts[fronts.len() / 2])));
                        desc += 1;
                    }
                    attrs_out.push((format!("wall_share_{side_name}"), format!("{:.2}", fronts.len() as f64 / (n + 1) as f64)));
                }
                (verge, walk, attrs_out, bt, bp, desc)
            })
            .collect();
        for (e, (verge, walk, attrs_out, bt, bp, desc)) in edges.iter_mut().zip(res) {
            e.verge = verge;
            e.walk = walk;
            let st = &mut w.map.streets[e.street];
            st.verge = verge;
            st.sidewalk = walk;
            for (k, v) in attrs_out {
                st.attrs.insert(k, v);
            }
            by_trunks += bt;
            by_parcels += bp;
            described += desc;
        }
    }
    w.ledger.infer("street sides whose guessed verge a row of street-tree trunks sets", by_trunks);
    w.ledger.infer("street sides whose guessed sidewalk or verge the parcels' front line bounds", by_parcels);
    w.ledger.observe("street sides with a building setback measured beyond the property line", described);
    let mut narrowed = 0;
    let mut walled = 0;
    let (mut kerb_kept, mut stated_cut, mut shared_tight) = (0, 0, 0);
    let bld_boxes: Vec<Option<geo::Rect>> = w.bld.iter().map(|b| geo::BoundingRect::bounding_rect(&b.poly)).collect();
    {
        use rayon::prelude::*;
        let streets = &w.map.streets;
        let blds = &w.bld;
        let wall_res: Vec<([f64; 2], [f64; 2], [f64; 2], Vec<String>, usize, usize, usize, usize, usize)> = edges
            .par_iter()
            .map(|e| {
                let st = &streets[e.street];
                let mut hw = e.hw;
                let mut verge = e.verge;
                let mut walk = e.walk;
                let mut conflicts = Vec::new();
                let (mut l_narrowed, mut l_walled, mut l_kerb, mut l_stated, mut l_shared) = (0, 0, 0, 0, 0);
                let line = geo::LineString::new(e.pts.clone());
                let mut corner = [f64::INFINITY; 2];
                let far = e.outer(0).max(e.outer(1)) + d.wall.reach;
                let lb = geo::BoundingRect::bounding_rect(&line);
                let total_len = gx::length(&e.pts);
                for (b, bb) in blds.iter().zip(&bld_boxes) {
                    let near = match (lb, *bb) {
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
                let n = (total_len / d.wall.sample).ceil() as usize;
                for s in 0..2 {
                    let outer_s = hw[s] + verge[s] + walk[s];
                    let reach = outer_s + d.wall.reach;
                    let mut clear = corner[s];
                    let mut clear_bld = corner[s];
                    for k in 0..=n {
                        let at = k as f64 * total_len / n.max(1) as f64;
                        let (p, dir) = gx::along(&e.pts, at);
                        let side = if s == 0 { gx::perp(dir) } else { gx::mul(gx::perp(dir), -1.0) };
                        if let Some((t, bi)) = walls.ray(p, side, reach) {
                            let here = geo::Line::new(gx::along(&e.pts, (at - d.wall.sample).max(0.0)).0, gx::along(&e.pts, (at + d.wall.sample).min(total_len)).0);
                            let crosses = if bi < nb { blds[bi].poly.intersects(&here) } else { geo::LineString::new(lines[bi - nb].clone()).intersects(&here) };
                            if !crosses {
                                clear = clear.min(t);
                                if bi < nb {
                                    clear_bld = clear_bld.min(t);
                                }
                            }
                        }
                    }
                    if clear_bld < hw[s] && !e.width_inferred {
                        let side_name = if s == 0 { "left" } else { "right" };
                        if e.kerb_seen[s] {
                            conflicts.push(format!("street {} ({}) {side_name}: mapped kerb at {:.1} m, a building wall at {:.1} m; the kerb is kept", st.id, st.name, hw[s], clear_bld));
                            l_kerb += 1;
                        } else {
                            if e.width_stated {
                                conflicts.push(format!("street {} ({}) {side_name}: stated half-width {:.1} m, a building wall at {:.1} m; the wall bounds it", st.id, st.name, hw[s], clear_bld));
                                l_stated += 1;
                            } else {
                                l_walled += 1;
                            }
                            hw[s] = clear_bld;
                        }
                    }
                    let outer_s = hw[s] + verge[s] + walk[s];
                    if clear >= outer_s {
                        continue;
                    }
                    let guessed = |n: &str| st.inferred.iter().any(|x| x == n);
                    let mut excess = outer_s - clear;
                    let side_name = if s == 0 { "left" } else { "right" };
                    if guessed(&format!("verge_{side_name}")) {
                        let cut = excess.min(verge[s]);
                        verge[s] -= cut;
                        excess -= cut;
                    }
                    if excess > 0.0 && guessed(&format!("sidewalk_{side_name}")) {
                        let cut = excess.min(walk[s]);
                        walk[s] -= cut;
                        excess -= cut;
                    }
                    if excess > 0.0 && e.width_inferred {
                        let floor = if e.shared { e.floor_hw } else { e.floor_hw.min(clear_bld) };
                        if e.shared && clear_bld < e.floor_hw {
                            conflicts.push(format!("street {} ({}) {side_name}: a building wall {:.1} m from the line of a street of no lanes (at least {:.1} m wide each side)", st.id, st.name, clear_bld, e.floor_hw));
                            l_shared += 1;
                        }
                        let cut = excess.min((hw[s] - floor).max(0.0));
                        hw[s] -= cut;
                    }
                    l_narrowed += 1;
                }
                (hw, verge, walk, conflicts, l_narrowed, l_walled, l_kerb, l_stated, l_shared)
            })
            .collect();
        for (e, (hw, verge, walk, conflicts, ln, lw, lk, ls, lsh)) in edges.iter_mut().zip(wall_res) {
            e.hw = hw;
            e.verge = verge;
            e.walk = walk;
            let st = &mut w.map.streets[e.street];
            st.half = hw;
            st.verge = verge;
            st.sidewalk = walk;
            w.ledger.conflicts.extend(conflicts);
            narrowed += ln;
            walled += lw;
            kerb_kept += lk;
            stated_cut += ls;
            shared_tight += lsh;
        }
    }
    w.ledger.infer("street sides whose guessed cross-section was narrowed to the walls beside them", narrowed);
    w.ledger.infer("street sides whose imagery-measured carriageway was cut back to a building wall", walled);
    w.ledger.observe("street sides of a stated width bounded by a building wall inside it (a conflict)", stated_cut);
    w.ledger.observe("street sides of a mapped kerb with a building wall inside it (kept, a conflict)", kerb_kept);
    w.ledger.observe("sides of streets of no lanes with a building closer to the line than a footway's half width (a conflict)", shared_tight);
    // An inferred verge or sidewalk must not run along the inside of an acute junction over
    // another street's carriageway (longer than that carriageway's own width). Drop the inferred
    // verge first, then the inferred sidewalk on any side where that happens.
    let carr_strips: Vec<(usize, f64, Option<geo::Rect>, MultiPolygon)> = edges
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.shared && !w.map.streets[e.street].bridge && w.map.streets[e.street].lanes > 0)
        .map(|(i, e)| {
            let m = gx::strip(&e.pts, e.hw[0], e.hw[1]);
            (i, e.hw[0] + e.hw[1], geo::BoundingRect::bounding_rect(&m), m)
        })
        .collect();
    let trimmed_by_carr: usize = {
        use rayon::prelude::*;
        let streets = &w.map.streets;
        let trim_res: Vec<([f64; 2], [f64; 2], usize)> = (0..edges.len())
            .into_par_iter()
            .map(|ei| {
                let mut verge = edges[ei].verge;
                let mut walk = edges[ei].walk;
                if edges[ei].shared || streets[edges[ei].street].bridge {
                    return (verge, walk, 0);
                }
                let pts = &edges[ei].pts;
                let total = gx::length(pts);
                if total <= 0.0 {
                    return (verge, walk, 0);
                }
                let n = (total / d.wall.sample).ceil().max(1.0) as usize;
                let step = total / n as f64;
                let mut trimmed = 0usize;
                for s in 0..2 {
                    let side_name = if s == 0 { "left" } else { "right" };
                    let walk_inf = streets[edges[ei].street].inferred.iter().any(|x| x == &format!("sidewalk_{side_name}"));
                    let verge_inf = streets[edges[ei].street].inferred.iter().any(|x| x == &format!("verge_{side_name}"));
                    if !walk_inf && !verge_inf {
                        continue;
                    }
                    let hw_s = edges[ei].hw[s];
                    let mut cur_verge = verge[s];
                    let mut cur_walk = walk[s];
                    let sign = if s == 0 { 1.0 } else { -1.0 };
                    let overlaps_other = |v_off: f64, w_off: f64| -> bool {
                        if w_off <= 0.0 {
                            return false;
                        }
                        let off = hw_s + v_off + w_off * 0.5;
                        let (mut run, mut width) = (0.0f64, 0.0f64);
                        for k in 0..=n {
                            let (p, dir) = gx::along(pts, total * k as f64 / n as f64);
                            let q = gx::add(p, gx::mul(gx::perp(dir), sign * off));
                            let pt = geo::Point(q);
                            let hit = carr_strips.iter().find(|(j, _, bb, m)| {
                                *j != ei
                                    && bb.is_some_and(|r| q.x >= r.min().x && q.x <= r.max().x && q.y >= r.min().y && q.y <= r.max().y)
                                    && m.contains(&pt)
                            });
                            match hit {
                                Some((_, w_other, _, _)) => {
                                    run += step;
                                    width = width.max(*w_other);
                                    if run > width {
                                        return true;
                                    }
                                }
                                None => {
                                    run = 0.0;
                                    width = 0.0;
                                }
                            }
                        }
                        false
                    };
                    if overlaps_other(cur_verge, cur_walk) {
                        if verge_inf && cur_verge > 0.0 {
                            cur_verge = 0.0;
                        }
                        if walk_inf && overlaps_other(cur_verge, cur_walk) {
                            cur_walk = 0.0;
                        }
                        verge[s] = cur_verge;
                        walk[s] = cur_walk;
                        trimmed += 1;
                    }
                }
                (verge, walk, trimmed)
            })
            .collect();
        let mut total_trimmed = 0;
        for (e, (verge, walk, tr)) in edges.iter_mut().zip(trim_res) {
            if tr > 0 {
                e.verge = verge;
                e.walk = walk;
                let st = &mut w.map.streets[e.street];
                st.verge = verge;
                st.sidewalk = walk;
                total_trimmed += tr;
            }
        }
        total_trimmed
    };
    w.ledger.infer("street sides whose inferred verge or sidewalk was trimmed clear of an adjacent carriageway", trimmed_by_carr);
    // turning circles: the stated diameter's radius, else the guides'
    let tc: Vec<(P, f64)> = w.facts.get("turning_circle").iter().filter_map(|c| Some((c.point()?, c.f("diameter").filter(|x| *x >= d.diameter_valid[0] && *x <= d.diameter_valid[1]).map(|x| x / 2.0).unwrap_or(d.turning_circle_radius)))).collect();
    w.ledger.observe("turning circles stating their diameter", w.facts.get("turning_circle").iter().filter(|c| c.f("diameter").is_some_and(|x| x >= d.diameter_valid[0] && x <= d.diameter_valid[1])).count());
    let mut at: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (ei, e) in edges.iter().enumerate() {
        at.entry(key(e.pts[0], d.node_snap)).or_default().push(ei);
        at.entry(key(*e.pts.last().unwrap(), d.node_snap)).or_default().push(ei);
    }
    let at_list: Vec<((i64, i64), Vec<usize>)> = at.into_iter().collect();
    let zone_with_parts = |off: &(dyn Fn(&Edge, usize) -> f64 + Sync), keep_parts: bool| -> (MultiPolygon, Vec<MultiPolygon>) {
        use rayon::prelude::*;
        let parts: Vec<MultiPolygon> = edges.par_iter().map(|e| gx::strip(&e.pts, off(e, 0), off(e, 1))).collect();
        let joints: Vec<MultiPolygon> = at_list
            .par_iter()
            .filter_map(|(k, es)| {
                let p = P { x: k.0 as f64 * d.node_snap, y: k.1 as f64 * d.node_snap };
                let tc_r = tc.iter().find(|q| gx::dist(q.0, p) <= d.node_snap).map(|q| q.1);
                let is_tc = tc_r.is_some();
                if es.len() < 2 && !is_tc {
                    return None;
                }
                let min_hw = es.iter().map(|&i| edges[i].hw[0].min(edges[i].hw[1])).fold(f64::INFINITY, f64::min);
                let max_off = es.iter().map(|&i| off(&edges[i], 0).max(off(&edges[i], 1))).fold(0.0, f64::max);
                let min_off = es.iter().map(|&i| off(&edges[i], 0).min(off(&edges[i], 1))).fold(f64::INFINITY, f64::min);
                if is_tc && es.len() == 1 {
                    return Some(geo::Buffer::buffer(&geo::Point(p), tc_r.unwrap_or(d.turning_circle_radius) + (min_off - min_hw)));
                }
                // concentric corners: each zone's radius is the curb's plus its own offset from the curb
                let r = d.curb_ratio * min_hw + (min_off - min_hw);
                let disc = geo::Buffer::buffer(&geo::Point(p), d.joint_reach * (max_off + r));
                let local = gx::union_all(&es.iter().map(|&i| parts[i].clone()).collect::<Vec<_>>());
                let joint = gx::union_all(&[local, geo::Buffer::buffer(&geo::Point(p), min_off)]);
                Some(gx::inter(&gx::close(&gx::inter(&joint, &disc), r), &disc))
            })
            .collect();
        let mut all = if keep_parts { parts.clone() } else { parts };
        all.extend(joints);
        let merged = gx::clean(gx::union_all(&all));
        (merged, if keep_parts { all } else { vec![] })
    };
    let has_shared = edges.iter().any(|e| e.shared);
    let has_verge = edges.iter().any(|e| e.verge[0] > 0.0 || e.verge[1] > 0.0);
    let has_outer_extra = edges.iter().any(|e| e.outer(0) > e.hw[0] + e.verge[0] || e.outer(1) > e.hw[1] + e.verge[1]);
    // build the three concentric zones in parallel (skipping identical zones when verge/sidewalk are zero)
    let ((whole_raw, hw_parts), (verge_zone, outer_zone)) = rayon::join(
        || zone_with_parts(&|e, s| e.hw[s], has_shared),
        || {
            rayon::join(
                || has_verge.then(|| zone_with_parts(&|e, s| e.hw[s] + e.verge[s], false).0),
                || has_outer_extra.then(|| zone_with_parts(&|e, s| e.outer(s), false).0),
            )
        },
    );
    // (closed by a sliver's width: the union of near-parallel strip pieces can leave a zero-width
    // crack into it at a vertex where the line barely turns)
    let whole = gx::close(&whole_raw, d.sliver);
    // a street with no traffic lanes is walking surface over its whole width; where it meets a
    // street with lanes, the carriageway runs through
    let (shared, carriage) = if has_shared {
        let (lanes_strip, shared_strip) = rayon::join(
            || gx::union_all(&edges.iter().enumerate().filter(|(_, e)| !e.shared).map(|(i, _)| hw_parts[i].clone()).collect::<Vec<_>>()),
            || gx::union_all(&edges.iter().enumerate().filter(|(_, e)| e.shared).map(|(i, _)| hw_parts[i].clone()).collect::<Vec<_>>()),
        );
        // (the strips and the rounded zone differ by slivers along their shared edges: opened away)
        let shared = gx::clean(gx::open(&gx::inter(&whole, &gx::minus(&shared_strip, &lanes_strip)), d.sliver));
        let carriage = gx::clean(gx::minus(&whole, &shared));
        (shared, carriage)
    } else {
        (gx::empty(), whole.clone())
    };
    let kerbside = match verge_zone {
        Some(v) => gx::union_all(&[whole.clone(), v]),
        None => whole.clone(),
    };
    let outer = match outer_zone {
        Some(o) => gx::union_all(&[kerbside.clone(), o]),
        None => kerbside.clone(),
    };
    w.map.meta.curb_height = d.curb_height;
    // a turning circle mapped where no street ends is reported, not drawn
    let unplaced = tc.iter().filter(|q| !carriage.contains(&geo::Point(q.0))).count();
    w.ledger.observe("turning circles mapped off any carriageway", unplaced);
    w.net.edges = edges;
    w.net.carriage = carriage;
    w.net.shared = shared;
    w.net.kerbside = kerbside;
    w.net.outer = outer;
    Ok(())
}
