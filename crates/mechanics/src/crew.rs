use std::collections::BTreeMap;

use area::geom::ring_offsets;
use crate::features;
use crate::profile::{Attr, Profile};
use crate::tuning::tuning;
use crate::{hash_fields, named, Body, Movers, Shared, DT};
use sim::clock::TICKS_PER_HOUR;
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use sim::core::rng::Rng;
use sim::humans::grid::WalkGrid;
use sim::humans::{HumansState, Presence};
use sim::map::{MapData, Vec2};
use sim::species::{DietItem, Kind, Reaction, SpeciesDb, SpeciesDef, Stance};

const NAMES: [&str; 32] = [
    "Pip", "Moss", "Juniper", "Biscuit", "Nettle", "Sorrel", "Tansy", "Bramble", "Fennel", "Pickle", "Dot",
    "Clover", "Hazel", "Rook", "Wick", "Sprout", "Maple", "Ember", "Thistle", "Sable", "Mallow", "Pepper",
    "Quill", "Burdock", "Lark", "Fig", "Cobble", "Dusk", "Marlow", "Teasel", "Ash", "Wren",
];

named!(Activity {
    Resting => "asleep", Idle => "loafing", Wandering => "wandering", Foraging => "looking for food",
    Eating => "eating", Fleeing => "fleeing", GoingHome => "heading home", Answering => "answering a call",
    Working => "on a task", Fighting => "fighting",
});
impl Activity {
    pub fn name(self) -> &'static str { self.word() }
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
    pub fn def(&self) -> &'static SpeciesDef { &sim::species::species_db().species[self.species] }
    pub fn is_bird(&self) -> bool { self.def().kind == Kind::Bird }
    pub fn is_awake(&self, hour: u32) -> bool { self.def().active.contains_hour(hour) }
    pub(crate) fn timer_reset(&mut self) { self.timer = 0; }
    pub(crate) fn set_timer(&mut self, ticks: u32) { self.timer = ticks; }
    pub(crate) fn clear_path(&mut self) { self.path.clear(); }
    pub(crate) fn head_straight(&mut self, target: Vec2) {
        if self.path.last() != Some(&target) {
            self.path = vec![target];
            self.best = f32::MAX;
        }
    }
}

impl StateHash for CrewAnimal {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(
            h, self.id, self.species, self.name, self.home, self.profile, self.squad, self.health,
            self.hunger, self.activity as u8, self.target, self.eat_item.map(|d| d as u8),
            self.last_spot, self.timer, self.stuck, self.best, self.path, self.airborne
        );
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
        hash_fields!(h, self.animals, self.spots.len(), self.region, self.rng);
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

pub(crate) fn walkable_near(map: &MapData, p: Vec2) -> Vec2 {
    std::iter::once(Vec2::ZERO)
        .chain(ring_offsets(40.0, 0.5, 16))
        .map(|o| p + o)
        .find(|q| !map.is_blocked(*q))
        .unwrap_or(map.spawn)
}

pub fn public_near(grid: &WalkGrid, p: Vec2, max_r: f32) -> Option<Vec2> {
    std::iter::once(Vec2::ZERO)
        .chain(ring_offsets(max_r, 0.5, 16))
        .map(|o| p + o)
        .find(|q| grid.walkable(*q) && grid.domain_at(*q) == 0)
}

impl CrewState {
    pub fn new(map: &MapData, humans: &HumansState, seed: u64, species: sim::species::Species) -> CrewState {
        let spots = features::forage_spots(map, humans).into_iter().map(|(p, items)| Spot { pos: walkable_near(map, p), items }).collect();
        CrewState { animals: Vec::new(), spots, region: resolve_region(map, sim::species::species_db(), species), rng: Rng::new(seed ^ 0xC8E1_5EED_0000_0001) }
    }

    pub fn animal_mut(&mut self, id: EntityId) -> Option<&mut CrewAnimal> { self.animals.iter_mut().find(|a| a.id == id) }
    pub fn animal(&self, id: EntityId) -> Option<&CrewAnimal> { self.animals.iter().find(|a| a.id == id) }

    pub fn nearest(&self, shared: &sim::Shared, pos: Vec2, within: f32, pick: impl Fn(&CrewAnimal) -> bool) -> Option<&CrewAnimal> {
        self.animals
            .iter()
            .filter(|a| pick(a))
            .filter_map(|a| shared.bodies.get(&a.id).map(|b| (a, b.pos.dist(pos))))
            .filter(|(_, d)| *d <= within)
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(a, _)| a)
    }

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
            id, species, name, home, profile: Profile::roll(&mut self.rng), squad, health: 1.0, hunger: self.rng.unit_f32() * 0.4,
            activity: Activity::Resting, target: None, eat_item: None, last_spot: None, timer: 0, stuck: 0, best: f32::MAX,
            path: Vec::new(), airborne: false, meals: BTreeMap::new(),
        });
        id
    }
}

fn step_toward(map: &MapData, from: Vec2, to: Vec2, step: f32, flies: bool) -> (Vec2, bool, bool) {
    let d = from.dist(to);
    if d <= step.max(1e-4) {
        return (to, d > 1e-4, true);
    }
    let full = from + (to - from) * (step / d);
    let ok = |p: Vec2| if flies { map.in_bounds(p) } else { !map.is_blocked(p) };
    match [full, Vec2::new(full.x, from.y), Vec2::new(from.x, full.y)].into_iter().find(|p| ok(*p)) {
        Some(p) => (p, true, false),
        None => (from, false, false),
    }
}

pub(crate) fn threatened(def: &SpeciesDef, boldness: f32, pos: Vec2, shared: &sim::Shared, humans: &HumansState) -> bool {
    let stance = match def.human_stance { Stance::Bold => 0.6, Stance::Habituated => 0.5, Stance::Wary => 1.0, Stance::Skittish => 1.3 };
    let human_range = def.flight_m * stance * (1.5 - boldness);
    let near = |id: &EntityId| shared.bodies.get(id).map(|b| b.pos.dist(pos));
    if humans.humans.iter().filter(|h| h.presence == Presence::Outside).any(|h| near(&h.id).is_some_and(|d| d <= human_range)) {
        return true;
    }
    matches!(def.dogs, Reaction::Flee | Reaction::Avoid | Reaction::PlayDead | Reaction::Curl)
        && humans.pets.iter().filter(|p| p.presence == Presence::Outside && p.kind == sim::humans::PetKind::Dog).any(|p| near(&p.id).is_some_and(|d| d <= tuning().crew.dog_fear_m))
}

fn decide(a: &mut CrewAnimal, spots: &[Spot], map: &MapData, rng: &mut Rng, pos: Vec2) {
    a.stuck = 0;
    if a.hunger >= 0.3 {
        let diet = &a.def().diet;
        let mut ok: Vec<(usize, f32)> = spots
            .iter()
            .enumerate()
            .filter(|(i, s)| Some(*i) != a.last_spot && s.items.iter().any(|d| diet.contains(d)))
            .map(|(i, s)| (i, s.pos.dist(pos)))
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
        let p = a.home + Vec2::new(ang.cos(), ang.sin()) * (4.0 + rng.unit_f32() * 20.0);
        if map.in_bounds(p) && !map.is_blocked(p) {
            a.target = Some(p);
            a.activity = Activity::Wandering;
            return;
        }
    }
    a.activity = Activity::Idle;
    a.timer = 60;
    a.target = None;
}

pub(crate) enum Walk { Moving, Arrived, Unreachable }

pub(crate) fn step_walk(a: &mut CrewAnimal, shared: &mut sim::Shared, map: &MapData, grid: &WalkGrid, target: Vec2, run: bool) -> Walk {
    let Some(body) = shared.bodies.get(&a.id).cloned() else { return Walk::Unreachable };
    let (mut pos, mut heading) = (body.pos, body.heading);
    let res = walk(a, map, grid, &mut shared.movers, target, run, &mut pos, &mut heading);
    if let Some(b) = shared.bodies.get_mut(&a.id) {
        b.pos = pos;
        b.heading = heading;
    }
    res
}

#[allow(clippy::too_many_arguments)]
fn walk(a: &mut CrewAnimal, map: &MapData, grid: &WalkGrid, movers: &mut Movers, target: Vec2, run: bool, pos: &mut Vec2, heading: &mut Vec2) -> Walk {
    if movers.drivers.contains_key(&a.id) {
        return walk_body(a, grid, movers, target, run, pos);
    }
    let t = &tuning().crew;
    let def = a.def();
    let flies = def.kind == Kind::Bird && def.speed.fly > 0.0 && (pos.dist(target) > t.fly_above_m || map.is_blocked(*pos));
    a.airborne = flies;
    let speed = if flies { def.speed.fly } else if run { def.speed.run } else { def.speed.walk };
    let goal = if flies {
        a.path.clear();
        target
    } else {
        if a.path.last() != Some(&target) {
            match sim::humans::nav::find_path(map, *pos, target) {
                Some(p) => a.path = p,
                None => { a.path.clear(); return Walk::Unreachable; }
            }
        }
        a.path[0]
    };
    let (p, moved, reached) = step_toward(map, *pos, goal, speed * DT, flies);
    if moved {
        *heading = (p - *pos).norm();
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
    if pos.dist(target) <= 1e-4 { a.path.clear(); Walk::Arrived } else { Walk::Moving }
}

fn walk_body(a: &mut CrewAnimal, grid: &WalkGrid, movers: &mut Movers, target: Vec2, run: bool, pos: &mut Vec2) -> Walk {
    let t = &tuning().crew;
    a.airborne = false;
    if movers.is_parked(a.id) {
        let _ = movers.place(a.id, *pos);
    }
    if pos.dist(target) <= t.arrive_m {
        a.path.clear();
        a.stuck = 0;
        return Walk::Arrived;
    }
    if a.path.last() != Some(&target) {
        a.best = f32::MAX;
        a.path = grid.find_path(*pos, target, t.path_margin_m, t.path_nodes).filter(|p| !p.is_empty()).unwrap_or_default();
        a.path.push(target);
    }
    while a.path.len() > 1 && pos.dist(a.path[0]) <= t.arrive_m {
        a.path.remove(0);
        a.best = f32::MAX;
        a.stuck = 0;
    }
    let goal = a.path[0];
    let input = movers.drivers.get(&a.id).map(|d| Movers::toward(d, goal, run, false)).unwrap_or_default();
    movers.steer(a.id, input);
    let left = pos.dist(goal);
    if left < a.best - 0.3 {
        a.best = left;
        a.stuck = 0;
    }
    a.stuck += 1;
    if a.stuck >= t.stuck_ticks {
        a.stuck = 0;
        let place_near = |movers: &mut Movers, p: Vec2| {
            std::iter::once(Vec2::ZERO).chain(ring_offsets(1.5, 0.5, 8)).find_map(|o| movers.place(a.id, p + o).ok())
        };
        if pos.dist(target) <= t.hop_m {
            if let Some(p) = place_near(movers, target) {
                *pos = p;
                a.path.clear();
                return Walk::Arrived;
            }
        }
        if let Some(p) = place_near(movers, goal) {
            *pos = p;
            if a.path.len() > 1 { a.path.remove(0); } else { return Walk::Arrived; }
        } else if a.path.len() > 1 {
            a.path.remove(0);
        } else {
            return Walk::Unreachable;
        }
    }
    Walk::Moving
}

fn step_animal(a: &mut CrewAnimal, ordered: bool, spots: &[Spot], rng: &mut Rng, shared: &mut Shared, map: &MapData, humans: &HumansState) {
    let t = &tuning().crew;
    let def = a.def();
    let Some(pos) = shared.bodies.get(&a.id).map(|b| b.pos) else { return };
    let awake = def.active.contains_hour(shared.clock.hour());
    let hours = (14.0 * def.mass_kg.sqrt().sqrt()).clamp(8.0, 36.0);
    a.hunger = (a.hunger + 1.0 / (hours * TICKS_PER_HOUR as f32) * if awake { 1.0 } else { 0.5 }).min(1.0);
    if ordered {
        return;
    }
    let calm = |a: &mut CrewAnimal, ticks: u32| {
        a.activity = Activity::Idle;
        a.timer = ticks;
        a.target = None;
        a.path.clear();
        a.airborne = false;
    };
    if !awake {
        if pos.dist(a.home) > 1e-4 {
            a.activity = Activity::GoingHome;
            a.target = Some(a.home);
            let home = a.home;
            if let Walk::Unreachable = step_walk(a, shared, map, &humans.plan.grid, home, false) {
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
        return;
    }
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
            if let Walk::Unreachable = step_walk(a, shared, map, &humans.plan.grid, home, true) {
                a.home = pos;
            }
            if a.timer >= t.flee_quiet_ticks {
                calm(a, 20);
            }
        }
        Activity::Answering | Activity::Working | Activity::Fighting => calm(a, 20),
        Activity::Resting | Activity::GoingHome => decide(a, spots, map, rng, pos),
        Activity::Idle if a.timer == 0 => decide(a, spots, map, rng, pos),
        Activity::Idle => a.timer -= 1,
        Activity::Wandering | Activity::Foraging => match a.target {
            None => decide(a, spots, map, rng, pos),
            Some(goal) => match step_walk(a, shared, map, &humans.plan.grid, goal, false) {
                Walk::Moving => {}
                Walk::Arrived if a.activity == Activity::Foraging => {
                    a.activity = Activity::Eating;
                    a.timer = t.eat_ticks;
                    a.airborne = false;
                }
                Walk::Arrived => calm(a, 40 + rng.below(160)),
                Walk::Unreachable => calm(a, 40),
            },
        },
        Activity::Eating if a.timer > 0 => a.timer -= 1,
        Activity::Eating => {
            a.hunger = (a.hunger - 0.5).max(0.0);
            if let Some(item) = a.eat_item.take() {
                *a.meals.entry(item).or_insert(0) += 1;
            }
            calm(a, 30);
        }
    }
}

pub fn step_crew(state: &mut CrewState, shared: &mut Shared, map: &MapData, humans: &HumansState, ordered: &dyn Fn(EntityId) -> bool) {
    let CrewState { animals, spots, rng, .. } = state;
    for a in animals.iter_mut() {
        step_animal(a, ordered(a.id), spots, rng, shared, map, humans);
    }
}
