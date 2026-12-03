use crate::dens::DensState;
use crate::indoors::IndoorsState;
use crate::tuning::tuning;
use crate::{bad, emit, hash_fields, named, EventKind, Shared, SimError};
use sim::core::hash::{Hasher, StateHash};
use sim::humans::HumansState;
use sim::map::{MapData, Vec2};

const REWILD_DAYS: [u32; 3] = [2, 5, 8];

named!(SabotageKind {
    GnawLights => "lights",
    GnawWiring => "wiring",
    AtticNest => "nest",
    UndermineFence => "fence",
    BlockDrain => "drain",
    SpoilDelivery => "delivery",
    NightNoise => "noise",
    DigLawn => "lawn",
    Ransack => "kitchen",
});

impl SabotageKind {
    pub fn code(self) -> u8 { self as u8 }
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
    pub fn damage(self) -> u32 { [8, 12, 14, 10, 11, 9, 6, 10, 18][self as usize] }
    pub fn night_only(self) -> bool { self == SabotageKind::NightNoise }
    pub fn indoor(self) -> bool { self == SabotageKind::Ransack }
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
        Home { tolerance: max_tolerance, max_tolerance, status: Status::Resident, since_sweep: 0, incidents: 0, today: 0, watch: 0, sweeps: 0, nests: 0, rewild: 0, done: [0; 9], last: [None; 9] }
    }
    pub fn is_resident(&self) -> bool { self.status == Status::Resident }
}

impl StateHash for Home {
    fn hash_into(&self, h: &mut Hasher) {
        let st = match self.status { Status::Resident => (0u8, 0u32), Status::Left { day } => (1, day) };
        hash_fields!(h, self.tolerance, self.max_tolerance, st, self.since_sweep, self.incidents, self.today, self.watch, self.sweeps, self.nests, self.rewild);
        h.write_slice(&self.done, |h, v| h.write_u32(*v));
        h.write_slice(&self.last, |h, v| h.write_hash(v));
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

#[derive(Clone, Debug, Default)]
pub struct SabotageState {
    pub homes: Vec<Home>,
    pub street_incidents: u32,
    pub last_meeting_day: Option<u32>,
    pub meetings: u32,
    last_day: Option<u32>,
}

impl StateHash for SabotageState {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.homes, self.street_incidents, self.last_meeting_day, self.meetings, self.last_day);
    }
}

pub fn hh_dist(p: Vec2, hh: &sim::humans::Household) -> f32 {
    p.dist(hh.center).min(p.dist(hh.yard)).min(p.dist(hh.door))
}

fn push(shared: &mut Shared, e: SabotageEvent) {
    emit(shared, EventKind::Sabotage(e));
}

impl SabotageState {
    pub fn populate(humans: &HumansState) -> SabotageState {
        let homes = humans.households.iter().map(|h| Home::new(100 + 20 * (h.resolve.max(1) - 1))).collect();
        SabotageState { homes, ..SabotageState::default() }
    }

    pub fn residents(&self) -> usize {
        self.homes.iter().filter(|h| h.is_resident()).count()
    }

    pub fn damage_for(&self, household: usize, kind: SabotageKind) -> u32 {
        let watch = self.homes.get(household).map_or(0, |h| h.watch.min(tuning().sabotage.max_watch));
        (kind.damage() * (10 - 2 * watch) / 10).max(1)
    }

    pub fn cooldown_left(&self, household: usize, kind: SabotageKind, tick: u64) -> u64 {
        let cd = tuning().sabotage.cooldown_ticks;
        self.homes.get(household).and_then(|h| h.last[kind.code() as usize]).map_or(0, |t| (t + cd).saturating_sub(tick))
    }

    fn watched(humans: &HumansState, shared: &sim::Shared, i: usize) -> bool {
        humans.humans.iter().any(|p| p.household == i && p.presence == sim::humans::Presence::Outside && p.mind.awareness_of(shared.player) >= sim::humans::NOTICE)
    }

    pub fn check(&self, shared: &sim::Shared, humans: &HumansState, kind: SabotageKind, household: u32, in_kitchen: bool) -> Result<(), SimError> {
        let i = household as usize;
        let home = self.homes.get(i).ok_or_else(|| SimError::InvalidCommand(format!("sabotage: no household {household}")))?;
        if !home.is_resident() {
            return bad(format!("sabotage: household {household} has already left"));
        }
        let hh = humans.households.get(i).ok_or_else(|| SimError::InvalidCommand(format!("sabotage: no household {household}")))?;
        let d = hh_dist(shared.bodies[&shared.player].pos, hh);
        if kind.indoor() != in_kitchen {
            return bad(format!("sabotage: {} is done {}", kind.label(), if in_kitchen { "outside" } else { "from inside that home's kitchen" }));
        }
        let reach = tuning().sabotage.reach_m;
        if !in_kitchen && d > reach {
            return bad(format!("sabotage: {} is {d:.0} m from the home; get within {reach:.0} m", kind.label()));
        }
        if kind.night_only() && !shared.clock.is_night() {
            return bad(format!("sabotage: {} only works after dark", kind.label()));
        }
        let left = self.cooldown_left(i, kind, shared.tick);
        if left > 0 {
            return bad(format!("sabotage: {} was done here lately; wait {left} more ticks", kind.label()));
        }
        if Self::watched(humans, shared, i) {
            return bad(format!("sabotage: someone at household {household} is watching you"));
        }
        Ok(())
    }

    pub fn best_for_player(&self, shared: &sim::Shared, map: &MapData, humans: &HumansState, indoors: &IndoorsState, preferred: Option<(SabotageKind, u32)>) -> Option<(SabotageKind, u32)> {
        let me = shared.bodies.get(&shared.player)?.pos;
        let reach = tuning().sabotage.reach_m;
        let night = shared.clock.is_night();
        let mut near: Vec<(u32, f32, bool)> = humans
            .households
            .iter()
            .enumerate()
            .filter_map(|(i, hh)| {
                self.homes.get(i).filter(|h| h.is_resident())?;
                let id = i as u32;
                let in_k = indoors.in_kitchen(map, id);
                let d = hh_dist(me, hh);
                (in_k || d <= reach).then_some((id, d, in_k))
            })
            .collect();
        near.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (hh, _, in_k) in near {
            let i = hh as usize;
            if Self::watched(humans, shared, i) {
                continue;
            }
            let pref = preferred.filter(|(_, h)| *h == hh).map(|(k, _)| k);
            if let Some(kind) = pref.into_iter().chain(SabotageKind::ALL.iter().copied()).find(|k| k.indoor() == in_k && (!k.night_only() || night) && self.cooldown_left(i, *k, shared.tick) == 0) {
                return Some((kind, hh));
            }
        }
        None
    }

    pub fn noise_m(kind: SabotageKind) -> f32 {
        [3.0, 3.0, 6.0, 5.0, 4.0, 4.0, 20.0, 5.0, 8.0][kind as usize]
    }

    pub fn sabotage(&mut self, shared: &mut Shared, humans: &mut HumansState, dens: &mut DensState, kind: SabotageKind, household: u32, in_kitchen: bool) -> Result<(), SimError> {
        self.check(shared, humans, kind, household, in_kitchen)?;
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
        home.nests += (kind == SabotageKind::AtticNest) as u32;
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
        let gone: Vec<_> = humans.humans.iter().filter(|h| h.household == i).map(|h| h.id).collect();
        humans.humans.retain(|h| h.household != i);
        let gone_pets: Vec<_> = humans.pets.iter().filter(|p| p.household == i).map(|p| p.id).collect();
        humans.pets.retain(|p| p.household != i);
        for id in gone.iter().chain(&gone_pets) {
            shared.bodies.remove(id);
        }
        if let Some(h) = humans.households.get_mut(i) {
            h.lights_on = false;
        }
        push(shared, SabotageEvent::MovedOut { household: i, people: gone.len() as u32, pets: gone_pets.len() as u32 });
        let hh = &humans.households[i];
        let tick = shared.tick;
        let den = dens.adopt_vacant(shared.journal, tick, day, hh.building, hh.center, hh.door);
        push(shared, SabotageEvent::Overgrown { household: i, den });
    }

    fn new_day(&mut self, shared: &mut Shared, day: u32, grown: &mut Vec<(usize, u8)>) {
        let t = &tuning().sabotage;
        for (i, h) in self.homes.iter_mut().enumerate() {
            if let Status::Left { day: left } = h.status {
                let stage = REWILD_DAYS.iter().filter(|d| day >= left + **d).count() as u8;
                if stage > h.rewild {
                    h.rewild = stage;
                    push(shared, SabotageEvent::Rewilded { household: i, stage });
                    grown.push((i, stage));
                }
                continue;
            }
            if h.since_sweep >= t.sweep_at {
                h.since_sweep = 0;
                h.sweeps += 1;
                h.nests = 0;
                h.watch = (h.watch + 1).min(t.max_watch);
                h.tolerance = (h.tolerance + t.sweep_restore).min(h.max_tolerance);
                push(shared, SabotageEvent::Sweep { household: i });
            } else if h.today == 0 {
                h.tolerance = (h.tolerance + t.quiet_restore).min(h.max_tolerance);
            }
            h.today = 0;
        }
        if self.street_incidents >= t.meeting_at && self.last_meeting_day.is_none_or(|d| day >= d + t.meeting_gap_days) && self.residents() > 0 {
            let mut attendees = 0;
            for h in self.homes.iter_mut().filter(|h| h.is_resident()) {
                h.tolerance = (h.tolerance + t.meeting_restore).min(h.max_tolerance);
                h.watch = (h.watch + 1).min(t.max_watch);
                attendees += 1;
            }
            self.street_incidents = 0;
            self.last_meeting_day = Some(day);
            self.meetings += 1;
            push(shared, SabotageEvent::Meeting { attendees });
        }
    }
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
            let r = tuning().sabotage.rewild_m;
            for f in survival.food.iter_mut().filter(|f| f.kind == FoodKind::Garden && f.pos.dist(home.yard) <= r) {
                f.max += 4;
                f.stock = f.max;
            }
        }
        2 => {
            survival.food.push(FoodSource { kind: FoodKind::Tree, pos: home.yard, radius: 1.5, area: None, stock: 6, max: 6, thing: None });
            survival.water.push(WaterSource { kind: WaterKind::Puddle, pos: home.yard, radius: 1.5, area: None, stock: UNLIMITED, max: UNLIMITED });
        }
        _ => {
            squads.points.push(home.center);
            awareness.calm(home.center);
        }
    }
}
