//! The tables behind every figure, loaded once from `defs/render/figures_*.toml`: body templates
//! (figures_plans), kinds (figures_kinds), people's proportions and looks (figures_people),
//! clothing (figures_clothing), poses and props (figures_poses), motion, smoothing and detail
//! levels (figures_motion).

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

/// one body plan: bones, the parts on them, the legs that walk, and what moves on its own
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    /// proportions a kind may leave out
    #[serde(default)]
    pub defaults: BTreeMap<String, f64>,
    /// proportions worked out from the kind's own, in order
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
    /// the bone's head, from its parent's head (fractions of the body's scale)
    pub at: T3,
    /// from its head to its tail, when it has no single child to point at
    #[serde(default)]
    pub tail: Option<T3>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct PartDef {
    pub bone: String,
    /// tube (a tapered capsule from `from` to `to`) or ellipsoid (at `at`, semi-axes `radii`)
    #[serde(default)]
    pub shape: String,
    #[serde(default)]
    pub from: Option<T3>,
    #[serde(default)]
    pub to: Option<T3>,
    #[serde(default)]
    pub at: Option<T3>,
    /// a tube's radii at its two ends (the radius square to the side)
    #[serde(default)]
    pub r: Option<[Term; 2]>,
    #[serde(default)]
    pub radii: Option<T3>,
    /// a tube's width to the side over its other radius
    #[serde(default)]
    pub aspect: Option<Term>,
    /// a tube's end caps' depth as a share of their radius (default round, [1, 1])
    #[serde(default)]
    pub cap: Option<[f64; 2]>,
    /// superellipse exponent of a tube's section (2 round, higher squarer)
    #[serde(default)]
    pub squareness: Option<f64>,
    pub colour: String,
    pub material: String,
    /// what clothing can cover
    #[serde(default)]
    pub tag: String,
    /// a look flag the part needs (hair:short, beard, glasses, ...)
    #[serde(default)]
    pub when: String,
    /// also drawn mirrored across the body's middle (parts on `_l` bones always are)
    #[serde(default)]
    pub mirror: bool,
    #[serde(default)]
    pub tuft: Option<Tuft>,
    #[serde(default)]
    pub paint: Paint,
}

/// how a part's colour varies over it: an upper and an under colour by the way the surface faces,
/// a tip, bands along a tube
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
    /// share of the tube's length the tip colour covers
    #[serde(default)]
    pub tip_len: Term,
    #[serde(default)]
    pub band: String,
    #[serde(default)]
    pub bands: Term,
}

/// strands (fur guard hairs, spines, crest feathers) standing out of the surface where it faces
/// up more than `cut`
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Tuft {
    pub len: Term,
    /// width at the base, as a share of the length
    pub width: f64,
    /// lean back along the part, as a share of the length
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
    /// the gait phase key of this leg
    pub key: String,
    /// which way the middle joint bends: 1 forward (a knee), -1 back (an elbow)
    pub bend: f64,
}

/// a bone that swings with a leg's phase (arms against the legs), degrees per stride length over
/// leg height
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Swing {
    pub bone: String,
    pub leg: String,
    pub axis: usize,
    pub amp: f64,
}

/// a bone rocking about one axis: `amp` degrees, `rate` cycles a second (0: with the gait or the
/// mode's own cycle), `phase` its offset in cycles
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
    /// head-body length (m) of a typical adult; a person's scale is their height instead
    #[serde(default)]
    pub length: f64,
    /// mass (kg) of a typical adult
    #[serde(default)]
    pub mass: f64,
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
    /// colour sets, one picked by the individual's seed
    #[serde(default)]
    pub coats: Vec<BTreeMap<String, Rgb>>,
    /// gaits used instead of the template's
    #[serde(default)]
    pub gaits: Option<Vec<String>>,
}

/// skin drawn lined from an age: the skin material key and its aged one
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

/// a person's proportions at an age (years): median height male and female (m); head, hip and
/// arm as shares of height; median BMI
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
    /// Rohrer's index (mass over height cubed, kg/m3) the template's girths are drawn at
    pub rohrer: f64,
    pub params: BTreeMap<String, f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HairColour {
    pub colour: Rgb,
    /// the skin tones (indices into `skin`) it is found with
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
    /// air temperature (C) and the clothing insulation (clo) people wear outdoors at it
    pub clo: Vec<[f64; 2]>,
    /// an ensemble's insulation from its garments': a + b * sum
    pub ensemble: [f64; 2],
    /// how far (clo) an outfit may be from what the weather calls for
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
    /// thickness over what it covers (m)
    pub pad: f64,
    #[serde(default)]
    pub cover: Vec<Cover>,
    #[serde(default)]
    pub parts: Vec<PartDef>,
    /// printed fabrics (material keys) one in `print_share` of these garments is made of
    #[serde(default)]
    pub prints: Vec<String>,
    #[serde(default)]
    pub print_share: f64,
}

/// a garment over the body parts with a tag, from and to shares of their length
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
    /// share of people in the rain who carry the prop rather than wear the garment
    pub prop_share: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Poses {
    /// template -> pose key -> pose
    pub pose: BTreeMap<String, BTreeMap<String, PoseDef>>,
    pub prop: BTreeMap<String, PropDef>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct PoseDef {
    /// bone -> roll, pitch, yaw (degrees) over its rest
    #[serde(default)]
    pub bones: BTreeMap<String, [f64; 3]>,
    /// `_l` bones also set on their `_r` twin, mirrored
    #[serde(default)]
    pub sym: bool,
    /// share of the root's rest height it is lowered by
    #[serde(default)]
    pub drop: f64,
    /// legs (keys) kept on the ground; absent: all
    #[serde(default)]
    pub ik: Option<Vec<String>>,
    #[serde(default)]
    pub cycle: Vec<Cycle>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct PropDef {
    pub bone: String,
    /// bone -> roll, pitch, yaw (degrees) the holder keeps while carrying it, unless the pose
    /// moves that bone itself
    #[serde(default)]
    pub hold: BTreeMap<String, [f64; 3]>,
    /// kept upright with the body (a mower on its wheels, a can, a bag hanging) rather than
    /// turned with the hand
    #[serde(default)]
    pub upright: bool,
    pub parts: Vec<PropPart>,
}

/// a prop's piece, in metres from the bone's head in the body's rest frame
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct PropPart {
    /// box (centre `at`, `size`), tube (`at` to `to`, radii `r`) or ellipsoid (`at`, semi-axes `size`)
    pub shape: String,
    pub at: [f64; 3],
    #[serde(default)]
    pub to: [f64; 3],
    /// a tube's end caps' depth as a share of their radius (default round, [1, 1])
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
    /// stride length over leg height = a * Froude^b
    pub stride: [f64; 2],
    pub gait: BTreeMap<String, Gait>,
    pub mode: BTreeMap<String, Mode>,
    /// a swinging foot's lift, as a share of leg height
    pub lift: f64,
    /// the body's rise and fall over a step, as a share of leg height
    pub bob: f64,
    /// how much lower the hip goes, on average, moving than standing, as a share of leg height
    pub stride_drop: f64,
    pub sneak: Sneak,
    pub breath: Breath,
    pub look: Look,
    /// seconds to blend from one pose to the next
    pub blend: f64,
    /// seconds for the shown speed to settle halfway to the body's
    pub ease: f64,
    /// share of a tube's length at each end whose skin bends with the bone it joins
    pub skin_blend: f64,
    /// the middle joint never straightens past this angle (degrees short of straight)
    pub straight: f64,
    pub track: Track,
    pub lod: Vec<Level>,
    pub splash: Splash,
    pub random: Random,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Gait {
    /// the gait is used up to this Froude number
    pub froude: f64,
    /// share of a stride a foot is on the ground
    pub duty: f64,
    /// leg key -> phase in the stride
    pub phases: BTreeMap<String, f64>,
    /// how high a swinging foot is lifted, as a share of leg height (default the motion table's)
    #[serde(default)]
    pub lift: Option<f64>,
    /// a pose key held on top of the stride while the gait is used (arms bent in a run)
    #[serde(default)]
    pub pose: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    /// the pose key it shows
    pub pose: String,
    /// distance covered per cycle of its own motion, as a share of leg height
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
    /// breaths a minute = k * mass^e (mass in kg)
    pub k: f64,
    pub e: f64,
    /// degrees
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
    /// used up to this distance (m)
    pub distance: f64,
    /// points around a tube's section
    pub ring: usize,
    /// sections along a tube
    pub rings: usize,
    /// points around an ellipsoid's equator
    pub sphere: usize,
    /// strands drawn
    pub tufts: bool,
    /// full (each foot on the ground under it), planar (on the ground under the body), frozen
    pub gait: String,
    /// poses a second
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
