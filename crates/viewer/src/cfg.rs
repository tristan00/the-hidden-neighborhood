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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Building {
    pub door: Rgb,
    pub door_depth: f64,
    pub door_out: f64,
    /// roof shapes drawn with hips (sloping in from the ends too)
    pub hipped: Vec<String>,
    /// a pitched roof reaches this far past its walls (m)
    pub overhang: f64,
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
    pub thickness: BTreeMap<String, f64>,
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
    pub barrier: BTreeMap<String, Rgb>,
    pub barrier_default: Rgb,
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
    for (name, has) in [("building.wall", cfg.building.wall.contains_key("default")), ("building.roof", cfg.building.roof.contains_key("default")), ("barrier.thickness", cfg.barrier.thickness.contains_key("default")), ("prop", cfg.prop.contains_key("default"))] {
        anyhow::ensure!(has, "defs/viewer.toml: [{name}] needs a default entry");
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
