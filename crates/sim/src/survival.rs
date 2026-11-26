//! Survival: needs (hunger, thirst, fatigue, warmth), health and ailments, food and water sources,
//! resting in dens, capture, death and the end of the season. See `crates/sim/README.md`.
//!
//! * Rates, thresholds and the season length are data: `assets/data/tuning.ron` (`crate::tuning`).
//! * The player eats and drinks with `Command::Interact`; sleeping is `Command::SkipToActive`.
//! * Capture comes from the humans module (`PlayerCaught` journal events), from a chasing pet in range, or from
//!   other modules calling [`capture_player`] (pest control, sleeping in the open).
//! * Only a safe sleep (in a den) heals. A second capture while badly hurt kills and ends the run.

use crate::clock::{Clock, TICKS_PER_DAY, TICKS_PER_HOUR};
use crate::core::command::Gait;
use crate::core::hash::{Hasher, StateHash};
use crate::core::rng::Rng;
use crate::core::{Event, EventKind, SimError};
use crate::dens::DensState;
use crate::humans::{Alert, HumansState, NoiseSource, Presence};
use crate::map::{point_in_polygon, AreaKind, MapData, PropKind, Vec2};
use crate::species::{DietItem, Shelter, Species, SpeciesDb};
use crate::tuning::{SpeciesRates, Tuning};
use crate::world::Shared;

const SPECIES_DATA: &str = include_str!("../../../assets/data/species.ron");
const TICK_HOURS: f32 = 1.0 / TICKS_PER_HOUR as f32;

// Stamina (short sprints) is separate from fatigue (the long-term need).
const STAMINA_DRAIN_RUN: f32 = 0.002;
const STAMINA_REGEN: f32 = 0.001;
/// Stock value of sources that never run out (ponds, drains).
pub const UNLIMITED: u32 = u32::MAX;

// ---------------------------------------------------------------------------------------------
// Vocabulary shared with the journal and the client
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ailment {
    Limp,
    Mange,
    Infection,
    Poisoning,
    Starvation,
}

impl Ailment {
    pub fn name(self) -> &'static str {
        match self {
            Ailment::Limp => "limp",
            Ailment::Mange => "mange",
            Ailment::Infection => "infection",
            Ailment::Poisoning => "poisoning",
            Ailment::Starvation => "starvation",
        }
    }
    /// A hand-written line for the UI.
    pub fn note(self) -> &'static str {
        match self {
            Ailment::Limp => "a sore leg slows you and rules out running",
            Ailment::Mange => "itchy, patchy fur: you lose warmth faster",
            Ailment::Infection => "a hot, sore wound that saps your strength",
            Ailment::Poisoning => "something you ate disagrees with you",
            Ailment::Starvation => "so hungry you are growing weak",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoodKind {
    Bin,
    Dumpster,
    Tree,
    Garden,
    PetBowl,
    Takeaway,
}

impl FoodKind {
    pub fn name(self) -> &'static str {
        match self {
            FoodKind::Bin => "bin",
            FoodKind::Dumpster => "dumpster",
            FoodKind::Tree => "fruit tree",
            FoodKind::Garden => "garden",
            FoodKind::PetBowl => "pet bowl",
            FoodKind::Takeaway => "dropped takeaway",
        }
    }
    /// What this source offers; it feeds an animal only if its diet contains one of these.
    pub fn items(self) -> &'static [DietItem] {
        match self {
            FoodKind::Bin | FoodKind::Dumpster | FoodKind::Takeaway => &[DietItem::Scraps],
            FoodKind::Tree => &[DietItem::Fruit],
            FoodKind::Garden => &[
                DietItem::Vegetation,
                DietItem::Fruit,
                DietItem::Invertebrates,
                DietItem::Seeds,
                DietItem::Grain,
            ],
            FoodKind::PetBowl => &[DietItem::PetFood],
        }
    }
    /// Spoiled or scavenged food can make an animal ill.
    fn risky(self) -> bool {
        matches!(self, FoodKind::Bin | FoodKind::Dumpster | FoodKind::Takeaway)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaterKind {
    Pond,
    Drain,
    Puddle,
    PetBowl,
}

impl WaterKind {
    pub fn name(self) -> &'static str {
        match self {
            WaterKind::Pond => "pond",
            WaterKind::Drain => "drain",
            WaterKind::Puddle => "puddle",
            WaterKind::PetBowl => "pet bowl",
        }
    }
    fn risky(self) -> bool {
        matches!(self, WaterKind::Drain | WaterKind::Puddle)
    }
}

/// Why `Interact` did nothing. Never silent: each is journaled as `UseFailed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseFailure {
    NothingNearby,
    /// Food is here but is not part of this species' diet.
    WrongFood(FoodKind),
    /// Everything usable here has been picked clean.
    Empty,
    /// Neither hungry nor thirsty enough.
    NotNeeded,
}

impl UseFailure {
    pub fn note(self) -> String {
        match self {
            UseFailure::NothingNearby => "Nothing to eat or drink here.".to_string(),
            UseFailure::WrongFood(k) => format!("The {} has nothing you can eat.", k.name()),
            UseFailure::Empty => "Picked clean. Try again tomorrow night.".to_string(),
            UseFailure::NotNeeded => "You are not hungry or thirsty enough.".to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureCause {
    /// A person grabbed the animal.
    Human,
    /// A dog or cat cornered it and a person came.
    Pet,
    /// Pest control (traps, catchers); called by the future pest-control code.
    PestControl,
    /// Found asleep outside a den.
    FoundSleeping,
}

impl CaptureCause {
    pub fn name(self) -> &'static str {
        match self {
            CaptureCause::Human => "a person",
            CaptureCause::Pet => "a pet",
            CaptureCause::PestControl => "pest control",
            CaptureCause::FoundSleeping => "someone, while you slept in the open",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeathCause {
    Starved,
    Thirst,
    Exposure,
    Exhaustion,
    Illness,
    /// Captured while badly hurt.
    Captured,
}

impl DeathCause {
    pub fn note(self) -> &'static str {
        match self {
            DeathCause::Starved => "starved",
            DeathCause::Thirst => "died of thirst",
            DeathCause::Exposure => "died of cold",
            DeathCause::Exhaustion => "collapsed from exhaustion",
            DeathCause::Illness => "succumbed to illness",
            DeathCause::Captured => "was captured while badly hurt",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunOutcome {
    Died(DeathCause),
    /// The last day of the season passed with the animal alive.
    SeasonComplete,
    /// The crew pushed out the last holdouts: the neighbourhood is theirs.
    Takeover,
}

/// The summary shown when the run ends.
#[derive(Clone, Debug, PartialEq)]
pub struct RunSummary {
    pub outcome: RunOutcome,
    /// Day number on which it ended.
    pub day: u32,
    pub captures: u32,
    pub ticks: u64,
    pub health: f32,
    pub ailments: Vec<Ailment>,
}

/// The den summary card, built after every skip through the inactive hours.
#[derive(Clone, Debug, PartialEq)]
pub struct RestSummary {
    pub from_day: u32,
    pub to_day: u32,
    pub hours: f32,
    /// Slept in a den. If not, no healing, poor rest and a risk of being found.
    pub safe: bool,
    pub den: Option<Shelter>,
    pub health_before: f32,
    pub health_after: f32,
    pub hunger: f32,
    pub thirst: f32,
    pub fatigue: f32,
    pub warmth: f32,
    pub ailments: Vec<Ailment>,
    pub cleared: Vec<Ailment>,
}

// ---------------------------------------------------------------------------------------------
// Rules: tuning plus the species facts survival needs
// ---------------------------------------------------------------------------------------------

/// Read-only configuration of the survival module (not part of the hashed state: it is fixed for a run).
#[derive(Clone, Debug)]
pub struct Rules {
    pub tuning: Tuning,
    pub species: Species,
    pub diet: Vec<DietItem>,
    pub shelters: Vec<Shelter>,
    pub rates: SpeciesRates,
}

impl Rules {
    pub fn new(tuning: Tuning, species: Species) -> Result<Rules, SimError> {
        let db = SpeciesDb::load(SPECIES_DATA).map_err(|e| SimError::InvalidData(e.to_string()))?;
        let def = db
            .get(species.data_id())
            .ok_or_else(|| SimError::InvalidData(format!("species '{}' missing from species.ron", species.data_id())))?;
        let rates = tuning.rates(species).clone();
        Ok(Rules { diet: def.diet.clone(), shelters: def.shelters.clone(), rates, tuning, species })
    }

    /// Whether this species can eat from a source of the given kind.
    pub fn can_eat(&self, kind: FoodKind) -> bool {
        kind.items().iter().any(|i| self.diet.contains(i))
    }

    fn duration(&self, a: Ailment) -> f32 {
        let h = &self.tuning.health;
        match a {
            Ailment::Limp => h.limp_hours,
            Ailment::Mange => h.mange_hours,
            Ailment::Infection => h.infection_hours,
            Ailment::Poisoning => h.poisoning_hours,
            Ailment::Starvation => 0.0,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AilmentState {
    pub kind: Ailment,
    /// Hours of recovery left (den rest; poisoning also wears off awake). Unused for starvation,
    /// which ends when hunger does.
    pub hours_left: f32,
}

/// How far exposure has got; each stage is announced once as warmth falls through its level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExposureStage {
    /// Warmth at 35%: getting cold, find a den.
    Chilled,
    /// Warmth at 15%: shivering, health is next.
    Freezing,
    /// Warmth gone: the cold is hurting now.
    Exposed,
}

impl ExposureStage {
    pub const ALL: [ExposureStage; 3] = [ExposureStage::Chilled, ExposureStage::Freezing, ExposureStage::Exposed];
    /// Warmth at or below which the stage is announced.
    pub fn below(self) -> f32 {
        match self {
            ExposureStage::Chilled => 0.35,
            ExposureStage::Freezing => 0.15,
            ExposureStage::Exposed => 0.0,
        }
    }
    /// The warning shown to the player.
    pub fn note(self) -> &'static str {
        match self {
            ExposureStage::Chilled => "You are getting cold. Find a den to warm up.",
            ExposureStage::Freezing => "You are freezing! Get to a den soon or the cold will start to hurt.",
            ExposureStage::Exposed => "You are frozen through and losing health. Reach shelter now!",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoodSource {
    pub kind: FoodKind,
    pub pos: Vec2,
    /// Size of the source: reach is measured from its edge.
    pub radius: f32,
    pub stock: u32,
    pub max: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterSource {
    pub kind: WaterKind,
    pub pos: Vec2,
    pub radius: f32,
    /// For ponds: index of the water area in the map (reach is measured from its shore).
    pub area: Option<usize>,
    pub stock: u32,
    pub max: u32,
}

impl FoodSource {
    /// Metres from `pos` to the edge of the source (0 when inside it).
    pub fn reach_distance(&self, pos: Vec2) -> f32 {
        (dist(self.pos, pos) - self.radius).max(0.0)
    }
}

impl WaterSource {
    /// Metres from `pos` to the water's edge or the source (0 when at it); ponds are measured from the shore.
    pub fn reach_distance(&self, map: &MapData, pos: Vec2) -> f32 {
        match self.area {
            Some(i) => {
                let poly = &map.areas[i].polygon;
                if point_in_polygon(pos, poly) {
                    0.0
                } else {
                    edge_distance(pos, poly)
                }
            }
            None => (dist(self.pos, pos) - self.radius).max(0.0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SurvivalState {
    /// 0 = full, 1 = starving.
    pub hunger: f32,
    /// 0 = quenched, 1 = parched.
    pub thirst: f32,
    /// 0 = fresh, 1 = exhausted.
    pub fatigue: f32,
    /// 1 = warm, 0 = freezing.
    pub warmth: f32,
    /// 1 = unhurt, 0 = dead. Below `health.badly_hurt_below` the animal is badly hurt.
    pub health: f32,
    /// 1 = fresh, 0 = spent (sprint stamina).
    pub stamina: f32,
    pub ailments: Vec<AilmentState>,
    pub food: Vec<FoodSource>,
    pub water: Vec<WaterSource>,
    /// Shelter type of the den the animal stands at, if any (recomputed every tick).
    pub den: Option<Shelter>,
    /// Rest quality of that den (1.0 bare; improvements raise it), from `dens::Den::rest_quality`.
    pub den_quality: f32,
    pub captures: u32,
    /// Crew trust multiplier, 1 = untouched. Falls with every day lost to capture; the crew module reads it.
    pub crew_trust: f32,
    pub last_rest: Option<RestSummary>,
    /// Day the sources were last regrown for.
    last_day: u32,
    /// How much of the journal has been scanned for captures.
    journal_cursor: usize,
    /// Set once the run is over; the sim then refuses further steps.
    pub ended: Option<RunSummary>,
}

impl SurvivalState {
    /// Full needs, full health and no sources (tests and `World::new`); see `with_sources`.
    pub fn new() -> SurvivalState {
        SurvivalState {
            hunger: 0.0,
            thirst: 0.0,
            fatigue: 0.0,
            warmth: 1.0,
            health: 1.0,
            stamina: 1.0,
            ailments: Vec::new(),
            food: Vec::new(),
            water: Vec::new(),
            den: None,
            den_quality: 1.0,
            captures: 0,
            crew_trust: 1.0,
            last_rest: None,
            last_day: 1,
            journal_cursor: 0,
            ended: None,
        }
    }

    /// Fresh state with food and water placed from the map. Draws puddle spots from `rng`.
    pub fn with_sources(map: &MapData, humans: &HumansState, rules: &Rules, rng: &mut Rng, day: u32) -> SurvivalState {
        let src = &rules.tuning.sources;
        let mut food = Vec::new();
        let mut water = Vec::new();
        for p in &map.props {
            let (kind, radius, stock) = match p.kind {
                PropKind::Bin => (FoodKind::Bin, 0.5, src.bin_stock),
                PropKind::Dumpster => (FoodKind::Dumpster, 1.0, src.dumpster_stock),
                PropKind::Tree => (FoodKind::Tree, 1.0, src.tree_stock),
                PropKind::Bench => (FoodKind::Takeaway, 0.5, src.takeaway_stock),
                PropKind::Drain => {
                    water.push(WaterSource { kind: WaterKind::Drain, pos: p.pos, radius: 0.5, area: None, stock: UNLIMITED, max: UNLIMITED });
                    continue;
                }
                _ => continue,
            };
            food.push(FoodSource { kind, pos: p.pos, radius, stock, max: stock });
        }
        for (i, a) in map.areas.iter().enumerate() {
            match a.kind {
                AreaKind::Yard => {
                    let c = centroid(&a.polygon);
                    let half = a.polygon.iter().map(|q| dist(*q, c)).fold(0.0_f32, f32::max);
                    food.push(FoodSource {
                        kind: FoodKind::Garden,
                        pos: c,
                        radius: (half * 0.6).clamp(3.0, 8.0),
                        stock: src.garden_stock,
                        max: src.garden_stock,
                    });
                }
                AreaKind::Water => water.push(WaterSource {
                    kind: WaterKind::Pond,
                    pos: centroid(&a.polygon),
                    radius: 0.0,
                    area: Some(i),
                    stock: UNLIMITED,
                    max: UNLIMITED,
                }),
                AreaKind::Park | AreaKind::Field | AreaKind::Wood | AreaKind::Paved => {}
            }
        }
        // Households with a pet leave a bowl by the door: pet food and water.
        let mut bowled = Vec::new();
        for p in &humans.pets {
            if bowled.contains(&p.household) {
                continue;
            }
            bowled.push(p.household);
            let door = humans.households[p.household].door;
            food.push(FoodSource { kind: FoodKind::PetBowl, pos: door, radius: 0.8, stock: src.pet_bowl_stock, max: src.pet_bowl_stock });
            water.push(WaterSource { kind: WaterKind::PetBowl, pos: door, radius: 0.8, area: None, stock: src.pet_bowl_stock, max: src.pet_bowl_stock });
        }
        // Puddles at random walkable spots.
        let mut placed = 0;
        let mut tries = 0;
        while placed < src.puddle_count && tries < 500 {
            tries += 1;
            let p = Vec2::new(rng.unit_f32() * map.width, rng.unit_f32() * map.height);
            if map.is_blocked(p) {
                continue;
            }
            water.push(WaterSource { kind: WaterKind::Puddle, pos: p, radius: 1.0, area: None, stock: src.puddle_stock, max: src.puddle_stock });
            placed += 1;
        }
        SurvivalState { food, water, last_day: day, ..SurvivalState::new() }
    }

    pub fn has(&self, a: Ailment) -> bool {
        self.ailments.iter().any(|s| s.kind == a)
    }

    pub fn is_badly_hurt(&self, rules: &Rules) -> bool {
        self.health < rules.tuning.health.badly_hurt_below
    }

    /// The gait actually used this tick: running needs stamina, a rested body and a sound leg.
    pub fn effective_gait(&self, requested: Gait, rules: &Rules) -> Gait {
        if requested == Gait::Run
            && (self.stamina <= 0.0 || self.fatigue >= rules.tuning.needs.exhausted_at || self.has(Ailment::Limp))
        {
            Gait::Walk
        } else {
            requested
        }
    }

    /// Multiplier on movement speed from ailments.
    pub fn speed_factor(&self, rules: &Rules) -> f32 {
        let h = &rules.tuning.health;
        let mut f = 1.0;
        if self.has(Ailment::Limp) {
            f *= h.limp_speed_factor;
        }
        if self.has(Ailment::Starvation) {
            f *= h.starving_speed_factor;
        }
        f
    }

    fn cause_of_death(&self, rules: &Rules) -> DeathCause {
        let n = &rules.tuning.needs;
        if self.thirst >= n.dehydrated_at {
            DeathCause::Thirst
        } else if self.hunger >= n.starving_at {
            DeathCause::Starved
        } else if self.warmth <= 0.0 {
            DeathCause::Exposure
        } else if self.fatigue >= 1.0 {
            DeathCause::Exhaustion
        } else {
            DeathCause::Illness
        }
    }

    /// Regrow sources for each new day (capped so a long absence is cheap).
    fn sync_days(&mut self, day: u32, rules: &Rules) {
        if day <= self.last_day {
            return;
        }
        let n = (day - self.last_day).min(10);
        let grow = rules.tuning.sources.regrow_per_day.saturating_mul(n);
        for s in &mut self.food {
            s.stock = s.stock.saturating_add(grow).min(s.max);
        }
        for s in &mut self.water {
            if s.max != UNLIMITED {
                s.stock = s.stock.saturating_add(grow).min(s.max);
            }
        }
        self.last_day = day;
    }

    fn gain(&mut self, a: Ailment, rules: &Rules, ev: &mut Vec<EventKind>) {
        let hours = rules.duration(a);
        if let Some(s) = self.ailments.iter_mut().find(|s| s.kind == a) {
            s.hours_left = hours; // caught again: the clock restarts
        } else {
            self.ailments.push(AilmentState { kind: a, hours_left: hours });
            ev.push(EventKind::AilmentGained { ailment: a });
        }
    }

    fn clear(&mut self, a: Ailment, ev: &mut Vec<EventKind>) {
        if self.has(a) {
            self.ailments.retain(|s| s.kind != a);
            ev.push(EventKind::AilmentCleared { ailment: a });
        }
    }

    /// Advance the body by `hours` in the given posture. The one place needs, health and ailments change
    /// with time; used per tick while awake and per hour while asleep.
    fn body_update(&mut self, rules: &Rules, hours: f32, posture: Posture, den: bool) -> Vec<EventKind> {
        let n = &rules.tuning.needs;
        let h = &rules.tuning.health;
        let rates = &rules.rates;
        let mut ev = Vec::new();
        let sleeping = posture == Posture::Sleep;
        let still = posture == Posture::Still;
        let in_den_rest = den && (sleeping || still);
        let drain = if in_den_rest || sleeping { n.rest_drain_factor } else { 1.0 };

        self.hunger = (self.hunger + n.hunger_per_hour * rates.hunger * drain * hours).min(1.0);
        self.thirst = (self.thirst + n.thirst_per_hour * rates.thirst * drain * hours).min(1.0);

        let fatigue_delta = match posture {
            Posture::Moving(g) => {
                let run = if g == Gait::Run { n.run_fatigue_factor } else { 1.0 };
                n.fatigue_per_hour * rates.fatigue * run * hours
            }
            Posture::Still => -(if den { n.den_rest_per_hour * self.den_quality } else { n.open_rest_per_hour }) * hours,
            Posture::Sleep => {
                -n.sleep_rest_per_hour * (if den { self.den_quality } else { rules.tuning.capture.unsafe_rest_factor }) * hours
            }
        };
        self.fatigue = (self.fatigue + fatigue_delta).clamp(0.0, 1.0);

        let warmth_before = self.warmth;
        if in_den_rest {
            self.warmth = (self.warmth + n.den_warmth_per_hour * hours).min(1.0);
        } else {
            let mange = if self.has(Ailment::Mange) { h.mange_warmth_factor } else { 1.0 };
            self.warmth = (self.warmth - n.warmth_per_hour * rates.warmth * mange * hours).max(0.0);
        }

        // Warn on the way down, once per threshold, before the cold starts to hurt.
        for stage in ExposureStage::ALL {
            if warmth_before > stage.below() && self.warmth <= stage.below() {
                ev.push(EventKind::ExposureWarning { stage });
            }
        }

        let mut dmg = 0.0;
        if self.hunger >= n.starving_at {
            dmg += h.starve_damage_per_hour;
        }
        if self.thirst >= n.dehydrated_at {
            dmg += h.thirst_damage_per_hour;
        }
        if self.warmth <= 0.0 {
            dmg += h.exposure_damage_per_hour;
        }
        if self.fatigue >= 1.0 {
            dmg += h.exhaustion_damage_per_hour;
        }
        if self.has(Ailment::Infection) {
            dmg += h.infection_damage_per_hour;
        }
        if self.has(Ailment::Poisoning) {
            dmg += h.poison_damage_per_hour;
        }
        self.health -= dmg * hours;

        let needs_ok = self.hunger < n.starving_at && self.thirst < n.dehydrated_at;
        if in_den_rest && needs_ok {
            // Ailments slow recovery.
            let scale = if sleeping { 1.0 } else { 0.5 };
            self.health += h.rest_heal_per_hour * scale * self.den_quality / (1.0 + self.ailments.len() as f32) * hours;
        }
        self.health = self.health.clamp(0.0, 1.0);

        // Ailment timers: den rest cures; poisoning also wears off on its own.
        let mut done = Vec::new();
        for s in &mut self.ailments {
            let ticking = match s.kind {
                Ailment::Starvation => false,
                Ailment::Poisoning => true,
                _ => in_den_rest,
            };
            if ticking {
                s.hours_left -= hours;
                if s.hours_left <= 0.0 {
                    done.push(s.kind);
                }
            }
        }
        for a in done {
            self.clear(a, &mut ev);
        }
        if self.hunger >= n.starving_at && !self.has(Ailment::Starvation) {
            self.gain(Ailment::Starvation, rules, &mut ev);
        } else if self.hunger < n.starvation_clears_below {
            self.clear(Ailment::Starvation, &mut ev);
        }
        ev
    }

    fn end(&mut self, shared: &mut Shared, outcome: RunOutcome, day: u32) {
        if self.ended.is_some() {
            return;
        }
        let summary = RunSummary {
            outcome,
            day,
            captures: self.captures,
            ticks: shared.tick,
            health: self.health,
            ailments: self.ailments.iter().map(|s| s.kind).collect(),
        };
        shared.journal.push(Event { tick: shared.tick, kind: EventKind::RunEnded(summary.clone()) });
        self.ended = Some(summary);
    }

    /// Ends the run in victory: the takeover succeeded (see `sabotage`).
    pub fn end_takeover(&mut self, shared: &mut Shared) {
        let day = shared.clock.day;
        self.end(shared, RunOutcome::Takeover, day);
    }

    /// Ends the run with `SeasonComplete` once the configured number of days has passed.
    pub fn check_season(&mut self, shared: &mut Shared, rules: &Rules) {
        if self.ended.is_none() && shared.clock.day > rules.tuning.season_days {
            // The summary reports the last day played, not the day after.
            self.end(shared, RunOutcome::SeasonComplete, rules.tuning.season_days);
        }
    }

    // ----- eating and drinking -------------------------------------------------------------------

    fn resolve_use(&self, map: &MapData, rules: &Rules, pos: Vec2) -> Result<Target, UseFailure> {
        let src = &rules.tuning.sources;
        let near_food: Vec<(usize, f32)> = self
            .food
            .iter()
            .enumerate()
            .map(|(i, s)| (i, s.reach_distance(pos)))
            .filter(|(_, d)| *d <= src.reach_m)
            .collect();
        let near_water: Vec<(usize, f32)> = self
            .water
            .iter()
            .enumerate()
            .map(|(i, s)| (i, s.reach_distance(map, pos)))
            .filter(|(_, d)| *d <= src.reach_m)
            .collect();
        if near_food.is_empty() && near_water.is_empty() {
            return Err(UseFailure::NothingNearby);
        }
        let (want_food, want_water) = (self.hunger >= src.full_below, self.thirst >= src.full_below);
        let mut best: Option<(f32, f32, Target)> = None;
        let (mut any_usable, mut any_empty) = (false, false);
        let consider = |need: f32, d: f32, t: Target, best: &mut Option<(f32, f32, Target)>| {
            if best.map_or(true, |(bn, bd, _)| need > bn || (need == bn && d < bd)) {
                *best = Some((need, d, t));
            }
        };
        for &(i, d) in &near_food {
            let s = &self.food[i];
            if !rules.can_eat(s.kind) {
                continue;
            }
            if s.stock == 0 {
                any_empty = true;
                continue;
            }
            any_usable = true;
            if want_food {
                consider(self.hunger, d, Target::Food(i), &mut best);
            }
        }
        for &(i, d) in &near_water {
            let s = &self.water[i];
            if s.stock == 0 {
                any_empty = true;
                continue;
            }
            any_usable = true;
            if want_water {
                consider(self.thirst, d, Target::Water(i), &mut best);
            }
        }
        match best {
            Some((_, _, t)) => Ok(t),
            None if any_usable => Err(UseFailure::NotNeeded),
            None if any_empty => Err(UseFailure::Empty),
            None => {
                let nearest = near_food
                    .iter()
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| self.food[*i].kind)
                    .expect("something was nearby and none of it was water");
                Err(UseFailure::WrongFood(nearest))
            }
        }
    }

    /// What `Interact` would do at `pos` right now (for the client's prompt).
    pub fn preview_use(&self, map: &MapData, rules: &Rules, pos: Vec2) -> Result<UseTarget, UseFailure> {
        self.resolve_use(map, rules, pos).map(|t| match t {
            Target::Food(i) => UseTarget::Food(self.food[i].kind),
            Target::Water(i) => UseTarget::Water(self.water[i].kind),
        })
    }

    /// Handle `Command::Interact`: eat or drink at the best source in reach, or journal why not.
    /// A seed from a pot or a bed: a mouthful (tops up hunger a little; a squirrel lives on them).
    pub fn eat_seeds(&mut self, rules: &Rules) {
        let _ = rules;
        self.hunger = (self.hunger - 0.01).max(0.0);
    }

    pub fn interact(&mut self, shared: &mut Shared, map: &MapData, rules: &Rules, humans: &mut HumansState) {
        if self.ended.is_some() {
            return;
        }
        let pos = shared.bodies[&shared.player].pos;
        let src = &rules.tuning.sources;
        let tick = shared.tick;
        let mut ev = Vec::new();
        match self.resolve_use(map, rules, pos) {
            Err(why) => ev.push(EventKind::UseFailed { why }),
            Ok(Target::Food(i)) => {
                let s = &mut self.food[i];
                s.stock -= 1;
                let (kind, at) = (s.kind, s.pos);
                self.hunger = (self.hunger - src.meal).max(0.0);
                let loud = matches!(kind, FoodKind::Bin | FoodKind::Dumpster);
                let radius = if loud { src.eat_noise_m } else { src.eat_noise_m * 0.4 };
                humans.emit_noise(at, radius, NoiseSource::Player).expect("tuning validated: positive noise radius");
                ev.push(EventKind::Ate { kind });
                if kind.risky() && shared.rng.below(1000) < src.dirty_sick_permille {
                    self.gain(Ailment::Poisoning, rules, &mut ev);
                }
            }
            Ok(Target::Water(i)) => {
                let s = &mut self.water[i];
                if s.stock != UNLIMITED {
                    s.stock -= 1;
                }
                let kind = s.kind;
                self.thirst = (self.thirst - src.drink).max(0.0);
                ev.push(EventKind::Drank { kind });
                if kind.risky() && shared.rng.below(1000) < src.dirty_sick_permille {
                    self.gain(Ailment::Poisoning, rules, &mut ev);
                }
            }
        }
        for kind in ev {
            shared.journal.push(Event { tick, kind });
        }
    }

    // ----- sleeping ------------------------------------------------------------------------------

    /// Sleep through `ticks` of inactive hours (the clock has already been advanced; `from_day` is the day
    /// slept from). Safe in a den: full rest and healing. Outside one: poor rest, no healing, exposure and a
    /// chance each hour of being found and captured. Journals a `Rested` summary card.
    pub fn sleep(
        &mut self,
        shared: &mut Shared,
        map: &MapData,
        rules: &Rules,
        humans: &mut HumansState,
        dens: &DensState,
        ticks: u32,
        from_day: u32,
    ) -> SleepOutcome {
        if self.ended.is_some() {
            return SleepOutcome::Ended;
        }
        self.sync_days(shared.clock.day, rules);
        let pos = shared.bodies[&shared.player].pos;
        let site = crate::dens::usable_site_at(dens, map, pos, rules);
        let den = site.map(|s| s.shelter);
        self.den = den;
        self.den_quality = site.map_or(1.0, |s| dens.rest_quality_at(s.key));
        let safe = den.is_some();
        let total = ticks as f32 / TICKS_PER_HOUR as f32;
        let (health_before, ails_before) = (self.health, self.ailments.iter().map(|s| s.kind).collect::<Vec<_>>());
        let mut left = total;
        while left > 1e-4 {
            let chunk = left.min(1.0);
            left -= chunk;
            let ev = self.body_update(rules, chunk, Posture::Sleep, safe);
            for kind in ev {
                shared.journal.push(Event { tick: shared.tick, kind });
            }
            if self.health <= 0.0 {
                let cause = self.cause_of_death(rules);
                self.end(shared, RunOutcome::Died(cause), shared.clock.day);
                return SleepOutcome::Ended;
            }
            if !safe {
                let p = (rules.tuning.capture.unsafe_found_permille_per_hour as f32 * chunk) as u32;
                if p > 0 && shared.rng.below(1000) < p {
                    return match capture_player(self, shared, map, rules, humans, CaptureCause::FoundSleeping) {
                        CaptureResult::Killed | CaptureResult::AlreadyOver => SleepOutcome::Ended,
                        CaptureResult::WokeInBin => SleepOutcome::Captured,
                    };
                }
            }
        }
        self.stamina = 1.0;
        let cleared: Vec<Ailment> =
            ails_before.iter().copied().filter(|a| !self.has(*a)).collect();
        let summary = RestSummary {
            from_day,
            to_day: shared.clock.day,
            hours: total,
            safe,
            den,
            health_before,
            health_after: self.health,
            hunger: self.hunger,
            thirst: self.thirst,
            fatigue: self.fatigue,
            warmth: self.warmth,
            ailments: self.ailments.iter().map(|s| s.kind).collect(),
            cleared,
        };
        shared.journal.push(Event { tick: shared.tick, kind: EventKind::Rested(summary.clone()) });
        self.last_rest = Some(summary);
        SleepOutcome::Rested
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Posture {
    Moving(Gait),
    /// Awake and standing still (resting if in a den).
    Still,
    Sleep,
}

#[derive(Clone, Copy)]
enum Target {
    Food(usize),
    Water(usize),
}

/// What `Interact` would use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseTarget {
    Food(FoodKind),
    Water(WaterKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SleepOutcome {
    Rested,
    /// Found asleep and captured; the animal has already woken in a bin days later.
    Captured,
    /// Died (or was killed) while asleep; the run is over.
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureResult {
    WokeInBin,
    /// Captured while badly hurt: the run is over.
    Killed,
    AlreadyOver,
}

// ---------------------------------------------------------------------------------------------
// Geometry and dens
// ---------------------------------------------------------------------------------------------

fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f32;
    Vec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= f32::EPSILON { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0) };
    dist(p, Vec2::new(a.x + dx * t, a.y + dy * t))
}

/// Distance from `p` to the nearest edge of a closed polygon.
fn edge_distance(p: Vec2, poly: &[Vec2]) -> f32 {
    let mut best = f32::MAX;
    for i in 0..poly.len() {
        best = best.min(seg_dist(p, poly[i], poly[(i + 1) % poly.len()]));
    }
    best
}

/// The shelter type available at `pos`, if the animal is at a spot its species really uses (see
/// `dens::site_at`). Ignores whether humans have cleared the site; use `dens::usable_site_at` for that.
pub fn den_at(map: &MapData, pos: Vec2, rules: &Rules) -> Option<Shelter> {
    crate::dens::site_at(map, pos, rules).map(|s| s.shelter)
}

// ---------------------------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------------------------

/// The player is captured. If already badly hurt this kills and ends the run. Otherwise the animal wakes
/// days later in the nearest bin or dumpster, badly hurt, with new ailments; hunger and thirst are capped;
/// the crew's trust drifts down and the humans become more alert. Other modules (pest control) call this.
pub fn capture_player(
    st: &mut SurvivalState,
    shared: &mut Shared,
    map: &MapData,
    rules: &Rules,
    humans: &mut HumansState,
    cause: CaptureCause,
) -> CaptureResult {
    if st.ended.is_some() {
        return CaptureResult::AlreadyOver;
    }
    st.captures += 1;
    let cap = &rules.tuning.capture;
    if st.is_badly_hurt(rules) {
        st.end(shared, RunOutcome::Died(DeathCause::Captured), shared.clock.day);
        return CaptureResult::Killed;
    }

    let before = shared.clock.clone();
    let caught_at = shared.bodies[&shared.player].pos;
    let days = cap.days_min + shared.rng.below(cap.days_max - cap.days_min + 1);
    let start = shared.species.active_hours().start_hour() * TICKS_PER_HOUR;
    let elapsed = days as i64 * TICKS_PER_DAY as i64 + start as i64 - before.tick_of_day as i64;
    debug_assert!(elapsed > 0);
    let elapsed = elapsed as u32;
    shared.clock = Clock { day: before.day + days, tick_of_day: start };

    // Wake in the nearest bin or dumpster (the map's spawn if it has none).
    let woke_at = map
        .props
        .iter()
        .filter(|p| matches!(p.kind, PropKind::Bin | PropKind::Dumpster))
        .min_by(|a, b| dist(a.pos, caught_at).total_cmp(&dist(b.pos, caught_at)))
        .map_or(map.spawn, |p| p.pos);
    let player = shared.player;
    if let Some(b) = shared.bodies.get_mut(&player) {
        b.pos = woke_at;
    }

    let hours = elapsed as f32 / TICKS_PER_HOUR as f32;
    let n = &rules.tuning.needs;
    let was_starving = st.hunger >= n.starving_at;
    st.hunger = (st.hunger + n.hunger_per_hour * rules.rates.hunger * n.rest_drain_factor * hours).min(cap.need_cap);
    st.thirst = (st.thirst + n.thirst_per_hour * rules.rates.thirst * n.rest_drain_factor * hours).min(cap.need_cap);
    st.fatigue = 0.3;
    st.warmth = 0.5;
    st.stamina = 1.0;
    st.health = st.health.min(cap.health_after);

    // Ailments picked up in captivity: distinct picks from limp, mange, infection, poisoning.
    let mut ev = Vec::new();
    let mut pool = vec![Ailment::Limp, Ailment::Mange, Ailment::Infection, Ailment::Poisoning];
    let k = cap.ailments_min + shared.rng.below(cap.ailments_max - cap.ailments_min + 1);
    for _ in 0..k.min(pool.len() as u32) {
        let i = shared.rng.below(pool.len() as u32) as usize;
        let a = pool.remove(i);
        st.gain(a, rules, &mut ev);
    }
    if was_starving || st.hunger >= n.starving_at {
        st.gain(Ailment::Starvation, rules, &mut ev);
    }
    st.sync_days(shared.clock.day, rules);

    // The neighbourhood remembers: humans start the new night more alert; the crew trusts you less.
    humans.vigilance = (humans.vigilance + cap.vigilance_per_capture).min(cap.vigilance_max);
    st.crew_trust = (st.crew_trust - cap.trust_loss_per_day * days as f32).max(0.0);
    let elapsed_s = humans.plan_s() as u32 + elapsed / crate::TICKS_PER_SECOND;
    humans.settle(shared, elapsed_s);
    let player = shared.player;
    let _ = shared.movers.place(player, woke_at);
    humans.prev_player = Some(woke_at);

    let tick = shared.tick;
    shared.journal.push(Event { tick, kind: EventKind::Captured { cause, days, woke_at } });
    for kind in ev {
        shared.journal.push(Event { tick, kind });
    }
    st.last_rest = None;
    CaptureResult::WokeInBin
}

/// Find captures made this tick (a human's `PlayerCaught`, or a chasing pet in range) and resolve them.
/// Runs after the humans step.
pub fn resolve_captures(
    st: &mut SurvivalState,
    shared: &mut Shared,
    map: &MapData,
    rules: &Rules,
    humans: &mut HumansState,
) {
    let start = st.journal_cursor.min(shared.journal.len());
    let mut cause = None;
    if st.ended.is_none() {
        for e in &shared.journal[start..] {
            if let EventKind::PlayerCaught { by } = e.kind {
                cause = Some(if humans.pets.iter().any(|p| p.id == by) { CaptureCause::Pet } else { CaptureCause::Human });
                break;
            }
        }
        if cause.is_none() {
            let player = shared.bodies[&shared.player].pos;
            let range = rules.tuning.capture.pet_catch_range_m;
            let cornered = humans.pets.iter().any(|p| {
                p.presence == Presence::Outside
                    && p.mind.alert == Alert::Chasing
                    && shared.bodies.get(&p.id).map_or(false, |b| dist(b.pos, player) <= range)
            });
            if cornered {
                cause = Some(CaptureCause::Pet);
            }
        }
    }
    if let Some(c) = cause {
        capture_player(st, shared, map, rules, humans, c);
    }
    st.journal_cursor = shared.journal.len();
}

// ---------------------------------------------------------------------------------------------
// Per-tick step
// ---------------------------------------------------------------------------------------------

/// Per-tick survival update. `gait_used` is the gait of this tick's movement, if any (standing still = `None`).
pub fn step_survival(
    st: &mut SurvivalState,
    shared: &mut Shared,
    map: &MapData,
    rules: &Rules,
    dens: &DensState,
    gait_used: Option<Gait>,
) {
    if st.ended.is_some() {
        return;
    }
    st.sync_days(shared.clock.day, rules);
    let pos = shared.bodies[&shared.player].pos;
    let site = crate::dens::usable_site_at(dens, map, pos, rules);
    let den = site.map(|s| s.shelter);
    st.den = den;
    st.den_quality = site.map_or(1.0, |s| dens.rest_quality_at(s.key));
    let posture = gait_used.map_or(Posture::Still, Posture::Moving);
    let ev = st.body_update(rules, TICK_HOURS, posture, den.is_some());
    for kind in ev {
        shared.journal.push(Event { tick: shared.tick, kind });
    }
    if gait_used == Some(Gait::Run) {
        st.stamina = (st.stamina - STAMINA_DRAIN_RUN).max(0.0);
    } else {
        st.stamina = (st.stamina + STAMINA_REGEN).min(1.0);
    }
    if st.health <= 0.0 {
        let cause = st.cause_of_death(rules);
        st.end(shared, RunOutcome::Died(cause), shared.clock.day);
    }
}

// ---------------------------------------------------------------------------------------------
// Hashing
// ---------------------------------------------------------------------------------------------

fn hash_vec(h: &mut Hasher, v: Vec2) {
    h.write_f32(v.x);
    h.write_f32(v.y);
}

impl Default for SurvivalState {
    fn default() -> Self {
        Self::new()
    }
}

impl StateHash for SurvivalState {
    fn hash_into(&self, h: &mut Hasher) {
        for v in [self.hunger, self.thirst, self.fatigue, self.warmth, self.health, self.stamina, self.crew_trust] {
            h.write_f32(v);
        }
        h.write_u64(self.ailments.len() as u64);
        for a in &self.ailments {
            h.write_u8(a.kind as u8);
            h.write_f32(a.hours_left);
        }
        h.write_u64(self.food.len() as u64);
        for s in &self.food {
            h.write_u8(s.kind as u8);
            hash_vec(h, s.pos);
            h.write_f32(s.radius);
            h.write_u32(s.stock);
            h.write_u32(s.max);
        }
        h.write_u64(self.water.len() as u64);
        for s in &self.water {
            h.write_u8(s.kind as u8);
            hash_vec(h, s.pos);
            h.write_f32(s.radius);
            h.write_u64(s.area.map_or(u64::MAX, |a| a as u64));
            h.write_u32(s.stock);
            h.write_u32(s.max);
        }
        h.write_u8(self.den.map_or(255, |d| d as u8));
        h.write_f32(self.den_quality);
        h.write_u32(self.captures);
        h.write_u32(self.last_day);
        h.write_u64(self.journal_cursor as u64);
        match &self.ended {
            None => h.write_u8(0),
            Some(s) => {
                h.write_u8(1);
                h.write_u32(s.day);
                h.write_u64(s.ticks);
                h.write_u32(s.captures);
                match s.outcome {
                    RunOutcome::SeasonComplete => h.write_u8(255),
                    RunOutcome::Takeover => h.write_u8(254),
                    RunOutcome::Died(c) => h.write_u8(c as u8),
                }
            }
        }
        // `last_rest` is a UI copy of a journal event, fully determined by the state above.
    }
}
