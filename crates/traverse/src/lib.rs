//! The `traverse reach` check binary's home. The body rules themselves live in the one simulation, `sim::motion`;
//! this crate re-exports them under their old paths.

pub use sim::motion::*;
pub use sim::motion::{body, course, indoors, judge, reach, traits, world};
