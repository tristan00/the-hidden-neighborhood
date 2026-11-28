

use std::collections::BTreeMap;

use sim::clock::{TICKS_PER_DAY, TICKS_PER_HOUR};
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use sim::core::rng::Rng;
use crate::core::{Event, EventKind, DT};
use sim::humans::{HumansState, Presence};
use sim::map::{AreaKind, BuildingKind, MapData, PropKind, Vec2};
use sim::species::{DietItem, Kind, Reaction, Shelter, SpeciesDb, SpeciesDef, Stance};
use crate::survival::FoodKind;
use crate::world::{Body, Shared};


pub const PER_SPECIES: usize = 2;
pub const MEET_M: f32 = 5.0;
pub const STIR_M: f32 = 3.0;
pub const SHARE_REACH_M: f32 = 3.0;
pub const CONTACT_M: f32 = 10.0;
pub const PORTIONS_PER_MEAL: u8 = 2;
pub const SHARE_FILL: f32 = 0.45;
pub const MIN_HUNGER_TO_ACCEPT: f32 = 0.2;
pub const HELP_HUNGER: f32 = 0.6;
pub const SHARE_TRUST: f32 = 0.06;
pub const HELP_TRUST: f32 = 0.12;
pub const SHARE_CRED: f32 = 1.0;
pub const HELP_CRED: f32 = 2.0;
pub const PROMISE_DAYS: u32 = 2;
pub const KEPT_TRUST: f32 = 0.10;
pub const KEPT_CRED: f32 = 2.5;
pub const BROKEN_TRUST: f32 = 0.18;
pub const BROKEN_CRED: f32 = 3.0;
pub const ABANDON_MIN_TRUST: f32 = 0.25;
pub const ABANDON_TRUST: f32 = 0.08;
pub const ABANDON_CRED: f32 = 1.5;
pub const CAUGHT_CRED: f32 = 6.0;
pub const CAUGHT_TRUST: f32 = 0.05;
pub const FAIR_RATIO: f32 = 0.8;
pub const FAIR_SPLIT_TRUST: f32 = 0.04;
pub const MAX_CRED: f32 = 100.0;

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
pub enum CrewCause {
    Shared,
    Helped,
    KeptPromise,
    BrokenPromise,
    Abandoned,
    Caught,
    BadSplit,
    FairSplit,
    SchemeDone,
    SchemeBlown,
}

impl CrewCause {
    pub fn name(self) -> &'static str {
        match self {
            CrewCause::Shared => "shared food",
            CrewCause::Helped => "helped when hungry",
            CrewCause::KeptPromise => "kept a promise",
            CrewCause::BrokenPromise => "broke a promise",
            CrewCause::Abandoned => "stayed away too long",
            CrewCause::Caught => "got caught",
            CrewCause::BadSplit => "unfair split",
            CrewCause::FairSplit => "fair split",
            CrewCause::SchemeDone => "pulled off a scheme together",
            CrewCause::SchemeBlown => "a scheme went wrong",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShareFailure {
    NobodyNear,
    Asleep,
    NothingToShare,
    WrongFood,
    NotHungry,
    AlreadyPromised,
}

impl ShareFailure {
    pub fn note(self) -> &'static str {
        match self {
            ShareFailure::NobodyNear => "nobody close enough",
            ShareFailure::Asleep => "it is asleep",
            ShareFailure::NothingToShare => "you have nothing to share; find food first",
            ShareFailure::WrongFood => "it will not eat that",
            ShareFailure::NotHungry => "it is not hungry",
            ShareFailure::AlreadyPromised => "you already promised it something",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CrewError {
    UnknownAnimal(EntityId),
    NotMet(EntityId),
    InvalidSplit(String),
}

impl std::fmt::Display for CrewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CrewError::UnknownAnimal(id) => write!(f, "no crew animal with id {}", id.0),
            CrewError::NotMet(id) => write!(f, "crew animal {} has not been met", id.0),
            CrewError::InvalidSplit(m) => write!(f, "invalid loot split: {m}"),
        }
    }
}

impl std::error::Error for CrewError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CredTier {
    Stranger,
    Newcomer,
    Known,
    Respected,
    Pillar,
}

impl CredTier {
    pub fn of(cred: f32) -> CredTier {
        match cred {
            c if c < 10.0 => CredTier::Stranger,
            c if c < 25.0 => CredTier::Newcomer,
            c if c < 50.0 => CredTier::Known,
            c if c < 75.0 => CredTier::Respected,
            _ => CredTier::Pillar,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            CredTier::Stranger => "stranger",
            CredTier::Newcomer => "newcomer",
            CredTier::Known => "known face",
            CredTier::Respected => "respected",
            CredTier::Pillar => "pillar of the neighbourhood",
        }
    }
}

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
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Personality {
    pub boldness: f32,
    pub sociability: f32,
    pub greed: f32,
    pub patience: f32,
}

impl Personality {
    pub fn describe(&self) -> &'static str {
        let t = [(self.boldness, "bold"), (self.sociability, "friendly"), (self.greed, "greedy"), (self.patience, "patient")];
        let mut best = t[0];
        for x in t {
            if x.0 > best.0 {
                best = x;
            }
        }
        best.1
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CrewAnimal {
    pub id: EntityId,
    pub species: usize,
    pub name: String,
    pub home: Vec2,
    pub personality: Personality,
    pub hunger: f32,
    pub activity: Activity,
    pub target: Option<Vec2>,
    pub eat_item: Option<DietItem>,
    last_spot: Option<usize>,
    timer: u32,
    stuck: u32,
    path: Vec<Vec2>,
    pub airborne: bool,
    pub met: bool,
    pub trust: f32,
    pub last_contact_day: u32,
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Promise {
    pub who: EntityId,
    pub due_day: u32,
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
    pub cred: f32,
    pub carried: Option<(FoodKind, u8)>,
    pub promises: Vec<Promise>,
    pub region: String,
    pub first_contact_day: u32,
    rng: Rng,
    scanned: usize,
}

impl Default for CrewState {
    fn default() -> Self {
        CrewState {
            animals: Vec::new(),
            spots: Vec::new(),
            cred: 0.0,
            carried: None,
            promises: Vec::new(),
            region: String::new(),
            first_contact_day: 0,
            rng: Rng::new(0),
            scanned: 0,
        }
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
            for v in [a.personality.boldness, a.personality.sociability, a.personality.greed, a.personality.patience, a.hunger, a.trust] {
                h.write_f32(v);
            }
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
            h.write_u64(a.path.len() as u64);
            for w in &a.path {
                hv(h, *w);
            }
            h.write_u8(a.airborne as u8);
            h.write_u8(a.met as u8);
            h.write_u32(a.last_contact_day);
            h.write_u64(a.meals.len() as u64);
            for (k, n) in &a.meals {
                h.write_u8(*k as u8);
                h.write_u32(*n);
            }
        }
        h.write_u64(self.spots.len() as u64);
        h.write_f32(self.cred);
        match self.carried {
            Some((k, n)) => {
                h.write_u8(1);
                h.write_u8(k as u8);
                h.write_u8(n);
            }
            None => h.write_u8(0),
        }
        h.write_u64(self.promises.len() as u64);
        for p in &self.promises {
            p.who.hash_into(h);
            h.write_u32(p.due_day);
        }
        h.write_bytes(self.region.as_bytes());
        self.rng.hash_into(h);
        h.write_u64(self.scanned as u64);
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

fn shelter_points(map: &MapData, s: Shelter) -> Vec<Vec2> {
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
            AreaKind::Park | AreaKind::Field | AreaKind::Wood => add(centroid(&a.polygon), PARK),
            AreaKind::Paved => {}
            AreaKind::Yard => add(centroid(&a.polygon), YARD),
            AreaKind::Water => {
                for p in &a.polygon {
                    add(*p, SHORE);
                }
            }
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

fn random_walkable(map: &MapData, rng: &mut Rng) -> Vec2 {
    for _ in 0..60 {
        let p = Vec2::new(rng.unit_f32() * map.width, rng.unit_f32() * map.height);
        if !map.is_blocked(p) {
            return p;
        }
    }
    map.spawn
}

impl CrewState {
    pub fn populate(map: &MapData, seed: u64, shared: &mut Shared) -> CrewState {
        let db = sim::species::species_db();
        let region = resolve_region(map, db, shared.species);
        let mut rng = Rng::new(seed ^ 0xC8E1_5EED_0000_0001);
        let spots = forage_spots(map);
        let mut animals = Vec::new();
        for (si, def) in db.species.iter().enumerate().filter(|(_, d)| d.lives_in(&region)) {
            for _ in 0..PER_SPECIES {
                let mut cands: Vec<Vec2> = Vec::new();
                for s in &def.shelters {
                    cands.extend(shelter_points(map, *s));
                }
                let home = if cands.is_empty() {
                    random_walkable(map, &mut rng)
                } else {
                    walkable_near(map, cands[rng.below(cands.len() as u32) as usize])
                };
                let id = shared.ids.alloc();
                let name = NAMES[rng.below(NAMES.len() as u32) as usize].to_string();
                let personality = Personality {
                    boldness: rng.unit_f32(),
                    sociability: rng.unit_f32(),
                    greed: rng.unit_f32(),
                    patience: rng.unit_f32(),
                };
                let hunger = rng.unit_f32() * 0.4;
                shared.bodies.insert(id, Body::at(home, Vec2::new(0.0, 1.0)));
                if def.kind != Kind::Bird {
                    let world = shared.movers.world.clone();
                    if let Ok(mut d) = sim::motion::Driver::one(world, &def.id, &name, id.0 as u64, home) {
                        d.quiet = true;
                        shared.movers.drivers.insert(id, d);
                    } else if let Ok(mut d) = sim::motion::Driver::one(shared.movers.world.clone(), &def.id, &name, id.0 as u64, map.spawn) {
                        d.quiet = true;
                        shared.movers.drivers.insert(id, d);
                        let _ = shared.movers.place(id, home);
                    }
                    shared.movers.park(id);
                }
                animals.push(CrewAnimal {
                    id,
                    species: si,
                    name,
                    home,
                    personality,
                    hunger,
                    activity: Activity::Resting,
                    target: None,
                    eat_item: None,
                    last_spot: None,
                    timer: 0,
                    stuck: 0,
                    path: Vec::new(),
                    airborne: false,
                    met: false,
                    trust: 0.0,
                    last_contact_day: shared.clock.day,
                    meals: BTreeMap::new(),
                });
            }
        }
        CrewState { animals, spots, cred: 0.0, carried: None, promises: Vec::new(), region, first_contact_day: crate::pacing::Pacing::bundled().first_contact_day, rng, scanned: 0 }
    }

    pub fn animal(&self, id: EntityId) -> Option<&CrewAnimal> {
        self.animals.iter().find(|a| a.id == id)
    }

    pub fn tier(&self) -> CredTier {
        CredTier::of(self.cred)
    }

    pub fn nearest(&self, shared: &sim::Shared, pos: Vec2, within: f32) -> Option<&CrewAnimal> {
        self.animals
            .iter()
            .filter_map(|a| shared.bodies.get(&a.id).map(|b| (a, dist(b.pos, pos))))
            .filter(|(_, d)| *d <= within)
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(a, _)| a)
    }


    fn change_trust(shared: &mut Shared, a: &mut CrewAnimal, delta: f32, cause: CrewCause) {
        let now = (a.trust + delta).clamp(0.0, 1.0);
        let applied = now - a.trust;
        a.trust = now;
        if applied.abs() > 1e-6 {
            let tick = shared.tick;
            shared.journal.push(Event { tick, kind: EventKind::TrustChanged { who: a.id, delta: applied, now, cause } });
        }
    }

    fn change_cred(shared: &mut Shared, cred: &mut f32, delta: f32, cause: CrewCause) {
        let now = (*cred + delta).clamp(0.0, MAX_CRED);
        let applied = now - *cred;
        *cred = now;
        if applied.abs() > 1e-6 {
            let tick = shared.tick;
            shared.journal.push(Event { tick, kind: EventKind::CredChanged { delta: applied, now, cause } });
        }
    }

    fn fail(shared: &mut Shared, why: ShareFailure) {
        let tick = shared.tick;
        shared.journal.push(Event { tick, kind: EventKind::ShareFailed { why } });
    }

    fn scan(&mut self, shared: &mut Shared) {
        let new: Vec<EventKind> = shared.journal[self.scanned.min(shared.journal.len())..].iter().map(|e| e.kind.clone()).collect();
        self.scanned = shared.journal.len();
        for k in new {
            match k {
                EventKind::Ate { kind } => self.carried = Some((kind, PORTIONS_PER_MEAL)),
                EventKind::Captured { .. } => {
                    Self::change_cred(shared, &mut self.cred, -CAUGHT_CRED, CrewCause::Caught);
                    for a in self.animals.iter_mut().filter(|a| a.met) {
                        let d = CAUGHT_TRUST * (1.5 - a.personality.boldness);
                        Self::change_trust(shared, a, -d, CrewCause::Caught);
                    }
                }
                _ => {}
            }
        }
    }

    fn meet(&mut self, shared: &mut Shared) {
        if shared.clock.day < self.first_contact_day {
            return;
        }
        let Some(player) = shared.bodies.get(&shared.player).map(|b| b.pos) else { return };
        let hour = shared.clock.hour();
        let day = shared.clock.day;
        let cred = self.cred;
        for a in &mut self.animals {
            let Some(b) = shared.bodies.get(&a.id) else { continue };
            let d = dist(b.pos, player);
            let awake = a.is_awake(hour);
            if !a.met && ((awake && d <= MEET_M) || d <= STIR_M) {
                a.met = true;
                a.trust = (0.05 + 0.10 * a.personality.sociability + 0.10 * cred / MAX_CRED).clamp(0.0, 1.0);
                a.last_contact_day = day;
                let tick = shared.tick;
                shared.journal.push(Event { tick, kind: EventKind::CrewMet { who: a.id } });
            }
            if a.met && awake && d <= CONTACT_M {
                a.last_contact_day = day;
            }
        }
    }

    fn reachable(&self, shared: &sim::Shared) -> Option<usize> {
        let p = shared.bodies.get(&shared.player)?.pos;
        self.animals
            .iter()
            .enumerate()
            .filter_map(|(i, a)| shared.bodies.get(&a.id).map(|b| (i, dist(b.pos, p))))
            .filter(|(_, d)| *d <= SHARE_REACH_M)
            .min_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(i, _)| i)
    }

    pub fn share(&mut self, shared: &mut Shared) {
        self.scan(shared);
        self.meet(shared);
        let Some(i) = self.reachable(shared) else { return Self::fail(shared, ShareFailure::NobodyNear) };
        let hour = shared.clock.hour();
        let day = shared.clock.day;
        let a = &mut self.animals[i];
        if !a.is_awake(hour) {
            return Self::fail(shared, ShareFailure::Asleep);
        }
        let Some((kind, left)) = self.carried.filter(|(_, n)| *n > 0) else {
            return Self::fail(shared, ShareFailure::NothingToShare);
        };
        let diet = &a.def().diet;
        let Some(pos) = diet.iter().position(|d| kind.items().contains(d)) else {
            return Self::fail(shared, ShareFailure::WrongFood);
        };
        if a.hunger < MIN_HUNGER_TO_ACCEPT {
            return Self::fail(shared, ShareFailure::NotHungry);
        }
        let item = diet[pos];
        self.carried = Some((kind, left - 1));
        let helped = a.hunger >= HELP_HUNGER;
        a.hunger = (a.hunger - SHARE_FILL).max(0.0);
        *a.meals.entry(item).or_insert(0) += 1;
        a.last_contact_day = day;
        let liked = if pos < 2 { 1.25 } else { 1.0 };
        let (base_t, base_c, cause) =
            if helped { (HELP_TRUST, HELP_CRED, CrewCause::Helped) } else { (SHARE_TRUST, SHARE_CRED, CrewCause::Shared) };
        let gain = base_t * liked * (0.6 + 0.8 * a.personality.sociability) * (1.0 - 0.5 * a.trust);
        Self::change_trust(shared, a, gain, cause);
        let cred_gain = base_c * (1.0 - self.cred / (2.0 * MAX_CRED));
        Self::change_cred(shared, &mut self.cred, cred_gain, cause);
        let who = a.id;
        if let Some(k) = self.promises.iter().position(|p| p.who == who) {
            self.promises.remove(k);
            let a = &mut self.animals[i];
            Self::change_trust(shared, a, KEPT_TRUST * (1.0 - 0.5 * a.trust), CrewCause::KeptPromise);
            Self::change_cred(shared, &mut self.cred, KEPT_CRED, CrewCause::KeptPromise);
        }
    }

    pub fn promise(&mut self, shared: &mut Shared) {
        self.scan(shared);
        self.meet(shared);
        let Some(i) = self.reachable(shared) else { return Self::fail(shared, ShareFailure::NobodyNear) };
        let a = &self.animals[i];
        if !a.is_awake(shared.clock.hour()) {
            return Self::fail(shared, ShareFailure::Asleep);
        }
        if self.promises.iter().any(|p| p.who == a.id) {
            return Self::fail(shared, ShareFailure::AlreadyPromised);
        }
        let due_day = shared.clock.day + PROMISE_DAYS;
        self.promises.push(Promise { who: a.id, due_day });
        let tick = shared.tick;
        shared.journal.push(Event { tick, kind: EventKind::PromiseMade { who: a.id, due_day } });
    }

    pub fn help(&mut self, shared: &mut Shared, who: EntityId, magnitude: f32) -> Result<(), CrewError> {
        if !(magnitude > 0.0 && magnitude <= 3.0) {
            return Err(CrewError::InvalidSplit(format!("help magnitude must be in (0, 3], got {magnitude}")));
        }
        let day = shared.clock.day;
        let i = self.animals.iter().position(|a| a.id == who).ok_or(CrewError::UnknownAnimal(who))?;
        if !self.animals[i].met {
            return Err(CrewError::NotMet(who));
        }
        let a = &mut self.animals[i];
        a.last_contact_day = day;
        Self::change_trust(shared, a, HELP_TRUST * magnitude * (1.0 - 0.5 * a.trust), CrewCause::Helped);
        Self::change_cred(shared, &mut self.cred, HELP_CRED * magnitude, CrewCause::Helped);
        Ok(())
    }

    pub fn scheme_result(&mut self, shared: &mut Shared, who: EntityId, trust: f32, cred: f32, cause: CrewCause) -> Result<(), CrewError> {
        if !(trust.is_finite() && cred.is_finite()) {
            return Err(CrewError::InvalidSplit("scheme result must be finite".to_string()));
        }
        let i = self.animals.iter().position(|a| a.id == who).ok_or(CrewError::UnknownAnimal(who))?;
        Self::change_trust(shared, &mut self.animals[i], trust, cause);
        if cred != 0.0 {
            Self::change_cred(shared, &mut self.cred, cred, cause);
        }
        Ok(())
    }

    pub fn split_loot(&mut self, shared: &mut Shared, loot: f32, parts: &[(EntityId, f32, f32)]) -> Result<(), CrewError> {
        let bad = |m: &str| Err(CrewError::InvalidSplit(m.to_string()));
        if !(loot.is_finite() && loot > 0.0) {
            return bad("loot must be positive");
        }
        if parts.is_empty() {
            return bad("no one to split with");
        }
        let mut total_c = 0.0;
        let mut total_r = 0.0;
        for (k, (id, c, r)) in parts.iter().enumerate() {
            if !(c.is_finite() && *c >= 0.0 && r.is_finite() && *r >= 0.0) {
                return bad("contributions and amounts must be finite and not negative");
            }
            if parts[..k].iter().any(|p| p.0 == *id) {
                return bad("an animal appears twice");
            }
            let a = self.animal(*id).ok_or(CrewError::UnknownAnimal(*id))?;
            if !a.met {
                return Err(CrewError::NotMet(*id));
            }
            total_c += c;
            total_r += r;
        }
        if total_c <= 0.0 {
            return bad("nobody contributed");
        }
        if total_r > loot * 1.0001 {
            return bad("more handed out than there is loot");
        }
        let mut bad_n = 0;
        for (id, c, r) in parts {
            let fair = loot * c / total_c;
            let ratio = if fair <= f32::EPSILON { 1.0 } else { r / fair };
            let i = self.animals.iter().position(|a| a.id == *id).expect("validated above");
            let a = &mut self.animals[i];
            if ratio < FAIR_RATIO {
                bad_n += 1;
                let loss = (FAIR_RATIO - ratio) * 0.5 * (0.5 + a.personality.greed);
                Self::change_trust(shared, a, -loss, CrewCause::BadSplit);
            } else if ratio >= 0.95 {
                Self::change_trust(shared, a, FAIR_SPLIT_TRUST, CrewCause::FairSplit);
            }
        }
        if bad_n > 0 {
            Self::change_cred(shared, &mut self.cred, -(2.0 * bad_n as f32).min(8.0), CrewCause::BadSplit);
        } else {
            Self::change_cred(shared, &mut self.cred, 2.0, CrewCause::FairSplit);
        }
        Ok(())
    }

    fn lapses(&mut self, shared: &mut Shared) {
        let day = shared.clock.day;
        let mut k = 0;
        while k < self.promises.len() {
            if day > self.promises[k].due_day {
                let p = self.promises.remove(k);
                if let Some(a) = self.animals.iter_mut().find(|a| a.id == p.who) {
                    Self::change_trust(shared, a, -BROKEN_TRUST, CrewCause::BrokenPromise);
                    Self::change_cred(shared, &mut self.cred, -BROKEN_CRED, CrewCause::BrokenPromise);
                }
            } else {
                k += 1;
            }
        }
        for a in self.animals.iter_mut().filter(|a| a.met && a.trust >= ABANDON_MIN_TRUST) {
            let tolerance = 2.0 + 3.0 * a.personality.patience;
            if day.saturating_sub(a.last_contact_day) as f32 > tolerance {
                a.last_contact_day = day;
                Self::change_trust(shared, a, -ABANDON_TRUST, CrewCause::Abandoned);
                Self::change_cred(shared, &mut self.cred, -ABANDON_CRED, CrewCause::Abandoned);
            }
        }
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

pub(crate) fn walk(a: &mut CrewAnimal, map: &MapData, movers: &mut crate::world::Movers, target: Vec2, run: bool, pos: &mut Vec2, heading: &mut Vec2) -> Walk {
    if movers.drivers.contains_key(&a.id) {
        return walk_body(a, map, movers, target, run, *pos);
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

fn walk_body(a: &mut CrewAnimal, map: &MapData, movers: &mut crate::world::Movers, target: Vec2, run: bool, pos: Vec2) -> Walk {
    a.airborne = false;
    if movers.is_parked(a.id) {
        let _ = movers.place(a.id, pos);
    }
    if dist(pos, target) <= ARRIVE_M {
        a.path.clear();
        a.stuck = 0;
        return Walk::Arrived;
    }
    if a.path.last() != Some(&target) {
        match sim::humans::nav::find_path(map, pos, target) {
            Some(p) => a.path = p,
            None if movers.drivers.get(&a.id).is_some_and(|d| d.body.pos.z > 0.3) => a.path = vec![target],
            None => {
                a.path.clear();
                return Walk::Unreachable;
            }
        }
    }
    while a.path.len() > 1 && dist(pos, a.path[0]) <= ARRIVE_M {
        a.path.remove(0);
    }
    let goal = a.path[0];
    let input = movers.drivers.get(&a.id).map(|d| crate::world::Movers::toward(d, goal, run, false)).unwrap_or_default();
    movers.steer(a.id, input);
    let moving = movers.drivers.get(&a.id).map_or(0.0, |d| d.speed) > 0.05;
    if moving {
        a.stuck = 0;
    } else {
        a.stuck += 1;
        if a.stuck == 60 {
            a.path.clear();
        }
        if a.stuck >= 120 {
            a.stuck = 0;
            let _ = movers.place(a.id, goal);
        }
    }
    Walk::Moving
}

const ARRIVE_M: f32 = 0.4;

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
            if let Walk::Unreachable = walk(a, map, &mut shared.movers, home, false, &mut pos, &mut heading) {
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
        let scared = threatened(def, a.personality.boldness, pos, shared, humans);
        if scared && a.activity != Activity::Fleeing {
            a.activity = Activity::Fleeing;
            a.timer = 0;
            a.target = Some(a.home);
        }
        match a.activity {
            Activity::Fleeing => {
                a.timer = if scared { 0 } else { a.timer + 1 };
                let home = a.home;
                if let Walk::Unreachable = walk(a, map, &mut shared.movers, home, true, &mut pos, &mut heading) {
                    a.home = pos;
                }
                if a.timer >= FLEE_QUIET_TICKS {
                    calm(a, 20);
                }
            }
            Activity::Answering => calm(a, 20),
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
                Some(t) => match walk(a, map, &mut shared.movers, t, false, &mut pos, &mut heading) {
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
    pub fn recruit(&mut self, shared: &mut Shared, species: &str, name: &str, at: Vec2) -> Result<EntityId, String> {
        let si = sim::species::species_db().species.iter().position(|d| d.id == species).ok_or_else(|| format!("unknown species '{species}'"))?;
        let def = &sim::species::species_db().species[si];
        if def.kind == Kind::Bird {
            return Err(format!("{} cannot join the squad (birds are crew, not squad)", def.name));
        }
        let id = shared.ids.alloc();
        let mut d = sim::motion::Driver::one(shared.movers.world.clone(), &def.id, name, id.0 as u64, at)?;
        d.quiet = true;
        shared.movers.drivers.insert(id, d);
        shared.bodies.insert(id, Body::at(at, Vec2::new(0.0, 1.0)));
        self.animals.push(CrewAnimal {
            id,
            species: si,
            name: name.to_string(),
            home: at,
            personality: Personality { boldness: 1.0, sociability: 1.0, greed: 0.2, patience: 1.0 },
            hunger: 0.1,
            activity: Activity::Idle,
            target: None,
            eat_item: None,
            last_spot: None,
            timer: 0,
            stuck: 0,
            path: Vec::new(),
            airborne: false,
            met: true,
            trust: 1.0,
            last_contact_day: shared.clock.day,
            meals: BTreeMap::new(),
        });
        Ok(id)
    }
}

pub fn step_crew(state: &mut CrewState, shared: &mut Shared, map: &MapData, humans: &HumansState, calls: &crate::calls::CallsState) {
    state.scan(shared);
    if state.animals.is_empty() {
        return;
    }
    {
        let CrewState { animals, spots, rng, .. } = state;
        for a in animals.iter_mut() {
            step_animal(a, calls.has_order(a.id), spots, rng, shared, map, humans);
        }
    }
    state.meet(shared);
    state.lapses(shared);
}

pub const DAY_TICKS: u32 = TICKS_PER_DAY;
