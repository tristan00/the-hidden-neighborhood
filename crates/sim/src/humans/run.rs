
use crate::core::ids::EntityId;
use crate::core::{Event, EventKind, DT, TICKS_PER_SECOND};
use crate::map::{MapData, Vec2};
use crate::motion::Mode;
use crate::world::{Body, Movers, Shared};

use super::Knack;
use super::plan::{ActKind, Chases, DriveEnd, PetKind, Reflexes, ThingKind};
use super::senses::{hearing, sighting, smelling, Motion, Seen, SIGHT_RATE, SMELL_RATE};
use super::defence::{Defence, Place};
use super::{dist, Alert, EatJob, HumansState, JobKind, Life, Mind, Posture, Presence, Tell};

pub const NOTICE: f32 = 0.35;
pub const SPOT: f32 = 1.0;
pub const CATCH_M: f32 = 0.75;
const CATCH_GAP_M: f32 = 0.2;
const ROAD_LOOK_M: f32 = 14.0;
const ROAD_STOP_M: f32 = 0.6;
const ROAD_WAIT_S: f32 = 6.0;
const ROAD_CREEP_MS: f32 = 0.4;
pub const REACH_Z_M: f32 = 1.4;
pub const EAT_NOISE_M: f32 = 1.0;
pub const NIBBLE_NOISE_M: f32 = 0.7;
pub const KNOCK_NOISE_M: f32 = 9.0;
pub const TIP_NOISE_M: f32 = 18.0;
pub const CHATTER_NOISE_M: f32 = 14.0;
pub const SHOUT_NOISE_M: f32 = 25.0;
pub const BARK_NOISE_M: f32 = 18.0;
pub const HISS_NOISE_M: f32 = 4.0;
pub const SEED_S: f32 = 0.6;
pub const REACH_M: f32 = 0.6;
pub const INVESTIGATE_NOISE_M: f32 = 6.0;
const WAYPOINT_M: f32 = 0.35;
const STUCK_S: f32 = 3.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Reaction {
    Routine,
    Look { at: Vec2, until: u64 },
    Investigate { at: Vec2, path: Vec<Vec2>, arrived: Option<u64> },
    Chase { target: EntityId, began: u64, origin: Vec2, last_seen: u64, last_pos: Vec2, path: Vec<Vec2>, replan: u64 },
    Shoo { at: Vec2, until: u64, target: EntityId },
    Return { path: Vec<Vec2> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChaseEnd {
    Caught,
    Lost,
    OutOfReach,
    TooFar,
    TooLong,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PeopleEvent {
    ActStarted { who: EntityId, act: usize, what: &'static str, why: String },
    Heard { who: EntityId, at: Vec2, radius_m: f32 },
    Smelled { who: EntityId, animal: EntityId },
    Noticed { who: EntityId, animal: EntityId },
    Spotted { who: EntityId, animal: EntityId },
    Investigating { who: EntityId, at: Vec2 },
    ChaseStarted { who: EntityId, animal: EntityId },
    ChaseEnded { who: EntityId, animal: EntityId, why: ChaseEnd },
    Caught { who: EntityId, animal: EntityId },
    Shooing { who: EntityId, animal: EntityId },
    Barked { who: EntityId },
    Hissed { who: EntityId },
    BackToRoutine { who: EntityId },
    AteSeed { animal: EntityId, thing: u32, left: u8 },
    JobDone { animal: EntityId, thing: u32, kind: JobKind, food: f32 },
    FoundMess { who: EntityId, thing: u32 },
    LightTripped { household: usize },
    TrapSprung { household: usize, animal: EntityId },
    Nibbled { animal: EntityId, thing: u32 },
    Emptied { animal: EntityId, thing: u32 },
    Knocked { animal: EntityId, thing: u32 },
    Refused { animal: EntityId, why: String },
    GarageOpened { door: u32 },
    GarageClosed { door: u32 },
    CarLeft { car: u32 },
    CarParked { car: u32 },
}

pub(crate) fn norm(v: Vec2) -> Vec2 {
    let l = v.x.hypot(v.y);
    if l < 1e-5 {
        Vec2::new(1.0, 0.0)
    } else {
        Vec2::new(v.x / l, v.y / l)
    }
}

fn rotate_deg(v: Vec2, deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn signed_deg(a: Vec2, b: Vec2) -> f32 {
    (a.x * b.y - a.y * b.x).atan2(a.x * b.x + a.y * b.y).to_degrees()
}

fn secs(s: f32) -> u64 {
    (s * TICKS_PER_SECOND as f32) as u64
}

fn walk_path(pos: Vec2, path: &mut Vec<Vec2>, step: f32) -> (Vec2, bool) {
    let mut p = pos;
    let mut left = step;
    while let Some(&q) = path.first() {
        let d = dist(p, q);
        if d <= left {
            p = q;
            left -= d;
            path.remove(0);
        } else {
            p = Vec2::new(p.x + (q.x - p.x) / d * left, p.y + (q.y - p.y) / d * left);
            return (p, false);
        }
    }
    (p, true)
}

pub(crate) fn presence_of(l: &Life) -> Presence {
    match l.posture {
        Posture::Away | Posture::InCar { .. } => Presence::Away,
        _ if l.inside.is_some() => Presence::Indoors,
        _ => Presence::Outside,
    }
}

#[derive(Clone, Copy, Debug)]
struct Animal {
    id: EntityId,
    pos: Vec2,
    z: f32,
    length_m: f32,
    height_m: f32,
    motion: Motion,
    player: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Person(usize),
    Pet(usize),
}

#[derive(Clone, Copy, Debug)]
struct Kind {
    id: EntityId,
    senses: super::plan::Senses,
    height_m: f32,
    walk: f32,
    pet: Option<PetKind>,
    smell_m: f32,
    rx: Reflexes,
}

fn kind_of(st: &HumansState, w: Who) -> Kind {
    match w {
        Who::Person(i) => {
            let r = &st.plan.residents[st.humans[i].resident as usize];
            Kind { id: st.humans[i].id, senses: r.senses, height_m: r.height_m, walk: r.walk_mps, pet: None, smell_m: 0.0, rx: r.reflexes }
        }
        Who::Pet(i) => {
            let p = &st.plan.pets[st.pets[i].pet as usize];
            Kind { id: st.pets[i].id, senses: p.senses, height_m: p.height_m, walk: p.walk_mps, pet: Some(p.kind), smell_m: p.smell_m, rx: p.reflexes }
        }
    }
}

fn life(st: &HumansState, w: Who) -> &Life {
    match w {
        Who::Person(i) => &st.humans[i].life,
        Who::Pet(i) => &st.pets[i].life,
    }
}

fn life_mut(st: &mut HumansState, w: Who) -> &mut Life {
    match w {
        Who::Person(i) => &mut st.humans[i].life,
        Who::Pet(i) => &mut st.pets[i].life,
    }
}

fn mind_mut(st: &mut HumansState, w: Who) -> &mut Mind {
    match w {
        Who::Person(i) => &mut st.humans[i].mind,
        Who::Pet(i) => &mut st.pets[i].mind,
    }
}

fn plan_acts(st: &HumansState, w: Who) -> &[super::plan::Act] {
    match w {
        Who::Person(i) => &st.plan.residents[st.humans[i].resident as usize].plan,
        Who::Pet(i) => &st.plan.pets[st.pets[i].pet as usize].plan,
    }
}

fn pos_of(shared: &Shared, id: EntityId) -> Vec2 {
    shared.bodies.get(&id).map_or(Vec2::new(0.0, 0.0), |b| b.pos)
}

pub(super) fn standing_height(map: &MapData, p: Vec2, inside: Option<u32>) -> f32 {
    inside.and_then(|bi| map.interiors.iter().find(|i| i.building == bi)).and_then(|i| i.levels.iter().filter(|l| l.kind == crate::map::LevelKind::Storey).map(|l| l.floor_z).min_by(f32::total_cmp)).unwrap_or_else(|| map.walking_height(p))
}

fn set_pos(shared: &mut Shared, id: EntityId, p: Vec2, facing: Vec2) {
    let z = standing_height(shared.movers.world.map(), p, None);
    let b = shared.bodies.entry(id).or_insert_with(|| Body::at(p, facing));
    b.pos = p;
    b.heading = facing;
    b.z = z;
}

fn horizon_s(st: &HumansState) -> f32 {
    (st.plan.daylight.len().max(1) as f32) * 86_400.0
}

fn now_in_lap(st: &HumansState, l: &Life) -> f32 {
    st.plan_s() - l.lap as f32 * horizon_s(st)
}

fn say(st: &mut HumansState, tick: u64, e: PeopleEvent) {
    st.events.push((tick, e));
}

impl HumansState {
    pub fn name_of(&self, id: EntityId) -> String {
        if let Some(h) = self.humans.iter().find(|h| h.id == id) {
            return self.plan.residents[h.resident as usize].name.clone();
        }
        if let Some(p) = self.pets.iter().find(|p| p.id == id) {
            let pp = &self.plan.pets[p.pet as usize];
            return format!("{} the {}", pp.name, pp.kind.name());
        }
        format!("#{}", id.0)
    }

    pub fn eat(&mut self, shared: &Shared, animal: EntityId, thing: u32) -> bool {
        self.start_job(shared, animal, thing, JobKind::Eat)
    }

    pub fn household_of_thing(&self, thing: u32) -> Option<usize> {
        let prop = self.plan.things.get(thing as usize)?.property? as usize;
        self.households.iter().position(|h| h.property == prop)
    }

    pub fn knows(&self, animal: EntityId, k: Knack) -> bool {
        self.knacks.get(&animal).is_some_and(|s| s.contains(&k))
    }

    pub fn start_job(&mut self, shared: &Shared, animal: EntityId, thing: u32, kind: JobKind) -> bool {
        let knows = |k: Knack| self.knows(animal, k);
        let tick = shared.tick;
        let Some(b) = shared.bodies.get(&animal).cloned() else { return false };
        let Some(t) = self.plan.things.get(thing as usize).cloned() else {
            say(self, tick, PeopleEvent::Refused { animal, why: format!("no thing {thing}") });
            return false;
        };
        let traits = shared.movers.drivers.get(&animal).map(|d| d.traits().clone());
        let can = |a: crate::species::Ability| traits.as_ref().is_some_and(|t| t.can(a));
        let hh = self.household_of_thing(thing);
        let has = |d: Defence| hh.is_some_and(|h| self.defences.has(h, d));
        let st = &self.things[thing as usize];
        let d = dist(b.pos, t.pos);
        let base = shared.movers.world.map().thing_base(&t);
        let why: Option<String> = if d > t.radius_m + REACH_M {
            Some(format!("{} is {:.1} m away", t.kind.name(), d))
        } else if b.z > base + t.height_m + 0.5 {
            Some(format!("{} is {:.1} m below you", t.kind.name(), b.z - base - t.height_m))
        } else {
            match (kind, t.kind) {
                (JobKind::Eat, ThingKind::Pot | ThingKind::RaisedBed) if st.seeds == 0 && st.plant <= 0.0 => Some(format!("nothing left to eat in the {}", t.kind.name())),
                (JobKind::Eat, ThingKind::Pot | ThingKind::RaisedBed) if t.kind == ThingKind::RaisedBed && has(Defence::FenceMesh) && !knows(Knack::DigUnder) => Some("mesh over the bed".into()),
                (JobKind::Eat, ThingKind::Pot | ThingKind::RaisedBed) => None,
                (JobKind::Eat, ThingKind::PetBowl) if st.food <= 0.0 => Some("the bowl is empty".into()),
                (JobKind::Eat, ThingKind::PetBowl) => None,
                (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost) if !can(crate::species::Ability::Dig) => Some("you are not a digger".into()),
                (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot) if has(Defence::FenceMesh) && !knows(Knack::DigUnder) => Some("mesh over the bed".into()),
                (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost) if st.food <= 0.0 => Some("already dug over".into()),
                (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost) => None,
                (JobKind::Lift, ThingKind::TrashCan) if !can(crate::species::Ability::OpenLids) && !knows(Knack::LiftLid) => Some("you cannot open lids".into()),
                (JobKind::Lift, ThingKind::TrashCan) if has(Defence::BinBrick) => Some("a brick holds the lid down".into()),
                (JobKind::Lift, ThingKind::TrashCan) if has(Defence::BinBungee) && !knows(Knack::UnhookStrap) => Some("a bungee cord holds the lid down".into()),
                (JobKind::Lift, ThingKind::TrashCan) if st.open => Some("it is open already".into()),
                (JobKind::Lift, ThingKind::TrashCan) => None,
                (JobKind::Rummage, ThingKind::TrashCan) if !st.open => Some("the bin is shut: lift the lid or tip it over".into()),
                (JobKind::Rummage, ThingKind::TrashCan | ThingKind::Compost | ThingKind::Dumpster) if st.food <= 0.0 => Some("nothing left in it".into()),
                (JobKind::Rummage, ThingKind::Dumpster) if b.z < base + 0.8 => Some("climb up into the dumpster first".into()),
                (JobKind::Rummage, ThingKind::TrashCan | ThingKind::Compost | ThingKind::Dumpster) => None,
                (JobKind::Rummage, ThingKind::Bbq) if st.food <= 0.0 => Some("the grill is clean".into()),
                (JobKind::Rummage, ThingKind::Bbq) => None,
                _ => Some(format!("you cannot {} the {}", kind.name(), t.kind.name())),
            }
        };
        if let Some(why) = why {
            say(self, tick, PeopleEvent::Refused { animal, why });
            return false;
        }
        self.eating.insert(animal, EatJob { thing, kind, at: b.pos, t: 0.0, noise_t: 0.0 });
        true
    }

    pub fn stop_eating(&mut self, animal: EntityId) {
        self.eating.remove(&animal);
    }

    pub fn knock(&mut self, shared: &Shared, animal: EntityId, thing: u32) -> bool {
        let tick = shared.tick;
        let Some(b) = shared.bodies.get(&animal).cloned() else { return false };
        let Some(t) = self.plan.things.get(thing as usize).cloned() else { return false };
        if !t.kind.knockable() || self.things[thing as usize].knocked || dist(b.pos, t.pos) > t.radius_m + REACH_M {
            say(self, tick, PeopleEvent::Refused { animal, why: format!("cannot knock the {} over from here", t.kind.name()) });
            return false;
        }
        if t.kind == ThingKind::TrashCan && self.household_of_thing(thing).is_some_and(|h| self.defences.has(h, Defence::BinBrick)) && !self.knows(animal, Knack::TipBin) {
            say(self, tick, PeopleEvent::Refused { animal, why: "a brick holds the bin down".into() });
            return false;
        }
        let species = shared.movers.drivers.get(&animal).and_then(|d| crate::species::Species::ALL.into_iter().find(|s| s.data_id() == d.me().who.species));
        let ts = &mut self.things[thing as usize];
        ts.knocked = true;
        if t.kind == ThingKind::TrashCan {
            ts.open = true;
            ts.mess = true;
            ts.mess_by = species.or(ts.mess_by);
        }
        let r = if t.kind == ThingKind::TrashCan { TIP_NOISE_M } else { KNOCK_NOISE_M };
        self.noises.push(super::Noise { pos: t.pos, radius: r, source: super::NoiseSource::Other, by: Some(animal) });
        say(self, tick, PeopleEvent::Knocked { animal, thing });
        true
    }
}

fn motion_of(shared: &Shared, id: EntityId) -> (Motion, f32) {
    match shared.movers.drivers.get(&id) {
        Some(d) => {
            let m = match d.body.mode {
                Mode::Climbing { .. } => Motion::Climb,
                Mode::Airborne { .. } => Motion::Air,
                _ if d.speed < 0.05 => Motion::Still,
                _ => match d.gait {
                    crate::Gait::Sneak => Motion::Sneak,
                    crate::Gait::Run => Motion::Run,
                    _ => Motion::Walk,
                },
            };
            (m, d.traits().length_m())
        }
        None => (Motion::Air, 0.3),
    }
}

fn animals(st: &HumansState, shared: &Shared) -> Vec<Animal> {
    let people: std::collections::BTreeSet<EntityId> = st.humans.iter().map(|h| h.id).chain(st.pets.iter().map(|p| p.id)).collect();
    shared
        .bodies
        .iter()
        .filter(|(id, _)| !people.contains(id) && !shared.movers.is_parked(**id))
        .map(|(id, b)| {
            let (mut motion, length_m) = motion_of(shared, *id);
            if st.eating.contains_key(id) && matches!(motion, Motion::Still | Motion::Sneak) {
                motion = Motion::Eating;
            }
            if *id == shared.player && st.knows(*id, Knack::FreezeStill) && motion == Motion::Still {
                motion = Motion::Frozen;
            }
            Animal { id: *id, pos: b.pos, z: (b.z - st.plan.grid.height_at(b.pos)).max(0.0), length_m, height_m: length_m * 0.6, motion, player: *id == shared.player }
        })
        .collect()
}

pub fn step_humans(st: &mut HumansState, shared: &mut Shared, map: &MapData) {
    st.plan_tick += 1;
    let tick = shared.tick;
    let clock_s = shared.clock.seconds_of_day();
    let animals = animals(st, shared);
    let mut noises = std::mem::take(&mut st.noises);
    for a in &animals {
        let r = a.motion.noise_m() * super::senses::surface_noise(map, a.pos);
        if r > 0.0 {
            noises.push(super::Noise { pos: a.pos, radius: r, source: if a.player { super::NoiseSource::Player } else { super::NoiseSource::Crew }, by: Some(a.id) });
        }
    }
    let mut trapped = Vec::new();
    step_eating(st, shared, &mut noises, &mut trapped);
    for by in trapped {
        shared.journal.push(Event { tick, kind: EventKind::PlayerCaught { by } });
    }
    step_doors(st, tick);
    step_lights(st, shared, &animals, clock_s);
    let dark = super::senses::light_at(st.plan.daylight_on(0), clock_s, &[], Vec2::new(0.0, 0.0)) < 0.5;
    let mut lit = vec![false; st.households.len()];
    if dark {
        for (i, h) in st.humans.iter().enumerate() {
            let awake = plan_acts(st, Who::Person(i)).get(h.life.act).is_some_and(|a| !a.asleep);
            if h.presence == Presence::Indoors && awake {
                if let Some(l) = lit.get_mut(h.household) {
                    *l = true;
                }
            }
        }
    }
    for (hh, on) in st.households.iter_mut().zip(lit) {
        hh.lights_on = on;
    }
    let order: Vec<Who> = (0..st.humans.len()).map(Who::Person).chain((0..st.pets.len()).map(Who::Pet)).collect();
    for w in order {
        {
            let l = life_mut(st, w);
            l.shouting = false;
        }
        perceive(st, shared, map, w, &animals, &noises, clock_s);
        react(st, shared, map, w, &animals);
        if let Who::Person(i) = w {
            if st.humans[i].presence == Presence::Outside && tick % 10 == (i as u64 % 10) {
                find_mess(st, shared, map, i);
            }
        }
        let k = kind_of(st, w);
        let l = life(st, w);
        if l.shouting {
            let at = pos_of(shared, k.id);
            let (r, src) = match k.pet {
                Some(PetKind::Dog) => (BARK_NOISE_M, super::NoiseSource::Pet),
                Some(PetKind::Cat) => (HISS_NOISE_M, super::NoiseSource::Pet),
                None => (SHOUT_NOISE_M, super::NoiseSource::Human),
            };
            st.noises.push(super::Noise { pos: at, radius: r, source: src, by: None });
        }
        let (alert, tell) = {
            let l = life(st, w);
            let aware = match w {
                Who::Person(i) => st.humans[i].mind.awareness.values().any(|a| *a >= NOTICE),
                Who::Pet(i) => st.pets[i].mind.awareness.values().any(|a| *a >= NOTICE),
            };
            let alert = match &l.reaction {
                Reaction::Chase { .. } | Reaction::Shoo { .. } => Alert::Chasing,
                Reaction::Investigate { .. } => Alert::Searching,
                Reaction::Look { .. } => Alert::Curious,
                _ if aware => Alert::Curious,
                _ => Alert::Unaware,
            };
            let tell = match (k.pet, alert) {
                (_, Alert::Unaware) => Tell::None,
                (None, Alert::Curious) => Tell::Startled,
                (None, Alert::Searching) => Tell::Looking,
                (None, Alert::Chasing) => Tell::Shouting,
                (Some(_), Alert::Curious) => Tell::EarsUp,
                (Some(_), Alert::Searching) => Tell::Sniffing,
                (Some(PetKind::Dog), Alert::Chasing) => Tell::Barking,
                (Some(PetKind::Cat), Alert::Chasing) => Tell::Hissing,
            };
            (alert, tell)
        };
        let prev = match w {
            Who::Person(i) => st.humans[i].mind.alert,
            Who::Pet(i) => st.pets[i].mind.alert,
        };
        if prev != alert {
            shared.journal.push(Event { tick, kind: EventKind::AlertChanged { who: k.id, to: alert } });
        }
        mind_mut(st, w).alert = alert;
        life_mut(st, w).tell = tell;
        let p = presence_of(life(st, w));
        match w {
            Who::Person(i) => st.humans[i].presence = p,
            Who::Pet(i) => st.pets[i].presence = p,
        }
    }
}

pub const TRAP_S: f32 = 2.0;

fn step_eating(st: &mut HumansState, shared: &Shared, noises: &mut Vec<super::Noise>, trapped: &mut Vec<EntityId>) {
    let tick = shared.tick;
    let jobs: Vec<(EntityId, EatJob)> = st.eating.iter().map(|(k, v)| (*k, *v)).collect();
    for (id, mut job) in jobs {
        let Some(b) = shared.bodies.get(&id) else {
            st.eating.remove(&id);
            continue;
        };
        let ti = job.thing as usize;
        let pos = st.plan.things[ti].pos;
        if dist(b.pos, pos) > st.plan.things[ti].radius_m + 1.0 {
            st.eating.remove(&id);
            continue;
        }
        job.t += DT;
        job.noise_t += DT;
        if let Some(hh) = st.household_of_thing(job.thing) {
            if st.defences.has(hh, Defence::Trap) && job.t >= TRAP_S {
                st.eating.remove(&id);
                say(st, tick, PeopleEvent::TrapSprung { household: hh, animal: id });
                if id == shared.player {
                    let by = st.humans.iter().find(|p| p.household == hh).map_or(id, |p| p.id);
                    trapped.push(by);
                }
                continue;
            }
        }
        let bowl = st.plan.things[ti].kind == ThingKind::PetBowl;
        if job.kind != JobKind::Eat || bowl {
            let (secs, radius, every, food) = if bowl { (4.0, 1.5, 1.0, 0.25) } else { job.kind.profile() };
            let quiet = if job.kind == JobKind::Rummage && st.things[ti].open && !st.things[ti].knocked { 0.4 } else { 1.0 };
            if job.noise_t >= every {
                job.noise_t = 0.0;
                noises.push(super::Noise { pos, radius: radius * quiet, source: super::NoiseSource::Other, by: Some(id) });
            }
            if job.t >= secs {
                st.eating.remove(&id);
                let species = shared.movers.drivers.get(&id).and_then(|d| crate::species::Species::ALL.into_iter().find(|s| s.data_id() == d.me().who.species));
                let ts = &mut st.things[ti];
                let got = match job.kind {
                    JobKind::Lift => {
                        ts.open = true;
                        0.0
                    }
                    _ => {
                        let g = food.min(ts.food);
                        ts.food = (ts.food - food).max(0.0);
                        let tidy = job.kind == JobKind::Rummage && ts.open && !ts.knocked && st.plan.things[ti].kind == ThingKind::TrashCan;
                        if tidy {
                            say(st, tick, PeopleEvent::JobDone { animal: id, thing: job.thing, kind: job.kind, food: g });
                            continue;
                        }
                        ts.mess = true;
                        ts.mess_by = species.or(ts.mess_by);
                        ts.found = false;
                        if job.kind == JobKind::Dig {
                            ts.plant = 0.0;
                            ts.seeds = 0;
                        }
                        g
                    }
                };
                say(st, tick, PeopleEvent::JobDone { animal: id, thing: job.thing, kind: job.kind, food: got });
            } else {
                st.eating.insert(id, job);
            }
            continue;
        }
        if job.noise_t >= 0.5 {
            job.noise_t = 0.0;
            let r = if st.things[ti].seeds > 0 { EAT_NOISE_M } else { NIBBLE_NOISE_M };
            noises.push(super::Noise { pos, radius: r, source: super::NoiseSource::Other, by: Some(id) });
        }
        let mut done = false;
        if st.things[ti].seeds > 0 {
            if job.t >= SEED_S {
                job.t = 0.0;
                st.things[ti].seeds -= 1;
                let left = st.things[ti].seeds;
                say(st, tick, PeopleEvent::AteSeed { animal: id, thing: job.thing, left });
                if left == 0 {
                    say(st, tick, PeopleEvent::Emptied { animal: id, thing: job.thing });
                    done = true;
                }
            }
        } else if st.things[ti].plant > 0.0 {
            let before = st.things[ti].plant;
            st.things[ti].plant = (before - DT / 4.0).max(0.0);
            if (before * 4.0).ceil() != (st.things[ti].plant * 4.0).ceil() {
                say(st, tick, PeopleEvent::Nibbled { animal: id, thing: job.thing });
            }
            done = st.things[ti].plant <= 0.0;
        } else {
            done = true;
        }
        if done {
            st.eating.remove(&id);
        } else {
            st.eating.insert(id, job);
        }
    }
}

fn step_lights(st: &mut HumansState, shared: &Shared, animals: &[Animal], clock_s: u32) {
    let tick = shared.tick;
    st.lit.retain(|(_, until)| *until > tick);
    let day = st.plan.daylight_on(0);
    if super::senses::light_at(day, clock_s, &[], Vec2::new(0.0, 0.0)) >= 0.5 {
        return;
    }
    for hi in 0..st.households.len() {
        if !st.defences.has(hi, Defence::MotionLight) {
            continue;
        }
        let at = st.households[hi].center;
        let moving = animals.iter().any(|a| !matches!(a.motion, Motion::Still | Motion::Eating) && dist(a.pos, at) <= super::senses::MOTION_LIGHT_M);
        if moving {
            let until = tick + secs(super::senses::MOTION_LIGHT_S);
            match st.lit.iter_mut().find(|(p, _)| dist(*p, at) < 0.1) {
                Some(l) => l.1 = until,
                None => {
                    st.lit.push((at, until));
                    say(st, tick, PeopleEvent::LightTripped { household: hi });
                }
            }
        }
    }
}

fn find_mess(st: &mut HumansState, shared: &mut Shared, map: &MapData, i: usize) {
    let tick = shared.tick;
    let p = &st.humans[i];
    let hh = p.household;
    let me = pos_of(shared, p.id);
    let eye_z = st.plan.residents[p.resident as usize].height_m * 0.93;
    let prop = st.households.get(hh).map(|h| h.property);
    let found: Vec<u32> = st
        .plan
        .things
        .iter()
        .enumerate()
        .filter(|(ti, t)| t.property.map(|x| x as usize) == prop && st.things[*ti].mess && !st.things[*ti].found)
        .filter(|(_, t)| dist(t.pos, me) <= 20.0 && st.plan.grid.sight_clear(me, eye_z, t.pos, t.height_m.max(0.3), 0.4))
        .map(|(ti, _)| ti as u32)
        .collect();
    let _ = map;
    for ti in found {
        let t = &st.plan.things[ti as usize];
        let place = if matches!(t.kind, ThingKind::TrashCan | ThingKind::Dumpster) { Place::Bin } else { Place::Garden };
        let species = st.things[ti as usize].mess_by.unwrap_or(crate::species::Species::Raccoon);
        st.things[ti as usize].found = true;
        tidy_bin(st, ti);
        let who = st.humans[i].id;
        say(st, tick, PeopleEvent::FoundMess { who, thing: ti });
        let _ = st.report_incident(&mut shared.journal, tick, hh, place, species);
        let vs = kind_of(st, Who::Person(i)).rx.vigilant_s;
        st.humans[i].life.vigilant_until = tick + secs(vs);
        st.vigilance = (st.vigilance + 0.02).min(1.0);
    }
}

fn step_doors(st: &mut HumansState, tick: u64) {
    for i in 0..st.doors.len() {
        let (open, target) = st.doors[i];
        let rate = DT / st.plan.garage_doors[i].open_s.max(0.5);
        let next = if target > open { (open + rate).min(target) } else { (open - rate).max(target) };
        if next != open {
            st.doors[i].0 = next;
            if next >= 1.0 && open < 1.0 {
                say(st, tick, PeopleEvent::GarageOpened { door: i as u32 });
            } else if next <= 0.0 && open > 0.0 {
                say(st, tick, PeopleEvent::GarageClosed { door: i as u32 });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn perceive(st: &mut HumansState, shared: &mut Shared, map: &MapData, w: Who, animals: &[Animal], noises: &[super::Noise], clock_s: u32) {
    let tick = shared.tick;
    let k = kind_of(st, w);
    let (posture, inside) = {
        let l = life(st, w);
        (l.posture, l.inside)
    };
    if matches!(posture, Posture::Away | Posture::InCar { .. }) {
        mind_mut(st, w).awareness.clear();
        return;
    }
    let asleep = plan_acts(st, w).get(life(st, w).act).is_some_and(|a| a.asleep);
    let indoors = inside.is_some();
    let me = pos_of(shared, k.id);
    let (eye_z, look) = {
        let l = life(st, w);
        let z = match l.posture {
            Posture::Sitting { .. } => k.height_m * 0.68,
            _ => k.height_m * if k.pet.is_some() { 0.9 } else { 0.93 },
        };
        (z, rotate_deg(l.facing, l.head_deg))
    };
    let vig = if tick < life(st, w).vigilant_until { k.rx.vigilant_gain } else { 1.0 };
    let gain = vig * k.rx.alert_gain * (1.0 + st.vigilance);
    let mut strongest: Option<(f32, EntityId, Vec2)> = None;
    for a in animals {
        let seen = Seen { pos: a.pos, mid_z: a.z + a.height_m * 0.5, top_z: a.z + a.height_m, length_m: a.length_m, motion: a.motion };
        let s = if indoors || asleep { 0.0 } else { sighting(&st.plan.grid, &k.senses, me, eye_z, look, &seen, st.light(map, clock_s, a.pos)).strength };
        let smell = if k.smell_m > 0.0 && !asleep { smelling(k.smell_m, indoors, me, a.pos) } else { 0.0 };
        let m = mind_mut(st, w);
        let aw = m.awareness.entry(a.id).or_insert(0.0);
        if s > 0.0 || smell > 0.0 {
            *aw = (*aw + (SIGHT_RATE * s + SMELL_RATE * smell) * gain * DT).min(1.5);
            m.unseen_s.insert(a.id, 0.0);
            if s > 0.0 && strongest.map_or(true, |(b, _, _)| s > b) {
                strongest = Some((s, a.id, a.pos));
            }
        } else {
            let u = m.unseen_s.entry(a.id).or_insert(0.0);
            *u += DT;
            if *u > 1.0 {
                *aw = (*aw - 0.25 * DT).max(0.0);
            }
        }
        if smell > 0.2 && s <= 0.0 && tick % secs(5.0) == 0 {
            say(st, tick, PeopleEvent::Smelled { who: k.id, animal: a.id });
        }
    }
    let mut loudest: Option<(f32, Vec2, f32)> = None;
    for n in noises {
        let h = hearing(&k.senses, indoors, me, n.pos, n.radius) * if asleep { 0.3 } else { 1.0 };
        if h <= 0.0 {
            continue;
        }
        if let Some(by) = n.by {
            let cap = NOTICE + 0.05;
            let m = mind_mut(st, w);
            let aw = m.awareness.entry(by).or_insert(0.0);
            if *aw < cap {
                *aw = (*aw + h * 0.8 * DT * if n.radius >= INVESTIGATE_NOISE_M { 8.0 } else { 1.0 }).min(cap);
            }
        }
        if loudest.map_or(true, |(b, ..)| h > b) {
            loudest = Some((h, n.pos, n.radius));
        }
    }
    if let Some((_, at, radius)) = loudest {
        if tick >= life(st, w).heard_at + secs(2.0) {
            life_mut(st, w).heard_at = tick;
            say(st, tick, PeopleEvent::Heard { who: k.id, at, radius_m: radius });
        }
        let idle = matches!(life(st, w).reaction, Reaction::Routine | Reaction::Look { .. });
        if indoors && !asleep && idle && radius >= INVESTIGATE_NOISE_M && k.rx.investigates_from_indoors {
            if let Who::Person(i) = w {
                let hh = st.humans[i].household;
                let prop = st.households.get(hh).and_then(|h| st.plan.properties.get(h.property)).cloned();
                if let Some(prop) = prop {
                    let door = [Some(prop.front_door), prop.back_door].into_iter().flatten().min_by(|a, b| dist(*a, at).total_cmp(&dist(*b, at))).unwrap_or(prop.front_door);
                    if dist(door, at) <= k.rx.investigate_m {
                        let id = k.id;
                        if let Ok(p) = shared.movers.place(id, door) {
                            set_pos(shared, id, p, norm(Vec2::new(at.x - p.x, at.y - p.y)));
                            life_mut(st, w).inside = None;
                            let path = st.plan.grid.find_path(p, at, 12.0, 8000).unwrap_or_else(|| vec![at]);
                            begin_reaction(st, shared, w, Reaction::Investigate { at, path, arrived: None });
                            life_mut(st, w).anchor = me;
                            say(st, tick, PeopleEvent::Investigating { who: id, at });
                        }
                    }
                }
            }
        }
        if !indoors && !asleep && idle {
            if radius >= INVESTIGATE_NOISE_M && k.rx.investigates && dist(me, at) <= k.rx.investigate_m {
                let path = st.plan.grid.find_path(me, at, 12.0, 8000).unwrap_or_default();
                if !path.is_empty() {
                    begin_reaction(st, shared, w, Reaction::Investigate { at, path, arrived: None });
                    say(st, tick, PeopleEvent::Investigating { who: k.id, at });
                }
            } else {
                begin_reaction(st, shared, w, Reaction::Look { at, until: tick + secs(k.rx.look_s) });
            }
        }
    }
    if indoors || asleep {
        return;
    }
    for a in animals {
        let done_until = match w {
            Who::Person(i) => st.humans[i].mind.done_with.get(&a.id).copied().unwrap_or(0),
            Who::Pet(i) => st.pets[i].mind.done_with.get(&a.id).copied().unwrap_or(0),
        };
        if tick < done_until {
            let m = mind_mut(st, w);
            let aw = m.awareness.entry(a.id).or_insert(0.0);
            *aw = aw.min(NOTICE * 0.9);
            continue;
        }
        let aw = match w {
            Who::Person(i) => st.humans[i].mind.awareness_of(a.id),
            Who::Pet(i) => st.pets[i].mind.awareness_of(a.id),
        };
        let busy = matches!(life(st, w).reaction, Reaction::Chase { .. } | Reaction::Shoo { .. });
        if aw >= SPOT && !busy {
            say(st, tick, PeopleEvent::Spotted { who: k.id, animal: a.id });
            if let Who::Person(i) = w {
                let hh = st.humans[i].household;
                let in_lot = st.households.get(hh).map(|h| h.property).and_then(|pi| st.plan.properties.get(pi)).is_some_and(|pr| crate::map::point_in_polygon(a.pos, &pr.outline));
                if in_lot {
                    let species = shared.movers.drivers.get(&a.id).and_then(|d| crate::species::Species::ALL.into_iter().find(|s| s.data_id() == d.me().who.species)).unwrap_or(crate::species::Species::Raccoon);
                    let _ = st.report_incident(&mut shared.journal, tick, hh, Place::Garden, species);
                }
            }
            let gives_chase = match k.rx.chases {
                Chases::Never => false,
                Chases::Always => true,
                Chases::UpTo { length_m } => a.length_m <= length_m,
            };
            if gives_chase && a.z <= k.rx.reach_z_m && dist(a.pos, me) <= k.rx.chase_max_m {
                begin_reaction(st, shared, w, Reaction::Chase { target: a.id, began: tick, origin: me, last_seen: tick, last_pos: a.pos, path: Vec::new(), replan: tick });
                say(st, tick, PeopleEvent::ChaseStarted { who: k.id, animal: a.id });
            } else {
                begin_reaction(st, shared, w, Reaction::Shoo { at: a.pos, until: tick + secs(k.rx.shoo_s), target: a.id });
                say(st, tick, PeopleEvent::Shooing { who: k.id, animal: a.id });
            }
            return;
        }
        if aw >= NOTICE && matches!(life(st, w).reaction, Reaction::Routine) {
            say(st, tick, PeopleEvent::Noticed { who: k.id, animal: a.id });
            begin_reaction(st, shared, w, Reaction::Look { at: a.pos, until: tick + secs(k.rx.look_s) });
        }
    }
    if let Some((_, _, at)) = strongest {
        if let Reaction::Look { at: ref mut a, .. } = life_mut(st, w).reaction {
            *a = at;
        }
    }
}

fn begin_reaction(st: &mut HumansState, shared: &mut Shared, w: Who, re: Reaction) {
    let k = kind_of(st, w);
    let id = k.id;
    let here = pos_of(shared, id);
    let l = life_mut(st, w);
    if matches!(l.reaction, Reaction::Routine) {
        l.anchor = here;
    }
    let needs_feet = matches!(re, Reaction::Chase { .. } | Reaction::Investigate { .. } | Reaction::Shoo { .. });
    if needs_feet {
        if let Posture::Sitting { .. } = l.posture {
            l.posture = Posture::Standing;
            l.rise_left = k.rx.rise_s;
        }
    }
    l.reaction = re;
    l.stuck_s = 0.0;
    l.last_d = f32::MAX;
}

fn look_toward(st: &mut HumansState, shared: &Shared, w: Who, at: Vec2) {
    let k = kind_of(st, w);
    let me = pos_of(shared, k.id);
    let l = life_mut(st, w);
    let dir = norm(Vec2::new(at.x - me.x, at.y - me.y));
    let sitting = matches!(l.posture, Posture::Sitting { .. });
    if !sitting {
        let b = signed_deg(l.facing, dir).clamp(-200.0 * DT, 200.0 * DT);
        l.facing = rotate_deg(l.facing, b);
    }
    let want = signed_deg(l.facing, dir);
    let limit = if sitting { k.senses.head_turn_deg + 35.0 } else { k.senses.head_turn_deg };
    let rate = 160.0 * DT;
    l.head_deg += (want.clamp(-limit, limit) - l.head_deg).clamp(-rate, rate);
}

fn follow(st: &mut HumansState, shared: &mut Shared, w: Who, path: &mut Vec<Vec2>, run: bool) -> bool {
    let id = kind_of(st, w).id;
    let person = matches!(w, Who::Person(_));
    if shared.movers.is_parked(id) {
        let here = pos_of(shared, id);
        if let Ok(p) = shared.movers.place(id, here) {
            set_pos(shared, id, p, life(st, w).facing);
        }
    }
    let here = pos_of(shared, id);
    while path.first().is_some_and(|q| dist(here, *q) <= WAYPOINT_M && (!person || st.plan.grid.height_clear(here, *q))) {
        path.remove(0);
        let l = life_mut(st, w);
        l.stuck_s = 0.0;
        l.last_d = f32::MAX;
    }
    let Some(&goal) = path.first() else {
        let l = life_mut(st, w);
        l.speed = 0.0;
        return true;
    };
    if life(st, w).stuck_s >= STUCK_S {
        let l = life_mut(st, w);
        l.route_goal = None;
        l.stuck_s = 0.0;
        l.last_d = f32::MAX;
        st.route_replans += 1;
    }
    let to = if person {
        if life(st, w).route_goal.is_none_or(|p| dist(p, goal) > 0.01) {
            let route = st.plan.grid.find_path(here, goal, 30.0, 60_000).unwrap_or_default();
            let l = life_mut(st, w);
            l.route_goal = Some(goal);
            l.route = route;
        }
        let l = life_mut(st, w);
        while l.route.first().is_some_and(|p| dist(here, *p) <= WAYPOINT_M) { l.route.remove(0); }
        let Some(&to) = l.route.first() else {
            l.speed = 0.0;
            l.stuck_s += DT;
            shared.movers.steer(id, Default::default());
            return false;
        };
        to
    } else { goal };
    let d = dist(here, to);
    let input = shared.movers.drivers.get(&id).map(|dr| Movers::toward(dr, to, run, false)).unwrap_or_default();
    shared.movers.steer(id, input);
    let speed = shared.movers.drivers.get(&id).map_or(0.0, |dr| dr.speed);
    let l = life_mut(st, w);
    l.speed = speed;
    if d > 1e-3 {
        l.facing = norm(Vec2::new(to.x - here.x, to.y - here.y));
    }
    if d >= l.last_d - 0.005 {
        l.stuck_s += DT;
    } else {
        l.stuck_s = 0.0;
    }
    l.last_d = l.last_d.min(d);
    path.is_empty()
}

fn glide(st: &mut HumansState, shared: &mut Shared, w: Who, path: &mut Vec<Vec2>, speed: f32) -> bool {
    let id = kind_of(st, w).id;
    shared.movers.park(id);
    let from = pos_of(shared, id);
    let (p, done) = walk_path(from, path, speed * DT);
    let l = life_mut(st, w);
    l.speed = dist(from, p) / DT;
    if dist(from, p) > 1e-4 {
        l.facing = norm(Vec2::new(p.x - from.x, p.y - from.y));
    }
    let f = l.facing;
    set_pos(shared, id, p, f);
    let z = standing_height(shared.movers.world.map(), p, life(st, w).inside);
    if let Some(body) = shared.bodies.get_mut(&id) { body.z = z; }
    done
}

fn react(st: &mut HumansState, shared: &mut Shared, map: &MapData, w: Who, animals: &[Animal]) {
    let tick = shared.tick;
    let k = kind_of(st, w);
    if life(st, w).rise_left > 0.0 {
        let focus = reaction_focus(life(st, w));
        let l = life_mut(st, w);
        l.rise_left -= DT;
        l.speed = 0.0;
        if let Some(at) = focus {
            look_toward(st, shared, w, at);
        }
        return;
    }
    let reaction = life(st, w).reaction.clone();
    match reaction {
        Reaction::Routine => routine(st, shared, map, w),
        Reaction::Look { at, until } => {
            look_toward(st, shared, w, at);
            life_mut(st, w).speed = 0.0;
            if tick >= until {
                life_mut(st, w).reaction = Reaction::Routine;
            }
        }
        Reaction::Investigate { at, mut path, arrived } => match arrived {
            None => {
                let done = follow(st, shared, w, &mut path, false);
                let l = life_mut(st, w);
                l.head_deg *= 0.9;
                l.reaction = Reaction::Investigate { at, path, arrived: done.then_some(tick) };
            }
            Some(t0) => {
                let l = life_mut(st, w);
                l.speed = 0.0;
                let s = (tick - t0) as f32 * DT;
                l.head_deg = (s * 1.6).sin() * 60.0;
                if s >= k.rx.investigate_s {
                    go_back(st, shared, w);
                }
            }
        },
        Reaction::Chase { target, began, origin, mut last_seen, mut last_pos, mut path, mut replan } => {
            let tgt = animals.iter().find(|a| a.id == target).copied();
            let me = pos_of(shared, k.id);
            if let Some(a) = tgt {
                let dir = norm(Vec2::new(a.pos.x - me.x, a.pos.y - me.y));
                let seen = Seen { pos: a.pos, mid_z: a.z + a.height_m * 0.5, top_z: a.z + a.height_m, length_m: a.length_m, motion: a.motion };
                let light = st.light(map, shared.clock.seconds_of_day(), a.pos);
                let sees = sighting(&st.plan.grid, &k.senses, me, k.height_m * 0.9, dir, &seen, light).strength > 0.0;
                let smells = k.smell_m > 0.0 && dist(me, a.pos) <= k.smell_m * 0.6;
                if sees || smells {
                    last_seen = tick;
                    last_pos = a.pos;
                }
            }
            let reach = k.rx.reach_z_m;
            let near = |a: &Animal| dist(a.pos, me) <= CATCH_M || shared.movers.gap(k.id, a.id).is_some_and(|g| g <= CATCH_GAP_M);
            let caught = tgt.is_some_and(|a| near(&a) && a.z <= reach.min(1.0));
            let lost = (tick - last_seen) as f32 * DT > k.rx.chase_lost_s;
            let too_long = (tick - began) as f32 * DT > k.rx.chase_max_s;
            let too_far = dist(me, origin) > k.rx.chase_max_m;
            let out_of_reach = tgt.is_some_and(|a| a.z > reach && dist(a.pos, me) < 2.5);
            let end = if caught {
                Some(ChaseEnd::Caught)
            } else if out_of_reach {
                Some(ChaseEnd::OutOfReach)
            } else if lost {
                Some(ChaseEnd::Lost)
            } else if too_far {
                Some(ChaseEnd::TooFar)
            } else if too_long {
                Some(ChaseEnd::TooLong)
            } else {
                None
            };
            if let Some(why) = end {
                if why == ChaseEnd::Caught {
                    say(st, tick, PeopleEvent::Caught { who: k.id, animal: target });
                    if tgt.is_some_and(|a| a.player) {
                        shared.journal.push(Event { tick, kind: EventKind::PlayerCaught { by: k.id } });
                    }
                    mind_mut(st, w).done_with.insert(target, tick + secs(k.rx.caught_calm_s));
                }
                say(st, tick, PeopleEvent::ChaseEnded { who: k.id, animal: target, why });
                mind_mut(st, w).awareness.insert(target, 0.5);
                let l = life_mut(st, w);
                l.vigilant_until = tick + secs(k.rx.vigilant_s);
                l.reaction = Reaction::Shoo { at: last_pos, until: tick + secs(k.rx.shoo_s), target };
                l.speed = 0.0;
                say(st, tick, PeopleEvent::Shooing { who: k.id, animal: target });
                return;
            }
            if tick >= replan || path.is_empty() {
                path = if k.pet == Some(PetKind::Cat) {
                    vec![last_pos]
                } else {
                    st.plan.grid.find_path(me, last_pos, 10.0, 6000).unwrap_or_default()
                };
                replan = tick + 8;
            }
            if path.is_empty() {
                life_mut(st, w).reaction = Reaction::Shoo { at: last_pos, until: tick + secs(k.rx.shoo_s), target };
                return;
            }
            follow(st, shared, w, &mut path, true);
            let l = life_mut(st, w);
            l.head_deg = 0.0;
            l.reaction = Reaction::Chase { target, began, origin, last_seen, last_pos, path, replan };
        }
        Reaction::Shoo { at, until, target } => {
            look_toward(st, shared, w, at);
            let l = life_mut(st, w);
            l.speed = 0.0;
            l.shouting = (tick % 20) == 0;
            if l.shouting {
                let e = match k.pet {
                    Some(PetKind::Dog) => Some(PeopleEvent::Barked { who: k.id }),
                    Some(PetKind::Cat) => Some(PeopleEvent::Hissed { who: k.id }),
                    None => None,
                };
                if let Some(e) = e {
                    say(st, tick, e);
                }
            }
            if tick >= until {
                let calm = tick + secs(k.rx.shooed_calm_s);
                let m = mind_mut(st, w);
                let d = m.done_with.entry(target).or_insert(0);
                *d = (*d).max(calm);
                go_back(st, shared, w);
            }
        }
        Reaction::Return { mut path } => {
            let done = follow(st, shared, w, &mut path, false);
            let l = life_mut(st, w);
            l.head_deg *= 0.85;
            if done {
                l.reaction = Reaction::Routine;
                l.speed = 0.0;
                say(st, tick, PeopleEvent::BackToRoutine { who: k.id });
            } else {
                l.reaction = Reaction::Return { path };
            }
        }
    }
}

fn reaction_focus(l: &Life) -> Option<Vec2> {
    match &l.reaction {
        Reaction::Look { at, .. } | Reaction::Shoo { at, .. } | Reaction::Investigate { at, .. } => Some(*at),
        Reaction::Chase { last_pos, .. } => Some(*last_pos),
        _ => None,
    }
}

fn go_back(st: &mut HumansState, shared: &mut Shared, w: Who) {
    let tick = shared.tick;
    let id = kind_of(st, w).id;
    let here = pos_of(shared, id);
    let anchor = life(st, w).anchor;
    let mut path = if dist(here, anchor) < 0.3 { Vec::new() } else { st.plan.grid.find_path(here, anchor, 15.0, 12000).unwrap_or_default() };
    if let Some(last) = path.last_mut() {
        *last = anchor;
    }
    let l = life_mut(st, w);
    l.stuck_s = 0.0;
    l.last_d = f32::MAX;
    if path.is_empty() {
        l.reaction = Reaction::Routine;
        say(st, tick, PeopleEvent::BackToRoutine { who: id });
    } else {
        l.reaction = Reaction::Return { path };
    }
}

fn routine(st: &mut HumansState, shared: &mut Shared, map: &MapData, w: Who) {
    let tick = shared.tick;
    let k = kind_of(st, w);
    let horizon = horizon_s(st);
    {
        let n = plan_acts(st, w).len();
        let lap_end = (life(st, w).lap + 1) as f32 * horizon;
        if life(st, w).act >= n && st.plan_s() >= lap_end {
            let l = life_mut(st, w);
            l.lap += 1;
            l.act = 0;
            l.act_began = None;
        }
    }
    let now = now_in_lap(st, life(st, w));
    let acts = plan_acts(st, w);
    let n = acts.len();
    let a = life(st, w).act;
    if a >= n {
        life_mut(st, w).speed = 0.0;
        return;
    }
    let next_due = acts.get(a + 1).map(|x| x.at_s as f32 <= now).unwrap_or(false);
    if life(st, w).act_began.is_none() {
        let act = &acts[a];
        if (act.at_s as f32) > now {
            let l = life_mut(st, w);
            l.speed = 0.0;
            l.head_deg *= 0.9;
            return;
        }
        let (what, why) = (act.kind.label(), act.why.clone());
        let same_seat = matches!(act.kind, ActKind::Sit { seat: s, .. } if matches!(life(st, w).posture, Posture::Sitting { seat } if seat == s));
        let l = life_mut(st, w);
        l.act_began = Some(tick);
        l.seg = 0;
        l.act_t = 0.0;
        l.stuck_s = 0.0;
        l.last_d = f32::MAX;
        if let Posture::Sitting { .. } = l.posture {
            if !same_seat {
                l.posture = Posture::Standing;
                l.rise_left = k.rx.rise_s;
            }
        }
        say(st, tick, PeopleEvent::ActStarted { who: k.id, act: a, what, why });
        if life(st, w).rise_left > 0.0 {
            return;
        }
    }
    let kind = plan_acts(st, w)[a].kind.clone();
    let mut done = false;
    match kind {
        ActKind::Walk { path, inside } => {
            let seg = life(st, w).seg.min(path.len());
            let mut rest: Vec<Vec2> = path[seg..].to_vec();
            let before = rest.len();
            {
                let l = life_mut(st, w);
                l.posture = Posture::Standing;
            }
            let fin = if inside.is_some() {
                life_mut(st, w).inside = inside;
                glide(st, shared, w, &mut rest, k.walk)
            } else {
                if life(st, w).inside.is_some() {
                    life_mut(st, w).inside = None;
                }
                follow(st, shared, w, &mut rest, false)
            };
            let l = life_mut(st, w);
            l.seg += before - rest.len();
            l.head_deg *= 0.85;
            done = fin;
        }
        ActKind::Stay { pos, facing, inside, .. } => {
            {
                let l = life_mut(st, w);
                l.posture = Posture::Standing;
                l.inside = inside;
            }
            if inside.is_some() {
                let mut rest = vec![pos];
                glide(st, shared, w, &mut rest, k.walk);
            } else {
                let here = pos_of(shared, k.id);
                if dist(here, pos) > WAYPOINT_M {
                    let mut rest = vec![pos];
                    follow(st, shared, w, &mut rest, false);
                } else {
                    life_mut(st, w).speed = 0.0;
                    life_mut(st, w).facing = norm(facing);
                }
            }
            life_mut(st, w).head_deg *= 0.9;
            done = next_due;
        }
        ActKind::Sit { seat, ref glances } => {
            let t = &st.plan.things[seat as usize];
            let (sp, sf, radius) = (t.pos, norm(t.facing), t.radius_m);
            let began = life(st, w).act_began.unwrap_or(tick);
            life_mut(st, w).inside = None;
            let here = pos_of(shared, k.id);
            if dist(here, sp) > radius + 0.45 && !matches!(life(st, w).posture, Posture::Sitting { .. }) {
                let approach = [Vec2::new(-sf.y, sf.x), Vec2::new(sf.y, -sf.x), sf].into_iter().map(|v| Vec2::new(sp.x + v.x * (radius + 0.35), sp.y + v.y * (radius + 0.35))).filter(|p| st.plan.grid.walkable(*p)).min_by(|a, b| dist(here, *a).total_cmp(&dist(here, *b)));
                let mut rest = approach.into_iter().collect();
                follow(st, shared, w, &mut rest, false);
            } else {
                shared.movers.park(k.id);
                set_pos(shared, k.id, sp, sf);
                let l = life_mut(st, w);
                l.facing = sf;
                l.posture = Posture::Sitting { seat };
                l.speed = 0.0;
                let cycle = glances.iter().map(|g| g.after_s + g.hold_s).fold(0.0_f32, f32::max) + 4.0;
                let s = ((tick - began) as f32 * DT) % cycle.max(1.0);
                let want = glances.iter().find(|g| s >= g.after_s && s < g.after_s + g.hold_s).map_or(0.0, |g| g.yaw_deg);
                let rate = 90.0 * DT;
                l.head_deg += (want - l.head_deg).clamp(-rate, rate);
            }
            done = next_due;
        }
        ActKind::OpenGarage { door } => {
            life_mut(st, w).speed = 0.0;
            if st.doors[door as usize].1 < 1.0 {
                st.doors[door as usize].1 = 1.0;
            }
            done = st.doors[door as usize].0 >= 1.0;
        }
        ActKind::CloseGarage { door } => {
            life_mut(st, w).speed = 0.0;
            st.doors[door as usize].1 = 0.0;
            done = st.doors[door as usize].0 <= 0.0;
        }
        ActKind::EnterCar { car } => {
            let l = life_mut(st, w);
            l.act_t += DT;
            l.speed = 0.0;
            if l.act_t >= 1.5 {
                l.posture = Posture::InCar { car };
                l.inside = None;
                shared.movers.park(k.id);
                if let Who::Person(i) = w {
                    st.cars[car as usize].driver = Some(st.humans[i].resident);
                }
                done = true;
            }
        }
        ActKind::ExitCar { car } => {
            life_mut(st, w).act_t += DT;
            if life(st, w).act_t >= 1.5 {
                let c = &st.cars[car as usize];
                let side = Vec2::new(-c.heading.y, c.heading.x);
                let at = Vec2::new(c.pos.x + side.x * 1.3, c.pos.y + side.y * 1.3);
                let p = shared.movers.place(k.id, at).unwrap_or(at);
                set_pos(shared, k.id, p, side);
                let l = life_mut(st, w);
                l.facing = side;
                l.posture = Posture::Standing;
                st.cars[car as usize].driver = None;
                done = true;
            }
        }
        ActKind::Drive { car, ref route, end } => {
            let first = life(st, w).act_t == 0.0;
            life_mut(st, w).act_t += DT;
            let (half, long) = { let p = &st.plan.cars[car as usize]; (p.width_m * 0.5, p.length_m * 0.5) };
            let c = &st.cars[car as usize];
            let room = if c.away { None } else { shared.movers.in_road(c.pos, c.heading, half, long + ROAD_LOOK_M).map(|s| (s - long - ROAD_STOP_M).max(0.0)) };
            let waited = life(st, w).stuck_s;
            life_mut(st, w).stuck_s = if room.is_some_and(|r| r < 0.3) { waited + DT } else { 0.0 };
            let c = &mut st.cars[car as usize];
            c.away = false;
            if first {
                c.seg = 0;
            }
            let mut fin = c.seg >= route.len();
            if !fin {
                let tgt = route[c.seg];
                let d = dist(c.pos, tgt.p);
                let v_cap = tgt.v_max.max(1.0);
                let stop_v = (2.0 * 2.5 * d).sqrt().max(1.0);
                let want = if c.seg + 1 == route.len() { v_cap.min(stop_v) } else { v_cap.min(route[c.seg + 1].v_max.max(1.0).max(stop_v.min(v_cap))) };
                let want = room.map_or(want, |r| want.min(if waited > ROAD_WAIT_S { ROAD_CREEP_MS } else { (2.0 * 2.5 * r).sqrt() }));
                c.speed = if c.speed < want { (c.speed + 2.5 * DT).min(want) } else { (c.speed - 4.0 * DT).max(want) };
                let mut step = c.speed * DT;
                while step > 0.0 && c.seg < route.len() {
                    let q = route[c.seg].p;
                    let d = dist(c.pos, q);
                    if d <= step {
                        step -= d;
                        if d > 1e-4 {
                            let dir = norm(Vec2::new(q.x - c.pos.x, q.y - c.pos.y));
                            if dir.x * c.heading.x + dir.y * c.heading.y > -0.2 {
                                c.heading = dir;
                            }
                        }
                        c.pos = q;
                        c.seg += 1;
                    } else {
                        let dir = norm(Vec2::new(q.x - c.pos.x, q.y - c.pos.y));
                        c.pos = Vec2::new(c.pos.x + dir.x * step, c.pos.y + dir.y * step);
                        if dir.x * c.heading.x + dir.y * c.heading.y > -0.2 {
                            let kk = (DT * 4.0).min(1.0);
                            c.heading = norm(Vec2::new(c.heading.x + (dir.x - c.heading.x) * kk, c.heading.y + (dir.y - c.heading.y) * kk));
                        }
                        step = 0.0;
                    }
                }
                fin = c.seg >= route.len();
            }
            let (cp, ch, cs) = (c.pos, c.heading, c.speed);
            set_pos(shared, k.id, cp, ch);
            life_mut(st, w).speed = cs;
            if fin {
                let c = &mut st.cars[car as usize];
                c.speed = 0.0;
                match end {
                    DriveEnd::Away => {
                        c.away = true;
                        life_mut(st, w).posture = Posture::Away;
                        say(st, tick, PeopleEvent::CarLeft { car });
                    }
                    DriveEnd::Park(p) => {
                        c.pos = p.pos();
                        c.heading = norm(p.heading());
                        say(st, tick, PeopleEvent::CarParked { car });
                    }
                    DriveEnd::Wait => {}
                }
                done = true;
            }
        }
        ActKind::Away => {
            shared.movers.park(k.id);
            let l = life_mut(st, w);
            l.posture = Posture::Away;
            l.speed = 0.0;
            done = next_due;
        }
    }
    let _ = map;
    if done {
        let here = pos_of(shared, k.id);
        let l = life_mut(st, w);
        l.act += 1;
        l.act_began = None;
        l.seg = 0;
        l.act_t = 0.0;
        l.anchor = here;
    }
}

pub(crate) fn settle(st: &mut HumansState, shared: &mut Shared, elapsed_s: u32) {
    let (from, to) = (st.plan_s(), elapsed_s as f32);
    if to > from {
        let horizon = horizon_s(st);
        let tick = shared.tick;
        for i in 0..st.humans.len() {
            let r = &st.plan.residents[st.humans[i].resident as usize];
            let out = r.plan.iter().any(|a| {
                let t = a.at_s as f32;
                let in_span = (0..=((to / horizon) as u32 + 1)).any(|lap| {
                    let tt = t + lap as f32 * horizon;
                    tt > from && tt <= to
                });
                in_span && matches!(a.kind, ActKind::Stay { inside: None, .. } | ActKind::Sit { .. } | ActKind::Walk { inside: None, .. })
            });
            if !out {
                continue;
            }
            let hh = st.humans[i].household;
            let prop = st.households.get(hh).map(|h| h.property);
            let messes: Vec<u32> = (0..st.things.len()).filter(|&ti| st.things[ti].mess && !st.things[ti].found && st.plan.things[ti].property.map(|x| x as usize) == prop).map(|ti| ti as u32).collect();
            for ti in messes {
                let t = &st.plan.things[ti as usize];
                let place = if matches!(t.kind, ThingKind::TrashCan | ThingKind::Dumpster) { Place::Bin } else { Place::Garden };
                let species = st.things[ti as usize].mess_by.unwrap_or(crate::species::Species::Raccoon);
                st.things[ti as usize].found = true;
                tidy_bin(st, ti);
                let who = st.humans[i].id;
                say(st, tick, PeopleEvent::FoundMess { who, thing: ti });
                let _ = st.report_incident(&mut shared.journal, tick, hh, place, species);
                st.vigilance = (st.vigilance + 0.02).min(1.0);
            }
        }
    }
    st.plan_tick = elapsed_s as u64 * TICKS_PER_SECOND as u64;
    st.eating.clear();
    st.noises.clear();
    let horizon = horizon_s(st);
    let whos: Vec<Who> = (0..st.humans.len()).map(Who::Person).chain((0..st.pets.len()).map(Who::Pet)).collect();
    for w in whos {
        let id = kind_of(st, w).id;
        let lap = (st.plan_s() / horizon).floor() as u32;
        let now = st.plan_s() - lap as f32 * horizon;
        let acts = plan_acts(st, w);
        let a = acts.iter().rposition(|x| x.at_s as f32 <= now).unwrap_or(0);
        let kind = acts.get(a).map(|x| x.kind.clone());
        let (pos, posture, inside, facing) = match kind {
            Some(ActKind::Stay { pos, facing, inside, .. }) => (pos, Posture::Standing, inside, facing),
            Some(ActKind::Walk { ref path, inside }) => (path.last().copied().unwrap_or(pos_of(shared, id)), Posture::Standing, inside, life(st, w).facing),
            Some(ActKind::Sit { seat, .. }) => {
                let t = &st.plan.things[seat as usize];
                (t.pos, Posture::Sitting { seat }, None, t.facing)
            }
            Some(ActKind::Away) | Some(ActKind::Drive { end: DriveEnd::Away, .. }) => (pos_of(shared, id), Posture::Away, None, life(st, w).facing),
            _ => (pos_of(shared, id), Posture::Standing, life(st, w).inside, life(st, w).facing),
        };
        {
            let l = life_mut(st, w);
            l.lap = lap;
            l.act = a + 1;
            l.act_began = None;
            l.seg = 0;
            l.act_t = 0.0;
            l.reaction = Reaction::Routine;
            l.posture = posture;
            l.inside = inside;
            l.facing = norm(facing);
            l.head_deg = 0.0;
            l.anchor = pos;
            l.rise_left = 0.0;
        }
        life_mut(st, w).act = a;
        let m = mind_mut(st, w);
        m.awareness.clear();
        m.unseen_s.clear();
        set_pos(shared, id, pos, norm(facing));
        if posture == Posture::Standing && inside.is_none() {
            let _ = shared.movers.place(id, pos);
        } else {
            shared.movers.park(id);
        }
        let p = presence_of(life(st, w));
        match w {
            Who::Person(i) => st.humans[i].presence = p,
            Who::Pet(i) => st.pets[i].presence = p,
        }
    }
    for (ci, c) in st.plan.cars.clone().iter().enumerate() {
        let away = st.humans.iter().any(|h| h.life.posture == Posture::Away && st.plan.residents[h.resident as usize].car == Some(ci as u32));
        let cs = &mut st.cars[ci];
        cs.pos = c.parking.pos();
        cs.heading = norm(c.parking.heading());
        cs.speed = 0.0;
        cs.away = away;
        cs.driver = None;
    }
    for d in st.doors.iter_mut() {
        *d = (0.0, 0.0);
    }
}

fn tidy_bin(st: &mut HumansState, ti: u32) {
    if matches!(st.plan.things[ti as usize].kind, ThingKind::TrashCan) {
        let t = &mut st.things[ti as usize];
        t.knocked = false;
        t.open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::humans::{Resident, Role, Senses, StartPosture, Tendencies, TownPlan, WalkGrid};

    #[test]
    fn blocked_person_replans_without_teleporting_and_keeps_world_height() {
        let start = Vec2::new(5.0, 10.0);
        let map = MapData { width: 20.0, height: 20.0, spawn: Vec2::new(2.0, 3.0), terrain: Some(area::Terrain { origin: area::Vec2::new(0.0, 0.0), spacing_m: 20.0, width: 2, height: 2, elevations_m: vec![Some(110.0); 4], reference_m: 100.0 }), ..Default::default() };
        let mut world = crate::World::new(1, crate::species::Species::Raccoon, &map, crate::clock::Clock::starting_at_hour(12)).unwrap();
        let mut grid = WalkGrid::open(20.0, 20.0);
        for y in 0..grid.h { grid.set_blocked((20, y), true); }
        grid.set_surface(&map);
        let resident = Resident { name: "Walker".into(), property: 0, household: 0, age: 30, role: Role::HomeWorker, tendencies: Tendencies::average(),
            reflexes: Reflexes { alert_gain: 1.0, look_s: 1.0, rise_s: 1.0, investigates: false, investigates_from_indoors: false, investigate_m: 10.0, investigate_s: 3.0, chases: Chases::Never, reach_z_m: 1.4, chase_lost_s: 5.0, chase_max_s: 10.0, chase_max_m: 10.0, shoo_s: 3.0, shooed_calm_s: 10.0, caught_calm_s: 10.0, vigilant_s: 10.0, vigilant_gain: 1.0 },
            car: None, senses: Senses::adult(), height_m: 1.7, walk_mps: 1.3, run_mps: 3.0, look: 0, plan: Vec::new(), start_act: 0, start_pos: start, start_facing: Vec2::new(1.0, 0.0), start_posture: StartPosture::Standing, start_inside: None };
        let plan = TownPlan { grid, residents: vec![resident], ..Default::default() };
        let mut st = HumansState::populate(&map, plan, &mut world.shared);
        let id = st.humans[0].id;
        assert!((world.shared.bodies[&id].z - map.walking_height(start)).abs() < 0.001);
        let mut path = vec![Vec2::new(15.0, 10.0)];
        for _ in 0..(STUCK_S / DT) as usize + 3 {
            assert!(!follow(&mut st, &mut world.shared, Who::Person(0), &mut path, false));
            world.shared.movers.step(&mut world.shared.bodies);
        }
        assert_eq!(world.shared.bodies[&id].pos, start);
        assert_eq!(path.len(), 1);
        assert!(st.route_replans > 0);
        assert!((world.shared.bodies[&id].z - map.walking_height(start)).abs() < 0.001);
    }
}
