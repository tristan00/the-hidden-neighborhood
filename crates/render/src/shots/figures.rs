//! Bodies posed into offline frames (`--figures list.json`): each entry a body of a kind at a place,
//! heading, gait and moment, drawn at full detail into the frame's pieces; a studio sheet of an
//! animal (tools/capture.py studio) stands one on an empty map and frames it from several sides.
//! The weather they are dressed for is the render's: its month's air temperature from the map's
//! season, else defs/render/play.toml unstated_air_c.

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
    /// the bearing it faces (degrees from north, clockwise, as cameras are given)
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

/// the pieces of every body the list holds, standing on `ground`
pub fn pieces(list: &Path, weather: &Weather, ground: &dyn Fn([f64; 2]) -> f64) -> Result<Vec<Piece>> {
    let text = std::fs::read_to_string(list).with_context(|| format!("reading {}", list.display()))?;
    let entries: Vec<Entry> = serde_json::from_str(&text).with_context(|| format!("parsing {}", list.display()))?;
    let mut out = vec![];
    for e in entries {
        // a bearing (clockwise from north) to the figure's yaw (counter-clockwise from east)
        let yaw = (map::units::DEG_HALF_TURN / 2.0 - e.yaw).to_radians();
        let m = Motion { kind: e.kind, seed: e.seed, age_years: e.age_years, height_m: e.height_m, mass_kg: e.mass_kg, position: e.position, yaw, speed: e.speed, gait: e.gait, mode: e.mode, pose: e.pose, prop: e.prop, time: e.time };
        // at full detail: drawn as if at no distance
        out.extend(render_figures::draw(&m, weather, 0.0, ground)?);
    }
    Ok(out)
}
