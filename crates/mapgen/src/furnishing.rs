use crate::gamify::{back_spot, grids, homes};
use sim::core::rng::Rng;
use sim::humans::{Growing, Thing, ThingKind};
use sim::map::{point_in_polygon, MapData, Vec2, YardKind};

fn section_targets(map: &MapData, h: &homes::Home, grid: &sim::humans::WalkGrid, reach: &std::collections::HashSet<(u32, u32)>) -> Vec<(String, Vec2)> {
    let mut out = vec![("FrontDoor".into(), h.prop.front_door)];
    out.extend(h.prop.back_door.map(|p| ("BackDoor".into(), p)));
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
        if let Some(p) = candidates.into_iter().filter(|p| grid.walkable(*p) && point_in_polygon(*p, &h.prop.outline)).min_by(|a, b| score(*a).partial_cmp(&score(*b)).unwrap()) { out.push((format!("{:?}:{:?}", y.kind, y.source), p)); }
    }
    for it in map.interiors.iter().filter(|i| h.prop.outline.len() >= 3 && matches!(map.buildings[i.building as usize].kind, sim::map::BuildingKind::Shed | sim::map::BuildingKind::Garage)) {
        for p in &it.passages {
            for at in [p.a, p.b] { if grid.walkable(at) && point_in_polygon(at, &h.prop.outline) { out.push((format!("{:?}Door", map.buildings[it.building as usize].kind), at)); } }
        }
    }
    out
}

fn corridors(map: &MapData, h: &homes::Home, grid: &sim::humans::WalkGrid) -> Vec<(Vec2, Vec2)> {
    let roots: Vec<_> = std::iter::once(h.prop.front_door).chain(h.prop.back_door).collect();
    let reach = &h.reachable;
    let mut out: Vec<_> = roots.iter().filter_map(|p| grid.nearest_walkable(*p, 1.5).map(|q| (*p, q))).collect();
    for target in section_targets(map, h, grid, reach).into_iter().map(|(_, p)| p).chain(std::iter::once(h.prop.kerb)) {
        out.push((target, target));
        let mut starts = roots.clone();
        starts.sort_by(|a, b| a.dist(target).total_cmp(&b.dist(target)));
        for start in starts {
            let Some(start) = grid.nearest_walkable(start, 1.5) else { continue; };
            if start.dist(target) < 0.5 { continue; }
            if let Some(path) = grid.find_path(start, target, 30.0, 30_000) {
                let mut previous = start;
                for p in path { out.push((previous, p)); previous = p; }
                break;
            }
        }
    }
    out
}

pub(crate) struct Corridors(area::grid::SpatialGrid<(Vec2, Vec2)>);

impl Corridors {
    pub(crate) fn new(map: &MapData, homes: &[homes::Home], grid: &sim::humans::WalkGrid) -> Self {
        let mut bins = area::grid::SpatialGrid::from_size(map.width.max(1.0), map.height.max(1.0), 8.0);
        let walks = map.paths.iter().flat_map(|w| w.points.windows(2).map(|s| (s[0], s[1])));
        for (a, b) in sim::par::map(homes, |h| corridors(map, h, grid)).into_iter().flatten().chain(walks) {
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

#[cfg(test)]
pub struct Usage {
    pub kind: String,
    pub baseline: bool,
    pub reachable: bool,
}

fn thing_reachable(t: &Thing, grid: &sim::humans::WalkGrid, reach: &std::collections::HashSet<(u32, u32)>) -> bool {
    let reach_m: &[f32] = if t.kind == ThingKind::GardenChair { &[0.35, 0.45] } else { &[0.4, 0.65, 0.9] };
    reach_m.iter().any(|r| (0..16).any(|k| {
        let a = k as f32 * std::f32::consts::TAU / 16.0;
        let p = Vec2::new(t.pos.x + (t.radius_m + r) * a.cos(), t.pos.y + (t.radius_m + r) * a.sin());
        grid.cell_of(p).is_some_and(|c| reach.contains(&c)) && grid.height_clear(p, t.pos)
    }))
}

#[cfg(test)]
pub fn usage(map: &MapData, surveyed_lots: usize) -> Vec<Usage> {
    let base = grids::base_grid(map);
    let homes = homes::homes(map, &base, surveyed_lots);
    let mut final_grid = base.clone();
    grids::add_things(&mut final_grid, &map.things);
    let owners: Vec<_> = map.things.iter().map(|t| homes.iter().filter(|h| point_in_polygon(t.pos, &h.prop.outline)).min_by(|a, b| a.centre.dist(t.pos).total_cmp(&b.centre.dist(t.pos))).map(|h| h.prop.home)).collect();
    let mut out = Vec::new();
    for h in &homes {
        let roots: Vec<_> = std::iter::once(h.prop.front_door).chain(h.prop.back_door).collect();
        let before = &h.reachable;
        let after = homes::reach_from(&final_grid, &roots, 12_000);
        for (kind, at) in section_targets(map, h, &base, before) {
            let reachable = |cells: &std::collections::HashSet<(u32, u32)>| base.cell_of(at).is_some_and(|c| cells.contains(&c));
            let baseline = reachable(before);
            let available = reachable(&after) || baseline && final_grid.walkable(at) && roots.iter().any(|p| final_grid.find_path(*p, at, 30.0, 30_000).is_some_and(|path| path.last().is_some_and(|last| last.dist(at) < 0.01)));
            out.push(Usage { kind, baseline, reachable: available });
        }
        for (t, owner) in map.things.iter().zip(&owners) {
            if *owner != Some(h.prop.home) { continue; }
            out.push(Usage { kind: format!("Furniture:{:?}", t.kind), baseline: true, reachable: thing_reachable(t, &final_grid, &after) });
        }
    }
    out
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
    let model = crate::fill::yard_model(&map.region);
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
    grids::add_things(&mut final_grid, &things);
    let owners: Vec<_> = things.iter().map(|t| homes.iter().filter(|h| point_in_polygon(t.pos, &h.prop.outline)).min_by(|a, b| a.centre.dist(t.pos).total_cmp(&b.centre.dist(t.pos))).map(|h| h.prop.home)).collect();
    let mut keep = vec![true; things.len()];
    for h in &homes {
        let roots: Vec<_> = std::iter::once(h.prop.front_door).chain(h.prop.back_door).collect();
        let after = homes::reach_from(&final_grid, &roots, 12_000);
        for ((idx, t), owner) in things.iter().enumerate().zip(&owners) {
            if *owner == Some(h.prop.home) && !thing_reachable(t, &final_grid, &after) { keep[idx] = false; }
        }
    }
    let mut it = keep.into_iter();
    things.retain(|_| it.next().unwrap_or(false));
    map.things = things;
}
