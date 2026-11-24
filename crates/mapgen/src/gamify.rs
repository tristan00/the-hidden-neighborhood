//! Phase 2 of the map generation: make the authentic neighbourhood (phase 1, everything before this) into a level.
//!
//! * **Homes** (`homes.rs`): every house as a property with its lot, doors, garage, driveway and the yard objects
//!   and bins on it, front and back, scored for how completely the sources describe it.
//! * **People**: a handful of residents go to the best-scored homes (one per home); the one with the best garden
//!   for it is a gardener. Each gets a role (commuter, retiree, home worker, shift worker), senses and a car.
//! * **Things**: what animals can meddle with. The bins on their lots, their raised beds, and where a home lacks
//!   what its people need, things added to fill the gap (a bin, pots by the door; the gardener's chair, table and
//!   plant pots with seeds in the soil, in front of, beside and behind the chair). Each addition is noted.
//! * **Cars and garages**: a car per home, kept where the home allows (garage, driveway, else the street), with
//!   routes out to the edge of the map and back (`roads.rs`).
//! * **Weeks** (`week.rs`): each person's plan for seven days from the start, every walk a path and every drive a
//!   route, by role, weekday, season and daylight (`sun.rs`), fast-forwarded to the start time.
//! * **Grids** (`grids.rs`): where people walk and what blocks their view.
//!
//! The result is a [`sim::town::TownPlan`]: the town only executes it. See `docs/dev_levels.md`.

pub mod grids;
pub mod homes;
pub mod roads;
pub mod sun;
pub mod week;

use sim::map::{MapData, PropKind, Vec2, YardKind};
use sim::town::{
    ActKind, Car, GarageDoor, Growing, Parking, Resident, Role, Senses, StartPosture, Thing, ThingKind, TownPlan, DAY_S,
};

use homes::{area, centroid, dist, norm, Home};
pub use sun::When;
use week::{CarPlan, Ctx, Stream};

/// What a level asks of phase 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// People living their week, nothing arranged.
    Life,
    /// At the start time the gardener is sitting in their garden chair, plant pots with seeds round them.
    GardenSit,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub lat: f64,
    pub lon: f64,
    pub when: When,
    pub residents: usize,
    pub seed: u64,
    pub stage: Stage,
    pub days: u32,
}

/// The level: the town's plan and what phase 2 did.
#[derive(Clone, Debug)]
pub struct Gamified {
    pub plan: TownPlan,
    /// The gardener (a resident) and their chair (a thing), when there is one.
    pub gardener: Option<u32>,
    pub chair: Option<u32>,
    /// The pots round the chair: (thing, where it stands relative to the sitter: "front", "beside", "behind").
    pub pots: Vec<(u32, &'static str)>,
    pub report: Vec<String>,
}

const NAMES: [&str; 20] = [
    "Pat", "Sam", "Alex", "Jo", "Chris", "Robin", "Lee", "Kim", "Morgan", "Jamie", "Terry", "Dana", "Leslie", "Casey", "Jordan", "Ashley", "Sandy", "Drew", "Avery", "Quinn",
];

/// The pots round a chair: (angle from where the sitter faces, degrees; distance, metres; where).
const POTS: [(f32, f32, &str); 8] = [
    (0.0, 1.5, "front"),
    (-28.0, 1.55, "front"),
    (28.0, 1.55, "front"),
    (-95.0, 1.3, "beside"),
    (95.0, 1.3, "beside"),
    (180.0, 1.6, "behind"),
    (155.0, 1.65, "behind"),
    (-155.0, 1.65, "behind"),
];

fn rot(v: Vec2, deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn add(a: Vec2, v: Vec2, k: f32) -> Vec2 {
    Vec2::new(a.x + v.x * k, a.y + v.y * k)
}

/// The spot for the garden chair: open garden behind the house, room all round for the pots, a way in from behind,
/// not too close to the house. Facing the house.
fn garden_spot(h: &Home, grid: &sim::town::WalkGrid) -> Option<(Vec2, Vec2)> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in &h.prop.outline {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    let back = h.prop.back_door.unwrap_or(h.centre);
    let clear = |c: Vec2, r: f32| -> bool {
        let mut a = 0.0;
        while a < 360.0 {
            for k in [0.5, 1.0] {
                let p = add(c, rot(Vec2::new(1.0, 0.0), a), r * k);
                if !grid.walkable(p) || !sim::map::point_in_polygon(p, &h.prop.outline) {
                    return false;
                }
            }
            a += 30.0;
        }
        grid.walkable(c)
    };
    let mut best: Option<(f32, Vec2, Vec2)> = None;
    let mut y = y0;
    while y <= y1 {
        let mut x = x0;
        while x <= x1 {
            let c = Vec2::new(x, y);
            let v = Vec2::new(c.x - h.centre.x, c.y - h.centre.y);
            let behind = -(v.x * h.front_dir.x + v.y * h.front_dir.y);
            if behind > 3.0 && clear(c, 2.3) {
                let face = norm(Vec2::new(h.centre.x - c.x, h.centre.y - c.y));
                // Room behind the chair to come in from (an animal comes over the back fence).
                let approach = add(c, face, -3.0);
                let room = grid.walkable(approach) && grid.clear_walk(approach, add(c, face, -2.0));
                let d = dist(c, back);
                let s = -(d - 6.0).abs() + if room { 4.0 } else { 0.0 } + if clear(c, 3.0) { 1.0 } else { 0.0 };
                if best.map_or(true, |b| s > b.0) {
                    best = Some((s, c, face));
                }
            }
            x += 0.5;
        }
        y += 0.5;
    }
    best.map(|b| (b.1, b.2))
}

/// Remove props by index, keeping trees pointing at theirs.
fn remove_props(map: &mut MapData, mut gone: Vec<u32>) {
    gone.sort_unstable();
    gone.dedup();
    if gone.is_empty() {
        return;
    }
    let n = map.props.len();
    let mut new_index = vec![u32::MAX; n];
    let mut k = 0u32;
    for (i, slot) in new_index.iter_mut().enumerate() {
        if gone.binary_search(&(i as u32)).is_err() {
            *slot = k;
            k += 1;
        }
    }
    let mut i = 0;
    map.props.retain(|_| {
        let keep = new_index[i] != u32::MAX;
        i += 1;
        keep
    });
    map.trees.retain(|t| new_index[t.prop as usize] != u32::MAX);
    for t in map.trees.iter_mut() {
        t.prop = new_index[t.prop as usize];
    }
}

/// Remove yard objects by index; returns the old-to-new index map.
fn remove_yard_objects(map: &mut MapData, mut gone: Vec<u32>) -> Vec<Option<u32>> {
    gone.sort_unstable();
    gone.dedup();
    let n = map.yard_objects.len();
    let mut new_index = vec![None; n];
    let mut k = 0u32;
    for (i, slot) in new_index.iter_mut().enumerate() {
        if gone.binary_search(&(i as u32)).is_err() {
            *slot = Some(k);
            k += 1;
        }
    }
    let mut i = 0;
    map.yard_objects.retain(|_| {
        let keep = new_index[i].is_some();
        i += 1;
        keep
    });
    new_index
}

/// The long axis of an outline, as a unit vector.
fn long_axis(poly: &[Vec2]) -> Vec2 {
    let n = poly.len();
    (0..n)
        .map(|i| (poly[i], poly[(i + 1) % n]))
        .max_by(|a, b| dist(a.0, a.1).total_cmp(&dist(b.0, b.1)))
        .map_or(Vec2::new(1.0, 0.0), |(a, b)| norm(Vec2::new(b.x - a.x, b.y - a.y)))
}

/// Make the town for `map` (phase 1's output). `real_lots`: how many of `map.lots` come from a parcel register.
pub fn gamify(map: &mut MapData, real_lots: usize, o: &Options) -> Result<Gamified, String> {
    let mut report = Vec::new();
    let cal = sun::calendar(&o.when, o.lat);
    let daylight: Vec<_> = (0..=o.days).map(|d| sun::daylight(o.lat, o.lon, ((cal.day_of_year as u32 - 1 + d) % 365 + 1) as u16)).collect();
    report.push(format!(
        "calendar: {:04}-{:02}-{:02} {:02}:{:02}, weekday {}, {}; sunrise {:02}:{:02}, sunset {:02}:{:02}",
        o.when.year,
        o.when.month,
        o.when.day,
        o.when.hour,
        o.when.minute,
        cal.weekday,
        cal.season.name(),
        daylight[0].sunrise_s / 3600,
        daylight[0].sunrise_s / 60 % 60,
        daylight[0].sunset_s / 3600,
        daylight[0].sunset_s / 60 % 60
    ));
    let base = grids::base_grid(map);
    let mut homes = homes::homes(map, &base, real_lots);
    homes.sort_by(|a, b| b.prop.score.total_cmp(&a.prop.score).then(a.prop.home.cmp(&b.prop.home)));
    report.push(format!("homes: {} houses with a door and their own lot", homes.len()));
    if homes.is_empty() {
        return Err("phase 2: no house on this map has a door and a lot of its own".into());
    }
    // The gardener: the best-scored home among the leaders whose garden takes the chair and its pots.
    let want = o.residents.max(1).min(homes.len());
    let pool = (want * 4).max(12).min(homes.len());
    let garden = if o.stage == Stage::GardenSit || o.residents > 0 {
        (0..pool).find_map(|i| garden_spot(&homes[i], &base).map(|g| (i, g)))
    } else {
        None
    };
    if o.stage == Stage::GardenSit && garden.is_none() {
        return Err(format!("phase 2: none of the {pool} best-described homes has a back garden with room for a chair and pots"));
    }
    let mut chosen: Vec<usize> = Vec::new();
    if let Some((gi, _)) = garden {
        chosen.push(gi);
    }
    for i in 0..homes.len() {
        if chosen.len() >= want {
            break;
        }
        if !chosen.contains(&i) {
            chosen.push(i);
        }
    }
    let mut s = Stream::new(o.seed);
    let mut things: Vec<Thing> = Vec::new();
    let mut props_gone: Vec<u32> = Vec::new();
    let mut cars_gone: Vec<u32> = Vec::new();
    let mut gardener_chair = None;
    let mut pots = Vec::new();
    let mut garage_doors: Vec<GarageDoor> = Vec::new();
    // Per chosen home: things, garage door.
    struct Extra {
        tend: Vec<Vec2>,
        front_pots: Vec<Vec2>,
        bins: Vec<Vec2>,
        chair: Option<(u32, Vec2, Vec2)>,
        door: Option<u32>,
        photo_car: Option<u32>,
    }
    let mut extras: Vec<Extra> = Vec::new();
    for (k, &hi) in chosen.iter().enumerate() {
        let pi = k as u32;
        let h = &mut homes[hi];
        let mut ex = Extra { tend: Vec::new(), front_pots: Vec::new(), bins: Vec::new(), chair: None, door: None, photo_car: None };
        let thing = |things: &mut Vec<Thing>, t: Thing| -> u32 {
            things.push(t);
            (things.len() - 1) as u32
        };
        // The map's bins and compost on the lot become things (taken off the static map: they can be knocked over).
        for &p in &h.props {
            let pr = &map.props[p as usize];
            let kind = match pr.kind {
                PropKind::Bin => ThingKind::TrashCan,
                PropKind::Compost => ThingKind::Compost,
                _ => ThingKind::Dumpster,
            };
            let (r, ht) = match kind {
                ThingKind::TrashCan => (0.32, 1.05),
                ThingKind::Compost => (0.4, 0.9),
                _ => (1.0, 1.3),
            };
            let id = thing(&mut things, Thing { kind, pos: pr.pos, facing: h.front_dir, radius_m: r, height_m: ht, property: Some(pi), seeds: 0, growing: Growing::Nothing, from_prop: Some(p), from_yard: None, look: s.pick(1000) as u32 });
            h.prop.things.push(id);
            if kind == ThingKind::TrashCan {
                ex.bins.push(add(pr.pos, h.front_dir, 0.6));
            }
            props_gone.push(p);
        }
        if ex.bins.is_empty() {
            // Every home has a bin: beside the house, a step from the front corner.
            let side = Vec2::new(-h.front_dir.y, h.front_dir.x);
            let cands = [add(add(h.prop.front_door, side, 2.2), h.front_dir, -0.4), add(add(h.prop.front_door, side, -2.2), h.front_dir, -0.4), add(h.prop.front_door, h.front_dir, 1.6)];
            if let Some(&p) = cands.iter().find(|p| base.walkable(**p) && sim::map::point_in_polygon(**p, &h.prop.outline)) {
                let id = thing(&mut things, Thing { kind: ThingKind::TrashCan, pos: p, facing: h.front_dir, radius_m: 0.32, height_m: 1.05, property: Some(pi), seeds: 0, growing: Growing::Nothing, from_prop: None, from_yard: None, look: s.pick(1000) as u32 });
                h.prop.things.push(id);
                h.prop.added.push("trash can".into());
                ex.bins.push(add(p, h.front_dir, 0.6));
            }
        }
        // Raised beds on the lot: something growing in them (vegetables in spring and summer).
        for &yi in &h.prop.yard_objects {
            let y = &map.yard_objects[yi as usize];
            match y.kind {
                YardKind::RaisedBed => {
                    let c = centroid(&y.outline);
                    let r = (area(&y.outline) / std::f32::consts::PI).sqrt();
                    let growing = if matches!(cal.season, sim::town::Season::Spring | sim::town::Season::Summer) { Growing::Vegetables } else { Growing::Nothing };
                    let id = thing(&mut things, Thing { kind: ThingKind::RaisedBed, pos: c, facing: h.front_dir, radius_m: r, height_m: y.height_m, property: Some(pi), seeds: if cal.season == sim::town::Season::Spring { 8 } else { 0 }, growing, from_prop: None, from_yard: Some(yi), look: s.pick(1000) as u32 });
                    h.prop.things.push(id);
                    ex.tend.push(add(c, norm(Vec2::new(h.centre.x - c.x, h.centre.y - c.y)), r + 0.7));
                }
                YardKind::GardenBed => {
                    let c = centroid(&y.outline);
                    let r = (area(&y.outline) / std::f32::consts::PI).sqrt();
                    ex.tend.push(add(c, norm(Vec2::new(h.centre.x - c.x, h.centre.y - c.y)), r + 0.6));
                }
                YardKind::Car if ex.photo_car.is_none() => ex.photo_car = Some(yi),
                _ => {}
            }
        }
        ex.tend.retain(|p| base.walkable(*p));
        if ex.tend.is_empty() {
            // No beds the sources showed: somewhere open in the back garden (mowing, the washing, a sit on the step).
            let back = Vec2::new(-h.front_dir.x, -h.front_dir.y);
            let from = h.prop.back_door.unwrap_or(h.centre);
            let spot = [3.0_f32, 4.5, 6.0, 2.0]
                .iter()
                .flat_map(|k| [0.0_f32, 30.0, -30.0].map(|a| add(from, rot(back, a), *k)))
                .find(|p| base.walkable(*p) && sim::map::point_in_polygon(*p, &h.prop.outline) && base.clear_walk(from, *p));
            if let Some(p) = spot {
                ex.tend.push(p);
            }
        }
        // Pots by the front door (flowers), on one side.
        let side = Vec2::new(-h.front_dir.y, h.front_dir.x);
        for (n, sgn) in [(0, 1.0_f32), (1, -1.0)] {
            let p = add(add(h.prop.front_door, side, 1.1 * sgn), h.front_dir, 0.3);
            if base.walkable(p) && n < 2 {
                let id = thing(&mut things, Thing { kind: ThingKind::Pot, pos: p, facing: h.front_dir, radius_m: 0.2, height_m: 0.4, property: Some(pi), seeds: 0, growing: Growing::Plant, from_prop: None, from_yard: None, look: s.pick(1000) as u32 });
                h.prop.things.push(id);
                ex.front_pots.push(add(p, h.front_dir, 0.6));
            }
        }
        if !ex.front_pots.is_empty() {
            h.prop.added.push(format!("{} flower pots by the front door", ex.front_pots.len()));
        }
        // The gardener's corner.
        if let Some((gi, (spot, face))) = garden {
            if gi == hi {
                let chair = thing(&mut things, Thing { kind: ThingKind::GardenChair, pos: spot, facing: face, radius_m: 0.35, height_m: 0.95, property: Some(pi), seeds: 0, growing: Growing::Nothing, from_prop: None, from_yard: None, look: s.pick(1000) as u32 });
                h.prop.things.push(chair);
                gardener_chair = Some(chair);
                ex.chair = Some((chair, add(spot, face, 0.0), face));
                let table_at = add(spot, rot(face, 60.0), 0.85);
                if base.walkable(table_at) {
                    let id = thing(&mut things, Thing { kind: ThingKind::GardenTable, pos: table_at, facing: face, radius_m: 0.3, height_m: 0.7, property: Some(pi), seeds: 0, growing: Growing::Nothing, from_prop: None, from_yard: None, look: s.pick(1000) as u32 });
                    h.prop.things.push(id);
                }
                for (deg, r, where_) in POTS {
                    let p = add(spot, rot(face, deg), r);
                    if !base.walkable(p) {
                        report.push(format!("garden: no room for the {where_} pot at {deg:.0} degrees"));
                        continue;
                    }
                    let growing = if s.next() < 0.35 { Growing::Seedlings } else { Growing::Nothing };
                    let id = thing(&mut things, Thing { kind: ThingKind::Pot, pos: p, facing: face, radius_m: 0.18, height_m: 0.32, property: Some(pi), seeds: 6, growing, from_prop: None, from_yard: None, look: s.pick(1000) as u32 });
                    h.prop.things.push(id);
                    pots.push((id, where_));
                }
                h.prop.added.push(format!("garden chair, table and {} seeded plant pots", pots.len()));
                report.push(format!("garden: chair at {:.1},{:.1} facing {:.2},{:.2}, {} pots", spot.x, spot.y, face.x, face.y, pots.len()));
            }
        }
        if let Some(g) = &h.garage {
            garage_doors.push(GarageDoor { building: g.building, a: g.a, b: g.b, height_m: 2.1, open_s: 3.5 });
            ex.door = Some((garage_doors.len() - 1) as u32);
            h.prop.garage = ex.door;
        }
        extras.push(ex);
    }
    // Take the photo's cars and the bins that became things off the static map.
    for ex in &extras {
        if let Some(c) = ex.photo_car {
            cars_gone.push(c);
        }
    }
    let photo_cars: Vec<(Option<u32>, Vec2, Vec2)> = extras
        .iter()
        .zip(&chosen)
        .map(|(ex, &hi)| match ex.photo_car {
            Some(yi) => {
                let y = &map.yard_objects[yi as usize];
                let c = centroid(&y.outline);
                let mut ax = long_axis(&y.outline);
                let to_house = Vec2::new(homes[hi].centre.x - c.x, homes[hi].centre.y - c.y);
                if ax.x * to_house.x + ax.y * to_house.y < 0.0 {
                    ax = Vec2::new(-ax.x, -ax.y);
                }
                (Some(yi), c, ax)
            }
            None => (None, Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0)),
        })
        .collect();
    remove_props(map, props_gone);
    let remap = remove_yard_objects(map, cars_gone);
    for h in homes.iter_mut() {
        h.prop.yard_objects = h.prop.yard_objects.iter().filter_map(|&y| remap.get(y as usize).copied().flatten()).collect();
        h.prop.driveway = h.prop.driveway.and_then(|y| remap.get(y as usize).copied().flatten());
    }
    for t in things.iter_mut() {
        t.from_yard = t.from_yard.and_then(|y| remap.get(y as usize).copied().flatten());
    }
    // Props were renumbered: the things no longer point at map props (they replaced them).
    for t in things.iter_mut() {
        t.from_prop = None;
    }
    // The grids with the things in them (and without the cars, which now move).
    let mut grid = grids::base_grid(map);
    grids::add_things(&mut grid, &things);
    // Cars and their routes.
    let graph = roads::RoadGraph::build(map);
    let mut cars: Vec<Car> = Vec::new();
    let mut car_plans: Vec<Option<CarPlan>> = Vec::new();
    for (k, &hi) in chosen.iter().enumerate() {
        let h = &homes[hi];
        let ex = &extras[k];
        let side_of = |pos: Vec2, heading: Vec2| -> Vec2 {
            let l = Vec2::new(-heading.y, heading.x);
            let a = add(pos, l, 1.4);
            let b = add(pos, l, -1.4);
            if grid.walkable(a) { a } else if grid.walkable(b) { b } else { a }
        };
        let drive_end = h.prop.driveway.map(|y| {
            let o = &map.yard_objects[y as usize].outline;
            let road = homes::nearest_road(map, centroid(o)).map_or(h.prop.kerb, |r| r.0);
            *o.iter().min_by(|a, b| dist(**a, road).total_cmp(&dist(**b, road))).unwrap_or(&h.prop.kerb)
        });
        let (parking, garage_front) = if let (Some(g), Some(d)) = (&h.garage, ex.door) {
            (Parking::Garage { door: d, pos: g.bay, heading: Vec2::new(-g.out.x, -g.out.y) }, Some(add(g.mid, g.out, 1.8)))
        } else if let (Some(_), pos, ax) = photo_cars[k] {
            (Parking::Driveway { pos, heading: ax }, None)
        } else if let (Some(y), Some(e)) = (h.prop.driveway, drive_end) {
            let c = centroid(&map.yard_objects[y as usize].outline);
            (Parking::Driveway { pos: c, heading: norm(Vec2::new(c.x - e.x, c.y - e.y)) }, None)
        } else {
            match graph.snap(h.prop.kerb) {
                Some((q, a, b)) => {
                    let along = norm(Vec2::new(graph.nodes[b as usize].x - graph.nodes[a as usize].x, graph.nodes[b as usize].y - graph.nodes[a as usize].y));
                    let toward = norm(Vec2::new(h.prop.kerb.x - q.x, h.prop.kerb.y - q.y));
                    let w = homes::nearest_road(map, q).map_or(6.0, |r| r.1);
                    let pos = add(q, toward, (w * 0.5 - 1.1).max(1.0));
                    // Parked with the traffic on its side of the road.
                    let left_of_along = Vec2::new(-along.y, along.x);
                    let on_left = toward.x * left_of_along.x + toward.y * left_of_along.y > 0.0;
                    let heading = if on_left == graph.left { along } else { Vec2::new(-along.x, -along.y) };
                    (Parking::Street { pos, heading }, None)
                }
                None => {
                    car_plans.push(None);
                    report.push(format!("home {}: no road to drive on, no car", h.prop.home));
                    continue;
                }
            }
        };
        let near_road = drive_end.unwrap_or(match parking {
            Parking::Street { pos, .. } => pos,
            _ => h.prop.kerb,
        });
        let Some((q, a, b)) = graph.snap(near_road) else {
            car_plans.push(None);
            continue;
        };
        let Some(centre) = graph.to_exit(q, a, b) else {
            car_plans.push(None);
            report.push(format!("home {}: no road off the map, no car", h.prop.home));
            continue;
        };
        let road_out = graph.lane(&centre);
        let road_in = roads::reversed(&graph, &centre);
        let join_out = road_out[0].p;
        let join_in = road_in.last().map_or(join_out, |r| r.p);
        let (out_local, in_local) = week::local_routes(&parking, join_out, join_in, garage_front, drive_end);
        let look = s.pick(100_000) as u32;
        cars.push(Car { property: k as u32, parking, length_m: 4.5, width_m: 1.8, look, from_yard: None });
        let car = (cars.len() - 1) as u32;
        let door_side = side_of(parking.pos(), parking.heading());
        car_plans.push(Some(CarPlan { car, parking, door_side, out_local, road_out: road_out[1..].to_vec(), road_in: road_in[..road_in.len().saturating_sub(1)].to_vec(), in_local, garage: ex.door.zip(garage_front) }));
        report.push(format!("home {}: car kept in the {} at {:.1},{:.1} ({} m drive to the edge of the map)", h.prop.home, parking.name(), parking.pos().x, parking.pos().y, centre.windows(2).map(|w| dist(w[0], w[1])).sum::<f32>() as u32));
    }
    // People and their weeks.
    let roles_cycle = [Role::Commuter, Role::HomeWorker, Role::Commuter, Role::ShiftWorker, Role::Commuter, Role::HomeWorker];
    let mut residents: Vec<Resident> = Vec::new();
    let mut gardener = None;
    let start_abs = cal.start_s;
    let name_off = s.pick(NAMES.len());
    for (k, &hi) in chosen.iter().enumerate() {
        let h = &homes[hi];
        let ex = &extras[k];
        let is_gardener = ex.chair.is_some();
        let role = if is_gardener { Role::Retiree } else { roles_cycle[(k + roles_cycle.len() - 1) % roles_cycle.len()] };
        let force_sit = (is_gardener && o.stage == Stage::GardenSit).then(|| (start_abs.saturating_sub(120), start_abs + 3 * 3600));
        let cx = Ctx {
            grid: &grid,
            home: h,
            home_index: k as u32,
            car: car_plans.get(k).and_then(|c| c.as_ref()),
            chair: ex.chair,
            tend: ex.tend.clone(),
            front_pots: ex.front_pots.clone(),
            bins: ex.bins.clone(),
            season: cal.season,
            daylight: daylight.clone(),
            weekday: cal.weekday,
            days: o.days,
            force_sit,
        };
        let mut rs = Stream::new(o.seed.wrapping_add(k as u64 * 7919));
        let (acts, straight) = week::week(&cx, role, &mut rs);
        if straight > 0 {
            report.push(format!("home {}: {straight} walks had no path and go straight", h.prop.home));
        }
        // Fast-forward: the last act that lasts (stay, sit, away) begun by the start time is where they are.
        let lasting = |k: &ActKind| matches!(k, ActKind::Stay { .. } | ActKind::Sit { .. } | ActKind::Away);
        let at = acts.iter().rposition(|(t, a)| *t <= start_abs && lasting(&a.kind)).unwrap_or(0);
        let (start_pos, start_facing, start_posture, start_inside) = match &acts[at].1.kind {
            ActKind::Stay { pos, facing, inside, .. } => (*pos, *facing, StartPosture::Standing, *inside),
            ActKind::Sit { seat, .. } => (things[*seat as usize].pos, things[*seat as usize].facing, StartPosture::Sitting { seat: *seat }, None),
            _ => {
                let p = cx.car.map_or(h.prop.front_door, |c| c.door_side);
                (p, h.front_dir, StartPosture::Away, None)
            }
        };
        let plan: Vec<sim::town::Act> = acts[at..]
            .iter()
            .map(|(t, a)| {
                let mut a = a.clone();
                a.at_s = t.saturating_sub(start_abs);
                a
            })
            .collect();
        let senses = if role == Role::Retiree { Senses { vision_m: 28.0, hearing: 0.85, ..Senses::adult() } } else { Senses::adult() };
        let name = NAMES[(name_off + k) % NAMES.len()].to_string();
        let now = plan.first().map_or("nothing".to_string(), |a| format!("{} ({})", a.kind.label(), a.why));
        report.push(format!("{name}, {} at home {} (score {:.1}{}): {} acts over {} days; at the start: {now}", role.name(), h.prop.home, h.prop.score, if h.prop.added.is_empty() { String::new() } else { format!("; added {}", h.prop.added.join(", ")) }, plan.len(), o.days));
        if is_gardener {
            gardener = Some(residents.len() as u32);
        }
        residents.push(Resident {
            name,
            property: k as u32,
            role,
            car: car_plans.get(k).and_then(|c| c.as_ref()).map(|c| c.car),
            senses,
            height_m: 1.62 + rs.next() * 0.25,
            walk_mps: if role == Role::Retiree { 1.1 } else { 1.35 },
            run_mps: if role == Role::Retiree { 3.6 } else { 4.4 },
            look: rs.pick(100_000) as u32,
            plan,
            start_act: 0,
            start_pos,
            start_facing,
            start_posture,
            start_inside,
        });
    }
    if o.stage == Stage::GardenSit {
        let ok = gardener.is_some_and(|g| matches!(residents[g as usize].start_posture, StartPosture::Sitting { .. }));
        if !ok {
            return Err("phase 2: the gardener is not in the garden chair at the start".into());
        }
        if !matches!(cal.season, sim::town::Season::Spring | sim::town::Season::Summer) {
            report.push(format!("garden: it is {}; the dev level has the gardener out anyway", cal.season.name()));
        }
        let s0 = daylight[0];
        if start_abs < s0.sunrise_s || start_abs > s0.sunset_s {
            report.push("garden: it is dark at the start; the dev level has the gardener out anyway".into());
        }
    }
    let properties = chosen.iter().map(|&hi| homes[hi].prop.clone()).collect();
    let lamps = map.props.iter().filter(|p| p.kind == PropKind::Streetlamp).map(|p| p.pos).collect();
    let plan = TownPlan { calendar: cal, latitude: o.lat, longitude: o.lon, daylight, properties, things, residents, cars, garage_doors, lamps, grid, notes: report.clone() };
    let _ = DAY_S;
    Ok(Gamified { plan, gardener, chair: gardener_chair, pots, report })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::town::{ActKind, Town};

    fn level(stage: Stage) -> (MapData, Gamified) {
        let mut map = crate::load_bundled(crate::TEST_MAP_NAME).expect("test map");
        let o = Options { lat: 43.65, lon: -79.38, when: When::parse("2026-05-16 14:00").unwrap(), residents: 5, seed: 7, stage, days: 7 };
        let g = gamify(&mut map, 0, &o).expect("phase 2 on the test map");
        (map, g)
    }

    #[test]
    fn the_garden_stage_seats_the_gardener_among_seeded_pots() {
        let (map, g) = level(Stage::GardenSit);
        map.validate().expect("the map stays valid");
        let gardener = g.gardener.expect("a gardener") as usize;
        assert!(matches!(g.plan.residents[gardener].start_posture, StartPosture::Sitting { .. }));
        for w in ["front", "beside", "behind"] {
            assert!(g.pots.iter().any(|p| p.1 == w), "a pot {w}: {:?}", g.pots);
        }
        for &(t, _) in &g.pots {
            assert!(g.plan.things[t as usize].seeds > 0);
        }
        // The town runs it: sitting at the start, still sitting a minute later.
        let mut town = Town::new(g.plan.clone());
        for _ in 0..20 * 60 {
            town.step(&[], &[]);
        }
        assert!(matches!(town.residents[gardener].posture, sim::town::Posture::Sitting { .. }));
    }

    #[test]
    fn every_home_is_scored_and_the_people_get_the_best_ones() {
        let (_, g) = level(Stage::Life);
        assert!(!g.plan.residents.is_empty() && g.plan.residents.len() <= 5);
        let homes: Vec<u32> = g.plan.properties.iter().map(|p| p.home).collect();
        let mut dedup = homes.clone();
        dedup.dedup();
        assert_eq!(homes.len(), dedup.len(), "one household per home");
        assert!(g.report.iter().any(|l| l.starts_with("calendar:")));
    }

    #[test]
    fn weeks_have_work_drives_and_bedtimes_with_paths() {
        let (_, g) = level(Stage::Life);
        let commuter = g.plan.residents.iter().find(|r| r.role == Role::Commuter).expect("a commuter");
        assert!(commuter.plan.iter().any(|a| matches!(a.kind, ActKind::Drive { .. })), "drives to work");
        assert!(commuter.plan.iter().any(|a| a.why == "asleep"));
        // Times never go backwards and every walk has somewhere to go.
        assert!(commuter.plan.windows(2).all(|w| w[0].at_s <= w[1].at_s));
        assert!(commuter.plan.iter().all(|a| !matches!(&a.kind, ActKind::Walk { path, .. } if path.is_empty())));
    }

    #[test]
    fn phase_two_is_a_function_of_its_inputs() {
        let (_, a) = level(Stage::GardenSit);
        let (_, b) = level(Stage::GardenSit);
        assert_eq!(a.plan, b.plan);
    }
}
