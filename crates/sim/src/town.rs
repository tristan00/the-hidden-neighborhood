//! The town of a dev level: real people living a planned week in real time, and the animals' effect on them.
//!
//! The map generation does the thinking (`mapgen::gamify`): it picks the homes, who lives there, what they own and
//! every step of their week (each walk's path, each drive's route, when to sit in the garden and where to look),
//! and it bakes the grids people walk and see over. [`Town`] only carries that out, one tick of 1/20 s per 1/20 s
//! of real time, and reacts to the animals the client reports with fixed rules: sight and sound raise a person's
//! awareness of each animal; noticed, they look; spotted, they chase (or shoo what they cannot reach); a loud noise
//! sends them to look; afterwards they go back to what they were doing and stay on edge for a while.
//!
//! Animals act through [`TownCommand`]s (eat the seeds in a pot, knock it over, call) and the squad takes
//! [`Order`]s. Everything that happens is journaled ([`TownEvent`]). No randomness: the same inputs give the same
//! town. See `docs/dev_levels.md`.

pub mod grid;
pub mod plan;
mod run;
pub mod senses;
pub mod squad;

#[cfg(test)]
mod tests;

pub use grid::{WalkGrid, CELL_M};
pub use plan::*;
pub use run::*;
pub use senses::{Motion, Sighting};
pub use squad::{MateGoal, MateState, Order, Phase};
