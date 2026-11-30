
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Knack {
    LiftLid,
    UnhookStrap,
    TipBin,
    DigUnder,
    FreezeStill,
}

pub(crate) fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Outside,
    Indoors,
    Away,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Unaware,
    Curious,
    Searching,
    Chasing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tell {
    None,
    Startled,
    Looking,
    Shouting,
    EarsUp,
    Sniffing,
    Barking,
    Hissing,
}

impl Tell {
    pub fn glyph(self) -> &'static str {
        match self {
            Tell::None => "",
            Tell::Startled | Tell::EarsUp => "?",
            Tell::Looking | Tell::Sniffing => "??",
            Tell::Shouting | Tell::Barking | Tell::Hissing => "!",
        }
    }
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Posture {
    Standing,
    Sitting { seat: u32 },
    InCar { car: u32 },
    Away,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mind {
    pub alert: Alert,
    pub awareness: BTreeMap<EntityId, f32>,
    pub(crate) unseen_s: BTreeMap<EntityId, f32>,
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

#[derive(Clone, Debug, PartialEq)]
pub struct Life {
    pub posture: Posture,
    pub inside: Option<u32>,
    pub facing: Vec2,
    pub head_deg: f32,
    pub act: usize,
    pub(crate) act_began: Option<u64>,
    pub(crate) seg: usize,
    pub(crate) act_t: f32,
    pub(crate) lap: u32,
    pub reaction: Reaction,
    pub(crate) anchor: Vec2,
    pub speed: f32,
    pub(crate) rise_left: f32,
    pub(crate) vigilant_until: u64,
    pub(crate) heard_at: u64,
    pub shouting: bool,
    pub tell: Tell,
    pub(crate) stuck_s: f32,
    pub(crate) last_d: f32,
    pub(crate) route_goal: Option<Vec2>,
    pub(crate) route: Vec<Vec2>,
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
            route_goal: None,
            route: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Household {
    pub building: usize,
    pub property: usize,
    pub center: Vec2,
    pub door: Vec2,
    pub kerb: Vec2,
    pub bin_home: Option<Vec2>,
    pub bin_kerb: Option<Vec2>,
    pub bin_out: bool,
    pub yard: Vec2,
    pub lights_on: bool,
    pub resolve: u32,
}

impl Household {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseSource {
    Player,
    Crew,
    Human,
    Pet,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    pub pos: Vec2,
    pub radius: f32,
    pub source: NoiseSource,
    pub by: Option<EntityId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CarState {
    pub pos: Vec2,
    pub heading: Vec2,
    pub speed: f32,
    pub away: bool,
    pub driver: Option<u32>,
    pub(crate) seg: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThingState {
    pub seeds: u8,
    pub plant: f32,
    pub knocked: bool,
    pub open: bool,
    pub mess: bool,
    pub mess_by: Option<crate::species::Species>,
    pub found: bool,
    pub food: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Eat,
    Dig,
    Rummage,
    Lift,
}

impl JobKind {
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
    pub fn profile(self) -> (f32, f32, f32, f32) {
        match self {
            JobKind::Eat => (0.0, EAT_NOISE_M, 0.5, 0.0),
            JobKind::Dig => (6.0, 3.0, 0.8, 0.15),
            JobKind::Rummage => (8.0, 4.0, 1.0, 0.3),
            JobKind::Lift => (2.0, 2.0, 2.0, 0.0),
        }
    }
}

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
    pub doors: Vec<(f32, f32)>,
    pub things: Vec<ThingState>,
    pub eating: BTreeMap<EntityId, EatJob>,
    pub noises: Vec<Noise>,
    pub vigilance: f32,
    pub prev_player: Option<Vec2>,
    pub memory: defence::Memory,
    pub defences: defence::Defences,
    pub events: Vec<(u64, PeopleEvent)>,
    pub knacks: BTreeMap<EntityId, std::collections::BTreeSet<Knack>>,
    pub lit: Vec<(Vec2, u64)>,
    pub route_replans: u32,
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

const SEATED_SHARE: f32 = 0.75;
const CAR_ROOM_M: f32 = 0.15;

pub fn person_traits(r: &Resident) -> Traits {
    let child = r.age < 13;
    Traits {
        length_cm: if child { 30.0 } else { 40.0 },
        mass_kg: crate::motion::shape::PERSON_KG_M3 * r.height_m.powi(3),
        girth_mult: 1.0,
        lean: 1.0,
        vigor: 1.0,
        squeeze_cm: if child { 30.0 } else { 45.0 },
        take_off_ms: 2.5,
        run_up_ms: 0.0,
        walk_ms: r.walk_mps,
        run_ms: r.run_mps,
        abilities: vec![Ability::Squeeze],
    }
}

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

pub type Pet0 = plan::PetPlan;

impl HumansState {
    pub fn stand_in(&self, movers: &mut crate::world::Movers, bodies: &BTreeMap<EntityId, Body>, map: &MapData) {
        let car = |i: usize, out: &mut Vec<crate::map::Solid>| {
            let (c, p) = (&self.cars[i], &self.plan.cars[i]);
            crate::map::car_solids(map, crate::map::Owner::Car(i as u32), c.pos, c.heading, (p.length_m, p.width_m), p.look, out);
        };
        let mut h = Hasher::new();
        for t in &self.things {
            h.write_u8(t.knocked as u8);
        }
        for c in &self.cars {
            h.write_u8(c.away as u8 | (c.speed > 0.0) as u8 * 2);
            if c.speed <= 0.0 {
                h.write_f32(c.pos.x);
                h.write_f32(c.pos.y);
            }
        }
        movers.set_fixed(h.finish(), || {
            let mut out = Vec::new();
            for (i, t) in self.plan.things.iter().enumerate() {
                crate::map::thing_solids(i as u32, t, map.thing_base(t), self.things[i].knocked, &mut out);
            }
            (0..self.cars.len()).filter(|i| !self.cars[*i].away && self.cars[*i].speed <= 0.0).for_each(|i| car(i, &mut out));
            out
        });
        let mut moving = Vec::new();
        (0..self.cars.len()).filter(|i| !self.cars[*i].away && self.cars[*i].speed > 0.0).for_each(|i| car(i, &mut moving));
        movers.set_moving(moving);
        movers.seated = self.humans.iter().filter(|p| matches!(p.life.posture, Posture::Sitting { .. })).filter_map(|p| {
            let (r, b) = (&self.plan.residents[p.resident as usize], bodies.get(&p.id)?);
            let shape = crate::motion::Shape::of("human", &person_traits(r));
            let fit = crate::motion::shape::Fit { height: SEATED_SHARE * r.height_m, ..shape.stretched(1.0) };
            Some(crate::motion::Other { id: p.id.0, at: crate::motion::Vec3::at(b.pos, b.z), heading: 0.0, fit })
        }).collect();
    }

    pub fn populate(map: &MapData, plan: TownPlan, shared: &mut Shared) -> HumansState {
        let mut st = HumansState { plan, ..Default::default() };
        let plan = &st.plan;
        for hh in &plan.households {
            let prop = &plan.properties[hh.property as usize];
            let b = &map.buildings[prop.home as usize];
            let center = nav::centroid(&b.footprint);
            let bin = prop.things.iter().map(|&t| &plan.things[t as usize]).find(|t| t.kind == ThingKind::TrashCan).map(|t| t.pos);
            let yard = prop.back_door.unwrap_or_else(|| nav::centroid(&prop.outline));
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
                resolve: hh.resolve,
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
            shared.bodies.insert(id, Body { z: run::standing_height(map, r.start_pos, r.start_inside), ..Body::at(r.start_pos, run::norm(r.start_facing)) });
            let body = |at| Driver::with_traits(world.clone(), who.clone(), traits.clone(), at);
            if let Ok(mut d) = body(r.start_pos).or_else(|_| body(map.spawn)) {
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
            shared.bodies.insert(id, Body { z: run::standing_height(map, p.start_pos, p.start_inside), ..Body::at(p.start_pos, run::norm(p.start_facing)) });
            let body = |at| Driver::with_traits(world.clone(), who.clone(), traits.clone(), at);
            if let Ok(mut d) = body(p.start_pos).or_else(|_| body(map.spawn)) {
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
        let mut grid = plan.grid.clone();
        let parked = plan.cars.iter().filter(|c| !matches!(c.parking, Parking::Garage { .. }));
        for (c, form) in parked.map(|c| (c.parking.pos(), crate::map::Form::Rect { c: c.parking.pos(), u: run::norm(c.parking.heading()), half: Vec2::new(c.length_m * 0.5 + CAR_ROOM_M, c.width_m * 0.5 + CAR_ROOM_M) })) {
            let reach = (4.0 / CELL_M) as i64;
            let Some(mid) = grid.cell_of(c) else { continue };
            for (x, y) in (-reach..=reach).flat_map(|dy| (-reach..=reach).map(move |dx| (mid.0 as i64 + dx, mid.1 as i64 + dy))) {
                let inside = x >= 0 && y >= 0 && x < grid.w as i64 && y < grid.h as i64;
                if inside && form.covers(grid.centre((x as u32, y as u32))) {
                    grid.set_blocked((x as u32, y as u32), true);
                }
            }
        }
        if !plan.cars.is_empty() {
            grid.rebuild_components();
        }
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
        st.plan.grid = grid;
        st
    }

    pub fn emit_noise(&mut self, pos: Vec2, radius: f32, source: NoiseSource) -> Result<(), crate::core::SimError> {
        self.emit_noise_by(pos, radius, source, None)
    }

    pub fn emit_noise_by(&mut self, pos: Vec2, radius: f32, source: NoiseSource, by: Option<EntityId>) -> Result<(), crate::core::SimError> {
        if !(radius.is_finite() && radius > 0.0 && pos.x.is_finite() && pos.y.is_finite()) {
            return Err(crate::core::SimError::InvalidCommand(format!("bad noise at {pos:?} radius {radius}")));
        }
        self.noises.push(Noise { pos, radius, source, by });
        Ok(())
    }

    pub fn plan_s(&self) -> f32 {
        self.plan_tick as f32 * crate::DT
    }

    pub fn light(&self, map: &MapData, clock_s: u32, p: Vec2) -> f32 {
        let day = self.plan.daylight_on(self.plan_tick as u32 / (crate::TICKS_PER_SECOND * 86_400));
        let mut l = senses::light_at(day, clock_s, &self.plan.lamps, p);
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

    pub fn settle(&mut self, shared: &mut Shared, elapsed_s: u32) {
        run::settle(self, shared, elapsed_s);
    }

    pub fn chased_by(&self, who: EntityId) -> Option<EntityId> {
        self.humans
            .iter()
            .find(|h| matches!(h.life.reaction, Reaction::Chase { target, .. } if target == who))
            .map(|h| h.id)
            .or_else(|| self.pets.iter().find(|p| matches!(p.life.reaction, Reaction::Chase { target, .. } if target == who)).map(|p| p.id))
    }

    pub fn chasers_of(&self, who: EntityId) -> Vec<EntityId> {
        self.humans
            .iter()
            .filter(|h| matches!(h.life.reaction, Reaction::Chase { target, .. } if target == who))
            .map(|h| h.id)
            .chain(self.pets.iter().filter(|p| matches!(p.life.reaction, Reaction::Chase { target, .. } if target == who)).map(|p| p.id))
            .collect()
    }

    pub fn eating(&self, who: EntityId) -> Option<u32> {
        self.eating.get(&who).map(|j| j.thing)
    }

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

    pub fn events_since(&self, from: u64) -> impl Iterator<Item = &(u64, PeopleEvent)> {
        let i = self.events.partition_point(|(t, _)| *t < from);
        self.events[i..].iter()
    }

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

fn hash_reflexes(h: &mut Hasher, r: &Reflexes) {
    for v in [r.alert_gain, r.look_s, r.rise_s, r.investigate_m, r.investigate_s, r.reach_z_m, r.chase_lost_s, r.chase_max_s, r.chase_max_m, r.shoo_s, r.shooed_calm_s, r.caught_calm_s, r.vigilant_s, r.vigilant_gain] {
        h.write_f32(v);
    }
    h.write_u8(r.investigates as u8 | (r.investigates_from_indoors as u8) << 1);
    match r.chases {
        Chases::Never => h.write_u8(0),
        Chases::Always => h.write_u8(1),
        Chases::UpTo { length_m } => {
            h.write_u8(2);
            h.write_f32(length_m);
        }
    }
}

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
            h.write_u8(a.asleep as u8);
        }
        hash_reflexes(&mut h, &r.reflexes);
    }
    h.write_u64(plan.households.len() as u64);
    for hh in &plan.households {
        h.write_u32(hh.resolve);
        for d in &hh.defences {
            h.write_u32(d.after);
            h.write_bytes(d.defence.label().as_bytes());
        }
    }
    h.write_u64(plan.pets.len() as u64);
    for p in &plan.pets {
        h.write_f32(p.start_pos.x);
        h.write_u64(p.plan.len() as u64);
        hash_reflexes(&mut h, &p.reflexes);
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
    for (i, transition) in plan.grid.transitions.iter().enumerate() {
        h.write_u8(*transition);
        h.write_u64(plan.grid.domains[i] as u64);
        h.write_u8(plan.grid.public[i] as u8);
    }
    h.finish()
}

impl StateHash for HumansState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u64(self.plan_tick);
        h.write_u64(self.knacks.len() as u64);
        for (id, ks) in &self.knacks {
            id.hash_into(h);
            h.write_u64(ks.iter().fold(0u64, |a, k| a | 1 << *k as u64));
        }
        let life = |h: &mut Hasher, l: &Life, m: &Mind| {
            h.write_u64(l.act as u64);
            h.write_u32(l.lap);
            h.write_u64(l.seg as u64);
            h.write_f32(l.facing.x);
            h.write_f32(l.facing.y);
            h.write_f32(l.head_deg);
            h.write_u64(l.route.len() as u64);
            for p in l.route_goal.iter().chain(&l.route) { h.write_f32(p.x); h.write_f32(p.y); }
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
