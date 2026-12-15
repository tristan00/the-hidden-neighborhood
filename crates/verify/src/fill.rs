//! Checks of what `fill` made, read from map.json alone (filled things are judged for
//! plausibility and coherence, never against observation, since nothing observed them). Interiors:
//! every room is reached from the front door through doors and stairs, stairs reach every level,
//! rooms the corpus almost always gives one door have one, windows open onto rooms, and the filled
//! rooms' sizes sit near the floor-plan corpus's. Yards: the lived-in lots' yards hold something
//! and filled fences are not commoner than observed ones. Tolerances are in `defs/verify/fill.toml`;
//! the corpus figures are `defs/fill/floor_plans.toml`'s.

use crate::coherence::Check;
use anyhow::Result;
use geo::{Contains, Distance, Euclidean, MultiPolygon, Point};
use map::defs;
use map::gx;
use map::layers::{Interior, Level};
use map::schema::Map;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// level kinds nothing needs to reach (entered by an access panel, not a door or stair)
    unreached_ok: Vec<String>,
    /// a stair's foot or head belongs to a room within this distance (m)
    stair_reach: f64,
    /// a room kind is a dead end when at least this share of the corpus's rooms of it have one door
    dead_end_share: f64,
    /// a window's inside point is looked for this far (m) in from the outer wall's face
    window_depth: f64,
    /// level kinds a window may open onto
    window_levels: Vec<String>,
    /// a kind's median filled room area may differ from the corpus median by at most this factor
    size_factor: f64,
    /// fewest filled rooms of a kind compared
    min_rooms: usize,
    /// classes of a lot's house that are lived in
    lived_in: Vec<String>,
    /// filled fences may cover at most this many times the frontage share observed ones cover
    fence_factor: f64,
}

#[derive(Deserialize)]
struct Corpus {
    room: BTreeMap<String, RoomStats>,
}

#[derive(Deserialize)]
struct RoomStats {
    area_p50: f64,
    one_door: f64,
}

fn poly(r: &gx::Rings) -> MultiPolygon {
    gx::poly_of(r)
}

/// the room of a level holding a point, else the nearest within `reach`
fn room_at(lvl: &Level, polys: &[MultiPolygon], p: [f64; 2], reach: f64) -> Option<usize> {
    let q = Point::new(p[0], p[1]);
    if let Some(i) = polys.iter().position(|m| m.contains(&q)) {
        return Some(i);
    }
    let (i, d) = polys.iter().enumerate().map(|(i, m)| (i, Euclidean.distance(m, &q))).min_by(|a, b| a.1.total_cmp(&b.1))?;
    (d <= reach && i < lvl.rooms.len()).then_some(i)
}

/// the entrance storey: the lowest storey
fn entrance(it: &Interior) -> Option<usize> {
    it.levels.iter().enumerate().filter(|(_, l)| l.kind == "storey").min_by(|a, b| a.1.z.total_cmp(&b.1.z)).map(|(i, _)| i)
}

/// rooms (level, room) reached from the building's exterior doors through doors and stairs
fn reached(m: &Map, it: &Interior, polys: &[Vec<MultiPolygon>], d: &Def) -> BTreeSet<(usize, usize)> {
    let mut seen = BTreeSet::new();
    let Some(e) = entrance(it) else { return seen };
    let b = &m.buildings[it.building];
    let mut doors: Vec<[f64; 2]> = b.doors.iter().map(|x| x.p).collect();
    if doors.is_empty() {
        doors.extend(b.rings.first().and_then(|r| r.first().copied()));
    }
    let mut q = VecDeque::new();
    for p in doors {
        let pt = Point::new(p[0], p[1]);
        if let Some(root) = polys[e].iter().enumerate().map(|(i, m)| (i, Euclidean.distance(m, &pt))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0) {
            if seen.insert((e, root)) {
                q.push_back((e, root));
            }
        }
    }
    if q.is_empty() {
        return seen;
    }
    while let Some((li, ri)) = q.pop_front() {
        let lvl = &it.levels[li];
        let mut next = vec![];
        for dr in lvl.doors.iter().filter(|x| x.rooms.contains(&ri)) {
            next.extend(dr.rooms.iter().map(|r| (li, *r)));
        }
        for s in &lvl.stairs {
            if room_at(lvl, &polys[li], s.from, d.stair_reach) == Some(ri) {
                if let Some(t) = it.levels.get(s.to_level).and_then(|tl| room_at(tl, &polys[s.to_level], s.to, d.stair_reach)) {
                    next.push((s.to_level, t));
                }
            }
        }
        // a stair climbing to this room from the level below is walked down as well
        for (lj, l) in it.levels.iter().enumerate() {
            for s in l.stairs.iter().filter(|s| s.to_level == li) {
                if room_at(lvl, &polys[li], s.to, d.stair_reach) == Some(ri) {
                    if let Some(f) = room_at(l, &polys[lj], s.from, d.stair_reach) {
                        next.push((lj, f));
                    }
                }
            }
        }
        for n in next {
            if seen.insert(n) {
                q.push_back(n);
            }
        }
    }
    seen
}

pub fn check_map(m: &Map) -> Result<Vec<Check>> {
    let d: Def = defs::load("verify/fill")?;
    let corpus: Corpus = defs::load("fill/floor_plans")?;
    let mut reach = Check { name: "interior rooms reached from the door", tested: 0, failed: vec![], ..Default::default() };
    let mut levels = Check { name: "interior stairs reach every level", tested: 0, failed: vec![], ..Default::default() };
    let mut dead = Check { name: "interior dead-end rooms have one door", tested: 0, failed: vec![], ..Default::default() };
    let mut windows = Check { name: "windows open onto rooms", tested: 0, failed: vec![], ..Default::default() };
    let mut between = Check { name: "no door joins two dwellings", tested: 0, failed: vec![], ..Default::default() };
    let mut sizes = Check { name: "room sizes near the floor-plan corpus", tested: 0, failed: vec![], ..Default::default() };
    let dead_kinds: BTreeSet<&str> = corpus.room.iter().filter(|(_, s)| s.one_door >= d.dead_end_share).map(|(k, _)| k.as_str()).collect();
    let mut areas: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for it in &m.interiors {
        let b = &m.buildings[it.building];
        let polys: Vec<Vec<MultiPolygon>> = it.levels.iter().map(|l| l.rooms.iter().map(|r| poly(&r.rings)).collect()).collect();
        let got = reached(m, it, &polys, &d);
        let ok_level = |l: &Level| d.unreached_ok.contains(&l.kind);
        // a way into a dwelling comes from the shared halls, never from another dwelling
        for (li, l) in it.levels.iter().enumerate() {
            for dr in l.doors.iter().filter(|x| x.rooms.len() == 2) {
                let (a, c) = (l.rooms.get(dr.rooms[0]).and_then(|r| r.unit), l.rooms.get(dr.rooms[1]).and_then(|r| r.unit));
                if a.is_none() && c.is_none() {
                    continue;
                }
                between.tested += 1;
                if a.is_some() && c.is_some() && a != c {
                    between.failed.push(format!("building {} level {li}: dwellings {} and {}", b.id, a.unwrap_or_default(), c.unwrap_or_default()));
                }
            }
        }
        for (li, l) in it.levels.iter().enumerate() {
            if ok_level(l) {
                continue;
            }
            levels.tested += 1;
            if !got.iter().any(|(x, _)| *x == li) {
                levels.failed.push(format!("building {} level {li} ({})", b.id, l.kind));
            }
            for (ri, r) in l.rooms.iter().enumerate() {
                reach.tested += 1;
                if !got.contains(&(li, ri)) {
                    reach.failed.push(format!("building {} level {li} room {ri} ({})", b.id, r.kind));
                }
                if dead_kinds.contains(r.kind.as_str()) && l.rooms.len() > 1 {
                    dead.tested += 1;
                    let n = l.doors.iter().filter(|x| x.rooms.contains(&ri)).count();
                    if n != 1 {
                        dead.failed.push(format!("building {} level {li} {} with {n} doors", b.id, r.kind));
                    }
                }
                if corpus.room.contains_key(&r.kind) && r.unit.is_some() {
                    areas.entry(r.kind.clone()).or_default().push(geo::Area::unsigned_area(&polys[li][ri]));
                }
            }
        }
        // windows: the point just inside each window of the outline opens onto a room of a level
        // the window's middle height lies in
        let ring = b.rings.first().cloned().unwrap_or_default();
        let ccw = ring.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum::<f64>() > 0.0;
        for o in b.openings.iter().filter(|o| o.kind == "window" && o.part.is_none() && o.ring == 0) {
            let (Some(a), Some(c)) = (ring.get(o.edge), ring.get(o.edge + 1)) else { continue };
            let u = gx::norm(gx::sub(gx::P { x: c[0], y: c[1] }, gx::P { x: a[0], y: a[1] }));
            let n = if ccw { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
            let at = gx::add(gx::add(gx::P { x: a[0], y: a[1] }, gx::mul(u, o.along)), gx::mul(n, d.window_depth));
            let h = o.sill + o.height * 0.5;
            windows.tested += 1;
            let lvl = it.levels.iter().enumerate().find(|(_, l)| l.z <= h && h <= l.z + l.height);
            let ok = lvl.is_some_and(|(li, l)| d.window_levels.contains(&l.kind) && polys[li].iter().any(|m| m.contains(&Point::new(at.x, at.y))));
            if !ok {
                windows.failed.push(format!("building {} window on edge {} at {:.1} m: {}", b.id, o.edge, h, lvl.map(|(_, l)| l.kind.as_str()).unwrap_or("between levels")));
            }
        }
    }
    for (kind, mut v) in areas {
        if v.len() < d.min_rooms {
            continue;
        }
        sizes.tested += 1;
        v.sort_by(f64::total_cmp);
        let med = v[v.len() / 2];
        let want = corpus.room[&kind].area_p50;
        if med > want * d.size_factor || med * d.size_factor < want {
            sizes.failed.push(format!("{kind}: median {med:.1} m2 against the corpus's {want:.1} m2"));
        }
    }
    Ok(vec![reach, levels, between, dead, windows, sizes, yards(m, &d)?, fences(m, &d)])
}

fn lived(m: &Map, l: &map::schema::Lot, d: &Def) -> bool {
    l.house.and_then(|h| m.buildings.get(h)).is_some_and(|b| d.lived_in.contains(&b.class))
}

/// lived-in lots whose yard holds nothing at all, observed or filled
fn yards(m: &Map, d: &Def) -> Result<Check> {
    let mut c = Check { name: "lived-in yards hold something", tested: 0, failed: vec![], ..Default::default() };
    let mut pts: Vec<Point> = m.props.iter().map(|p| Point::new(p.p[0], p.p[1])).collect();
    pts.extend(m.trees.iter().map(|t| Point::new(t.p[0], t.p[1])));
    pts.extend(m.shrubs.iter().filter_map(|s| s.rings.first().and_then(|r| r.first()).map(|q| Point::new(q[0], q[1]))));
    pts.extend(m.surfaces.iter().filter_map(|s| s.rings.first().and_then(|r| r.first()).map(|q| Point::new(q[0], q[1]))));
    pts.extend(m.barriers.iter().filter_map(|b| b.line.first().map(|q| Point::new(q[0], q[1]))));
    // a map fill has not run on (observed only) may have empty yards: only filled maps are judged
    let filled = !m.interiors.is_empty() || m.props.iter().any(|p| !p.filled_by.is_empty()) || m.surfaces.iter().any(|s| !s.filled_by.is_empty());
    if !filled {
        return Ok(c);
    }
    for l in m.lots.iter().filter(|l| lived(m, l, d)) {
        c.tested += 1;
        let lot = poly(&l.rings);
        let built = gx::union_all(&l.buildings.iter().filter_map(|b| m.buildings.get(*b)).map(|b| poly(&b.rings)).collect::<Vec<_>>());
        let yard = gx::minus(&lot, &built);
        if !pts.iter().any(|p| yard.contains(p)) {
            c.failed.push(format!("lot {}", l.id));
        }
    }
    Ok(c)
}

/// the share of lived-in lots with a filled fence is at most `fence_factor` times the share with an
/// observed one, among lots where fences could be observed (the lots that have any barrier observed
/// on the map's whole set of lots)
fn fences(m: &Map, d: &Def) -> Check {
    let mut c = Check { name: "filled fences no commoner than observed ones", tested: 0, failed: vec![], ..Default::default() };
    let lived: Vec<&map::schema::Lot> = m.lots.iter().filter(|l| lived(m, l, d)).collect();
    if lived.is_empty() {
        return c;
    }
    let with = |filled: bool| lived.iter().filter(|l| l.barriers.iter().filter_map(|b| m.barriers.get(*b)).any(|b| b.filled_by.is_empty() != filled)).count() as f64 / lived.len() as f64;
    let (obs, fil) = (with(false), with(true));
    c.tested = 1;
    if obs > 0.0 && fil > obs * d.fence_factor {
        c.failed.push(format!("a share of {fil:.2} of lived-in lots have a filled barrier, {obs:.2} an observed one"));
    }
    c
}
