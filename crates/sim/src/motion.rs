//! Motion: how a body moves through the 3D map. Every moving agent in the sim (the player, the crew, the squad,
//! people and pets) is a [`Body`] stepped by [`step_body`] under the same rules: fences, walls, climbing, jumping,
//! squeezing and roofs all go through [`judge`]. Deterministic: no clock, no OS randomness, no HashMap.
//!
//! * [`traits`]: an individual's body numbers, derived from species data, age, condition and a seed.
//! * [`judge`]: every map feature asks the body one question and gets a [`Verdict`] with a margin.
//! * [`world`]: [`World3D`], the traversal world built from `MapData`. Every height comes from
//!   `crate::map::surface_height`; trees, pipes, openings and roof gaps add to it, never replace it.
//! * [`body`]: [`step_body`] moves a [`Body`] with fence running, climbing, jumping, sneaking and squeezing.
//! * [`drive`]: [`Driver`], the controller that turns an [`Input`] (a direction, run, sneak, jump) into body intents:
//!   the same controller for the player's keys, a script, and every agent the sim steers along a path.
//! * [`course`]: the sandbox course (a roof gap, a fence hole, a pipe, a tree) added to any map.
//! * [`reach`], [`indoors`]: flood fills of where a body can get to (the `traverse reach` check).
//!
//! Design: `crates/traverse/README.md`.

pub mod body;
pub mod course;
pub mod drive;
pub mod indoors;
pub mod judge;
pub mod reach;
pub mod traits;
pub mod world;

pub use drive::{Driver, Input, Member, Place, TICK};
pub use body::{can_step_to, step_body, Body, Intent, Mode, StepError, StepReport};
pub use judge::{explain, judge, Grip, LinkKind, Reason, Verdict};
pub use reach::{coverage, Coverage};
pub use traits::{roster, AgeStage, Individual, Traits, TraitsError};
pub use world::{TreeInfo, Vec3, World3D};
