//! The people and pets at run time: one tick is 1/20 s of real time. They carry out their plans act by act; the only
//! decisions taken here are reactions to the animals (look, investigate, chase, shoo, bark, hiss, go back), from
//! fixed rules shaded by each one's tendencies.

use crate::core::ids::EntityId;
use crate::core::{Event, EventKind, DT, TICKS_PER_SECOND};
use crate::map::{MapData, Vec2};
use crate::motion::Mode;
use crate::world::{Body, Movers, Shared};

use super::plan::{ActKind, DriveEnd, PetKind, Tendencies, ThingKind};
use super::senses::{hearing, sighting, smelling, Motion, Seen, SIGHT_RATE, SMELL_RATE};
use super::defence::{Defence, Place};
use super::{dist, Alert, EatJob, HumansState, JobKind, Life, Mind, Posture, Presence, Tell};

/// Awareness at which someone turns to look, and at which they have seen the animal for what it is.
pub const NOTICE: f32 = 0.35;
pub const SPOT: f32 = 1.0;
/// A chaser this close to an animal on the ground has caught it.
pub const CATCH_M: f32 = 0.75;
/// Above this (feet above the ground: a fence top, a branch) a person cannot reach an animal; a dog, above
/// [`DOG_REACH_Z_M`].
pub const REACH_Z_M: f32 = 1.4;
pub const DOG_REACH_Z_M: f32 = 0.8;
/// Seconds a sitting person takes to get up.
pub const RISE_S: f32 = 0.8;
/// A chase is given up after this long without seeing (or smelling) the animal, this long in all, or this far from
/// where it began.
pub const CHASE_LOST_S: f32 = 3.0;
pub const CHASE_MAX_S: f32 = 14.0;
pub const CHASE_MAX_M: f32 = 28.0;
/// Seconds spent shooing (standing, arms up, shouting; a dog barking at the fence foot; a cat hissing).
pub const SHOO_S: f32 = 2.5;
/// After shooing an animal they leave it be this long; after catching one, this long.
pub const SHOOED_CALM_S: f32 = 15.0;
pub const CAUGHT_CALM_S: f32 = 30.0;
/// Noises: eating seeds out of soil, nibbling a plant, a pot going over, a bin going over, a squirrel's alarm call,
/// a person's shout, a dog's bark, a cat's hiss.
pub const EAT_NOISE_M: f32 = 1.0;
pub const NIBBLE_NOISE_M: f32 = 0.7;
pub const KNOCK_NOISE_M: f32 = 9.0;
pub const TIP_NOISE_M: f32 = 18.0;
pub const CHATTER_NOISE_M: f32 = 14.0;
pub const SHOUT_NOISE_M: f32 = 25.0;
pub const BARK_NOISE_M: f32 = 18.0;
pub const HISS_NOISE_M: f32 = 4.0;
/// Seconds per seed eaten.
pub const SEED_S: f32 = 0.6;
/// How far from a thing an animal may be and still eat from it or knock it, beyond the thing's radius.
pub const REACH_M: f32 = 0.6;
/// A noise this loud (radius) that someone hears sends a curious person over to look.
pub const INVESTIGATE_NOISE_M: f32 = 6.0;
/// How long after a chase people are on edge, and how much faster they notice then.
pub const VIGILANT_S: f32 = 90.0;
pub const VIGILANT_GAIN: f32 = 1.5;
/// A walker this close to a waypoint has reached it.
const WAYPOINT_M: f32 = 0.35;
/// A walker whose body makes no headway this long is set down at its next waypoint (counted).
const STUCK_S: f32 = 3.0;

/// What someone is doing about the animals.
#[derive(Clone, Debug, PartialEq)]
pub enum Reaction {
    /// Getting on with the plan.
    Routine,
    /// Looking at where something was seen or heard, until `until`.
    Look { at: Vec2, until: u64 },
    /// Walking over to where a loud noise came from, then looking round there.
    Investigate { at: Vec2, path: Vec<Vec2>, arrived: Option<u64> },
    Chase { target: EntityId, began: u64, origin: Vec2, last_seen: u64, last_pos: Vec2, path: Vec<Vec2>, replan: u64 },
    /// Arms up, shouting at `target` (at `at`) until `until` (a dog: barking; a cat: hissing); then they leave it be.
    Shoo { at: Vec2, until: u64, target: EntityId },
    /// Walking back to where the plan had them.
    Return { path: Vec<Vec2> },
}

/// Why a chase ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChaseEnd {
    Caught,
    Lost,
    OutOfReach,
    TooFar,
    TooLong,
}

/// What happened among the people, journaled by tick. `who` is a person or a pet; `animal` the player or a crew
/// animal.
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
    /// A job on a thing finished (dug up, rummaged through, lid lifted), and the food it gave.
    JobDone { animal: EntityId, thing: u32, kind: JobKind, food: f32 },
    /// The owners found a mess an animal left (a dug bed, a tipped bin): an incident for their household.
    FoundMess { who: EntityId, thing: u32 },
    /// A motion-sensor light came on.
    LightTripped { household: usize },
    /// A trap in a garden caught an animal at work there.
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

/// Signed angle from `a` to `b`, degrees (+ = anticlockwise / left).
fn signed_deg(a: Vec2, b: Vec2) -> f32 {
    (a.x * b.y - a.y * b.x).atan2(a.x * b.x + a.y * b.y).to_degrees()
}

fn secs(s: f32) -> u64 {
    (s * TICKS_PER_SECOND as f32) as u64
}

/// Move `pos` along `path` (consumed from the front) by up to `step` metres (for walking indoors and in a car, where
/// there is no body). Returns the new position and whether the path is done.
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

/// An animal as people perceive it this tick.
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

/// Who is acting: a person (index into `humans`) or a pet (index into `pets`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Who {
    Person(usize),
    Pet(usize),
}

/// What one person or pet is like, gathered from the plan.
#[derive(Clone, Copy, Debug)]
struct Kind {
    id: EntityId,
    senses: super::plan::Senses,
    tend: Tendencies,
    height_m: f32,
    walk: f32,
    pet: Option<PetKind>,
    smell_m: f32,
    length_m: f32,
}

fn kind_of(st: &HumansState, w: Who) -> Kind {
    match w {
        Who::Person(i) => {
            let r = &st.plan.residents[st.humans[i].resident as usize];
            Kind { id: st.humans[i].id, senses: r.senses, tend: r.tendencies, height_m: r.height_m, walk: r.walk_mps, pet: None, smell_m: 0.0, length_m: 0.4 }
        }
        Who::Pet(i) => {
            let p = &st.plan.pets[st.pets[i].pet as usize];
            Kind { id: st.pets[i].id, senses: p.senses, tend: p.tendencies, height_m: p.height_m, walk: p.walk_mps, pet: Some(p.kind), smell_m: p.smell_m, length_m: p.length_m }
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

fn set_pos(shared: &mut Shared, id: EntityId, p: Vec2, facing: Vec2) {
    let b = shared.bodies.entry(id).or_insert_with(|| Body::at(p, facing));
    b.pos = p;
    b.heading = facing;
    b.z = 0.0;
}

/// Seconds the plan's week lasts before it repeats.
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
    /// The name of a person or pet (for logs).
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

    /// Start eating the seeds (or, with none left, the plant) in thing `thing`: goes on until they are gone, the
    /// animal moves off, or [`HumansState::stop_eating`]. Refused (journaled) when out of reach or nothing is left.
    pub fn eat(&mut self, shared: &Shared, animal: EntityId, thing: u32) -> bool {
        self.start_job(shared, animal, thing, JobKind::Eat)
    }

    /// The household whose lot `thing` stands on.
    pub fn household_of_thing(&self, thing: u32) -> Option<usize> {
        let prop = self.plan.things.get(thing as usize)?.property? as usize;
        self.households.iter().position(|h| h.property == prop)
    }

    /// Start a job on thing `thing` (see [`JobKind`]): goes on until it is done, the animal moves off, or
    /// [`HumansState::stop_eating`]. Refused (journaled, `false`) when out of reach, when the animal cannot do it, when
    /// a defence stops it, or when there is nothing to it.
    pub fn start_job(&mut self, shared: &Shared, animal: EntityId, thing: u32, kind: JobKind) -> bool {
        self.start_job_knowing(shared, animal, thing, kind, &|_| false)
    }

    /// As [`HumansState::start_job`], for an animal that knows the tricks `knows` says (the player: `TricksState::can`).
    /// Lifting a lid without the knack needs `LiftLid`; a bungee cord on the lid is undone with `UnhookStrap`; mesh over
    /// a bed is dug under with `DigUnder` or `DigGrubs`.
    pub fn start_job_knowing(&mut self, shared: &Shared, animal: EntityId, thing: u32, kind: JobKind, knows: &dyn Fn(crate::tricks::Interaction) -> bool) -> bool {
        use crate::tricks::Interaction as I;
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
        let why: Option<String> = if d > t.radius_m + REACH_M {
            Some(format!("{} is {:.1} m away", t.kind.name(), d))
        } else if b.z > t.height_m + 0.5 {
            Some(format!("{} is {:.1} m below you", t.kind.name(), b.z - t.height_m))
        } else {
            match (kind, t.kind) {
                (JobKind::Eat, ThingKind::Pot | ThingKind::RaisedBed) if st.seeds == 0 && st.plant <= 0.0 => Some(format!("nothing left to eat in the {}", t.kind.name())),
                (JobKind::Eat, ThingKind::Pot | ThingKind::RaisedBed) if t.kind == ThingKind::RaisedBed && has(Defence::FenceMesh) && !knows(I::DigUnder) && !knows(I::DigGrubs) => Some("mesh over the bed".into()),
                (JobKind::Eat, ThingKind::Pot | ThingKind::RaisedBed) => None,
                (JobKind::Eat, ThingKind::PetBowl) if st.food <= 0.0 => Some("the bowl is empty".into()),
                (JobKind::Eat, ThingKind::PetBowl) => None,
                (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost) if !can(crate::species::Ability::Dig) => Some("you are not a digger".into()),
                (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot) if has(Defence::FenceMesh) && !knows(I::DigUnder) && !knows(I::DigGrubs) => Some("mesh over the bed".into()),
                (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost) if st.food <= 0.0 => Some("already dug over".into()),
                (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost) => None,
                (JobKind::Lift, ThingKind::TrashCan) if !can(crate::species::Ability::OpenLids) && !knows(I::LiftLid) => Some("you cannot open lids".into()),
                (JobKind::Lift, ThingKind::TrashCan) if has(Defence::BinBrick) => Some("a brick holds the lid down".into()),
                (JobKind::Lift, ThingKind::TrashCan) if has(Defence::BinBungee) && !knows(I::UnhookStrap) => Some("a bungee cord holds the lid down".into()),
                (JobKind::Lift, ThingKind::TrashCan) if st.open => Some("it is open already".into()),
                (JobKind::Lift, ThingKind::TrashCan) => None,
                (JobKind::Rummage, ThingKind::TrashCan) if !st.open => Some("the bin is shut: lift the lid or tip it over".into()),
                (JobKind::Rummage, ThingKind::TrashCan | ThingKind::Compost | ThingKind::Dumpster) if st.food <= 0.0 => Some("nothing left in it".into()),
                (JobKind::Rummage, ThingKind::Dumpster) if b.z < 0.8 => Some("climb up into the dumpster first".into()),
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

    /// Push a pot, chair or bin over: a loud noise. Refused when out of reach or not knockable.
    pub fn knock(&mut self, shared: &Shared, animal: EntityId, thing: u32) -> bool {
        self.knock_knowing(shared, animal, thing, &|_| false)
    }

    /// As [`HumansState::knock`]; with `TipBin` an animal tips a bin a brick holds down.
    pub fn knock_knowing(&mut self, shared: &Shared, animal: EntityId, thing: u32, knows: &dyn Fn(crate::tricks::Interaction) -> bool) -> bool {
        let tick = shared.tick;
        let Some(b) = shared.bodies.get(&animal).cloned() else { return false };
        let Some(t) = self.plan.things.get(thing as usize).cloned() else { return false };
        if !t.kind.knockable() || self.things[thing as usize].knocked || dist(b.pos, t.pos) > t.radius_m + REACH_M {
            say(self, tick, PeopleEvent::Refused { animal, why: format!("cannot knock the {} over from here", t.kind.name()) });
            return false;
        }
        if t.kind == ThingKind::TrashCan && self.household_of_thing(thing).is_some_and(|h| self.defences.has(h, Defence::BinBrick)) && !knows(crate::tricks::Interaction::TipBin) {
            say(self, tick, PeopleEvent::Refused { animal, why: "a brick holds the bin down".into() });
            return false;
        }
        let species = shared.movers.drivers.get(&animal).and_then(|d| crate::species::Species::ALL.into_iter().find(|s| s.data_id() == d.me().who.species));
        let ts = &mut self.things[thing as usize];
        ts.knocked = true;
        if t.kind == ThingKind::TrashCan {
            // Tipped: the lid comes off and the rubbish spills.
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

/// How an animal is moving, from its body.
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
        // A bird on the wing.
        None => (Motion::Air, 0.3),
    }
}

/// The animals people may perceive this tick: everything with a body that is not a person or a pet and is not
/// tucked away (in a den).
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
            // A player that knows how to freeze, keeping still, is half as easy to see.
            if *id == shared.player && st.player_freezes && motion == Motion::Still {
                motion = Motion::Frozen;
            }
            Animal { id: *id, pos: b.pos, z: b.z, length_m, height_m: length_m * 0.6, motion, player: *id == shared.player }
        })
        .collect()
}

/// One tick of every person and pet.
pub fn step_humans(st: &mut HumansState, shared: &mut Shared, map: &MapData) {
    st.plan_tick += 1;
    let tick = shared.tick;
    let clock_s = shared.clock.seconds_of_day();
    let animals = animals(st, shared);
    // What everyone hears this tick: noises made since the last step, and footfalls.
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
    // Lights: someone home, awake, after dark.
    let dark = super::senses::light_at(st.plan.daylight_on(0), clock_s, &[], Vec2::new(0.0, 0.0)) < 0.5;
    let mut lit = vec![false; st.households.len()];
    if dark {
        for (i, h) in st.humans.iter().enumerate() {
            let awake = plan_acts(st, Who::Person(i)).get(h.life.act).is_some_and(|a| !a.why.contains("asleep"));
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
        // Readable state.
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
    // Noises made by the people themselves this tick are heard next tick; the rest are spent.
}

/// A trap catches an animal this many seconds into a job in its garden.
pub const TRAP_S: f32 = 2.0;

fn step_eating(st: &mut HumansState, shared: &Shared, noises: &mut Vec<super::Noise>, trapped: &mut Vec<EntityId>) {
    let tick = shared.tick;
    let jobs: Vec<(EntityId, EatJob)> = st.eating.iter().map(|(k, v)| (*k, *v)).collect();
    for (id, mut job) in jobs {
        let Some(b) = shared.bodies.get(&id) else {
            st.eating.remove(&id);
            continue;
        };
        if dist(b.pos, job.at) > 0.5 {
            st.eating.remove(&id);
            continue;
        }
        job.t += DT;
        job.noise_t += DT;
        let ti = job.thing as usize;
        let pos = st.plan.things[ti].pos;
        // A trap in this garden catches an animal that stays at a job here.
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
            // A pet's bowl: 4 s of clinking for its food.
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
                        // Rummaging a bin through a lifted lid leaves nothing to see; a tipped bin, a dug bed and
                        // a rummaged compost heap do.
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

/// Motion-sensor lights: after dark, an animal moving near a house that has one turns it on.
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

/// A person out of doors who can see a mess on their own lot finds it: an incident for the household (the defence
/// ladder climbs), and they are on edge for a while.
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
        st.humans[i].life.vigilant_until = tick + secs(VIGILANT_S);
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

/// Sights, sounds and smells: awareness of each animal, and what makes them look.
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
    // Asleep: only a loud noise nearby wakes anyone, and then only to listen.
    let asleep = plan_acts(st, w).get(life(st, w).act).is_some_and(|a| a.why.contains("asleep"));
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
    let vig = if tick < life(st, w).vigilant_until { VIGILANT_GAIN } else { 1.0 };
    let gain = vig * (0.6 + 0.8 * k.tend.watchful) * (1.0 + st.vigilance);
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
    // Sounds: a noise heard makes them look its way; a loud one sends a curious person over to see.
    let mut loudest: Option<(f32, Vec2, f32)> = None;
    for n in noises {
        let h = hearing(&k.senses, indoors, me, n.pos, n.radius) * if asleep { 0.3 } else { 1.0 };
        if h <= 0.0 {
            continue;
        }
        if let Some(by) = n.by {
            // A sound tells them something is there, not what: it raises awareness only up to the noticing mark.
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
        // Indoors and awake, a crash outside brings a curious person out of the nearest door to look.
        if indoors && !asleep && idle && radius >= INVESTIGATE_NOISE_M && k.tend.curious >= 0.3 && k.pet.is_none() {
            if let Who::Person(i) = w {
                let hh = st.humans[i].household;
                let prop = st.households.get(hh).and_then(|h| st.plan.properties.get(h.property)).cloned();
                if let Some(prop) = prop {
                    let door = [Some(prop.front_door), prop.back_door].into_iter().flatten().min_by(|a, b| dist(*a, at).total_cmp(&dist(*b, at))).unwrap_or(prop.front_door);
                    if dist(door, at) <= 30.0 {
                        let id = k.id;
                        if let Ok(p) = shared.movers.place(id, door) {
                            set_pos(shared, id, p, norm(Vec2::new(at.x - p.x, at.y - p.y)));
                            life_mut(st, w).inside = None;
                            let path = st.plan.grid.find_path(p, at, 12.0, 8000).unwrap_or_else(|| vec![at]);
                            begin_reaction(st, shared, w, Reaction::Investigate { at, path, arrived: None });
                            // Back indoors where they were afterwards.
                            life_mut(st, w).anchor = me;
                            say(st, tick, PeopleEvent::Investigating { who: id, at });
                        }
                    }
                }
            }
        }
        if !indoors && !asleep && idle {
            let curious = k.tend.curious >= 0.3 || k.pet == Some(PetKind::Dog);
            if radius >= INVESTIGATE_NOISE_M && curious && dist(me, at) <= 30.0 {
                let path = st.plan.grid.find_path(me, at, 12.0, 8000).unwrap_or_default();
                if !path.is_empty() {
                    begin_reaction(st, shared, w, Reaction::Investigate { at, path, arrived: None });
                    say(st, tick, PeopleEvent::Investigating { who: k.id, at });
                }
            } else {
                begin_reaction(st, shared, w, Reaction::Look { at, until: tick + secs(3.0) });
            }
        }
    }
    if indoors || asleep {
        return;
    }
    // Thresholds: noticing turns the head; spotting means a chase, or shooing what cannot be reached or is not worth
    // the run (a mild person), or hissing at what is too big (a cat).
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
                // Seen in their own garden: the household remembers it.
                let hh = st.humans[i].household;
                let in_lot = st.households.get(hh).map(|h| h.property).and_then(|pi| st.plan.properties.get(pi)).is_some_and(|pr| crate::map::point_in_polygon(a.pos, &pr.outline));
                if in_lot {
                    let species = shared.movers.drivers.get(&a.id).and_then(|d| crate::species::Species::ALL.into_iter().find(|s| s.data_id() == d.me().who.species)).unwrap_or(crate::species::Species::Raccoon);
                    let _ = st.report_incident(&mut shared.journal, tick, hh, Place::Garden, species);
                }
            }
            let reach = if k.pet == Some(PetKind::Dog) { DOG_REACH_Z_M } else if k.pet == Some(PetKind::Cat) { 2.5 } else { REACH_Z_M };
            let gives_chase = match k.pet {
                Some(PetKind::Dog) => true,
                Some(PetKind::Cat) => a.length_m <= k.length_m * 1.1,
                None => k.tend.territorial >= 0.35,
            };
            if gives_chase && a.z <= reach && dist(a.pos, me) <= CHASE_MAX_M {
                begin_reaction(st, shared, w, Reaction::Chase { target: a.id, began: tick, origin: me, last_seen: tick, last_pos: a.pos, path: Vec::new(), replan: tick });
                say(st, tick, PeopleEvent::ChaseStarted { who: k.id, animal: a.id });
            } else {
                begin_reaction(st, shared, w, Reaction::Shoo { at: a.pos, until: tick + secs(SHOO_S), target: a.id });
                say(st, tick, PeopleEvent::Shooing { who: k.id, animal: a.id });
            }
            return;
        }
        if aw >= NOTICE && matches!(life(st, w).reaction, Reaction::Routine) {
            say(st, tick, PeopleEvent::Noticed { who: k.id, animal: a.id });
            begin_reaction(st, shared, w, Reaction::Look { at: a.pos, until: tick + secs(3.0) });
        }
    }
    // While looking, keep the eyes on the strongest sighting.
    if let Some((_, _, at)) = strongest {
        if let Reaction::Look { at: ref mut a, .. } = life_mut(st, w).reaction {
            *a = at;
        }
    }
}

fn begin_reaction(st: &mut HumansState, shared: &mut Shared, w: Who, re: Reaction) {
    let id = kind_of(st, w).id;
    let here = pos_of(shared, id);
    let l = life_mut(st, w);
    if matches!(l.reaction, Reaction::Routine) {
        l.anchor = here;
    }
    let needs_feet = matches!(re, Reaction::Chase { .. } | Reaction::Investigate { .. } | Reaction::Shoo { .. });
    if needs_feet {
        if let Posture::Sitting { .. } = l.posture {
            l.posture = Posture::Standing;
            l.rise_left = RISE_S;
        }
    }
    l.reaction = re;
    l.stuck_s = 0.0;
    l.last_d = f32::MAX;
}

/// Turn the head toward `at`: sitting, the neck and shoulders turn; standing, the body turns to face it too.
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

/// Walk (or run) the body toward `path[0]`, dropping waypoints as they are reached. Returns whether the path is done.
/// A body that makes no headway for [`STUCK_S`] is set down at the waypoint (and counted in `stuck_fallbacks`).
fn follow(st: &mut HumansState, shared: &mut Shared, w: Who, path: &mut Vec<Vec2>, run: bool) -> bool {
    let id = kind_of(st, w).id;
    if shared.movers.is_parked(id) {
        let here = pos_of(shared, id);
        if let Ok(p) = shared.movers.place(id, here) {
            set_pos(shared, id, p, life(st, w).facing);
        }
    }
    let here = pos_of(shared, id);
    while path.first().is_some_and(|q| dist(here, *q) <= WAYPOINT_M) {
        path.remove(0);
        let l = life_mut(st, w);
        l.stuck_s = 0.0;
        l.last_d = f32::MAX;
    }
    let Some(&to) = path.first() else {
        let l = life_mut(st, w);
        l.speed = 0.0;
        return true;
    };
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
    if l.stuck_s >= STUCK_S {
        l.stuck_s = 0.0;
        l.last_d = f32::MAX;
        st.stuck_fallbacks += 1;
        if let Ok(p) = shared.movers.place(id, to) {
            set_pos(shared, id, p, life(st, w).facing);
        }
        path.remove(0);
    }
    path.is_empty()
}

/// Indoors (no body): slide along `path` at walking speed.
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
                // Look round: left, right, left (a dog: nose down, casting about).
                let s = (tick - t0) as f32 * DT;
                l.head_deg = (s * 1.6).sin() * 60.0;
                if s >= 3.5 {
                    go_back(st, shared, w);
                }
            }
        },
        Reaction::Chase { target, began, origin, mut last_seen, mut last_pos, mut path, mut replan } => {
            let tgt = animals.iter().find(|a| a.id == target).copied();
            let me = pos_of(shared, k.id);
            if let Some(a) = tgt {
                // Running after it they keep their eyes on it (a dog, its nose): any sighting keeps the chase going.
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
            let reach = match k.pet {
                Some(PetKind::Dog) => DOG_REACH_Z_M,
                Some(PetKind::Cat) => 2.5,
                None => REACH_Z_M,
            };
            let caught = tgt.is_some_and(|a| dist(a.pos, me) <= CATCH_M && a.z <= reach.min(1.0));
            let lost = (tick - last_seen) as f32 * DT > CHASE_LOST_S;
            let too_long = (tick - began) as f32 * DT > CHASE_MAX_S;
            let too_far = dist(me, origin) > CHASE_MAX_M;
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
                    mind_mut(st, w).done_with.insert(target, tick + secs(CAUGHT_CALM_S));
                }
                say(st, tick, PeopleEvent::ChaseEnded { who: k.id, animal: target, why });
                mind_mut(st, w).awareness.insert(target, 0.5);
                let l = life_mut(st, w);
                l.vigilant_until = tick + secs(VIGILANT_S);
                l.reaction = Reaction::Shoo { at: last_pos, until: tick + secs(SHOO_S), target };
                l.speed = 0.0;
                say(st, tick, PeopleEvent::Shooing { who: k.id, animal: target });
                return;
            }
            if tick >= replan || path.is_empty() {
                // People and dogs path over the people's grid (fences without a gate are walls to them); a cat
                // goes straight: its body climbs what is in the way.
                path = if k.pet == Some(PetKind::Cat) {
                    vec![last_pos]
                } else {
                    st.plan.grid.find_path(me, last_pos, 10.0, 6000).unwrap_or_default()
                };
                replan = tick + 8;
            }
            if path.is_empty() {
                // Nowhere to run: stand and shout (bark) at it.
                life_mut(st, w).reaction = Reaction::Shoo { at: last_pos, until: tick + secs(SHOO_S), target };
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
                // Shooed: they leave it be for a while (longer, if it was caught).
                let calm = tick + secs(SHOOED_CALM_S);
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

/// Carry out the plan.
fn routine(st: &mut HumansState, shared: &mut Shared, map: &MapData, w: Who) {
    let tick = shared.tick;
    let k = kind_of(st, w);
    let horizon = horizon_s(st);
    // The week repeats.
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
        // Getting up from the chair for anything but sitting on it.
        if let Posture::Sitting { .. } = l.posture {
            if !same_seat {
                l.posture = Posture::Standing;
                l.rise_left = RISE_S;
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
                // Out of the door: the body stands up outside.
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
            let (sp, sf) = (t.pos, norm(t.facing));
            let began = life(st, w).act_began.unwrap_or(tick);
            life_mut(st, w).inside = None;
            let here = pos_of(shared, k.id);
            if dist(here, sp) > 0.6 && !matches!(life(st, w).posture, Posture::Sitting { .. }) {
                let mut rest = vec![sp];
                follow(st, shared, w, &mut rest, false);
            } else {
                // Sat down: the body leaves the world (the chair holds it).
                shared.movers.park(k.id);
                set_pos(shared, k.id, sp, sf);
                let l = life_mut(st, w);
                l.facing = sf;
                l.posture = Posture::Sitting { seat };
                l.speed = 0.0;
                // Glances: a cycle that repeats for as long as they sit.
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
            let c = &mut st.cars[car as usize];
            c.away = false;
            if first {
                c.seg = 0;
            }
            let mut fin = c.seg >= route.len();
            if !fin {
                let tgt = route[c.seg];
                // Brake for the next point when it is a slower one.
                let d = dist(c.pos, tgt.p);
                let v_cap = tgt.v_max.max(1.0);
                let stop_v = (2.0 * 2.5 * d).sqrt().max(1.0);
                let want = if c.seg + 1 == route.len() { v_cap.min(stop_v) } else { v_cap.min(route[c.seg + 1].v_max.max(1.0).max(stop_v.min(v_cap))) };
                c.speed = if c.speed < want { (c.speed + 2.5 * DT).min(want) } else { (c.speed - 4.0 * DT).max(want) };
                let mut step = c.speed * DT;
                while step > 0.0 && c.seg < route.len() {
                    let q = route[c.seg].p;
                    let d = dist(c.pos, q);
                    if d <= step {
                        step -= d;
                        if d > 1e-4 {
                            // Reversing out (a point behind the car) keeps the nose where it points.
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

/// Put everyone where their plan has them `elapsed_s` seconds after the start.
pub(crate) fn settle(st: &mut HumansState, shared: &mut Shared, elapsed_s: u32) {
    // Over the time skipped, anyone planned to be out of doors on their own lot finds a mess left there.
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
        // The act running now goes on (an act is entered from its start).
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
    // Cars: away with whoever is away in them, else where they are kept.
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

/// A person who finds a raided bin stands it back up and shuts the lid (the mess stays on the record: it was found).
fn tidy_bin(st: &mut HumansState, ti: u32) {
    if matches!(st.plan.things[ti as usize].kind, ThingKind::TrashCan) {
        let t = &mut st.things[ti as usize];
        t.knocked = false;
        t.open = false;
    }
}
