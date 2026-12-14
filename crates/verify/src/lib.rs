//! Checks of a built map against what it never read.

pub mod coherence;
pub mod fill;
pub mod game;
pub mod heldout;
pub mod photos;
pub mod plan;
pub mod report;
pub mod view;

/// the 90th percentile, as the reports' `p90` keys name it
pub(crate) const P90: f64 = 0.9;
