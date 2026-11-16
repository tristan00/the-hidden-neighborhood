//! Sabotage of the neighbourhood and human defences. Stub module: state struct plus a fixed-schedule step function. Replace the
//! stub body with real logic; see ARCHITECTURE.md ("Adding a module").

use crate::core::hash::{Hasher, StateHash};
use crate::map::MapData;
use crate::world::Shared;

#[derive(Clone, Debug, Default)]
pub struct SabotageState {
    /// Placeholder so the state participates in the hash; owners replace it.
    pub revision: u32,
}

impl StateHash for SabotageState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u32(self.revision);
    }
}

/// Called once per tick from `Sim::step`, in the fixed order listed in `step.rs`.
pub fn step_sabotage(_state: &mut SabotageState, _shared: &mut Shared, _map: &MapData) {}
