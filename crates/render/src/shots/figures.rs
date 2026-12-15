use anyhow::{Context, Result};
use render_figures::{Motion, Weather};
use render_kit::Piece;
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub kind: String,
    #[serde(default)]
    pub seed: u64,
    pub age_years: f64,
    pub height_m: f64,
    pub mass_kg: f64,
    pub position: [f64; 3],
    pub yaw: f64,
    #[serde(default)]
    pub speed: f64,
    pub gait: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub pose: String,
    #[serde(default)]
    pub prop: String,
    #[serde(default)]
    pub time: f64,
}

pub fn pieces(list: &Path, weather: &Weather, ground: &dyn Fn([f64; 2]) -> f64) -> Result<Vec<Piece>> {
    let text = std::fs::read_to_string(list).with_context(|| format!("reading {}", list.display()))?;
    let entries: Vec<Entry> = serde_json::from_str(&text).with_context(|| format!("parsing {}", list.display()))?;
    let mut out = vec![];
    for e in entries {
        let yaw = (map::units::DEG_HALF_TURN / 2.0 - e.yaw).to_radians();
        let m = Motion { kind: e.kind, seed: e.seed, age_years: e.age_years, height_m: e.height_m, mass_kg: e.mass_kg, position: e.position, yaw, speed: e.speed, gait: e.gait, mode: e.mode, pose: e.pose, prop: e.prop, time: e.time };
        out.extend(render_figures::draw(&m, weather, 0.0, ground)?);
    }
    Ok(out)
}
