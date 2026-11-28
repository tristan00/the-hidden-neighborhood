
pub mod epilogue;

use sim::clock::TICKS_PER_HOUR;
use sim::core::hash::{Hasher, StateHash};
use crate::core::{Event, EventKind, SimError};
use crate::crew::CrewState;
use crate::dens::DensState;
use sim::humans::HumansState;
use sim::map::{MapData, Vec2};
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
pub const OVERGROWN_AFTER_DAYS: u32 = 2;
pub const HOLDOUTS: usize = 2;
pub const TAKEOVER_TICKS: u32 = 400;
pub const TAKEOVER_RADIUS: f32 = 40.0;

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
}

impl SabotageKind {
    pub const ALL: [SabotageKind; 8] = [
        SabotageKind::GnawLights,
        SabotageKind::GnawWiring,
        SabotageKind::AtticNest,
        SabotageKind::UndermineFence,
        SabotageKind::BlockDrain,
        SabotageKind::SpoilDelivery,
        SabotageKind::NightNoise,
        SabotageKind::DigLawn,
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
        }
    }
    pub fn night_only(self) -> bool {
        self == SabotageKind::NightNoise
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
    pub done: [u32; 8],
    pub last: [Option<u64>; 8],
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
            done: [0; 8],
            last: [None; 8],
        }
    }
    pub fn is_resident(&self) -> bool {
        self.status == Status::Resident
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takeover {
    NotStarted,
    Underway { progress: u32 },
    Won,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SabotageEvent {
    Done { household: usize, kind: SabotageKind, damage: u32, tolerance: u32 },
    MovedOut { household: usize, people: u32, pets: u32 },
    Overgrown { household: usize, den: u32 },
    Sweep { household: usize },
    Meeting { attendees: u32 },
    TakeoverStarted,
    TakeoverWon,
}

#[derive(Clone, Debug)]
pub struct SabotageState {
    pub homes: Vec<Home>,
    pub street_incidents: u32,
    pub last_meeting_day: Option<u32>,
    pub meetings: u32,
    pub takeover: Takeover,
    last_day: Option<u32>,
}

impl Default for SabotageState {
    fn default() -> Self {
        SabotageState {
            homes: Vec::new(),
            street_incidents: 0,
            last_meeting_day: None,
            meetings: 0,
            takeover: Takeover::NotStarted,
            last_day: None,
        }
    }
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
            for v in [home.since_sweep, home.incidents, home.today, home.watch, home.sweeps, home.nests] {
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
        match self.takeover {
            Takeover::NotStarted => h.write_u8(0),
            Takeover::Underway { progress } => {
                h.write_u8(1);
                h.write_u32(progress);
            }
            Takeover::Won => h.write_u8(2),
        }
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

    pub fn is_overgrown(&self, household: usize, day: u32) -> bool {
        matches!(self.homes.get(household).map(|h| h.status), Some(Status::Left { day: d }) if day >= d + OVERGROWN_AFTER_DAYS)
    }

    pub fn cooldown_left(&self, household: usize, kind: SabotageKind, tick: u64) -> u64 {
        self.homes
            .get(household)
            .and_then(|h| h.last[kind.code() as usize])
            .map_or(0, |t| (t + COOLDOWN_TICKS).saturating_sub(tick))
    }

    pub fn check(&self, shared: &sim::Shared, humans: &HumansState, kind: SabotageKind, household: u32) -> Result<(), SimError> {
        let i = household as usize;
        let home = self.homes.get(i).ok_or_else(|| bad(format!("sabotage: no household {household}")))?;
        if !home.is_resident() {
            return Err(bad(format!("sabotage: household {household} has already left")));
        }
        let hh = humans.households.get(i).ok_or_else(|| bad(format!("sabotage: no household {household}")))?;
        let player = shared.bodies[&shared.player].pos;
        let d = dist(player, hh.center);
        if d > REACH {
            return Err(bad(format!("sabotage: {} is {d:.0} m from the home; get within {REACH:.0} m", kind.label())));
        }
        if kind.night_only() && !shared.clock.is_night() {
            return Err(bad(format!("sabotage: {} only works after dark", kind.label())));
        }
        let left = self.cooldown_left(i, kind, shared.tick);
        if left > 0 {
            return Err(bad(format!("sabotage: {} was done here lately; wait {} more ticks", kind.label(), left)));
        }
        if self.takeover == Takeover::Won {
            return Err(bad("sabotage: the neighbourhood has already been taken over".into()));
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
        }
    }

    pub fn check_takeover(&self) -> Result<(), SimError> {
        match self.takeover {
            Takeover::Underway { .. } => return Err(bad("takeover: already underway".into())),
            Takeover::Won => return Err(bad("takeover: already won".into())),
            Takeover::NotStarted => {}
        }
        let n = self.residents();
        if n == 0 {
            return Err(bad("takeover: nobody is left to drive out".into()));
        }
        if n > HOLDOUTS {
            return Err(bad(format!("takeover: {n} households still hold out; drive it down to {HOLDOUTS} first")));
        }
        Ok(())
    }

    pub fn sabotage(
        &mut self,
        shared: &mut Shared,
        humans: &mut HumansState,
        dens: &mut DensState,
        kind: SabotageKind,
        household: u32,
    ) -> Result<(), SimError> {
        self.check(shared, humans, kind, household)?;
        let i = household as usize;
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
        Ok(())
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
        let den = dens.adopt_vacant(&mut shared.journal, tick, day, hh.building, hh.center);
        push(shared, SabotageEvent::Overgrown { household: i, den });
    }

    pub fn start_takeover(&mut self, shared: &mut Shared) -> Result<(), SimError> {
        self.check_takeover()?;
        self.takeover = Takeover::Underway { progress: 0 };
        push(shared, SabotageEvent::TakeoverStarted);
        Ok(())
    }

    fn new_day(&mut self, shared: &mut Shared, day: u32) {
        for i in 0..self.homes.len() {
            let h = &mut self.homes[i];
            if !h.is_resident() {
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

pub fn step_sabotage(
    state: &mut SabotageState,
    shared: &mut Shared,
    _map: &MapData,
    humans: &mut HumansState,
    dens: &mut DensState,
    crew: &CrewState,
) -> bool {
    let day = shared.clock.day;
    let last = *state.last_day.get_or_insert(day);
    if day > last {
        for d in last + 1..=day {
            state.new_day(shared, d);
        }
        state.last_day = Some(day);
    }
    if let Takeover::Underway { progress } = state.takeover {
        let player = shared.bodies[&shared.player].pos;
        let near = state
            .homes
            .iter()
            .zip(&humans.households)
            .any(|(h, hh)| h.is_resident() && dist(player, hh.center) <= TAKEOVER_RADIUS);
        if near {
            let helpers = crew.animals.iter().filter(|a| a.met).count() as u32;
            let progress = progress + 1 + helpers;
            if progress >= TAKEOVER_TICKS {
                for i in 0..state.homes.len() {
                    if state.homes[i].is_resident() {
                        state.move_out(shared, humans, dens, i);
                    }
                }
                state.takeover = Takeover::Won;
                push(shared, SabotageEvent::TakeoverWon);
                return true;
            }
            state.takeover = Takeover::Underway { progress };
        }
    }
    false
}
