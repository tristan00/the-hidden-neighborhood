//! Traversal: how one individual animal moves through the 3D map. Engine-free and deterministic.
//!
//! * [`traits`]: an individual's body numbers, derived from species data, age, condition and a seed.
//! * [`judge`]: every map feature asks the body one question and gets a [`Verdict`] with a margin.
//! * [`world`]: [`World3D`], the traversal world built from `MapData`. Every height comes from
//!   `sim::map::surface_height`; trees, pipes, openings and roof gaps add to it, never replace it.
//! * [`body`]: [`step_body`] moves a [`Body`] with fence running, climbing, jumping, sneaking and squeezing.
//! * [`course`]: the sandbox course (a roof gap, a fence hole, a pipe, a tree) added to any map.
//!
//! Design: `docs/sandbox/traversal.md`.

pub mod body;
pub mod course;
pub mod indoors;
pub mod judge;
pub mod reach;
pub mod traits;
pub mod world;

pub use body::{can_step_to, step_body, Body, Intent, Mode, StepError, StepReport};
pub use judge::{explain, judge, Grip, LinkKind, Reason, Verdict};
pub use traits::{roster, AgeStage, Individual, Traits, TraitsError};
pub use reach::{coverage, Coverage};
pub use world::{TreeInfo, Vec3, World3D};
