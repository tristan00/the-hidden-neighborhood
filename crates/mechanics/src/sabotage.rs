

use sim::clock::TICKS_PER_HOUR;
use sim::core::hash::{Hasher, StateHash};
use crate::core::{Event, EventKind, SimError};
use crate::dens::DensState;
use sim::humans::HumansState;
use sim::map::Vec2;
use crate::world::Shared;

pub const REACH: f32 = 14.0;
pub const COOLDOWN_TICKS: u64 = TICKS_PER_HOUR as u64;
pub const SWEEP_AT: u32 = 3;
pub const SWEEP_RESTORE: u32 = 12;
pub const MEETING_AT: u32 = 6;
pub const MEETING_RESTORE: u32 = 8;
pub const MEETING_GAP_DAYS: u32 = 2;
pub const QUIET_RESTORE: u32 = 2;
pub const MAX_WATCH: u32 = 3;
pub const REWILD_DAYS: [u32; 3] = [2, 5, 8];
const REWILD_M: f32 = 25.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SabotageKind {
    GnawLights,
    GnawWiring,
    AtticNest,
    UndermineFence,
    BlockDrain,
    SpoilDelivery,
    NightNoise,
    DigLawn,
    Ransack,
}

impl SabotageKind {
    pub const ALL: [SabotageKind; 9] = [
        SabotageKind::GnawLights,
        SabotageKind::GnawWiring,
        SabotageKind::AtticNest,
        SabotageKind::UndermineFence,
        SabotageKind::BlockDrain,
        SabotageKind::SpoilDelivery,
        SabotageKind::NightNoise,
        SabotageKind::DigLawn,
        SabotageKind::Ransack,
    ];
    pub fn code(self) -> u8 {
        self as u8
    }
    pub fn word(self) -> &'static str {
        match self {
            SabotageKind::GnawLights => "lights",
            SabotageKind::GnawWiring => "wiring",
            SabotageKind::AtticNest => "nest",
            SabotageKind::UndermineFence => "fence",
            SabotageKind::BlockDrain => "drain",
            SabotageKind::SpoilDelivery => "delivery",
            SabotageKind::NightNoise => "noise",
            SabotageKind::DigLawn => "lawn",
            SabotageKind::Ransack => "kitchen",
        }
    }
    pub fn parse(s: &str) -> Option<SabotageKind> {
        SabotageKind::ALL.into_iter().find(|k| k.word() == s)
    }
    pub fn label(self) -> &'static str {
        match self {
            SabotageKind::GnawLights => "Gnaw the garden lights",
            SabotageKind::GnawWiring => "Gnaw the car wiring",
            SabotageKind::AtticNest => "Nest in the attic",
            SabotageKind::UndermineFence => "Undermine the fence",
            SabotageKind::BlockDrain => "Block the drain",
            SabotageKind::SpoilDelivery => "Spoil the delivery",
            SabotageKind::NightNoise => "Night noise",
            SabotageKind::DigLawn => "Dig up the lawn",
            SabotageKind::Ransack => "Ransack the kitchen",
        }
    }
    pub fn blurb(self) -> &'static str {
        match self {
            SabotageKind::GnawLights => "The fairy lights go dark one strand at a time.",
            SabotageKind::GnawWiring => "The car will not start; the garage bill will be long.",
            SabotageKind::AtticNest => "Rustling above the bedroom, every night, for weeks.",
            SabotageKind::UndermineFence => "The fence leans a little further each morning.",
            SabotageKind::BlockDrain => "The back garden becomes a very wet garden.",
            SabotageKind::SpoilDelivery => "The parcel on the step has been well and truly opened.",
            SabotageKind::NightNoise => "Scrabbling, thumping and yowling from dusk to dawn.",
            SabotageKind::DigLawn => "A lawn of small, neat craters.",
            SabotageKind::Ransack => "The bin on its side, the cupboards emptied across the floor.",
        }
    }
    pub fn damage(self) -> u32 {
        match self {
            SabotageKind::GnawLights => 8,
            SabotageKind::GnawWiring => 12,
            SabotageKind::AtticNest => 14,
            SabotageKind::UndermineFence => 10,
            SabotageKind::BlockDrain => 11,
            SabotageKind::SpoilDelivery => 9,
            SabotageKind::NightNoise => 6,
            SabotageKind::DigLawn => 10,
            SabotageKind::Ransack => 18,
        }
    }
    pub fn night_only(self) -> bool {
        self == SabotageKind::NightNoise
    }
    pub fn indoor(self) -> bool {
        self == SabotageKind::Ransack
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Resident,
    Left { day: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub tolerance: u32,
    pub max_tolerance: u32,
    pub status: Status,
    pub since_sweep: u32,
    pub incidents: u32,
    pub today: u32,
    pub watch: u32,
    pub sweeps: u32,
    pub nests: u32,
    pub rewild: u8,
    pub done: [u32; 9],
    pub last: [Option<u64>; 9],
}

impl Home {
    fn new(max_tolerance: u32) -> Home {
        Home {
            tolerance: max_tolerance,
            max_tolerance,
            status: Status::Resident,
            since_sweep: 0,
            incidents: 0,
            today: 0,
            watch: 0,
            sweeps: 0,
            nests: 0,
            rewild: 0,
            done: [0; 9],
            last: [None; 9],
        }
    }
    pub fn is_resident(&self) -> bool {
        self.status == Status::Resident
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SabotageEvent {
    Done { household: usize, kind: SabotageKind, damage: u32, tolerance: u32 },
    MovedOut { household: usize, people: u32, pets: u32 },
    Overgrown { household: usize, den: u32 },
    Sweep { household: usize },
    Meeting { attendees: u32 },
    Rewilded { household: usize, stage: u8 },
}

#[derive(Clone, Debug)]
#[derive(Default)]
pub struct SabotageState {
    pub homes: Vec<Home>,
    pub street_incidents: u32,
    pub last_meeting_day: Option<u32>,
    pub meetings: u32,
    last_day: Option<u32>,
}


impl StateHash for SabotageState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u64(self.homes.len() as u64);
        for home in &self.homes {
            h.write_u32(home.tolerance);
            h.write_u32(home.max_tolerance);
            match home.status {
                Status::Resident => h.write_u8(0),
                Status::Left { day } => {
                    h.write_u8(1);
                    h.write_u32(day);
                }
            }
            for v in [home.since_sweep, home.incidents, home.today, home.watch, home.sweeps, home.nests, home.rewild as u32] {
                h.write_u32(v);
            }
            for v in home.done {
                h.write_u32(v);
            }
            for v in home.last {
                match v {
                    Some(t) => {
                        h.write_u8(1);
                        h.write_u64(t);
                    }
                    None => h.write_u8(0),
                }
            }
        }
        h.write_u32(self.street_incidents);
        match self.last_meeting_day {
            Some(d) => {
                h.write_u8(1);
                h.write_u32(d);
            }
            None => h.write_u8(0),
        }
        h.write_u32(self.meetings);
        match self.last_day {
            Some(d) => {
                h.write_u8(1);
                h.write_u32(d);
            }
            None => h.write_u8(0),
        }
    }
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn bad(msg: String) -> SimError {
    SimError::InvalidCommand(msg)
}

impl SabotageState {
    pub fn populate(humans: &HumansState) -> SabotageState {
        let homes = humans
            .households
            .iter()
            .map(|h| Home::new(100 + 20 * (h.resolve.max(1) - 1)))
            .collect();
        SabotageState { homes, ..SabotageState::default() }
    }

    pub fn residents(&self) -> usize {
        self.homes.iter().filter(|h| h.is_resident()).count()
    }

    pub fn damage_for(&self, household: usize, kind: SabotageKind) -> u32 {
        let watch = self.homes.get(household).map_or(0, |h| h.watch.min(MAX_WATCH));
        (kind.damage() * (10 - 2 * watch) / 10).max(1)
    }

    pub fn cooldown_left(&self, household: usize, kind: SabotageKind, tick: u64) -> u64 {
        self.homes
            .get(household)
            .and_then(|h| h.last[kind.code() as usize])
            .map_or(0, |t| (t + COOLDOWN_TICKS).saturating_sub(tick))
    }

    pub fn check(&self, shared: &sim::Shared, humans: &HumansState, kind: SabotageKind, household: u32, in_kitchen: bool) -> Result<(), SimError> {
        let i = household as usize;
        let home = self.homes.get(i).ok_or_else(|| bad(format!("sabotage: no household {household}")))?;
        if !home.is_resident() {
            return Err(bad(format!("sabotage: household {household} has already left")));
        }
        let hh = humans.households.get(i).ok_or_else(|| bad(format!("sabotage: no household {household}")))?;
        let player = shared.bodies[&shared.player].pos;
        let d = dist(player, hh.center);
        if kind.indoor() != in_kitchen {
            return Err(bad(format!("sabotage: {} is done {}", kind.label(), if in_kitchen { "outside" } else { "from inside that home's kitchen" })));
        }
        if !in_kitchen && d > REACH {
            return Err(bad(format!("sabotage: {} is {d:.0} m from the home; get within {REACH:.0} m", kind.label())));
        }
        if kind.night_only() && !shared.clock.is_night() {
            return Err(bad(format!("sabotage: {} only works after dark", kind.label())));
        }
        let left = self.cooldown_left(i, kind, shared.tick);
        if left > 0 {
            return Err(bad(format!("sabotage: {} was done here lately; wait {} more ticks", kind.label(), left)));
        }
        let watched = humans.humans.iter().filter(|p| p.household == i && p.presence == sim::humans::Presence::Outside).any(|p| p.mind.awareness_of(shared.player) >= sim::humans::NOTICE);
        if watched {
            return Err(bad(format!("sabotage: someone at household {household} is watching you")));
        }
        Ok(())
    }

    pub fn noise_m(kind: SabotageKind) -> f32 {
        match kind {
            SabotageKind::GnawLights | SabotageKind::GnawWiring => 3.0,
            SabotageKind::AtticNest => 6.0,
            SabotageKind::UndermineFence | SabotageKind::DigLawn => 5.0,
            SabotageKind::BlockDrain | SabotageKind::SpoilDelivery => 4.0,
            SabotageKind::NightNoise => 20.0,
            SabotageKind::Ransack => 8.0,
        }
    }

    pub fn sabotage(
        &mut self,
        shared: &mut Shared,
        humans: &mut HumansState,
        dens: &mut DensState,
        kind: SabotageKind,
        household: u32,
    ) -> Result<(), SimError> {
        self.check(shared, humans, kind, household, kind.indoor())?;
        self.apply(shared, humans, dens, kind, household as usize);
        Ok(())
    }

    pub fn apply(&mut self, shared: &mut Shared, humans: &mut HumansState, dens: &mut DensState, kind: SabotageKind, i: usize) {
        if !self.homes.get(i).is_some_and(Home::is_resident) {
            return;
        }
        let damage = self.damage_for(i, kind);
        let home = &mut self.homes[i];
        home.tolerance = home.tolerance.saturating_sub(damage);
        home.incidents += 1;
        home.today += 1;
        home.since_sweep += 1;
        home.done[kind.code() as usize] += 1;
        home.last[kind.code() as usize] = Some(shared.tick);
        if kind == SabotageKind::AtticNest {
            home.nests += 1;
        }
        let tolerance = home.tolerance;
        self.street_incidents += 1;
        push(shared, SabotageEvent::Done { household: i, kind, damage, tolerance });
        if tolerance == 0 {
            self.move_out(shared, humans, dens, i);
        }
    }

    fn move_out(&mut self, shared: &mut Shared, humans: &mut HumansState, dens: &mut DensState, i: usize) {
        let day = shared.clock.day;
        self.homes[i].status = Status::Left { day };
        self.homes[i].tolerance = 0;
        let (mut people, mut pets) = (0, 0);
        let gone: Vec<_> = humans.humans.iter().filter(|h| h.household == i).map(|h| h.id).collect();
        humans.humans.retain(|h| h.household != i);
        people += gone.len() as u32;
        let gone_pets: Vec<_> = humans.pets.iter().filter(|p| p.household == i).map(|p| p.id).collect();
        humans.pets.retain(|p| p.household != i);
        pets += gone_pets.len() as u32;
        for id in gone.iter().chain(&gone_pets) {
            shared.bodies.remove(id);
        }
        if let Some(h) = humans.households.get_mut(i) {
            h.lights_on = false;
        }
        push(shared, SabotageEvent::MovedOut { household: i, people, pets });
        let hh = &humans.households[i];
        let tick = shared.tick;
        let den = dens.adopt_vacant(shared.journal, tick, day, hh.building, hh.center, hh.door);
        push(shared, SabotageEvent::Overgrown { household: i, den });
    }

    fn new_day(&mut self, shared: &mut Shared, day: u32, grown: &mut Vec<(usize, u8)>) {
        for i in 0..self.homes.len() {
            let h = &mut self.homes[i];
            if let Status::Left { day: left } = h.status {
                let stage = REWILD_DAYS.iter().filter(|d| day >= left + **d).count() as u8;
                if stage > h.rewild {
                    h.rewild = stage;
                    push(shared, SabotageEvent::Rewilded { household: i, stage });
                    grown.push((i, stage));
                }
                continue;
            }
            if h.since_sweep >= SWEEP_AT {
                h.since_sweep = 0;
                h.sweeps += 1;
                h.nests = 0;
                h.watch = (h.watch + 1).min(MAX_WATCH);
                h.tolerance = (h.tolerance + SWEEP_RESTORE).min(h.max_tolerance);
                push(shared, SabotageEvent::Sweep { household: i });
            } else if h.today == 0 {
                h.tolerance = (h.tolerance + QUIET_RESTORE).min(h.max_tolerance);
            }
            h.today = 0;
        }
        let gap_ok = self.last_meeting_day.is_none_or(|d| day >= d + MEETING_GAP_DAYS);
        if self.street_incidents >= MEETING_AT && gap_ok && self.residents() > 0 {
            let mut attendees = 0;
            for h in self.homes.iter_mut().filter(|h| h.is_resident()) {
                h.tolerance = (h.tolerance + MEETING_RESTORE).min(h.max_tolerance);
                h.watch = (h.watch + 1).min(MAX_WATCH);
                attendees += 1;
            }
            self.street_incidents = 0;
            self.last_meeting_day = Some(day);
            self.meetings += 1;
            push(shared, SabotageEvent::Meeting { attendees });
        }
    }
}

fn push(shared: &mut Shared, e: SabotageEvent) {
    shared.journal.push(Event { tick: shared.tick, kind: EventKind::Sabotage(e) });
}

pub fn step_sabotage(state: &mut SabotageState, shared: &mut Shared) -> Vec<(usize, u8)> {
    let day = shared.clock.day;
    let last = *state.last_day.get_or_insert(day);
    let mut grown = Vec::new();
    for d in last + 1..=day {
        state.new_day(shared, d, &mut grown);
    }
    state.last_day = Some(day);
    grown
}

pub fn rewild(home: &sim::humans::Household, stage: u8, survival: &mut crate::survival::SurvivalState, squads: &mut crate::squad::SquadsState, awareness: &mut crate::awareness::AwarenessState) {
    use crate::survival::{FoodKind, FoodSource, WaterKind, WaterSource, UNLIMITED};
    match stage {
        1 => {
            for f in survival.food.iter_mut().filter(|f| f.kind == FoodKind::Garden && dist(f.pos, home.yard) <= REWILD_M) {
                f.max += 4;
                f.stock = f.max;
            }
        }
        2 => {
            survival.food.push(FoodSource { kind: FoodKind::Tree, pos: home.yard, radius: 1.5, stock: 6, max: 6 });
            survival.water.push(WaterSource { kind: WaterKind::Puddle, pos: home.yard, radius: 1.5, area: None, stock: UNLIMITED, max: UNLIMITED });
        }
        _ => {
            squads.points.push(home.center);
            awareness.calm(home.center);
        }
    }
}
