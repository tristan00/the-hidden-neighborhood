use anyhow::Result;
use render_kit::Rgb;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Palette {
    pub surface: BTreeMap<String, Rgb>,
    pub surface_order: Vec<String>,
    pub marking: BTreeMap<String, Rgb>,
    pub marking_default: Rgb,
    pub building_default: Rgb,
    pub tree: Rgb,
    #[serde(default)]
    pub dry: BTreeMap<String, Rgb>,
}

pub fn load() -> Result<Palette> {
    map::defs::load("render/palette")
}
