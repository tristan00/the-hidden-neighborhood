use area::geom::{centroid, dist_to_polygon};
use crate::command::Gait;
use crate::dens::DensState;
use crate::features::{area_food, area_water, bin_positions, prop_food, prop_water, thing_food_kind, thing_source_food, yard_food, yard_water};
use crate::tuning::{SpeciesRates, Tuning};
use crate::{emit, hash_fields, named, Event, EventKind, Shared, SimError};
use sim::clock::{Clock, TICKS_PER_DAY, TICKS_PER_HOUR};
use sim::core::hash::{Hasher, StateHash};
use sim::core::rng::Rng;
use sim::humans::{HumansState, NoiseSource, Presence, ThingKind};
use sim::map::{Cover, MapData, Vec2};
use sim::species::{DietItem, Shelter, Species, SpeciesDb};

const SPECIES_DATA: &str = include_str!("../../../assets/data/species.ron");
const TICK_HOURS: f32 = 1.0 / TICKS_PER_HOUR as f32;
const STAMINA_DRAIN_RUN: f32 = 0.002;
const STAMINA_REGEN: f32 = 0.001;
pub const UNLIMITED: u32 = u32::MAX;

named!(Ailment { Limp => "limp", Mange => "mange", Infection => "infection", Poisoning => "poisoning", Starvation => "starvation" });
impl Ailment {
    pub fn name(self) -> &'static str { self.word() }
}

named!(FoodKind { Bin => "bin", Dumpster => "dumpster", Tree => "fruit tree", Garden => "garden", PetBowl => "pet bowl", Takeaway => "dropped takeaway" });
impl FoodKind {
    pub fn name(self) -> &'static str { self.word() }
    pub fn items(self) -> &'static [DietItem] {
        match self {
            FoodKind::Bin | FoodKind::Dumpster | FoodKind::Takeaway => &[DietItem::Scraps],
            FoodKind::Tree => &[DietItem::Fruit],
            FoodKind::Garden => &[DietItem::Vegetation, DietItem::Fruit, DietItem::Invertebrates, DietItem::Seeds, DietItem::Grain],
            FoodKind::PetBowl => &[DietItem::PetFood],
        }
    }
    fn risky(self) -> bool { matches!(self, FoodKind::Bin | FoodKind::Dumpster | FoodKind::Takeaway) }
}

named!(WaterKind { Pond => "pond", Drain => "drain", Puddle => "puddle", PetBowl => "pet bowl" });
impl WaterKind {
    pub fn name(self) -> &'static str { self.word() }
    fn risky(self) -> bool { matches!(self, WaterKind::Drain | WaterKind::Puddle) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseFailure {
    NothingNearby,
    WrongFood(FoodKind),
    Empty,
    NotNeeded,
}

impl UseFailure {
    pub fn note(self) -> String {
        match self {
            UseFailure::NothingNearby => "Nothing to eat or drink here.".into(),
            UseFailure::WrongFood(k) => format!("The {} has nothing you can eat.", k.name()),
            UseFailure::Empty => "Picked clean. Try again tomorrow night.".into(),
            UseFailure::NotNeeded => "You are not hungry or thirsty enough.".into(),
        }
    }
}

named!(CaptureCause {
    Human => "a person",
    Pet => "a pet",
    PestControl => "pest control",
    FoundSleeping => "someone, while you slept in the open",
});
impl CaptureCause {
    pub fn name(self) -> &'static str { self.word() }
}

named!(DeathCause {
    Starved => "starved",
    Thirst => "died of thirst",
    Exposure => "died of cold",
    Exhaustion => "collapsed from exhaustion",
    Illness => "succumbed to illness",
    Captured => "was captured while badly hurt",
    Mauled => "was killed in a fight",
});
impl DeathCause {
    pub fn note(self) -> &'static str { self.word() }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunSummary {
    pub cause: DeathCause,
    pub day: u32,
    pub captures: u32,
    pub ticks: u64,
    pub health: f32,
    pub ailments: Vec<Ailment>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RestSummary {
    pub from_day: u32,
    pub to_day: u32,
    pub hours: f32,
    pub safe: bool,
    pub den: Option<Shelter>,
}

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
        let def = db.get(species.data_id()).ok_or_else(|| SimError::InvalidData(format!("species '{}' missing from species.ron", species.data_id())))?;
        let rates = tuning.rates(species).clone();
        Ok(Rules { diet: def.diet.clone(), shelters: def.shelters.clone(), rates, tuning, species })
    }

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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AilmentState {
    pub kind: Ailment,
    pub hours_left: f32,
}

impl StateHash for AilmentState {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.kind as u8, self.hours_left);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExposureStage {
    Chilled,
    Freezing,
    Exposed,
}

impl ExposureStage {
    pub const ALL: [ExposureStage; 3] = [ExposureStage::Chilled, ExposureStage::Freezing, ExposureStage::Exposed];
    pub fn below(self) -> f32 { [0.35, 0.15, 0.0][self as usize] }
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
    pub radius: f32,
    pub area: Option<usize>,
    pub stock: u32,
    pub max: u32,
    pub thing: Option<u32>,
}

impl StateHash for FoodSource {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.kind as u8, self.pos, self.radius, self.area, self.stock, self.max, self.thing);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterSource {
    pub kind: WaterKind,
    pub pos: Vec2,
    pub radius: f32,
    pub area: Option<usize>,
    pub stock: u32,
    pub max: u32,
}

impl StateHash for WaterSource {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.kind as u8, self.pos, self.radius, self.area, self.stock, self.max);
    }
}

impl FoodSource {
    pub fn reach_distance(&self, map: &MapData, pos: Vec2) -> f32 {
        match self.area {
            Some(i) => {
                let c = map.footing(pos).cover;
                if c.carriageway() || matches!(c, Cover::Sidewalk | Cover::Paved | Cover::Drive | Cover::Bay) {
                    return f32::INFINITY;
                }
                dist_to_polygon(pos, &map.areas[i].polygon)
            }
            None => (self.pos.dist(pos) - self.radius).max(0.0),
        }
    }
}

impl WaterSource {
    pub fn reach_distance(&self, map: &MapData, pos: Vec2) -> f32 {
        match self.area {
            Some(i) => dist_to_polygon(pos, &map.areas[i].polygon),
            None => (self.pos.dist(pos) - self.radius).max(0.0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SurvivalState {
    pub hunger: f32,
    pub thirst: f32,
    pub fatigue: f32,
    pub warmth: f32,
    pub health: f32,
    pub stamina: f32,
    pub ailments: Vec<AilmentState>,
    pub food: Vec<FoodSource>,
    pub water: Vec<WaterSource>,
    pub den: Option<Shelter>,
    pub den_quality: f32,
    pub captures: u32,
    pub at_hq: bool,
    pub mauled: bool,
    last_day: u32,
    journal_cursor: usize,
    pub ended: Option<RunSummary>,
}

fn stock_for(kind: FoodKind, src: &crate::tuning::Sources) -> u32 {
    match kind {
        FoodKind::Bin => src.bin_stock,
        FoodKind::Dumpster => src.dumpster_stock,
        FoodKind::Tree => src.tree_stock,
        FoodKind::Garden => src.garden_stock,
        FoodKind::PetBowl => src.pet_bowl_stock,
        FoodKind::Takeaway => src.takeaway_stock,
    }
}

impl SurvivalState {
    pub fn new() -> SurvivalState {
        SurvivalState {
            hunger: 0.0, thirst: 0.0, fatigue: 0.0, warmth: 1.0, health: 1.0, stamina: 1.0,
            ailments: Vec::new(), food: Vec::new(), water: Vec::new(), den: None, den_quality: 1.0,
            captures: 0, at_hq: false, mauled: false, last_day: 1, journal_cursor: 0, ended: None,
        }
    }

    pub fn with_sources(map: &MapData, humans: &HumansState, rules: &Rules, rng: &mut Rng, day: u32) -> SurvivalState {
        let src = &rules.tuning.sources;
        let mut food = Vec::new();
        let mut water = Vec::new();
        for p in &map.props {
            if let Some((kind, radius)) = prop_food(p.kind) {
                let stock = if p.kind == sim::map::PropKind::Compost { src.bin_stock } else { stock_for(kind, src) };
                food.push(FoodSource { kind, pos: p.pos, radius, area: None, stock, max: stock, thing: None });
            } else if let Some((kind, radius)) = prop_water(p.kind) {
                water.push(WaterSource { kind, pos: p.pos, radius, area: None, stock: UNLIMITED, max: UNLIMITED });
            }
        }
        for (ti, t) in humans.plan.things.iter().enumerate() {
            let Some((kind, radius)) = thing_source_food(t.kind) else { continue };
            let stock = if matches!(t.kind, ThingKind::Compost | ThingKind::RaisedBed) { src.bin_stock } else { stock_for(kind, src) };
            if let Some(existing) = food.iter_mut().find(|f| f.kind == kind && f.pos.dist(t.pos) < 0.8) {
                existing.thing.get_or_insert(ti as u32);
            } else {
                food.push(FoodSource { kind, pos: t.pos, radius, area: None, stock, max: stock, thing: Some(ti as u32) });
            }
        }
        for (i, a) in map.areas.iter().enumerate() {
            if area_food(a.kind) {
                food.push(FoodSource { kind: FoodKind::Garden, pos: centroid(&a.polygon), radius: 0.0, area: Some(i), stock: src.garden_stock, max: src.garden_stock, thing: None });
            }
            if area_water(a.kind) {
                water.push(WaterSource { kind: WaterKind::Pond, pos: centroid(&a.polygon), radius: 0.0, area: Some(i), stock: UNLIMITED, max: UNLIMITED });
            }
        }
        for y in map.yard_objects.iter().filter(|y| !y.outline.is_empty()) {
            if yard_food(y.kind) {
                food.push(FoodSource { kind: FoodKind::Garden, pos: centroid(&y.outline), radius: 1.4, area: None, stock: src.garden_stock, max: src.garden_stock, thing: None });
            } else if yard_water(y.kind) {
                water.push(WaterSource { kind: WaterKind::Pond, pos: centroid(&y.outline), radius: 1.4, area: None, stock: UNLIMITED, max: UNLIMITED });
            }
        }
        let mut bowled = Vec::new();
        for p in &humans.pets {
            if bowled.contains(&p.household) {
                continue;
            }
            bowled.push(p.household);
            let prop = humans.plan.households.get(p.household).map(|hh| hh.property);
            let has_thing_bowl = prop.is_some_and(|pr| humans.plan.things.iter().any(|t| t.kind == ThingKind::PetBowl && t.property == Some(pr)));
            let door = humans.households[p.household].door;
            if !has_thing_bowl {
                food.push(FoodSource { kind: FoodKind::PetBowl, pos: door, radius: 0.8, area: None, stock: src.pet_bowl_stock, max: src.pet_bowl_stock, thing: None });
            }
            water.push(WaterSource { kind: WaterKind::PetBowl, pos: door, radius: 0.8, area: None, stock: src.pet_bowl_stock, max: src.pet_bowl_stock });
        }
        let (mut placed, mut tries) = (0, 0);
        while placed < src.puddle_count && tries < 500 {
            tries += 1;
            let p = Vec2::new(rng.unit_f32() * map.width, rng.unit_f32() * map.height);
            if !map.is_blocked(p) {
                water.push(WaterSource { kind: WaterKind::Puddle, pos: p, radius: 1.0, area: None, stock: src.puddle_stock, max: src.puddle_stock });
                placed += 1;
            }
        }
        SurvivalState { food, water, last_day: day, ..SurvivalState::new() }
    }

    pub fn wound(&mut self, shared: &mut Shared, rules: &Rules, ailment: Ailment) {
        let mut ev = Vec::new();
        self.gain(ailment, rules, &mut ev);
        ev.into_iter().for_each(|kind| emit(shared, kind));
    }

    pub fn sheltered(&self) -> bool { self.den.is_some() || self.at_hq }
    pub fn has(&self, a: Ailment) -> bool { self.ailments.iter().any(|s| s.kind == a) }
    pub fn is_badly_hurt(&self, rules: &Rules) -> bool { self.health < rules.tuning.health.badly_hurt_below }

    pub fn effective_gait(&self, requested: Gait, rules: &Rules) -> Gait {
        if requested == Gait::Run && (self.stamina <= 0.0 || self.fatigue >= rules.tuning.needs.exhausted_at || self.has(Ailment::Limp)) {
            Gait::Walk
        } else {
            requested
        }
    }

    pub fn speed_factor(&self, rules: &Rules) -> f32 {
        let h = &rules.tuning.health;
        (if self.has(Ailment::Limp) { h.limp_speed_factor } else { 1.0 })
            * (if self.has(Ailment::Starvation) { h.starving_speed_factor } else { 1.0 })
    }

    fn cause_of_death(&self, rules: &Rules) -> DeathCause {
        let n = &rules.tuning.needs;
        if self.mauled { DeathCause::Mauled }
        else if self.thirst >= n.dehydrated_at { DeathCause::Thirst }
        else if self.hunger >= n.starving_at { DeathCause::Starved }
        else if self.warmth <= 0.0 { DeathCause::Exposure }
        else if self.fatigue >= 1.0 { DeathCause::Exhaustion }
        else { DeathCause::Illness }
    }

    fn sync_days(&mut self, day: u32, rules: &Rules, humans: &mut HumansState) {
        if day <= self.last_day {
            return;
        }
        let grow = rules.tuning.sources.regrow_per_day.saturating_mul((day - self.last_day).min(10));
        for s in &mut self.food {
            let was_empty = s.stock == 0;
            s.stock = s.stock.saturating_add(grow).min(s.max);
            if was_empty && s.stock > 0 {
                if let Some(ti) = s.thing.and_then(|i| humans.things.get_mut(i as usize)) {
                    if ti.food <= 0.0 {
                        ti.food = 1.0;
                    }
                }
            }
        }
        for s in self.water.iter_mut().filter(|s| s.max != UNLIMITED) {
            s.stock = s.stock.saturating_add(grow).min(s.max);
        }
        self.last_day = day;
    }

    fn gain(&mut self, a: Ailment, rules: &Rules, ev: &mut Vec<EventKind>) {
        let hours = rules.duration(a);
        if let Some(s) = self.ailments.iter_mut().find(|s| s.kind == a) {
            s.hours_left = hours;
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

    fn body_update(&mut self, rules: &Rules, hours: f32, posture: Posture, den: bool) -> Vec<EventKind> {
        let (n, h, rates) = (&rules.tuning.needs, &rules.tuning.health, &rules.rates);
        let mut ev = Vec::new();
        let sleeping = posture == Posture::Sleep;
        let in_den_rest = den && (sleeping || posture == Posture::Still);
        let drain = if in_den_rest || sleeping { n.rest_drain_factor } else { 1.0 };

        self.hunger = (self.hunger + n.hunger_per_hour * rates.hunger * drain * hours).min(1.0);
        self.thirst = (self.thirst + n.thirst_per_hour * rates.thirst * drain * hours).min(1.0);

        let fatigue_delta = match posture {
            Posture::Moving(g) => n.fatigue_per_hour * rates.fatigue * if g == Gait::Run { n.run_fatigue_factor } else { 1.0 } * hours,
            Posture::Still => -(if den { n.den_rest_per_hour * self.den_quality } else { n.open_rest_per_hour }) * hours,
            Posture::Sleep => -n.sleep_rest_per_hour * (if den { self.den_quality } else { rules.tuning.capture.unsafe_rest_factor }) * hours,
        };
        self.fatigue = (self.fatigue + fatigue_delta).clamp(0.0, 1.0);

        let warmth_before = self.warmth;
        if in_den_rest {
            self.warmth = (self.warmth + n.den_warmth_per_hour * hours).min(1.0);
        } else {
            let mange = if self.has(Ailment::Mange) { h.mange_warmth_factor } else { 1.0 };
            self.warmth = (self.warmth - n.warmth_per_hour * rates.warmth * mange * hours).max(0.0);
        }
        for stage in ExposureStage::ALL {
            if warmth_before > stage.below() && self.warmth <= stage.below() {
                ev.push(EventKind::ExposureWarning { stage });
            }
        }

        let dmg = [(self.hunger >= n.starving_at, h.starve_damage_per_hour), (self.thirst >= n.dehydrated_at, h.thirst_damage_per_hour), (self.warmth <= 0.0, h.exposure_damage_per_hour), (self.fatigue >= 1.0, h.exhaustion_damage_per_hour), (self.has(Ailment::Infection), h.infection_damage_per_hour), (self.has(Ailment::Poisoning), h.poison_damage_per_hour)]
            .into_iter()
            .filter_map(|(c, d)| c.then_some(d))
            .sum::<f32>();
        self.health -= dmg * hours;
        if in_den_rest && self.hunger < n.starving_at && self.thirst < n.dehydrated_at {
            let scale = if sleeping { 1.0 } else { 0.5 };
            self.health += h.rest_heal_per_hour * scale * self.den_quality / (1.0 + self.ailments.len() as f32) * hours;
        }
        self.health = self.health.clamp(0.0, 1.0);

        let mut done = Vec::new();
        for s in &mut self.ailments {
            let ticking = match s.kind { Ailment::Starvation => false, Ailment::Poisoning => true, _ => in_den_rest };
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

    fn end(&mut self, shared: &mut Shared, cause: DeathCause, day: u32) {
        if self.ended.is_some() {
            return;
        }
        let summary = RunSummary { cause, day, captures: self.captures, ticks: shared.tick, health: self.health, ailments: self.ailments.iter().map(|s| s.kind).collect() };
        emit(shared, EventKind::RunEnded(summary.clone()));
        self.ended = Some(summary);
    }

    pub fn apply_meal(&mut self, shared: &mut Shared, rules: &Rules, kind: FoodKind, fill: f32) {
        if self.ended.is_some() || !rules.can_eat(kind) {
            return;
        }
        self.hunger = (self.hunger - fill).max(0.0);
        let mut ev = vec![EventKind::Ate { kind }];
        if kind.risky() && shared.rng.below(1000) < rules.tuning.sources.dirty_sick_permille {
            self.gain(Ailment::Poisoning, rules, &mut ev);
        }
        ev.into_iter().for_each(|k| emit(shared, k));
    }

    pub fn drain_food(&mut self, i: usize, n: u32, humans: &mut HumansState) {
        let s = &mut self.food[i];
        s.stock = s.stock.saturating_sub(n);
        if s.stock == 0 {
            if let Some(ts) = s.thing.and_then(|ti| humans.things.get_mut(ti as usize)) {
                ts.food = 0.0;
            }
        }
    }

    pub fn on_thing_eaten(&mut self, shared: &mut Shared, rules: &Rules, humans: &HumansState, thing: u32, food: f32) {
        if food <= 0.0 {
            return;
        }
        let Some(kind) = humans.plan.things.get(thing as usize).and_then(|t| thing_food_kind(t.kind)).filter(|k| rules.can_eat(*k)) else { return };
        if let Some(s) = self.food.iter_mut().find(|s| s.thing == Some(thing)) {
            if s.stock == 0 {
                return;
            }
            s.stock -= 1;
        }
        self.apply_meal(shared, rules, kind, food);
    }

    fn resolve_use(&self, map: &MapData, rules: &Rules, humans: &HumansState, pos: Vec2) -> Result<Target, UseFailure> {
        let src = &rules.tuning.sources;
        let closed_bin = |s: &FoodSource| {
            s.thing.is_some_and(|ti| humans.plan.things.get(ti as usize).is_some_and(|t| t.kind == ThingKind::TrashCan) && humans.things.get(ti as usize).is_some_and(|st| !st.open))
        };
        let near_food: Vec<(usize, f32)> = self.food.iter().enumerate().filter(|(_, s)| !closed_bin(s)).map(|(i, s)| (i, s.reach_distance(map, pos))).filter(|(_, d)| *d <= src.reach_m).collect();
        let near_water: Vec<(usize, f32)> = self.water.iter().enumerate().map(|(i, s)| (i, s.reach_distance(map, pos))).filter(|(_, d)| *d <= src.reach_m).collect();
        if near_food.is_empty() && near_water.is_empty() {
            return Err(UseFailure::NothingNearby);
        }
        let (want_food, want_water) = (self.hunger >= src.full_below, self.thirst >= src.full_below);
        let (mut best, mut any_usable, mut any_empty) = (None::<(f32, f32, Target)>, false, false);
        let consider = |need: f32, d: f32, t: Target, best: &mut Option<(f32, f32, Target)>| {
            if best.is_none_or(|(bn, bd, _)| need > bn || (need == bn && d < bd)) {
                *best = Some((need, d, t));
            }
        };
        for &(i, d) in &near_food {
            let s = &self.food[i];
            if !rules.can_eat(s.kind) {
                continue;
            }
            if s.stock == 0 { any_empty = true; continue; }
            any_usable = true;
            if want_food { consider(self.hunger, d, Target::Food(i), &mut best); }
        }
        for &(i, d) in &near_water {
            if self.water[i].stock == 0 { any_empty = true; continue; }
            any_usable = true;
            if want_water { consider(self.thirst, d, Target::Water(i), &mut best); }
        }
        match best {
            Some((_, _, t)) => Ok(t),
            None if any_usable => Err(UseFailure::NotNeeded),
            None if any_empty => Err(UseFailure::Empty),
            None => Err(UseFailure::WrongFood(near_food.iter().min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| self.food[*i].kind).expect("food nearby"))),
        }
    }

    pub fn preview_use(&self, map: &MapData, rules: &Rules, humans: &HumansState, pos: Vec2) -> Result<UseTarget, UseFailure> {
        self.resolve_use(map, rules, humans, pos).map(|t| match t {
            Target::Food(i) => UseTarget::Food(self.food[i].kind),
            Target::Water(i) => UseTarget::Water(self.water[i].kind),
        })
    }

    pub fn interact(&mut self, shared: &mut Shared, map: &MapData, rules: &Rules, humans: &mut HumansState) {
        if self.ended.is_some() {
            return;
        }
        let pos = shared.bodies[&shared.player].pos;
        let src = &rules.tuning.sources;
        match self.resolve_use(map, rules, humans, pos) {
            Err(why) => emit(shared, EventKind::UseFailed { why }),
            Ok(Target::Food(i)) => {
                let (kind, at) = (self.food[i].kind, self.food[i].pos);
                self.drain_food(i, 1, humans);
                let radius = if matches!(kind, FoodKind::Bin | FoodKind::Dumpster) { src.eat_noise_m } else { src.eat_noise_m * 0.4 };
                humans.emit_noise(at, radius, NoiseSource::Player).expect("positive noise radius");
                self.apply_meal(shared, rules, kind, src.meal);
            }
            Ok(Target::Water(i)) => {
                let s = &mut self.water[i];
                if s.stock != UNLIMITED {
                    s.stock -= 1;
                }
                let kind = s.kind;
                self.thirst = (self.thirst - src.drink).max(0.0);
                let mut ev = vec![EventKind::Drank { kind }];
                if kind.risky() && shared.rng.below(1000) < src.dirty_sick_permille {
                    self.gain(Ailment::Poisoning, rules, &mut ev);
                }
                ev.into_iter().for_each(|k| emit(shared, k));
            }
        }
    }

    fn update_shelter(&mut self, map: &MapData, rules: &Rules, dens: &DensState, hq: Option<f32>, pos: Vec2) {
        let site = crate::dens::usable_site_at(dens, map, pos, rules);
        self.den = site.map(|s| s.shelter);
        self.at_hq = hq.is_some();
        self.den_quality = hq.unwrap_or_else(|| site.map_or(1.0, |s| dens.rest_quality_at(s.key)));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sleep(&mut self, shared: &mut Shared, map: &MapData, rules: &Rules, humans: &mut HumansState, dens: &DensState, hq: Option<f32>, ticks: u32, from_day: u32) {
        if self.ended.is_some() {
            return;
        }
        self.sync_days(shared.clock.day, rules, humans);
        let pos = shared.bodies[&shared.player].pos;
        self.update_shelter(map, rules, dens, hq, pos);
        let (safe, den) = (self.sheltered(), self.den);
        let total = ticks as f32 / TICKS_PER_HOUR as f32;
        let mut left = total;
        while left > 1e-4 {
            let chunk = left.min(1.0);
            left -= chunk;
            self.body_update(rules, chunk, Posture::Sleep, safe).into_iter().for_each(|k| emit(shared, k));
            if self.health <= 0.0 {
                let cause = self.cause_of_death(rules);
                return self.end(shared, cause, shared.clock.day);
            }
            if !safe {
                let p = (rules.tuning.capture.unsafe_found_permille_per_hour as f32 * chunk) as u32;
                if p > 0 && shared.rng.below(1000) < p {
                    return capture_player(self, shared, map, rules, humans, CaptureCause::FoundSleeping);
                }
            }
        }
        self.stamina = 1.0;
        emit(shared, EventKind::Rested(RestSummary { from_day, to_day: shared.clock.day, hours: total, safe, den }));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Posture { Moving(Gait), Still, Sleep }

#[derive(Clone, Copy)]
enum Target { Food(usize), Water(usize) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UseTarget { Food(FoodKind), Water(WaterKind) }

pub fn capture_player(st: &mut SurvivalState, shared: &mut Shared, map: &MapData, rules: &Rules, humans: &mut HumansState, cause: CaptureCause) {
    if st.ended.is_some() {
        return;
    }
    st.captures += 1;
    let cap = &rules.tuning.capture;
    if st.is_badly_hurt(rules) {
        return st.end(shared, DeathCause::Captured, shared.clock.day);
    }
    let before = shared.clock.clone();
    let caught_at = shared.bodies[&shared.player].pos;
    let days = cap.days_min + shared.rng.below(cap.days_max - cap.days_min + 1);
    let start = shared.species.active_hours().start_hour() * TICKS_PER_HOUR;
    let elapsed = (days as i64 * TICKS_PER_DAY as i64 + start as i64 - before.tick_of_day as i64) as u32;
    shared.clock = Clock { day: before.day + days, tick_of_day: start };

    let woke_at = bin_positions(map, &humans.plan).min_by(|a, b| a.dist(caught_at).total_cmp(&b.dist(caught_at))).unwrap_or(map.spawn);
    let player = shared.player;
    if let Some(b) = shared.bodies.get_mut(&player) {
        b.pos = woke_at;
    }

    let hours = elapsed as f32 / TICKS_PER_HOUR as f32;
    let n = &rules.tuning.needs;
    let was_starving = st.hunger >= n.starving_at;
    st.hunger = (st.hunger + n.hunger_per_hour * rules.rates.hunger * n.rest_drain_factor * hours).min(cap.need_cap);
    st.thirst = (st.thirst + n.thirst_per_hour * rules.rates.thirst * n.rest_drain_factor * hours).min(cap.need_cap);
    (st.fatigue, st.warmth, st.stamina) = (0.3, 0.5, 1.0);
    st.health = st.health.min(cap.health_after);

    let mut ev = Vec::new();
    let mut pool = vec![Ailment::Limp, Ailment::Mange, Ailment::Infection, Ailment::Poisoning];
    let k = cap.ailments_min + shared.rng.below(cap.ailments_max - cap.ailments_min + 1);
    for _ in 0..k.min(pool.len() as u32) {
        let i = shared.rng.below(pool.len() as u32) as usize;
        st.gain(pool.remove(i), rules, &mut ev);
    }
    if was_starving || st.hunger >= n.starving_at {
        st.gain(Ailment::Starvation, rules, &mut ev);
    }
    st.sync_days(shared.clock.day, rules, humans);

    humans.vigilance = (humans.vigilance + cap.vigilance_per_capture).min(cap.vigilance_max);
    let elapsed_s = humans.plan_s() as u32 + elapsed / crate::TICKS_PER_SECOND;
    humans.settle(shared, elapsed_s);
    let _ = shared.movers.place(player, woke_at);
    humans.prev_player = Some(woke_at);

    let tick = shared.tick;
    shared.journal.push(Event { tick, kind: EventKind::Captured { cause, days, woke_at } });
    ev.into_iter().for_each(|kind| shared.journal.push(Event { tick, kind }));
}

pub fn resolve_captures(st: &mut SurvivalState, shared: &mut Shared, map: &MapData, rules: &Rules, humans: &mut HumansState) {
    let start = st.journal_cursor.min(shared.journal.len());
    let mut cause = None;
    if st.ended.is_none() {
        cause = shared.journal[start..].iter().find_map(|e| match e.kind {
            EventKind::PlayerCaught { by } => Some(if humans.pets.iter().any(|p| p.id == by) { CaptureCause::Pet } else { CaptureCause::Human }),
            _ => None,
        });
        if cause.is_none() {
            let player = shared.bodies[&shared.player].pos;
            let range = rules.tuning.capture.pet_catch_range_m;
            let cornered = humans.pets.iter().any(|p| {
                p.presence == Presence::Outside
                    && matches!(p.life.reaction, sim::humans::Reaction::Chase { target, .. } if target == shared.player)
                    && shared.bodies.get(&p.id).is_some_and(|b| b.pos.dist(player) <= range)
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

#[allow(clippy::too_many_arguments)]
pub fn step_survival(st: &mut SurvivalState, shared: &mut Shared, map: &MapData, rules: &Rules, humans: &mut HumansState, dens: &DensState, hq: Option<f32>, gait_used: Option<Gait>) {
    if st.ended.is_some() {
        return;
    }
    st.sync_days(shared.clock.day, rules, humans);
    let pos = shared.bodies[&shared.player].pos;
    st.update_shelter(map, rules, dens, hq, pos);
    st.mauled &= st.health < rules.tuning.health.badly_hurt_below;
    let posture = gait_used.map_or(Posture::Still, Posture::Moving);
    st.body_update(rules, TICK_HOURS, posture, st.sheltered()).into_iter().for_each(|k| emit(shared, k));
    st.stamina = if gait_used == Some(Gait::Run) { (st.stamina - STAMINA_DRAIN_RUN).max(0.0) } else { (st.stamina + STAMINA_REGEN).min(1.0) };
    if st.health <= 0.0 {
        let cause = st.cause_of_death(rules);
        st.end(shared, cause, shared.clock.day);
    }
}

impl Default for SurvivalState {
    fn default() -> Self { Self::new() }
}

impl StateHash for SurvivalState {
    fn hash_into(&self, h: &mut Hasher) {
        let ended = self.ended.as_ref().map(|s| (s.day, s.ticks, (s.captures, s.cause as u8)));
        hash_fields!(
            h, [self.hunger, self.thirst, self.fatigue, self.warmth, self.health, self.stamina],
            self.ailments, self.food, self.water, self.den.map(|d| d as u8), self.at_hq, self.mauled,
            self.den_quality, self.captures, self.last_day, self.journal_cursor, ended
        );
    }
}
