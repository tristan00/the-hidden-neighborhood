

use std::collections::BTreeMap;

use sim::clock::TICKS_PER_HOUR;
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use sim::core::rng::Rng;
use crate::core::DT;
use sim::humans::grid::WalkGrid;
use sim::humans::{HumansState, Presence};
use sim::map::{AreaKind, BuildingKind, MapData, PropKind, Vec2};
use sim::species::{DietItem, Kind, Reaction, Shelter, SpeciesDb, SpeciesDef, Stance};
use crate::profile::{Attr, Profile};
use crate::world::{Body, Shared};



const EAT_TICKS: u32 = 100;
const FLEE_QUIET_TICKS: u32 = 60;
const DOG_FEAR_M: f32 = 8.0;
const FLY_ABOVE_M: f32 = 15.0;

const NAMES: [&str; 32] = [
    "Pip", "Moss", "Juniper", "Biscuit", "Nettle", "Sorrel", "Tansy", "Bramble", "Fennel", "Pickle", "Dot",
    "Clover", "Hazel", "Rook", "Wick", "Sprout", "Maple", "Ember", "Thistle", "Sable", "Mallow", "Pepper",
    "Quill", "Burdock", "Lark", "Fig", "Cobble", "Dusk", "Marlow", "Teasel", "Ash", "Wren",
];



#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Resting,
    Idle,
    Wandering,
    Foraging,
    Eating,
    Fleeing,
    GoingHome,
    Answering,
    Working,
    Fighting,
}

impl Activity {
    pub fn name(self) -> &'static str {
        match self {
            Activity::Resting => "asleep",
            Activity::Idle => "loafing",
            Activity::Wandering => "wandering",
            Activity::Foraging => "looking for food",
            Activity::Eating => "eating",
            Activity::Fleeing => "fleeing",
            Activity::GoingHome => "heading home",
            Activity::Answering => "answering a call",
            Activity::Working => "on a task",
            Activity::Fighting => "fighting",
        }
    }
}


#[derive(Clone, Debug, PartialEq)]
pub struct CrewAnimal {
    pub id: EntityId,
    pub species: usize,
    pub name: String,
    pub home: Vec2,
    pub profile: Profile,
    pub squad: Option<u32>,
    pub health: f32,
    pub hunger: f32,
    pub activity: Activity,
    pub target: Option<Vec2>,
    pub eat_item: Option<DietItem>,
    last_spot: Option<usize>,
    timer: u32,
    stuck: u32,
    best: f32,
    path: Vec<Vec2>,
    pub airborne: bool,
    pub meals: BTreeMap<DietItem, u32>,
}

impl CrewAnimal {
    pub fn def(&self) -> &'static SpeciesDef {
        &sim::species::species_db().species[self.species]
    }
    pub fn is_bird(&self) -> bool {
        self.def().kind == Kind::Bird
    }
    pub fn is_awake(&self, hour: u32) -> bool {
        self.def().active.contains_hour(hour)
    }
    pub(crate) fn timer_reset(&mut self) {
        self.timer = 0;
    }
    pub(crate) fn set_timer(&mut self, ticks: u32) {
        self.timer = ticks;
    }
    pub(crate) fn clear_path(&mut self) {
        self.path.clear();
    }
    pub(crate) fn head_straight(&mut self, target: Vec2) {
        if self.path.last() != Some(&target) {
            self.path = vec![target];
            self.best = f32::MAX;
        }
    }
}


#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub pos: Vec2,
    pub items: &'static [DietItem],
}

#[derive(Clone, Debug)]
pub struct CrewState {
    pub animals: Vec<CrewAnimal>,
    pub spots: Vec<Spot>,
    pub region: String,
    pub(crate) rng: Rng,
}

impl Default for CrewState {
    fn default() -> Self {
        CrewState { animals: Vec::new(), spots: Vec::new(), region: String::new(), rng: Rng::new(0) }
    }
}

impl StateHash for CrewState {
    fn hash_into(&self, h: &mut Hasher) {
        let hv = |h: &mut Hasher, v: Vec2| {
            h.write_f32(v.x);
            h.write_f32(v.y);
        };
        h.write_u64(self.animals.len() as u64);
        for a in &self.animals {
            a.id.hash_into(h);
            h.write_u64(a.species as u64);
            h.write_bytes(a.name.as_bytes());
            hv(h, a.home);
            a.profile.hash_into(h);
            h.write_u32(a.squad.unwrap_or(u32::MAX));
            h.write_f32(a.health);
            h.write_f32(a.hunger);
            h.write_u8(a.activity as u8);
            match a.target {
                Some(t) => {
                    h.write_u8(1);
                    hv(h, t);
                }
                None => h.write_u8(0),
            }
            h.write_u8(a.eat_item.map_or(255, |d| d as u8));
            h.write_u64(a.last_spot.map_or(u64::MAX, |s| s as u64));
            h.write_u32(a.timer);
            h.write_u32(a.stuck);
            h.write_f32(a.best);
            h.write_u64(a.path.len() as u64);
            for w in &a.path {
                hv(h, *w);
            }
            h.write_u8(a.airborne as u8);
        }
        h.write_u64(self.spots.len() as u64);
        h.write_bytes(self.region.as_bytes());
        self.rng.hash_into(h);
    }
}


fn resolve_region(map: &MapData, db: &SpeciesDb, player: sim::species::Species) -> String {
    if db.has_region(&map.region) {
        return map.region.clone();
    }
    db.get(player.data_id())
        .and_then(|s| s.regions.first().cloned())
        .or_else(|| db.regions.first().map(|r| r.code.clone()))
        .unwrap_or_default()
}

pub(crate) fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f32;
    Vec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

pub(crate) fn walkable_near(map: &MapData, p: Vec2) -> Vec2 {
    if !map.is_blocked(p) {
        return p;
    }
    for ring in 1..=80 {
        let r = ring as f32 * 0.5;
        for k in 0..16 {
            let ang = k as f32 / 16.0 * std::f32::consts::TAU;
            let q = Vec2::new(p.x + ang.cos() * r, p.y + ang.sin() * r);
            if !map.is_blocked(q) {
                return q;
            }
        }
    }
    map.spawn
}

pub fn public_near(grid: &sim::humans::grid::WalkGrid, p: Vec2, max_r: f32) -> Option<Vec2> {
    let rings = (0..=(max_r * 2.0) as u32).flat_map(|s| (0..16).map(move |k| (s as f32 * 0.5, k as f32 / 16.0 * std::f32::consts::TAU)));
    rings.map(|(r, a)| Vec2::new(p.x + a.cos() * r, p.y + a.sin() * r)).find(|q| grid.walkable(*q) && grid.domain_at(*q) == 0)
}

pub(crate) fn shelter_points(map: &MapData, s: Shelter) -> Vec<Vec2> {
    let props = |k: PropKind| map.props.iter().filter(move |p| p.kind == k).map(|p| p.pos).collect::<Vec<_>>();
    let buildings = |f: &dyn Fn(BuildingKind) -> bool| {
        map.buildings.iter().filter(|b| f(b.kind)).flat_map(|b| b.footprint.iter().copied()).collect::<Vec<_>>()
    };
    let area_edges = |k: AreaKind| {
        map.areas.iter().filter(|a| a.kind == k).flat_map(|a| a.polygon.iter().copied()).collect::<Vec<_>>()
    };
    match s {
        Shelter::Burrow => area_edges(AreaKind::Park),
        Shelter::HollowTree | Shelter::Drey | Shelter::Treetop => props(PropKind::Tree),
        Shelter::Hedge => {
            let mut v = props(PropKind::Hedge);
            v.extend(area_edges(AreaKind::Yard));
            v
        }
        Shelter::Compost => props(PropKind::Compost),
        Shelter::Drain | Shelter::Culvert => props(PropKind::Drain),
        Shelter::UnderShed => buildings(&|k| k == BuildingKind::Shed),
        Shelter::Garage => buildings(&|k| k == BuildingKind::Garage),
        Shelter::UnderDeck => props(PropKind::Deck),
        Shelter::Attic | Shelter::RoofVoid | Shelter::Chimney | Shelter::WallCavity => {
            buildings(&|k| matches!(k, BuildingKind::House | BuildingKind::Terrace))
        }
        Shelter::BuildingLedge | Shelter::Rooftop => buildings(&|k| k != BuildingKind::Shed && k != BuildingKind::Garage),
        Shelter::Vehicle | Shelter::Bridge => map.alleys.iter().chain(map.roads.iter()).flat_map(|w| w.points.iter().copied()).collect(),
    }
}

const SCRAPS: &[DietItem] = &[DietItem::Scraps];
const COMPOST: &[DietItem] = &[DietItem::Scraps, DietItem::Invertebrates, DietItem::Fruit];
const TREE: &[DietItem] = &[DietItem::Fruit, DietItem::Seeds, DietItem::Eggs, DietItem::Invertebrates];
const HEDGE: &[DietItem] = &[DietItem::Invertebrates, DietItem::Fruit, DietItem::Seeds];
const PARK: &[DietItem] =
    &[DietItem::Invertebrates, DietItem::Vegetation, DietItem::Seeds, DietItem::Grain, DietItem::SmallVertebrates];
const YARD: &[DietItem] =
    &[DietItem::Invertebrates, DietItem::Vegetation, DietItem::Fruit, DietItem::SmallVertebrates, DietItem::Seeds];
const SHORE: &[DietItem] = &[DietItem::Fish, DietItem::Invertebrates];
const PORCH: &[DietItem] = &[DietItem::PetFood];
const ROAD: &[DietItem] = &[DietItem::Carrion];

fn forage_spots(map: &MapData) -> Vec<Spot> {
    let mut v = Vec::new();
    let mut add = |p: Vec2, items: &'static [DietItem]| v.push(Spot { pos: walkable_near(map, p), items });
    for p in &map.props {
        match p.kind {
            PropKind::Bin | PropKind::Dumpster => add(p.pos, SCRAPS),
            PropKind::Compost => add(p.pos, COMPOST),
            PropKind::Tree => add(p.pos, TREE),
            PropKind::Hedge => add(p.pos, HEDGE),
            _ => {}
        }
    }
    for a in &map.areas {
        if a.polygon.is_empty() {
            continue;
        }
        match a.kind {
            AreaKind::Park | AreaKind::Field | AreaKind::Wood | AreaKind::Wetland => add(centroid(&a.polygon), PARK),
            AreaKind::Yard => add(centroid(&a.polygon), YARD),
            AreaKind::Water => {
                for p in &a.polygon {
                    add(*p, SHORE);
                }
            }
            _ => {}
        }
    }
    for b in &map.buildings {
        match b.kind {
            BuildingKind::House | BuildingKind::Terrace => {
                if let Some(p) = b.footprint.first() {
                    add(*p, PORCH);
                }
            }
            BuildingKind::Shop | BuildingKind::Restaurant => {
                if let Some(p) = b.footprint.first() {
                    add(*p, SCRAPS);
                }
            }
            _ => {}
        }
    }
    for y in &map.yard_objects {
        if matches!(y.kind, sim::map::YardKind::GardenBed | sim::map::YardKind::RaisedBed | sim::map::YardKind::Greenhouse) && !y.outline.is_empty() {
            add(centroid(&y.outline), YARD);
        }
    }
    for w in &map.alleys {
        if let Some(p) = w.points.get(w.points.len() / 2) {
            add(*p, SCRAPS);
        }
    }
    for w in &map.roads {
        if let Some(p) = w.points.get(w.points.len() / 2) {
            add(*p, ROAD);
        }
    }
    v
}


impl CrewState {
    pub fn new(map: &MapData, seed: u64, species: sim::species::Species) -> CrewState {
        CrewState {
            animals: Vec::new(),
            spots: forage_spots(map),
            region: resolve_region(map, sim::species::species_db(), species),
            rng: Rng::new(seed ^ 0xC8E1_5EED_0000_0001),
        }
    }

    pub fn animal_mut(&mut self, id: EntityId) -> Option<&mut CrewAnimal> {
        self.animals.iter_mut().find(|a| a.id == id)
    }


    pub fn animal(&self, id: EntityId) -> Option<&CrewAnimal> {
        self.animals.iter().find(|a| a.id == id)
    }

    pub fn nearest(&self, shared: &sim::Shared, pos: Vec2, within: f32) -> Option<&CrewAnimal> {
        self.animals
            .iter()
            .filter_map(|a| shared.bodies.get(&a.id).map(|b| (a, dist(b.pos, pos))))
            .filter(|(_, d)| *d <= within)
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(a, _)| a)
    }

}


fn step_toward(map: &MapData, from: Vec2, to: Vec2, step: f32, flies: bool) -> (Vec2, bool, bool) {
    let d = dist(from, to);
    if d <= step.max(1e-4) {
        return (to, d > 1e-4, true);
    }
    let (dx, dy) = ((to.x - from.x) / d * step, (to.y - from.y) / d * step);
    let full = Vec2::new(from.x + dx, from.y + dy);
    let in_bounds = |p: Vec2| p.x >= 0.0 && p.y >= 0.0 && p.x <= map.width && p.y <= map.height;
    let ok = |p: Vec2| if flies { in_bounds(p) } else { !map.is_blocked(p) };
    match [full, Vec2::new(full.x, from.y), Vec2::new(from.x, full.y)].into_iter().find(|p| ok(*p)) {
        Some(p) => (p, true, false),
        None => (from, false, false),
    }
}

pub(crate) fn threatened(def: &SpeciesDef, boldness: f32, pos: Vec2, shared: &sim::Shared, humans: &HumansState) -> bool {
    let stance = match def.human_stance {
        Stance::Bold => 0.6,
        Stance::Habituated => 0.5,
        Stance::Wary => 1.0,
        Stance::Skittish => 1.3,
    };
    let human_range = def.flight_m * stance * (1.5 - boldness);
    let near = |id: &EntityId| shared.bodies.get(id).map(|b| dist(b.pos, pos));
    if humans.humans.iter().filter(|h| h.presence == Presence::Outside).any(|h| near(&h.id).is_some_and(|d| d <= human_range)) {
        return true;
    }
    let fears_dogs = matches!(def.dogs, Reaction::Flee | Reaction::Avoid | Reaction::PlayDead | Reaction::Curl);
    fears_dogs
        && humans
            .pets
            .iter()
            .filter(|p| p.presence == Presence::Outside && p.kind == sim::humans::PetKind::Dog)
            .any(|p| near(&p.id).is_some_and(|d| d <= DOG_FEAR_M))
}

fn decide(a: &mut CrewAnimal, spots: &[Spot], map: &MapData, rng: &mut Rng, pos: Vec2) {
    a.stuck = 0;
    if a.hunger >= 0.3 {
        let diet = &a.def().diet;
        let mut ok: Vec<(usize, f32)> = spots
            .iter()
            .enumerate()
            .filter(|(i, s)| Some(*i) != a.last_spot && s.items.iter().any(|d| diet.contains(d)))
            .map(|(i, s)| (i, dist(s.pos, pos)))
            .collect();
        ok.sort_by(|x, y| x.1.total_cmp(&y.1).then(x.0.cmp(&y.0)));
        ok.truncate(3);
        if !ok.is_empty() {
            let (i, _) = ok[rng.below(ok.len() as u32) as usize];
            let options: Vec<DietItem> = spots[i].items.iter().copied().filter(|d| diet.contains(d)).collect();
            a.eat_item = Some(options[rng.below(options.len() as u32) as usize]);
            a.last_spot = Some(i);
            a.target = Some(spots[i].pos);
            a.activity = Activity::Foraging;
            return;
        }
    }
    for _ in 0..8 {
        let ang = rng.unit_f32() * std::f32::consts::TAU;
        let r = 4.0 + rng.unit_f32() * 20.0;
        let p = Vec2::new(a.home.x + ang.cos() * r, a.home.y + ang.sin() * r);
        let inside = p.x >= 0.0 && p.y >= 0.0 && p.x <= map.width && p.y <= map.height;
        if inside && !map.is_blocked(p) {
            a.target = Some(p);
            a.activity = Activity::Wandering;
            return;
        }
    }
    a.activity = Activity::Idle;
    a.timer = 60;
    a.target = None;
}

pub(crate) enum Walk {
    Moving,
    Arrived,
    Unreachable,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn walk(a: &mut CrewAnimal, map: &MapData, grid: &WalkGrid, movers: &mut crate::world::Movers, target: Vec2, run: bool, pos: &mut Vec2, heading: &mut Vec2) -> Walk {
    if movers.drivers.contains_key(&a.id) {
        return walk_body(a, grid, movers, target, run, pos);
    }
    let def = a.def();
    let far = dist(*pos, target);
    let flies = def.kind == Kind::Bird && def.speed.fly > 0.0 && (far > FLY_ABOVE_M || map.is_blocked(*pos));
    a.airborne = flies;
    let speed = if flies {
        def.speed.fly
    } else if run {
        def.speed.run
    } else {
        def.speed.walk
    };
    let goal = if flies {
        a.path.clear();
        target
    } else {
        if a.path.last() != Some(&target) {
            match sim::humans::nav::find_path(map, *pos, target) {
                Some(p) => a.path = p,
                None => {
                    a.path.clear();
                    return Walk::Unreachable;
                }
            }
        }
        a.path[0]
    };
    let (p, moved, reached) = step_toward(map, *pos, goal, speed * DT, flies);
    if moved {
        let d = dist(*pos, p).max(1e-6);
        *heading = Vec2::new((p.x - pos.x) / d, (p.y - pos.y) / d);
        a.stuck = 0;
    } else if !reached {
        a.stuck += 1;
        if a.stuck > 60 {
            a.path.clear();
            a.stuck = 0;
        }
    }
    *pos = p;
    if reached && !flies {
        a.path.remove(0);
    }
    if dist(*pos, target) <= 1e-4 {
        a.path.clear();
        Walk::Arrived
    } else {
        Walk::Moving
    }
}

fn walk_body(a: &mut CrewAnimal, grid: &WalkGrid, movers: &mut crate::world::Movers, target: Vec2, run: bool, pos: &mut Vec2) -> Walk {
    a.airborne = false;
    if movers.is_parked(a.id) {
        let _ = movers.place(a.id, *pos);
    }
    if dist(*pos, target) <= ARRIVE_M {
        a.path.clear();
        a.stuck = 0;
        return Walk::Arrived;
    }
    if a.path.last() != Some(&target) {
        a.best = f32::MAX;
        a.path = grid.find_path(*pos, target, PATH_MARGIN_M, PATH_NODES).filter(|p| !p.is_empty()).unwrap_or_default();
        a.path.push(target);
    }
    while a.path.len() > 1 && dist(*pos, a.path[0]) <= ARRIVE_M {
        a.path.remove(0);
    }
    let goal = a.path[0];
    let input = movers.drivers.get(&a.id).map(|d| crate::world::Movers::toward(d, goal, run, false)).unwrap_or_default();
    movers.steer(a.id, input);
    let left = dist(*pos, target);
    if left < a.best - 0.5 {
        a.best = left;
        a.stuck = 0;
    }
    a.stuck += 1;
    if a.stuck >= STUCK_TICKS {
        a.stuck = 0;
        if dist(*pos, target) <= HOP_M && movers.place(a.id, target).is_ok() {
            *pos = target;
            return Walk::Arrived;
        }
        if movers.place(a.id, goal).is_ok() {
            *pos = goal;
        }
    }
    Walk::Moving
}

const ARRIVE_M: f32 = 0.4;
const STUCK_TICKS: u32 = 160;
const HOP_M: f32 = 25.0;
const PATH_MARGIN_M: f32 = 60.0;
const PATH_NODES: usize = 60_000;

fn step_animal(
    a: &mut CrewAnimal,
    ordered: bool,
    spots: &[Spot],
    rng: &mut Rng,
    shared: &mut Shared,
    map: &MapData,
    humans: &HumansState,
) {
    let def = a.def();
    let Some(body) = shared.bodies.get(&a.id).cloned() else { return };
    let awake = def.active.contains_hour(shared.clock.hour());
    let hours = (14.0 * def.mass_kg.sqrt().sqrt()).clamp(8.0, 36.0);
    let rate = 1.0 / (hours * TICKS_PER_HOUR as f32) * if awake { 1.0 } else { 0.5 };
    a.hunger = (a.hunger + rate).min(1.0);
    if ordered {
        return;
    }

    let mut pos = body.pos;
    let mut heading = body.heading;
    let calm = |a: &mut CrewAnimal, ticks: u32| {
        a.activity = Activity::Idle;
        a.timer = ticks;
        a.target = None;
        a.path.clear();
        a.airborne = false;
    };

    if !awake {
        if dist(pos, a.home) > 1e-4 {
            a.activity = Activity::GoingHome;
            a.target = Some(a.home);
            let home = a.home;
            if let Walk::Unreachable = walk(a, map, &humans.plan.grid, &mut shared.movers, home, false, &mut pos, &mut heading) {
                a.home = pos;
            }
        } else {
            a.activity = Activity::Resting;
            a.target = None;
            a.airborne = false;
            if shared.movers.drivers.contains_key(&a.id) {
                shared.movers.park(a.id);
            }
        }
    } else {
        let scared = threatened(def, a.profile.attr(Attr::Nerve), pos, shared, humans);
        if scared && a.activity != Activity::Fleeing {
            a.activity = Activity::Fleeing;
            a.timer = 0;
            a.target = Some(a.home);
        }
        match a.activity {
            Activity::Fleeing => {
                a.timer = if scared { 0 } else { a.timer + 1 };
                let home = a.home;
                if let Walk::Unreachable = walk(a, map, &humans.plan.grid, &mut shared.movers, home, true, &mut pos, &mut heading) {
                    a.home = pos;
                }
                if a.timer >= FLEE_QUIET_TICKS {
                    calm(a, 20);
                }
            }
            Activity::Answering | Activity::Working | Activity::Fighting => calm(a, 20),
            Activity::Resting | Activity::GoingHome => decide(a, spots, map, rng, pos),
            Activity::Idle => {
                if a.timer == 0 {
                    decide(a, spots, map, rng, pos);
                } else {
                    a.timer -= 1;
                }
            }
            Activity::Wandering | Activity::Foraging => match a.target {
                None => decide(a, spots, map, rng, pos),
                Some(t) => match walk(a, map, &humans.plan.grid, &mut shared.movers, t, false, &mut pos, &mut heading) {
                    Walk::Moving => {}
                    Walk::Arrived if a.activity == Activity::Foraging => {
                        a.activity = Activity::Eating;
                        a.timer = EAT_TICKS;
                        a.airborne = false;
                    }
                    Walk::Arrived => calm(a, 40 + rng.below(160)),
                    Walk::Unreachable => calm(a, 40),
                },
            },
            Activity::Eating => {
                if a.timer > 0 {
                    a.timer -= 1;
                } else {
                    a.hunger = (a.hunger - 0.5).max(0.0);
                    if let Some(item) = a.eat_item.take() {
                        *a.meals.entry(item).or_insert(0) += 1;
                    }
                    calm(a, 30);
                }
            }
        }
    }
    finish(a, shared, pos, heading);
}

fn finish(a: &CrewAnimal, shared: &mut Shared, pos: Vec2, heading: Vec2) {
    if let Some(b) = shared.bodies.get_mut(&a.id) {
        b.pos = pos;
        b.heading = heading;
    }
}

impl CrewState {
    pub fn spawn(&mut self, shared: &mut Shared, map: &MapData, species: usize, home: Vec2, squad: Option<u32>) -> EntityId {
        let def = &sim::species::species_db().species[species];
        let id = shared.ids.alloc();
        let first = self.rng.below(NAMES.len() as u32) as usize;
        let taken = |n: &str| self.animals.iter().any(|a| a.squad == squad && a.name == n);
        let name = (0..NAMES.len()).map(|k| NAMES[(first + k) % NAMES.len()]).find(|n| !taken(n)).unwrap_or(NAMES[first]).to_string();
        shared.bodies.insert(id, Body::at(home, Vec2::new(0.0, 1.0)));
        if def.kind != Kind::Bird {
            let driver = sim::motion::Driver::one(shared.movers.world.clone(), &def.id, &name, id.0 as u64, home)
                .or_else(|_| sim::motion::Driver::one(shared.movers.world.clone(), &def.id, &name, id.0 as u64, map.spawn));
            if let Ok(mut d) = driver {
                d.quiet = true;
                shared.movers.drivers.insert(id, d);
                let _ = shared.movers.place(id, home);
                shared.movers.park(id);
            }
        }
        self.animals.push(CrewAnimal {
            id,
            species,
            name,
            home,
            profile: Profile::roll(&mut self.rng),
            squad,
            health: 1.0,
            hunger: self.rng.unit_f32() * 0.4,
            activity: Activity::Resting,
            target: None,
            eat_item: None,
            last_spot: None,
            timer: 0,
            stuck: 0,
            best: f32::MAX,
            path: Vec::new(),
            airborne: false,
            meals: BTreeMap::new(),
        });
        id
    }
}


pub fn step_crew(state: &mut CrewState, shared: &mut Shared, map: &MapData, humans: &HumansState, ordered: &dyn Fn(EntityId) -> bool) {
    let CrewState { animals, spots, rng, .. } = state;
    for a in animals.iter_mut() {
        step_animal(a, ordered(a.id), spots, rng, shared, map, humans);
    }
}

