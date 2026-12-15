//! Needs every body carries: hunger and thirst (shares of a day's need), stamina and health. Energy
//! scales with body mass by Kleiber's law, so a meal of so many kilocalories feeds a rat for days
//! and a badger for an hour of foraging; running tires, falls and blows hurt.

use super::def;
use crate::body::Gait;
use crate::clock::Clock;
use crate::mind::traits::Traits;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NeedsDef {
    pub kleiber_kcal: f64,
    pub kleiber_exp: f64,
    pub field_ratio: f64,
    pub thirst_per_day: f64,
    pub run_drain: f64,
    pub recover: f64,
    pub heal_per_day: f64,
    pub drink: f64,
    pub starve_at: f64,
    pub starve_hurt_per_day: f64,
    pub dehydrate_hurt_per_day: f64,
    pub hungry_recover_mult: f64,
    pub den_heal_mult: f64,
    pub den_nerve_mult: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vitals {
    pub hunger: f64,
    pub thirst: f64,
    pub stamina: f64,
    pub health: f64,
}

impl Default for Vitals {
    fn default() -> Self {
        Vitals { hunger: 0.0, thirst: 0.0, stamina: 1.0, health: 1.0 }
    }
}

/// kilocalories a body of this mass needs a day in the field
pub fn day_kcal(mass: f64) -> f64 {
    let n = &def().needs;
    n.kleiber_kcal * mass.powf(n.kleiber_exp) * n.field_ratio
}

impl Vitals {
    /// a body starting the run part way through its day (draws in 0..1 for hunger and thirst)
    pub fn start(hunger: f64, thirst: f64) -> Vitals {
        Vitals { hunger, thirst, ..Vitals::default() }
    }

    pub fn step(&mut self, dt: f64, gait: Gait, at_den: bool, live: bool) {
        if self.health <= 0.0 {
            return;
        }
        let n = &def().needs;
        let day = Clock::day_secs();
        self.hunger = (self.hunger + dt / day).min(1.0);
        self.thirst = (self.thirst + dt * n.thirst_per_day / day).min(1.0);
        let starving = self.hunger >= n.starve_at;
        let dehydrated = self.thirst >= n.starve_at;
        let rec_mult = if starving || dehydrated { n.hungry_recover_mult } else { 1.0 };
        self.stamina = if gait == Gait::Run { (self.stamina - n.run_drain * dt).max(0.0) } else { (self.stamina + n.recover * rec_mult * dt).min(1.0) };
        if live && (starving || dehydrated) {
            let drain = (if starving { n.starve_hurt_per_day } else { 0.0 }) + (if dehydrated { n.dehydrate_hurt_per_day } else { 0.0 });
            self.health = (self.health - dt * drain / day).max(0.0);
        } else {
            let heal_mult = if at_den { n.den_heal_mult } else { 1.0 };
            self.health = (self.health + dt * n.heal_per_day * heal_mult / day).min(1.0);
        }
    }

    /// eat `kcal`: hunger falls by the share of the day's need it covers
    pub fn eat(&mut self, t: &Traits, kcal: f64) {
        self.hunger = (self.hunger - kcal / day_kcal(t.mass)).max(0.0);
    }

    pub fn drink(&mut self) {
        self.thirst = (self.thirst - def().needs.drink).max(0.0);
    }

    pub fn hurt(&mut self, share: f64) {
        self.health = (self.health - share).max(0.0);
    }

    /// whether it can run (a spent body walks)
    pub fn can_run(&self) -> bool {
        self.stamina > 0.0
    }

    pub fn need(&self, name: &str) -> f64 {
        match name {
            "hunger" => self.hunger,
            "thirst" => self.thirst,
            "stamina" => 1.0 - self.stamina,
            "health" => 1.0 - self.health,
            _ => 0.0,
        }
    }
}
