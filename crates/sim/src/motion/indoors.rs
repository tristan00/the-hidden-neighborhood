
use super::judge::{judge, Grip, LinkKind};
use super::reach::{reachable_roofs, GroundReach, Grid};
use super::traits::Traits;
use super::world::World3D;
use crate::map::{roof_height, Interior, LevelKind, MapData, Passage, PassageKind, Vec2, GRASS_TOP};
use std::collections::VecDeque;

const ENTRY_REACH_M: f32 = 0.8;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IndoorReach {
    pub building: usize,
    pub entries: Vec<PassageKind>,
    pub rooms: usize,
    pub rooms_total: usize,
    pub levels: Vec<LevelKind>,
    pub hidden: usize,
    pub stashes: usize,
    pub stashes_total: usize,
}

impl IndoorReach {
    pub fn entered(&self) -> bool {
        !self.entries.is_empty()
    }
}

fn overlap(a0: f32, a1: f32, b0: f32, b1: f32) -> bool {
    a0 <= b1 + 1e-3 && b0 <= a1 + 1e-3
}

fn samples(ps: &Passage) -> Vec<(Vec2, f32)> {
    let n = ((ps.length() / 0.15).ceil() as usize).clamp(2, 60);
    let (dx, dy) = (ps.b.x - ps.a.x, ps.b.y - ps.a.y);
    let l = dx.hypot(dy).max(1e-6);
    let (nx, ny) = (-dy / l * ps.half_width_m * 0.8, dx / l * ps.half_width_m * 0.8);
    let mut v = Vec::new();
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let c = Vec2::new(ps.a.x + dx * t, ps.a.y + dy * t);
        for k in [-1.0, 0.0, 1.0] {
            v.push((Vec2::new(c.x + nx * k, c.y + ny * k), t));
        }
    }
    v
}

fn graph(world: &World3D, t: &Traits, bi: usize, it: &Interior) -> (Vec<Vec<usize>>, Vec<bool>) {
    let map = world.map();
    let b = &map.buildings[bi];
    let nr = it.rooms.len();
    let n = nr + it.passages.len();
    let mut adj = vec![Vec::new(); n];
    let fits: Vec<bool> = it.passages.iter().map(|ps| world.passage_fits(t, ps)).collect();
    let hop = t.hop_up_m();
    let climbs = judge(t, &LinkKind::Climb { grip: Grip::Rough }).allowed();
    let samp: Vec<Vec<(Vec2, f32)>> = it.passages.iter().map(samples).collect();
    for (ri, rm) in it.rooms.iter().enumerate() {
        let l = it.levels[rm.level as usize];
        for (pi, ps) in it.passages.iter().enumerate() {
            if !fits[pi] {
                continue;
            }
            let top = ps.bottom_z + ps.rise_m.max(0.0) + ps.headroom_m;
            let bot = ps.bottom_z + ps.rise_m.min(0.0);
            if !overlap(bot, top, l.floor_z, l.ceiling_z) {
                continue;
            }
            let shaft = ps.kind.is_shaft();
            let mut up = false;
            let mut down = false;
            for &(q, tq) in &samp[pi] {
                if !crate::map::point_in_polygon(q, &rm.outline) || !it.on_floor(b, rm.level as usize, q) {
                    continue;
                }
                let f = ps.floor_at(tq);
                if shaft {
                    if climbs || (f - l.floor_z).abs() < 0.3 {
                        up = true;
                        down = true;
                    } else if f < l.floor_z {
                        down = true;
                    }
                } else {
                    if f - l.floor_z <= hop + 1e-3 && f + ps.headroom_m >= l.floor_z {
                        up = true;
                    }
                    if f + ps.headroom_m >= l.floor_z {
                        down = true;
                    }
                }
            }
            if up {
                adj[ri].push(nr + pi);
            }
            if down {
                adj[nr + pi].push(ri);
            }
        }
    }
    for i in 0..nr {
        for j in 0..nr {
            if i == j || it.rooms[i].level != it.rooms[j].level {
                continue;
            }
            let o = &it.rooms[i].outline;
            let li = it.rooms[i].level as usize;
            let k = o.len();
            let meets = (0..k).any(|e| {
                let (a, c) = (o[e], o[(e + 1) % k]);
                (1..8).any(|s| {
                    let f = s as f32 / 8.0;
                    let q = Vec2::new(a.x + (c.x - a.x) * f, a.y + (c.y - a.y) * f);
                    crate::map::point_in_polygon(q, &it.rooms[j].outline) || crate::map::dist_to_boundary(&it.rooms[j].outline, q) < 0.02
                }) && (1..8).any(|s| {
                    let f = s as f32 / 8.0;
                    let q = Vec2::new(a.x + (c.x - a.x) * f, a.y + (c.y - a.y) * f);
                    (crate::map::point_in_polygon(q, &it.rooms[j].outline) || crate::map::dist_to_boundary(&it.rooms[j].outline, q) < 0.02) && it.on_floor(b, li, q)
                })
            });
            if meets {
                adj[i].push(j);
            }
        }
    }
    for (pi, p) in it.passages.iter().enumerate() {
        if !fits[pi] {
            continue;
        }
        for (qi, q) in it.passages.iter().enumerate() {
            if pi == qi || !fits[qi] {
                continue;
            }
            let joins = samp[pi].iter().any(|&(pt, tp)| {
                let Some(tq) = q.along(pt) else { return false };
                let (fp, fq) = (p.floor_at(tp), q.floor_at(tq));
                overlap(fp, fp + p.headroom_m, fq, fq + q.headroom_m) && (fq - fp <= hop + 1e-3 || (q.kind.is_shaft() && climbs) || fq < fp + 0.05)
            });
            if joins {
                adj[nr + pi].push(nr + qi);
            }
        }
    }
    (adj, fits)
}

pub fn reach_into(world: &World3D, t: &Traits, bi: usize, ground: &GroundReach, roofs: &[bool]) -> IndoorReach {
    let map = world.map();
    let mut r = IndoorReach { building: bi, ..Default::default() };
    let Some(it) = map.interior_of(bi) else { return r };
    r.rooms_total = it.rooms.len();
    r.stashes_total = it.stashes.len();
    let b = &map.buildings[bi];
    let (adj, fits) = graph(world, t, bi, it);
    let nr = it.rooms.len();
    let climbs = judge(t, &LinkKind::Climb { grip: Grip::Rough }).allowed();
    let mut seen = vec![false; adj.len()];
    let mut q = VecDeque::new();
    for (pi, ps) in it.passages.iter().enumerate() {
        if !ps.kind.is_entry() || !fits[pi] {
            continue;
        }
        let through_roof = ps.top_z() >= roof_height(b, ps.centre()) - 0.01 && ps.kind.is_shaft();
        let ok = if through_roof {
            roofs.get(bi).copied().unwrap_or(false) && climbs
        } else {
            ground.near(ps.a, ENTRY_REACH_M) && ps.bottom_z - map.ground_height(ps.a) - GRASS_TOP <= t.hop_up_m() + 1e-3
        };
        if ok {
            r.entries.push(ps.kind);
            if !seen[nr + pi] {
                seen[nr + pi] = true;
                q.push_back(nr + pi);
            }
        }
    }
    while let Some(n) = q.pop_front() {
        for &m in &adj[n] {
            if !seen[m] {
                seen[m] = true;
                q.push_back(m);
            }
        }
    }
    let mut levels: Vec<usize> = Vec::new();
    for (ri, rm) in it.rooms.iter().enumerate() {
        if seen[ri] {
            r.rooms += 1;
            if !levels.contains(&(rm.level as usize)) {
                levels.push(rm.level as usize);
            }
        }
    }
    levels.sort_unstable();
    for li in levels {
        let k = it.levels[li].kind;
        if !r.levels.contains(&k) {
            r.levels.push(k);
        }
    }
    r.hidden = it.passages.iter().enumerate().filter(|(pi, ps)| seen[nr + pi] && ps.kind.is_hidden()).count();
    r.stashes = it
        .stashes
        .iter()
        .filter(|s| it.rooms.iter().enumerate().any(|(ri, rm)| seen[ri] && rm.level == s.level && crate::map::point_in_polygon(s.pos, &rm.outline)))
        .count();
    r
}

pub fn indoor_reach(map: &MapData, t: &Traits) -> Vec<IndoorReach> {
    let world = World3D::build(map);
    let grid = Grid::build(&world);
    let ground = GroundReach::flood(&grid, t, map.spawn);
    let roofs = reachable_roofs(&world, t, &ground);
    (0..map.buildings.len()).filter(|&bi| map.interior_of(bi).is_some()).map(|bi| reach_into(&world, t, bi, &ground, &roofs)).collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IndoorSummary {
    pub buildings: usize,
    pub entered: usize,
    pub homes_entered: usize,
    pub homes: usize,
    pub rooms: usize,
    pub stashes: usize,
    pub hidden: usize,
    pub below: usize,
    pub attic: usize,
    pub by_entry: Vec<(&'static str, usize)>,
}

pub fn summarise(map: &MapData, reach: &[IndoorReach]) -> IndoorSummary {
    use crate::map::BuildingKind;
    let mut s = IndoorSummary { buildings: reach.len(), ..Default::default() };
    for r in reach {
        let home = matches!(map.buildings[r.building].kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments);
        s.homes += home as usize;
        if !r.entered() {
            continue;
        }
        s.entered += 1;
        s.homes_entered += home as usize;
        s.rooms += r.rooms;
        s.stashes += r.stashes;
        s.hidden += r.hidden;
        s.below += r.levels.iter().any(|l| matches!(l, LevelKind::Basement | LevelKind::Crawlspace)) as usize;
        s.attic += r.levels.contains(&LevelKind::Attic) as usize;
        for e in &r.entries {
            match s.by_entry.iter_mut().find(|(n, _)| *n == e.name()) {
                Some(x) => x.1 += 1,
                None => s.by_entry.push((e.name(), 1)),
            }
        }
    }
    s
}
