//! Viewer settings (`defs/viewer.toml`) and the shared palette (`defs/render.toml`).

use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

pub type Rgb = [u8; 3];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cfg {
    pub size: [u32; 2],
    pub fov: f64,
    pub near: f64,
    pub msaa: u32,
    pub sky: Rgb,
    pub fog_start: f64,
    pub fog_end: f64,
    pub sun: [f64; 3],
    pub ambient: f64,
    pub diffuse: f64,
    /// shadow map texels across
    pub shadow_map: u32,
    /// normal offset against self-shadowing, in shadow map texels
    pub shadow_offset: f64,
    pub eye: f64,
    pub walk_speed: f64,
    pub run_speed: f64,
    pub fly_speed: f64,
    pub fly_run: f64,
    pub look: f64,
    pub max_pitch: f64,
    pub double_click: f64,
    pub top_span: f64,
    pub top_height: f64,
    pub outside: Rgb,
    pub outside_reach: f64,
    pub layer_step: f64,
    pub curb: Curb,
    pub marking: Marking,
    pub rail: RailCfg,
    pub building: Building,
    pub tree: Tree,
    pub barrier: Barrier,
    pub wire: Wire,
    pub bridge: Bridge,
    pub prop: BTreeMap<String, Prop>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curb {
    pub width: f64,
    pub lowered_height: f64,
    pub colour: Rgb,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marking {
    pub lift: f64,
}

/// rails: head width (m), drawn just above the street's surface
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RailCfg {
    pub width: f64,
    pub colour: Rgb,
}

/// a shop front around a shop door: windows either side, a sign board above
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShopFront {
    pub window: Rgb,
    /// window width each side of the door (m), sill and head heights over the floor
    pub window_width: f64,
    pub sill: f64,
    pub head: f64,
    pub sign: Rgb,
    /// sign board height (m), gap over the door head, and how far it stands out
    pub sign_height: f64,
    pub sign_gap: f64,
    pub sign_depth: f64,
    /// the ground storey of a wall holding a shop door is glazed along its length: bays at least
    /// window_width + pier wide, a pier of wall between two windows (m)
    pub pier: f64,
}

/// a roof form over the footprint's bounding rectangle along roof_dir (see defs/viewer.toml)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoofForm {
    /// "flat", "ridge" (slopes across the ridge, and from the ends when hipped), "shed" (one slope
    /// along roof_dir) or "radial" (rising from all round to the middle)
    pub kind: String,
    /// the half profile from the eave to the top: [share of the way in, share of the rise] points
    /// from [0, 0] to [1, 1], each segment no steeper than the one before (concave)
    #[serde(default)]
    pub profile: Vec<[f64; 2]>,
    /// or a curve: rise share (1 - (1 - in)^a)^b, drawn in `segments` straight pieces
    #[serde(default)]
    pub curve: Option<[f64; 2]>,
    #[serde(default)]
    pub segments: usize,
    /// "ridge": where the ridge stands across the width, a share from the eave right of roof_dir
    #[serde(default)]
    pub ridge: f64,
    /// "ridge": rise share where slopes from the ends begin (0 hipped from the eaves, 1 gable walls)
    #[serde(default)]
    pub hip_from: f64,
    /// "ridge": the end slopes rise over the half length to one apex (else at the sides' pitch)
    #[serde(default)]
    pub apex: bool,
    /// the roof reaches past the walls by `overhang`
    #[serde(default)]
    pub eaves: bool,
}

impl RoofForm {
    /// the half profile as points, from the curve where one is given
    pub fn half_profile(&self) -> Vec<[f64; 2]> {
        match self.curve {
            Some([a, b]) => (0..=self.segments)
                .map(|k| {
                    let q = k as f64 / self.segments as f64;
                    [q, (1.0 - (1.0 - q).powf(a)).max(0.0).powf(b)]
                })
                .collect(),
            None => self.profile.clone(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Building {
    pub door: Rgb,
    pub door_depth: f64,
    pub door_out: f64,
    /// a pitched roof reaches this far past its walls (m)
    pub overhang: f64,
    /// roof heights (shares of the rise) closer than this are one plane
    pub plane_tolerance: f64,
    /// a courtyard at least this wide (4 area / perimeter, m) has the roof slope down to it
    pub courtyard_width: f64,
    /// a radial roof (dome, cone) is drawn with this many sides
    pub radial_sides: usize,
    /// how each roof form the map states is drawn; others take "default"
    pub roof_form: BTreeMap<String, RoofForm>,
    pub shop: ShopFront,
    pub window: Window,
    pub wall: BTreeMap<String, Rgb>,
    pub roof: BTreeMap<String, Rgb>,
}

/// how windows are drawn (no source maps windows: this is the viewer's way of showing storeys)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub colour: Rgb,
    /// a wall is cut into bays at least this wide (m), a window in each
    pub bay: f64,
    /// a facade runs on round corners turning less than this (degrees)
    pub run_turn: f64,
    pub width: f64,
    /// sill and head over the storey's floor (m)
    pub sill: f64,
    pub head: f64,
    /// a window is at most this share of its bay's width and of its storey's height
    pub max_share: f64,
    pub depth: f64,
    pub out: f64,
    /// how far outside a wall another building is looked for, and a door near the wall's line (m)
    pub party_test: f64,
    /// clearance between a window and a door beside it (m)
    pub door_clear: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tree {
    pub trunk: Rgb,
    pub trunk_ratio: f64,
    pub trunk_min: f64,
    pub trunk_sides: usize,
    pub crown_segments: usize,
    pub needle_dim: f64,
    /// leaf type (or default) -> form drawn for a crown with no form
    pub unknown_form: BTreeMap<String, String>,
    pub form: BTreeMap<String, Form>,
    pub palm: Palm,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    /// [height up the crown 0..1, radius share 0..1]
    pub outline: Vec<[f64; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palm {
    pub fronds: usize,
    pub width: f64,
    /// a leaf's midrib: [share of the crown radius out, height over its base in crown radii, width share]
    pub blade: Vec<[f64; 3]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Barrier {
    /// thickness (m) by kind of a barrier whose form is not drawn (unknown); others get default
    pub thickness: BTreeMap<String, f64>,
    /// colour by material; default for an unknown material
    pub material: BTreeMap<String, Rgb>,
    /// the parts of each form (m); a form not listed is drawn as a bar of `thickness`
    pub form: BTreeMap<String, BarrierForm>,
}

/// a barrier form's parts: a slab, posts, rails, bars or pickets, a mesh, a coping or a rounded top;
/// what is zero is not drawn
#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields, default)]
pub struct BarrierForm {
    /// a solid slab this thick from the foot to the top
    pub slab: f64,
    /// square posts this wide, this far apart (and at each end)
    pub post: f64,
    pub spacing: f64,
    /// horizontal rails at these shares of the height, this tall and as thick as `rail_depth`
    pub rails: Vec<f64>,
    pub rail: f64,
    pub rail_depth: f64,
    /// vertical bars or pickets this wide, with this gap between them; pointed pickets rise
    /// `point` over the top
    pub bar: f64,
    pub gap: f64,
    pub point: f64,
    /// how thick a bar or picket is across the line (0: as wide as `bar`, square)
    pub bar_depth: f64,
    /// a diamond wire mesh of this cell (drawn coarser than real fabric so it reads at a distance)
    /// with wires this wide
    pub mesh: f64,
    pub wire: f64,
    /// a coping on top of a slab: this much wider each side, this tall
    pub coping: [f64; 2],
    /// a rounded top: the corners cut this far (a hedge)
    pub round: f64,
    /// a cross-section profile across the line: (offset, share of the height) pairs, closed (a
    /// jersey barrier)
    pub profile: Vec<[f64; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wire {
    pub width: f64,
    pub colour: Rgb,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bridge {
    pub colour: Rgb,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Prop {
    pub shape: String,
    #[serde(default)]
    pub radius: f64,
    #[serde(default)]
    pub plate: [f64; 2],
    #[serde(default)]
    pub size: [f64; 2],
    /// a lamp's arm, from the pole toward the way it faces (m)
    #[serde(default)]
    pub arm: f64,
    pub colour: Rgb,
}

/// the plan palette, read for the colours both views share
#[derive(Deserialize)]
pub struct Palette {
    pub background: Rgb,
    pub surface: BTreeMap<String, Rgb>,
    pub surface_order: Vec<String>,
    pub shrub: Rgb,
    pub tree: Rgb,
    pub marking: BTreeMap<String, Rgb>,
    pub marking_default: Rgb,
    pub gate: Rgb,
}

pub fn load(defs: &Path) -> Result<(Cfg, Palette)> {
    let read = |n: &str| std::fs::read_to_string(defs.join(n)).with_context(|| format!("reading {}", defs.join(n).display()));
    let cfg: Cfg = toml::from_str(&read("viewer.toml")?).context("defs/viewer.toml")?;
    let pal: Palette = toml::from_str(&read("render.toml")?).context("defs/render.toml")?;
    anyhow::ensure!(cfg.tree.unknown_form.contains_key("default"), "defs/viewer.toml: [tree] unknown_form needs a default entry");
    for f in cfg.tree.unknown_form.values() {
        anyhow::ensure!(cfg.tree.form.contains_key(f), "defs/viewer.toml: unknown_form names {f}, which has no [tree.form.{f}]");
    }
    for (name, f) in &cfg.tree.form {
        anyhow::ensure!(cfg.tree.palm.blade.len() >= 2, "defs/viewer.toml: [tree.palm] blade needs two points or more");
        anyhow::ensure!(name == "palm" || (f.outline.len() >= 2 && f.outline.windows(2).all(|w| w[1][0] > w[0][0])), "defs/viewer.toml: [tree.form.{name}] outline needs points of rising t");
    }
    for (name, has) in [("building.wall", cfg.building.wall.contains_key("default")), ("building.roof", cfg.building.roof.contains_key("default")), ("barrier.thickness", cfg.barrier.thickness.contains_key("default")), ("barrier.material", cfg.barrier.material.contains_key("default")), ("prop", cfg.prop.contains_key("default"))] {
        anyhow::ensure!(has, "defs/viewer.toml: [{name}] needs a default entry");
    }
    anyhow::ensure!(cfg.building.roof_form.contains_key("default"), "defs/viewer.toml: [building.roof_form] needs a default entry");
    anyhow::ensure!(cfg.building.radial_sides >= 3, "defs/viewer.toml: building.radial_sides is at least 3");
    for (name, f) in &cfg.building.roof_form {
        let bad = |why: &str| anyhow::anyhow!("defs/viewer.toml: [building.roof_form.{name}] {why}");
        match f.kind.as_str() {
            "flat" => continue,
            "ridge" | "shed" | "radial" => {}
            k => return Err(bad(&format!("kind {k:?} is not flat, ridge, shed or radial"))),
        }
        if f.curve.is_some() && f.segments == 0 {
            return Err(bad("a curve needs segments"));
        }
        let p = f.half_profile();
        let ends = p.first().zip(p.last()).is_some_and(|(a, z)| *a == [0.0, 0.0] && *z == [1.0, 1.0]);
        if !ends {
            return Err(bad("profile runs from [0, 0] to [1, 1]"));
        }
        let slopes: Vec<f64> = p.windows(2).map(|s| (s[1][1] - s[0][1]) / (s[1][0] - s[0][0])).collect();
        if slopes.iter().any(|k| !k.is_finite() || *k < 0.0) || slopes.windows(2).any(|k| k[1] > k[0]) {
            return Err(bad("profile rises, each segment no steeper than the one before"));
        }
        if f.kind == "ridge" && !(f.ridge > 0.0 && f.ridge < 1.0 && (0.0..=1.0).contains(&f.hip_from)) {
            return Err(bad("ridge is a share strictly between 0 and 1, hip_from one from 0 to 1"));
        }
    }
    Ok((cfg, pal))
}

/// an sRGB colour as linear light
pub fn lin(c: Rgb) -> [f32; 3] {
    let f = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    [f(c[0]), f(c[1]), f(c[2])]
}

/// a table entry or its "default" (every table that is read this way has one: checked at load)
pub fn pick<'a, T>(m: &'a BTreeMap<String, T>, k: &str) -> &'a T {
    m.get(k).unwrap_or_else(|| &m["default"])
}
