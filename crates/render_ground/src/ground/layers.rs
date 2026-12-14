//! Ground surfaces lie in layers, one per kind in the palette's surface_order (a kind not listed
//! above them all); bridges, markings and rails over the top one (defs/render/layers.toml).

use super::palette::Palette;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    layer_step: f64,
}

pub struct Layers {
    order: Vec<String>,
    /// vertical step between two layers (m)
    pub step: f64,
}

impl Layers {
    pub fn new(pal: &Palette) -> Result<Layers> {
        let d: Def = map::defs::load("render/layers")?;
        Ok(Layers { order: pal.surface_order.clone(), step: d.layer_step })
    }
    /// the height of a surface kind's layer
    pub fn of(&self, kind: &str) -> f64 {
        (self.order.iter().position(|s| s == kind).unwrap_or(self.order.len()) + 1) as f64 * self.step
    }
    /// over every layer
    pub fn top(&self) -> f64 {
        (self.order.len() + 2) as f64 * self.step
    }
}
