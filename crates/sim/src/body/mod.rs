//! Bodies: how a person or an animal moves through the map. One body for every kind, sized by its
//! traits (crates/sim/src/mind/traits.rs): it walks, sneaks and runs on the ground and over what
//! it can step onto, slides along what it meets, slips through gaps it fits, climbs what its kind
//! can grip, jumps onto tops it can reach, falls and lands (hurt past its safe drop), swims, and
//! goes in and out of buildings by their doors. Values in `defs/sim/body.toml`.

pub mod audit;
pub mod indoor;
mod motion;
pub mod nav;
pub mod solids;

pub use motion::step;

use crate::geom::Pt;
use crate::mind::traits::Traits;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub gravity: f64,
    pub froude_walk: f64,
    pub froude_run: f64,
    pub froude_sneak: f64,
    pub substep_m: f64,
    pub climb_share: f64,
    pub mantle_s: f64,
    pub fence_top_share: f64,
    pub fatal_drops: f64,
    pub recover_s: f64,
    pub rest_m: f64,
    pub vault_share: f64,
    pub density: f64,
    pub collide_share: f64,
    pub step_share: f64,
    pub size_spread: f64,
    pub condition_sd: f64,
    /// the body condition scale's ends (1-9; read by mind::traits)
    pub condition_scale: [f64; 2],
    pub condition_mass: f64,
    pub adult_age: std::collections::BTreeMap<String, f64>,
    pub old_age: std::collections::BTreeMap<String, f64>,
    pub sidesteps: u32,
    pub replan_s: f64,
    pub stuck_m: f64,
    pub grip: GripDef,
    pub gap: BTreeMap<String, f64>,
    pub tree: TreeDef,
    pub prop_radius: BTreeMap<String, f64>,
    pub prop_grip: BTreeMap<String, String>,
    /// an overhead wire as a solid: half its thickness (m) and its grip
    pub wire_half: f64,
    pub wire_grip: String,
    /// a parked bicycle's height (m)
    pub bicycle_height: f64,
    pub thickness: BTreeMap<String, f64>,
    pub cell_m: f64,
    pub roof_step_m: f64,
    pub flat_roofs: Vec<String>,
    pub climb_elements: Vec<String>,
    pub swim_share: f64,
    pub water_kinds: Vec<String>,
    pub nav: nav::NavDef,
    pub indoor: indoor::IndoorDef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GripDef {
    pub wall_material: BTreeMap<String, String>,
    pub barrier_form: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeDef {
    pub buckling_coeff: f64,
    pub buckling_exp: f64,
    pub perch_share: f64,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/body")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gait {
    Still,
    Sneak,
    Walk,
    Run,
}

impl Gait {
    pub fn name(self) -> &'static str {
        match self {
            Gait::Still => "still",
            Gait::Sneak => "sneak",
            Gait::Walk => "walk",
            Gait::Run => "run",
        }
    }
    pub fn parse(s: &str) -> Option<Gait> {
        [Gait::Still, Gait::Sneak, Gait::Walk, Gait::Run].into_iter().find(|g| g.name() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Ground,
    /// on a wall, trunk or pipe: `up` climbing, else going down
    Climb { solid: usize, normal: Pt, up: bool },
    Air,
    Swim,
    /// down after a hard landing, getting up for `left` more seconds
    Recover { left: f64 },
}

impl Mode {
    pub fn name(&self) -> &'static str {
        match self {
            Mode::Ground => "ground",
            Mode::Climb { .. } => "climb",
            Mode::Air => "air",
            Mode::Swim => "swim",
            Mode::Recover { .. } => "recover",
        }
    }
}

/// what a body is asked to do this tick (by the player's controls or a mind)
#[derive(Clone, Copy, Debug, Default)]
pub struct Intent {
    /// where to go, length 0..1 (a share of the gait's speed)
    pub dir: Pt,
    pub gait: Option<Gait>,
    /// get over what is ahead (jump, or climb when it grips)
    pub jump: bool,
    /// let go of a climb
    pub drop: bool,
    /// intend to pass through building doors (player steering or indoor-bound walker)
    pub enter: bool,
}

#[derive(Clone, Debug)]
pub struct Body {
    pub p: Pt,
    /// height of the feet (absolute, the terrain's datum)
    pub z: f64,
    pub vz: f64,
    pub yaw: f64,
    pub gait: Gait,
    pub mode: Mode,
    pub indoor: Option<usize>,
    /// the solid it stands on, if not the ground
    pub on: Option<usize>,
    /// the highest point of the current fall
    pub peak: f64,
    pub t: Traits,
    /// speed over the ground last step (m/s)
    pub speed: f64,
    /// wet from swimming, for the splash and shake (s since leaving water; infinite when dry)
    pub out_of_water: f64,
}

/// what happened to a body in a step
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Blocked { solid: usize },
    Climbing { solid: usize },
    Topped { solid: usize },
    Landed { drop: f64, hurt: f64 },
    Entered { building: usize },
    Left { building: usize },
    Splash,
}

impl Body {
    pub fn new(t: Traits, p: Pt, z: f64) -> Body {
        Body { p, z, vz: 0.0, yaw: 0.0, gait: Gait::Still, mode: Mode::Ground, indoor: None, on: None, peak: z, t, speed: 0.0, out_of_water: f64::INFINITY }
    }
    /// speed of a gait (m/s)
    pub fn gait_speed(&self, g: Gait) -> f64 {
        match g {
            Gait::Still => 0.0,
            Gait::Sneak => self.t.sneak,
            Gait::Walk => self.t.walk,
            Gait::Run => self.t.run,
        }
    }
    /// eye height over the feet
    pub fn eye(&self) -> f64 {
        self.t.height
    }
}
