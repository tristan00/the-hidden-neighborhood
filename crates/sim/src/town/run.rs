//! The town at run time: one tick is 1/20 s of real time, and a second here is a second on the clock. People carry
//! out their plans act by act; the only decisions taken here are reactions to the animals (look, investigate, chase,
//! shoo, go back), all from fixed rules.

use crate::map::Vec2;

use super::grid::WalkGrid;
use super::plan::{ActKind, DriveEnd, Parking, StartPosture as PlanPosture, TownPlan, DAY_S};
use super::senses::{hearing, light_at, sighting, Motion, Seen, SIGHT_RATE};
use super::squad::{MateGoal, MateState, Order};

pub const TICKS_PER_SECOND: u32 = 20;
pub const DT: f32 = 1.0 / TICKS_PER_SECOND as f32;
/// Animals the town follows at once: the player and the squad.
pub const MAX_CRITTERS: usize = 4;

/// Awareness at which a person turns to look, and at which they have seen the animal for what it is.
pub const NOTICE: f32 = 0.35;
pub const SPOT: f32 = 1.0;
/// A chaser this close to an animal on the ground has caught it.
pub const CATCH_M: f32 = 0.75;
/// Above this (feet above the ground: a fence top, a branch) a person cannot reach an animal.
pub const REACH_Z_M: f32 = 1.4;
/// Seconds a sitting person takes to get up.
pub const RISE_S: f32 = 0.8;
/// A chase is given up after this long without seeing the animal, this long in all, or this far from where it began.
pub const CHASE_LOST_S: f32 = 3.0;
pub const CHASE_MAX_S: f32 = 14.0;
pub const CHASE_MAX_M: f32 = 28.0;
/// Seconds spent shooing (standing, arms up, shouting) after a chase.
pub const SHOO_S: f32 = 2.5;
/// After shooing an animal a person leaves it be this long.
pub const SHOOED_CALM_S: f32 = 15.0;
/// After catching an animal a person leaves it be this long (in the main game a capture ends the encounter).
pub const CAUGHT_CALM_S: f32 = 30.0;
/// Noises: eating seeds out of soil, nibbling a plant, a pot going over, a bin going over, a squirrel's alarm call,
/// a person's shout.
pub const EAT_NOISE_M: f32 = 1.0;
pub const NIBBLE_NOISE_M: f32 = 0.7;
pub const KNOCK_NOISE_M: f32 = 9.0;
pub const TIP_NOISE_M: f32 = 12.0;
pub const CHATTER_NOISE_M: f32 = 14.0;
pub const SHOUT_NOISE_M: f32 = 25.0;
/// Seconds per seed eaten.
pub const SEED_S: f32 = 0.6;
/// How far from a thing an animal may be and still eat from it or knock it, beyond the thing's radius.
pub const REACH_M: f32 = 0.6;
/// A noise this loud (radius) that a person hears sends them to look where it came from.
pub const INVESTIGATE_NOISE_M: f32 = 6.0;
/// How long after a chase people are on edge, and how much faster they notice then.
pub const VIGILANT_S: f32 = 90.0;
pub const VIGILANT_GAIN: f32 = 1.5;

/// An animal as the town sees it this tick (the client moves the bodies and reports them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Critter {
    /// 0 = the player, 1.. = squad members.
    pub id: u8,
    pub pos: Vec2,
    /// Feet above the ground below, metres.
    pub z_ground: f32,
    pub length_m: f32,
    pub height_m: f32,
    pub motion: Motion,
}

/// Something an animal does to the town.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TownCommand {
    /// Start eating the seeds (or, with none left, the plant) in a pot or bed; it goes on until they are gone, the
    /// animal moves off or `StopEating`.
    Eat { critter: u8, thing: u32 },
    StopEating { critter: u8 },
    /// Push a pot, chair or bin over.
    Knock { critter: u8, thing: u32 },
    /// A squirrel's alarm call (loud).
    Chatter { critter: u8 },
    /// An order to a squad member.
    Order { mate: u8, order: Order },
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

/// What happened, journaled by tick.
#[derive(Clone, Debug, PartialEq)]
pub enum TownEvent {
    ActStarted { resident: u32, act: usize, what: &'static str, why: String },
    Heard { resident: u32, at: Vec2, radius_m: f32 },
    Noticed { resident: u32, critter: u8 },
    Spotted { resident: u32, critter: u8 },
    Investigating { resident: u32, at: Vec2 },
    ChaseStarted { resident: u32, critter: u8 },
    ChaseEnded { resident: u32, critter: u8, why: ChaseEnd },
    Caught { resident: u32, critter: u8 },
    Shooing { resident: u32 },
    BackToRoutine { resident: u32 },
    AteSeed { critter: u8, thing: u32, left: u8 },
    Nibbled { critter: u8, thing: u32 },
    Emptied { critter: u8, thing: u32 },
    Knocked { critter: u8, thing: u32 },
    Refused { critter: u8, why: String },
    GarageOpened { door: u32 },
    GarageClosed { door: u32 },
    CarLeft { car: u32 },
    CarParked { car: u32 },
    OrderTaken { mate: u8, order: Order },
    OrderDone { mate: u8 },
}

/// Where a person is, as the client draws them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Posture {
    Standing,
    Sitting { seat: u32 },
    InCar { car: u32 },
    Away,
}

/// What a person is doing about the animals.
#[derive(Clone, Debug, PartialEq)]
pub enum Reaction {
    /// Getting on with the plan.
    Routine,
    /// Looking at where something was seen or heard, until `until`.
    Look { at: Vec2, until: u64 },
    /// Walking over to where a loud noise came from, then looking round there.
    Investigate { at: Vec2, path: Vec<Vec2>, arrived: Option<u64> },
    Chase { critter: u8, began: u64, origin: Vec2, last_seen: u64, last_pos: Vec2, path: Vec<Vec2>, replan: u64 },
    /// Arms up, shouting at `critter` (at `at`), until `until`; then they leave it be for a while.
    Shoo { at: Vec2, until: u64, critter: u8 },
    /// Walking back to where the plan had them.
    Return { path: Vec<Vec2> },
}

/// The readable state of a person's alertness (for the client's marker).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Calm,
    Curious,
    Searching,
    Chasing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResidentState {
    pub pos: Vec2,
    pub facing: Vec2,
    /// Head turned from the body, degrees (+ = left).
    pub head_deg: f32,
    pub posture: Posture,
    pub inside: Option<u32>,
    pub act: usize,
    act_began: Option<u64>,
    seg: usize,
    act_t: f32,
    pub reaction: Reaction,
    /// Where the reaction took them from (the plan's spot).
    anchor: Vec2,
    pub awareness: [f32; MAX_CRITTERS],
    unseen_s: [f32; MAX_CRITTERS],
    /// Metres per second over the last tick (for the walk cycle).
    pub speed: f32,
    rise_left: f32,
    vigilant_until: u64,
    heard_at: u64,
    /// After catching an animal a person has dealt with it: they leave it be until this tick.
    done_with: [u64; MAX_CRITTERS],
    /// Shouting this tick (for the client's sound).
    pub shouting: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CarState {
    pub pos: Vec2,
    pub heading: Vec2,
    pub speed: f32,
    pub away: bool,
    pub driver: Option<u32>,
    seg: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThingState {
    pub seeds: u8,
    /// 1 = the whole plant, 0 = eaten to the soil.
    pub plant: f32,
    pub knocked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct EatJob {
    thing: u32,
    at: Vec2,
    t: f32,
    noise_t: f32,
}

pub struct Town {
    pub plan: TownPlan,
    pub tick: u64,
    pub residents: Vec<ResidentState>,
    pub cars: Vec<CarState>,
    /// Garage doors: how open (0..1) and which way they are going.
    pub doors: Vec<(f32, f32)>,
    pub things: Vec<ThingState>,
    pub mates: Vec<MateState>,
    /// The animals last reported.
    pub critters: Vec<Critter>,
    eating: [Option<EatJob>; MAX_CRITTERS],
    /// Every event so far, with its tick.
    pub journal: Vec<(u64, TownEvent)>,
    fresh: usize,
}

fn norm(v: Vec2) -> Vec2 {
    let l = v.x.hypot(v.y);
    if l < 1e-5 {
        Vec2::new(1.0, 0.0)
    } else {
        Vec2::new(v.x / l, v.y / l)
    }
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn rotate_deg(v: Vec2, deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// Signed angle from `a` to `b`, degrees (+ = anticlockwise / left).
fn signed_deg(a: Vec2, b: Vec2) -> f32 {
    (a.x * b.y - a.y * b.x).atan2(a.x * b.x + a.y * b.y).to_degrees()
}

/// Move `pos` along `path` (consumed from the front) by up to `step` metres. Returns the new position and whether
/// the path is done.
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

impl Town {
    pub fn new(plan: TownPlan) -> Town {
        let residents = plan
            .residents
            .iter()
            .map(|r| ResidentState {
                pos: r.start_pos,
                facing: norm(r.start_facing),
                head_deg: 0.0,
                posture: match r.start_posture {
                    PlanPosture::Standing => Posture::Standing,
                    PlanPosture::Sitting { seat } => Posture::Sitting { seat },
                    PlanPosture::InCar { car } => Posture::InCar { car },
                    PlanPosture::Away => Posture::Away,
                },
                inside: r.start_inside,
                act: r.start_act,
                act_began: None,
                seg: 0,
                act_t: 0.0,
                reaction: Reaction::Routine,
                anchor: r.start_pos,
                awareness: [0.0; MAX_CRITTERS],
                unseen_s: [0.0; MAX_CRITTERS],
                speed: 0.0,
                rise_left: 0.0,
                vigilant_until: 0,
                heard_at: 0,
                done_with: [0; MAX_CRITTERS],
                shouting: false,
            })
            .collect();
        let mut cars: Vec<CarState> = plan
            .cars
            .iter()
            .map(|c| CarState { pos: c.parking.pos(), heading: norm(c.parking.heading()), speed: 0.0, away: false, driver: None, seg: 0 })
            .collect();
        for (i, r) in plan.residents.iter().enumerate() {
            match r.start_posture {
                PlanPosture::InCar { car } => cars[car as usize].driver = Some(i as u32),
                PlanPosture::Away => {
                    if let Some(c) = r.car {
                        // Away with the car (at work): the car is not on the map either.
                        if matches!(r.plan.get(r.start_act).map(|a| &a.kind), Some(ActKind::Away)) {
                            cars[c as usize].away = true;
                        }
                    }
                }
                _ => {}
            }
        }
        let doors = plan.garage_doors.iter().map(|_| (0.0, 0.0)).collect();
        let things = plan.things.iter().map(|t| ThingState { seeds: t.seeds, plant: if t.growing == super::plan::Growing::Nothing { 0.0 } else { 1.0 }, knocked: false }).collect();
        Town { plan, tick: 0, residents, cars, doors, things, mates: Vec::new(), critters: Vec::new(), eating: [None; MAX_CRITTERS], journal: Vec::new(), fresh: 0 }
    }

    /// Seconds since the plan started.
    pub fn plan_s(&self) -> f32 {
        self.tick as f32 * DT
    }

    /// Seconds after local midnight of the start day (may run past one day).
    pub fn clock_s(&self) -> u32 {
        self.plan.calendar.start_s + (self.tick / TICKS_PER_SECOND as u64) as u32
    }

    /// "Sat 14:05:30, spring".
    pub fn clock_label(&self) -> String {
        let s = self.clock_s();
        let day = s / DAY_S;
        let wd = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][(self.plan.calendar.weekday_after(day) - 1) as usize];
        let t = s % DAY_S;
        format!("{wd} {:02}:{:02}:{:02}, {}", t / 3600, t / 60 % 60, t % 60, self.plan.calendar.season.name())
    }

    /// Light at `p` now.
    pub fn light(&self, p: Vec2) -> f32 {
        let s = self.clock_s();
        light_at(self.plan.daylight_on(s / DAY_S), s, &self.plan.lamps, p)
    }

    /// Add a squad member (critter id `id`, 1..) under the player's command.
    pub fn add_mate(&mut self, id: u8) {
        self.mates.push(MateState::new(id));
    }

    pub fn mate_goal(&self, id: u8) -> Option<MateGoal> {
        let m = self.mates.iter().find(|m| m.critter == id)?;
        Some(m.goal(self))
    }

    /// Events journaled since the last call.
    pub fn take_events(&mut self) -> Vec<(u64, TownEvent)> {
        let out = self.journal[self.fresh..].to_vec();
        self.fresh = self.journal.len();
        out
    }

    fn say(&mut self, e: TownEvent) {
        self.journal.push((self.tick, e));
    }

    pub fn alert(&self, r: usize) -> Alert {
        let s = &self.residents[r];
        match &s.reaction {
            Reaction::Chase { .. } | Reaction::Shoo { .. } => Alert::Chasing,
            Reaction::Investigate { .. } => Alert::Searching,
            Reaction::Look { .. } => Alert::Curious,
            _ if s.awareness.iter().any(|a| *a >= NOTICE) => Alert::Curious,
            _ => Alert::Calm,
        }
    }

    /// Where a person's eyes are and which way they look.
    pub fn eye(&self, r: usize) -> (Vec2, f32, Vec2) {
        let s = &self.residents[r];
        let h = self.plan.residents[r].height_m;
        let z = match s.posture {
            Posture::Sitting { .. } => h * 0.68,
            _ => h * 0.93,
        };
        (s.pos, z, rotate_deg(s.facing, s.head_deg))
    }

    /// Whether resident `r` is outside and about (able to see and chase).
    pub fn outdoors(&self, r: usize) -> bool {
        let s = &self.residents[r];
        s.inside.is_none() && matches!(s.posture, Posture::Standing | Posture::Sitting { .. })
    }

    /// Is any person chasing critter `c`?
    pub fn chased_by(&self, c: u8) -> Option<u32> {
        self.residents.iter().position(|s| matches!(s.reaction, Reaction::Chase { critter, .. } if critter == c)).map(|i| i as u32)
    }

    /// Advance one tick with the animals where the client put them and what they did.
    pub fn step(&mut self, critters: &[Critter], commands: &[TownCommand]) {
        self.tick += 1;
        self.critters = critters.iter().copied().filter(|c| (c.id as usize) < MAX_CRITTERS).collect();
        let mut noises: Vec<(Vec2, f32, Option<u8>)> = Vec::new();
        for c in &self.critters {
            let m = self.motion_of(c);
            if m.noise_m() > 0.0 {
                noises.push((c.pos, m.noise_m(), Some(c.id)));
            }
        }
        for cmd in commands {
            self.command(*cmd, &mut noises);
        }
        self.step_eating(&mut noises);
        self.step_mates(&mut noises);
        self.step_doors();
        for r in 0..self.residents.len() {
            self.residents[r].shouting = false;
            self.perceive(r, &noises);
            self.react(r);
            if self.residents[r].shouting {
                noises.push((self.residents[r].pos, SHOUT_NOISE_M, None));
            }
        }
    }

    /// The motion the town uses for a critter: eating overrides standing still.
    fn motion_of(&self, c: &Critter) -> Motion {
        if self.eating[c.id as usize].is_some() && matches!(c.motion, Motion::Still | Motion::Sneak) {
            Motion::Eating
        } else {
            c.motion
        }
    }

    fn critter(&self, id: u8) -> Option<Critter> {
        self.critters.iter().find(|c| c.id == id).copied()
    }

    fn command(&mut self, cmd: TownCommand, noises: &mut Vec<(Vec2, f32, Option<u8>)>) {
        match cmd {
            TownCommand::Eat { critter, thing } => {
                let Some(c) = self.critter(critter) else { return };
                let Some(t) = self.plan.things.get(thing as usize) else {
                    self.say(TownEvent::Refused { critter, why: format!("no thing {thing}") });
                    return;
                };
                let st = &self.things[thing as usize];
                let d = dist(c.pos, t.pos);
                if d > t.radius_m + REACH_M || c.z_ground > t.height_m + 0.5 {
                    let why = format!("{} is {:.1} m away", t.kind.name(), d);
                    self.say(TownEvent::Refused { critter, why });
                } else if st.seeds == 0 && st.plant <= 0.0 {
                    let why = format!("nothing left to eat in the {}", t.kind.name());
                    self.say(TownEvent::Refused { critter, why });
                } else {
                    self.eating[critter as usize] = Some(EatJob { thing, at: c.pos, t: 0.0, noise_t: 0.0 });
                }
            }
            TownCommand::StopEating { critter } => {
                if let Some(e) = self.eating.get_mut(critter as usize) {
                    *e = None;
                }
            }
            TownCommand::Knock { critter, thing } => {
                let Some(c) = self.critter(critter) else { return };
                let Some(t) = self.plan.things.get(thing as usize) else { return };
                if !t.kind.knockable() || self.things[thing as usize].knocked || dist(c.pos, t.pos) > t.radius_m + REACH_M {
                    let why = format!("cannot knock the {} over from here", t.kind.name());
                    self.say(TownEvent::Refused { critter, why });
                    return;
                }
                self.things[thing as usize].knocked = true;
                let r = if t.kind == super::plan::ThingKind::TrashCan { TIP_NOISE_M } else { KNOCK_NOISE_M };
                noises.push((t.pos, r, Some(critter)));
                self.say(TownEvent::Knocked { critter, thing });
            }
            TownCommand::Chatter { critter } => {
                if let Some(c) = self.critter(critter) {
                    noises.push((c.pos, CHATTER_NOISE_M, Some(critter)));
                }
            }
            TownCommand::Order { mate, order } => {
                if let Some(m) = self.mates.iter_mut().find(|m| m.critter == mate) {
                    m.take(order, self.tick);
                    self.say(TownEvent::OrderTaken { mate, order });
                } else {
                    self.say(TownEvent::Refused { critter: 0, why: format!("no squad member {mate}") });
                }
            }
        }
    }

    fn step_eating(&mut self, noises: &mut Vec<(Vec2, f32, Option<u8>)>) {
        for id in 0..MAX_CRITTERS {
            let Some(mut job) = self.eating[id] else { continue };
            let Some(c) = self.critter(id as u8) else {
                self.eating[id] = None;
                continue;
            };
            if dist(c.pos, job.at) > 0.5 {
                self.eating[id] = None;
                continue;
            }
            job.t += DT;
            job.noise_t += DT;
            let ti = job.thing as usize;
            let pos = self.plan.things[ti].pos;
            if job.noise_t >= 0.5 {
                job.noise_t = 0.0;
                let r = if self.things[ti].seeds > 0 { EAT_NOISE_M } else { NIBBLE_NOISE_M };
                noises.push((pos, r, Some(id as u8)));
            }
            let mut done = false;
            if self.things[ti].seeds > 0 {
                if job.t >= SEED_S {
                    job.t = 0.0;
                    self.things[ti].seeds -= 1;
                    let left = self.things[ti].seeds;
                    self.say(TownEvent::AteSeed { critter: id as u8, thing: job.thing, left });
                    if left == 0 {
                        self.say(TownEvent::Emptied { critter: id as u8, thing: job.thing });
                        done = true;
                    }
                }
            } else if self.things[ti].plant > 0.0 {
                let before = self.things[ti].plant;
                self.things[ti].plant = (before - DT / 4.0).max(0.0);
                if (before * 4.0).ceil() != (self.things[ti].plant * 4.0).ceil() {
                    self.say(TownEvent::Nibbled { critter: id as u8, thing: job.thing });
                }
                done = self.things[ti].plant <= 0.0;
            } else {
                done = true;
            }
            self.eating[id] = if done { None } else { Some(job) };
        }
    }

    /// Whether critter `id` is eating right now, and from what.
    pub fn eating(&self, id: u8) -> Option<u32> {
        self.eating.get(id as usize).copied().flatten().map(|j| j.thing)
    }

    fn step_mates(&mut self, noises: &mut Vec<(Vec2, f32, Option<u8>)>) {
        for i in 0..self.mates.len() {
            let (calls, done) = {
                let mut m = self.mates[i].clone();
                let out = m.step(self);
                self.mates[i] = m;
                out
            };
            if calls {
                if let Some(c) = self.critter(self.mates[i].critter) {
                    noises.push((c.pos, CHATTER_NOISE_M, Some(c.id)));
                }
            }
            if done {
                let mate = self.mates[i].critter;
                self.say(TownEvent::OrderDone { mate });
            }
        }
    }

    fn step_doors(&mut self) {
        for i in 0..self.doors.len() {
            let (open, target) = self.doors[i];
            let rate = DT / self.plan.garage_doors[i].open_s.max(0.5);
            let next = if target > open { (open + rate).min(target) } else { (open - rate).max(target) };
            if next != open {
                self.doors[i].0 = next;
                if next >= 1.0 && open < 1.0 {
                    self.say(TownEvent::GarageOpened { door: i as u32 });
                } else if next <= 0.0 && open > 0.0 {
                    self.say(TownEvent::GarageClosed { door: i as u32 });
                }
            }
        }
    }

    /// Sights and sounds for resident `r`: awareness of each animal, and what makes them look.
    fn perceive(&mut self, r: usize, noises: &[(Vec2, f32, Option<u8>)]) {
        if matches!(self.residents[r].posture, Posture::Away | Posture::InCar { .. }) {
            self.residents[r].awareness = [0.0; MAX_CRITTERS];
            return;
        }
        let senses = self.plan.residents[r].senses;
        let indoors = self.residents[r].inside.is_some();
        let (eye, eye_z, look) = self.eye(r);
        let gain = if self.tick < self.residents[r].vigilant_until { VIGILANT_GAIN } else { 1.0 };
        let critters = self.critters.clone();
        let mut strongest: Option<(f32, u8)> = None;
        for c in &critters {
            let i = c.id as usize;
            let seen = Seen { pos: c.pos, mid_z: c.z_ground + c.height_m * 0.5, top_z: c.z_ground + c.height_m, length_m: c.length_m, motion: self.motion_of(c) };
            let s = if indoors { 0.0 } else { sighting(&self.plan.grid, &senses, eye, eye_z, look, &seen, self.light(c.pos)).strength };
            let st = &mut self.residents[r];
            if s > 0.0 {
                st.awareness[i] = (st.awareness[i] + SIGHT_RATE * s * gain * DT).min(1.5);
                st.unseen_s[i] = 0.0;
                if strongest.map_or(true, |(b, _)| s > b) {
                    strongest = Some((s, c.id));
                }
            } else {
                st.unseen_s[i] += DT;
                if st.unseen_s[i] > 1.0 {
                    st.awareness[i] = (st.awareness[i] - 0.25 * DT).max(0.0);
                }
            }
        }
        // Sounds: a noise heard makes the person look its way; a loud one sends them over to see.
        let mut loudest: Option<(f32, Vec2, f32, Option<u8>)> = None;
        for &(at, radius, who) in noises {
            let h = hearing(&senses, indoors, eye, at, radius);
            if h <= 0.0 {
                continue;
            }
            if let Some(c) = who {
                let st = &mut self.residents[r];
                // A sound tells them something is there, not what: it raises awareness only up to the noticing mark.
                let cap = NOTICE + 0.05;
                if st.awareness[c as usize] < cap {
                    st.awareness[c as usize] = (st.awareness[c as usize] + h * 0.8 * DT * if radius >= INVESTIGATE_NOISE_M { 8.0 } else { 1.0 }).min(cap);
                }
            }
            if loudest.map_or(true, |(b, ..)| h > b) {
                loudest = Some((h, at, radius, who));
            }
        }
        if let Some((_, at, radius, _)) = loudest {
            let tick = self.tick;
            if tick >= self.residents[r].heard_at + 2 * TICKS_PER_SECOND as u64 {
                self.residents[r].heard_at = tick;
                self.say(TownEvent::Heard { resident: r as u32, at, radius_m: radius });
            }
            if !indoors && matches!(self.residents[r].reaction, Reaction::Routine | Reaction::Look { .. }) {
                if radius >= INVESTIGATE_NOISE_M {
                    let from = self.residents[r].pos;
                    let path = self.plan.grid.find_path(from, at, 12.0, 8000).unwrap_or_default();
                    if !path.is_empty() && dist(from, at) <= 30.0 {
                        self.begin_reaction(r, Reaction::Investigate { at, path, arrived: None });
                        self.say(TownEvent::Investigating { resident: r as u32, at });
                    }
                } else {
                    self.begin_reaction(r, Reaction::Look { at, until: tick + 3 * TICKS_PER_SECOND as u64 });
                }
            }
        }
        if indoors {
            return;
        }
        // Thresholds: noticing turns the head; spotting means a chase (or shooing what cannot be reached).
        for c in &critters {
            if self.tick < self.residents[r].done_with[c.id as usize] {
                let st = &mut self.residents[r];
                st.awareness[c.id as usize] = st.awareness[c.id as usize].min(NOTICE * 0.9);
                continue;
            }
            let a = self.residents[r].awareness[c.id as usize];
            let chasing = matches!(self.residents[r].reaction, Reaction::Chase { .. } | Reaction::Shoo { .. });
            if a >= SPOT && !chasing {
                self.say(TownEvent::Spotted { resident: r as u32, critter: c.id });
                if c.z_ground <= REACH_Z_M && dist(c.pos, self.residents[r].pos) <= CHASE_MAX_M {
                    let tick = self.tick;
                    let origin = self.residents[r].pos;
                    self.begin_reaction(r, Reaction::Chase { critter: c.id, began: tick, origin, last_seen: tick, last_pos: c.pos, path: Vec::new(), replan: tick });
                    self.say(TownEvent::ChaseStarted { resident: r as u32, critter: c.id });
                } else {
                    let tick = self.tick;
                    self.begin_reaction(r, Reaction::Shoo { at: c.pos, until: tick + (SHOO_S * TICKS_PER_SECOND as f32) as u64, critter: c.id });
                    self.say(TownEvent::Shooing { resident: r as u32 });
                }
                return;
            }
            if a >= NOTICE && matches!(self.residents[r].reaction, Reaction::Routine) {
                self.say(TownEvent::Noticed { resident: r as u32, critter: c.id });
                let tick = self.tick;
                self.begin_reaction(r, Reaction::Look { at: c.pos, until: tick + 3 * TICKS_PER_SECOND as u64 });
            }
        }
        // While looking, keep the eyes on the strongest sighting.
        if let (Some((_, id)), Reaction::Look { at, .. }) = (strongest, &mut self.residents[r].reaction) {
            if let Some(c) = critters.iter().find(|c| c.id == id) {
                *at = c.pos;
            }
        }
    }

    fn begin_reaction(&mut self, r: usize, re: Reaction) {
        let st = &mut self.residents[r];
        if matches!(st.reaction, Reaction::Routine) {
            st.anchor = st.pos;
        }
        let needs_feet = matches!(re, Reaction::Chase { .. } | Reaction::Investigate { .. } | Reaction::Shoo { .. });
        if needs_feet {
            if let Posture::Sitting { .. } = st.posture {
                st.posture = Posture::Standing;
                st.rise_left = RISE_S;
            }
        }
        st.reaction = re;
    }

    /// Turn the head toward `at`: sitting, the neck and shoulders turn; standing, the body turns to face it too.
    fn look_toward(&mut self, r: usize, at: Vec2, dt: f32) {
        let turn = self.plan.residents[r].senses.head_turn_deg;
        let st = &mut self.residents[r];
        let dir = norm(Vec2::new(at.x - st.pos.x, at.y - st.pos.y));
        let sitting = matches!(st.posture, Posture::Sitting { .. });
        if !sitting {
            let b = signed_deg(st.facing, dir).clamp(-200.0 * dt, 200.0 * dt);
            st.facing = rotate_deg(st.facing, b);
        }
        let want = signed_deg(st.facing, dir);
        let limit = if sitting { turn + 35.0 } else { turn };
        let rate = 160.0 * dt;
        st.head_deg += (want.clamp(-limit, limit) - st.head_deg).clamp(-rate, rate);
    }

    fn react(&mut self, r: usize) {
        let walk = self.plan.residents[r].walk_mps;
        let run = self.plan.residents[r].run_mps;
        if self.residents[r].rise_left > 0.0 {
            self.residents[r].rise_left -= DT;
            self.residents[r].speed = 0.0;
            if let Some(at) = self.reaction_focus(r) {
                self.look_toward(r, at, DT);
            }
            return;
        }
        let tick = self.tick;
        let reaction = self.residents[r].reaction.clone();
        match reaction {
            Reaction::Routine => self.routine(r),
            Reaction::Look { at, until } => {
                self.look_toward(r, at, DT);
                self.residents[r].speed = 0.0;
                if tick >= until {
                    self.residents[r].reaction = Reaction::Routine;
                }
            }
            Reaction::Investigate { at, mut path, arrived } => {
                let st = &mut self.residents[r];
                match arrived {
                    None => {
                        let from = st.pos;
                        let (p, done) = walk_path(from, &mut path, walk * DT);
                        st.speed = dist(from, p) / DT;
                        if dist(from, p) > 1e-4 {
                            st.facing = norm(Vec2::new(p.x - from.x, p.y - from.y));
                        }
                        st.head_deg *= 0.9;
                        st.pos = p;
                        st.reaction = Reaction::Investigate { at, path, arrived: done.then_some(tick) };
                    }
                    Some(t0) => {
                        st.speed = 0.0;
                        // Look round: left, right, left.
                        let k = (tick - t0) as f32 * DT;
                        st.head_deg = (k * 1.6).sin() * 60.0;
                        if k >= 3.5 {
                            self.go_back(r);
                        }
                    }
                }
            }
            Reaction::Chase { critter, began, origin, mut last_seen, mut last_pos, mut path, mut replan } => {
                let target = self.critter(critter);
                if let Some(c) = target {
                    // Running after it, they keep their eyes on it: any sighting at all keeps the chase going.
                    let senses = self.plan.residents[r].senses;
                    let (eye, eye_z, _) = self.eye(r);
                    let dir = norm(Vec2::new(c.pos.x - eye.x, c.pos.y - eye.y));
                    let seen = Seen { pos: c.pos, mid_z: c.z_ground + c.height_m * 0.5, top_z: c.z_ground + c.height_m, length_m: c.length_m, motion: self.motion_of(&c) };
                    if sighting(&self.plan.grid, &senses, eye, eye_z, dir, &seen, self.light(c.pos)).strength > 0.0 {
                        last_seen = tick;
                        last_pos = c.pos;
                    }
                }
                let here = self.residents[r].pos;
                let caught = target.is_some_and(|c| dist(c.pos, here) <= CATCH_M && c.z_ground <= 1.0);
                let lost = (tick - last_seen) as f32 * DT > CHASE_LOST_S;
                let too_long = (tick - began) as f32 * DT > CHASE_MAX_S;
                let too_far = dist(here, origin) > CHASE_MAX_M;
                let out_of_reach = target.is_some_and(|c| c.z_ground > REACH_Z_M && dist(c.pos, here) < 2.5);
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
                        self.say(TownEvent::Caught { resident: r as u32, critter });
                        self.residents[r].done_with[critter as usize] = tick + (CAUGHT_CALM_S * TICKS_PER_SECOND as f32) as u64;
                    }
                    self.say(TownEvent::ChaseEnded { resident: r as u32, critter, why });
                    self.residents[r].awareness[critter as usize] = 0.5;
                    self.residents[r].vigilant_until = tick + (VIGILANT_S * TICKS_PER_SECOND as f32) as u64;
                    self.residents[r].reaction = Reaction::Shoo { at: last_pos, until: tick + (SHOO_S * TICKS_PER_SECOND as f32) as u64, critter };
                    self.say(TownEvent::Shooing { resident: r as u32 });
                    self.residents[r].speed = 0.0;
                    return;
                }
                if tick >= replan || path.is_empty() {
                    path = self.plan.grid.find_path(here, last_pos, 10.0, 6000).unwrap_or_else(|| vec![last_pos]);
                    replan = tick + 8;
                }
                let st = &mut self.residents[r];
                let (p, _) = walk_path(here, &mut path, run * DT);
                let p = if self.plan.grid.walkable(p) || !self.plan.grid.walkable(here) { p } else { here };
                st.speed = dist(here, p) / DT;
                if dist(here, p) > 1e-4 {
                    st.facing = norm(Vec2::new(p.x - here.x, p.y - here.y));
                }
                st.head_deg = 0.0;
                st.pos = p;
                st.reaction = Reaction::Chase { critter, began, origin, last_seen, last_pos, path, replan };
            }
            Reaction::Shoo { at, until, critter } => {
                self.look_toward(r, at, DT);
                let st = &mut self.residents[r];
                st.speed = 0.0;
                st.shouting = (tick % 20) == 0;
                if tick >= until {
                    // Shooed: they leave it be for a while (or longer, if it was caught).
                    let calm = tick + (SHOOED_CALM_S * TICKS_PER_SECOND as f32) as u64;
                    st.done_with[critter as usize] = st.done_with[critter as usize].max(calm);
                    self.go_back(r);
                }
            }
            Reaction::Return { mut path } => {
                let st = &mut self.residents[r];
                let from = st.pos;
                let (p, done) = walk_path(from, &mut path, walk * DT);
                st.speed = dist(from, p) / DT;
                if dist(from, p) > 1e-4 {
                    st.facing = norm(Vec2::new(p.x - from.x, p.y - from.y));
                }
                st.head_deg *= 0.85;
                st.pos = p;
                if done {
                    st.reaction = Reaction::Routine;
                    st.speed = 0.0;
                    self.say(TownEvent::BackToRoutine { resident: r as u32 });
                } else {
                    st.reaction = Reaction::Return { path };
                }
            }
        }
    }

    fn reaction_focus(&self, r: usize) -> Option<Vec2> {
        match &self.residents[r].reaction {
            Reaction::Look { at, .. } | Reaction::Shoo { at, .. } | Reaction::Investigate { at, .. } => Some(*at),
            Reaction::Chase { last_pos, .. } => Some(*last_pos),
            _ => None,
        }
    }

    fn go_back(&mut self, r: usize) {
        let here = self.residents[r].pos;
        let anchor = self.residents[r].anchor;
        let mut path = if dist(here, anchor) < 0.2 { Vec::new() } else { self.plan.grid.find_path(here, anchor, 15.0, 12000).unwrap_or_else(|| vec![anchor]) };
        if let Some(last) = path.last_mut() {
            *last = anchor;
        }
        if path.is_empty() {
            self.residents[r].reaction = Reaction::Routine;
            self.say(TownEvent::BackToRoutine { resident: r as u32 });
        } else {
            self.residents[r].reaction = Reaction::Return { path };
        }
    }

    /// Carry out the plan.
    fn routine(&mut self, r: usize) {
        let now = self.plan_s();
        let n = self.plan.residents[r].plan.len();
        let a = self.residents[r].act;
        if a >= n {
            self.residents[r].speed = 0.0;
            return;
        }
        let next_due = self.plan.residents[r].plan.get(a + 1).map(|x| x.at_s as f32 <= now).unwrap_or(false);
        if self.residents[r].act_began.is_none() {
            let act = &self.plan.residents[r].plan[a];
            if (act.at_s as f32) > now {
                self.residents[r].speed = 0.0;
                self.residents[r].head_deg *= 0.9;
                return;
            }
            let (what, why) = (act.kind.label(), act.why.clone());
            let st = &mut self.residents[r];
            st.act_began = Some(self.tick);
            st.seg = 0;
            st.act_t = 0.0;
            // Getting up from the chair for anything but sitting on it.
            if let Posture::Sitting { seat } = st.posture {
                let same = matches!(act.kind, ActKind::Sit { seat: s, .. } if s == seat);
                if !same {
                    st.posture = Posture::Standing;
                    st.rise_left = RISE_S;
                }
            }
            self.say(TownEvent::ActStarted { resident: r as u32, act: a, what, why });
            if self.residents[r].rise_left > 0.0 {
                return;
            }
        }
        let walk = self.plan.residents[r].walk_mps;
        let kind = self.plan.residents[r].plan[a].kind.clone();
        let mut done = false;
        match kind {
            ActKind::Walk { path, inside } => {
                let st = &mut self.residents[r];
                st.inside = inside;
                st.posture = Posture::Standing;
                let mut rest: Vec<Vec2> = path[st.seg.min(path.len())..].to_vec();
                let before = rest.len();
                let from = st.pos;
                let (p, fin) = walk_path(from, &mut rest, walk * DT);
                st.seg += before - rest.len();
                st.speed = dist(from, p) / DT;
                if dist(from, p) > 1e-4 {
                    st.facing = norm(Vec2::new(p.x - from.x, p.y - from.y));
                }
                st.head_deg *= 0.85;
                st.pos = p;
                done = fin;
            }
            ActKind::Stay { pos, facing, inside, .. } => {
                let st = &mut self.residents[r];
                st.inside = inside;
                st.posture = Posture::Standing;
                let from = st.pos;
                let mut rest = vec![pos];
                let (p, _) = walk_path(from, &mut rest, walk * DT);
                st.speed = dist(from, p) / DT;
                st.pos = p;
                st.facing = norm(facing);
                st.head_deg *= 0.9;
                done = next_due;
            }
            ActKind::Sit { seat, ref glances } => {
                let t = &self.plan.things[seat as usize];
                let (sp, sf) = (t.pos, norm(t.facing));
                let began = self.residents[r].act_began.unwrap_or(self.tick);
                let st = &mut self.residents[r];
                st.inside = None;
                if dist(st.pos, sp) > 0.05 && !matches!(st.posture, Posture::Sitting { .. }) {
                    let from = st.pos;
                    let mut rest = vec![sp];
                    let (p, _) = walk_path(from, &mut rest, walk * DT);
                    st.speed = dist(from, p) / DT;
                    st.facing = norm(Vec2::new(p.x - from.x + 1e-6, p.y - from.y));
                    st.pos = p;
                } else {
                    st.pos = sp;
                    st.facing = sf;
                    st.posture = Posture::Sitting { seat };
                    st.speed = 0.0;
                    // Glances: a cycle that repeats for as long as they sit.
                    let cycle = glances.iter().map(|g| g.after_s + g.hold_s).fold(0.0_f32, f32::max) + 4.0;
                    let k = ((self.tick - began) as f32 * DT) % cycle.max(1.0);
                    let want = glances.iter().find(|g| k >= g.after_s && k < g.after_s + g.hold_s).map_or(0.0, |g| g.yaw_deg);
                    let rate = 90.0 * DT;
                    st.head_deg += (want - st.head_deg).clamp(-rate, rate);
                }
                done = next_due;
            }
            ActKind::OpenGarage { door } => {
                self.residents[r].speed = 0.0;
                if self.doors[door as usize].1 < 1.0 {
                    self.doors[door as usize].1 = 1.0;
                }
                done = self.doors[door as usize].0 >= 1.0;
            }
            ActKind::CloseGarage { door } => {
                self.residents[r].speed = 0.0;
                self.doors[door as usize].1 = 0.0;
                done = self.doors[door as usize].0 <= 0.0;
            }
            ActKind::EnterCar { car } => {
                let st = &mut self.residents[r];
                st.act_t += DT;
                st.speed = 0.0;
                if st.act_t >= 1.5 {
                    st.posture = Posture::InCar { car };
                    st.inside = None;
                    self.cars[car as usize].driver = Some(r as u32);
                    done = true;
                }
            }
            ActKind::ExitCar { car } => {
                let st = &mut self.residents[r];
                st.act_t += DT;
                if st.act_t >= 1.5 {
                    let c = &self.cars[car as usize];
                    let side = Vec2::new(-c.heading.y, c.heading.x);
                    st.pos = Vec2::new(c.pos.x + side.x * 1.3, c.pos.y + side.y * 1.3);
                    st.facing = side;
                    st.posture = Posture::Standing;
                    self.cars[car as usize].driver = None;
                    done = true;
                }
            }
            ActKind::Drive { car, ref route, end } => {
                let c = &mut self.cars[car as usize];
                c.away = false;
                if self.residents[r].act_t == 0.0 {
                    c.seg = 0;
                }
                self.residents[r].act_t += DT;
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
                                let k = (DT * 4.0).min(1.0);
                                c.heading = norm(Vec2::new(c.heading.x + (dir.x - c.heading.x) * k, c.heading.y + (dir.y - c.heading.y) * k));
                            }
                            step = 0.0;
                        }
                    }
                    fin = c.seg >= route.len();
                }
                let (cp, cs) = (c.pos, c.speed);
                self.residents[r].pos = cp;
                self.residents[r].speed = cs;
                if fin {
                    let c = &mut self.cars[car as usize];
                    c.speed = 0.0;
                    match end {
                        DriveEnd::Away => {
                            c.away = true;
                            self.residents[r].posture = Posture::Away;
                            self.say(TownEvent::CarLeft { car });
                        }
                        DriveEnd::Park(p) => {
                            c.pos = p.pos();
                            c.heading = norm(p.heading());
                            self.say(TownEvent::CarParked { car });
                        }
                        DriveEnd::Wait => {}
                    }
                    done = true;
                }
            }
            ActKind::Away => {
                let st = &mut self.residents[r];
                st.posture = Posture::Away;
                st.speed = 0.0;
                done = next_due;
            }
        }
        if done {
            let st = &mut self.residents[r];
            st.act += 1;
            st.act_began = None;
            st.seg = 0;
            st.act_t = 0.0;
            st.anchor = st.pos;
        }
    }

    /// Where a person's car is drawn (None while away).
    pub fn car_shown(&self, c: usize) -> Option<(Vec2, Vec2)> {
        let s = &self.cars[c];
        (!s.away).then_some((s.pos, s.heading))
    }

    /// The grid (for the client's debug view and the squad).
    pub fn grid(&self) -> &WalkGrid {
        &self.plan.grid
    }

    /// Parking of car `c` (for the client).
    pub fn parking(&self, c: usize) -> Parking {
        self.plan.cars[c].parking
    }
}
