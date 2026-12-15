//! The menu's values (defs/menu.toml).

use bevy::prelude::Resource;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Resource, Clone)]
#[serde(deny_unknown_fields)]
pub struct MenuDef {
    pub title: String,
    pub window: [u32; 2],
    pub font_size: f64,
    pub heading_size: f64,
    pub margin: f64,
    pub gap: f64,
    pub text: [u8; 3],
    pub muted_text: [u8; 3],
    pub panel: [u8; 4],
    pub panel_border: [u8; 3],
    pub button: [u8; 3],
    pub button_hover: [u8; 3],
    pub button_focus: [u8; 3],
    pub button_primary: [u8; 3],
    pub button_primary_hover: [u8; 3],
    pub button_primary_focus: [u8; 3],
    pub border_focus: [u8; 3],
    pub border_px: f64,
    pub icon_px: f64,
    pub icon_ink: [u8; 3],
    pub skyline_px: [u32; 2],
    pub tower_width: [u32; 2],
    pub tower_height: [f64; 2],
    pub window_px: [u32; 2],
    pub window_gap: [u32; 2],
    pub lit_share: f64,
    pub sky_top: [u8; 3],
    pub sky_horizon: [u8; 3],
    pub tower: [u8; 3],
    pub lit: [u8; 3],
    pub skyline_seed: u64,
    pub builds: String,
    pub tile_url: String,
    pub tile_px: f64,
    pub tile_threads: usize,
    pub tile_max_age_days: f64,
    pub tile_cache: String,
    pub tile_idle_ms: u64,
    pub map_px: [f64; 2],
    pub zoom: u32,
    pub zoom_range: [u32; 2],
    pub halves: Vec<f64>,
    pub box_colour: [u8; 3],
    pub box_step: f64,
    pub build_lines: usize,
    pub tour_frames: u32,
    pub icons: BTreeMap<String, Vec<Vec<[f32; 2]>>>,
}

pub fn load() -> anyhow::Result<MenuDef> {
    map::defs::load("menu")
}
