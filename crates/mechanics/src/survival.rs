use sim::core::hash::{Hasher, StateHash};
use sim::humans::{HumansState, NoiseSource, ThingKind};
use sim::map::{MapData, Vec2};
use sim::species::Species;
use sim::{Gait, DT};

use crate::features::{initial_food, initial_water, is_open_bin, FoodKind, WaterKind};
use crate::tuning::*;
use crate::{bad, emit, hash_fields, EventKind, Shared, SimError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cargo {
    Food,
    Bedding,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterSource {
    pub kind: WaterKind,
    pub pos: Vec2,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoodSource {
    pub kind: FoodKind,
    pub pos: Vec2,
    pub radius: f32,
    pub stock: u32,
    pub max: u32,
    pub thing: Option<u32>,
    pub area: Option<usize>,
}

impl StateHash for FoodSource {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.kind as u8, self.pos, self.stock);
    }
}

#[derive(Clone, Debug)]
pub struct SurvivalState {
    pub health: f32,
    pub stamina: f32,
    pub hunger: f32,
    pub thirst: f32,
    pub swipe_cd: f32,
    pub vocal_cd: f32,
    pub spray_cd: f32,
    pub defense: sim::humans::DefenseKind,
    pub defense_s: f32,
    pub cargo: Option<(Cargo, f32)>,
    pub cargo_origin: Option<Vec2>,
    pub food: Vec<FoodSource>,
    pub water: Vec<WaterSource>,
    pub ended: bool,
    day: u32,
}

impl Default for SurvivalState {
    fn default() -> Self {
        Self {
            health: 1.0,
            stamina: 1.0,
            hunger: 0.15,
            thirst: 0.15,
            swipe_cd: 0.0,
            vocal_cd: 0.0,
            spray_cd: 0.0,
            defense: sim::humans::DefenseKind::None,
            defense_s: 0.0,
            cargo: None,
            cargo_origin: None,
            food: Vec::new(),
            water: Vec::new(),
            ended: false,
            day: 0,
        }
    }
}

impl StateHash for SurvivalState {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(
            h,
            self.health,
            self.stamina,
            self.hunger,
            self.thirst,
            self.swipe_cd,
            self.vocal_cd,
            self.spray_cd,
            self.defense as u8,
            self.defense_s,
            self.cargo.map(|(c, kg)| (c as u8, kg)),
            self.food,
            self.water.len(),
            self.ended,
            self.day
        );
    }
}

pub fn can_eat(species: Species, kind: FoodKind) -> bool {
    match species {
        Species::Squirrel => matches!(kind, FoodKind::Tree | FoodKind::Garden | FoodKind::PetBowl | FoodKind::Takeaway | FoodKind::Feeder),
        _ => true,
    }
}

impl SurvivalState {
    pub fn seed(map: &MapData, plan: &sim::humans::TownPlan) -> Self {
        let food = initial_food(map, plan)
            .into_iter()
            .map(|(kind, pos, radius, thing, area)| {
                let max = kind.stock();
                FoodSource { kind, pos, radius, stock: max, max, thing, area }
            })
            .collect();
        let water = initial_water(map, plan)
            .into_iter()
            .map(|(kind, pos, radius)| WaterSource { kind, pos, radius })
            .collect();
        Self { food, water, ..Self::default() }
    }

    pub fn source_blocked(&self, humans: &HumansState, f: &FoodSource) -> bool {
        let Some(ti) = f.thing else { return false };
        let Some(t) = humans.plan.things.get(ti as usize) else { return false };
        let Some(st) = humans.things.get(ti as usize) else { return false };
        !is_open_bin(t, st.open, st.knocked)
    }

    pub fn nearest_food(&self, species: Species, humans: &HumansState, pos: Vec2, reach: f32) -> Option<usize> {
        self.food
            .iter()
            .enumerate()
            .filter(|(_, f)| f.stock > 0 && can_eat(species, f.kind) && !self.source_blocked(humans, f))
            .map(|(i, f)| (i, f.pos.dist(pos) - f.radius))
            .filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    pub fn nearest_closed_bin(humans: &HumansState, pos: Vec2, reach: f32) -> Option<u32> {
        humans
            .plan
            .things
            .iter()
            .enumerate()
            .filter(|(i, t)| t.kind.has_lid() && !humans.things[*i].open && !humans.things[*i].knocked)
            .map(|(i, t)| (i as u32, t.pos.dist(pos) - t.radius_m))
            .filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    pub fn nearest_water(&self, pos: Vec2, reach: f32) -> Option<usize> {
        self.water
            .iter()
            .enumerate()
            .map(|(i, w)| (i, w.pos.dist(pos) - w.radius))
            .filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    pub fn drink_at(&mut self, shared: &mut Shared, humans: &mut HumansState, wi: usize) -> Result<(), SimError> {
        let w = self.water.get(wi).ok_or_else(|| SimError::InvalidCommand("no water".into()))?;
        let pos = w.pos;
        self.thirst = (self.thirst - DRINK_FILL).max(0.0);
        self.health = (self.health + 0.04).min(1.0);
        self.stamina = (self.stamina + 0.08).min(1.0);
        let _ = humans.emit_noise_by(pos, EAT_NOISE_M * 0.4, NoiseSource::Player, Some(shared.player));
        emit(shared, EventKind::Drank);
        Ok(())
    }

    pub fn open_bin(&mut self, shared: &mut Shared, humans: &mut HumansState, thing: u32) -> Result<(), SimError> {
        let idx = thing as usize;
        let t = humans.plan.things.get(idx).ok_or_else(|| SimError::InvalidCommand("no bin".into()))?;
        if !t.kind.has_lid() {
            return bad("cannot open");
        }
        let pos = shared.bodies[&shared.player].pos;
        if t.pos.dist(pos) - t.radius_m > REACH_M + 0.5 {
            return bad("too far");
        }
        let st = &mut humans.things[idx];
        if st.open || st.knocked {
            return bad("already open");
        }
        st.open = true;
        st.mess = true;
        st.mess_by = Some(shared.species);
        let tpos = t.pos;
        let _ = humans.emit_noise_by(tpos, EAT_NOISE_M * 1.4, NoiseSource::Player, Some(shared.player));
        emit(shared, EventKind::Opened { thing });
        Ok(())
    }

    pub fn eat_at(&mut self, shared: &mut Shared, humans: &mut HumansState, fi: usize) -> Result<(), SimError> {
        let f = self.food.get_mut(fi).ok_or_else(|| SimError::InvalidCommand("no food".into()))?;
        if f.stock == 0 {
            return bad("nothing left");
        }
        f.stock -= 1;
        let (pos, thing) = (f.pos, f.thing);
        if let Some(ti) = thing {
            if let Some(st) = humans.things.get_mut(ti as usize) {
                st.food = (st.food - 0.25).max(0.0);
                st.seeds = st.seeds.saturating_sub(1);
                st.mess = true;
                st.mess_by = Some(shared.species);
            }
        }
        self.hunger = (self.hunger - MEAL_FILL).max(0.0);
        self.health = (self.health + 0.08).min(1.0);
        let _ = humans.emit_noise_by(pos, EAT_NOISE_M, NoiseSource::Player, Some(shared.player));
        emit(shared, EventKind::Ate);
        Ok(())
    }

    pub fn carry_portion(species: Species) -> f32 {
        let cap = sim::species::species_db().get(species.data_id()).map_or(PORTION_KG, |d| d.carry_kg);
        PORTION_KG.min(cap.max(0.05))
    }

    pub fn eat_dropped(&mut self, shared: &mut Shared, kg: f32) {
        let share = (kg / PORTION_KG).clamp(0.25, 1.0);
        self.hunger = (self.hunger - MEAL_FILL * share).max(0.0);
        self.health = (self.health + 0.08 * share).min(1.0);
        emit(shared, EventKind::Ate);
    }

    pub fn grab_at(&mut self, shared: &mut Shared, humans: &mut HumansState, pos: Vec2) -> Result<(), SimError> {
        if self.cargo.is_some() {
            return bad("already carrying");
        }
        let kg = Self::carry_portion(shared.species);
        let z = shared.bodies[&shared.player].z;
        if let Some(dropped_kg) = humans.take_dropped_food(pos, z, REACH_M) {
            self.cargo = Some((Cargo::Food, dropped_kg.min(kg)));
            self.cargo_origin = Some(pos);
            emit(shared, EventKind::Grabbed { is_mat: false });
            return Ok(());
        }
        if let Some(fi) = self.nearest_food(shared.species, humans, pos, REACH_M) {
            let f = &mut self.food[fi];
            f.stock -= 1;
            let (fpos, thing) = (f.pos, f.thing);
            if let Some(ti) = thing {
                if let Some(st) = humans.things.get_mut(ti as usize) {
                    st.food = (st.food - 0.25).max(0.0);
                    st.mess = true;
                    st.mess_by = Some(shared.species);
                }
            }
            self.cargo = Some((Cargo::Food, kg));
            self.cargo_origin = Some(fpos);
            let _ = humans.emit_noise_by(fpos, EAT_NOISE_M, NoiseSource::Player, Some(shared.player));
            emit(shared, EventKind::Grabbed { is_mat: false });
            return Ok(());
        }
        if let Some((ti, tpos)) = humans
            .plan
            .things
            .iter()
            .enumerate()
            .filter(|(_, t)| matches!(t.kind, ThingKind::Pot | ThingKind::RaisedBed | ThingKind::Compost))
            .map(|(i, t)| (i, t.pos, t.pos.dist(pos) - t.radius_m))
            .filter(|(_, _, d)| *d <= REACH_M)
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(i, p, _)| (i, p))
        {
            humans.things[ti].mess = true;
            humans.things[ti].mess_by = Some(shared.species);
            self.cargo = Some((Cargo::Bedding, kg));
            self.cargo_origin = Some(tpos);
            emit(shared, EventKind::Grabbed { is_mat: true });
            return Ok(());
        }
        bad("nothing to grab")
    }

    pub fn hurt(&mut self, shared: &mut Shared, amount: f32) {
        self.health = (self.health - amount).max(0.0);
        if self.health <= 0.0 && !self.ended {
            self.ended = true;
            emit(shared, EventKind::Ended);
        }
    }

    pub fn step(&mut self, shared: &mut Shared, gait: Option<Gait>) {
        if self.ended {
            return;
        }
        self.swipe_cd = (self.swipe_cd - DT).max(0.0);
        self.vocal_cd = (self.vocal_cd - DT).max(0.0);
        self.spray_cd = (self.spray_cd - DT).max(0.0);
        if self.defense_s > 0.0 {
            self.defense_s = (self.defense_s - DT).max(0.0);
            if self.defense_s <= 0.0 {
                self.defense = sim::humans::DefenseKind::None;
            }
        }
        let hours = DT / 3600.0;
        let pid = shared.player;
        let (climbing, mass_kg, drop) = shared
            .movers
            .drivers
            .get_mut(&pid)
            .map_or((false, 5.0, None), |d| {
                (matches!(d.body.mode, sim::motion::Mode::Climbing { .. }), d.traits().mass_kg, d.take_drop())
            });
        if let Some((dz, v)) = drop {
            match v {
                sim::motion::Verdict::No(_) => {
                    let dmg = ((dz - 1.2) * 0.14).clamp(0.14, 0.75);
                    self.hurt(shared, dmg);
                    emit(shared, EventKind::Hurt { heavy: dmg >= 0.25 });
                }
                sim::motion::Verdict::Stretch { .. } => {
                    self.hurt(shared, 0.07);
                    emit(shared, EventKind::Hurt { heavy: false });
                }
                sim::motion::Verdict::Clear { .. } => {}
            }
        }
        let run_mult = if climbing || gait == Some(Gait::Run) { 1.6 } else { 1.0 };
        self.hunger = (self.hunger + HUNGER_PER_HOUR * run_mult * hours).min(1.0);
        self.thirst = (self.thirst + THIRST_PER_HOUR * run_mult * hours).min(1.0);
        let stam_delta = if climbing {
            -0.11 * (mass_kg / 5.0).clamp(0.4, 1.8) * DT
        } else {
            match gait {
                Some(Gait::Run) => -0.14 * DT,
                Some(Gait::Walk) => 0.12 * DT,
                _ => 0.28 * DT,
            }
        };
        self.stamina = (self.stamina + stam_delta).clamp(0.0, 1.0);
        if let Some(d) = shared.movers.drivers.get_mut(&pid) {
            d.climb_allowed = self.stamina >= 0.08;
        }
        if self.hunger >= 0.98 {
            self.hurt(shared, STARVE_DMG_PER_HOUR * hours);
        }
        if self.thirst >= 0.98 {
            self.hurt(shared, DEHYDRATE_DMG_PER_HOUR * hours);
        }
        if shared.clock.day != self.day {
            self.day = shared.clock.day;
            for f in &mut self.food {
                f.stock = (f.stock + 2).min(f.max);
            }
        }
    }
}
