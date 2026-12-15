use crate::defs::{motion, Level};

pub fn level(distance: f64) -> &'static Level {
    let l = &motion().lod;
    l.iter().find(|x| distance <= x.distance).unwrap_or_else(|| l.last().expect("defs/render/figures_motion.toml has no [[lod]]"))
}

pub fn due(level: &Level, last: f64, now: f64) -> bool {
    level.rate > 0.0 && now - last >= 1.0 / level.rate
}
