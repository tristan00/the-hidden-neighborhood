use bevy::prelude::Resource;
use serde::Deserialize;

#[derive(Deserialize, Resource, Clone)]
#[serde(deny_unknown_fields)]
pub struct MenuDef {
    pub title: String,
    pub window: [u32; 2],
    pub font_size: f64,
    pub text: [u8; 3],
    pub panel: [u8; 4],
    pub panel_border: [u8; 3],
    pub button: [u8; 3],
    pub button_hover: [u8; 3],
    pub button_primary: [u8; 3],
    pub button_primary_hover: [u8; 3],
    pub border_focus: [u8; 3],
    pub border_px: f64,
    pub icon_px: f64,
    pub builds: String,
    pub tile_url: String,
    pub tile_px: f64,
    pub tile_threads: usize,
    pub tile_max_age_days: f64,
    pub tile_cache: String,
    pub tile_idle_ms: u64,
    pub zoom: u32,
    pub zoom_range: [u32; 2],
    pub halves: Vec<f64>,
    pub box_colour: [u8; 3],
    pub box_step: f64,
    pub tour_frames: u32,
}

impl MenuDef {
    pub fn default_half(&self) -> f64 {
        self.halves.get(self.halves.len() / 2).copied().unwrap_or(250.0)
    }
}

pub fn load() -> anyhow::Result<MenuDef> {
    map::defs::load("menu")
}
