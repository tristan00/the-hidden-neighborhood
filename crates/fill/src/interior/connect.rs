//! fill/interior/connect: the ways through each interior. Stairs and hatches first (stairs.rs);
//! then on every level the inner doors, a spanning tree grown from the room the front door opens
//! into (on other levels, the rooms the stairs reach), each step the cheapest door on offer: the
//! rarer a door between two kinds of room is in the floor-plan corpus, the dearer. Dead-end kinds
//! (bathrooms) pass no way on while another exists; a dwelling is entered from the shared rooms
//! once. Pairs the corpus often leaves open (kitchen and living room) are joined by an opening in
//! the corpus's share of buildings. Last, the hollows: cavities in the outer walls where their
//! material has one, and a pipe chase from the lowest bathroom to the top level.
//! Values: defs/fill/interior/connect.toml.

use super::{stairs, FloorPlans};
use crate::Ctx;
use anyhow::Result;
use geo::{Contains, Distance, Euclidean, InteriorPoint, MultiPolygon, Point};
use map::gx::{self, P};
use map::layers::{Cavity, InnerDoor, InnerWall, Interior, Level, Stair};
use map::schema::{Building, Pt};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub const NAME: &str = "interior/connect";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoorDef {
    pub sample: f64,
    pub height: f64,
    pub gap: f64,
    pub side: f64,
    pub open_pairs: Vec<[String; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CavityDef {
    pub wall: BTreeMap<String, f64>,
    pub chase: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub dead_end_share: f64,
    pub merge_behind: Vec<String>,
    pub link_like: BTreeMap<String, String>,
    pub door: DoorDef,
    pub stair: stairs::Def,
    pub cavity: CavityDef,
}

impl Def {
    pub fn load() -> Result<Def> {
        map::defs::load("fill/interior/connect")
    }
}

/// where two rooms face each other across a wall: the wall, and the stretch of it (from, to, m)
#[derive(Clone, Debug)]
struct Span {
    a: usize,
    b: usize,
    p: P,
    t: P,
    n: P,
    from: f64,
    to: f64,
}

impl Span {
    fn len(&self) -> f64 {
        self.to - self.from
    }
}

/// counts for the ledger
#[derive(Default)]
struct Tally {
    doors: usize,
    openings: usize,
    unreached: usize,
    stair_gaps: usize,
    stairs: usize,
    cavities: usize,
    through: usize,
    tidied: usize,
}

pub fn run(c: &mut Ctx) -> Result<()> {
    use rayon::prelude::*;
    let d = Def::load()?;
    let fp = FloorPlans::load()?;
    let prog = super::programme::Def::load()?;
    let hall = prog.corridor_kind.clone();
    let mut its = std::mem::take(&mut c.map.interiors);
    let buildings = &c.map.buildings;
    let tallies: Vec<Tally> = its
        .par_iter_mut()
        .map(|it| {
            let mut t = Tally::default();
            let b = &buildings[it.building];
            t.stair_gaps += stairs::place(it, &d.stair, &hall, d.door.sample, fp.door.inner_p50, NAME);
            t.stairs += it.levels.iter().map(|l| l.stairs.len()).sum::<usize>();
            let first = it.levels.iter().position(|l| l.kind == "storey");
            let all: Vec<(usize, Stair)> = it.levels.iter().enumerate().flat_map(|(k, l)| l.stairs.iter().map(move |s| (k, s.clone()))).collect();
            for li in 0..it.levels.len() {
                let sg = stair_ground(&all, li);
                let (tidied, cached_spans, cached_all) = behind_dead_ends(it, li, first, b, &sg, &d, &fp, &prog);
                t.tidied += tidied;
                let roots = roots(it, li, first, b, &sg, cached_all.as_deref(), &d, &fp);
                let lvl = &mut it.levels[li];
                let (doors, unreached, through) = doors(lvl, li, &roots, &sg, cached_spans, cached_all, b, &d, &fp);
                t.through += through;
                t.openings += doors.iter().filter(|x| x.kind == "opening").count();
                t.doors += doors.len();
                t.unreached += unreached;
                lvl.doors = doors;
                t.tidied += fix_pass_through_dead_ends(lvl, &d, &fp, &prog);
            }
            t.cavities += cavities(it, b, &d.cavity);
            t
        })
        .collect();
    let mut t = Tally::default();
    for x in tallies {
        t.doors += x.doors;
        t.openings += x.openings;
        t.unreached += x.unreached;
        t.stair_gaps += x.stair_gaps;
        t.stairs += x.stairs;
        t.cavities += x.cavities;
        t.through += x.through;
        t.tidied += x.tidied;
    }
    c.map.interiors = its;
    c.ledger.infer("interiors: inner doors and openings (fill/interior/connect)", t.doors);
    c.ledger.infer("interiors: openings without a leaf (open plan)", t.openings);
    c.ledger.infer("interiors: stairs and hatches", t.stairs);
    c.ledger.infer("interiors: wall cavities and pipe chases", t.cavities);
    c.ledger.infer("interiors: rooms behind a dead end merged into it or swapped with it", t.tidied);
    if t.unreached > 0 {
        c.ledger.gap("interiors: rooms no door reaches", format!("{}", t.unreached));
    }
    if t.through > 0 {
        c.ledger.gap("interiors: ways that pass through a dwelling (shared halls that do not join up)", format!("{}", t.through));
    }
    if t.stair_gaps > 0 {
        c.ledger.gap("interiors: climbs between levels with no room for a stair", format!("{}", t.stair_gaps));
    }
    Ok(())
}

/// rooms only a dead end (a bathroom) leads to: a small one (a dead-end kind or one of
/// `merge_behind`) becomes part of the dead end; a larger one changes kind with it where each is
/// as big as the corpus's rooms of the other kind (area p10), so the dead end lies at the end of
/// the way; else the way goes through it (left to the door tree). Returns the rooms changed.
#[allow(clippy::too_many_arguments)]
fn behind_dead_ends(it: &mut Interior, li: usize, first: Option<usize>, b: &Building, stair: &MultiPolygon, d: &Def, fp: &FloorPlans, prog: &super::programme::Def) -> (usize, Option<Vec<Span>>, Option<Vec<Span>>) {
    let mut changed = 0;
    let mut tried: BTreeSet<(usize, usize)> = BTreeSet::new();
    let like = |k: &str| d.link_like.get(k).cloned().unwrap_or_else(|| k.to_string());
    let mut cached_spans: Option<Vec<Span>> = None;
    let mut cached_all: Option<Vec<Span>> = None;
    for _ in 0..it.levels[li].rooms.len() {
        let n = it.levels[li].rooms.len();
        if n < 2 {
            return (changed, None, None);
        }
        let (all_spans, cur_spans) = match (cached_all.take(), cached_spans.take()) {
            (Some(a), Some(c)) => (a, c),
            (a_opt, c_opt) => {
                let (a, c) = spans_both(&it.levels[li], stair, d, d.door.sample, fp.door.inner_p50 + 2.0 * d.door.side);
                (a_opt.unwrap_or(a), c_opt.unwrap_or(c))
            }
        };
        let roots = roots(it, li, first, b, stair, Some(&all_spans), d, fp);
        let lvl = &mut it.levels[li];
        let dead = |i: usize| fp.room.get(&like(&lvl.rooms[i].kind)).is_some_and(|r| r.one_door >= d.dead_end_share);
        // count rooms per unit so a multi-room dwelling does not enter via a dead end (bathroom)
        let mut unit_rooms: BTreeMap<usize, usize> = BTreeMap::new();
        for r in &lvl.rooms {
            if let Some(u) = r.unit {
                *unit_rooms.entry(u).or_default() += 1;
            }
        }
        // the rooms reached without passing through a dead end or crossing between dwellings
        let mut reached: BTreeSet<usize> = roots.iter().copied().filter(|r| *r < n).collect();
        let mut q: Vec<usize> = reached.iter().copied().collect();
        while let Some(i) = q.pop() {
            if dead(i) && !roots.contains(&i) {
                continue;
            }
            let ui = lvl.rooms[i].unit;
            for s in cur_spans.iter().filter(|s| s.a == i || s.b == i) {
                let j = if s.a == i { s.b } else { s.a };
                let uj = lvl.rooms[j].unit;
                let ok = match (ui, uj) {
                    (x, y) if x == y => true,
                    (None, Some(u)) => !dead(j) || unit_rooms.get(&u).copied().unwrap_or(0) <= 1,
                    _ => false,
                };
                if ok && reached.insert(j) {
                    q.push(j);
                }
            }
        }
        // also check a dwelling whose only touch to a reached shared hall is a dead-end room:
        // mark that dead-end room as reached so the pair finder below can swap it with an adjacent
        // non-dead room inside the same dwelling
        let mut entry_dead: Vec<usize> = vec![];
        for s in &cur_spans {
            for (from, to) in [(s.a, s.b), (s.b, s.a)] {
                if reached.contains(&from) && lvl.rooms[from].unit.is_none() && !dead(from) && !reached.contains(&to) && dead(to) {
                    if let Some(u) = lvl.rooms[to].unit {
                        if !reached.iter().any(|&r| lvl.rooms[r].unit == Some(u)) {
                            entry_dead.push(to);
                        }
                    }
                }
            }
        }
        for dd in entry_dead {
            reached.insert(dd);
        }
        let pair = cur_spans.iter().find_map(|s| {
            [(s.a, s.b), (s.b, s.a)].into_iter().find(|(dd, x)| reached.contains(dd) && dead(*dd) && !reached.contains(x) && lvl.rooms[*dd].unit == lvl.rooms[*x].unit && !tried.contains(&(*dd, *x)))
        });
        let Some((dd, x)) = pair else { return (changed, Some(cur_spans), Some(all_spans)) };
        tried.insert((dd, x));
        let area = |i: usize| geo::Area::unsigned_area(&gx::poly_of(&lvl.rooms[i].rings));
        let p10 = |k: &str| fp.room.get(&like(k)).map(|r| r.area_p10).unwrap_or(f64::INFINITY);
        let (kd, kx) = (lvl.rooms[dd].kind.clone(), lvl.rooms[x].kind.clone());
        let geom_changed = if dead(x) || d.merge_behind.contains(&kx) {
            let whole = gx::union_all(&[gx::poly_of(&lvl.rooms[dd].rings), gx::poly_of(&lvl.rooms[x].rings)]);
            if whole.0.len() != 1 {
                cached_spans = Some(cur_spans);
                cached_all = Some(all_spans);
                continue;
            }
            lvl.rooms[dd].rings = gx::rings_of(&whole);
            lvl.rooms.remove(x);
            true
        } else if area(dd) >= p10(&kx) && area(x) >= p10(&kd) {
            lvl.rooms[dd].kind = kx.clone();
            lvl.rooms[dd].floor = prog.floor_of(&kx);
            lvl.rooms[x].kind = kd.clone();
            lvl.rooms[x].floor = prog.floor_of(&kd);
            tried.clear();
            cached_spans = Some(cur_spans);
            cached_all = Some(all_spans);
            false
        } else {
            cached_spans = Some(cur_spans);
            cached_all = Some(all_spans);
            continue;
        };
        changed += 1;
        if geom_changed {
            let outline = gx::poly_of(&lvl.outline);
            lvl.walls = super::rooms::walls(&lvl.rooms, &outline).into_iter().map(|w| InnerWall { line: w.to_vec(), thickness: prog.wall, filled_by: super::rooms::NAME.into() }).collect();
        }
    }
    (changed, cached_spans, cached_all)
}

/// the rooms the ways on a level start from: one per connected room component of the level (so a
/// single-part floor joins all its rooms internally, while each disconnected wing of a multi-part
/// or multipolygon building gets its own root). Prefers a door or stair in a shared non-dead-end
/// room, else any door/stair in that component, else the largest shared/non-dead-end room.
#[allow(clippy::too_many_arguments)]
fn roots(it: &Interior, li: usize, first: Option<usize>, b: &Building, stair: &MultiPolygon, pre_all: Option<&[Span]>, d: &Def, fp: &FloorPlans) -> Vec<usize> {
    let lvl = &it.levels[li];
    let n = lvl.rooms.len();
    if n == 0 {
        return vec![];
    }
    let polys: Vec<MultiPolygon> = lvl.rooms.iter().map(|r| gx::poly_of(&r.rings)).collect();
    let areas: Vec<f64> = polys.iter().map(|m| geo::Area::unsigned_area(m)).collect();
    let like = |k: &str| d.link_like.get(k).cloned().unwrap_or_else(|| k.to_string());
    let dead = |i: usize| fp.room.get(&like(&lvl.rooms[i].kind)).is_some_and(|r| r.one_door >= d.dead_end_share);
    let nearest = |p: Pt| -> Option<usize> {
        let q = Point::new(p[0], p[1]);
        (0..n).min_by(|a, c| Euclidean.distance(&polys[*a], &q).total_cmp(&Euclidean.distance(&polys[*c], &q)))
    };
    let mut cands: Vec<usize> = vec![];
    if Some(li) == first {
        for dr in &b.doors {
            if let Some(ri) = nearest(dr.p) {
                if !cands.contains(&ri) {
                    cands.push(ri);
                }
            }
        }
    }
    for (k, l) in it.levels.iter().enumerate() {
        for s in &l.stairs {
            let pt = if k == li { Some(s.from) } else if s.to_level == li { Some(s.to) } else { None };
            if let Some(ri) = pt.and_then(nearest) {
                if !cands.contains(&ri) {
                    cands.push(ri);
                }
            }
        }
    }
    // connected components of rooms across all possible door spans on this level
    let owned_spans;
    let all_spans: &[Span] = match pre_all {
        Some(s) => s,
        None => {
            owned_spans = spans_with(lvl, stair, d, d.door.sample, true);
            &owned_spans
        }
    };
    let mut adj: Vec<Vec<usize>> = vec![vec![]; n];
    for s in all_spans {
        adj[s.a].push(s.b);
        adj[s.b].push(s.a);
    }
    let mut comp = vec![usize::MAX; n];
    let mut n_comps = 0usize;
    for i in 0..n {
        if comp[i] != usize::MAX {
            continue;
        }
        let cid = n_comps;
        n_comps += 1;
        let mut stack = vec![i];
        comp[i] = cid;
        while let Some(u) = stack.pop() {
            for &v in &adj[u] {
                if comp[v] == usize::MAX {
                    comp[v] = cid;
                    stack.push(v);
                }
            }
        }
    }
    let mut out = Vec::with_capacity(n_comps);
    for cid in 0..n_comps {
        let has_shared = (0..n).any(|i| comp[i] == cid && lvl.rooms[i].unit.is_none());
        let pick_best = |pool: &[usize]| -> Option<usize> {
            pool.iter()
                .copied()
                .filter(|&i| comp[i] == cid)
                .max_by(|&a, &c| {
                    let key = |i: usize| (lvl.rooms[i].unit.is_none() || !has_shared, !dead(i), areas[i]);
                    let (sa, da, aa) = key(a);
                    let (sc, dc, ac) = key(c);
                    sa.cmp(&sc).then(da.cmp(&dc)).then(aa.total_cmp(&ac))
                })
        };
        let picked = pick_best(&cands).or_else(|| {
            let members: Vec<usize> = (0..n).filter(|&i| comp[i] == cid).collect();
            pick_best(&members)
        });
        if let Some(r) = picked {
            out.push(r);
        }
    }
    out
}

/// compute both `all_spans` (ignoring stairs, min_len = `min_all`) and `cur_spans` (respecting
/// stairs, min_len = `min_cur`) in a single pass over `lvl.walls`, caching room hits along each wall
fn spans_both(lvl: &Level, li_stairs: &MultiPolygon, d: &Def, min_all: f64, min_cur: f64) -> (Vec<Span>, Vec<Span>) {
    use geo::BoundingRect;
    let polys: Vec<(Option<geo::Rect>, MultiPolygon)> = lvl
        .rooms
        .iter()
        .map(|r| {
            let m = gx::poly_of(&r.rings);
            (m.bounding_rect(), m)
        })
        .collect();
    let stair_bb = (!li_stairs.0.is_empty()).then(|| li_stairs.bounding_rect()).flatten();
    let mut best_all: BTreeMap<(usize, usize), Span> = BTreeMap::new();
    let mut best_cur: BTreeMap<(usize, usize), Span> = BTreeMap::new();
    let mut near: Vec<usize> = Vec::new();
    for w in &lvl.walls {
        let (Some(a0), Some(b0)) = (w.line.first(), w.line.last()) else { continue };
        let (a, e) = (P { x: a0[0], y: a0[1] }, P { x: b0[0], y: b0[1] });
        let l = gx::dist(a, e);
        let t = gx::norm(gx::sub(e, a));
        let n = gx::perp(t);
        let off = w.thickness / 2.0 + d.door.sample / 2.0;
        let wx0 = a.x.min(e.x) - off;
        let wx1 = a.x.max(e.x) + off;
        let wy0 = a.y.min(e.y) - off;
        let wy1 = a.y.max(e.y) + off;
        near.clear();
        for (ri, (bb, _)) in polys.iter().enumerate() {
            if bb.is_some_and(|r| r.max().x >= wx0 && r.min().x <= wx1 && r.max().y >= wy0 && r.min().y <= wy1) {
                near.push(ri);
            }
        }
        if near.len() < 2 {
            continue;
        }
        let room_contains = |ri: usize, q: P| {
            let (bb, m) = &polys[ri];
            bb.is_some_and(|r| q.x >= r.min().x && q.x <= r.max().x && q.y >= r.min().y && q.y <= r.max().y) && m.contains(&Point::from(q))
        };
        let mut last_pos: Option<usize> = None;
        let mut last_neg: Option<usize> = None;
        let room_at = |q: P, hint: &mut Option<usize>| {
            if let Some(ri) = *hint {
                if room_contains(ri, q) {
                    return Some(ri);
                }
            }
            let found = near.iter().copied().find(|&ri| Some(ri) != *hint && room_contains(ri, q));
            *hint = found;
            found
        };
        let wall_hits_stair = stair_bb.is_some_and(|r| r.max().x >= wx0 && r.min().x <= wx1 && r.max().y >= wy0 && r.min().y <= wy1);
        let k = ((l / d.door.sample).ceil() as usize).max(1);
        let step = l / k as f64;
        let mut run_all: Option<Span> = None;
        let mut run_cur: Option<Span> = None;
        let flush = |run: &mut Option<Span>, min_len: f64, best: &mut BTreeMap<(usize, usize), Span>| {
            if let Some(s) = run.take() {
                let key = (s.a.min(s.b), s.a.max(s.b));
                if s.len() >= min_len && best.get(&key).is_none_or(|o| o.len() < s.len()) {
                    best.insert(key, s);
                }
            }
        };
        for j in 0..k {
            let s = (j as f64 + 0.5) * step;
            let q = gx::add(a, gx::mul(t, s));
            let pair_all = match (room_at(gx::add(q, gx::mul(n, off)), &mut last_pos), room_at(gx::sub(q, gx::mul(n, off)), &mut last_neg)) {
                (Some(x), Some(y)) if x != y => Some((x, y)),
                _ => None,
            };
            match (pair_all, &mut run_all) {
                (Some((x, y)), Some(r)) if r.a == x && r.b == y => r.to = s + step / 2.0,
                (Some((x, y)), _) => {
                    flush(&mut run_all, min_all, &mut best_all);
                    run_all = Some(Span { a: x, b: y, p: a, t, n, from: s - step / 2.0, to: s + step / 2.0 });
                }
                (None, _) => flush(&mut run_all, min_all, &mut best_all),
            }
            if stair_bb.is_some() {
                let blocked = wall_hits_stair
                    && stair_bb.is_some_and(|r| q.x >= r.min().x && q.x <= r.max().x && q.y >= r.min().y && q.y <= r.max().y)
                    && li_stairs.contains(&Point::from(q));
                let pair_cur = if blocked { None } else { pair_all };
                match (pair_cur, &mut run_cur) {
                    (Some((x, y)), Some(r)) if r.a == x && r.b == y => r.to = s + step / 2.0,
                    (Some((x, y)), _) => {
                        flush(&mut run_cur, min_cur, &mut best_cur);
                        run_cur = Some(Span { a: x, b: y, p: a, t, n, from: s - step / 2.0, to: s + step / 2.0 });
                    }
                    (None, _) => flush(&mut run_cur, min_cur, &mut best_cur),
                }
            }
        }
        flush(&mut run_all, min_all, &mut best_all);
        if stair_bb.is_some() {
            flush(&mut run_cur, min_cur, &mut best_cur);
        }
    }
    let all_v: Vec<Span> = best_all.into_values().collect();
    let cur_v: Vec<Span> = if stair_bb.is_some() {
        best_cur.into_values().collect()
    } else {
        all_v.iter().filter(|s| s.len() >= min_cur).cloned().collect()
    };
    (all_v, cur_v)
}

/// the stretches of wall where two rooms face each other and a door fits, the longest per pair.
/// `min_len`: minimum stretch length; `ignore_stairs`: fallback when a stair otherwise isolates a room
fn spans_with(lvl: &Level, li_stairs: &MultiPolygon, d: &Def, min_len: f64, ignore_stairs: bool) -> Vec<Span> {
    if ignore_stairs {
        spans_both(lvl, &gx::empty(), d, min_len, min_len).0
    } else {
        spans_both(lvl, li_stairs, d, min_len, min_len).1
    }
}

fn spans(lvl: &Level, li_stairs: &MultiPolygon, d: &Def, width: f64) -> Vec<Span> {
    spans_with(lvl, li_stairs, d, width + 2.0 * d.door.side, false)
}

/// the plan the stairs on and onto this level take up
fn stair_ground(all: &[(usize, Stair)], li: usize) -> MultiPolygon {
    gx::union_all(&all.iter().filter(|(k, s)| *k == li || s.to_level == li).filter(|(_, s)| s.kind == "stair").map(|(_, s)| stairs::footprint(s)).collect::<Vec<_>>())
}

#[allow(clippy::too_many_arguments)]
fn doors(lvl: &Level, li: usize, roots: &[usize], stair: &MultiPolygon, pre_spans: Option<Vec<Span>>, pre_all: Option<Vec<Span>>, b: &Building, d: &Def, fp: &FloorPlans) -> (Vec<InnerDoor>, usize, usize) {
    let n = lvl.rooms.len();
    if n < 2 {
        return (vec![], 0, 0);
    }
    let width = fp.door.inner_p50;
    let mut spans = pre_spans.unwrap_or_else(|| spans(lvl, stair, d, width));
    // if any room would be sealed off by strict jamb margin or stair overlap, add narrow/fallback
    // spans for pairs that have none so every room can be reached
    let mut have_pair: BTreeSet<(usize, usize)> = spans.iter().map(|s| (s.a.min(s.b), s.a.max(s.b))).collect();
    for s in pre_all.unwrap_or_else(|| spans_with(lvl, stair, d, d.door.sample, true)) {
        let key = (s.a.min(s.b), s.a.max(s.b));
        if have_pair.insert(key) {
            spans.push(s);
        }
    }
    let like = |k: &str| d.link_like.get(k).cloned().unwrap_or_else(|| k.to_string());
    let kinds: Vec<String> = lvl.rooms.iter().map(|r| like(&r.kind)).collect();
    let total: f64 = fp.links.values().sum();
    let full_min = width + 2.0 * d.door.side;
    let cost = |s: &Span| -((fp.links(&kinds[s.a], &kinds[s.b]) + 1.0) / (total + 1.0)).ln();
    let entries: f64 = fp.entry.values().sum();
    let entry_cost = |k: &str| -((fp.entry.get(k).copied().unwrap_or_default() + 1.0) / (entries + 1.0)).ln();
    let dead = |i: usize| fp.room.get(&kinds[i]).is_some_and(|r| r.one_door >= d.dead_end_share);
    let units: Vec<Option<usize>> = lvl.rooms.iter().map(|r| r.unit).collect();
    let mut unit_rooms: BTreeMap<usize, usize> = BTreeMap::new();
    for u in units.iter().flatten() {
        *unit_rooms.entry(*u).or_default() += 1;
    }
    let mut reached: BTreeSet<usize> = roots.iter().copied().filter(|r| *r < n).collect();
    let mut entered: BTreeSet<usize> = BTreeSet::new();
    let mut chosen: Vec<&Span> = vec![];
    // grow the tree: full-width spans first (avoiding dead ends, then allowing them), then narrow
    // fallback spans, then allowing a second shared-hall entry into a unit before ever crossing
    // directly between two dwellings
    let mut through_dwelling = 0;
    for (allow_narrow, through_dead, multi_entry, cross_unit) in [
        (false, false, false, false),
        (true, false, false, false),
        (false, true, false, false),
        (true, true, false, false),
        (true, true, true, false),
        (true, true, true, true),
    ] {
        loop {
            let mut best: Option<(f64, &Span, usize)> = None;
            for s in &spans {
                if !allow_narrow && s.len() < full_min {
                    continue;
                }
                for (from, to) in [(s.a, s.b), (s.b, s.a)] {
                    if !reached.contains(&from) || reached.contains(&to) {
                        continue;
                    }
                    if dead(from) && !roots.contains(&from) && !through_dead {
                        continue;
                    }
                    // never enter a multi-room dwelling through a dead-end room (bathroom) while
                    // through_dead is false, so the bathroom keeps a single door
                    if !through_dead && units[from].is_none() && dead(to) {
                        if let Some(u) = units[to] {
                            if unit_rooms.get(&u).copied().unwrap_or(0) > 1 {
                                continue;
                            }
                        }
                    }
                    let ok = match (units[from], units[to]) {
                        (x, y) if x == y => true,
                        (None, Some(u)) => !entered.contains(&u) || multi_entry,
                        _ => cross_unit,
                    };
                    // into a dwelling from the shared rooms: as dear as the corpus's entrance doors
                    // into that kind of room are rare
                    let c = cost(s) + if units[from].is_none() && units[to].is_some() { entry_cost(&kinds[to]) } else { 0.0 };
                    if ok && best.is_none_or(|(b, _, _)| c < b) {
                        best = Some((c, s, to));
                    }
                }
            }
            let Some((_, s, to)) = best else { break };
            if units[s.a] != units[s.b] {
                through_dwelling += (units[s.a].is_some() && units[s.b].is_some() || units[to].is_none() || units[to].is_some_and(|u| entered.contains(&u))) as usize;
                entered.extend(units[to]);
            }
            reached.insert(to);
            chosen.push(s);
        }
    }
    // pairs the corpus leaves open: an opening, on the tree's door or added beside it
    let open = |s: &Span| -> bool {
        d.door.open_pairs.iter().any(|[x, y]| {
            let (ka, kb) = (&lvl.rooms[s.a].kind, &lvl.rooms[s.b].kind);
            ((ka == x && kb == y) || (ka == y && kb == x)) && units[s.a] == units[s.b] && fp.room.get(x).is_some_and(|r| super::draw(b, &format!("open.{li}.{}.{}", s.a.min(s.b), s.a.max(s.b))) < r.no_door)
        })
    };
    let mut out: Vec<InnerDoor> = vec![];
    let mut put = |s: &Span, opening: bool| {
        let w = if opening { (s.len() - 2.0 * d.door.side).max(s.len().min(width)) } else { width.min(s.len()) };
        let mid = gx::add(s.p, gx::mul(s.t, (s.from + s.to) / 2.0));
        out.push(InnerDoor { p: gx::round_pt(mid), dir: [s.n.x, s.n.y], width: w, kind: if opening { "opening" } else { "door" }.into(), rooms: vec![s.a, s.b], height: d.door.height, gap: if opening { 0.0 } else { d.door.gap }, filled_by: NAME.into() });
    };
    for s in &chosen {
        put(s, open(s));
    }
    for s in spans.iter().filter(|s| s.len() >= full_min && !chosen.iter().any(|c| std::ptr::eq(*c, *s)) && open(s)) {
        put(s, true);
    }
    (out, n - reached.len(), through_dwelling)
}

/// after the door spanning tree is built, any dead-end room kind (e.g. a bathroom) that ended up
/// as an internal pass-through node (`degree >= 2`) swaps its kind with a degree-1 leaf room of
/// the same dwelling if one fits, else becomes a hallway so no route runs through a bathroom
fn fix_pass_through_dead_ends(lvl: &mut Level, d: &Def, fp: &FloorPlans, prog: &super::programme::Def) -> usize {
    let n = lvl.rooms.len();
    if n < 2 {
        return 0;
    }
    let mut deg = vec![0usize; n];
    for dr in &lvl.doors {
        for &ri in &dr.rooms {
            if ri < n {
                deg[ri] += 1;
            }
        }
    }
    let like = |k: &str| d.link_like.get(k).cloned().unwrap_or_else(|| k.to_string());
    let is_dead = |k: &str| fp.room.get(&like(k)).is_some_and(|r| r.one_door >= d.dead_end_share);
    let p10 = |k: &str| fp.room.get(&like(k)).map(|r| r.area_p10).unwrap_or(f64::INFINITY);
    let areas: Vec<f64> = lvl.rooms.iter().map(|r| geo::Area::unsigned_area(&gx::poly_of(&r.rings))).collect();
    let mut fixed = 0;
    for i in 0..n {
        if deg[i] <= 1 || !is_dead(&lvl.rooms[i].kind) {
            continue;
        }
        let kd = lvl.rooms[i].kind.clone();
        let ui = lvl.rooms[i].unit;
        // prefer relocating the dead-end room to a degree-1 leaf of the same dwelling
        let leaf = (0..n)
            .filter(|&j| j != i && lvl.rooms[j].unit == ui && deg[j] == 1 && !is_dead(&lvl.rooms[j].kind) && areas[j] >= p10(&kd))
            .min_by(|&a, &c| areas[a].total_cmp(&areas[c]));
        if let Some(j) = leaf {
            let kj = lvl.rooms[j].kind.clone();
            if areas[i] >= p10(&kj) {
                lvl.rooms[i].kind = kj.clone();
                lvl.rooms[i].floor = prog.floor_of(&kj);
            } else {
                lvl.rooms[i].kind = prog.corridor_kind.clone();
                lvl.rooms[i].floor = prog.floor_of(&prog.corridor_kind);
            }
            lvl.rooms[j].kind = kd.clone();
            lvl.rooms[j].floor = prog.floor_of(&kd);
        } else {
            lvl.rooms[i].kind = prog.corridor_kind.clone();
            lvl.rooms[i].floor = prog.floor_of(&prog.corridor_kind);
        }
        fixed += 1;
    }
    fixed
}

/// wall cavities along the outer walls of each storey where the wall material has one; a pipe
/// chase from the lowest bathroom up to the top level
fn cavities(it: &mut Interior, b: &Building, d: &CavityDef) -> usize {
    let mut n = 0;
    let top = it.levels.len().saturating_sub(1);
    if let Some(w) = d.wall.get(&b.wall_material) {
        for l in it.levels.iter_mut().filter(|l| l.kind == "storey") {
            for ring in &l.outline {
                l.cavities.push(Cavity { kind: "wall_cavity".into(), line: ring.clone(), width: *w, to_level: None, filled_by: NAME.into() });
                n += 1;
            }
        }
    }
    let bath = it.levels.iter().position(|l| l.kind == "storey" && l.rooms.iter().any(|r| r.kind == "bathroom"));
    if let Some(li) = bath.filter(|li| *li < top) {
        let lvl = &mut it.levels[li];
        if let Some(p) = lvl.rooms.iter().find(|r| r.kind == "bathroom").and_then(|r| gx::poly_of(&r.rings).interior_point()) {
            lvl.cavities.push(Cavity { kind: "chase".into(), line: vec![[p.x(), p.y()]], width: d.chase, to_level: Some(top), filled_by: NAME.into() });
            n += 1;
        }
    }
    n
}
