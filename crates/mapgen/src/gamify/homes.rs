
use sim::map::{PassageKind, RoomKind};
use sim::map::{point_in_polygon, BuildingKind, MapData, PropKind, Source, Vec2, YardKind};
use sim::humans::{Property, WalkGrid};

use super::people::{HomeKind, LotHints};

pub fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

pub fn norm(v: Vec2) -> Vec2 {
    let l = v.x.hypot(v.y);
    if l < 1e-6 {
        Vec2::new(1.0, 0.0)
    } else {
        Vec2::new(v.x / l, v.y / l)
    }
}

pub fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f32;
    Vec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

pub fn area(poly: &[Vec2]) -> f32 {
    let n = poly.len();
    (0..n).map(|i| poly[i].x * poly[(i + 1) % n].y - poly[(i + 1) % n].x * poly[i].y).sum::<f32>().abs() * 0.5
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
    pub reachable: std::collections::HashSet<(u32, u32)>,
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
    let mut best: Option<(f32, Vec2, f32, usize, usize)> = None;
    for (ri, r) in map.roads.iter().enumerate() {
        for (si, w) in r.points.windows(2).enumerate() {
            let q = nearest_on_segment(p, w[0], w[1]);
            let d = dist(p, q);
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, q, r.width, ri, si));
            }
        }
    }
    best.map(|b| (b.1, b.2, b.3, b.4))
}

pub fn nearest_on_segment(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    if l2 < 1e-9 {
        return a;
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0);
    Vec2::new(a.x + dx * t, a.y + dy * t)
}

pub fn kerb_of(map: &MapData, door: Vec2) -> Vec2 {
    match nearest_road(map, door) {
        Some((q, w, _, _)) => {
            let d = dist(q, door);
            let dir = norm(Vec2::new(door.x - q.x, door.y - q.y));
            let k = (w * 0.5 + 1.0).min(d);
            Vec2::new(q.x + dir.x * k, q.y + dir.y * k)
        }
        None => door,
    }
}

pub fn entries(map: &MapData, b: u32) -> Vec<(Vec2, Vec2, PassageKind)> {
    let Some(it) = map.interiors.iter().find(|i| i.building == b) else { return Vec::new() };
    it.passages
        .iter()
        .filter(|p| matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor | PassageKind::GarageDoorGap) && (-0.3..1.2).contains(&(p.bottom_z - map.buildings[b as usize].base_m)))
        .filter_map(|p| {
            let fp = &map.buildings[b as usize].footprint;
            let (out, inn) = if !point_in_polygon(p.a, fp) { (p.a, p.b) } else if !point_in_polygon(p.b, fp) { (p.b, p.a) } else { return None };
            let d = norm(Vec2::new(out.x - inn.x, out.y - inn.y));
            Some((Vec2::new(out.x + d.x * 0.55, out.y + d.y * 0.55), Vec2::new(inn.x + d.x * -0.4, inn.y + d.y * -0.4), p.kind))
        })
        .collect()
}

fn garage_of(map: &MapData, b: u32) -> Option<Garage> {
    let it = map.interiors.iter().find(|i| i.building == b)?;
    let p = it.passages.iter().find(|p| p.kind == PassageKind::GarageDoorGap)?;
    let fp = &map.buildings[b as usize].footprint;
    let (out, inn) = if !point_in_polygon(p.a, fp) { (p.a, p.b) } else { (p.b, p.a) };
    let o = norm(Vec2::new(out.x - inn.x, out.y - inn.y));
    let side = Vec2::new(-o.y, o.x);
    let mid = Vec2::new((out.x + inn.x) * 0.5, (out.y + inn.y) * 0.5);
    let hw = p.half_width_m.max(1.0);
    let c = centroid(fp);
    let depth = dist(mid, c) * 2.0;
    let k = (depth * 0.5).clamp(2.4, 3.2);
    Some(Garage {
        building: b,
        a: Vec2::new(mid.x + side.x * hw, mid.y + side.y * hw),
        b: Vec2::new(mid.x - side.x * hw, mid.y - side.y * hw),
        mid,
        out: o,
        bay: Vec2::new(mid.x - o.x * k, mid.y - o.y * k),
    })
}

pub fn street_from(grid: &WalkGrid, p: Vec2) -> Option<Vec2> {
    let start = grid.cell_of(grid.nearest_walkable(p, 1.0)?)?;
    let owner = grid.domain_at(grid.centre(start));
    let mut seen = std::collections::HashSet::new();
    let mut queue = std::collections::VecDeque::new();
    seen.insert(start);
    queue.push_back(start);
    while let Some(c) = queue.pop_front() {
        if grid.public[(c.1 * grid.w + c.0) as usize] {
            return Some(grid.centre(c));
        }
        if seen.len() > 20_000 {
            return None;
        }
        for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let (nx, ny) = (c.0 as i64 + dx, c.1 as i64 + dy);
            if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 {
                continue;
            }
            let n = (nx as u32, ny as u32);
            if [0, owner].contains(&grid.domain_at(grid.centre(n))) && grid.can_step(c, n) && seen.insert(n) {
                queue.push_back(n);
            }
        }
    }
    None
}

pub fn leads_out(grid: &WalkGrid, door: Vec2) -> bool {
    let Some(start) = grid.nearest_walkable(door, 1.0).and_then(|p| grid.cell_of(p)) else { return false };
    let owner = grid.domain_at(grid.centre(start));
    let mut seen = std::collections::HashSet::from([start]);
    let mut queue = std::collections::VecDeque::from([start]);
    while let Some(c) = queue.pop_front() {
        if grid.public[(c.1 * grid.w + c.0) as usize] || c.0 == 0 || c.1 == 0 || c.0 + 1 == grid.w || c.1 + 1 == grid.h { return true }
        for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let (nx, ny) = (c.0 as i64 + dx, c.1 as i64 + dy);
            if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 { continue }
            let n = (nx as u32, ny as u32);
            if [0, owner].contains(&grid.domain_at(grid.centre(n))) && grid.can_step(c, n) && seen.insert(n) { queue.push_back(n); }
        }
    }
    false
}

fn clip_half(poly: &[Vec2], m: Vec2, n: Vec2) -> Vec<Vec2> {
    let f = |p: Vec2| (p.x - m.x) * n.x + (p.y - m.y) * n.y;
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (fa, fb) = (f(a), f(b));
        if fa >= 0.0 {
            out.push(a);
        }
        if (fa >= 0.0) != (fb >= 0.0) {
            let t = fa / (fa - fb);
            out.push(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        }
    }
    out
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
        let (mut best, mut u) = (0.0f32, Vec2::new(1.0, 0.0));
        for k in 0..fp.len() {
            let (p, q) = (fp[k], fp[(k + 1) % fp.len()]);
            let l = (q.x - p.x).hypot(q.y - p.y);
            if l > best {
                best = l;
                u = Vec2::new((q.x - p.x) / l, (q.y - p.y) / l);
            }
        }
        let v = Vec2::new(-u.y, u.x);
        for axis in [u, v] {
            let t: Vec<f32> = fp.iter().map(|p| p.x * axis.x + p.y * axis.y).collect();
            let (lo, hi) = (t.iter().cloned().fold(f32::MAX, f32::min) - PRIVATE_PATIO_M, t.iter().cloned().fold(f32::MIN, f32::max) + PRIVATE_PATIO_M);
            for (at, n) in [(lo, axis), (hi, Vec2::new(-axis.x, -axis.y))] {
                let clipped = clip_half(&o, Vec2::new(axis.x * at, axis.y * at), n);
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
        if !point_in_polygon(cj, &map.lots[li].outline) {
            continue;
        }
        let mid = Vec2::new((c.x + cj.x) * 0.5, (c.y + cj.y) * 0.5);
        let n = Vec2::new(c.x - cj.x, c.y - cj.y);
        if n.x.hypot(n.y) < 0.5 {
            continue;
        }
        let clipped = clip_half(&o, mid, n);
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
    crate::par::map(&lived, |&bi| home(map, grid, real_lots, bi)).into_iter().flatten().collect()
}

fn home(map: &MapData, grid: &WalkGrid, real_lots: usize, bi: usize) -> Option<Home> {
        let b = &map.buildings[bi];
        let c = centroid(&b.footprint);
        let lot = lot_of(map, c);
        let outline = match lot {
            Some(li) => home_share(map, li, bi),
            None => {
                let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for p in &b.footprint {
                    x0 = x0.min(p.x);
                    y0 = y0.min(p.y);
                    x1 = x1.max(p.x);
                    y1 = y1.max(p.y);
                }
                vec![Vec2::new(x0 - 8.0, y0 - 8.0), Vec2::new(x1 + 8.0, y0 - 8.0), Vec2::new(x1 + 8.0, y1 + 8.0), Vec2::new(x0 - 8.0, y1 + 8.0)]
            }
        };
        let kind = match b.kind {
            BuildingKind::Apartments => HomeKind::Flat,
            BuildingKind::Terrace => HomeKind::Terrace,
            _ => HomeKind::House,
        };
        let road = nearest_road(map, c);
        let front_dir = road.map_or(Vec2::new(0.0, -1.0), |(q, ..)| norm(Vec2::new(q.x - c.x, q.y - c.y)));
        let doors = entries(map, bi as u32);
        let people_doors: Vec<&(Vec2, Vec2, PassageKind)> = doors.iter().filter(|d| d.2 != PassageKind::GarageDoorGap).collect();
        let toward = road.map_or(c, |r| r.0);
        let clear = |p: Vec2| !map.buildings.iter().enumerate().any(|(j, ob)| j != bi && point_in_polygon(p, &ob.footprint));
        let mut doors_by: Vec<(Vec2, Vec2)> = people_doors.iter().map(|d| (d.0, d.1)).collect();
        if let Some(d) = sim::map::door_of(b, &map.roads) {
            let front = Vec2::new(d.at.x + d.out.x * 0.55, d.at.y + d.out.y * 0.55);
            let inn = Vec2::new(d.at.x - d.out.x * 0.4, d.at.y - d.out.y * 0.4);
            if clear(front) && !doors_by.iter().any(|x| dist(x.0, front) < 0.8) {
                doors_by.push((front, inn));
            }
        }
        doors_by.sort_by(|a, b| dist(a.0, toward).total_cmp(&dist(b.0, toward)));
        let open = |p: Vec2| grid.nearest_walkable(p, 1.0).is_some();
        let to_street = |p: Vec2| street_from(grid, p).is_some();
        let front = doors_by
            .iter()
            .copied()
            .find(|d| clear(d.0) && open(d.0) && to_street(d.0))
            .or_else(|| doors_by.iter().copied().find(|d| open(d.0) && to_street(d.0)))
            .or_else(|| doors_by.iter().copied().find(|d| clear(d.0) && open(d.0)))
            .or_else(|| doors_by.iter().copied().find(|d| open(d.0)))
            .or_else(|| doors_by.first().copied());
        let (front_door, front_in) = front?;
        let kerb = {
            let k = kerb_of(map, front_door);
            if grid.find_path(front_door, k, 30.0, 60_000).is_some_and(|q| q.last().is_some_and(|e| dist(*e, k) < 3.0)) {
                k
            } else {
                street_from(grid, front_door).unwrap_or(k)
            }
        };
        let back = people_doors
            .iter()
            .filter(|d| {
                let v = Vec2::new(d.0.x - c.x, d.0.y - c.y);
                v.x * front_dir.x + v.y * front_dir.y < 0.0 && dist(d.0, front_door) > 3.0 && open(d.0)
            })
            .max_by(|a, b| dist(a.0, front_door).total_cmp(&dist(b.0, front_door)))
            .map(|d| (d.0, d.1));
        let garage = garage_of(map, bi as u32).or_else(|| {
            let mut gs: Vec<(f32, usize)> = map
                .buildings
                .iter()
                .enumerate()
                .filter(|(_, g)| g.kind == BuildingKind::Garage && area(&g.footprint) >= crate::lots::MIN_GARAGE_M2 && point_in_polygon(centroid(&g.footprint), &outline))
                .map(|(gi, g)| (dist(centroid(&g.footprint), c), gi))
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
            if !point_in_polygon(yc, &outline) {
                continue;
            }
            yard_objects.push(yi as u32);
            let v = Vec2::new(yc.x - c.x, yc.y - c.y);
            if v.x * front_dir.x + v.y * front_dir.y >= 0.0 {
                fo += 1;
            } else {
                bo += 1;
            }
            if y.source != Source::Generated {
                observed += 1;
            }
            match y.kind {
                YardKind::Driveway => {
                    let at = garage.as_ref().map_or(c, |g| Vec2::new(g.mid.x + g.out.x * 1.5, g.mid.y + g.out.y * 1.5));
                    let d = if point_in_polygon(at, &y.outline) { 0.0 } else { sim::map::dist_to_boundary(&y.outline, at) };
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
        let props: Vec<u32> = map
            .props
            .iter()
            .enumerate()
            .filter(|(_, p)| matches!(p.kind, PropKind::Bin | PropKind::Compost | PropKind::Dumpster) && point_in_polygon(p.pos, &outline))
            .filter(|(_, p)| kind == HomeKind::Flat || p.kind != PropKind::Dumpster)
            .map(|(i, _)| i as u32)
            .collect();
        let rooms: Vec<(RoomKind, Vec2)> = map
            .interiors
            .iter()
            .find(|i| i.building == bi as u32)
            .map(|it| {
                let ground = it.levels.iter().enumerate().filter(|(_, l)| l.floor_z > b.base_m - 0.5).min_by(|a, b| a.1.floor_z.total_cmp(&b.1.floor_z)).map(|(i, _)| i as u8);
                it.rooms.iter().filter(|r| Some(r.level) == ground || r.kind == RoomKind::Bedroom || kind == HomeKind::Flat).map(|r| (r.kind, centroid(&r.outline))).collect()
            })
            .unwrap_or_default();
        let back_garden_m2 = if kind == HomeKind::Flat {
            0.0
        } else {
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for p in &outline {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
            let mut n = 0u32;
            let mut y = y0;
            while y <= y1 {
                let mut x = x0;
                while x <= x1 {
                    let p = Vec2::new(x, y);
                    let v = Vec2::new(p.x - c.x, p.y - c.y);
                    if v.x * front_dir.x + v.y * front_dir.y < -2.0 && point_in_polygon(p, &outline) && grid.walkable(p) {
                        n += 1;
                    }
                    x += 0.5;
                }
                y += 0.5;
            }
            n as f32 * 0.25
        };
        let real_lot = lot.is_some_and(|l| l < real_lots);
        let flats = if kind == HomeKind::Flat { super::people::flats_in(area(&b.footprint), b.storey_count()) } else { 1 };
        let mut home = Home {
            reachable: reach_from(grid, &[front_door, back.map_or(front_door, |b| b.0)], 12_000),
            prop: Property {
                lot: lot.map(|l| l as u32),
                outline,
                home: bi as u32,
                front_door,
                back_door: back.map(|b| b.0),
                kerb,
                garage: None,
                driveway,
                things: Vec::new(),
                yard_objects,
                front_objects: fo,
                back_objects: bo,
                score: 0.0,
                added: Vec::new(),
            },
            centre: c,
            front_dir,
            garage,
            rooms,
            front_in,
            back_in: back.map(|b| b.1),
            real_lot,
            observed,
            props,
            cars,
            back_garden_m2,
            kind,
            flats,
            hints,
        };
        home.prop.score = score(&home);
        Some(home)
}

pub fn score(h: &Home) -> f32 {
    let mut s = 0.0;
    if h.real_lot {
        s += 2.0;
    } else if h.prop.lot.is_some() {
        s += 0.5;
    }
    if h.prop.back_door.is_some() {
        s += 1.0;
    }
    if h.garage.is_some() {
        s += 1.0;
    }
    if h.prop.driveway.is_some() {
        s += 1.0;
    }
    if !h.cars.is_empty() {
        s += 0.5;
    }
    if !h.props.is_empty() {
        s += 0.5;
    }
    if h.rooms.len() >= 3 {
        s += 0.5;
    }
    s += 0.4 * (h.prop.front_objects.min(4) + h.prop.back_objects.min(6)) as f32;
    s += 0.3 * h.observed.min(8) as f32;
    s += (h.back_garden_m2 / 20.0).min(1.5);
    s
}

pub fn reach_from(grid: &WalkGrid, from: &[Vec2], limit: usize) -> std::collections::HashSet<(u32, u32)> {
    let owners: Vec<_> = std::iter::once(0).chain(from.iter().map(|p| grid.domain_at(*p))).collect();
    let mut seen = std::collections::HashSet::new();
    let mut queue = std::collections::VecDeque::new();
    for p in from {
        if let Some(c) = grid.nearest_walkable(*p, 1.5).and_then(|q| grid.cell_of(q)) {
            if seen.insert(c) {
                queue.push_back(c);
            }
        }
    }
    while let Some(c) = queue.pop_front() {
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
    seen
}
