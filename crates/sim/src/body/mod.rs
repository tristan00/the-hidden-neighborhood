pub mod audit;
pub mod indoor;
mod motion;
pub mod nav;
pub mod solids;

pub use motion::{can_climb_solid, push_clear, step, step_with_mods, VEL_DECAY};

pub fn melee_reach(attacker: &Traits, target: &Traits) -> f64 {
    attacker.radius + target.radius + attacker.length * 0.45
}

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
    pub raised_bed: [f64; 3],
    pub wire_half: f64,
    pub wire_grip: String,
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
    pub den: BTreeMap<String, DenGeom>,
    pub den_build: DenBuildDef,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct DenBuildDef {
    pub line_grow: [f64; 2],
    pub line_drop_m: f64,
    pub line_stages: u8,
    pub hole_len_m: [f64; 2],
    pub hole_cone_deg: f64,
    pub hole_steps: u8,
    pub hedge_bonus: f64,
    pub hole_clear_m: f64,
    pub hole_roomy_m: f64,
    pub roomy_bonus: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct DenGeom {
    pub shape: String,
    pub size: [f64; 3],
    pub inward: f64,
    pub drop: f64,
    #[serde(default)]
    pub chamber: Option<[f64; 3]>,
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
    Climb { solid: usize, normal: Pt, up: bool },
    Air,
    Swim,
    Fly,
    Vault { from: Pt, to: Pt, from_z: f64, to_z: f64, t: f64, dur: f64, solid: usize },
    Recover { left: f64 },
}

impl Mode {
    pub fn name(&self) -> &'static str {
        match self {
            Mode::Ground => "ground",
            Mode::Climb { .. } => "climb",
            Mode::Air => "air",
            Mode::Swim => "swim",
            Mode::Fly => "fly",
            Mode::Vault { .. } => "vault",
            Mode::Recover { .. } => "recover",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Intent {
    pub dir: Pt,
    pub gait: Option<Gait>,
    pub jump: bool,
    pub drop: bool,
    pub enter: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MotionMods {
    pub run_mult: f64,
    pub jump_mult: f64,
    pub climb_mult: f64,
}

impl Default for MotionMods {
    fn default() -> Self {
        Self { run_mult: 1.0, jump_mult: 1.0, climb_mult: 1.0 }
    }
}

#[derive(Clone, Debug)]
pub struct Body {
    pub p: Pt,
    pub z: f64,
    pub vz: f64,
    pub vel: Pt,
    pub yaw: f64,
    pub gait: Gait,
    pub mode: Mode,
    pub indoor: Option<usize>,
    pub on: Option<usize>,
    pub peak: f64,
    pub t: Traits,
    pub speed: f64,
    pub out_of_water: f64,
    pub run_up_m: f64,
    pub run_z: f64,
    pub fly_alt: f64,
    pub crouched: bool,
}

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
        Body {
            p,
            z,
            vz: 0.0,
            vel: [0.0, 0.0],
            yaw: 0.0,
            gait: Gait::Still,
            mode: Mode::Ground,
            indoor: None,
            on: None,
            peak: z,
            t,
            speed: 0.0,
            out_of_water: f64::INFINITY,
            run_up_m: 0.0,
            run_z: z,
            fly_alt: 4.5,
            crouched: false,
        }
    }
    pub fn gait_speed(&self, g: Gait) -> f64 {
        match g {
            Gait::Still => 0.0,
            Gait::Sneak => self.t.sneak,
            Gait::Walk => self.t.walk,
            Gait::Run => self.t.run,
        }
    }
    pub fn collider_height(&self) -> f64 {
        if self.gait == Gait::Sneak || self.crouched {
            self.t.height * 0.72
        } else {
            self.t.height
        }
    }
    pub fn eye(&self) -> f64 {
        self.t.height
    }
}
