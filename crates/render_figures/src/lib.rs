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

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spec {
    pub kind: String,
    pub seed: u64,
    pub age_years: f64,
    pub height_m: f64,
    pub mass_kg: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Weather {
    pub air_c: f64,
    pub rain: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Motion {
    pub kind: String,
    pub seed: u64,
    pub age_years: f64,
    pub height_m: f64,
    pub mass_kg: f64,
    pub position: [f64; 3],
    pub yaw: f64,
    pub speed: f64,
    pub gait: String,
    pub mode: String,
    pub pose: String,
    pub prop: String,
    pub time: f64,
}

impl Motion {
    pub fn spec(&self) -> Spec {
        Spec { kind: self.kind.clone(), seed: self.seed, age_years: self.age_years, height_m: self.height_m, mass_kg: self.mass_kg }
    }
}

pub fn draw(m: &Motion, weather: &Weather, distance: f64, ground: &dyn Fn([f64; 2]) -> f64) -> Result<Vec<Piece>> {
    let fig = Figure::new(&m.spec(), weather, lod::level(distance))?;
    fig.draw(&pose_at(&fig, m, ground)?)
}
