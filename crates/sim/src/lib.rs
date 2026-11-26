//! Deterministic simulation core. Pure Rust: no engine, no wall clock, no OS randomness.
//! See `crates/sim/README.md`.

pub mod calls;
pub mod clock;
pub mod core;
pub mod crew;
pub mod dens;
pub mod humans;
pub mod loot;
pub mod map;
pub mod motion;
pub mod pacing;
pub mod ron;
pub mod sabotage;
pub mod schemes;
pub mod species;
pub mod survival;
pub mod tricks;
pub mod tuning;

mod step;
mod world;

pub use crate::core::command::{Command, Gait};
pub use crate::core::hash::{Hasher, StateHash};
pub use crate::core::ids::EntityId;
pub use crate::core::log::{ActionLog, LogError, Recorder};
pub use crate::core::rng::Rng;
pub use crate::core::{Event, EventKind, SimError, DT, TICKS_PER_SECOND};
pub use crate::step::{Sim, SimConfig};
pub use crate::survival::Rules;
pub use crate::world::{Body, Modules, Movers, Shared, World, MOTION_SUBSTEPS};
