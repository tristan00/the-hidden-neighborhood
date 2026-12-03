
use super::judge::{judge, Grip, LinkKind};
use super::traits::Traits;
use super::world::World3D;
use crate::map::{Interior, Passage, PassageKind, Vec2, GRASS_TOP};

const STEP_M: f32 = 0.2;
const APPROACH_M: f32 = 1.2;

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

fn spread(adj: &[Vec<usize>], nr: usize, starts: &[usize], climb: impl Fn(usize) -> u32, done: impl Fn(usize) -> bool) -> (Vec<Option<usize>>, Option<usize>) {
    let mut prev: Vec<Option<usize>> = vec![None; adj.len()];
    let mut cost = vec![u32::MAX; adj.len()];
    let mut heap = std::collections::BinaryHeap::new();
    for n in starts {
        prev[*n] = Some(*n);
        cost[*n] = climb(*n);
        heap.push((std::cmp::Reverse(cost[*n]), *n));
    }
    while let Some((std::cmp::Reverse(c), n)) = heap.pop() {
        if c > cost[n] {
            continue;
        }
        if done(n) {
            return (prev, Some(n));
        }
        for &m in adj[n].iter().filter(|m| n >= nr || **m >= nr) {
            if c + 10 + climb(m) < cost[m] {
                cost[m] = c + 10 + climb(m);
                prev[m] = Some(n);
                heap.push((std::cmp::Reverse(cost[m]), m));
            }
        }
    }
    (prev, None)
}

fn climb_of<'a>(world: &'a World3D, it: &'a Interior) -> impl Fn(usize) -> u32 + 'a {
    let nr = it.rooms.len();
    move |n| it.passages.get(n.wrapping_sub(nr)).filter(|ps| ps.kind.is_entry()).map_or(0, |ps| ((ps.bottom_z - world.map().ground_height(ps.a)).max(0.0) * 30.0) as u32)
}

fn doors(world: &World3D, t: &Traits, it: &Interior, adj: &[Vec<usize>], fits: &[bool]) -> Vec<usize> {
    let (map, nr) = (world.map(), it.rooms.len());
    let wall = &map.buildings[it.building as usize].wall;
    let climbs = judge(t, &LinkKind::Climb { grip: if wall.is_rough() { Grip::Rough } else { Grip::Smooth } }).allowed();
    let ground = |ps: &Passage| ps.kind.is_entry() && !ps.kind.is_shaft() && (climbs || ps.bottom_z - map.ground_height(ps.a) - GRASS_TOP <= t.step_up_m() + 1e-3);
    (0..it.passages.len()).filter(|pi| fits[*pi] && ground(&it.passages[*pi]) && adj[..nr].iter().any(|a| a.contains(&(nr + pi)))).map(|pi| nr + pi).collect()
}

pub fn ways_in<'a>(world: &'a World3D, t: &Traits, bi: usize) -> Vec<&'a Passage> {
    let Some(it) = world.map().interior_of(bi) else { return Vec::new() };
    let (adj, fits) = graph(world, t, bi, it);
    doors(world, t, it, &adj, &fits).into_iter().map(|n| &it.passages[n - it.rooms.len()]).collect()
}

pub fn rooms_within(world: &World3D, t: &Traits, bi: usize) -> Vec<usize> {
    let Some(it) = world.map().interior_of(bi) else { return Vec::new() };
    let (adj, fits) = graph(world, t, bi, it);
    let (prev, _) = spread(&adj, it.rooms.len(), &doors(world, t, it, &adj, &fits), climb_of(world, it), |_| false);
    (0..it.rooms.len()).filter(|r| prev[*r].is_some()).collect()
}

pub fn route(world: &World3D, t: &Traits, bi: usize, from: Option<(Vec2, usize)>, to: Option<(Vec2, usize)>) -> Option<Vec<(Vec2, f32)>> {
    let it = world.map().interior_of(bi)?;
    let (adj, fits) = graph(world, t, bi, it);
    let nr = it.rooms.len();
    let room = |(p, level): (Vec2, usize)| it.rooms.iter().position(|r| r.level as usize == level && crate::map::point_in_polygon(p, &r.outline));
    let ways = doors(world, t, it, &adj, &fits);
    let goal = match to {
        Some(g) => Some(room(g)?),
        None => None,
    };
    let starts = match from {
        Some(f) => vec![room(f)?],
        None => ways.clone(),
    };
    let (prev, end) = spread(&adj, nr, &starts, climb_of(world, it), |n| goal.map_or(ways.contains(&n), |g| g == n));
    let mut nodes = vec![end?];
    while prev[nodes[nodes.len() - 1]] != Some(nodes[nodes.len() - 1]) {
        nodes.push(prev[nodes[nodes.len() - 1]]?);
    }
    let b = &world.map().buildings[bi];
    let mut out: Vec<(Vec2, f32)> = Vec::new();
    let mut last: Option<(Vec2, Option<usize>)> = from.map(|f| (f.0, Some(f.1)));
    let around = |out: &mut Vec<(Vec2, f32)>, li: usize, p: Vec2, q: Vec2| out.extend(walk(it, b, li, &fits, p, q).into_iter().map(|c| (c, it.levels[li].floor_z)));
    for n in nodes.into_iter().rev() {
        if n < nr {
            last = last.map(|(p, _)| (p, Some(it.rooms[n].level as usize)));
            continue;
        }
        let ps = &it.passages[n - nr];
        let far = |p: Vec2| last.map_or(0.0, |(l, _)| (p.x - l.x).hypot(p.y - l.y));
        let ends = if far(ps.a) <= far(ps.b) { [(ps.a, ps.floor_at(0.0)), (ps.b, ps.floor_at(1.0))] } else { [(ps.b, ps.floor_at(1.0)), (ps.a, ps.floor_at(0.0))] };
        if let Some((p, Some(li))) = last {
            around(&mut out, li, p, ends[0].0);
        }
        out.extend(ends);
        last = Some((ends[1].0, None));
    }
    if let (Some((p, _)), Some((g, li))) = (last, to) {
        around(&mut out, li, p, g);
        out.push((g, it.levels[li].floor_z));
    }
    let clear = |a: Vec2, b: Vec2| {
        let d = (a.x - b.x).hypot(a.y - b.y).max(1e-3);
        let p = Vec2::new(a.x + (a.x - b.x) / d * APPROACH_M, a.y + (a.y - b.y) / d * APPROACH_M);
        (p, world.map().ground_height(p))
    };
    if from.is_none() && out.len() >= 2 {
        out.insert(0, clear(out[0].0, out[1].0));
    }
    if to.is_none() && out.len() >= 2 {
        out.push(clear(out[out.len() - 1].0, out[out.len() - 2].0));
    }
    Some(out)
}

fn walk(it: &Interior, b: &crate::map::Building, li: usize, fits: &[bool], from: Vec2, to: Vec2) -> Vec<Vec2> {
    let (lo, hi) = crate::map::bbox(&b.footprint);
    let (w, h) = (((hi.x - lo.x) / STEP_M) as usize + 1, ((hi.y - lo.y) / STEP_M) as usize + 1);
    let at = |i: usize| Vec2::new(lo.x + ((i % w) as f32 + 0.5) * STEP_M, lo.y + ((i / w) as f32 + 0.5) * STEP_M);
    let floor = it.levels[li].floor_z;
    let touches = |ps: &Passage| (ps.floor_at(0.0) - floor).abs() < 0.3 || (ps.floor_at(1.0) - floor).abs() < 0.3;
    let open = |p: Vec2| {
        let stair = it.passages.iter().any(|ps| ps.kind == PassageKind::Stair && touches(ps) && ps.along(p).is_some());
        let door = it.passages.iter().zip(fits).any(|(ps, f)| *f && ps.kind != PassageKind::Stair && ps.contains(p, floor + 0.01));
        !stair && (door || it.on_floor(b, li, p) && it.furniture_at(li, p).is_none_or(|f| f.kind.open_under()))
    };
    let bare: Vec<bool> = (0..w * h).map(|i| open(at(i))).collect();
    let ring = |i: usize| [i + 1, i.wrapping_sub(1), i + w, i.wrapping_sub(w), i + w + 1, i + w - 1, i.wrapping_sub(w + 1), i.wrapping_sub(w - 1)];
    let roomy: Vec<bool> = (0..w * h).map(|i| bare[i] && ring(i).iter().all(|m| bare.get(*m).copied().unwrap_or(false))).collect();
    let doorway = |i: usize| it.passages.iter().zip(fits).any(|(ps, f)| *f && ps.along(at(i)).is_some());
    let free: Vec<bool> = (0..w * h).map(|i| roomy[i] || bare[i] && doorway(i)).collect();
    let far = |i: usize, p: Vec2| (at(i).x - p.x).hypot(at(i).y - p.y);
    let near = |p: Vec2| (0..w * h).filter(|i| free[*i]).min_by(|a, c| far(*a, p).total_cmp(&far(*c, p)));
    let (Some(start), Some(goal)) = (near(from), near(to)) else { return Vec::new() };
    let mut cost = vec![u32::MAX; w * h];
    let mut prev = vec![usize::MAX; w * h];
    let mut heap = std::collections::BinaryHeap::from([(std::cmp::Reverse(0u32), start)]);
    cost[start] = 0;
    while let Some((_, i)) = heap.pop() {
        if i == goal {
            break;
        }
        let steps = [(i % w + 1 < w).then(|| i + 1), (i % w > 0).then(|| i - 1), (i / w + 1 < h).then(|| i + w), (i / w > 0).then(|| i - w)];
        for n in steps.into_iter().flatten().filter(|n| free[*n]) {
            let tight = [n + 1, n.wrapping_sub(1), n + w, n.wrapping_sub(w)].iter().any(|m| !free.get(*m).copied().unwrap_or(false));
            let c = cost[i] + if tight { 4 } else { 1 };
            if c < cost[n] {
                cost[n] = c;
                prev[n] = i;
                heap.push((std::cmp::Reverse(c + ((far(n, at(goal)) / STEP_M) as u32)), n));
            }
        }
    }
    if cost[goal] == u32::MAX {
        return Vec::new();
    }
    let mut cells = vec![goal];
    while *cells.last().expect("goal") != start {
        cells.push(prev[*cells.last().expect("goal")]);
    }
    cells.reverse();
    (1..cells.len()).filter(|k| *k + 1 == cells.len() || cells[*k + 1] as i64 - cells[*k] as i64 != cells[*k] as i64 - cells[*k - 1] as i64).map(|k| at(cells[k])).collect()
}
