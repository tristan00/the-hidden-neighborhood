//! Determinism: one random source, a state hash, the action log (which is also the save), and the
//! scenarios that check the game headless on a place or the test course. Values in
//! `defs/sim/replay.toml`.

pub mod hash;
pub mod log;
pub mod rng;
pub mod scenario;

use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub hash_every: u64,
    pub scenario: ScenarioDef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioDef {
    pub date: String,
    pub walk_m: f64,
    pub walk_s: f64,
    pub course_s: f64,
    pub night_each: usize,
    pub night_s: f64,
    pub sneak_m: f64,
    pub sneak_s: f64,
    pub traffic_per_hour: f64,
    pub traffic_s: f64,
    pub replay_s: f64,
    pub speed_bodies: usize,
    pub speed_ticks: usize,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/replay")
}
