//! Room anchors, for furniture inside the interiors `fill/interior` made: `room_wall` (the middle of
//! the longest stretch of a room's walls clear of its doors, facing into the room), `room_opposite`
//! (across the room from that, facing back), `room_centre` (the room's middle, facing as its wall
//! site does), `room_corner` (each inner corner of the room, facing in along the bisector),
//! `room_grid` (a grid `dx` by `dy` m over the room, `margin` m in from its walls, facing as the
//! wall site). A row's share is the share of these sites that get one. Options: `clear` (m) kept
//! free on each side of a door; `large` (m²): rooms at least this big are tagged `large = yes`;
//! `run` (m): rooms whose wall site stands on a stretch at least this long are tagged `fits = yes`.

use super::{Args, Host, Shape, Site, Sites};
use crate::common::{centroid, line, p, ring_area};
use geo::Contains;
use map::gx::{self, P};
use map::layers::{Interior, Level, Room};
use map::schema::Map;

/// the stretch of a room's wall a wall site stands on: its middle, the inward normal, its length
fn wall_of(ring: &[P], doors: &[P], clear: f64) -> Option<(P, P, f64)> {
    let ccw = ring_area(ring) > 0.0;
    let mut best: Option<(P, P, f64)> = None;
    for w in ring.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = gx::dist(a, b);
        if len <= 0.0 {
            continue;
        }
        let u = gx::norm(gx::sub(b, a));
        let n = if ccw { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
        // the spans kept clear of the doors whose clear space reaches this edge, along it
        let mut cut: Vec<(f64, f64)> = doors
            .iter()
            .filter(|d| gx::seg_dist(**d, a, b) < clear)
            .map(|d| {
                let s = gx::dot(gx::sub(*d, a), u);
                (s - clear, s + clear)
            })
            .collect();
        cut.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut from = 0.0;
        for (lo, hi) in cut.into_iter().chain([(len, len)]) {
            let run = lo.min(len) - from;
            if run > 0.0 && best.is_none_or(|x| run > x.2) {
                best = Some((gx::add(a, gx::mul(u, from + run * 0.5)), n, run));
            }
            from = from.max(hi);
        }
    }
    best
}

/// how far a ray from `q` along `dir` runs inside the ring before it meets a wall
fn depth(ring: &[P], q: P, dir: P) -> f64 {
    let mut t_min = f64::INFINITY;
    for w in ring.windows(2) {
        let (a, b) = (w[0], w[1]);
        let e = gx::sub(b, a);
        let den = gx::cross(dir, e);
        if den.abs() <= f64::EPSILON {
            continue;
        }
        let d = gx::sub(a, q);
        let t = gx::cross(d, e) / den;
        let s = gx::cross(d, dir) / den;
        if t > 0.0 && (0.0..=1.0).contains(&s) {
            t_min = t_min.min(t);
        }
    }
    if t_min.is_finite() { t_min } else { 0.0 }
}

#[allow(clippy::too_many_arguments)]
fn tags(s: Site, m: &Map, it: &Interior, lvl: &Level, room: &Room, area: f64, large: f64, fits: bool) -> Site {
    let b = &m.buildings[it.building];
    s.tag("kind", room.kind.clone())
        .tag("level", lvl.kind.clone())
        .tag("class", b.class.clone())
        .tag("use", b.use_.clone())
        .tag("category", b.business.first().map(|x| x.category.clone()).unwrap_or_default())
        .tag("unit", if room.unit.is_some() { "yes" } else { "no" })
        .tag("large", if area >= large { "yes" } else { "no" })
        .tag("fits", if fits { "yes" } else { "no" })
}

pub fn sites(m: &Map, a: &Args) -> Option<Sites> {
    if !matches!(a.name, "room_wall" | "room_opposite" | "room_centre" | "room_corner" | "room_grid") {
        return None;
    }
    let clear = a.f("clear").unwrap_or(0.0);
    let large = a.f("large").unwrap_or(f64::INFINITY);
    let run = a.f("run").unwrap_or(0.0);
    let extra_when = a.when.is_some_and(|w| w.keys().any(|k| !matches!(k.as_str(), "kind" | "level" | "class" | "use" | "category" | "unit" | "large" | "fits")));
    let need_tags = a.need_tags || a.when.is_none() || extra_when;
    // deterministic per-interior group offsets so parallel iteration matches sequential group IDs
    let mut group_starts = Vec::with_capacity(m.interiors.len());
    let mut total_groups = 0usize;
    for it in &m.interiors {
        group_starts.push(total_groups);
        total_groups += it.levels.iter().map(|lvl| lvl.rooms.iter().filter(|r| r.rings.first().is_some_and(|ring| ring.len() >= 4)).count()).sum::<usize>();
    }
    use rayon::prelude::*;
    let per_int: Vec<Vec<Site>> = m
        .interiors
        .par_iter()
        .enumerate()
        .map(|(ii, it)| {
            let mut list = vec![];
            let mut group = group_starts[ii];
            let b = &m.buildings[it.building];
            let category = b.business.first().map(|x| x.category.as_str()).unwrap_or("");
            let b_ok = a.allows("class", &b.class) && a.allows("use", &b.use_) && a.allows("category", category);
            if !b_ok {
                return list;
            }
            let outer_doors: Vec<P> = b.doors.iter().map(|d| p(d.p)).collect();
            for (li, lvl) in it.levels.iter().enumerate() {
                let l_ok = a.allows("level", &lvl.kind);
                if !l_ok {
                    group += lvl.rooms.iter().filter(|r| r.rings.first().is_some_and(|ring| ring.len() >= 4)).count();
                    continue;
                }
                let z = b.base + lvl.z;
                // pre-group doors by room index once per level instead of scanning all doors per room
                let mut room_doors: Vec<Vec<P>> = vec![vec![]; lvl.rooms.len()];
                for d in &lvl.doors {
                    let dp = p(d.p);
                    for &ri in &d.rooms {
                        if let Some(slot) = room_doors.get_mut(ri) {
                            slot.push(dp);
                        }
                    }
                }
                for (ri, room) in lvl.rooms.iter().enumerate() {
                    if room.rings.first().is_none_or(|r| r.len() < 4) {
                        continue;
                    }
                    let g = group;
                    group += 1;
                    let unit_str = if room.unit.is_some() { "yes" } else { "no" };
                    if !a.allows("kind", &room.kind) || !a.allows("unit", unit_str) {
                        continue;
                    }
                    let ring = line(&room.rings[0]);
                    let area = ring_area(&ring).abs();
                    let large_str = if area >= large { "yes" } else { "no" };
                    if !a.allows("large", large_str) {
                        continue;
                    }
                    let mut doors = std::mem::take(&mut room_doors[ri]);
                    doors.extend(outer_doors.iter().copied());
                    let host = Host::Room { interior: ii, level: li, room: ri };
                    let wall = wall_of(&ring, &doors, clear);
                    let fits = wall.is_some_and(|w| w.2 >= run);
                    let fits_str = if fits { "yes" } else { "no" };
                    if !a.allows("fits", fits_str) {
                        continue;
                    }
                    let mut put = |q: P, dir: P| {
                        let base = Site::new(gx::add(q, gx::mul(dir, a.offset)), dir, g, 1.0);
                        let mut s = if need_tags { tags(base, m, it, lvl, room, area, large, fits) } else { base };
                        if extra_when && a.when.is_some_and(|w| !super::selects(&s, w)) {
                            return;
                        }
                        s.z = z;
                        s.host = host;
                        list.push(s);
                    };
                    match a.name {
                        "room_wall" => {
                            if let Some((q, n, _)) = wall {
                                put(q, n);
                            }
                        }
                        "room_opposite" => {
                            if let Some((q, n, _)) = wall {
                                let far = depth(&ring, q, n);
                                if far > a.offset * 2.0 {
                                    put(gx::add(q, gx::mul(n, far)), gx::mul(n, -1.0));
                                }
                            }
                        }
                        "room_centre" => {
                            let dir = wall.map(|w| w.1).unwrap_or(P { x: 1.0, y: 0.0 });
                            put(centroid(&ring), dir);
                        }
                        "room_grid" => {
                            let (dx, dy, margin) = (a.f("dx").unwrap_or(0.0), a.f("dy").unwrap_or(0.0), a.f("margin").unwrap_or(0.0));
                            let v = wall.map(|w| w.1).unwrap_or(P { x: 1.0, y: 0.0 });
                            let u = gx::perp(v);
                            if dx <= 0.0 || dy <= 0.0 {
                                continue;
                            }
                            let o = ring[0];
                            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
                            for q in &ring {
                                let d = gx::sub(*q, o);
                                for (k, ax) in [u, v].iter().enumerate() {
                                    lo[k] = lo[k].min(gx::dot(d, *ax));
                                    hi[k] = hi[k].max(gx::dot(d, *ax));
                                }
                            }
                            let poly = gx::poly_of(&room.rings);
                            let clear_of_walls = |q: P| poly.contains(&geo::Point::from(q)) && ring.windows(2).all(|w| gx::seg_dist(q, w[0], w[1]) >= margin);
                            let mut y = lo[1] + margin + dy * 0.5;
                            while y <= hi[1] - margin - dy * 0.5 {
                                let mut x = lo[0] + margin + dx * 0.5;
                                while x <= hi[0] - margin - dx * 0.5 {
                                    let q = gx::add(o, gx::add(gx::mul(u, x), gx::mul(v, y)));
                                    if clear_of_walls(q) {
                                        put(q, v);
                                    }
                                    x += dx;
                                }
                                y += dy;
                            }
                        }
                        _ => {
                            let n = ring.len() - 1;
                            let ccw = ring_area(&ring) > 0.0;
                            for k in 0..n {
                                let (prev, v, next) = (ring[(k + n - 1) % n], ring[k], ring[k + 1]);
                                let (u0, u1) = (gx::norm(gx::sub(v, prev)), gx::norm(gx::sub(next, v)));
                                // inner corners of the room only: the ring turns the way it winds
                                if (gx::cross(u0, u1) > 0.0) != ccw {
                                    continue;
                                }
                                put(v, gx::norm(gx::sub(u1, u0)));
                            }
                        }
                    }
                }
            }
            list
        })
        .collect();
    let total_len: usize = per_int.iter().map(Vec::len).sum();
    let mut list = Vec::with_capacity(total_len);
    for mut chunk in per_int {
        list.append(&mut chunk);
    }
    Some(Sites { shape: Shape::Point, list })
}
