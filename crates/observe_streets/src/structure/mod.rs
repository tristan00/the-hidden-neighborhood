//! Structures that carry or cover a way: bridge decks (with their height over the ground and
//! parapets), tunnels and their portals, rail tracks at ground level, and the overhead contact
//! lines of electrified tracks. One concept, `defs/concepts/structure.toml`.

mod bridge;
mod catenary;
mod rail;
mod tunnel;

use anyhow::Result;
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    rail_half_width: f64,
    not_bridge: String,
    /// claim kinds: rail lines, mapped bridge outlines
    rail_kind: String,
    bridge_area: String,
    /// a way is on a mapped bridge outline when more than this share of it lies inside
    outline_share: f64,
    deck: Deck,
    parapet: Parapet,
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
    /// samples across the deck's middle half at each station
    across: usize,
    /// a running median this long (m) along the deck
    window: f64,
    /// the lidar covers this share of stations, else the layer gives the height
    min_share: f64,
    /// layer of a bridge stating none
    default_layer: f64,
    clearance: f64,
    depth: f64,
    grade: f64,
    /// heights are kept to this (m)
    round: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parapet {
    barrier_kind: String,
    /// a mapped barrier this close (m) to a deck's edge on this share of its stations stands there
    reach: f64,
    mapped_share: f64,
    road: String,
    road_height: f64,
    other: String,
    other_height: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("structure")?;
    bridge::run(w, &d);
    tunnel::run(w, &d);
    rail::run(w, &d.rail);
    catenary::run(w, &d.catenary);
    Ok(())
}
