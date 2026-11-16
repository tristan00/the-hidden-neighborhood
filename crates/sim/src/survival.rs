//! Survival: hunger and stamina (first real module; others are stubs).

use crate::core::command::Gait;
use crate::core::hash::{Hasher, StateHash};
use crate::world::Shared;

const STAMINA_DRAIN_RUN: f32 = 0.002;
const STAMINA_REGEN: f32 = 0.001;
const HUNGER_PER_TICK: f32 = 0.00002;
/// Hunger gained per skipped tick (resting in the den: slower than awake).
const HUNGER_PER_SKIPPED_TICK: f32 = 0.000005;
/// Below this stamina a runner drops to a walk until it recovers.
const MIN_RUN_STAMINA: f32 = 0.0;

#[derive(Clone, Debug)]
pub struct SurvivalState {
    /// 0 = full, 1 = starving.
    pub hunger: f32,
    /// 1 = fresh, 0 = spent.
    pub stamina: f32,
}

impl SurvivalState {
    pub fn new() -> Self {
        SurvivalState { hunger: 0.0, stamina: 1.0 }
    }

    /// The gait actually used this tick: running needs stamina.
    pub fn effective_gait(&self, requested: Gait) -> Gait {
        if requested == Gait::Run && self.stamina <= MIN_RUN_STAMINA {
            Gait::Walk
        } else {
            requested
        }
    }

    pub fn on_skip(&mut self, ticks: u32) {
        self.hunger = (self.hunger + HUNGER_PER_SKIPPED_TICK * ticks as f32).min(1.0);
        self.stamina = 1.0;
    }
}

impl Default for SurvivalState {
    fn default() -> Self {
        Self::new()
    }
}

impl StateHash for SurvivalState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_f32(self.hunger);
        h.write_f32(self.stamina);
    }
}

/// Per-tick survival update. `gait_used` is the gait of this tick's movement, if any.
/// Draws from the shared RNG every tick (small per-tick metabolic jitter).
pub fn step_survival(state: &mut SurvivalState, shared: &mut Shared, gait_used: Option<Gait>) {
    let jitter = shared.rng.below(4) as f32 * 0.000_005;
    state.hunger = (state.hunger + HUNGER_PER_TICK + jitter).min(1.0);
    if gait_used == Some(Gait::Run) {
        state.stamina = (state.stamina - STAMINA_DRAIN_RUN).max(0.0);
    } else {
        state.stamina = (state.stamina + STAMINA_REGEN).min(1.0);
    }
}
