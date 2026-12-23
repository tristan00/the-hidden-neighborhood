mod bridge;
mod catenary;
mod rail;
mod tunnel;

use anyhow::Result;
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Def {
    rail_half_width: f64,
    not_bridge: String,
    rail_kind: String,
    bridge_area: String,
    outline_share: f64,
    deck: Deck,
    tunnel: tunnel::Def,
    catenary: catenary::Def,
    rail: rail::Def,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Deck {
    raster: String,
    band: String,
    step: f64,
    across: usize,
    window: f64,
    min_share: f64,
    default_layer: f64,
    round: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("structure")?;
    bridge::run(w, &d);
    tunnel::run(w, &d);
    rail::run(w, &d.rail);
    catenary::run(w, &d.catenary);
    Ok(())
}
