use crate::term::{Term, T3};
use map::defs;
use render_kit::Rgb;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plans {
    pub template: BTreeMap<String, Template>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    #[serde(default)]
    pub defaults: BTreeMap<String, f64>,
    #[serde(default)]
    pub derive: Vec<(String, Term)>,
    pub bones: Vec<BoneDef>,
    pub parts: Vec<PartDef>,
    pub legs: Vec<LegDef>,
    #[serde(default)]
    pub swing: Vec<Swing>,
    #[serde(default)]
    pub idle: Vec<Cycle>,
    #[serde(default)]
    pub breathe: Vec<Share>,
    #[serde(default)]
    pub look: Vec<Share>,
    #[serde(default)]
    pub stoop: Vec<Share>,
    pub gaits: Vec<String>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct BoneDef {
    pub name: String,
    #[serde(default)]
    pub parent: String,
    pub at: T3,
    #[serde(default)]
    pub tail: Option<T3>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct PartDef {
    pub bone: String,
    #[serde(default)]
    pub shape: String,
    #[serde(default)]
    pub from: Option<T3>,
    #[serde(default)]
    pub to: Option<T3>,
    #[serde(default)]
    pub at: Option<T3>,
    #[serde(default)]
    pub r: Option<[Term; 2]>,
    #[serde(default)]
    pub radii: Option<T3>,
    #[serde(default)]
    pub aspect: Option<Term>,
    #[serde(default)]
    pub cap: Option<[f64; 2]>,
    #[serde(default)]
    pub squareness: Option<f64>,
    pub colour: String,
    pub material: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub when: String,
    #[serde(default)]
    pub mirror: bool,
    #[serde(default)]
    pub tuft: Option<Tuft>,
    #[serde(default)]
    pub paint: Paint,
}

#[derive(Deserialize, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct Paint {
    #[serde(default)]
    pub over: String,
    #[serde(default)]
    pub over_cut: Term,
    #[serde(default)]
    pub under: String,
    #[serde(default)]
    pub under_cut: Term,
    #[serde(default)]
    pub tip: String,
    #[serde(default)]
    pub tip_len: Term,
    #[serde(default)]
    pub band: String,
    #[serde(default)]
    pub bands: Term,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Tuft {
    pub len: Term,
    pub width: f64,
    pub lean: f64,
    pub cut: f64,
    #[serde(default)]
    pub colour: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct LegDef {
    pub upper: String,
    pub lower: String,
    pub foot: String,
    pub key: String,
    pub bend: f64,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Swing {
    pub bone: String,
    pub leg: String,
    pub axis: usize,
    pub amp: f64,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Cycle {
    pub bone: String,
    pub axis: usize,
    pub amp: f64,
    #[serde(default)]
    pub rate: f64,
    #[serde(default)]
    pub phase: f64,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Share {
    pub bone: String,
    pub share: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kinds {
    pub kind: BTreeMap<String, Kind>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    pub template: String,
    #[serde(default)]
    pub length: f64,
    #[serde(default)]
    pub mass: f64,
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
    #[serde(default)]
    pub coats: Vec<BTreeMap<String, Rgb>>,
    #[serde(default)]
    pub gaits: Option<Vec<String>>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Aged {
    pub from_age: f64,
    pub skin: String,
    pub material: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct People {
    pub ages: Vec<AgeRow>,
    pub height_sd: f64,
    pub sex: BTreeMap<String, Sex>,
    pub kyphosis: Vec<[f64; 2]>,
    pub skin: Vec<Rgb>,
    pub hair: Vec<HairColour>,
    pub grey: Vec<[f64; 2]>,
    pub grey_colour: Rgb,
    pub styles: Vec<Style>,
    pub beard: Beard,
    pub glasses: Vec<[f64; 2]>,
    pub aged: Aged,
    pub features: BTreeMap<String, Rgb>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgeRow {
    pub age: f64,
    pub m: f64,
    pub f: f64,
    pub head: f64,
    pub leg: f64,
    pub arm: f64,
    pub bmi: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sex {
    pub share: f64,
    pub rohrer: f64,
    pub params: BTreeMap<String, f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HairColour {
    pub colour: Rgb,
    pub tones: [usize; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Style {
    pub name: String,
    pub m: f64,
    pub f: f64,
    pub min_age: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beard {
    pub share: f64,
    pub min_age: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clothing {
    pub clo: Vec<[f64; 2]>,
    pub ensemble: [f64; 2],
    pub tolerance: f64,
    pub garment: BTreeMap<String, Garment>,
    pub outfit: Vec<Outfit>,
    pub rain: Rain,
    pub palette: BTreeMap<String, Vec<Rgb>>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Garment {
    pub clo: f64,
    pub material: String,
    pub palette: String,
    pub pad: f64,
    #[serde(default)]
    pub cover: Vec<Cover>,
    #[serde(default)]
    pub parts: Vec<PartDef>,
    #[serde(default)]
    pub prints: Vec<String>,
    #[serde(default)]
    pub print_share: f64,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Cover {
    pub tag: String,
    #[serde(default)]
    pub from: f64,
    #[serde(default = "one")]
    pub to: f64,
}

fn one() -> f64 {
    1.0
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Outfit {
    pub garments: Vec<String>,
    pub share: f64,
    #[serde(default)]
    pub min_age: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rain {
    pub garment: String,
    pub prop: String,
    pub prop_share: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Poses {
    pub pose: BTreeMap<String, BTreeMap<String, PoseDef>>,
    pub prop: BTreeMap<String, PropDef>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct PoseDef {
    #[serde(default)]
    pub bones: BTreeMap<String, [f64; 3]>,
    #[serde(default)]
    pub sym: bool,
    #[serde(default)]
    pub drop: f64,
    #[serde(default)]
    pub ik: Option<Vec<String>>,
    #[serde(default)]
    pub cycle: Vec<Cycle>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct PropDef {
    pub bone: String,
    #[serde(default)]
    pub hold: BTreeMap<String, [f64; 3]>,
    #[serde(default)]
    pub upright: bool,
    pub parts: Vec<PropPart>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct PropPart {
    pub shape: String,
    pub at: [f64; 3],
    #[serde(default)]
    pub to: [f64; 3],
    #[serde(default)]
    pub cap: Option<[f64; 2]>,
    #[serde(default)]
    pub size: [f64; 3],
    #[serde(default)]
    pub r: [f64; 2],
    pub colour: Rgb,
    pub material: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    pub gravity: f64,
    pub stride: [f64; 2],
    pub gait: BTreeMap<String, Gait>,
    pub mode: BTreeMap<String, Mode>,
    pub lift: f64,
    pub bob: f64,
    pub stride_drop: f64,
    pub sneak: Sneak,
    pub breath: Breath,
    pub look: Look,
    pub blend: f64,
    pub ease: f64,
    pub skin_blend: f64,
    pub straight: f64,
    pub track: Track,
    pub lod: Vec<Level>,
    pub splash: Splash,
    pub random: Random,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Gait {
    pub froude: f64,
    pub duty: f64,
    pub phases: BTreeMap<String, f64>,
    #[serde(default)]
    pub lift: Option<f64>,
    #[serde(default)]
    pub pose: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    pub pose: String,
    pub stride: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sneak {
    pub drop: f64,
    pub stride: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Breath {
    pub k: f64,
    pub e: f64,
    pub amp: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub amp: f64,
    pub period: f64,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub half_life: f64,
    pub yaw_half_life: f64,
    pub teleport: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Level {
    pub distance: f64,
    pub ring: usize,
    pub rings: usize,
    pub sphere: usize,
    pub tufts: bool,
    pub gait: String,
    pub rate: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Splash {
    pub speed: f64,
    pub life: f64,
    pub every: f64,
    pub start: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Random {
    pub mix: [String; 3],
    pub shifts: [u32; 3],
}

macro_rules! table {
    ($f:ident, $t:ty, $name:literal) => {
        pub fn $f() -> &'static $t {
            static D: OnceLock<$t> = OnceLock::new();
            defs::once(&D, $name)
        }
    };
}

table!(plans, Plans, "render/figures_plans");
table!(kinds, Kinds, "render/figures_kinds");
table!(people, People, "render/figures_people");
table!(clothing, Clothing, "render/figures_clothing");
table!(poses, Poses, "render/figures_poses");
table!(motion, Motion, "render/figures_motion");
