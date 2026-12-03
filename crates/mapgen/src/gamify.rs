pub mod census;
pub mod drivable;
pub mod grids;
pub mod homes;
pub mod people;
pub mod reflexes;
pub mod roads;
pub mod sun;
pub mod week;

use area::geom::{longest_edge_dir, ring_offsets};
use sim::humans::{
    Act, ActKind, Car, GarageDoor, Growing, HouseholdPlan as Household, Parking, PetPlan as Pet, PetKind, Resident, Role, Senses, StartPosture, Tendencies, Thing, ThingKind, TownPlan,
};
use sim::map::{MapData, PropKind, Source, Vec2, YardKind, YardObject};

use homes::{area, centroid, norm, Home};
use people::{HomeKind, Makeup};
pub use sun::When;
use week::{CarPlan, Ctx, Duties, PetCtx, Stream};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Life,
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

#[derive(Clone, Debug)]
pub struct Gamified {
    pub plan: TownPlan,
    pub gardener: Option<u32>,
    pub chair: Option<u32>,
    pub pots: Vec<(u32, &'static str)>,
    pub report: Vec<String>,
}

const KERB_REACH_M: f32 = 72.0;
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
const REPORT_HOUSEHOLDS: usize = 12;
const GARDEN_CROWD_M: f32 = 25.0;

fn open_sight(c: Vec2, face: Vec2, grid: &sim::humans::WalkGrid) -> f32 {
    let across = face.perp();
    let ok = |r: f32| {
        let p = c + face * r;
        (-4..=4).all(|k| {
            let q = p + across * (k as f32 * 0.25);
            grid.walkable(q) && grid.sight_clear(c, 1.1, q, 0.15, 0.4)
        })
    };
    [9.0f32, 8.0, 10.0, 7.0, 6.0, 5.0, 4.0, 3.5, 3.0].into_iter().find(|&r| ok(r)).unwrap_or(0.0)
}

fn best_facing(c: Vec2, base_dir: Vec2, grid: &sim::humans::WalkGrid) -> (Vec2, f32) {
    (0..12)
        .map(|k| base_dir.rot((k as f32 * 30.0).to_radians()))
        .map(|f| {
            let open = open_sight(c, f, grid);
            let approach = c - f * 3.0;
            let room = grid.walkable(approach) && grid.clear_walk(approach, c - f * 2.0);
            let s = open + if room { 3.0 } else { 0.0 } + f.dot(base_dir) * 0.4;
            (s, open, f)
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map_or((base_dir, 0.0), |(_, open, f)| (f, open))
}

fn garden_spot(h: &Home, grid: &sim::humans::WalkGrid) -> Option<(Vec2, Vec2, f32)> {
    let (lo, hi) = sim::map::bbox(&h.prop.outline);
    let back = h.prop.back_door.unwrap_or(h.centre);
    let clear = |c: Vec2, r: f32| -> bool {
        grid.walkable(c) && (0..12).all(|i| {
            let u = Vec2::new(1.0, 0.0).rot((i as f32 * 30.0).to_radians());
            [0.5, 1.0].iter().all(|&k| {
                let p = c + u * (r * k);
                grid.walkable(p) && sim::map::point_in_polygon(p, &h.prop.outline)
            })
        })
    };
    let mut best: Option<(f32, Vec2, Vec2, f32)> = None;
    let mut y = lo.y;
    while y <= hi.y {
        let mut x = lo.x;
        while x <= hi.x {
            let c = Vec2::new(x, y);
            if -(c - h.centre).dot(h.front_dir) > 3.0 && clear(c, 2.3) {
                let (face, open) = best_facing(c, norm(c - h.centre), grid);
                let approach = c - face * 3.0;
                let room = grid.walkable(approach) && grid.clear_walk(approach, c - face * 2.0);
                let s = open * 2.5 - (c.dist(back) - 6.0).abs() + if room { 4.0 } else { 0.0 } + if clear(c, 3.0) { 1.0 } else { 0.0 };
                if best.is_none_or(|b| s > b.0) {
                    best = Some((s, c, face, open));
                }
            }
            x += 0.5;
        }
        y += 0.5;
    }
    best.map(|b| (b.1, b.2, b.3))
}

struct Extra {
    tend: Vec<Vec2>,
    front_pots: Vec<Vec2>,
    bins: Vec<Vec2>,
    play: Vec<Vec2>,
    chair: Option<(u32, Vec2, Vec2)>,
    door: Option<u32>,
    photo_cars: Vec<u32>,
}

pub(crate) fn back_spot(h: &Home, grid: &sim::humans::WalkGrid, reach: &std::collections::HashSet<(u32, u32)>, taken: &[(Vec2, f32)], prefer: Vec2, r: f32, clear: &dyn Fn(Vec2, f32) -> bool) -> Option<Vec2> {
    let door = h.prop.back_door.unwrap_or(h.centre);
    let ok = |p: Vec2| {
        (p - h.centre).dot(h.front_dir) < 0.0
            && sim::map::point_in_polygon(p, &h.prop.outline)
            && (0..8).all(|i| {
                let q = p + Vec2::new(1.0, 0.0).rot(i as f32 * std::f32::consts::FRAC_PI_4) * r;
                grid.walkable(q) && sim::map::point_in_polygon(q, &h.prop.outline)
            })
            && grid.walkable(p) && clear(p, r)
            && p.dist(door) > 0.7 + r
            && taken.iter().all(|&(q, rq)| p.dist(q) > r + rq + 0.5)
            && [Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(-1.0, 0.0), Vec2::new(0.0, -1.0)].iter().any(|&d| grid.cell_of(p + d * (r + 0.5)).is_some_and(|c| reach.contains(&c)))
    };
    std::iter::once(Vec2::ZERO).chain(ring_offsets(7.5, 0.5, 16)).map(|d| prefer + d).find(|&p| ok(p))
}

fn thing(things: &mut Vec<Thing>, t: Thing) -> u32 {
    things.push(t);
    (things.len() - 1) as u32
}

fn new_thing(kind: ThingKind, pos: Vec2, facing: Vec2, radius_m: f32, height_m: f32, property: u32, look: u32) -> Thing {
    let mut t = crate::furnishing::make(kind, pos, facing, radius_m, height_m, look);
    t.property = Some(property);
    t
}

fn owner_of(homes: &[Home], p: Vec2) -> Option<usize> {
    homes.iter().enumerate().filter(|(_, h)| sim::map::point_in_polygon(p, &h.prop.outline)).min_by(|(_, a), (_, b)| p.dist(a.centre).total_cmp(&p.dist(b.centre))).map(|(i, _)| i)
}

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
    let (walk, run) = if age >= 65 { (1.1, 3.6) } else if age < 8 { (1.0, 3.2) } else { (1.35, 4.4) };
    (senses, height.min(1.95), walk, run)
}

struct YardPlacement {
    things: Vec<Thing>,
    extras: Vec<Extra>,
    garage_doors: Vec<GarageDoor>,
    gardener_chair: Option<u32>,
    pots: Vec<(u32, &'static str)>,
    photo_cars: Vec<Vec<(u32, Vec2, Vec2)>>,
}

struct CarAssignment {
    cars: Vec<Car>,
    car_plans: Vec<CarPlan>,
    hh_cars: Vec<Vec<u32>>,
}

struct Scheduled {
    residents: Vec<Resident>,
    households: Vec<Household>,
    pets: Vec<Pet>,
    gardener: Option<u32>,
}

struct GamifyCtx<'a> {
    map: &'a mut MapData,
    o: &'a Options,
    cal: sim::humans::Calendar,
    daylight: Vec<sim::humans::Daylight>,
    census: &'static census::Census,
    base: sim::humans::WalkGrid,
    reserved: Vec<(Vec2, f32)>,
    homes: Vec<Home>,
    garden: Option<(usize, (Vec2, Vec2))>,
    makeups: Vec<(usize, u32, Makeup)>,
    first_of: Vec<usize>,
    s: Stream,
    report: Vec<String>,
}

pub fn gamify(map: &mut MapData, real_lots: usize, o: &Options) -> Result<Gamified, String> {
    sim::progress::at(sim::progress::Phase::People, 0.0);
    crate::furnishing::furnish(map, o.seed, real_lots);
    let mut report = Vec::new();
    let cal = sun::calendar(&o.when, o.lat);
    let daylight: Vec<_> = (0..=o.days).map(|d| sun::daylight(o.lat, o.lon, ((cal.day_of_year as u32 - 1 + d) % 365 + 1) as u16)).collect();
    report.push(format!(
        "calendar: {:04}-{:02}-{:02} {:02}:{:02}, weekday {}, {}; sunrise {:02}:{:02}, sunset {:02}:{:02}",
        o.when.year, o.when.month, o.when.day, o.when.hour, o.when.minute, cal.weekday, cal.season.name(),
        daylight[0].sunrise_s / 3600, daylight[0].sunrise_s / 60 % 60, daylight[0].sunset_s / 3600, daylight[0].sunset_s / 60 % 60
    ));
    let census = census::at(o.lat, o.lon);
    let base = grids::base_grid(map);
    let mut homes = homes::homes(map, &base, real_lots);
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
    let pool = 12.max(n_live.min(40)).min(homes.len());
    let reserved = crate::furnishing::reserved(map);
    let crowd = |i: usize| homes.iter().enumerate().filter(|&(j, o)| j != i && o.centre.dist(homes[i].centre) <= GARDEN_CROWD_M).count();
    let garden = (0..pool)
        .filter(|&i| homes[i].kind != HomeKind::Flat)
        .filter_map(|i| {
            let spot = garden_spot(&homes[i], &base).filter(|(p, _, _)| reserved.iter().all(|(q, r)| p.dist(*q) > r + 0.5));
            let existing = map.things.iter().find(|t| t.kind == ThingKind::GardenChair && owner_of(&homes, t.pos) == Some(i)).map(|t| {
                let (face, open) = best_facing(t.pos, t.facing, &base);
                (t.pos, face, open)
            });
            let pick = match (spot, existing) {
                (Some(s), Some(e)) => if e.2 >= s.2 && e.2 >= 3.0 { e } else { s },
                (Some(s), None) => s,
                (None, Some(e)) => e,
                (None, None) => return None,
            };
            Some((i, (pick.0, pick.1), pick.2))
        })
        .min_by_key(|&(i, _, open)| (open < 3.0, crowd(i), i))
        .map(|(i, g, _)| (i, g));
    if o.stage == Stage::GardenSit && garden.is_none() {
        return Err(format!("phase 2: none of the {pool} best-described homes has a back garden with room for a chair and pots"));
    }
    let taste = people::garden_taste(&map.region);
    let total_hh: usize = homes.iter().map(|h| h.flats as usize).sum();
    let mut ranks: Vec<usize> = (0..total_hh).collect();
    let mut rs = Stream::new(o.seed ^ 0x512E_0001);
    for i in (1..ranks.len()).rev() {
        let j = rs.pick(i + 1);
        ranks.swap(i, j);
    }
    let mut makeups: Vec<(usize, u32, Makeup)> = Vec::new();
    for (hi, h) in homes.iter().enumerate() {
        for f in 0..h.flats {
            let mut s = Stream::new(o.seed ^ (h.prop.home as u64).wrapping_mul(0x9E37_79B9) ^ ((f as u64) << 40) ^ 0x4855_5348);
            let force = garden.is_some_and(|(gi, _)| gi == hi) && f == 0;
            let place = (ranks[makeups.len()] as f32 + 0.5) / total_hh.max(1) as f32;
            makeups.push((hi, f, people::draw(census, h.kind, h.hints, force, taste, place, &mut s)));
        }
    }
    let mut first_of = vec![usize::MAX; homes.len()];
    for (k, m) in makeups.iter().enumerate() {
        if first_of[m.0] == usize::MAX {
            first_of[m.0] = k;
        }
    }
    let mut ctx = GamifyCtx { map, o, cal, daylight, census, base, reserved, homes, garden, makeups, first_of, s: Stream::new(o.seed), report };
    let mut placed = ctx.place_yard_things();
    let mut graph = roads::RoadGraph::build(ctx.map);
    let assigned = ctx.assign_cars(&mut placed, &mut graph);
    let mut grid = grids::base_grid(ctx.map);
    grids::add_things(&mut grid, &placed.things);
    let scheduled = ctx.schedule_households(&placed, &assigned, &graph, &grid);
    ctx.assemble_plan(placed, assigned, scheduled, grid)
}

impl GamifyCtx<'_> {
    fn place_yard_things(&mut self) -> YardPlacement {
        let model = crate::fill::yard_model(&self.map.region);
        let has_kids = |hi: usize, under: u8| self.makeups.iter().filter(|m| m.0 == hi).any(|m| m.2.members.iter().any(|p| p.age < under));
        let has_pet = |hi: usize, k: PetKind| self.makeups.iter().filter(|m| m.0 == hi).any(|m| if k == PetKind::Dog { m.2.dogs > 0 } else { m.2.cats > 0 });
        let mut things = std::mem::take(&mut self.map.things);
        for (i, t) in things.iter_mut().enumerate() {
            let owner = owner_of(&self.homes, t.pos);
            t.property = owner.map(|i| i as u32);
            if let Some(hi) = owner { self.homes[hi].prop.things.push(i as u32); }
        }
        let mut props_gone: Vec<u32> = Vec::new();
        let mut gardener_chair = None;
        let mut pots = Vec::new();
        let mut garage_doors: Vec<GarageDoor> = Vec::new();
        let mut extras: Vec<Extra> = Vec::new();
        let mut new_yard: Vec<YardObject> = Vec::new();
        let mut added_counts = [0usize; 8];
        for t in &things {
            match t.kind {
                ThingKind::GardenTable => added_counts[1] += 1,
                ThingKind::Bbq => added_counts[2] += 1,
                ThingKind::WashingLine => added_counts[3] += 1,
                ThingKind::Pot => added_counts[4] += 1,
                _ => {}
            }
        }
        let routes = crate::furnishing::Corridors::new(self.map, &self.homes, &self.base);
        for hi in 0..self.homes.len() {
            let pi = hi as u32;
            let h = &mut self.homes[hi];
            let mut ex = Extra { tend: Vec::new(), front_pots: Vec::new(), bins: Vec::new(), play: Vec::new(), chair: None, door: None, photo_cars: Vec::new() };
            ex.front_pots.extend(things.iter().filter(|t| t.property == Some(pi) && t.kind == ThingKind::Pot && (t.pos - h.centre).dot(h.front_dir) >= 0.0).filter_map(|t| self.base.nearest_walkable(t.pos + h.front_dir * 0.6, 1.0)));
            for &p in &h.props {
                let pr = &self.map.props[p as usize];
                let kind = match pr.kind { PropKind::Bin => ThingKind::TrashCan, PropKind::Compost => ThingKind::Compost, _ => ThingKind::Dumpster };
                let (r, ht) = match kind { ThingKind::TrashCan => (0.32, 1.05), ThingKind::Compost => (0.4, 0.9), _ => (1.0, 1.3) };
                let id = thing(&mut things, Thing { kind, pos: pr.pos, facing: h.front_dir, radius_m: r, height_m: ht, property: Some(pi), seeds: 0, growing: Growing::Nothing, from_prop: Some(p), from_yard: None, look: self.s.pick(1000) as u32 });
                h.prop.things.push(id);
                if kind == ThingKind::TrashCan { ex.bins.push(pr.pos + h.front_dir * 0.6); }
                props_gone.push(p);
            }
            let side = h.front_dir.perp();
            let reach = h.reachable.clone();
            let reachable = |p: Vec2| self.base.cell_of(p).is_some_and(|c| reach.contains(&c));
            let way: Vec<Vec2> = std::iter::once(h.prop.front_door).chain(self.base.find_path(h.prop.front_door, h.prop.kerb, 30.0, 80_000).unwrap_or_default()).collect();
            let off_way = |p: Vec2| way.windows(2).all(|s| sim::map::dist_seg(p, s[0], s[1]) > 0.9) && p.dist(h.prop.front_door) > 0.9;
            let clear_way = |p: Vec2| off_way(p) && routes.clear(p, 0.32);
            if ex.bins.is_empty() && h.kind != HomeKind::Flat {
                let cands = [h.prop.front_door + side * 2.2 - h.front_dir * 0.4, h.prop.front_door - side * 2.2 - h.front_dir * 0.4, h.prop.front_door + h.front_dir * 1.6, h.prop.front_door + side * 3.2 + h.front_dir * 0.6];
                let ring = |own: bool| {
                    ring_offsets(5.0, 0.5, 12).map(|d| h.prop.front_door + d).find(|&p| {
                        self.base.walkable(p) && clear_way(p) && (!own || sim::map::point_in_polygon(p, &h.prop.outline))
                            && [Vec2::new(0.4, 0.0), Vec2::new(0.0, 0.4), Vec2::new(-0.4, 0.0), Vec2::new(0.0, -0.4)].iter().all(|&o| self.base.walkable(p + o))
                    })
                };
                let far = |strict: bool| ring_offsets(10.0, 0.5, 16).map(|d| h.prop.front_door + d).find(|&p| self.base.walkable(p) && if strict { clear_way(p) } else { off_way(p) });
                let spot = cands.into_iter().find(|&p| self.base.walkable(p) && sim::map::point_in_polygon(p, &h.prop.outline) && clear_way(p)).or_else(|| ring(true)).or_else(|| ring(false)).or_else(|| far(true)).or_else(|| far(false));
                if let Some(p) = spot {
                    let id = thing(&mut things, new_thing(ThingKind::TrashCan, p, h.front_dir, 0.32, 1.05, pi, self.s.pick(1000) as u32));
                    h.prop.things.push(id);
                    h.prop.added.push("trash can".into());
                    ex.bins.push(p + h.front_dir * 0.6);
                    added_counts[0] += 1;
                }
            }
            for &yi in &h.prop.yard_objects {
                let y = &self.map.yard_objects[yi as usize];
                let approach = || {
                    let sign = sim::map::signed_area(&y.outline).signum();
                    (0..y.outline.len()).flat_map(|i| {
                        let (a, b) = (y.outline[i], y.outline[(i + 1) % y.outline.len()]);
                        let out = -norm(b - a).perp() * sign * 0.5;
                        [0.25f32, 0.5, 0.75].into_iter().map(move |t| a.lerp(b, t) + out)
                    }).filter(|&p| self.base.walkable(p) && reachable(p) && sim::map::point_in_polygon(p, &h.prop.outline)).min_by(|p, q| p.dist(h.centre).total_cmp(&q.dist(h.centre)))
                };
                match y.kind {
                    YardKind::RaisedBed => {
                        let c = centroid(&y.outline);
                        let r = (area(&y.outline) / std::f32::consts::PI).sqrt();
                        let growing = if matches!(self.cal.season, sim::humans::Season::Spring | sim::humans::Season::Summer) { Growing::Vegetables } else { Growing::Nothing };
                        let id = thing(&mut things, Thing { kind: ThingKind::RaisedBed, pos: c, facing: h.front_dir, radius_m: r, height_m: y.height_m, property: Some(pi), seeds: if self.cal.season == sim::humans::Season::Spring { 8 } else { 0 }, growing, from_prop: None, from_yard: Some(yi), look: self.s.pick(1000) as u32 });
                        h.prop.things.push(id);
                        if let Some(p) = approach() { ex.tend.push(p); }
                    }
                    YardKind::GardenBed => { if let Some(p) = approach() { ex.tend.push(p); } }
                    YardKind::PlaySet | YardKind::Trampoline => {
                        let c = centroid(&y.outline);
                        let r = (area(&y.outline) / std::f32::consts::PI).sqrt();
                        ex.play.push(c + norm(h.centre - c) * (r + 0.6));
                    }
                    YardKind::Car => ex.photo_cars.push(yi),
                    _ => {}
                }
            }
            let own = |p: Vec2| sim::map::point_in_polygon(p, &h.prop.outline);
            ex.tend.retain(|p| self.base.walkable(*p) && reachable(*p) && own(*p));
            ex.play.retain(|p| self.base.walkable(*p) && reachable(*p) && own(*p));
            let back = -h.front_dir;
            let from = h.prop.back_door.unwrap_or(h.centre);
            if ex.tend.is_empty() && h.kind != HomeKind::Flat {
                let spot = [3.0_f32, 4.5, 6.0, 2.0].iter().flat_map(|&k| [0.0_f32, 30.0, -30.0].map(|a| from + back.rot(a.to_radians()) * k))
                    .find(|&p| self.base.walkable(p) && own(p) && self.base.clear_walk(from, p) && reachable(p));
                if let Some(p) = spot { ex.tend.push(p); }
            }
            let mut taken: Vec<(Vec2, f32)> = things.iter().filter(|t| t.property == Some(pi)).map(|t| (t.pos, t.radius_m)).chain(self.reserved.iter().copied()).collect();
            if let Some((gi, (spot, face))) = self.garden {
                if gi == hi {
                    let chair = things.iter().position(|t| t.property == Some(pi) && t.kind == ThingKind::GardenChair && t.pos.dist(spot) < 0.1).map(|i| {
                        things[i].facing = face;
                        i as u32
                    }).unwrap_or_else(|| {
                        let id = thing(&mut things, new_thing(ThingKind::GardenChair, spot, face, 0.35, 0.95, pi, self.s.pick(1000) as u32));
                        h.prop.things.push(id);
                        id
                    });
                    gardener_chair = Some(chair);
                    ex.chair = Some((chair, spot, face));
                    taken.push((spot, 0.5));
                    let table_at = spot + face.rot(60.0_f32.to_radians()) * 0.85;
                    if self.base.walkable(table_at) && !things.iter().any(|t| t.property == Some(pi) && t.kind == ThingKind::GardenTable && t.pos.dist(spot) < 3.0) {
                        let id = thing(&mut things, new_thing(ThingKind::GardenTable, table_at, face, 0.3, 0.7, pi, self.s.pick(1000) as u32));
                        h.prop.things.push(id);
                    }
                    for (deg, r, where_) in POTS {
                        let p = spot + face.rot(deg.to_radians()) * r;
                        if let Some(i) = things.iter().enumerate().filter(|(i, t)| t.property == Some(pi) && t.kind == ThingKind::Pot && t.pos.dist(p) < 1.0 && !pots.iter().any(|(id, _)| *id == *i as u32)).min_by(|(_, a), (_, b)| a.pos.dist(p).total_cmp(&b.pos.dist(p))).map(|(i, _)| i) {
                            things[i].seeds = 6;
                            pots.push((i as u32, where_));
                            continue;
                        }
                        if !self.base.walkable(p) || !own(p) || taken.iter().any(|&(q, radius)| p.dist(q) < radius + 0.25) {
                            self.report.push(format!("garden: no room for the {where_} pot at {deg:.0} degrees"));
                            continue;
                        }
                        let mut t = new_thing(ThingKind::Pot, p, face, 0.18, 0.32, pi, self.s.pick(1000) as u32);
                        t.seeds = 6;
                        t.growing = if self.s.next() < 0.35 { Growing::Seedlings } else { Growing::Nothing };
                        let id = thing(&mut things, t);
                        h.prop.things.push(id);
                        pots.push((id, where_));
                    }
                    taken.push((spot, 2.3));
                    h.prop.added.push(format!("garden chair, table and {} seeded plant pots", pots.len()));
                    self.report.push(format!("garden: chair at {:.1},{:.1} facing {:.2},{:.2}, {} pots", spot.x, spot.y, face.x, face.y, pots.len()));
                }
            }
            let route_clear = |p, radius| routes.clear(p, radius);
            if h.kind != HomeKind::Flat && h.back_garden_m2 >= 6.0 {
                let mut ys = Stream::new(self.o.seed ^ (h.prop.home as u64).wrapping_mul(0x51_7CC1_B727) ^ 0x5941_5244);
                let mut added: Vec<&str> = Vec::new();
                if has_pet(hi, PetKind::Dog) || has_pet(hi, PetKind::Cat) {
                    if let Some(p) = back_spot(h, &self.base, &reach, &taken, from + back.rot(50.0_f32.to_radians()) * 1.6, 0.25, &route_clear) {
                        let id = thing(&mut things, new_thing(ThingKind::PetBowl, p, h.front_dir, 0.15, 0.1, pi, ys.pick(1000) as u32));
                        h.prop.things.push(id);
                        taken.push((p, 0.25));
                        added.push("pet bowls");
                        added_counts[5] += 1;
                    }
                }
                if has_pet(hi, PetKind::Dog) && ys.next() < model.kennel as f32 {
                    if let Some(p) = back_spot(h, &self.base, &reach, &taken, from + back * 5.0, 0.7, &route_clear) {
                        let id = thing(&mut things, new_thing(ThingKind::Kennel, p, norm(from - p), 0.55, 0.9, pi, ys.pick(1000) as u32));
                        h.prop.things.push(id);
                        taken.push((p, 0.7));
                        added.push("kennel");
                        added_counts[6] += 1;
                    }
                }
                if has_kids(hi, 12) && ex.play.is_empty() && h.back_garden_m2 >= crate::fill::ROOM_PLAY_M2 {
                    let total_p = model.trampoline + model.play;
                    let (kind, half) = if ys.next() < (model.trampoline / total_p) as f32 { (YardKind::Trampoline, 1.8) } else { (YardKind::PlaySet, 1.5) };
                    if ys.next() < total_p.min(0.95) as f32 {
                        if let Some(c) = back_spot(h, &self.base, &reach, &taken, from + back * 7.0, half + 0.4, &route_clear) {
                            let outline: Vec<Vec2> = if kind == YardKind::Trampoline {
                                (0..12).map(|k| c + Vec2::new(1.0, 0.0).rot((30.0 * k as f32).to_radians()) * half).collect()
                            } else {
                                vec![c - side * half - back, c + side * half - back, c + side * half + back, c - side * half + back]
                            };
                            new_yard.push(YardObject { colour: None, surface: None, kind, outline, height_m: kind.default_height_m(), source: Source::Generated });
                            ex.play.push(c + norm(h.centre - c) * (half + 0.6));
                            taken.push((c, half + 0.4));
                            added.push(if kind == YardKind::Trampoline { "trampoline" } else { "play set" });
                            added_counts[7] += 1;
                        }
                    }
                }
                if !added.is_empty() { h.prop.added.push(added.join(", ")); }
            }
            if ex.play.is_empty() { ex.play = ex.tend.clone(); }
            if let Some(g) = &h.garage {
                garage_doors.push(GarageDoor { building: g.building, a: g.a, b: g.b, height_m: 2.1, open_s: 3.5 });
                ex.door = Some((garage_doors.len() - 1) as u32);
                h.prop.garage = ex.door;
            }
            extras.push(ex);
        }
        self.report.push(format!(
            "things: {} on {} lots; added {} bins, {} table-and-chair sets, {} barbecues, {} washing lines, {} patio pots, {} pet bowls, {} kennels, {} play sets and trampolines",
            things.len(), self.homes.len(), added_counts[0], added_counts[1], added_counts[2], added_counts[3], added_counts[4], added_counts[5], added_counts[6], added_counts[7]
        ));
        self.map.yard_objects.extend(new_yard);
        let photo_cars: Vec<Vec<(u32, Vec2, Vec2)>> = extras.iter().zip(&self.homes).map(|(ex, h)| {
            ex.photo_cars.iter().map(|&yi| {
                let y = &self.map.yard_objects[yi as usize];
                let c = centroid(&y.outline);
                let mut ax = longest_edge_dir(&y.outline);
                if ax.dot(h.centre - c) < 0.0 { ax = -ax; }
                (yi, c, ax)
            }).collect()
        }).collect();
        if !props_gone.is_empty() {
            props_gone.sort_unstable();
            props_gone.dedup();
            self.map.retain_props(|i, _| props_gone.binary_search(&(i as u32)).is_err());
        }
        for t in &mut things { t.from_prop = None; }
        YardPlacement { things, extras, garage_doors, gardener_chair, pots, photo_cars }
    }

    fn assign_cars(&mut self, placed: &mut YardPlacement, graph: &mut roads::RoadGraph) -> CarAssignment {
        let mut cars: Vec<Car> = Vec::new();
        let mut car_plans: Vec<CarPlan> = Vec::new();
        let mut hh_cars: Vec<Vec<u32>> = vec![Vec::new(); self.makeups.len()];
        let mut cars_gone: Vec<u32> = Vec::new();
        {
            let map = &*self.map;
            let ground = drivable::Ground::build(map);
            let fences = drivable::Fences::new(map);
            let clean = |line: &[Vec2]| {
                let (l, i, c) = drivable::measure(map, &ground, &fences, line);
                l == 0.0 && i == 0.0 && c == 0
            };
            let closed = graph.close_edges(|a, b| !clean(&[a, b]));
            if closed > 0 {
                self.report.push(format!("roads: {closed} stretches closed to cars (a fence across, or no way through)"));
            }
            let graph = &*graph;
            let mut street_taken: Vec<Vec2> = map.yard_objects.iter().filter(|y| y.kind == YardKind::Car).map(|y| centroid(&y.outline)).collect();
            let bays: Vec<(Vec2, Vec2)> = crate::parking::stalls(map).into_iter().map(|s| (s.at, s.heading)).filter(|(p, _)| ground.drivable(*p) && !street_taken.iter().any(|t| t.dist(*p) < 2.0)).collect();
            let blocked = |p: Vec2, u: Vec2| crate::parking::rectangle(p, u, 4.5, 1.8).iter().any(|q| map.buildings.iter().any(|b| sim::map::point_in_polygon(*q, &b.footprint)));
            let mut bay_taken = vec![false; bays.len()];
            let kerb_spots: Vec<(Vec2, Vec2, Option<u32>)> = crate::parking::kerb(map, &mut |_| true).into_iter().map(|k| (k.at, k.heading, None)).chain(
                map.yard_objects.iter().enumerate().filter(|(yi, y)| y.kind == YardKind::Car && y.source == Source::Generated && !placed.extras.iter().any(|e| e.photo_cars.contains(&(*yi as u32)))).filter_map(|(yi, y)| {
                    let c = centroid(&y.outline);
                    (ground.drivable(c) && ground.at(c) & drivable::ROAD != 0).then(|| (c, longest_edge_dir(&y.outline), Some(yi as u32)))
                })
            ).collect();
            let try_route = |parking: Parking, snap_at: Vec2, road_only: bool, gfront: Option<Vec2>, line: &[Vec2]| {
                let (q, a, b) = if road_only { graph.snap_road(snap_at)? } else { graph.snap(snap_at)? };
                let centre = graph.to_exit(q, a, b)?;
                let road_out = graph.lane(&centre);
                let road_in = roads::reversed(graph, &centre);
                let join_out = road_out[0].p;
                let join_in = road_in.last().map_or(join_out, |r| r.p);
                let (out_local, in_local) = week::local_routes(&parking, join_out, join_in, gfront, line);
                let whole: Vec<Vec2> = std::iter::once(parking.pos()).chain(out_local.iter().map(|r| r.p)).collect();
                let back: Vec<Vec2> = std::iter::once(join_in).chain(in_local.iter().map(|r| r.p)).collect();
                (clean(&whole) && clean(&back)).then_some((out_local, in_local, road_out, road_in))
            };
            let mut no_car = 0usize;
            for (k, (hi, _, mk)) in self.makeups.iter().enumerate() {
                if mk.cars == 0 { continue; }
                let h = &self.homes[*hi];
                let ex = &placed.extras[*hi];
                let mut slots: Vec<(Parking, Option<Vec2>, Vec<Vec2>, Option<u32>)> = Vec::new();
                let drive = h.prop.driveway.map(|y| map.yard_objects[y as usize].outline.clone());
                if self.first_of[*hi] == k {
                    if let (Some(g), Some(d)) = (&h.garage, ex.door) {
                        let front = g.mid + g.out * 1.8;
                        let line = drive.as_ref().map(|o| { let (a, b) = roads::drive_line(o, front); vec![a, b] });
                        slots.push((Parking::Garage { door: d, pos: g.bay, heading: -g.out }, Some(front), line.unwrap_or_default(), None));
                    }
                    for &(yi, c, ax) in &placed.photo_cars[*hi] {
                        let line = drive.as_ref().filter(|o| sim::map::point_in_polygon(c, o)).map(|o| vec![roads::drive_line(o, c).1]);
                        slots.push((Parking::Driveway { pos: c, heading: ax }, None, line.unwrap_or_default(), Some(yi)));
                    }
                    if let Some(o) = &drive {
                        let (a, b) = roads::drive_line(o, h.garage.as_ref().map_or(h.centre, |g| g.mid));
                        let heading = norm(a - b);
                        let p1 = a - heading * if h.garage.is_some() { 3.2 } else { 1.3 };
                        slots.push((Parking::Driveway { pos: p1, heading }, None, vec![b], None));
                        if a.dist(b) >= 9.5 {
                            slots.push((Parking::Driveway { pos: p1 - heading * 5.6, heading }, None, vec![b], None));
                        }
                    }
                }
                let mut assigned = 0;
                let mut used: Vec<usize> = Vec::new();
                while assigned < mk.cars {
                    let mut done = None;
                    for (si, (parking, gfront, line, photo)) in slots.iter().enumerate() {
                        if used.contains(&si) || cars.iter().any(|c| c.parking.pos().dist(parking.pos()) < 4.0) || !ground.drivable(parking.pos()) || ground.at(parking.pos()) & drivable::BUILDING != 0 || matches!(parking, Parking::Driveway { .. }) && blocked(parking.pos(), parking.heading()) {
                            continue;
                        }
                        let end = line.last().copied().unwrap_or(parking.pos());
                        if let Some((out_local, in_local, road_out, road_in)) = try_route(*parking, end, false, *gfront, line) {
                            done = Some((si, *parking, *gfront, out_local, in_local, road_out, road_in, *photo));
                            break;
                        }
                    }
                    let found = if let Some(x) = done {
                        used.push(x.0);
                        Some(x)
                    } else {
                        let mut cands: Vec<(f32, Option<usize>, Vec2, Vec2, Option<u32>)> = Vec::new();
                        if let Some((q, _, _)) = graph.snap_road(h.prop.kerb) {
                            for &(p, u, yi) in kerb_spots.iter().filter(|(p, _, yi)| p.dist(q) < KERB_REACH_M && yi.is_none_or(|id| !cars_gone.contains(&id))) {
                                cands.push((p.dist(h.prop.front_door), None, p, u, yi));
                            }
                        }
                        for (i, &(p, heading)) in bays.iter().enumerate().filter(|(i, b)| !bay_taken[*i] && b.0.dist(h.prop.front_door) < 120.0 && !blocked(b.0, b.1)) {
                            cands.push((p.dist(h.prop.front_door), Some(i), p, heading, None));
                        }
                        cands.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                        let mut spot = None;
                        for (_, bi, p, u, yi) in cands.into_iter().take(36) {
                            let (parking, snap_at) = if bi.is_some() {
                                (Parking::Driveway { pos: p, heading: u }, p)
                            } else {
                                if street_taken.iter().any(|t| t.dist(p) < 5.6 && (yi.is_none() || t.dist(p) > 0.2)) || !ground.drivable(p) || ground.at(p) & drivable::ROAD == 0 { continue }
                                let left = map.nearest_road_segment(p).is_some_and(|(_, q, _)| (q - p).dot(u.perp()) < 0.0);
                                let heading = if left == graph.left { u } else { -u };
                                (Parking::Street { pos: p, heading }, p + heading * 6.0)
                            };
                            if let Some((out_local, in_local, road_out, road_in)) = try_route(parking, snap_at, true, None, &[]) {
                                if let Some(i) = bi { bay_taken[i] = true; }
                                spot = Some((usize::MAX, parking, None, out_local, in_local, road_out, road_in, yi));
                                break;
                            }
                        }
                        spot
                    };
                    let Some((_, parking, gfront, out_local, in_local, road_out, road_in, photo)) = found else { break };
                    if let Parking::Street { pos, .. } = parking { street_taken.push(pos); }
                    if let Some(yi) = photo { cars_gone.push(yi); }
                    let look = self.s.pick(100_000) as u32;
                    let (length_m, width_m) = photo.map_or_else(|| {
                        let room = match parking { Parking::Garage { .. } => sim::map::PARKED_CAR_LENGTH_M, Parking::Street { .. } => crate::parking::KERB_ROOM_M, _ => crate::parking::STALL_ROOM_M };
                        sim::map::car_sized(sim::map::country(map), room, look)
                    }, |yi| { let (_, _, long, wide) = sim::map::yard_axes(&map.yard_objects[yi as usize].outline); (long, wide) });
                    cars.push(Car { property: *hi as u32, parking, length_m, width_m, look, from_yard: photo });
                    let car = (cars.len() - 1) as u32;
                    let l = parking.heading().perp();
                    let door_side = [parking.pos() + l * 1.4, parking.pos() - l * 1.4].into_iter().find(|p| self.base.walkable(*p)).unwrap_or(parking.pos() + l * 1.4);
                    let garage = match parking { Parking::Garage { door, .. } => gfront.map(|f| (door, f)), _ => None };
                    car_plans.push(CarPlan { car, parking, door_side, out_local, road_out: road_out[1..].to_vec(), road_in: road_in[..road_in.len().saturating_sub(1)].to_vec(), in_local, garage });
                    hh_cars[k].push(car);
                    assigned += 1;
                }
                if assigned < mk.cars { no_car += (mk.cars - assigned) as usize; }
            }
            let kinds = ["garage", "driveway", "street"].map(|n| cars.iter().filter(|c| c.parking.name() == n).count());
            self.report.push(format!("cars: {} ({} in garages, {} on drives, {} at the kerb); {} with no place to be kept", cars.len(), kinds[0], kinds[1], kinds[2], no_car));
        }
        cars_gone.sort_unstable();
        cars_gone.dedup();
        let remap = self.map.retain_yard_objects(|i, _| cars_gone.binary_search(&(i as u32)).is_err());
        for h in &mut self.homes {
            h.prop.yard_objects = h.prop.yard_objects.iter().filter_map(|&y| remap.get(y as usize).copied().flatten()).collect();
            h.prop.driveway = h.prop.driveway.and_then(|y| remap.get(y as usize).copied().flatten());
        }
        for t in &mut placed.things { t.from_yard = t.from_yard.and_then(|y| remap.get(y as usize).copied().flatten()); }
        for c in &mut cars { c.from_yard = c.from_yard.and_then(|y| remap.get(y as usize).copied().flatten()); }
        CarAssignment { cars, car_plans, hh_cars }
    }

    fn schedule_households(&mut self, placed: &YardPlacement, assigned: &CarAssignment, graph: &roads::RoadGraph, grid: &sim::humans::WalkGrid) -> Scheduled {
        let walk_off: Vec<Vec<Vec2>> = self.homes.iter().map(|h| {
            let Some((q, a, b)) = graph.snap_road(h.prop.kerb).or_else(|| graph.snap(h.prop.kerb)) else { return Vec::new() };
            match graph.to_exit_with(q, a, b) {
                Some((pts, offs)) => roads::sidewalk(&pts, &offs, h.prop.kerb, h.prop.kerb).into_iter().map(|p| Vec2::new(p.x.clamp(0.3, self.map.width - 0.3), p.y.clamp(0.3, self.map.height - 0.3))).collect(),
                None => Vec::new(),
            }
        }).collect();
        let school_bus = matches!(self.census.code.as_str(), "US" | "CA");
        let bin_day = 1 + (((self.o.lat * 1000.0).abs() as u64 + (self.o.lon * 1000.0).abs() as u64) % 5) as u8;
        let (mut residents, mut households, mut pets) = (Vec::new(), Vec::new(), Vec::new());
        let mut gardener = None;
        let start_abs = self.cal.start_s;
        let mut straight_total = 0;
        let fast_forward = |acts: &[(u32, Act)]| -> usize {
            acts.iter().rposition(|(t, a)| *t <= start_abs && matches!(a.kind, ActKind::Stay { .. } | ActKind::Sit { .. } | ActKind::Away)).unwrap_or(0)
        };
        let rebase = |acts: &[(u32, Act)]| -> Vec<Act> {
            acts.iter().map(|(t, a)| { let mut a = a.clone(); a.at_s = t.saturating_sub(start_abs); a }).collect()
        };
        let mut name_k = (self.o.seed % 997) as usize;
        let mut pet_k = (self.o.seed % 13) as usize;
        sim::progress::at(sim::progress::Phase::People, 0.8);
        let mut drawn = 0;
        let turns: Vec<(usize, usize)> = self.makeups.iter().enumerate().map(|(k, m)| { drawn += m.2.members.len(); (k, drawn - m.2.members.len()) }).collect();
        let weeks = sim::par::map(&turns, |&(k, first)| {
            let (hi, flat, mk) = &self.makeups[k];
            let paths = week::Paths::default();
            let h = &self.homes[*hi];
            let ex = &placed.extras[*hi];
            let mut s = Stream::new(self.o.seed ^ (h.prop.home as u64).wrapping_mul(0x2545_F491) ^ ((*flat as u64) << 32) ^ 0x5045_4F50);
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
            let mut drivers: Vec<usize> = (0..mk.members.len()).filter(|&i| mk.members[i].drives).collect();
            let prio = |r: Role| match r { Role::Commuter => 0, Role::ShiftWorker => 1, Role::HomeWorker => 2, Role::Carer => 3, Role::Retiree => 4, Role::Student => 5, Role::Child => 6 };
            drivers.sort_by_key(|&i| (prio(mk.members[i].role), i));
            let stroll: Vec<Vec2> = if mk.dogs > 0 {
                graph.snap_road(h.prop.kerb).or_else(|| graph.snap(h.prop.kerb)).map_or_else(Vec::new, |(q, a, b)| {
                    let (pts, offs) = graph.stroll(q, a, b, 140.0 + s.range(0.0, 160.0));
                    let mut out = roads::sidewalk(&pts, &offs, h.prop.kerb, h.prop.kerb);
                    let mut back = out.clone();
                    back.reverse();
                    out.extend(back.into_iter().skip(1));
                    out
                })
            } else { Vec::new() };
            let flat_rooms: Vec<Vec2> = h.rooms.iter().map(|r| r.1).collect();
            let flat_room = (h.kind == HomeKind::Flat && !flat_rooms.is_empty()).then(|| flat_rooms[*flat as usize % flat_rooms.len()]);
            mk.members.iter().enumerate().map(|(mi, m)| {
                let car_plan = drivers.iter().position(|&d| d == mi).and_then(|pos| assigned.hh_cars[k].get(pos)).and_then(|&c| assigned.car_plans.iter().find(|p| p.car == c));
                let is_gardener = ex.chair.is_some() && *flat == 0 && m.role == Role::Retiree && mk.members[..mi].iter().all(|b| b.role != Role::Retiree);
                let quiet_stage = self.o.stage == Stage::GardenSit && ex.chair.is_some() && !is_gardener;
                let force_sit = (is_gardener && self.o.stage == Stage::GardenSit).then(|| (start_abs.saturating_sub(120), start_abs + 3 * 3600));
                let duties = Duties { school_run: runner == Some(mi), dog_walks: walks[mi].clone(), bins: !quiet_stage && tidiest == Some(mi) && h.kind != HomeKind::Flat };
                let cx = Ctx {
                    grid, paths: &paths, home: h, home_index: *hi as u32, car: car_plan,
                    chair: if is_gardener { ex.chair } else { None },
                    tend: if quiet_stage { Vec::new() } else { ex.tend.clone() },
                    front_pots: if quiet_stage { Vec::new() } else { ex.front_pots.clone() },
                    bins: if quiet_stage { Vec::new() } else { ex.bins.clone() },
                    play: if quiet_stage { Vec::new() } else { ex.play.clone() },
                    season: self.cal.season, daylight: self.daylight.clone(), weekday: self.cal.weekday, days: self.o.days,
                    force_sit, age: m.age, tend_of: m.tend, duties, walk_off: walk_off[*hi].clone(), stroll: stroll.clone(),
                    school_bus, taken_until: 10, cared_for, bin_day, flat_room,
                };
                let mut rs = Stream::new(self.o.seed.wrapping_add(((first + mi) as u64) * 7919));
                let (acts, straight, walked) = week::week(&cx, m.role, &mut rs);
                (is_gardener, car_plan, acts, straight, walked, rs)
            }).collect::<Vec<_>>()
        });
        for ((k, (hi, flat, mk)), weeks) in self.makeups.iter().enumerate().zip(weeks) {
            let h = &self.homes[*hi];
            let ex = &placed.extras[*hi];
            let hh_index = households.len() as u32;
            let (mut members_idx, mut person_lines, mut dog_walks) = (Vec::new(), Vec::new(), Vec::new());
            for (m, (is_gardener, car, acts, straight, walked, mut rs)) in mk.members.iter().zip(weeks) {
                straight_total += straight;
                dog_walks.extend(walked);
                let at = fast_forward(&acts);
                let (start_pos, start_facing, start_posture, start_inside) = match &acts[at].1.kind {
                    ActKind::Stay { pos, facing, inside, .. } => (*pos, *facing, StartPosture::Standing, *inside),
                    ActKind::Sit { seat, .. } => (placed.things[*seat as usize].pos, placed.things[*seat as usize].facing, StartPosture::Sitting { seat: *seat }, None),
                    _ => (car.map_or(h.prop.front_door, |c| c.door_side), h.front_dir, StartPosture::Away, None),
                };
                let plan = rebase(&acts[at..]);
                let (senses, height_m, walk_mps, run_mps) = body(m.age, &mut rs);
                let name = people::person_name(name_k);
                name_k += 7;
                if households.len() < REPORT_HOUSEHOLDS {
                    let now = plan.first().map_or("nothing".to_string(), |a| format!("{} ({})", a.kind.label(), a.why));
                    person_lines.push(format!("  {name}, {} {}, {}: {} acts; at the start: {now}", m.age, m.role.name(), if car.is_some() { "drives" } else { "no car" }, plan.len()));
                }
                if is_gardener { gardener = Some(residents.len() as u32); }
                members_idx.push(residents.len() as u32);
                residents.push(Resident {
                    name, property: *hi as u32, household: hh_index, age: m.age, role: m.role, tendencies: m.tend,
                    reflexes: reflexes::person(&m.tend), car: car.map(|c| c.car), senses, height_m, walk_mps, run_mps,
                    look: rs.pick(100_000) as u32, plan, start_act: 0, start_pos, start_facing, start_posture, start_inside,
                });
            }
            let mut pet_idx = Vec::new();
            let garden_spots: Vec<Vec2> = if ex.tend.is_empty() { vec![h.prop.back_door.unwrap_or(h.prop.front_door)] } else { ex.tend.clone() };
            let roam: Vec<Vec2> = self.homes.iter().enumerate()
                .filter(|(j, o2)| *j != *hi && o2.kind != HomeKind::Flat && o2.centre.dist(h.centre) < 45.0)
                .filter_map(|(j, _)| placed.extras[j].tend.first().copied()).take(6).collect();
            for (kind, n) in [(PetKind::Dog, mk.dogs), (PetKind::Cat, mk.cats)] {
                for _ in 0..n {
                    let pc = PetCtx { kind, home: h, garden: garden_spots.clone(), roam: if h.kind == HomeKind::Flat { Vec::new() } else { roam.clone() }, walks: if kind == PetKind::Dog { dog_walks.clone() } else { Vec::new() }, daylight: self.daylight.clone(), days: self.o.days };
                    let mut ps = Stream::new(self.o.seed ^ (pets.len() as u64).wrapping_mul(0x7F4A_7C15) ^ 0x5045_5453);
                    let acts = week::pet_week(&pc, &mut ps);
                    let at = fast_forward(&acts);
                    let (start_pos, start_facing, start_inside) = match &acts[at].1.kind {
                        ActKind::Stay { pos, facing, .. } => (*pos, *facing, None),
                        _ => (h.front_in, h.front_dir, Some(h.prop.home)),
                    };
                    let dog = kind == PetKind::Dog;
                    let size = ps.next();
                    let tendencies = Tendencies { watchful: ps.range(0.5, 0.95), territorial: if dog { ps.range(0.5, 0.95) } else { ps.range(0.3, 0.8) }, curious: ps.range(0.5, 0.95), gardener: 0.0, tidy: 0.0, chronotype_min: 0 };
                    pet_idx.push(pets.len() as u32);
                    let length_m = if dog { 0.45 + size * 0.6 } else { 0.42 + size * 0.1 };
                    pets.push(Pet {
                        name: people::pet_name(pet_k), kind, household: hh_index, property: *hi as u32,
                        height_m: if dog { 0.3 + size * 0.4 } else { 0.24 + size * 0.05 }, length_m,
                        walk_mps: if dog { 1.3 } else { 0.9 }, run_mps: if dog { 7.0 + size * 4.0 } else { 8.5 },
                        senses: Senses { vision_m: 25.0, focus_deg: 40.0, near_deg: 100.0, side_deg: 140.0, hearing: 2.0, head_turn_deg: 90.0 },
                        smell_m: if dog { 30.0 } else { 12.0 }, reflexes: reflexes::pet(kind, length_m, &tendencies), tendencies,
                        look: ps.pick(100_000) as u32, plan: rebase(&acts[at..]), start_act: 0, start_pos, start_facing, start_inside,
                    });
                    pet_k += 5;
                }
            }
            if households.len() < REPORT_HOUSEHOLDS {
                self.report.push(format!(
                    "household {} at home {} ({:?}{}, score {:.1}): {} people, {} dogs, {} cats, {} cars{}",
                    households.len(), h.prop.home, h.kind, if h.kind == HomeKind::Flat { format!(" flat {flat}") } else { String::new() },
                    h.prop.score, mk.members.len(), mk.dogs, mk.cats, assigned.hh_cars[k].len(),
                    if h.prop.added.is_empty() || *flat > 0 { String::new() } else { format!("; added {}", h.prop.added.join(", ")) }
                ));
                self.report.append(&mut person_lines);
            }
            let resolve = reflexes::resolve(&members_idx.iter().map(|&r| residents[r as usize].tendencies.territorial).collect::<Vec<_>>());
            households.push(Household {
                property: *hi as u32, residents: members_idx, pets: pet_idx,
                source: format!("{} census: {}", self.census.code, self.census.source), resolve, defences: reflexes::defences(resolve),
            });
        }
        if households.len() > REPORT_HOUSEHOLDS {
            self.report.push(format!("... and {} more households", households.len() - REPORT_HOUSEHOLDS));
        }
        self.report.push(format!(
            "people: {} in {} households ({:.2} a household; census {:.2}), {} dogs, {} cats; {} walks had no path and go straight",
            residents.len(), households.len(), residents.len() as f32 / households.len().max(1) as f32, self.census.mean_size,
            pets.iter().filter(|p| p.kind == PetKind::Dog).count(), pets.iter().filter(|p| p.kind == PetKind::Cat).count(), straight_total
        ));
        Scheduled { residents, households, pets, gardener }
    }

    fn assemble_plan(mut self, placed: YardPlacement, assigned: CarAssignment, scheduled: Scheduled, grid: sim::humans::WalkGrid) -> Result<Gamified, String> {
        if self.o.stage == Stage::GardenSit {
            if !scheduled.gardener.is_some_and(|g| matches!(scheduled.residents[g as usize].start_posture, StartPosture::Sitting { .. })) {
                return Err("phase 2: the gardener is not in the garden chair at the start".into());
            }
            if !matches!(self.cal.season, sim::humans::Season::Spring | sim::humans::Season::Summer) {
                self.report.push(format!("garden: it is {}; the dev level has the gardener out anyway", self.cal.season.name()));
            }
            let s0 = self.daylight[0];
            if self.cal.start_s < s0.sunrise_s || self.cal.start_s > s0.sunset_s {
                self.report.push("garden: it is dark at the start; the dev level has the gardener out anyway".into());
            }
        }
        let properties = self.homes.iter().map(|h| h.prop.clone()).collect();
        let lamps = self.map.props.iter().filter(|p| p.kind == PropKind::Streetlamp).map(|p| p.pos).collect();
        let plan = TownPlan {
            calendar: self.cal, latitude: self.o.lat, longitude: self.o.lon, daylight: self.daylight, properties,
            things: placed.things, households: scheduled.households, residents: scheduled.residents, pets: scheduled.pets,
            cars: assigned.cars, garage_doors: placed.garage_doors, lamps, grid, notes: self.report.clone(),
        };
        Ok(Gamified { plan, gardener: scheduled.gardener, chair: placed.gardener_chair, pots: placed.pots, report: self.report })
    }
}
