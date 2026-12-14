//! Determinism: one random source, a state hash, the action log (which is also the save), and the
//! scenarios that check the game headless on a place or the test course. Values in
//! `defs/sim/replay.toml`.

pub mod api;
pub mod course;
pub mod hash;
pub mod log;
pub mod rng;
pub mod scenario;
pub mod watch;

use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub hash_every: u64,
    /// journal lines a debug answer carries, newest first
    pub journal_tail: usize,
    pub scenario: ScenarioDef,
    pub course: CourseDef,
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
    pub kingdom_s: f64,
    pub summary_s: f64,
    pub week_runs: u64,
    pub week_days: u32,
    pub week_hour: f64,
    pub week_live_s: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CourseDef {
    pub age: f64,
    pub person_age: f64,
    pub drops: Vec<f64>,
    pub gaps: Vec<f64>,
    pub max_ticks: usize,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/replay")
}
