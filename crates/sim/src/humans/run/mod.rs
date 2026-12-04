use crate::core::ids::EntityId;
use crate::core::{Event, EventKind, TICKS_PER_SECOND};
use crate::map::{MapData, Vec2};
use crate::world::Shared;

use super::plan::{PetKind, Reflexes};
use super::senses::Motion;
use super::{Alert, HumansState, JobKind, Life, Mind, Presence, Tell};

mod ai;
mod schedule;
mod things;

pub(crate) use ai::{clear_between, player_greet, player_spray, player_swipe, player_threaten};
pub(crate) use schedule::{presence_of, settle};
pub(super) use schedule::standing_height;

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
pub const TRAP_S: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrikeStage {
    Windup,
    Lunge,
    Recover,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reaction {
    Routine,
    Look { at: Vec2, until: u64 },
    Investigate { at: Vec2, path: Vec<Vec2>, arrived: Option<u64> },
    Chase { target: EntityId, began: u64, origin: Vec2, last_seen: u64, last_pos: Vec2, path: Vec<Vec2>, replan: u64 },
    Shoo { at: Vec2, until: u64, target: EntityId },
    Stalk { target: EntityId, until: u64, side: f32 },
    Posture { target: EntityId, until: u64, side: f32, cycles: u8 },
    Strike { target: EntityId, dir: Vec2, stage: StrikeStage, until: u64, hit: bool },
    Flee { from: Vec2, until: u64 },
    Feed { pos: Vec2, until: u64, eating: bool },
    Greet { target: EntityId, until: u64 },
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
    PetTelegraph { who: EntityId, target: EntityId, dir: Vec2 },
    PetLunge { who: EntityId, target: EntityId, dir: Vec2 },
    PetStruck { who: EntityId, target: EntityId, heavy: bool },
    PetWhiffed { who: EntityId, target: EntityId },
    PetHit { who: EntityId, counter: bool, fled: bool },
    PetQuilled { who: EntityId },
    PetSprayed { who: EntityId },
    PetLostInterest { who: EntityId },
    PetFled { who: EntityId },
    PetFed { who: EntityId },
    PetGreeted { who: EntityId },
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
    CameraSpotted { camera: u32, animal: EntityId },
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

pub(crate) fn norm(v: Vec2) -> Vec2 {
    let l = v.len();
    if l < 1e-5 { Vec2::new(1.0, 0.0) } else { v / l }
}

fn rotate_deg(v: Vec2, deg: f32) -> Vec2 { v.rot(deg.to_radians()) }
fn signed_deg(a: Vec2, b: Vec2) -> f32 { a.cross(b).atan2(a.dot(b)).to_degrees() }
fn secs(s: f32) -> u64 { (s * TICKS_PER_SECOND as f32) as u64 }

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

fn life(st: &HumansState, w: Who) -> &Life { match w { Who::Person(i) => &st.humans[i].life, Who::Pet(i) => &st.pets[i].life } }
fn life_mut(st: &mut HumansState, w: Who) -> &mut Life { match w { Who::Person(i) => &mut st.humans[i].life, Who::Pet(i) => &mut st.pets[i].life } }
fn mind(st: &HumansState, w: Who) -> &Mind { match w { Who::Person(i) => &st.humans[i].mind, Who::Pet(i) => &st.pets[i].mind } }
fn mind_mut(st: &mut HumansState, w: Who) -> &mut Mind { match w { Who::Person(i) => &mut st.humans[i].mind, Who::Pet(i) => &mut st.pets[i].mind } }
fn set_presence(st: &mut HumansState, w: Who, p: Presence) { match w { Who::Person(i) => st.humans[i].presence = p, Who::Pet(i) => st.pets[i].presence = p } }
fn plan_acts(st: &HumansState, w: Who) -> &[super::plan::Act] {
    match w {
        Who::Person(i) => &st.plan.residents[st.humans[i].resident as usize].plan,
        Who::Pet(i) => &st.plan.pets[st.pets[i].pet as usize].plan,
    }
}
fn pos_of(shared: &Shared, id: EntityId) -> Vec2 { shared.bodies.get(&id).map_or(Vec2::ZERO, |b| b.pos) }
fn say(st: &mut HumansState, tick: u64, e: PeopleEvent) { st.events.push((tick, e)); }

pub fn step_humans(st: &mut HumansState, shared: &mut Shared, map: &MapData) {
    st.plan_tick += 1;
    let tick = shared.tick;
    let clock_s = shared.clock.seconds_of_day();
    let animals = ai::animals(st, shared);
    let mut noises = std::mem::take(&mut st.noises);
    for a in &animals {
        let r = a.motion.noise_m() * super::senses::surface_noise(map, a.pos);
        if r > 0.0 {
            noises.push(super::Noise { pos: a.pos, radius: r, source: if a.player { super::NoiseSource::Player } else { super::NoiseSource::Crew }, by: Some(a.id) });
        }
    }
    let mut trapped = Vec::new();
    things::step_eating(st, shared, &mut noises, &mut trapped);
    for by in trapped {
        shared.journal.push(Event { tick, kind: EventKind::PlayerCaught { by } });
    }
    things::step_doors(st, tick);
    step_traffic(st, shared, clock_s);
    things::step_lights(st, shared, &animals, clock_s);
    ai::step_cameras(st, shared, map, &animals, clock_s);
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
    let expire_before = tick.saturating_sub(secs(180.0));
    st.dropped_food.retain(|f| f.dropped_at >= expire_before);
    let order: Vec<Who> = (0..st.humans.len()).map(Who::Person).chain((0..st.pets.len()).map(Who::Pet)).collect();
    for w in order {
        life_mut(st, w).shouting = false;
        ai::perceive(st, shared, map, w, &animals, &noises, clock_s);
        ai::react(st, shared, map, w, &animals);
        if let Who::Person(i) = w {
            if st.humans[i].presence == Presence::Outside && tick % 10 == (i as u64 % 10) {
                things::find_mess(st, shared, i);
            }
        }
        let k = kind_of(st, w);
        if life(st, w).shouting {
            let at = pos_of(shared, k.id);
            let (r, src) = match k.pet {
                Some(PetKind::Dog) => (BARK_NOISE_M, super::NoiseSource::Pet),
                Some(PetKind::Cat) => (HISS_NOISE_M, super::NoiseSource::Pet),
                None => (SHOUT_NOISE_M, super::NoiseSource::Human),
            };
            st.noises.push(super::Noise { pos: at, radius: r, source: src, by: None });
        }
        let aware = mind(st, w).awareness.values().any(|a| *a >= NOTICE);
        let alert = match &life(st, w).reaction {
            Reaction::Chase { .. } | Reaction::Shoo { .. } | Reaction::Posture { .. } | Reaction::Strike { .. } => Alert::Chasing,
            Reaction::Investigate { .. } => Alert::Searching,
            Reaction::Look { .. } | Reaction::Stalk { .. } => Alert::Curious,
            Reaction::Flee { .. } | Reaction::Feed { .. } | Reaction::Greet { .. } => Alert::Unaware,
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
        if mind(st, w).alert != alert {
            shared.journal.push(Event { tick, kind: EventKind::AlertChanged { who: k.id, to: alert } });
        }
        mind_mut(st, w).alert = alert;
        life_mut(st, w).tell = tell;
        let p = presence_of(life(st, w));
        set_presence(st, w, p);
    }
}

fn traffic_active(v: super::plan::VehicleKind, hr: f32) -> bool {
    match v {
        super::plan::VehicleKind::DeliveryVan => (6.5..18.5).contains(&hr),
        super::plan::VehicleKind::Bus | super::plan::VehicleKind::Tram => (6.0..23.0).contains(&hr),
        super::plan::VehicleKind::Car => true,
    }
}

fn traffic_headway(f: &super::plan::TrafficFlow, hr: f32) -> f64 {
    let diurnal = if !(6.0..23.0).contains(&hr) { 3.5 } else if (7.0..9.5).contains(&hr) || (16.5..19.0).contains(&hr) { 0.65 } else { 1.0 };
    (f.headway_s * if f.vehicle == super::plan::VehicleKind::Car { diurnal } else { 1.0 }).max(8.0) as f64
}

fn place_along_route(c: &mut super::CarState, f: &super::plan::TrafficFlow, mut t_s: f64) -> bool {
    let mut p = f.route[0].p;
    for i in 1..f.route.len() {
        let q = f.route[i].p;
        let d = super::dist(p, q) as f64;
        let v = f.route[i].v_max.max(2.0) as f64;
        let seg_s = d / v;
        if t_s <= seg_s || seg_s < 1e-6 {
            let frac = if seg_s > 1e-6 { (t_s / seg_s) as f32 } else { 0.0 };
            let h = norm(q - p);
            c.pos = p.lerp(q, frac);
            c.heading = h;
            c.speed = v as f32;
            c.seg = i;
            c.away = false;
            return true;
        }
        t_s -= seg_s;
        p = q;
    }
    false
}

pub(in crate::humans) fn seed_traffic(st: &mut HumansState, clock_s: u32) {
    let hr = (clock_s % 86_400) as f32 / 3600.0;
    let now64 = st.plan_tick as f64 * crate::core::DT as f64;
    let mut on_road = [0usize; 4];
    for (c, f) in st.traffic.iter_mut().zip(&st.plan.traffic) {
        c.away = true;
        c.speed = 0.0;
        if f.route.len() < 2 || f.headway_s <= 0.0 || !traffic_active(f.vehicle, hr) {
            continue;
        }
        let hw = traffic_headway(f, hr);
        let age = (now64 + f.phase_s as f64).rem_euclid(hw);
        if place_along_route(c, f, age) {
            on_road[f.vehicle as usize] += 1;
        }
    }
    for (i, (c, f)) in st.traffic.iter_mut().zip(&st.plan.traffic).enumerate() {
        if !c.away || f.route.len() < 2 || f.headway_s <= 0.0 || !traffic_active(f.vehicle, hr) {
            continue;
        }
        let want = if f.vehicle == super::plan::VehicleKind::Car { 2 } else { 1 };
        if on_road[f.vehicle as usize] >= want {
            continue;
        }
        let route_s: f64 = f.route.windows(2).map(|w| super::dist(w[0].p, w[1].p) as f64 / w[1].v_max.max(2.0) as f64).sum();
        if route_s > 0.5 {
            let frac = match f.vehicle {
                super::plan::VehicleKind::DeliveryVan => 0.14,
                super::plan::VehicleKind::Bus | super::plan::VehicleKind::Tram => 0.28,
                super::plan::VehicleKind::Car => 0.42 + 0.14 * (i % 3) as f64,
            };
            if place_along_route(c, f, route_s * frac) {
                on_road[f.vehicle as usize] += 1;
            }
        }
    }
}

fn step_traffic(st: &mut HumansState, shared: &Shared, clock_s: u32) {
    let dt = crate::core::DT;
    let hr = (clock_s % 86_400) as f32 / 3600.0;
    for (c, f) in st.traffic.iter_mut().zip(&st.plan.traffic) {
        if f.route.len() < 2 || f.headway_s <= 0.0 {
            c.away = true;
            continue;
        }
        let active = traffic_active(f.vehicle, hr);
        let hw = traffic_headway(f, hr);
        if c.away {
            if !active {
                continue;
            }
            let now64 = st.plan_tick as f64 * dt as f64;
            let prev64 = (st.plan_tick.saturating_sub(1)) as f64 * dt as f64;
            let ph = f.phase_s as f64;
            if ((now64 + ph) / hw).floor() > ((prev64 + ph) / hw).floor() {
                c.pos = f.route[0].p;
                c.heading = norm(f.route[1].p - f.route[0].p);
                c.speed = f.route[0].v_max.max(2.0);
                c.seg = 1;
                c.away = false;
            }
            continue;
        }
        let (half, long) = (f.width_m * 0.5, f.length_m * 0.5);
        let room = shared.movers.in_road(c.pos, c.heading, half, long + ROAD_LOOK_M).map(|s| (s - long - ROAD_STOP_M).max(0.0));
        let tgt = f.route[c.seg];
        let v_cap = tgt.v_max.max(2.0);
        let want = room.map_or(v_cap, |r| v_cap.min((2.0 * 2.5 * r).sqrt()));
        c.speed = if c.speed < want { (c.speed + 2.5 * dt).min(want) } else { (c.speed - 4.0 * dt).max(want) };
        let mut step = c.speed * dt;
        while step > 0.0 && c.seg < f.route.len() {
            let q = f.route[c.seg].p;
            let d = super::dist(c.pos, q);
            if d <= step {
                step -= d;
                if d > 1e-4 { c.heading = norm(q - c.pos); }
                c.pos = q;
                c.seg += 1;
            } else {
                c.heading = norm(q - c.pos);
                c.pos = c.pos + c.heading * step;
                step = 0.0;
            }
        }
        if c.seg >= f.route.len() {
            c.away = true;
            c.speed = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::DT;
    use crate::humans::plan::Chases;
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
            assert!(!ai::follow(&mut st, &mut world.shared, Who::Person(0), &mut path, false));
            world.shared.movers.step(&mut world.shared.bodies);
        }
        assert_eq!(world.shared.bodies[&id].pos, start);
        assert_eq!(path.len(), 1);
        assert!(st.route_replans > 0);
        assert!((world.shared.bodies[&id].z - map.walking_height(start)).abs() < 0.001);
    }
}
