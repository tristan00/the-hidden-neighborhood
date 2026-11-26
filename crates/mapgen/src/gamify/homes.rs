//! Homes as properties: each house, terrace and block of flats with its lot (its own part of a shared one), its doors
//! (from the generated interior), its garage and garage door, its driveway, and every yard object and prop on the lot,
//! split into front and back. Each gets a score for how completely the sources describe it (a cap on households, for
//! tests, takes the best-described first).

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

/// A garage and its door.
#[derive(Clone, Debug)]
pub struct Garage {
    pub building: u32,
    /// The door's ends, its middle and the way out through it.
    pub a: Vec2,
    pub b: Vec2,
    pub mid: Vec2,
    pub out: Vec2,
    /// Where a car stands inside, nose in.
    pub bay: Vec2,
}

/// A home as phase 2 sees it: the sim's [`Property`] plus what planning needs.
#[derive(Clone, Debug)]
pub struct Home {
    pub prop: Property,
    pub centre: Vec2,
    /// From the house toward its street.
    pub front_dir: Vec2,
    pub garage: Option<Garage>,
    /// Ground-floor (and other) rooms: kind and middle.
    pub rooms: Vec<(RoomKind, Vec2)>,
    /// Inside the front and back doors.
    pub front_in: Vec2,
    pub back_in: Option<Vec2>,
    /// The lot is a parcel from a register, not drawn by the generator.
    pub real_lot: bool,
    /// Observed (not generated) yard objects on the lot.
    pub observed: u32,
    /// Bins, compost and the like on the lot (map prop indices).
    pub props: Vec<u32>,
    /// The cars the photo showed on the lot (yard object indices).
    pub cars: Vec<u32>,
    /// Square metres of open garden behind the house.
    pub back_garden_m2: f32,
    pub kind: HomeKind,
    /// Households living in it: 1, or one per flat in a block.
    pub flats: u32,
    /// What the lot shows that bears on who lives there.
    pub hints: LotHints,
}

/// The nearest point on any road to `p`, with the road's width.
pub fn nearest_road(map: &MapData, p: Vec2) -> Option<(Vec2, f32, usize, usize)> {
    let mut best: Option<(f32, Vec2, f32, usize, usize)> = None;
    for (ri, r) in map.roads.iter().enumerate() {
        for (si, w) in r.points.windows(2).enumerate() {
            let q = nearest_on_segment(p, w[0], w[1]);
            let d = dist(p, q);
            if best.map_or(true, |b| d < b.0) {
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

/// Where the front path meets the pavement: the road's edge plus a metre, on the house's side.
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

/// The building's outside doors: (outside point, inside point, is a garage door).
fn entries(map: &MapData, b: u32) -> Vec<(Vec2, Vec2, PassageKind)> {
    let Some(it) = map.interiors.iter().find(|i| i.building == b) else { return Vec::new() };
    it.passages
        .iter()
        .filter(|p| matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor | PassageKind::GarageDoorGap) && p.bottom_z < 1.2)
        .filter_map(|p| {
            let fp = &map.buildings[b as usize].footprint;
            let (out, inn) = if !point_in_polygon(p.a, fp) { (p.a, p.b) } else if !point_in_polygon(p.b, fp) { (p.b, p.a) } else { return None };
            let d = norm(Vec2::new(out.x - inn.x, out.y - inn.y));
            let w = if p.kind == PassageKind::GarageDoorGap { p.half_width_m } else { 0.0 };
            let _ = w;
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
    // Nose in, the car's middle about 3 m in from the door (or the garage's middle in a short one).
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

/// The walk grid's cells on a street (a carriageway, its verge or sidewalk).
fn street_cells(map: &MapData, grid: &WalkGrid) -> Vec<bool> {
    let mut v = vec![false; (grid.w * grid.h) as usize];
    for r in &map.roads {
        let half = r.outer_half();
        for s in r.points.windows(2) {
            let (lo, hi) = (Vec2::new(s[0].x.min(s[1].x) - half, s[0].y.min(s[1].y) - half), Vec2::new(s[0].x.max(s[1].x) + half, s[0].y.max(s[1].y) + half));
            let (Some(a), Some(b)) = (grid.cell_of(Vec2::new(lo.x.max(0.0), lo.y.max(0.0))), grid.cell_of(Vec2::new(hi.x.min(map.width - 0.01), hi.y.min(map.height - 0.01)))) else { continue };
            for y in a.1..=b.1 {
                for x in a.0..=b.0 {
                    if sim::map::dist_seg(grid.centre((x, y)), s[0], s[1]) <= half {
                        v[(y * grid.w + x) as usize] = true;
                    }
                }
            }
        }
    }
    v
}

/// The nearest street cell (by walking) from `p`, within 20 000 cells of walking ground: where a way out of the house
/// there meets the street.
fn street_from(grid: &WalkGrid, streets: &[bool], p: Vec2) -> Option<Vec2> {
    let start = grid.cell_of(grid.nearest_walkable(p, 1.0)?)?;
    let mut seen = std::collections::HashSet::new();
    let mut queue = std::collections::VecDeque::new();
    seen.insert(start);
    queue.push_back(start);
    while let Some(c) = queue.pop_front() {
        if streets[(c.1 * grid.w + c.0) as usize] {
            return Some(grid.centre(c));
        }
        if seen.len() > 20_000 {
            return None;
        }
        for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (c.0 as i64 + dx, c.1 as i64 + dy);
            if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 {
                continue;
            }
            let n = (nx as u32, ny as u32);
            if !grid.is_blocked_cell(n) && seen.insert(n) {
                queue.push_back(n);
            }
        }
    }
    None
}

/// Keep the part of `poly` on the side of the line through `m` facing `n` (Sutherland-Hodgman, one half-plane).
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

/// Whether a building is a home: a house or terrace of 30 m2 or more (smaller pieces are annexes and garages
/// mapped as houses), or a block of flats.
pub fn is_home(b: &sim::map::Building) -> bool {
    (matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && area(&b.footprint) >= 30.0) || b.kind == BuildingKind::Apartments
}

/// The part of lot `li` that belongs to home `bi` when other homes stand on it: split along the bisectors between
/// the homes' middles.
pub fn home_share(map: &MapData, li: usize, bi: usize) -> Vec<Vec2> {
    let c = centroid(&map.buildings[bi].footprint);
    let mut o = map.lots[li].outline.clone();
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

/// The lot a home stands on: a residential one, else any.
pub fn lot_of(map: &MapData, c: Vec2) -> Option<usize> {
    map.lots.iter().position(|l| l.residential && point_in_polygon(c, &l.outline)).or_else(|| map.lots.iter().position(|l| point_in_polygon(c, &l.outline)))
}

/// Every home on the map (houses, terraces, blocks of flats) as a [`Home`], scored. `grid` is the people's walk
/// grid (for the open garden behind the house). A lot holding several homes (semis, a terrace row on one parcel, a
/// house and a block) is split between them: each takes the part of the lot nearer its own middle than the others'.
pub fn homes(map: &MapData, grid: &WalkGrid, real_lots: usize) -> Vec<Home> {
    let mut out = Vec::new();
    let streets = street_cells(map, grid);
    for bi in (0..map.buildings.len()).filter(|&i| is_home(&map.buildings[i])) {
        let b = &map.buildings[bi];
        let c = centroid(&b.footprint);
        let lot = lot_of(map, c);
        let outline = match lot {
            Some(li) => home_share(map, li, bi),
            None => {
                // No lot: a box 8 m round the house.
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
        // The front door: the interior's outside door nearest the road whose step is open ground with a way to the
        // street (a door the data put against a neighbour's wall or an extension is no way out), else the first
        // with open ground before it, else a point on the house's wall that has both (the way in from the street).
        let mut doors_by: Vec<(Vec2, Vec2)> = people_doors.iter().map(|d| (d.0, d.1)).collect();
        doors_by.sort_by(|a, b| dist(a.0, toward).total_cmp(&dist(b.0, toward)));
        let open = |p: Vec2| grid.nearest_walkable(p, 1.0).is_some();
        let to_street = |p: Vec2| street_from(grid, &streets, p).is_some();
        let wall_points = || {
            let n = b.footprint.len();
            let mut pts: Vec<(Vec2, Vec2)> = Vec::new();
            for i in 0..n {
                let (a, q) = (b.footprint[i], b.footprint[(i + 1) % n]);
                let len = dist(a, q);
                let o = {
                    let m = Vec2::new((a.x + q.x) * 0.5, (a.y + q.y) * 0.5);
                    norm(Vec2::new(m.x - c.x, m.y - c.y))
                };
                let k = (len / 1.5).floor().max(1.0) as usize;
                for j in 0..k {
                    let t = (j as f32 + 0.5) / k as f32;
                    let m = Vec2::new(a.x + (q.x - a.x) * t, a.y + (q.y - a.y) * t);
                    pts.push((Vec2::new(m.x + o.x * 0.8, m.y + o.y * 0.8), Vec2::new(m.x - o.x * 0.8, m.y - o.y * 0.8)));
                }
            }
            pts.sort_by(|a, b| dist(a.0, toward).total_cmp(&dist(b.0, toward)));
            pts
        };
        let front = doors_by
            .iter()
            .copied()
            .find(|d| open(d.0) && to_street(d.0))
            .or_else(|| wall_points().into_iter().filter(|d| grid.walkable(d.0)).take(12).find(|d| to_street(d.0)))
            .or_else(|| doors_by.iter().copied().find(|d| open(d.0)))
            .or_else(|| wall_points().into_iter().find(|d| grid.walkable(d.0)))
            .or_else(|| doors_by.first().copied())
            .or_else(|| wall_points().into_iter().next());
        let Some((front_door, front_in)) = front else {
            continue;
        };
        // Where the front path meets the street: the nearest kerb, else the nearest street its way out reaches.
        let kerb = {
            let k = kerb_of(map, front_door);
            if grid.find_path(front_door, k, 30.0, 60_000).is_some_and(|q| q.last().is_some_and(|e| dist(*e, k) < 3.0)) {
                k
            } else {
                street_from(grid, &streets, front_door).unwrap_or(k)
            }
        };
        // The back door: on the garden side, its step on open ground.
        let back = people_doors
            .iter()
            .filter(|d| {
                let v = Vec2::new(d.0.x - c.x, d.0.y - c.y);
                v.x * front_dir.x + v.y * front_dir.y < 0.0 && dist(d.0, front_door) > 3.0 && open(d.0)
            })
            .max_by(|a, b| dist(a.0, front_door).total_cmp(&dist(b.0, front_door)))
            .map(|d| (d.0, d.1));
        // Garage: an attached one in the house's interior, else the garage building on its part of the lot nearest it.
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
                    // The drive that serves the garage door, else the one nearest the house.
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
                let ground = it.levels.iter().enumerate().filter(|(_, l)| l.floor_z > -0.5).min_by(|a, b| a.1.floor_z.total_cmp(&b.1.floor_z)).map(|(i, _)| i as u8);
                it.rooms.iter().filter(|r| Some(r.level) == ground || r.kind == RoomKind::Bedroom || kind == HomeKind::Flat).map(|r| (r.kind, centroid(&r.outline))).collect()
            })
            .unwrap_or_default();
        // Open garden behind the house: walkable half-metre cells in its part of the lot behind its middle line.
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
        out.push(home);
    }
    out
}

/// How completely the sources describe a home: a real parcel, both doors, a garage, a driveway, the yard objects
/// the photo and the elevation survey showed in front and behind, bins, a car, rooms, and a garden to sit in.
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
    // A garden: some is good, a usable one (20 m2+) better.
    s += (h.back_garden_m2 / 20.0).min(1.5);
    s
}

/// Hang a gate where a home's front door opens onto a pocket of ground that fences close off from every street: in the
/// fence nearest the door whose far side leads to one. Returns how many gates were hung.
pub fn open_ways_out(map: &mut MapData, grid: &WalkGrid, homes: &[Home]) -> usize {
    let streets = street_cells(map, grid);
    let mut hung = 0;
    for h in homes {
        if street_from(grid, &streets, h.prop.front_door).is_some() {
            continue;
        }
        let Some(start) = grid.nearest_walkable(h.prop.front_door, 1.0).and_then(|q| grid.cell_of(q)) else { continue };
        // The pocket the door opens onto.
        let mut pocket = std::collections::HashSet::new();
        let mut stack = vec![start];
        pocket.insert(start);
        while let Some(c) = stack.pop() {
            if pocket.len() > 20_000 {
                break;
            }
            for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (c.0 as i64 + dx, c.1 as i64 + dy);
                if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 {
                    continue;
                }
                let n = (nx as u32, ny as u32);
                if !grid.is_blocked_cell(n) && pocket.insert(n) {
                    stack.push(n);
                }
            }
        }
        if pocket.len() > 20_000 {
            continue;
        }
        let in_pocket = |p: Vec2| grid.cell_of(p).is_some_and(|c| pocket.contains(&c));
        // The fence places with the pocket on one side and a way to a street on the other, nearest the door first.
        let mut best: Option<(f32, usize, f32)> = None;
        for (fi, f) in map.fences.iter().enumerate() {
            let len = f.length();
            if len < 1.4 {
                continue;
            }
            let mut s0 = 0.0;
            for w in f.points.windows(2) {
                let l = dist(w[0], w[1]);
                let d = norm(Vec2::new(w[1].x - w[0].x, w[1].y - w[0].y));
                let n = Vec2::new(-d.y, d.x);
                let k = (l / 0.5).floor() as usize;
                for j in 1..k {
                    let t = j as f32 * 0.5;
                    let s = s0 + t;
                    if s < 0.6 || s > len - 0.6 {
                        continue;
                    }
                    let p = Vec2::new(w[0].x + d.x * t, w[0].y + d.y * t);
                    let dd = dist(p, h.prop.front_door);
                    if dd > 40.0 || best.is_some_and(|b| dd >= b.0) {
                        continue;
                    }
                    let (a, b) = (Vec2::new(p.x + n.x * 0.7, p.y + n.y * 0.7), Vec2::new(p.x - n.x * 0.7, p.y - n.y * 0.7));
                    let (inside, outside) = if in_pocket(a) { (a, b) } else if in_pocket(b) { (b, a) } else { continue };
                    let _ = inside;
                    if !grid.walkable(outside) || in_pocket(outside) {
                        continue;
                    }
                    let taken = map.openings.iter().any(|o| o.fence == fi as u32 && o.s0 < s + 0.6 && o.s1 > s - 0.6);
                    if taken || street_from(grid, &streets, outside).is_none() {
                        continue;
                    }
                    best = Some((dd, fi, s));
                }
                s0 += l;
            }
        }
        if let Some((_, fi, s)) = best {
            let f = &map.fences[fi];
            let kind = if f.material == sim::map::FenceMaterial::Hedge { sim::map::OpeningKind::Gap } else { sim::map::OpeningKind::Gate };
            let top = if kind == sim::map::OpeningKind::Gap { f.height * 100.0 } else { crate::lots::GATE_GAP_CM.min(f.height * 100.0 - 1.0) };
            map.openings.push(sim::map::Opening { fence: fi as u32, s0: s - 0.45, s1: s + 0.45, bottom_cm: 0.0, top_cm: top, kind });
            hung += 1;
        }
    }
    hung
}

/// The walk-grid cells a person reaches on foot from `from` (each point's nearest open cell), at most `limit` of them:
/// what of a lot its people can get to.
pub fn reach_from(grid: &WalkGrid, from: &[Vec2], limit: usize) -> std::collections::HashSet<(u32, u32)> {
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
        for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (c.0 as i64 + dx, c.1 as i64 + dy);
            if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 {
                continue;
            }
            let n = (nx as u32, ny as u32);
            if !grid.is_blocked_cell(n) && seen.insert(n) {
                queue.push_back(n);
            }
        }
    }
    seen
}
