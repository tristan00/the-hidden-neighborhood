//! Homes as properties: each house with its lot, its doors (from the generated interior), its garage and garage
//! door, its driveway, and every yard object and prop on the lot, split into front and back. Each gets a score for
//! how completely the sources describe it, so the people go to the best-known homes.

use sim::map::{PassageKind, RoomKind};
use sim::map::{point_in_polygon, BuildingKind, MapData, PropKind, Source, Vec2, YardKind};
use sim::town::{Property, WalkGrid};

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

/// Every house and terrace home on the map as a [`Home`], scored. `grid` is the people's walk grid (for the open
/// garden behind the house).
pub fn homes(map: &MapData, grid: &WalkGrid, real_lots: usize) -> Vec<Home> {
    let mut out = Vec::new();
    for (bi, b) in map.buildings.iter().enumerate() {
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) {
            continue;
        }
        let c = centroid(&b.footprint);
        let lot = map.lots.iter().position(|l| l.residential && point_in_polygon(c, &l.outline)).or_else(|| map.lots.iter().position(|l| point_in_polygon(c, &l.outline)));
        let outline = match lot {
            Some(li) => map.lots[li].outline.clone(),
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
        // Skip lots that hold more than one home (flats on a shared parcel): whose garden is it?
        let homes_on_lot = map.buildings.iter().filter(|o| matches!(o.kind, BuildingKind::House | BuildingKind::Terrace) && point_in_polygon(centroid(&o.footprint), &outline)).count();
        if lot.is_some() && homes_on_lot > 1 {
            continue;
        }
        let road = nearest_road(map, c);
        let front_dir = road.map_or(Vec2::new(0.0, -1.0), |(q, ..)| norm(Vec2::new(q.x - c.x, q.y - c.y)));
        let doors = entries(map, bi as u32);
        let people_doors: Vec<&(Vec2, Vec2, PassageKind)> = doors.iter().filter(|d| d.2 != PassageKind::GarageDoorGap).collect();
        let toward = road.map_or(c, |r| r.0);
        let front = people_doors.iter().min_by(|a, b| dist(a.0, toward).total_cmp(&dist(b.0, toward))).map(|d| (d.0, d.1));
        let Some((front_door, front_in)) = front.or_else(|| {
            // No interior doors: the middle of the wall that faces the road.
            let n = b.footprint.len();
            (0..n)
                .map(|i| {
                    let (a, q) = (b.footprint[i], b.footprint[(i + 1) % n]);
                    let m = Vec2::new((a.x + q.x) * 0.5, (a.y + q.y) * 0.5);
                    let o = norm(Vec2::new(m.x - c.x, m.y - c.y));
                    (Vec2::new(m.x + o.x * 0.8, m.y + o.y * 0.8), Vec2::new(m.x - o.x * 0.8, m.y - o.y * 0.8))
                })
                .filter(|(p, _)| grid.walkable(*p))
                .min_by(|a, b| dist(a.0, toward).total_cmp(&dist(b.0, toward)))
        }) else {
            continue;
        };
        let back = people_doors
            .iter()
            .filter(|d| {
                let v = Vec2::new(d.0.x - c.x, d.0.y - c.y);
                v.x * front_dir.x + v.y * front_dir.y < 0.0 && dist(d.0, front_door) > 3.0
            })
            .max_by(|a, b| dist(a.0, front_door).total_cmp(&dist(b.0, front_door)))
            .map(|d| (d.0, d.1));
        // Garage: an attached one in the house's interior, else a garage building on the lot.
        let garage = garage_of(map, bi as u32).or_else(|| {
            map.buildings
                .iter()
                .enumerate()
                .filter(|(_, g)| g.kind == BuildingKind::Garage && point_in_polygon(centroid(&g.footprint), &outline))
                .find_map(|(gi, _)| garage_of(map, gi as u32))
        });
        let mut yard_objects = Vec::new();
        let (mut fo, mut bo, mut observed) = (0, 0, 0);
        let mut driveway = None;
        let mut cars = Vec::new();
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
                YardKind::Driveway if driveway.is_none() => driveway = Some(yi as u32),
                YardKind::Car => cars.push(yi as u32),
                _ => {}
            }
        }
        let props: Vec<u32> = map
            .props
            .iter()
            .enumerate()
            .filter(|(_, p)| matches!(p.kind, PropKind::Bin | PropKind::Compost | PropKind::Dumpster) && point_in_polygon(p.pos, &outline))
            .map(|(i, _)| i as u32)
            .collect();
        let rooms: Vec<(RoomKind, Vec2)> = map
            .interiors
            .iter()
            .find(|i| i.building == bi as u32)
            .map(|it| {
                let ground = it.levels.iter().enumerate().filter(|(_, l)| l.floor_z > -0.5).min_by(|a, b| a.1.floor_z.total_cmp(&b.1.floor_z)).map(|(i, _)| i as u8);
                it.rooms.iter().filter(|r| Some(r.level) == ground || r.kind == RoomKind::Bedroom).map(|r| (r.kind, centroid(&r.outline))).collect()
            })
            .unwrap_or_default();
        // Open garden behind the house: walkable half-metre cells in the lot behind the house's middle line.
        let back_garden_m2 = {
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
        let mut home = Home {
            prop: Property {
                lot: lot.map(|l| l as u32),
                outline,
                home: bi as u32,
                front_door,
                back_door: back.map(|b| b.0),
                kerb: kerb_of(map, front_door),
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
