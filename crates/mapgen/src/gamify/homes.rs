use std::collections::{HashSet, VecDeque};

use area::geom::{bbox, clip_half_plane, longest_edge_dir, nearest_on_polyline};
use sim::humans::{Property, WalkGrid};
use sim::map::{dist_to_boundary, point_in_polygon, signed_area, BuildingKind, MapData, PassageKind, PropKind, RoomKind, Source, Vec2, YardKind};

use super::people::{HomeKind, LotHints};

pub use sim::map::centroid;

pub fn norm(v: Vec2) -> Vec2 {
    let l = v.len();
    if l < 1e-6 { Vec2::new(1.0, 0.0) } else { v / l }
}

pub fn area(poly: &[Vec2]) -> f32 {
    signed_area(poly).abs()
}

#[derive(Clone, Debug)]
pub struct Garage {
    pub building: u32,
    pub a: Vec2,
    pub b: Vec2,
    pub mid: Vec2,
    pub out: Vec2,
    pub bay: Vec2,
}

#[derive(Clone, Debug)]
pub struct Home {
    pub reachable: HashSet<(u32, u32)>,
    pub prop: Property,
    pub centre: Vec2,
    pub front_dir: Vec2,
    pub garage: Option<Garage>,
    pub rooms: Vec<(RoomKind, Vec2)>,
    pub front_in: Vec2,
    pub back_in: Option<Vec2>,
    pub real_lot: bool,
    pub observed: u32,
    pub props: Vec<u32>,
    pub cars: Vec<u32>,
    pub back_garden_m2: f32,
    pub kind: HomeKind,
    pub flats: u32,
    pub hints: LotHints,
}

pub fn nearest_road(map: &MapData, p: Vec2) -> Option<(Vec2, f32, usize, usize)> {
    map.roads.iter().enumerate().filter(|(_, r)| r.points.len() >= 2).map(|(ri, r)| {
        let (si, d, q, _) = nearest_on_polyline(&r.points, p);
        (d, q, r.width, ri, si)
    }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|b| (b.1, b.2, b.3, b.4))
}

pub fn kerb_of(map: &MapData, door: Vec2) -> Vec2 {
    match nearest_road(map, door) {
        Some((q, w, _, _)) => q + norm(door - q) * (w * 0.5 + 1.0).min(q.dist(door)),
        None => door,
    }
}

pub fn entries(map: &MapData, b: u32) -> Vec<(Vec2, Vec2, PassageKind)> {
    let Some(it) = map.interiors.iter().find(|i| i.building == b) else { return Vec::new() };
    let fp = &map.buildings[b as usize].footprint;
    let base = map.buildings[b as usize].base_m;
    it.passages
        .iter()
        .filter(|p| matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor | PassageKind::GarageDoorGap) && (-0.3..1.2).contains(&(p.bottom_z - base)))
        .filter_map(|p| {
            let (out, inn) = if !point_in_polygon(p.a, fp) { (p.a, p.b) } else if !point_in_polygon(p.b, fp) { (p.b, p.a) } else { return None };
            let d = norm(out - inn);
            Some((out + d * 0.55, inn - d * 0.4, p.kind))
        })
        .collect()
}

fn garage_of(map: &MapData, b: u32) -> Option<Garage> {
    let it = map.interiors.iter().find(|i| i.building == b)?;
    let p = it.passages.iter().find(|p| p.kind == PassageKind::GarageDoorGap)?;
    let fp = &map.buildings[b as usize].footprint;
    let (out, inn) = if !point_in_polygon(p.a, fp) { (p.a, p.b) } else { (p.b, p.a) };
    let o = norm(out - inn);
    let side = o.perp();
    let mid = out.lerp(inn, 0.5);
    let hw = p.half_width_m.max(1.0);
    let bay = it
        .rooms
        .iter()
        .filter(|r| r.kind == RoomKind::GarageBay)
        .min_by(|a, b| centroid(&a.outline).dist(mid).total_cmp(&centroid(&b.outline).dist(mid)))
        .and_then(|r| {
            let mut depth = 0.0f32;
            for q in &r.outline {
                depth = depth.max((*q - mid).dot(-o));
            }
            let k = (depth * 0.52).clamp(2.2, (depth - 0.6).max(2.2)).min(3.2);
            let cand = mid - o * k;
            point_in_polygon(cand, &r.outline).then_some(cand).or_else(|| Some(centroid(&r.outline)))
        })
        .unwrap_or_else(|| {
            let k = mid.dist(centroid(fp)).clamp(2.4, 3.2);
            mid - o * k
        });
    Some(Garage { building: b, a: mid + side * hw, b: mid - side * hw, mid, out: o, bay })
}

fn walk_bfs(
    grid: &WalkGrid,
    seeds: &[Vec2],
    radius: f32,
    limit: usize,
    owners: &[usize],
    mut stop: impl FnMut((u32, u32)) -> bool,
) -> (HashSet<(u32, u32)>, Option<(u32, u32)>) {
    let mut seen = HashSet::new();
    let mut queue = VecDeque::new();
    for &p in seeds {
        if let Some(c) = grid.nearest_walkable(p, radius).and_then(|q| grid.cell_of(q)) {
            if seen.insert(c) {
                queue.push_back(c);
            }
        }
    }
    while let Some(c) = queue.pop_front() {
        if stop(c) {
            return (seen, Some(c));
        }
        if seen.len() >= limit {
            break;
        }
        for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let (nx, ny) = (c.0 as i64 + dx, c.1 as i64 + dy);
            if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 {
                continue;
            }
            let n = (nx as u32, ny as u32);
            if owners.contains(&grid.domain_at(grid.centre(n))) && grid.can_step(c, n) && seen.insert(n) {
                queue.push_back(n);
            }
        }
    }
    (seen, None)
}

pub fn street_from(grid: &WalkGrid, p: Vec2) -> Option<Vec2> {
    let start = grid.cell_of(grid.nearest_walkable(p, 1.0)?)?;
    let owners = [0, grid.domain_at(grid.centre(start))];
    walk_bfs(grid, &[p], 1.0, 20_000, &owners, |c| grid.public[(c.1 * grid.w + c.0) as usize]).1.map(|c| grid.centre(c))
}

pub fn leads_out(grid: &WalkGrid, door: Vec2) -> bool {
    let Some(start) = grid.nearest_walkable(door, 1.0).and_then(|p| grid.cell_of(p)) else { return false };
    let owners = [0, grid.domain_at(grid.centre(start))];
    walk_bfs(grid, &[door], 1.0, usize::MAX, &owners, |c| {
        grid.public[(c.1 * grid.w + c.0) as usize] || c.0 == 0 || c.1 == 0 || c.0 + 1 == grid.w || c.1 + 1 == grid.h
    }).1.is_some()
}

pub fn is_home(b: &sim::map::Building) -> bool {
    (matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && area(&b.footprint) >= 30.0) || b.kind == BuildingKind::Apartments
}

pub const PRIVATE_PATIO_M: f32 = 5.0;

pub fn home_share(map: &MapData, li: usize, bi: usize) -> Vec<Vec2> {
    let c = centroid(&map.buildings[bi].footprint);
    let mut o = map.lots[li].outline.clone();
    let homes_here = map.buildings.iter().filter(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && point_in_polygon(centroid(&b.footprint), &map.lots[li].outline)).count();
    if homes_here >= crate::fill::COMMON_HOMES {
        let fp = &map.buildings[bi].footprint;
        let u = longest_edge_dir(fp);
        for axis in [u, u.perp()] {
            let (lo, hi) = fp.iter().map(|p| p.dot(axis)).fold((f32::MAX, f32::MIN), |(a, b), t| (a.min(t), b.max(t)));
            for (at, n) in [(lo - PRIVATE_PATIO_M, axis), (hi + PRIVATE_PATIO_M, -axis)] {
                let clipped = clip_half_plane(&o, axis * at, n);
                if clipped.len() >= 3 && area(&clipped) >= 4.0 {
                    o = clipped;
                }
            }
        }
    }
    for (bj, other) in map.buildings.iter().enumerate() {
        if bj == bi || !is_home(other) {
            continue;
        }
        let cj = centroid(&other.footprint);
        if !point_in_polygon(cj, &map.lots[li].outline) || (c - cj).len() < 0.5 {
            continue;
        }
        let clipped = clip_half_plane(&o, c.lerp(cj, 0.5), c - cj);
        if clipped.len() >= 3 && area(&clipped) >= 4.0 {
            o = clipped;
        }
    }
    o
}

pub fn lot_of(map: &MapData, c: Vec2) -> Option<usize> {
    map.lots.iter().position(|l| l.residential && point_in_polygon(c, &l.outline)).or_else(|| map.lots.iter().position(|l| point_in_polygon(c, &l.outline)))
}

pub fn homes(map: &MapData, grid: &WalkGrid, real_lots: usize) -> Vec<Home> {
    let lived: Vec<usize> = (0..map.buildings.len()).filter(|&i| is_home(&map.buildings[i])).collect();
    sim::par::map(&lived, |&bi| home(map, grid, real_lots, bi)).into_iter().flatten().collect()
}

fn home(map: &MapData, grid: &WalkGrid, real_lots: usize, bi: usize) -> Option<Home> {
    let b = &map.buildings[bi];
    let c = centroid(&b.footprint);
    let lot = lot_of(map, c);
    let outline = match lot {
        Some(li) => home_share(map, li, bi),
        None => {
            let (lo, hi) = bbox(&b.footprint);
            vec![Vec2::new(lo.x - 8.0, lo.y - 8.0), Vec2::new(hi.x + 8.0, lo.y - 8.0), Vec2::new(hi.x + 8.0, hi.y + 8.0), Vec2::new(lo.x - 8.0, hi.y + 8.0)]
        }
    };
    let kind = match b.kind {
        BuildingKind::Apartments => HomeKind::Flat,
        BuildingKind::Terrace => HomeKind::Terrace,
        _ => HomeKind::House,
    };
    let road = nearest_road(map, c);
    let front_dir = road.map_or(Vec2::new(0.0, -1.0), |(q, ..)| norm(q - c));
    let doors = entries(map, bi as u32);
    let people_doors: Vec<_> = doors.iter().filter(|d| d.2 != PassageKind::GarageDoorGap).collect();
    let toward = road.map_or(c, |r| r.0);
    let clear = |p: Vec2| !map.buildings.iter().enumerate().any(|(j, ob)| j != bi && point_in_polygon(p, &ob.footprint));
    let mut doors_by: Vec<(Vec2, Vec2)> = people_doors.iter().map(|d| (d.0, d.1)).collect();
    if let Some(d) = sim::map::door_of(b, &map.roads) {
        let front = d.at + d.out * 0.55;
        if clear(front) && !doors_by.iter().any(|x| x.0.dist(front) < 0.8) {
            doors_by.push((front, d.at - d.out * 0.4));
        }
    }
    doors_by.sort_by(|a, b| a.0.dist(toward).total_cmp(&b.0.dist(toward)));
    let open = |p: Vec2| grid.nearest_walkable(p, 1.0).is_some();
    let to_street = |p: Vec2| street_from(grid, p).is_some();
    let (front_door, front_in) = doors_by.iter().copied().find(|d| clear(d.0) && open(d.0) && to_street(d.0))
        .or_else(|| doors_by.iter().copied().find(|d| open(d.0) && to_street(d.0)))
        .or_else(|| doors_by.iter().copied().find(|d| clear(d.0) && open(d.0)))
        .or_else(|| doors_by.iter().copied().find(|d| open(d.0)))
        .or_else(|| doors_by.first().copied())?;
    let kerb = {
        let k = kerb_of(map, front_door);
        if grid.find_path(front_door, k, 30.0, 60_000).is_some_and(|q| q.last().is_some_and(|e| e.dist(k) < 3.0)) {
            k
        } else {
            street_from(grid, front_door).unwrap_or(k)
        }
    };
    let back = people_doors.iter()
        .filter(|d| (d.0 - c).dot(front_dir) < 0.0 && d.0.dist(front_door) > 3.0 && open(d.0))
        .max_by(|a, b| a.0.dist(front_door).total_cmp(&b.0.dist(front_door)))
        .map(|d| (d.0, d.1));
    let garage = garage_of(map, bi as u32).or_else(|| {
        let mut gs: Vec<(f32, usize)> = map.buildings.iter().enumerate()
            .filter(|(_, g)| g.kind == BuildingKind::Garage && area(&g.footprint) >= crate::lots::MIN_GARAGE_M2 && point_in_polygon(centroid(&g.footprint), &outline))
            .map(|(gi, g)| (centroid(&g.footprint).dist(c), gi))
            .collect();
        gs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        gs.into_iter().find_map(|(_, gi)| garage_of(map, gi as u32))
    });
    let mut yard_objects = Vec::new();
    let (mut fo, mut bo, mut observed) = (0, 0, 0);
    let mut drives: Vec<(f32, u32)> = Vec::new();
    let mut cars = Vec::new();
    let mut hints = LotHints::default();
    for (yi, y) in map.yard_objects.iter().enumerate() {
        let yc = centroid(&y.outline);
        if !point_in_polygon(yc, &outline) { continue; }
        yard_objects.push(yi as u32);
        if (yc - c).dot(front_dir) >= 0.0 { fo += 1; } else { bo += 1; }
        if y.source != Source::Generated { observed += 1; }
        match y.kind {
            YardKind::Driveway => {
                let at = garage.as_ref().map_or(c, |g| g.mid + g.out * 1.5);
                let d = if point_in_polygon(at, &y.outline) { 0.0 } else { dist_to_boundary(&y.outline, at) };
                drives.push((d, yi as u32));
            }
            YardKind::Car => cars.push(yi as u32),
            YardKind::PlaySet | YardKind::Trampoline if y.source != Source::Generated => hints.play = true,
            YardKind::GardenBed | YardKind::RaisedBed if y.source != Source::Generated => hints.beds = true,
            _ => {}
        }
    }
    drives.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let driveway = drives.first().map(|d| d.1);
    hints.parking = garage.is_some() || driveway.is_some();
    let props: Vec<u32> = map.props.iter().enumerate()
        .filter(|(_, p)| matches!(p.kind, PropKind::Bin | PropKind::Compost | PropKind::Dumpster) && point_in_polygon(p.pos, &outline))
        .filter(|(_, p)| kind == HomeKind::Flat || p.kind != PropKind::Dumpster)
        .map(|(i, _)| i as u32)
        .collect();
    let rooms: Vec<(RoomKind, Vec2)> = map.interiors.iter().find(|i| i.building == bi as u32).map(|it| {
        let ground = it.levels.iter().enumerate().filter(|(_, l)| l.floor_z > b.base_m - 0.5).min_by(|a, b| a.1.floor_z.total_cmp(&b.1.floor_z)).map(|(i, _)| i as u8);
        it.rooms.iter().filter(|r| Some(r.level) == ground || r.kind == RoomKind::Bedroom || kind == HomeKind::Flat).map(|r| (r.kind, centroid(&r.outline))).collect()
    }).unwrap_or_default();
    let back_garden_m2 = if kind == HomeKind::Flat {
        0.0
    } else {
        let (lo, hi) = bbox(&outline);
        let (nx, ny) = (((hi.x - lo.x) / 0.5) as usize + 1, ((hi.y - lo.y) / 0.5) as usize + 1);
        (0..ny).flat_map(|iy| (0..nx).map(move |ix| Vec2::new(lo.x + ix as f32 * 0.5, lo.y + iy as f32 * 0.5)))
            .filter(|&p| (p - c).dot(front_dir) < -2.0 && point_in_polygon(p, &outline) && grid.walkable(p))
            .count() as f32 * 0.25
    };
    let real_lot = lot.is_some_and(|l| l < real_lots);
    let flats = if kind == HomeKind::Flat { super::people::flats_in(area(&b.footprint), b.storey_count()) } else { 1 };
    let mut home = Home {
        reachable: reach_from(grid, &[front_door, back.map_or(front_door, |b| b.0)], 12_000),
        prop: Property {
            lot: lot.map(|l| l as u32), outline, home: bi as u32, front_door, back_door: back.map(|b| b.0), kerb,
            garage: None, driveway, things: Vec::new(), yard_objects, front_objects: fo, back_objects: bo, score: 0.0, added: Vec::new(),
        },
        centre: c, front_dir, garage, rooms, front_in, back_in: back.map(|b| b.1), real_lot, observed, props, cars, back_garden_m2, kind, flats, hints,
    };
    home.prop.score = score(&home);
    Some(home)
}

pub fn score(h: &Home) -> f32 {
    (if h.real_lot { 2.0 } else if h.prop.lot.is_some() { 0.5 } else { 0.0 })
        + if h.prop.back_door.is_some() { 1.0 } else { 0.0 }
        + if h.garage.is_some() { 1.0 } else { 0.0 }
        + if h.prop.driveway.is_some() { 1.0 } else { 0.0 }
        + if !h.cars.is_empty() { 0.5 } else { 0.0 }
        + if !h.props.is_empty() { 0.5 } else { 0.0 }
        + if h.rooms.len() >= 3 { 0.5 } else { 0.0 }
        + 0.4 * (h.prop.front_objects.min(4) + h.prop.back_objects.min(6)) as f32
        + 0.3 * h.observed.min(8) as f32
        + (h.back_garden_m2 / 20.0).min(1.5)
}

pub fn reach_from(grid: &WalkGrid, from: &[Vec2], limit: usize) -> HashSet<(u32, u32)> {
    let owners: Vec<_> = std::iter::once(0).chain(from.iter().map(|p| grid.domain_at(*p))).collect();
    walk_bfs(grid, from, 1.5, limit, &owners, |_| false).0
}
