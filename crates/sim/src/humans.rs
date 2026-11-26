//! People and their pets: the households the map generation planned (`plan`), carried out in real time.
//!
//! Every lived-in home has a household; every person and pet has a week of acts already worked out by
//! `mapgen::gamify` (every walk a path, every drive a route, when to sit in the garden and where to look). The sim
//! only carries that out, one tick of 1/20 s per 1/20 s, and reacts to the animals with fixed rules:
//!
//! * **Bodies.** Outdoors, people and pets move by the same bodies and controller as the player (`crate::motion`):
//!   fences, walls and steps stop them exactly as they stop the animals. Indoors, in a car or away, the body is
//!   parked and the person follows the plan's spot.
//! * **Senses** (`senses`): a view with a sharp centre, a near periphery and a far periphery that only catches
//!   movement; distance, light (daylight, dusk, streetlamps, lit windows), the animal's size and how it moves; cover
//!   between (the cover-height grid: board fences, hedges, cars, sheds hide an animal, see-through fences do not).
//!   Hearing: every noise has a radius scaled by the listener's hearing and muffled indoors. Smell: dogs and cats
//!   smell an animal within their smell range.
//! * **Reactions** (`run`): sight and sound raise awareness of each animal (faster for a watchful person, and after
//!   a chase, and as the neighbourhood's vigilance rises); noticed, they look; spotted, a territorial person or a dog
//!   gives chase, a mild one shoos from where they stand; a loud noise sends a curious person to look; afterwards
//!   they go back to the plan and stay on edge for a while. Caught: the player is captured (`survival`).
//! * **Things** people own (pots with seeds, beds, bins, compost, chairs) and what an animal can do to them, each with
//!   its own sound and time ([`JobKind`]): eat the seeds or the plant, dig up a bed (diggers only), lift a bin's lid
//!   (only an animal that opens lids) or tip it over and rummage in it, rummage in the compost or the scraps on a
//!   barbecue, empty a pet's bowl, knock a pot, a chair or a bowl over. A dug bed, a tipped bin and a rummaged compost heap leave a mess; a person who later sees it reports it.
//! * **Memory and defences** (`defence`): incidents per household (an animal seen in the garden, a mess found) climb
//!   a ladder of defences, and every defence does something: a bungee cord or a brick keeps a bin shut, mesh keeps
//!   diggers out of the beds, a motion-sensor light floods the yard when an animal moves at night, a trap catches an
//!   animal that stays at a job in that garden.
//!
//! No randomness after the plan: the same inputs give the same people.

use std::collections::BTreeMap;

use crate::core::hash::{Hasher, StateHash};
use crate::core::ids::EntityId;
use crate::map::{MapData, Vec2};
use crate::motion::{AgeStage, Driver, Individual, Traits};
use crate::species::Ability;
use crate::world::{Body, Shared};

pub mod defence;
pub mod grid;
pub mod nav;
pub mod plan;
mod run;
pub mod senses;

pub use grid::{WalkGrid, CELL_M};
pub use plan::*;
pub use run::{step_humans, ChaseEnd, PeopleEvent, Reaction, BARK_NOISE_M, CATCH_M, CHATTER_NOISE_M, EAT_NOISE_M, KNOCK_NOISE_M, NOTICE, REACH_M, REACH_Z_M, SEED_S, SPOT};
pub use senses::{Motion, Sighting};

pub(crate) fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// Out of doors on the map.
    Outside,
    /// In their home (not visible, hears muffled noise).
    Indoors,
    /// Off the map (work, school, in a car on the road); perceives nothing here.
    Away,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Unaware,
    Curious,
    Searching,
    Chasing,
}

/// Readable signal of what a person or pet is doing; the client draws these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tell {
    None,
    /// Stopped and turned toward something.
    Startled,
    /// Walking over to look, or looking round.
    Looking,
    /// Shouting and running.
    Shouting,
    /// Pet's ears pricked.
    EarsUp,
    /// Pet nose down, sniffing.
    Sniffing,
    Barking,
    Hissing,
}

impl Tell {
    /// Short glyph for a floating marker.
    pub fn glyph(self) -> &'static str {
        match self {
            Tell::None => "",
            Tell::Startled | Tell::EarsUp => "?",
            Tell::Looking | Tell::Sniffing => "??",
            Tell::Shouting | Tell::Barking | Tell::Hissing => "!",
        }
    }
    /// Hand-written style note for the UI.
    pub fn note(self) -> &'static str {
        match self {
            Tell::None => "",
            Tell::Startled => "what was that?",
            Tell::Looking => "going to look",
            Tell::Shouting => "HEY! You there!",
            Tell::EarsUp => "ears up",
            Tell::Sniffing => "nose down, sniffing",
            Tell::Barking => "barking",
            Tell::Hissing => "hissing",
        }
    }
}

/// Where a person is, as the client draws them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Posture {
    Standing,
    Sitting { seat: u32 },
    InCar { car: u32 },
    Away,
}

/// What a person or pet makes of each animal: awareness, and how it is reacting.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mind {
    pub alert: Alert,
    /// Awareness of each animal, 0.. (noticed at [`NOTICE`], spotted at [`SPOT`]).
    pub awareness: BTreeMap<EntityId, f32>,
    pub(crate) unseen_s: BTreeMap<EntityId, f32>,
    /// Having dealt with an animal (caught or shooed it), they leave it be until this tick.
    pub(crate) done_with: BTreeMap<EntityId, u64>,
}

impl Default for Alert {
    fn default() -> Alert {
        Alert::Unaware
    }
}

impl Mind {
    pub fn awareness_of(&self, id: EntityId) -> f32 {
        self.awareness.get(&id).copied().unwrap_or(0.0)
    }
}

/// How a person or pet is getting on with their plan at run time.
#[derive(Clone, Debug, PartialEq)]
pub struct Life {
    pub posture: Posture,
    /// The building they are inside, if any.
    pub inside: Option<u32>,
    pub facing: Vec2,
    /// Head turned from the body, degrees (+ = left).
    pub head_deg: f32,
    pub act: usize,
    pub(crate) act_began: Option<u64>,
    pub(crate) seg: usize,
    pub(crate) act_t: f32,
    /// The plan's week repeats: how many times it has wrapped.
    pub(crate) lap: u32,
    pub reaction: Reaction,
    /// Where the reaction took them from (the plan's spot).
    pub(crate) anchor: Vec2,
    /// Metres per second over the last tick (for the walk cycle).
    pub speed: f32,
    pub(crate) rise_left: f32,
    pub(crate) vigilant_until: u64,
    pub(crate) heard_at: u64,
    /// Shouting (a person) or barking/hissing (a pet) this tick, for the client's sound.
    pub shouting: bool,
    pub tell: Tell,
    /// Seconds the body has made no headway toward where it is walking.
    pub(crate) stuck_s: f32,
    pub(crate) last_d: f32,
}

impl Life {
    fn new(pos: Vec2, facing: Vec2, posture: Posture, inside: Option<u32>, act: usize) -> Life {
        Life {
            posture,
            inside,
            facing: run::norm(facing),
            head_deg: 0.0,
            act,
            act_began: None,
            seg: 0,
            act_t: 0.0,
            lap: 0,
            reaction: Reaction::Routine,
            anchor: pos,
            speed: 0.0,
            rise_left: 0.0,
            vigilant_until: 0,
            heard_at: 0,
            shouting: false,
            tell: Tell::None,
            stuck_s: 0.0,
            last_d: f32::MAX,
        }
    }
}

/// A household's home, as the rest of the rules read it.
#[derive(Clone, Debug, PartialEq)]
pub struct Household {
    /// Index into `MapData::buildings`: the home.
    pub building: usize,
    /// Index into `HumansState::plan.properties`.
    pub property: usize,
    pub center: Vec2,
    /// Outside the front door, and where the front path meets the pavement.
    pub door: Vec2,
    pub kerb: Vec2,
    /// Their bin, where it stands, and where it goes on bin day.
    pub bin_home: Option<Vec2>,
    pub bin_kerb: Option<Vec2>,
    pub bin_out: bool,
    /// The back garden (the back door, else the middle of the lot).
    pub yard: Vec2,
    /// Lights on in the house (someone home and awake after dark): lit windows light the yard.
    pub lights_on: bool,
    /// Incidents per step up the defence ladder: 1 for a territorial household, 2 for a patient one.
    pub resolve: u32,
}

impl Household {
    /// Where the bin stands now.
    pub fn bin_pos(&self) -> Option<Vec2> {
        if self.bin_out {
            self.bin_kerb.or(self.bin_home)
        } else {
            self.bin_home
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Human {
    pub id: EntityId,
    /// Index into `plan.residents`.
    pub resident: u32,
    pub household: usize,
    pub presence: Presence,
    pub mind: Mind,
    pub life: Life,
}

impl Human {
    pub fn tell(&self) -> Tell {
        self.life.tell
    }
}

pub use plan::PetKind;

#[derive(Clone, Debug, PartialEq)]
pub struct Pet {
    pub id: EntityId,
    /// Index into `plan.pets`.
    pub pet: u32,
    pub household: usize,
    pub kind: PetKind,
    pub presence: Presence,
    pub mind: Mind,
    pub life: Life,
}

impl Pet {
    pub fn tell(&self) -> Tell {
        self.life.tell
    }
}

/// Who made a noise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseSource {
    Player,
    Crew,
    Human,
    Pet,
    Other,
}

/// A sound this tick: everyone in earshot hears it next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    pub pos: Vec2,
    pub radius: f32,
    pub source: NoiseSource,
    /// The animal that made it, when one did (sound tells a listener something is there).
    pub by: Option<EntityId>,
}

/// A car of a household, where it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct CarState {
    pub pos: Vec2,
    pub heading: Vec2,
    pub speed: f32,
    pub away: bool,
    pub driver: Option<u32>,
    pub(crate) seg: usize,
}

/// A thing animals meddle with, as it is now.
#[derive(Clone, Debug, PartialEq)]
pub struct ThingState {
    pub seeds: u8,
    /// 1 = the whole plant, 0 = eaten to the soil.
    pub plant: f32,
    pub knocked: bool,
    /// A bin's lid off (lifted, or the bin tipped).
    pub open: bool,
    /// Left in a mess (dug, rummaged, tipped); by which species; whether the owners have found it.
    pub mess: bool,
    pub mess_by: Option<crate::species::Species>,
    pub found: bool,
    /// Food left to dig or rummage out (0..1).
    pub food: f32,
}

/// What an animal can do to a thing (besides knocking it over, which is instant).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    /// Eat the seeds in the soil, then the plant: quiet, slow, a little food.
    Eat,
    /// Dig up a raised bed (or a pot's soil, or the compost): scratchy, leaves a mess, more food. Diggers only.
    Dig,
    /// Rummage in an open or tipped bin, or the compost: rustling, leaves a mess, the most food.
    Rummage,
    /// Lift a bin's lid: a soft clunk; then it can be rummaged quietly. Only an animal that opens lids.
    Lift,
}

impl JobKind {
    /// The word used in action logs.
    pub fn word(self) -> &'static str {
        match self {
            JobKind::Eat => "eat",
            JobKind::Dig => "dig",
            JobKind::Rummage => "rummage",
            JobKind::Lift => "lift",
        }
    }
    pub fn parse(s: &str) -> Option<JobKind> {
        [JobKind::Eat, JobKind::Dig, JobKind::Rummage, JobKind::Lift].into_iter().find(|k| k.word() == s)
    }
    pub fn name(self) -> &'static str {
        match self {
            JobKind::Eat => "eat",
            JobKind::Dig => "dig",
            JobKind::Rummage => "rummage",
            JobKind::Lift => "lift the lid",
        }
    }
    /// Seconds it takes, the noise it makes (radius, metres) and how often, and the food it gives (hunger taken
    /// off). Eating goes seed by seed instead (`SEED_S`).
    pub fn profile(self) -> (f32, f32, f32, f32) {
        match self {
            JobKind::Eat => (0.0, EAT_NOISE_M, 0.5, 0.0),
            JobKind::Dig => (6.0, 3.0, 0.8, 0.15),
            JobKind::Rummage => (8.0, 4.0, 1.0, 0.3),
            JobKind::Lift => (2.0, 2.0, 2.0, 0.0),
        }
    }
}

/// An animal at work on a thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EatJob {
    pub thing: u32,
    pub kind: JobKind,
    pub at: Vec2,
    pub(crate) t: f32,
    pub(crate) noise_t: f32,
}

#[derive(Clone, Debug, Default)]
pub struct HumansState {
    pub plan: TownPlan,
    pub households: Vec<Household>,
    pub humans: Vec<Human>,
    pub pets: Vec<Pet>,
    pub cars: Vec<CarState>,
    /// Garage doors: how open (0..1) and which way they are going.
    pub doors: Vec<(f32, f32)>,
    pub things: Vec<ThingState>,
    /// Which animal is eating what.
    pub eating: BTreeMap<EntityId, EatJob>,
    /// Noises made this tick (heard at the next step).
    pub noises: Vec<Noise>,
    /// Neighbourhood vigilance (0..): raised by captures, multiplies how fast awareness builds.
    pub vigilance: f32,
    /// Where the player last was (used by the capture rules).
    pub prev_player: Option<Vec2>,
    pub memory: defence::Memory,
    pub defences: defence::Defences,
    /// Every people event so far, with its tick (the client's log and the checks read it).
    pub events: Vec<(u64, PeopleEvent)>,
    /// The player knows how to freeze (the `FreezeStill` trick): set by the sim each tick.
    pub player_freezes: bool,
    /// Motion-sensor lights tripped: (where, lit until tick).
    pub lit: Vec<(Vec2, u64)>,
    /// Times a walker's body made no headway for 3 s and was set down at its next waypoint instead: a count of
    /// places the plan's paths and the bodies disagree (the checks report it; it should stay near 0).
    pub stuck_fallbacks: u32,
    /// Seconds since the plan started.
    pub(crate) plan_tick: u64,
}

impl Default for TownPlan {
    fn default() -> TownPlan {
        TownPlan {
            calendar: Calendar { year: 2026, day_of_year: 1, weekday: 1, start_s: 0, season: Season::Spring },
            latitude: 0.0,
            longitude: 0.0,
            daylight: Vec::new(),
            properties: Vec::new(),
            things: Vec::new(),
            households: Vec::new(),
            residents: Vec::new(),
            pets: Vec::new(),
            cars: Vec::new(),
            garage_doors: Vec::new(),
            lamps: Vec::new(),
            grid: WalkGrid::default(),
            notes: Vec::new(),
        }
    }
}

/// A person's body: about 40 cm front to back, steps up a kerb or a stair (not a fence), fits through a gate,
/// cannot climb, does not jump.
pub fn person_traits(r: &Resident) -> Traits {
    let child = r.age < 13;
    Traits {
        length_cm: if child { 30.0 } else { 40.0 },
        mass_kg: if child { 30.0 } else { 75.0 },
        girth_mult: 1.0,
        lean: 1.0,
        vigor: 1.0,
        squeeze_cm: if child { 30.0 } else { 45.0 },
        // Hop reach 0.6 m: a 0.3 m step up.
        take_off_ms: 2.5,
        run_up_ms: 0.0,
        walk_ms: r.walk_mps,
        run_ms: r.run_mps,
        abilities: vec![Ability::Squeeze],
    }
}

/// A pet's body. Cats climb; dogs do not.
pub fn pet_traits(p: &Pet0) -> Traits {
    let cat = p.kind == PetKind::Cat;
    Traits {
        length_cm: p.length_m * 100.0,
        mass_kg: if cat { 4.5 } else { 20.0 * (p.length_m / 0.8).powi(3) },
        girth_mult: 1.0,
        lean: 1.0,
        vigor: 1.0,
        squeeze_cm: if cat { 10.0 } else { 25.0 * p.length_m / 0.8 },
        take_off_ms: if cat { 4.5 } else { 3.5 },
        run_up_ms: 1.0,
        walk_ms: p.walk_mps,
        run_ms: p.run_mps,
        abilities: if cat { vec![Ability::Climb, Ability::Squeeze] } else { vec![Ability::Squeeze] },
    }
}

/// The plan's pet (named apart from the run-time [`Pet`]).
pub type Pet0 = plan::PetPlan;

impl HumansState {
    /// Everyone in the plan, in their homes or where the plan has them at the start, with bodies on `shared.movers`.
    pub fn populate(map: &MapData, plan: TownPlan, shared: &mut Shared) -> HumansState {
        let mut st = HumansState { plan, ..Default::default() };
        let plan = &st.plan;
        // Households: one per planned household, keyed by its property.
        for hh in &plan.households {
            let prop = &plan.properties[hh.property as usize];
            let b = &map.buildings[prop.home as usize];
            let center = nav::centroid(&b.footprint);
            let bin = prop.things.iter().map(|&t| &plan.things[t as usize]).find(|t| t.kind == ThingKind::TrashCan).map(|t| t.pos);
            let yard = prop.back_door.unwrap_or_else(|| nav::centroid(&prop.outline));
            let territorial = if hh.residents.is_empty() {
                0.5
            } else {
                hh.residents.iter().map(|&r| plan.residents[r as usize].tendencies.territorial).sum::<f32>() / hh.residents.len() as f32
            };
            st.households.push(Household {
                building: prop.home as usize,
                property: hh.property as usize,
                center,
                door: prop.front_door,
                kerb: prop.kerb,
                bin_home: bin,
                bin_kerb: bin.map(|_| prop.kerb),
                bin_out: false,
                yard,
                lights_on: false,
                resolve: if territorial > 0.55 { 1 } else { 2 },
            });
        }
        let world = shared.movers.world.clone();
        for (i, r) in plan.residents.iter().enumerate() {
            let id = shared.ids.alloc();
            let posture = match r.start_posture {
                StartPosture::Standing => Posture::Standing,
                StartPosture::Sitting { seat } => Posture::Sitting { seat },
                StartPosture::InCar { car } => Posture::InCar { car },
                StartPosture::Away => Posture::Away,
            };
            let who = Individual { name: r.name.clone(), species: "human".into(), age: if r.age < 13 { AgeStage::Juvenile } else { AgeStage::Adult }, bcs: 5, seed: i as u64, size: Some(1.0) };
            let traits = person_traits(r);
            shared.bodies.insert(id, Body::at(r.start_pos, run::norm(r.start_facing)));
            if let Ok(mut d) = Driver::with_traits(world.clone(), who.clone(), traits.clone(), r.start_pos).or_else(|_| Driver::with_traits(world.clone(), who, traits, map.spawn)) {
                d.quiet = true;
                shared.movers.drivers.insert(id, d);
            }
            let life = Life::new(r.start_pos, r.start_facing, posture, r.start_inside, r.start_act);
            let presence = run::presence_of(&life);
            if presence != Presence::Outside || matches!(posture, Posture::Sitting { .. }) {
                shared.movers.park(id);
            }
            st.humans.push(Human { id, resident: i as u32, household: r.household as usize, presence, mind: Mind::default(), life });
        }
        for (i, p) in plan.pets.iter().enumerate() {
            let id = shared.ids.alloc();
            let who = Individual { name: p.name.clone(), species: p.kind.name().into(), age: AgeStage::Adult, bcs: 5, seed: 1000 + i as u64, size: Some(1.0) };
            let traits = pet_traits(p);
            shared.bodies.insert(id, Body::at(p.start_pos, run::norm(p.start_facing)));
            if let Ok(mut d) = Driver::with_traits(world.clone(), who.clone(), traits.clone(), p.start_pos).or_else(|_| Driver::with_traits(world.clone(), who, traits, map.spawn)) {
                d.quiet = true;
                shared.movers.drivers.insert(id, d);
            }
            let life = Life::new(p.start_pos, p.start_facing, Posture::Standing, p.start_inside, p.start_act);
            let presence = run::presence_of(&life);
            if presence != Presence::Outside {
                shared.movers.park(id);
            }
            st.pets.push(Pet { id, pet: i as u32, household: p.household as usize, kind: p.kind, presence, mind: Mind::default(), life });
        }
        let plan = &st.plan;
        st.cars = plan.cars.iter().map(|c| CarState { pos: c.parking.pos(), heading: run::norm(c.parking.heading()), speed: 0.0, away: false, driver: None, seg: 0 }).collect();
        for (i, r) in plan.residents.iter().enumerate() {
            match r.start_posture {
                StartPosture::InCar { car } => st.cars[car as usize].driver = Some(i as u32),
                StartPosture::Away => {
                    if let Some(c) = r.car {
                        if matches!(r.plan.get(r.start_act).map(|a| &a.kind), Some(ActKind::Away)) {
                            st.cars[c as usize].away = true;
                        }
                    }
                }
                _ => {}
            }
        }
        st.doors = plan.garage_doors.iter().map(|_| (0.0, 0.0)).collect();
        st.things = plan
            .things
            .iter()
            .map(|t| ThingState {
                seeds: t.seeds,
                plant: if t.growing == Growing::Nothing { 0.0 } else { 1.0 },
                knocked: false,
                open: false,
                mess: false,
                mess_by: None,
                found: false,
                food: match t.kind {
                    ThingKind::TrashCan | ThingKind::Dumpster | ThingKind::Compost => 1.0,
                    ThingKind::RaisedBed | ThingKind::Pot => 0.6,
                    ThingKind::PetBowl => 0.5,
                    ThingKind::Bbq => 0.4,
                    _ => 0.0,
                },
            })
            .collect();
        st
    }

    /// Record a noise for listeners to hear on the next step. Errors on a non-positive or non-finite radius
    /// or position so callers cannot silently emit noise that does nothing.
    pub fn emit_noise(&mut self, pos: Vec2, radius: f32, source: NoiseSource) -> Result<(), crate::core::SimError> {
        self.emit_noise_by(pos, radius, source, None)
    }

    /// A noise an animal made (its listeners learn something is there).
    pub fn emit_noise_by(&mut self, pos: Vec2, radius: f32, source: NoiseSource, by: Option<EntityId>) -> Result<(), crate::core::SimError> {
        if !(radius.is_finite() && radius > 0.0 && pos.x.is_finite() && pos.y.is_finite()) {
            return Err(crate::core::SimError::InvalidCommand(format!("bad noise at {pos:?} radius {radius}")));
        }
        self.noises.push(Noise { pos, radius, source, by });
        Ok(())
    }

    /// Seconds since the plan started.
    pub fn plan_s(&self) -> f32 {
        self.plan_tick as f32 * crate::DT
    }

    /// Light at `p` now (`clock_s`: seconds after local midnight): daylight, dusk, streetlamps and lit windows.
    pub fn light(&self, map: &MapData, clock_s: u32, p: Vec2) -> f32 {
        let day = self.plan.daylight_on(self.plan_tick as u32 / (crate::TICKS_PER_SECOND * 86_400));
        let mut l = senses::light_at(day, clock_s, &self.plan.lamps, p);
        // A tripped motion-sensor light floods its yard.
        if self.lit.iter().any(|(at, _)| dist(*at, p) <= senses::MOTION_LIGHT_M) {
            l = l.max(0.95);
        }
        if l < 0.6 {
            for h in self.households.iter().filter(|h| h.lights_on) {
                let b = &map.buildings[h.building];
                let d = nav::nearest_on_polyline(p, &b.footprint, true).map_or(f32::MAX, |q| dist(p, q));
                if d < senses::WINDOW_LIGHT_M {
                    l = l.max(senses::WINDOW_LIGHT * (1.0 - d / senses::WINDOW_LIGHT_M));
                }
            }
        }
        l
    }

    /// Put everyone where their plan has them `elapsed_s` seconds after the start (the start of a run and after
    /// sleeping through the inactive hours).
    pub fn settle(&mut self, shared: &mut Shared, elapsed_s: u32) {
        run::settle(self, shared, elapsed_s);
    }

    /// Who is chasing `who`, if anyone (a person or a pet).
    pub fn chased_by(&self, who: EntityId) -> Option<EntityId> {
        self.humans
            .iter()
            .find(|h| matches!(h.life.reaction, Reaction::Chase { target, .. } if target == who))
            .map(|h| h.id)
            .or_else(|| self.pets.iter().find(|p| matches!(p.life.reaction, Reaction::Chase { target, .. } if target == who)).map(|p| p.id))
    }

    /// Everyone (people and pets) chasing `who`.
    pub fn chasers_of(&self, who: EntityId) -> Vec<EntityId> {
        self.humans
            .iter()
            .filter(|h| matches!(h.life.reaction, Reaction::Chase { target, .. } if target == who))
            .map(|h| h.id)
            .chain(self.pets.iter().filter(|p| matches!(p.life.reaction, Reaction::Chase { target, .. } if target == who)).map(|p| p.id))
            .collect()
    }

    /// Whether `who` is eating, and from which thing.
    pub fn eating(&self, who: EntityId) -> Option<u32> {
        self.eating.get(&who).map(|j| j.thing)
    }

    /// The things an animal at `p` could reach (eat from or knock over), nearest first.
    pub fn things_in_reach(&self, p: Vec2) -> Vec<u32> {
        let mut v: Vec<(f32, u32)> = self
            .plan
            .things
            .iter()
            .enumerate()
            .map(|(i, t)| (dist(p, t.pos) - t.radius_m, i as u32))
            .filter(|(d, _)| *d <= run::REACH_M)
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        v.into_iter().map(|(_, i)| i).collect()
    }

    /// Events journaled since tick `from`.
    pub fn events_since(&self, from: u64) -> impl Iterator<Item = &(u64, PeopleEvent)> {
        let i = self.events.partition_point(|(t, _)| *t < from);
        self.events[i..].iter()
    }

    /// Eyes of person `h`: where, how high, which way they look.
    pub fn eye(&self, shared: &Shared, h: usize) -> (Vec2, f32, Vec2) {
        let p = &self.humans[h];
        let height = self.plan.residents[p.resident as usize].height_m;
        let z = match p.life.posture {
            Posture::Sitting { .. } => height * 0.68,
            _ => height * 0.93,
        };
        let (s, c) = p.life.head_deg.to_radians().sin_cos();
        let f = p.life.facing;
        let pos = shared.bodies.get(&p.id).map_or(Vec2::new(0.0, 0.0), |b| b.pos);
        (pos, z, Vec2::new(f.x * c - f.y * s, f.x * s + f.y * c))
    }
}

/// A hash of everything in a plan that the sim reads: a replay given another plan stops at once.
pub fn plan_hash(plan: &TownPlan) -> u64 {
    let mut h = Hasher::new();
    h.write_u32(plan.calendar.start_s);
    h.write_u32(plan.calendar.day_of_year as u32);
    h.write_u64(plan.residents.len() as u64);
    for r in &plan.residents {
        h.write_u32(r.property);
        h.write_f32(r.start_pos.x);
        h.write_f32(r.start_pos.y);
        h.write_u64(r.plan.len() as u64);
        for a in &r.plan {
            h.write_u32(a.at_s);
        }
    }
    h.write_u64(plan.pets.len() as u64);
    for p in &plan.pets {
        h.write_f32(p.start_pos.x);
        h.write_u64(p.plan.len() as u64);
    }
    h.write_u64(plan.things.len() as u64);
    for t in &plan.things {
        h.write_f32(t.pos.x);
        h.write_f32(t.pos.y);
        h.write_u8(t.seeds);
    }
    h.write_u64(plan.grid.blocked.len() as u64);
    for b in &plan.grid.blocked {
        h.write_u64(*b);
    }
    h.finish()
}

impl StateHash for HumansState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u64(self.plan_tick);
        let life = |h: &mut Hasher, l: &Life, m: &Mind| {
            h.write_u64(l.act as u64);
            h.write_u32(l.lap);
            h.write_u64(l.seg as u64);
            h.write_f32(l.facing.x);
            h.write_f32(l.facing.y);
            h.write_f32(l.head_deg);
            h.write_u8(match l.reaction {
                Reaction::Routine => 0,
                Reaction::Look { .. } => 1,
                Reaction::Investigate { .. } => 2,
                Reaction::Chase { .. } => 3,
                Reaction::Shoo { .. } => 4,
                Reaction::Return { .. } => 5,
            });
            h.write_u8(match l.posture {
                Posture::Standing => 0,
                Posture::Sitting { .. } => 1,
                Posture::InCar { .. } => 2,
                Posture::Away => 3,
            });
            h.write_u64(m.awareness.len() as u64);
            for (k, v) in &m.awareness {
                k.hash_into(h);
                h.write_f32(*v);
            }
        };
        h.write_u64(self.humans.len() as u64);
        for p in &self.humans {
            p.id.hash_into(h);
            life(h, &p.life, &p.mind);
        }
        h.write_u64(self.pets.len() as u64);
        for p in &self.pets {
            p.id.hash_into(h);
            life(h, &p.life, &p.mind);
        }
        for c in &self.cars {
            h.write_f32(c.pos.x);
            h.write_f32(c.pos.y);
            h.write_u8(c.away as u8);
        }
        for d in &self.doors {
            h.write_f32(d.0);
        }
        for t in &self.things {
            h.write_u8(t.seeds);
            h.write_f32(t.plant);
            h.write_u8(t.knocked as u8);
            h.write_u8(t.open as u8 | (t.mess as u8) << 1 | (t.found as u8) << 2);
            h.write_f32(t.food);
        }
        h.write_u64(self.lit.len() as u64);
        for hh in &self.households {
            h.write_u8(hh.bin_out as u8);
            h.write_u8(hh.lights_on as u8);
        }
        h.write_f32(self.vigilance);
        h.write_u64(self.events.len() as u64);
        defence::hash_into(self, h);
    }
}
