//! Levels of detail by distance from the eye (defs/render/figures_motion.toml [[lod]]): how finely
//! the body is meshed, whether strands are drawn, how the feet find the ground (each under itself,
//! all under the body, or not at all) and how often the pose is worked out.

use crate::defs::{motion, Level};

/// the level for a figure `distance` metres from the eye: the first whose reach covers it, else
/// the last
pub fn level(distance: f64) -> &'static Level {
    let l = &motion().lod;
    l.iter().find(|x| distance <= x.distance).unwrap_or_else(|| l.last().expect("defs/render/figures_motion.toml has no [[lod]]"))
}

/// whether a figure last posed at `last` (s) is due a new pose at `now` at its level
pub fn due(level: &Level, last: f64, now: f64) -> bool {
    level.rate > 0.0 && now - last >= 1.0 / level.rate
}
