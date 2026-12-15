//! The running game: a clock, bodies that move through the map and the game layer, their senses
//! and minds, and what they do to things. Deterministic for a seed, so a run can be replayed.
//! Values in `defs/sim/<module>.toml`.

pub mod act;
pub mod body;
pub mod clock;
pub mod geom;
pub mod kingdom;
pub mod mind;
pub mod replay;
pub mod senses;
pub mod traffic;
pub mod world;

pub use world::{Sim, Spec, View};
