use crate::gamify::{back_spot, grids, homes};
use sim::core::rng::Rng;
use sim::humans::{Growing, Thing, ThingKind};
use sim::map::{point_in_polygon, MapData, Vec2, YardKind};

fn section_targets(map: &MapData, h: &homes::Home, grid: &sim::humans::WalkGrid, reach: &std::collections::HashSet<(u32, u32)>, shed_doors: &area::grid::SpatialGrid<Vec2>) -> Vec<Vec2> {
    let mut out = vec![h.prop.front_door];
    out.extend(h.prop.back_door);
    for y in h.prop.yard_objects.iter().map(|i| &map.yard_objects[*i as usize]).filter(|y| !matches!(y.kind, YardKind::Car | YardKind::Shrub | YardKind::Bay | YardKind::Driveway)) {
        let centre = homes::centroid(&y.outline);
        let walkable = matches!(y.kind, YardKind::Patio | YardKind::Deck | YardKind::Porch | YardKind::Steps);
        let sign = sim::map::signed_area(&y.outline).signum();
        let mut candidates = vec![centre];
        for i in 0..y.outline.len() {
            let (a, b) = (y.outline[i], y.outline[(i + 1) % y.outline.len()]);
            let k = if walkable { -0.4 } else { 0.65 };
            candidates.push(a.lerp(b, 0.5) - ((b - a) / a.dist(b).max(0.01)).perp() * (sign * k));
        }
        let score = |p: Vec2| (!grid.cell_of(p).is_some_and(|c| reach.contains(&c)), p.dist(h.prop.front_door));
        if let Some(p) = candidates.into_iter().filter(|p| grid.walkable(*p) && point_in_polygon(*p, &h.prop.outline)).min_by(|a, b| score(*a).partial_cmp(&score(*b)).unwrap()) { out.push(p); }
    }
    if h.prop.outline.len() >= 3 {
        let (lo, hi) = sim::map::bbox(&h.prop.outline);
        shed_doors.query_rect(lo, hi, |at| {
            if point_in_polygon(at, &h.prop.outline) { out.push(at); }
        });
    }
    out
}

fn route_batch(grid: &sim::humans::WalkGrid, start: Vec2, start_cell: (u32, u32), root_dom: usize, targets: &[(usize, Vec2, (u32, u32))]) -> Vec<(usize, Vec<Vec2>)> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    const DIRS: [(i32, i32, u32); 8] = [(1, 0, 10), (-1, 0, 10), (0, 1, 10), (0, -1, 10), (1, 1, 14), (1, -1, 14), (-1, 1, 14), (-1, -1, 14)];
    let pad = (20.0 / sim::humans::CELL_M).ceil() as i64;
    let (mut x0, mut y0, mut x1, mut y1) = (start_cell.0 as i64, start_cell.1 as i64, start_cell.0 as i64, start_cell.1 as i64);
    for &(_, _, tc) in targets {
        x0 = x0.min(tc.0 as i64);
        y0 = y0.min(tc.1 as i64);
        x1 = x1.max(tc.0 as i64);
        y1 = y1.max(tc.1 as i64);
    }
    let (x0, y0) = ((x0 - pad).max(0), (y0 - pad).max(0));
    let (x1, y1) = ((x1 + pad).min(grid.w as i64 - 1), (y1 + pad).min(grid.h as i64 - 1));
    let (bw, bh) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
    let li = |x: i64, y: i64| (y - y0) as usize * bw + (x - x0) as usize;
    let mut g = vec![u32::MAX; bw * bh];
    let mut from = vec![u32::MAX; bw * bh];
    let mut goal_rem = vec![0u16; bw * bh];
    let mut rem = 0usize;
    for &(_, _, tc) in targets {
        let gi = li(tc.0 as i64, tc.1 as i64);
        if goal_rem[gi] == 0 { rem += 1; }
        goal_rem[gi] = goal_rem[gi].saturating_add(1);
    }
    let s = li(start_cell.0 as i64, start_cell.1 as i64);
    let mut heap = BinaryHeap::new();
    g[s] = 0;
    heap.push(Reverse((0u32, s as u32)));
    let mut pops = 0usize;
    while let Some(Reverse((d, iu))) = heap.pop() {
        let i = iu as usize;
        if d > g[i] { continue; }
        if goal_rem[i] > 0 {
            goal_rem[i] = 0;
            rem -= 1;
            if rem == 0 { break; }
        }
        pops += 1;
        if pops > 24_000 { break; }
        let (x, y) = ((i % bw) as i64 + x0, (i / bw) as i64 + y0);
        for (dx, dy, cost) in DIRS {
            let (nx, ny) = (x + dx as i64, y + dy as i64);
            if nx < x0 || ny < y0 || nx > x1 || ny > y1 { continue; }
            let n = (nx as u32, ny as u32);
            let dom = grid.domains[(n.1 * grid.w + n.0) as usize];
            if dom != 0 && dom != root_dom { continue; }
            if !grid.can_step((x as u32, y as u32), n) { continue; }
            let ni = li(nx, ny);
            let nd = d.saturating_add(cost);
            if nd < g[ni] {
                g[ni] = nd;
                from[ni] = iu;
                heap.push(Reverse((nd, ni as u32)));
            }
        }
    }
    let mut res = Vec::new();
    for &(ti, tb, tc) in targets {
        let gi = li(tc.0 as i64, tc.1 as i64);
        if g[gi] == u32::MAX { continue; }
        let mut pts = Vec::new();
        let mut cur = gi;
        while cur != s {
            pts.push(grid.centre((((cur % bw) as i64 + x0) as u32, ((cur / bw) as i64 + y0) as u32)));
            cur = from[cur] as usize;
        }
        pts.reverse();
        if pts.first().is_none_or(|p| p.dist(start) > 0.05) { pts.insert(0, grid.centre(start_cell)); }
        pts.push(tb);
        res.push((ti, pts));
    }
    res
}

fn corridors(map: &MapData, h: &homes::Home, grid: &sim::humans::WalkGrid, shed_doors: &area::grid::SpatialGrid<Vec2>) -> Vec<(Vec2, Vec2)> {
    let raw_roots: Vec<Vec2> = std::iter::once(h.prop.front_door).chain(h.prop.back_door).collect();
    let roots: Vec<(Vec2, (u32, u32), usize)> = raw_roots.iter().filter_map(|p| {
        let q = grid.nearest_walkable(*p, 1.5)?;
        let c = grid.cell_of(q)?;
        Some((q, c, grid.domain_at(q)))
    }).collect();
    let mut out: Vec<(Vec2, Vec2)> = raw_roots.iter().filter_map(|p| grid.nearest_walkable(*p, 1.5).map(|q| (*p, q))).collect();
    let mut targets: Vec<Vec2> = Vec::new();
    for t in section_targets(map, h, grid, &h.reachable, shed_doors).into_iter().chain(std::iter::once(h.prop.kerb)) {
        out.push((t, t));
        if !targets.iter().any(|u| u.dist(t) < 0.3) {
            targets.push(t);
        }
    }
    if roots.is_empty() { return out; }
    let mut per_root: Vec<Vec<(usize, Vec2, (u32, u32))>> = vec![Vec::new(); roots.len()];
    let mut target_info: Vec<(Vec2, (u32, u32), usize)> = Vec::new();
    for target in targets {
        let mut order: Vec<usize> = (0..roots.len()).filter(|&ri| roots[ri].0.dist(target) >= 0.5).collect();
        if order.is_empty() { continue; }
        order.sort_by(|&a, &b| roots[a].0.dist(target).total_cmp(&roots[b].0.dist(target)));
        let best_r = order[0];
        if grid.clear_walk(roots[best_r].0, target) {
            out.push((roots[best_r].0, target));
            continue;
        }
        let Some(tb) = grid.nearest_walkable(target, 3.0) else { continue; };
        let Some(tc) = grid.cell_of(tb) else { continue; };
        let td = grid.domain_at(tb);
        if h.reachable.len() < 12_000 && (td == 0 || roots.iter().any(|r| r.2 == td)) && !h.reachable.contains(&tc) {
            continue;
        }
        if td != 0 && td != roots[best_r].2 {
            for ri in order {
                if let Some(path) = grid.find_path(roots[ri].0, target, 30.0, 30_000) {
                    let mut prev = roots[ri].0;
                    for p in path { out.push((prev, p)); prev = p; }
                    break;
                }
            }
            continue;
        }
        let ti = target_info.len();
        target_info.push((tb, tc, best_r));
        per_root[best_r].push((ti, tb, tc));
    }
    let mut solved = vec![false; target_info.len()];
    for ri in 0..roots.len() {
        if per_root[ri].is_empty() { continue; }
        let (start, sc, dom) = roots[ri];
        for (ti, path) in route_batch(grid, start, sc, dom, &per_root[ri]) {
            solved[ti] = true;
            let mut prev = start;
            for p in path { out.push((prev, p)); prev = p; }
        }
    }
    if roots.len() > 1 {
        let mut fallback: Vec<Vec<(usize, Vec2, (u32, u32))>> = vec![Vec::new(); roots.len()];
        for (ti, &(tb, tc, best_r)) in target_info.iter().enumerate() {
            if solved[ti] { continue; }
            let other = 1 - best_r;
            if roots[other].0.dist(tb) < 0.5 { continue; }
            let td = grid.domain_at(tb);
            if td == 0 || td == roots[other].2 {
                fallback[other].push((ti, tb, tc));
            }
        }
        for ri in 0..roots.len() {
            if fallback[ri].is_empty() { continue; }
            let (start, sc, dom) = roots[ri];
            for (_, path) in route_batch(grid, start, sc, dom, &fallback[ri]) {
                let mut prev = start;
                for p in path { out.push((prev, p)); prev = p; }
            }
        }
    }
    out
}

pub(crate) struct Corridors(area::grid::SpatialGrid<(Vec2, Vec2)>);

impl Corridors {
    pub(crate) fn new(map: &MapData, homes: &[homes::Home], grid: &sim::humans::WalkGrid) -> Self {
        let mut shed_doors = area::grid::SpatialGrid::from_size(map.width.max(1.0), map.height.max(1.0), 8.0);
        for it in map.interiors.iter().filter(|i| matches!(map.buildings[i.building as usize].kind, sim::map::BuildingKind::Shed | sim::map::BuildingKind::Garage)) {
            for p in &it.passages {
                for at in [p.a, p.b] {
                    if grid.walkable(at) { shed_doors.insert_point(at, at); }
                }
            }
        }
        let mut bins = area::grid::SpatialGrid::from_size(map.width.max(1.0), map.height.max(1.0), 8.0);
        let walks = map.paths.iter().flat_map(|w| w.points.windows(2).map(|s| (s[0], s[1])));
        for (a, b) in sim::par::map(homes, |h| corridors(map, h, grid, &shed_doors)).into_iter().flatten().chain(walks) {
            bins.insert_segment(a, b, 0.0, (a, b));
        }
        Self(bins)
    }

    pub(crate) fn clear(&self, p: Vec2, radius: f32) -> bool {
        let r = radius + 0.6;
        let mut hit = false;
        self.0.query_radius(p, r, |(a, b)| if !hit && sim::map::dist_seg(p, a, b) <= r { hit = true; });
        !hit
    }
}

fn thing_reachable(t: &Thing, grid: &sim::humans::WalkGrid, reach: &std::collections::HashSet<(u32, u32)>) -> bool {
    let reach_m: &[f32] = if t.kind == ThingKind::GardenChair { &[0.35, 0.45] } else { &[0.4, 0.65, 0.9] };
    reach_m.iter().any(|r| (0..16).any(|k| {
        let a = k as f32 * std::f32::consts::TAU / 16.0;
        let p = Vec2::new(t.pos.x + (t.radius_m + r) * a.cos(), t.pos.y + (t.radius_m + r) * a.sin());
        grid.cell_of(p).is_some_and(|c| reach.contains(&c)) && grid.height_clear(p, t.pos)
    }))
}

pub(crate) fn make(kind: ThingKind, pos: Vec2, facing: Vec2, radius_m: f32, height_m: f32, look: u32) -> Thing {
    Thing { kind, pos, facing, radius_m, height_m, property: None, seeds: 0, growing: Growing::Nothing, from_prop: None, from_yard: None, look }
}

pub(crate) fn reserved(map: &MapData) -> Vec<(Vec2, f32)> {
    map.yard_objects.iter().filter(|y| y.kind == YardKind::Steps).map(|y| {
        let c = homes::centroid(&y.outline);
        (c, y.outline.iter().map(|p| c.dist(*p)).fold(0.0, f32::max))
    }).collect()
}

pub fn furnish(map: &mut MapData, seed: u64, surveyed_lots: usize) {
    if !map.things.is_empty() { return; }
    let grid = grids::base_grid(map);
    let homes = homes::homes(map, &grid, surveyed_lots);
    let routes = Corridors::new(map, &homes, &grid);
    let model = crate::fill::yard_model();
    let mut things = Vec::new();
    let mut taken = reserved(map);
    for h in homes.iter().filter(|h| h.kind != super::gamify::people::HomeKind::Flat) {
        let mut rng = Rng::new(seed ^ (h.prop.home as u64).wrapping_mul(0x51_7CC1_B727) ^ 0x5941_5244);
        let from = h.prop.back_door.unwrap_or(h.prop.front_door);
        let back = -h.front_dir;
        let side = h.front_dir.perp();
        let reach = &h.reachable;
        let route_clear = |p: Vec2, radius: f32| routes.clear(p, radius)
            && homes.iter().filter(|h| point_in_polygon(p, &h.prop.outline)).min_by(|a, b| a.centre.dist(p).total_cmp(&b.centre.dist(p))).is_some_and(|owner| owner.prop.home == h.prop.home)
            && (0..16).any(|k| {
                let q = p + Vec2::new(1.0, 0.0).rot(k as f32 * std::f32::consts::TAU / 16.0) * (radius + 0.4);
                grid.cell_of(q).is_some_and(|c| reach.contains(&c)) && grid.height_clear(q, p)
            });
        let fits = |p: Vec2, radius: f32, taken: &[(Vec2, f32)]| {
            (0..8).all(|k| {
                let q = p + Vec2::new(1.0, 0.0).rot(k as f32 * std::f32::consts::FRAC_PI_4) * radius;
                grid.walkable(q) && point_in_polygon(q, &h.prop.outline)
            }) && route_clear(p, radius) && grid.cell_of(p).is_some_and(|c| reach.contains(&c)) && taken.iter().all(|&(q, r)| p.dist(q) > radius + r + 0.5)
        };
        let patio = h.prop.yard_objects.iter().map(|i| &map.yard_objects[*i as usize]).filter(|y| matches!(y.kind, YardKind::Patio | YardKind::Deck))
            .map(|y| (homes::centroid(&y.outline), homes::area(&y.outline))).filter(|(p, _)| (*p - h.centre).dot(back) > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1)).map_or_else(|| from + back * 2.2, |(p, _)| p);
        if h.back_garden_m2 >= 6.0 && rng.unit_f32() < model.furniture as f32 {
            if let Some(p) = back_spot(h, &grid, reach, &taken, patio, 1.0, &route_clear) {
                let look = rng.below(1000);
                things.push(make(ThingKind::GardenTable, p, homes::norm(h.centre - p), 0.4, 0.72, look));
                taken.push((p, 0.4));
                for sign in [1.0f32, -1.0] {
                    let c = p + side * (sign * 0.95);
                    if fits(c, 0.3, &taken) {
                        things.push(make(ThingKind::GardenChair, c, homes::norm(p - c), 0.3, 0.9, look));
                        taken.push((c, 0.3));
                    }
                }
            }
        }
        let mut extra_yards: Vec<sim::map::YardObject> = Vec::new();
        for (kind, rate, radius, height, prefer) in [
            (ThingKind::Bbq, model.bbq, 0.4, 1.0, patio + side * 2.0),
            (ThingKind::WashingLine, if h.back_garden_m2 >= crate::fill::ROOM_WASHING_M2 { model.washing } else { 0.0 }, 1.3, 1.9, from + back * 6.0),
            (ThingKind::BirdFeeder, 0.42, 0.25, 1.65, from + back * 3.6 + side * 2.4),
            (ThingKind::BirdBath, 0.32, 0.34, 0.78, from + back * 4.4 - side * 2.2),
            (ThingKind::FoodCaddy, 0.48, 0.22, 0.34, from + back * 1.3 + side * 1.5),
            (ThingKind::RecyclingBin, 0.52, 0.32, 1.04, from + back * 1.4 - side * 1.8),
            (ThingKind::CompostTumbler, if h.back_garden_m2 >= 25.0 { 0.28 } else { 0.0 }, 0.45, 1.15, from + back * 6.5 - side * 2.6),
            (ThingKind::ChickenCoop, if h.back_garden_m2 >= 42.0 { 0.16 } else { 0.0 }, 0.85, 1.25, from + back * 7.2 + side * 3.0),
            (ThingKind::Wheelbarrow, if h.back_garden_m2 >= 18.0 { 0.26 } else { 0.0 }, 0.48, 0.62, from + back * 4.2 + side * 3.0),
            (ThingKind::GardenBike, 0.25, 0.55, 0.98, from + back * 2.1 - side * 2.4),
            (ThingKind::GardenHose, 0.38, 0.24, 0.42, from + back * 1.0 + side * 2.3),
            (ThingKind::PatioUmbrella, if h.back_garden_m2 >= 16.0 { 0.26 } else { 0.0 }, 0.35, 2.35, patio + side * 1.2),
        ] {
            if h.back_garden_m2 >= 6.0 && rng.unit_f32() < rate as f32 {
                if let Some(p) = back_spot(h, &grid, reach, &taken, prefer, radius, &route_clear) {
                    let mut t = make(kind, p, h.front_dir, radius, height, rng.below(1000));
                    if kind == ThingKind::BirdFeeder {
                        t.seeds = 10;
                    }
                    things.push(t);
                    taken.push((p, radius));
                }
            }
        }
        if !map.is_arid() && h.back_garden_m2 >= 36.0 && rng.unit_f32() < 0.16 {
            if let Some(p) = back_spot(h, &grid, reach, &taken, from + back * 6.0, 1.25, &route_clear) {
                let outline: Vec<Vec2> = (0..10)
                    .map(|k| {
                        let a = k as f32 * std::f32::consts::TAU / 10.0;
                        Vec2::new(p.x + a.cos() * 1.1, p.y + a.sin() * 0.85)
                    })
                    .collect();
                if outline.iter().all(|q| map.in_bounds(*q) && point_in_polygon(*q, &h.prop.outline)) {
                    extra_yards.push(sim::map::YardObject { kind: YardKind::Pond, outline, height_m: 0.08, source: sim::map::Source::Generated, colour: None, surface: None });
                    taken.push((p, 1.25));
                }
            }
        }
        if !map.is_arid() && h.back_garden_m2 >= 12.0 && rng.unit_f32() < 0.22 {
            if let Some(p) = back_spot(h, &grid, reach, &taken, from + back * 3.0 + side * 1.8, 0.75, &route_clear) {
                let outline: Vec<Vec2> = (0..8)
                    .map(|k| {
                        let a = k as f32 * std::f32::consts::TAU / 8.0;
                        Vec2::new(p.x + a.cos() * 0.65, p.y + a.sin() * 0.45)
                    })
                    .collect();
                if outline.iter().all(|q| map.in_bounds(*q) && point_in_polygon(*q, &h.prop.outline)) {
                    extra_yards.push(sim::map::YardObject { kind: YardKind::Puddle, outline, height_m: 0.02, source: sim::map::Source::Generated, colour: None, surface: None });
                }
            }
        }
        map.yard_objects.extend(extra_yards);
        let pots = (model.pots as f32 * (0.5 + h.back_garden_m2.min(200.0) / 200.0) * (0.4 + rng.unit_f32() * 1.2)).round().min(5.0) as usize;
        for i in 0..pots + 3 {
            let candidate = if i < 2 {
                let p = h.prop.front_door + side * if i == 0 { 1.1 } else { -1.1 } + h.front_dir * 0.3;
                (fits(p, 0.2, &taken) && point_in_polygon(p + h.front_dir, &h.prop.outline)).then_some(p)
            } else {
                back_spot(h, &grid, reach, &taken, patio + side * ((i as f32 - 3.0) * 0.7), 0.2, &route_clear)
            };
            if let Some(p) = candidate {
                let mut t = make(ThingKind::Pot, p, h.front_dir, 0.2, 0.4, rng.below(1000));
                t.growing = Growing::Plant;
                things.push(t);
                taken.push((p, 0.2));
            }
        }
    }
    let mut final_grid = grid.clone();
    grids::add_things_raw(&mut final_grid, &things);
    let mut by_home: Vec<Vec<usize>> = vec![Vec::new(); homes.len()];
    for (idx, t) in things.iter().enumerate() {
        if let Some((hi, _)) = homes.iter().enumerate().filter(|(_, h)| point_in_polygon(t.pos, &h.prop.outline)).min_by(|(_, a), (_, b)| a.centre.dist(t.pos).total_cmp(&b.centre.dist(t.pos))) {
            by_home[hi].push(idx);
        }
    }
    let active: Vec<usize> = (0..homes.len()).filter(|&hi| !by_home[hi].is_empty()).collect();
    let dropped: Vec<usize> = sim::par::map(&active, |&hi| {
        let h = &homes[hi];
        let roots: Vec<_> = std::iter::once(h.prop.front_door).chain(h.prop.back_door).collect();
        let after = homes::reach_from(&final_grid, &roots, 12_000);
        by_home[hi].iter().copied().filter(|&idx| !thing_reachable(&things[idx], &final_grid, &after)).collect::<Vec<_>>()
    }).into_iter().flatten().collect();
    let mut keep = vec![true; things.len()];
    for idx in dropped { keep[idx] = false; }
    let mut it = keep.into_iter();
    things.retain(|_| it.next().unwrap_or(false));
    map.things = things;
}
