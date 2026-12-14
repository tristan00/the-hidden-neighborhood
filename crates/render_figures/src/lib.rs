//! People and animals as drawn: one skinned body from a part table, gait from body size, clothing
//! by season and weather, poses with held props. Plain Rust, no engine: crates/render draws what
//! this returns. Values in `defs/render/figures_*.toml`.
//!
//! Use: a [`Figure`] is built once per individual (its kind, seed, age, height, mass), for the
//! weather and at a level of detail ([`lod::level`]); each frame an [`Animator`] (or [`pose_at`])
//! turns the game's [`Motion`] into a [`Pose`]; [`Figure::draw`] skins it on the CPU into
//! render_kit pieces, or [`Figure::bone_matrices`] gives the matrices to skin `Figure::pieces` on
//! the GPU. [`Track`] smooths the game's positions between ticks.

pub mod body;
pub mod clothing;
pub mod defs;
pub mod gait;
pub mod identity;
pub mod lod;
pub mod math;
pub mod mesh;
pub mod pose;
pub mod random;
pub mod skeleton;
pub mod splash;
pub mod term;
pub mod track;

pub use body::Figure;
pub use pose::{pose_at, Animator, Pose};
pub use track::Track;

use anyhow::Result;
use render_kit::Piece;

/// who a figure is: what the game states about the body; zero where it states nothing
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spec {
    /// `person` or a species key of defs/render/figures_kinds.toml
    pub kind: String,
    pub seed: u64,
    pub age_years: f64,
    pub height_m: f64,
    pub mass_kg: f64,
}

/// the weather a figure is dressed for
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    /// air temperature (C)
    pub air_c: f64,
    pub rain: bool,
}

/// one body as the game shows it at a moment
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motion {
    pub kind: String,
    pub seed: u64,
    pub age_years: f64,
    pub height_m: f64,
    pub mass_kg: f64,
    /// where it stands (m, the map's frame: x east, y north, z up)
    pub position: [f64; 3],
    /// radians, 0 facing +x (east), counter-clockwise
    pub yaw: f64,
    /// m/s
    pub speed: f64,
    /// still, sneak, walk, run
    pub gait: String,
    /// ground, climb, air, swim, squeeze
    pub mode: String,
    /// a pose key of defs/render/figures_poses.toml (empty: none)
    pub pose: String,
    /// a prop key (empty: none)
    pub prop: String,
    /// seconds
    pub time: f64,
}

impl Motion {
    pub fn spec(&self) -> Spec {
        Spec { kind: self.kind.clone(), seed: self.seed, age_years: self.age_years, height_m: self.height_m, mass_kg: self.mass_kg }
    }
}

/// a body drawn on its own: built for the weather at the detail its distance from the eye calls
/// for, posed without memory, skinned on the CPU (a renderer that keeps figures from frame to
/// frame builds each once and keeps an [`Animator`] instead)
pub fn draw(m: &Motion, weather: &Weather, distance: f64, ground: &dyn Fn([f64; 2]) -> f64) -> Result<Vec<Piece>> {
    let fig = Figure::new(&m.spec(), weather, lod::level(distance))?;
    fig.draw(&pose_at(&fig, m, ground)?)
}

#[cfg(test)]
mod tests;
