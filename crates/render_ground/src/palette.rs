//! The colours the ground shares with the plan (defs/render/palette.toml).

use anyhow::Result;
use render_kit::Rgb;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Palette {
    pub background: Rgb,
    pub surface: BTreeMap<String, Rgb>,
    pub surface_order: Vec<String>,
    pub marking: BTreeMap<String, Rgb>,
    pub marking_default: Rgb,
}

pub fn load() -> Result<Palette> {
    map::defs::load("render/palette")
}
