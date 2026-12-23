use super::palette::Palette;
use anyhow::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    layer_step: f64,
    aliases: BTreeMap<String, String>,
}

pub struct Layers {
    order: Vec<String>,
    aliases: BTreeMap<String, String>,
    pub step: f64,
}

impl Layers {
    pub fn new(pal: &Palette) -> Result<Layers> {
        let d: Def = map::defs::load("render/layers")?;
        let order: Vec<_> = pal.surface_order.iter().filter(|k| !d.aliases.contains_key(*k)).cloned().collect();
        for (alias, base) in &d.aliases {
            anyhow::ensure!(order.contains(base), "unknown surface layer {base} for {alias}");
        }
        Ok(Layers { order, aliases: d.aliases, step: d.layer_step })
    }
    pub fn of(&self, kind: &str) -> f64 {
        let kind = self.aliases.get(kind).map_or(kind, String::as_str);
        (self.order.iter().position(|s| s == kind).unwrap_or(self.order.len()) + 1) as f64 * self.step
    }
    pub fn top(&self) -> f64 {
        (self.order.len() + 2) as f64 * self.step
    }
}
