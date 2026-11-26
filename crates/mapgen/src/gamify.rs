//! Phase 2 of the map generation: make the authentic neighbourhood (phase 1, everything before this) into a level.
//!
//! * **Homes** (`homes.rs`): every house, terrace and block of flats as a property with its lot (its own part of a
//!   shared one), doors, garage, driveway and the yard objects and bins on it, front and back, scored for how
//!   completely the sources describe it.
//! * **Households** (`people.rs`, `census.rs`): one in every house and terrace, one per flat in a block, drawn from
//!   the country's census row (size, children, people over 65, dogs, cats, cars). Each person gets a role that fits
//!   their age and household, senses and tendencies. The household shares out the school run, the dog walks and the
//!   bins. A garden chair goes to the best-described home with room for one, where a retiree (the gardener) lives.
//! * **Things**: what animals can meddle with, on every lived-in lot. The bins and compost on the lot, its raised
//!   beds, and what the household keeps by the regional yard model (`fill::yard_model`): bins, pots by the door,
//!   garden table and chairs, a barbecue, a washing line, pots on the patio, pet bowls and a kennel where there are
//!   pets, a play set or trampoline (yard objects) where there are children. Each addition is noted.
//! * **Cars and garages** (`roads.rs`, `drivable.rs`): the household's cars, kept in its garage, on its drive, else
//!   at the kerb in front of its home. Each drive follows the driveway's centre line (reversing out of the garage
//!   onto it) to the street or alley, then the road and alley network to the edge of the map. A route that would
//!   cross lawn, a fence or a building is not used: the car is kept at the next place instead.
//! * **Weeks** (`week.rs`, `sun.rs`): each person's and pet's plan for seven days from the start, every walk a path
//!   and every drive a route, by role, tendencies, duties, weekday, season and daylight, fast-forwarded to the start.
//! * **Grids** (`grids.rs`): where people walk and what blocks their view.
//!
//! The result is a [`sim::humans::TownPlan`]: the town only executes it. See `crates/mapgen/README.md`.

pub mod census;
pub mod drivable;
pub mod grids;
pub mod homes;
pub mod people;
pub mod roads;
pub mod sun;
pub mod week;

use sim::map::{MapData, PropKind, Source, Vec2, YardKind, YardObject};
use sim::humans::{
    Act, ActKind, Car, GarageDoor, Growing, HouseholdPlan as Household, Parking, PetPlan as Pet, PetKind, Resident, Role, Senses, StartPosture, Tendencies, Thing, ThingKind, TownPlan,
};

use homes::{area, centroid, dist, norm, Home};
use people::{HomeKind, Makeup};
pub use sun::When;
use week::{CarPlan, Ctx, Duties, PetCtx, Stream};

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
    /// A cap for tests: only the `residents` best-described homes get households. 0 (the default): every home.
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

/// Households detailed one by one in the report (the rest are counted).
const REPORT_HOUSEHOLDS: usize = 12;

fn rot(v: Vec2, deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn add(a: Vec2, v: Vec2, k: f32) -> Vec2 {
    Vec2::new(a.x + v.x * k, a.y + v.y * k)
}

/// The spot for the garden chair: open garden behind the house, room all round for the pots, a way in from behind,
/// not too close to the house. Facing the house.
fn garden_spot(h: &Home, grid: &sim::humans::WalkGrid) -> Option<(Vec2, Vec2)> {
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

/// Per lived-in home: where its people potter, its things, its play spots.
struct Extra {
    tend: Vec<Vec2>,
    front_pots: Vec<Vec2>,
    bins: Vec<Vec2>,
    play: Vec<Vec2>,
    chair: Option<(u32, Vec2, Vec2)>,
    door: Option<u32>,
    photo_cars: Vec<u32>,
}

/// A free spot in the back garden near `prefer`, `r` clear of the things already placed and of the back door's way.
fn back_spot(h: &Home, grid: &sim::humans::WalkGrid, reach: &std::collections::HashSet<(u32, u32)>, taken: &[(Vec2, f32)], prefer: Vec2, r: f32) -> Option<Vec2> {
    let door = h.prop.back_door.unwrap_or(h.centre);
    let ok = |p: Vec2| {
        let v = Vec2::new(p.x - h.centre.x, p.y - h.centre.y);
        v.x * h.front_dir.x + v.y * h.front_dir.y < 0.0
            && sim::map::point_in_polygon(p, &h.prop.outline)
            && [0.0f32, 90.0, 180.0, 270.0].iter().all(|&a| grid.walkable(add(p, rot(Vec2::new(1.0, 0.0), a), r)))
            && grid.walkable(p)
            && dist(p, door) > 1.4 + r
            && taken.iter().all(|&(q, rq)| dist(p, q) > r + rq + 0.5)
            // Beside open ground its people reach (a thing stands just off their way, not in a pocket behind a fence).
            && [0.0f32, 90.0, 180.0, 270.0].iter().any(|&a| grid.cell_of(add(p, rot(Vec2::new(1.0, 0.0), a), r + 0.5)).is_some_and(|c| reach.contains(&c)))
    };
    for k in 0..16 {
        let ring = k as f32 * 0.5;
        let n = if k == 0 { 1 } else { 8 + k * 2 };
        for i in 0..n {
            let p = add(prefer, rot(Vec2::new(1.0, 0.0), 360.0 * i as f32 / n as f32), ring);
            if ok(p) {
                return Some(p);
            }
        }
    }
    None
}

fn thing(things: &mut Vec<Thing>, t: Thing) -> u32 {
    things.push(t);
    (things.len() - 1) as u32
}

fn new_thing(kind: ThingKind, pos: Vec2, facing: Vec2, radius_m: f32, height_m: f32, property: u32, look: u32) -> Thing {
    Thing { kind, pos, facing, radius_m, height_m, property: Some(property), seeds: 0, growing: Growing::Nothing, from_prop: None, from_yard: None, look }
}

/// A person's senses and speeds by age.
fn body(age: u8, s: &mut Stream) -> (Senses, f32, f32, f32) {
    let a = age as f32;
    let senses = if age >= 65 {
        Senses { vision_m: 28.0, hearing: 0.85, ..Senses::adult() }
    } else if age < 12 {
        Senses { vision_m: 30.0, hearing: 1.1, head_turn_deg: 85.0, ..Senses::adult() }
    } else {
        Senses::adult()
    };
    let height = if age < 18 { 0.75 + a * 0.055 + s.next() * 0.1 } else { 1.58 + s.next() * 0.3 };
    let (walk, run) = if age >= 65 {
        (1.1, 3.6)
    } else if age < 8 {
        (1.0, 3.2)
    } else {
        (1.35, 4.4)
    };
    (senses, height.min(1.95), walk, run)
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
    let census = census::at(o.lat, o.lon);
    let model = crate::fill::yard_model(&map.region);
    let mut base = grids::base_grid(map);
    let mut homes = homes::homes(map, &base, real_lots);
    // A home whose door opens onto a pocket closed by fences (a courtyard, a front garden fenced all round) gets a
    // gate in the fence that leads out to the street.
    let gates = homes::open_ways_out(map, &base, &homes);
    if gates > 0 {
        report.push(format!("gates: {gates} hung where a front door had no way to the street"));
        base = grids::base_grid(map);
        homes = homes::homes(map, &base, real_lots);
    }
    homes.sort_by(|a, b| b.prop.score.total_cmp(&a.prop.score).then(a.prop.home.cmp(&b.prop.home)));
    if homes.is_empty() {
        return Err("phase 2: no home on this map has a door".into());
    }
    let n_live = if o.residents > 0 { o.residents.min(homes.len()) } else { homes.len() };
    homes.truncate(n_live);
    report.push(format!(
        "homes: {} ({} houses, {} terraces, {} blocks of flats with {} flats); households drawn from the {} census row ({})",
        homes.len(),
        homes.iter().filter(|h| h.kind == HomeKind::House).count(),
        homes.iter().filter(|h| h.kind == HomeKind::Terrace).count(),
        homes.iter().filter(|h| h.kind == HomeKind::Flat).count(),
        homes.iter().filter(|h| h.kind == HomeKind::Flat).map(|h| h.flats).sum::<u32>(),
        census.code,
        census.source
    ));
    // The gardener: the best-scored house among the leaders whose garden takes the chair and its pots.
    let pool = 12.max(n_live.min(40)).min(homes.len());
    let garden = (0..pool).filter(|&i| homes[i].kind != HomeKind::Flat).find_map(|i| garden_spot(&homes[i], &base).map(|g| (i, g)));
    if o.stage == Stage::GardenSit && garden.is_none() {
        return Err(format!("phase 2: none of the {pool} best-described homes has a back garden with room for a chair and pots"));
    }

    // Households.
    let taste = people::garden_taste(&map.region);
    let mut makeups: Vec<(usize, u32, Makeup)> = Vec::new(); // (home, flat, makeup)
    for (hi, h) in homes.iter().enumerate() {
        for f in 0..h.flats {
            let mut s = Stream::new(o.seed ^ (h.prop.home as u64).wrapping_mul(0x9E37_79B9) ^ ((f as u64) << 40) ^ 0x4855_5348);
            let force = garden.is_some_and(|(gi, _)| gi == hi) && f == 0;
            makeups.push((hi, f, people::draw(census, h.kind, h.hints, force, taste, &mut s)));
        }
    }
    let first_of: Vec<usize> = {
        let mut v = vec![usize::MAX; homes.len()];
        for (k, m) in makeups.iter().enumerate() {
            if v[m.0] == usize::MAX {
                v[m.0] = k;
            }
        }
        v
    };
    let has_kids = |hi: usize, under: u8| makeups.iter().filter(|m| m.0 == hi).any(|m| m.2.members.iter().any(|p| p.age < under));
    let has_pet = |hi: usize, k: PetKind| makeups.iter().filter(|m| m.0 == hi).any(|m| if k == PetKind::Dog { m.2.dogs > 0 } else { m.2.cats > 0 });

    // Things on every lived-in lot.
    let mut s = Stream::new(o.seed);
    let mut things: Vec<Thing> = Vec::new();
    let mut props_gone: Vec<u32> = Vec::new();
    let mut cars_gone: Vec<u32> = Vec::new();
    let mut gardener_chair = None;
    let mut pots = Vec::new();
    let mut garage_doors: Vec<GarageDoor> = Vec::new();
    let mut extras: Vec<Extra> = Vec::new();
    let mut new_yard: Vec<YardObject> = Vec::new();
    let mut added_counts = [0usize; 8];
    for hi in 0..homes.len() {
        let pi = hi as u32;
        let h = &mut homes[hi];
        let mut ex = Extra { tend: Vec::new(), front_pots: Vec::new(), bins: Vec::new(), play: Vec::new(), chair: None, door: None, photo_cars: Vec::new() };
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
        let side = Vec2::new(-h.front_dir.y, h.front_dir.x);
        // What of the lot its people reach on foot from their doors: only there do they keep things or potter.
        let reach = homes::reach_from(&base, &[h.prop.front_door, h.prop.back_door.unwrap_or(h.prop.front_door)], 12_000);
        let reachable = |p: Vec2| base.cell_of(p).is_some_and(|c| reach.contains(&c));
        // The way from the front door to the street stays clear: nothing is put within 0.9 m of it.
        let way: Vec<Vec2> = {
            let mut w = vec![h.prop.front_door];
            w.extend(base.find_path(h.prop.front_door, h.prop.kerb, 30.0, 80_000).unwrap_or_default());
            w
        };
        let off_way = |p: Vec2| way.windows(2).all(|s| sim::map::dist_seg(p, s[0], s[1]) > 0.9) && dist(p, h.prop.front_door) > 0.9;
        if ex.bins.is_empty() && h.kind != HomeKind::Flat {
            // Every home has a bin: beside the house, a step from the front corner.
            let cands = [add(add(h.prop.front_door, side, 2.2), h.front_dir, -0.4), add(add(h.prop.front_door, side, -2.2), h.front_dir, -0.4), add(h.prop.front_door, h.front_dir, 1.6), add(add(h.prop.front_door, side, 3.2), h.front_dir, 0.6)];
            // Else the nearest open spot within 5 m of the door, off its way (in its own lot where it can be).
            let ring = |own: bool| {
                (1..=10).flat_map(|k| (0..12).map(move |i| (k, i))).map(|(k, i)| add(h.prop.front_door, rot(Vec2::new(1.0, 0.0), 30.0 * i as f32), 0.5 * k as f32)).find(|p| {
                    base.walkable(*p) && off_way(*p) && (!own || sim::map::point_in_polygon(*p, &h.prop.outline)) && [0.0f32, 90.0, 180.0, 270.0].iter().all(|&a| base.walkable(add(*p, rot(Vec2::new(1.0, 0.0), a), 0.4)))
                })
            };
            let spot = cands.iter().copied().find(|p| base.walkable(*p) && sim::map::point_in_polygon(*p, &h.prop.outline) && off_way(*p)).or_else(|| ring(true)).or_else(|| ring(false)).or_else(|| {
                // A cramped door (a courtyard terrace): any walkable spot within 10 m, off the way to the street.
                (1..=20).flat_map(|k| (0..16).map(move |i| (k, i))).map(|(k, i)| add(h.prop.front_door, rot(Vec2::new(1.0, 0.0), 22.5 * i as f32), 0.5 * k as f32)).find(|p| base.walkable(*p) && off_way(*p))
            });
            if let Some(p) = spot {
                let id = thing(&mut things, new_thing(ThingKind::TrashCan, p, h.front_dir, 0.32, 1.05, pi, s.pick(1000) as u32));
                h.prop.things.push(id);
                h.prop.added.push("trash can".into());
                ex.bins.push(add(p, h.front_dir, 0.6));
                added_counts[0] += 1;
            }
        }
        // Raised beds on the lot: something growing in them (vegetables in spring and summer).
        for &yi in &h.prop.yard_objects {
            let y = &map.yard_objects[yi as usize];
            match y.kind {
                YardKind::RaisedBed => {
                    let c = centroid(&y.outline);
                    let r = (area(&y.outline) / std::f32::consts::PI).sqrt();
                    let growing = if matches!(cal.season, sim::humans::Season::Spring | sim::humans::Season::Summer) { Growing::Vegetables } else { Growing::Nothing };
                    let id = thing(&mut things, Thing { kind: ThingKind::RaisedBed, pos: c, facing: h.front_dir, radius_m: r, height_m: y.height_m, property: Some(pi), seeds: if cal.season == sim::humans::Season::Spring { 8 } else { 0 }, growing, from_prop: None, from_yard: Some(yi), look: s.pick(1000) as u32 });
                    h.prop.things.push(id);
                    ex.tend.push(add(c, norm(Vec2::new(h.centre.x - c.x, h.centre.y - c.y)), r + 0.7));
                }
                YardKind::GardenBed => {
                    let c = centroid(&y.outline);
                    let r = (area(&y.outline) / std::f32::consts::PI).sqrt();
                    ex.tend.push(add(c, norm(Vec2::new(h.centre.x - c.x, h.centre.y - c.y)), r + 0.6));
                }
                YardKind::PlaySet | YardKind::Trampoline => {
                    let c = centroid(&y.outline);
                    let r = (area(&y.outline) / std::f32::consts::PI).sqrt();
                    ex.play.push(add(c, norm(Vec2::new(h.centre.x - c.x, h.centre.y - c.y)), r + 0.6));
                }
                YardKind::Car => ex.photo_cars.push(yi),
                _ => {}
            }
        }
        // Their garden work is on their own lot, by their own beds.
        let own = |p: Vec2| sim::map::point_in_polygon(p, &h.prop.outline);
        ex.tend.retain(|p| base.walkable(*p) && reachable(*p) && own(*p));
        ex.play.retain(|p| base.walkable(*p) && reachable(*p) && own(*p));
        let back = Vec2::new(-h.front_dir.x, -h.front_dir.y);
        let from = h.prop.back_door.unwrap_or(h.centre);
        if ex.tend.is_empty() && h.kind != HomeKind::Flat {
            // No beds the sources showed: somewhere open in the back garden (mowing, the washing, a sit on the step).
            let spot = [3.0_f32, 4.5, 6.0, 2.0]
                .iter()
                .flat_map(|k| [0.0_f32, 30.0, -30.0].map(|a| add(from, rot(back, a), *k)))
                .find(|p| base.walkable(*p) && sim::map::point_in_polygon(*p, &h.prop.outline) && base.clear_walk(from, *p) && reachable(*p));
            if let Some(p) = spot {
                ex.tend.push(p);
            }
        }
        // Pots by the front door (flowers), on one side or both.
        if h.kind != HomeKind::Flat {
            for sgn in [1.0_f32, -1.0] {
                let p = add(add(h.prop.front_door, side, 1.1 * sgn), h.front_dir, 0.3);
                if base.walkable(p) && sim::map::point_in_polygon(p, &h.prop.outline) && off_way(p) {
                    let mut t = new_thing(ThingKind::Pot, p, h.front_dir, 0.2, 0.4, pi, s.pick(1000) as u32);
                    t.growing = Growing::Plant;
                    let id = thing(&mut things, t);
                    h.prop.things.push(id);
                    // Watered from the side nearer the door, on the lot.
                    let at = [add(p, h.front_dir, 0.6), add(p, h.front_dir, -0.6), add(p, side, -0.6 * sgn)].into_iter().find(|q| base.walkable(*q) && sim::map::point_in_polygon(*q, &h.prop.outline)).unwrap_or(p);
                    ex.front_pots.push(at);
                }
            }
            if !ex.front_pots.is_empty() {
                h.prop.added.push(format!("{} flower pots by the front door", ex.front_pots.len()));
            }
        }
        // The gardener's corner.
        let mut taken: Vec<(Vec2, f32)> = things.iter().filter(|t| t.property == Some(pi)).map(|t| (t.pos, t.radius_m)).collect();
        if let Some((gi, (spot, face))) = garden {
            if gi == hi {
                let chair = thing(&mut things, new_thing(ThingKind::GardenChair, spot, face, 0.35, 0.95, pi, s.pick(1000) as u32));
                h.prop.things.push(chair);
                gardener_chair = Some(chair);
                ex.chair = Some((chair, add(spot, face, 0.0), face));
                taken.push((spot, 2.3));
                let table_at = add(spot, rot(face, 60.0), 0.85);
                if base.walkable(table_at) {
                    let id = thing(&mut things, new_thing(ThingKind::GardenTable, table_at, face, 0.3, 0.7, pi, s.pick(1000) as u32));
                    h.prop.things.push(id);
                }
                for (deg, r, where_) in POTS {
                    let p = add(spot, rot(face, deg), r);
                    if !base.walkable(p) {
                        report.push(format!("garden: no room for the {where_} pot at {deg:.0} degrees"));
                        continue;
                    }
                    let growing = if s.next() < 0.35 { Growing::Seedlings } else { Growing::Nothing };
                    let mut t = new_thing(ThingKind::Pot, p, face, 0.18, 0.32, pi, s.pick(1000) as u32);
                    t.seeds = 6;
                    t.growing = growing;
                    let id = thing(&mut things, t);
                    h.prop.things.push(id);
                    pots.push((id, where_));
                }
                h.prop.added.push(format!("garden chair, table and {} seeded plant pots", pots.len()));
                report.push(format!("garden: chair at {:.1},{:.1} facing {:.2},{:.2}, {} pots", spot.x, spot.y, face.x, face.y, pots.len()));
            }
        }
        // What the household keeps in the back garden, by the regional yard model.
        if h.kind != HomeKind::Flat && h.back_garden_m2 >= 6.0 {
            let mut ys = Stream::new(o.seed ^ (h.prop.home as u64).wrapping_mul(0x51_7CC1_B727) ^ 0x5941_5244);
            let mut added: Vec<&str> = Vec::new();
            let near_door = add(from, back, 2.2);
            let is_gardener = ex.chair.is_some();
            if !is_gardener && ys.next() < model.furniture as f32 {
                if let Some(p) = back_spot(h, &base, &reach, &taken, near_door, 0.9) {
                    let face = norm(Vec2::new(h.centre.x - p.x, h.centre.y - p.y));
                    let tb = thing(&mut things, new_thing(ThingKind::GardenTable, p, face, 0.35, 0.72, pi, ys.pick(1000) as u32));
                    h.prop.things.push(tb);
                    for a in [100.0f32, -100.0] {
                        let c = add(p, rot(face, a), 0.75);
                        if base.walkable(c) {
                            let id = thing(&mut things, new_thing(ThingKind::GardenChair, c, norm(Vec2::new(p.x - c.x, p.y - c.y)), 0.3, 0.9, pi, ys.pick(1000) as u32));
                            h.prop.things.push(id);
                        }
                    }
                    taken.push((p, 0.9));
                    added.push("table and chairs");
                    added_counts[1] += 1;
                }
            }
            if ys.next() < model.bbq as f32 {
                if let Some(p) = back_spot(h, &base, &reach, &taken, add(near_door, rot(back, 70.0), 2.0), 0.4) {
                    let id = thing(&mut things, new_thing(ThingKind::Bbq, p, h.front_dir, 0.35, 1.0, pi, ys.pick(1000) as u32));
                    h.prop.things.push(id);
                    taken.push((p, 0.4));
                    added.push("barbecue");
                    added_counts[2] += 1;
                }
            }
            if h.back_garden_m2 >= crate::fill::ROOM_WASHING_M2 && ys.next() < model.washing as f32 {
                if let Some(p) = back_spot(h, &base, &reach, &taken, add(from, back, 6.0), 1.3) {
                    let id = thing(&mut things, new_thing(ThingKind::WashingLine, p, h.front_dir, 0.15, 1.9, pi, ys.pick(1000) as u32));
                    h.prop.things.push(id);
                    taken.push((p, 1.3));
                    added.push("washing line");
                    added_counts[3] += 1;
                }
            }
            if !is_gardener {
                let n_pots = ((model.pots as f32) * (0.5 + h.back_garden_m2.min(200.0) / 200.0) * ys.range(0.4, 1.6)).round() as usize;
                let mut placed = 0;
                for k in 0..n_pots.min(5) {
                    let at = add(from, rot(back, -60.0 + 30.0 * k as f32), 1.6);
                    if let Some(p) = back_spot(h, &base, &reach, &taken, at, 0.2) {
                        let mut t = new_thing(ThingKind::Pot, p, h.front_dir, 0.2, 0.4, pi, ys.pick(1000) as u32);
                        t.growing = if ys.next() < 0.6 { Growing::Plant } else { Growing::Nothing };
                        let id = thing(&mut things, t);
                        h.prop.things.push(id);
                        taken.push((p, 0.2));
                        placed += 1;
                    }
                }
                if placed > 0 {
                    added.push("pots on the patio");
                    added_counts[4] += placed;
                }
            }
            if has_pet(hi, PetKind::Dog) || has_pet(hi, PetKind::Cat) {
                if let Some(p) = back_spot(h, &base, &reach, &taken, add(from, rot(back, 50.0), 1.6), 0.25) {
                    let id = thing(&mut things, new_thing(ThingKind::PetBowl, p, h.front_dir, 0.15, 0.1, pi, ys.pick(1000) as u32));
                    h.prop.things.push(id);
                    taken.push((p, 0.25));
                    added.push("pet bowls");
                    added_counts[5] += 1;
                }
            }
            if has_pet(hi, PetKind::Dog) && ys.next() < model.kennel as f32 {
                if let Some(p) = back_spot(h, &base, &reach, &taken, add(from, back, 5.0), 0.7) {
                    let id = thing(&mut things, new_thing(ThingKind::Kennel, p, norm(Vec2::new(from.x - p.x, from.y - p.y)), 0.55, 0.9, pi, ys.pick(1000) as u32));
                    h.prop.things.push(id);
                    taken.push((p, 0.7));
                    added.push("kennel");
                    added_counts[6] += 1;
                }
            }
            // A play set or trampoline where children under 12 live and the photo shows neither.
            if has_kids(hi, 12) && ex.play.is_empty() && h.back_garden_m2 >= crate::fill::ROOM_PLAY_M2 {
                let (kind, half, p) = if ys.next() < (model.trampoline / (model.trampoline + model.play)) as f32 { (YardKind::Trampoline, 1.8, model.trampoline + model.play) } else { (YardKind::PlaySet, 1.5, model.trampoline + model.play) };
                if ys.next() < p.min(0.95) as f32 {
                    if let Some(c) = back_spot(h, &base, &reach, &taken, add(from, back, 7.0), half + 0.4) {
                        let outline: Vec<Vec2> = if kind == YardKind::Trampoline {
                            (0..12).map(|k| add(c, rot(Vec2::new(1.0, 0.0), 30.0 * k as f32), half)).collect()
                        } else {
                            let (u, v) = (side, back);
                            vec![add(add(c, u, -half), v, -1.0), add(add(c, u, half), v, -1.0), add(add(c, u, half), v, 1.0), add(add(c, u, -half), v, 1.0)]
                        };
                        new_yard.push(YardObject { kind, outline, height_m: kind.default_height_m(), source: Source::Generated });
                        ex.play.push(add(c, norm(Vec2::new(h.centre.x - c.x, h.centre.y - c.y)), half + 0.6));
                        taken.push((c, half + 0.4));
                        added.push(if kind == YardKind::Trampoline { "trampoline" } else { "play set" });
                        added_counts[7] += 1;
                    }
                }
            }
            if !added.is_empty() {
                h.prop.added.push(added.join(", "));
            }
        }
        if ex.play.is_empty() {
            ex.play = ex.tend.clone();
        }
        if let Some(g) = &h.garage {
            garage_doors.push(GarageDoor { building: g.building, a: g.a, b: g.b, height_m: 2.1, open_s: 3.5 });
            ex.door = Some((garage_doors.len() - 1) as u32);
            h.prop.garage = ex.door;
        }
        extras.push(ex);
    }
    report.push(format!(
        "things: {} on {} lots; added {} bins, {} table-and-chair sets, {} barbecues, {} washing lines, {} patio pots, {} pet bowls, {} kennels, {} play sets and trampolines",
        things.len(),
        homes.len(),
        added_counts[0],
        added_counts[1],
        added_counts[2],
        added_counts[3],
        added_counts[4],
        added_counts[5],
        added_counts[6],
        added_counts[7]
    ));
    // Play sets and trampolines join the map (new yard objects go at the end: indices before stay).
    map.yard_objects.extend(new_yard);
    // The photo's cars on a lived-in lot become the household's (they move); bins that became things leave the map.
    let photo_cars: Vec<Vec<(u32, Vec2, Vec2)>> = extras
        .iter()
        .zip(&homes)
        .map(|(ex, h)| {
            ex.photo_cars
                .iter()
                .map(|&yi| {
                    let y = &map.yard_objects[yi as usize];
                    let c = centroid(&y.outline);
                    let mut ax = long_axis(&y.outline);
                    let to_house = Vec2::new(h.centre.x - c.x, h.centre.y - c.y);
                    if ax.x * to_house.x + ax.y * to_house.y < 0.0 {
                        ax = Vec2::new(-ax.x, -ax.y);
                    }
                    (yi, c, ax)
                })
                .collect()
        })
        .collect();
    remove_props(map, props_gone);
    for t in things.iter_mut() {
        // Props were renumbered: the things no longer point at map props (they replaced them).
        t.from_prop = None;
    }
    // The grids with the things in them (the photo's cars still in place until they are taken).
    let mut graph = roads::RoadGraph::build(map);

    // Cars: each household's, where its home keeps them.
    let mut cars: Vec<Car> = Vec::new();
    let mut car_plans: Vec<CarPlan> = Vec::new();
    // Per household (index into `makeups`): its cars.
    let mut hh_cars: Vec<Vec<u32>> = vec![Vec::new(); makeups.len()];
    {
        let ground_map = {
            let mut m2 = map.clone();
            let mut gone: Vec<u32> = extras.iter().flat_map(|e| e.photo_cars.iter().copied()).collect();
            gone.sort_unstable();
            remove_yard_objects(&mut m2, gone);
            m2
        };
        let ground = drivable::Ground::build(&ground_map);
        let fences = drivable::Fences::new(&ground_map);
        let clean = |line: &[Vec2]| {
            let (l, i, c) = drivable::measure(&ground_map, &ground, &fences, line);
            l == 0.0 && i == 0.0 && c == 0
        };
        // Ways a car cannot use: a fence standing across one, or a joining link over lawn or through a building.
        let closed = graph.close_edges(|a, b| !clean(&[a, b]));
        if closed > 0 {
            report.push(format!("roads: {closed} stretches closed to cars (a fence across, or no way through)"));
        }
        let graph = &graph;
        // Street spots taken (by cars of the plan and the map's own parked cars).
        let mut street_taken: Vec<Vec2> = map.yard_objects.iter().filter(|y| y.kind == YardKind::Car).map(|y| centroid(&y.outline)).collect();
        let drives_all: Vec<&Vec<Vec2>> = map.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| &y.outline).collect();
        // Bays in the car parks (paved ground), 2.8 m by 5.6 m, clear of their edges and of buildings.
        let bays: Vec<Vec2> = {
            let mut v = Vec::new();
            for a in map.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Paved) {
                let (lo, hi) = sim::map::bbox(&a.polygon);
                let mut y = lo.y + 2.8;
                while y < hi.y - 2.8 {
                    let mut x = lo.x + 1.4;
                    while x < hi.x - 1.4 {
                        let p = Vec2::new(x, y);
                        if sim::map::point_in_polygon(p, &a.polygon) && sim::map::dist_to_boundary(&a.polygon, p) > 1.6 && ground.drivable(p) && ground.at(p) & drivable::BUILDING == 0 && !street_taken.iter().any(|t| dist(*t, p) < 3.0) {
                            v.push(p);
                        }
                        x += 2.8;
                    }
                    y += 5.6;
                }
            }
            v
        };
        let mut bay_taken = vec![false; bays.len()];
        let mut no_car = 0usize;
        for (k, (hi, _, mk)) in makeups.iter().enumerate() {
            if mk.cars == 0 {
                continue;
            }
            let h = &homes[*hi];
            let ex = &extras[*hi];
            let first = first_of[*hi] == k;
            // The places this home keeps cars, best first: its garage, its drive (two deep on a long one), the
            // photo's car spots on its lot, the kerb in front.
            let mut slots: Vec<(Parking, Option<Vec2>, Vec<Vec2>, Option<u32>)> = Vec::new(); // (parking, garage front, drive line, photo car)
            let drive = h.prop.driveway.map(|y| map.yard_objects[y as usize].outline.clone());
            if first {
                if let (Some(g), Some(d)) = (&h.garage, ex.door) {
                    let front = add(g.mid, g.out, 1.8);
                    let line = drive.as_ref().map(|o| {
                        let (a, b) = roads::drive_line(o, front);
                        vec![a, b]
                    });
                    slots.push((Parking::Garage { door: d, pos: g.bay, heading: Vec2::new(-g.out.x, -g.out.y) }, Some(front), line.unwrap_or_default(), None));
                }
                for &(yi, c, ax) in &photo_cars[*hi] {
                    let line = drive.as_ref().filter(|o| sim::map::point_in_polygon(c, o)).map(|o| {
                        let (_, b) = roads::drive_line(o, c);
                        vec![b]
                    });
                    slots.push((Parking::Driveway { pos: c, heading: ax }, None, line.unwrap_or_default(), Some(yi)));
                }
                if let Some(o) = &drive {
                    let inner = h.garage.as_ref().map_or(h.centre, |g| g.mid);
                    let (a, b) = roads::drive_line(o, inner);
                    let len = dist(a, b);
                    let heading = norm(Vec2::new(a.x - b.x, a.y - b.y));
                    // Nose in, at the house end of the drive (in front of the garage door when there is one).
                    let p1 = if h.garage.is_some() { add(a, heading, -3.2) } else { a };
                    slots.push((Parking::Driveway { pos: p1, heading }, None, vec![b], None));
                    if len >= 9.5 {
                        let p2 = add(p1, heading, -5.6);
                        slots.push((Parking::Driveway { pos: p2, heading }, None, vec![b], None));
                    }
                }
            }
            let mut assigned = 0;
            let mut used: Vec<usize> = Vec::new();
            while assigned < mk.cars {
                let mut done = None;
                for (si, (parking, gfront, line, photo)) in slots.iter().enumerate() {
                    if used.contains(&si) || cars.iter().any(|c| dist(c.parking.pos(), parking.pos()) < 4.0) || !ground.drivable(parking.pos()) || ground.at(parking.pos()) & drivable::BUILDING != 0 {
                        continue;
                    }
                    // Join the street network at the end of the drive (or from the parking spot).
                    let end = line.last().copied().unwrap_or(parking.pos());
                    let Some((q, a, b)) = graph.snap(end) else { continue };
                    let Some(centre) = graph.to_exit(q, a, b) else { continue };
                    let road_out = graph.lane(&centre);
                    let road_in = roads::reversed(&graph, &centre);
                    let join_out = road_out[0].p;
                    let join_in = road_in.last().map_or(join_out, |r| r.p);
                    let (out_local, in_local) = week::local_routes(parking, join_out, join_in, *gfront, line);
                    let mut whole: Vec<Vec2> = vec![parking.pos()];
                    whole.extend(out_local.iter().map(|r| r.p));
                    let mut back: Vec<Vec2> = vec![join_in];
                    back.extend(in_local.iter().map(|r| r.p));
                    if !clean(&whole) || !clean(&back) {
                        continue;
                    }
                    done = Some((si, *parking, *gfront, out_local, in_local, road_out, road_in, *photo));
                    break;
                }
                let found = if let Some(x) = done {
                    used.push(x.0);
                    Some(x)
                } else {
                    // The kerb in front of the home: a free spot on its side of the road.
                    let Some((q, a, b)) = graph.snap_road(h.prop.kerb) else { break };
                    let along = norm(Vec2::new(graph.nodes[b as usize].x - graph.nodes[a as usize].x, graph.nodes[b as usize].y - graph.nodes[a as usize].y));
                    let toward = norm(Vec2::new(h.prop.kerb.x - q.x, h.prop.kerb.y - q.y));
                    let w = homes::nearest_road(map, q).map_or(6.0, |r| r.1);
                    let left_of_along = Vec2::new(-along.y, along.x);
                    let on_left = toward.x * left_of_along.x + toward.y * left_of_along.y > 0.0;
                    // Parked with the traffic on its side of the road.
                    let heading = if on_left == graph.left { along } else { Vec2::new(-along.x, -along.y) };
                    let mut spot = None;
                    for off in (0..=12).flat_map(|k| [6.0 * k as f32, -6.0 * k as f32]).skip(1) {
                        let p = add(add(q, toward, (w * 0.5 - 1.1).max(1.0)), along, off);
                        let on_drive = drives_all.iter().any(|d| sim::map::point_in_polygon(p, d) || sim::map::dist_to_boundary(d, p) < 1.0);
                        let on_map = p.x > 3.0 && p.y > 3.0 && p.x < map.width - 3.0 && p.y < map.height - 3.0;
                        if !on_map || on_drive || street_taken.iter().any(|t| dist(*t, p) < 5.6) || !ground.drivable(p) || ground.at(p) & drivable::ROAD == 0 {
                            continue;
                        }
                        let parking = Parking::Street { pos: p, heading };
                        let ahead = add(p, heading, 6.0);
                        let Some((q2, a2, b2)) = graph.snap_road(ahead) else { continue };
                        let Some(centre) = graph.to_exit(q2, a2, b2) else { continue };
                        let road_out = graph.lane(&centre);
                        let road_in = roads::reversed(&graph, &centre);
                        let join_out = road_out[0].p;
                        let join_in = road_in.last().map_or(join_out, |r| r.p);
                        let (out_local, in_local) = week::local_routes(&parking, join_out, join_in, None, &[]);
                        let mut whole: Vec<Vec2> = vec![p];
                        whole.extend(out_local.iter().map(|r| r.p));
                        let mut back: Vec<Vec2> = vec![join_in];
                        back.extend(in_local.iter().map(|r| r.p));
                        if clean(&whole) && clean(&back) {
                            spot = Some((parking, out_local, in_local, road_out, road_in));
                            break;
                        }
                    }
                    // Else a bay in a car park near the home, with a clear way onto the street.
                    let spot = spot.or_else(|| {
                        let mut near: Vec<(f32, usize)> = bays.iter().enumerate().filter(|(i, b)| !bay_taken[*i] && dist(**b, h.prop.front_door) < 120.0).map(|(i, b)| (dist(*b, h.prop.front_door), i)).collect();
                        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                        for (_, i) in near.into_iter().take(12) {
                            let p = bays[i];
                            let Some((q2, a2, b2)) = graph.snap_road(p) else { continue };
                            let Some(centre) = graph.to_exit(q2, a2, b2) else { continue };
                            let road_out = graph.lane(&centre);
                            let road_in = roads::reversed(&graph, &centre);
                            let join_out = road_out[0].p;
                            let join_in = road_in.last().map_or(join_out, |r| r.p);
                            let parking = Parking::Driveway { pos: p, heading: norm(Vec2::new(p.x - q2.x, p.y - q2.y)) };
                            let (out_local, in_local) = week::local_routes(&parking, join_out, join_in, None, &[]);
                            let mut whole: Vec<Vec2> = vec![p];
                            whole.extend(out_local.iter().map(|r| r.p));
                            let mut back: Vec<Vec2> = vec![join_in];
                            back.extend(in_local.iter().map(|r| r.p));
                            if clean(&whole) && clean(&back) {
                                bay_taken[i] = true;
                                return Some((parking, out_local, in_local, road_out, road_in));
                            }
                        }
                        None
                    });
                    let Some((parking, out_local, in_local, road_out, road_in)) = spot else { break };
                    Some((usize::MAX, parking, None, out_local, in_local, road_out, road_in, None))
                };
                let Some((_, parking, gfront, out_local, in_local, road_out, road_in, photo)) = found else { break };
                if let Parking::Street { pos, .. } = parking {
                    street_taken.push(pos);
                }
                if let Some(yi) = photo {
                    cars_gone.push(yi);
                }
                let look = s.pick(100_000) as u32;
                cars.push(Car { property: *hi as u32, parking, length_m: 4.5, width_m: 1.8, look, from_yard: photo });
                let car = (cars.len() - 1) as u32;
                let l = Vec2::new(-parking.heading().y, parking.heading().x);
                let door_side = [add(parking.pos(), l, 1.4), add(parking.pos(), l, -1.4)].into_iter().find(|p| base.walkable(*p)).unwrap_or(add(parking.pos(), l, 1.4));
                let garage = match parking {
                    Parking::Garage { door, .. } => gfront.map(|f| (door, f)),
                    _ => None,
                };
                car_plans.push(CarPlan { car, parking, door_side, out_local, road_out: road_out[1..].to_vec(), road_in: road_in[..road_in.len().saturating_sub(1)].to_vec(), in_local, garage });
                hh_cars[k].push(car);
                assigned += 1;
            }
            if assigned < mk.cars {
                no_car += (mk.cars - assigned) as usize;
            }
        }
        let kinds = ["garage", "driveway", "street"].map(|n| cars.iter().filter(|c| c.parking.name() == n).count());
        report.push(format!("cars: {} ({} in garages, {} on drives, {} at the kerb); {} with no place to be kept", cars.len(), kinds[0], kinds[1], kinds[2], no_car));
    }
    // The photo's cars that became the households' leave the static map; the others stay parked.
    let remap = remove_yard_objects(map, cars_gone);
    for h in homes.iter_mut() {
        h.prop.yard_objects = h.prop.yard_objects.iter().filter_map(|&y| remap.get(y as usize).copied().flatten()).collect();
        h.prop.driveway = h.prop.driveway.and_then(|y| remap.get(y as usize).copied().flatten());
    }
    for t in things.iter_mut() {
        t.from_yard = t.from_yard.and_then(|y| remap.get(y as usize).copied().flatten());
    }
    for c in cars.iter_mut() {
        c.from_yard = c.from_yard.and_then(|y| remap.get(y as usize).copied().flatten());
    }
    let mut grid = grids::base_grid(map);
    grids::add_things(&mut grid, &things);

    // Walks off the map along the sidewalk, and the dogs' strolls, per home.
    let walk_off: Vec<Vec<Vec2>> = homes
        .iter()
        .map(|h| {
            let Some((q, a, b)) = graph.snap_road(h.prop.kerb).or_else(|| graph.snap(h.prop.kerb)) else { return Vec::new() };
            match graph.to_exit_with(q, a, b) {
                // On the map: the last point is where the walker leaves it.
                Some((pts, offs)) => roads::sidewalk(&pts, &offs, h.prop.kerb, h.prop.kerb).into_iter().map(|p| Vec2::new(p.x.clamp(0.3, map.width - 0.3), p.y.clamp(0.3, map.height - 0.3))).collect(),
                None => Vec::new(),
            }
        })
        .collect();
    let school_bus = matches!(census.code.as_str(), "US" | "CA");
    let bin_day = 1 + (((o.lat * 1000.0).abs() as u64 + (o.lon * 1000.0).abs() as u64) % 5) as u8;

    // People and pets, household by household.
    let mut residents: Vec<Resident> = Vec::new();
    let mut households: Vec<Household> = Vec::new();
    let mut pets: Vec<Pet> = Vec::new();
    let mut gardener = None;
    let start_abs = cal.start_s;
    let mut straight_total = 0;
    let fast_forward = |acts: &[(u32, Act)]| -> usize {
        let lasting = |k: &ActKind| matches!(k, ActKind::Stay { .. } | ActKind::Sit { .. } | ActKind::Away);
        acts.iter().rposition(|(t, a)| *t <= start_abs && lasting(&a.kind)).unwrap_or(0)
    };
    let rebase = |acts: &[(u32, Act)]| -> Vec<Act> {
        acts.iter()
            .map(|(t, a)| {
                let mut a = a.clone();
                a.at_s = t.saturating_sub(start_abs);
                a
            })
            .collect()
    };
    let mut name_k = (o.seed % 997) as usize;
    let mut pet_k = (o.seed % 13) as usize;
    for (k, (hi, flat, mk)) in makeups.iter().enumerate() {
        let h = &homes[*hi];
        let ex = &extras[*hi];
        let hh_index = households.len() as u32;
        let mut s = Stream::new(o.seed ^ (h.prop.home as u64).wrapping_mul(0x2545_F491) ^ ((*flat as u64) << 32) ^ 0x5045_4F50);
        // Duties: who takes the children who need taking, who walks the dog, who does the bins.
        let adults: Vec<usize> = (0..mk.members.len()).filter(|&i| mk.members[i].age >= 18).collect();
        let needs_taking = mk.members.iter().any(|m| (4..=10).contains(&m.age) && !school_bus) || (mk.members.iter().any(|m| m.age < 4) && !mk.members.iter().any(|m| m.role == Role::Carer));
        let by_role = |want: Role| adults.iter().copied().find(|&i| mk.members[i].role == want);
        let runner = if needs_taking { by_role(Role::Carer).or_else(|| by_role(Role::HomeWorker)).or_else(|| by_role(Role::Retiree)).or_else(|| adults.first().copied()) } else { None };
        let cared_for = mk.members.iter().any(|m| m.role == Role::Carer);
        let tidiest = adults.iter().copied().max_by(|&a, &b| mk.members[a].tend.tidy.total_cmp(&mk.members[b].tend.tidy).then(b.cmp(&a)));
        let mut walks: Vec<Vec<f32>> = vec![Vec::new(); mk.members.len()];
        if mk.dogs > 0 && !adults.is_empty() {
            let w0 = adults[s.pick(adults.len())];
            let w1 = adults.iter().copied().find(|&a| a != w0).unwrap_or(w0);
            walks[w0].push(6.9 + s.range(-0.3, 0.3));
            walks[w1].push(18.6 + s.range(-0.4, 0.8));
        }
        // Cars to drivers: commuters first.
        let mut drivers: Vec<usize> = (0..mk.members.len()).filter(|&i| mk.members[i].drives).collect();
        let prio = |r: Role| match r {
            Role::Commuter => 0,
            Role::ShiftWorker => 1,
            Role::HomeWorker => 2,
            Role::Carer => 3,
            Role::Retiree => 4,
            Role::Student => 5,
            Role::Child => 6,
        };
        drivers.sort_by_key(|&i| (prio(mk.members[i].role), i));
        let stroll: Vec<Vec2> = if mk.dogs > 0 {
            match graph.snap_road(h.prop.kerb).or_else(|| graph.snap(h.prop.kerb)) {
                Some((q, a, b)) => {
                    let (pts, offs) = graph.stroll(q, a, b, 140.0 + s.range(0.0, 160.0));
                    let mut out = roads::sidewalk(&pts, &offs, h.prop.kerb, h.prop.kerb);
                    let mut back = out.clone();
                    back.reverse();
                    out.extend(back.into_iter().skip(1));
                    out
                }
                None => Vec::new(),
            }
        } else {
            Vec::new()
        };
        let flat_rooms: Vec<Vec2> = h.rooms.iter().map(|r| r.1).collect();
        let flat_room = (h.kind == HomeKind::Flat && !flat_rooms.is_empty()).then(|| flat_rooms[*flat as usize % flat_rooms.len()]);
        let mut members_idx = Vec::new();
        let mut person_lines: Vec<String> = Vec::new();
        let mut dog_walks: Vec<(u32, Vec<Vec2>)> = Vec::new();
        for (mi, m) in mk.members.iter().enumerate() {
            let car_plan = drivers.iter().position(|&d| d == mi).and_then(|pos| hh_cars[k].get(pos)).and_then(|&c| car_plans.iter().find(|p| p.car == c));
            let is_gardener = ex.chair.is_some() && *flat == 0 && m.role == Role::Retiree && gardener.is_none();
            let force_sit = (is_gardener && o.stage == Stage::GardenSit).then(|| (start_abs.saturating_sub(120), start_abs + 3 * 3600));
            let duties = Duties { school_run: runner == Some(mi), dog_walks: walks[mi].clone(), bins: tidiest == Some(mi) && h.kind != HomeKind::Flat };
            let cx = Ctx {
                grid: &grid,
                home: h,
                home_index: *hi as u32,
                car: car_plan,
                chair: if is_gardener { ex.chair } else { None },
                tend: ex.tend.clone(),
                front_pots: ex.front_pots.clone(),
                bins: ex.bins.clone(),
                play: ex.play.clone(),
                season: cal.season,
                daylight: daylight.clone(),
                weekday: cal.weekday,
                days: o.days,
                force_sit,
                age: m.age,
                tend_of: m.tend,
                duties,
                walk_off: walk_off[*hi].clone(),
                stroll: stroll.clone(),
                school_bus,
                taken_until: 10,
                cared_for,
                bin_day,
                flat_room,
            };
            let mut rs = Stream::new(o.seed.wrapping_add((residents.len() as u64) * 7919));
            let (acts, straight, dw) = week::week(&cx, m.role, &mut rs);
            straight_total += straight;
            dog_walks.extend(dw);
            let at = fast_forward(&acts);
            let (start_pos, start_facing, start_posture, start_inside) = match &acts[at].1.kind {
                ActKind::Stay { pos, facing, inside, .. } => (*pos, *facing, StartPosture::Standing, *inside),
                ActKind::Sit { seat, .. } => (things[*seat as usize].pos, things[*seat as usize].facing, StartPosture::Sitting { seat: *seat }, None),
                _ => {
                    let p = cx.car.map_or(h.prop.front_door, |c| c.door_side);
                    (p, h.front_dir, StartPosture::Away, None)
                }
            };
            let plan = rebase(&acts[at..]);
            let (senses, height_m, walk_mps, run_mps) = body(m.age, &mut rs);
            let name = people::person_name(name_k);
            name_k += 7;
            if households.len() < REPORT_HOUSEHOLDS {
                let now = plan.first().map_or("nothing".to_string(), |a| format!("{} ({})", a.kind.label(), a.why));
                person_lines.push(format!("  {name}, {} {}, {}: {} acts; at the start: {now}", m.age, m.role.name(), if cx.car.is_some() { "drives" } else { "no car" }, plan.len()));
            }
            if is_gardener {
                gardener = Some(residents.len() as u32);
            }
            members_idx.push(residents.len() as u32);
            residents.push(Resident {
                name,
                property: *hi as u32,
                household: hh_index,
                age: m.age,
                role: m.role,
                tendencies: m.tend,
                car: cx.car.map(|c| c.car),
                senses,
                height_m,
                walk_mps,
                run_mps,
                look: rs.pick(100_000) as u32,
                plan,
                start_act: 0,
                start_pos,
                start_facing,
                start_posture,
                start_inside,
            });
        }
        // Pets.
        let mut pet_idx = Vec::new();
        let garden_spots: Vec<Vec2> = if ex.tend.is_empty() { vec![h.prop.back_door.unwrap_or(h.prop.front_door)] } else { ex.tend.clone() };
        let roam: Vec<Vec2> = homes
            .iter()
            .enumerate()
            .filter(|(j, o2)| *j != *hi && o2.kind != HomeKind::Flat && dist(o2.centre, h.centre) < 45.0)
            .filter_map(|(j, _)| extras[j].tend.first().copied())
            .take(6)
            .collect();
        for (kind, n) in [(PetKind::Dog, mk.dogs), (PetKind::Cat, mk.cats)] {
            for _ in 0..n {
                let pc = PetCtx { kind, home: h, garden: garden_spots.clone(), roam: if h.kind == HomeKind::Flat { Vec::new() } else { roam.clone() }, walks: if kind == PetKind::Dog { dog_walks.clone() } else { Vec::new() }, daylight: daylight.clone(), days: o.days };
                let mut ps = Stream::new(o.seed ^ (pets.len() as u64).wrapping_mul(0x7F4A_7C15) ^ 0x5045_5453);
                let acts = week::pet_week(&pc, &mut ps);
                let at = fast_forward(&acts);
                let (start_pos, start_facing, start_inside) = match &acts[at].1.kind {
                    ActKind::Stay { pos, facing, .. } => (*pos, *facing, None),
                    _ => (h.front_in, h.front_dir, Some(h.prop.home)),
                };
                let dog = kind == PetKind::Dog;
                let size = ps.next();
                let tendencies = Tendencies {
                    watchful: ps.range(0.5, 0.95),
                    territorial: if dog { ps.range(0.5, 0.95) } else { ps.range(0.3, 0.8) },
                    curious: ps.range(0.5, 0.95),
                    gardener: 0.0,
                    tidy: 0.0,
                    chronotype_min: 0,
                };
                pet_idx.push(pets.len() as u32);
                pets.push(Pet {
                    name: people::pet_name(pet_k),
                    kind,
                    household: hh_index,
                    property: *hi as u32,
                    height_m: if dog { 0.3 + size * 0.4 } else { 0.24 + size * 0.05 },
                    length_m: if dog { 0.45 + size * 0.6 } else { 0.42 + size * 0.1 },
                    walk_mps: if dog { 1.3 } else { 0.9 },
                    run_mps: if dog { 7.0 + size * 4.0 } else { 8.5 },
                    senses: Senses { vision_m: 25.0, focus_deg: 40.0, near_deg: 100.0, side_deg: 140.0, hearing: 2.0, head_turn_deg: 90.0 },
                    smell_m: if dog { 30.0 } else { 12.0 },
                    tendencies,
                    look: ps.pick(100_000) as u32,
                    plan: rebase(&acts[at..]),
                    start_act: 0,
                    start_pos,
                    start_facing,
                    start_inside,
                });
                pet_k += 5;
            }
        }
        if households.len() < REPORT_HOUSEHOLDS {
            report.push(format!(
                "household {} at home {} ({:?}{}, score {:.1}): {} people, {} dogs, {} cats, {} cars{}",
                households.len(),
                h.prop.home,
                h.kind,
                if h.kind == HomeKind::Flat { format!(" flat {flat}") } else { String::new() },
                h.prop.score,
                mk.members.len(),
                mk.dogs,
                mk.cats,
                hh_cars[k].len(),
                if h.prop.added.is_empty() || *flat > 0 { String::new() } else { format!("; added {}", h.prop.added.join(", ")) }
            ));
            report.append(&mut person_lines);
        }
        households.push(Household { property: *hi as u32, residents: members_idx, pets: pet_idx, source: format!("{} census: {}", census.code, census.source) });
    }
    if households.len() > REPORT_HOUSEHOLDS {
        report.push(format!("... and {} more households", households.len() - REPORT_HOUSEHOLDS));
    }
    report.push(format!(
        "people: {} in {} households ({:.2} a household; census {:.2}), {} dogs, {} cats; {} walks had no path and go straight",
        residents.len(),
        households.len(),
        residents.len() as f32 / households.len().max(1) as f32,
        census.mean_size,
        pets.iter().filter(|p| p.kind == PetKind::Dog).count(),
        pets.iter().filter(|p| p.kind == PetKind::Cat).count(),
        straight_total
    ));
    if o.stage == Stage::GardenSit {
        let ok = gardener.is_some_and(|g| matches!(residents[g as usize].start_posture, StartPosture::Sitting { .. }));
        if !ok {
            return Err("phase 2: the gardener is not in the garden chair at the start".into());
        }
        if !matches!(cal.season, sim::humans::Season::Spring | sim::humans::Season::Summer) {
            report.push(format!("garden: it is {}; the dev level has the gardener out anyway", cal.season.name()));
        }
        let s0 = daylight[0];
        if start_abs < s0.sunrise_s || start_abs > s0.sunset_s {
            report.push("garden: it is dark at the start; the dev level has the gardener out anyway".into());
        }
    }
    let properties = homes.iter().map(|h| h.prop.clone()).collect();
    let lamps = map.props.iter().filter(|p| p.kind == PropKind::Streetlamp).map(|p| p.pos).collect();
    let plan = TownPlan { calendar: cal, latitude: o.lat, longitude: o.lon, daylight, properties, things, households, residents, pets, cars, garage_doors, lamps, grid, notes: report.clone() };
    Ok(Gamified { plan, gardener, chair: gardener_chair, pots, report })
}
