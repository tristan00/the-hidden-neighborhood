//! Everything on the ground the map holds, each drawn thing one file: the terrain (the map square,
//! with nothing on it but the ground the map states, and the land beyond), surfaces, kerbs,
//! markings, rails, bridge decks. Surfaces lying on the ground take its smooth normals.

mod bridge;
mod kerb;
mod layers;
mod marking;
mod palette;
mod rail;
mod surface;
mod terrain;

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece};

/// material keys (defs/render/materials.toml)
pub const MATERIALS: &[&str] = &["ground", "asphalt", "paving", "concrete", "sett", "gravel", "soil", "grass", "water", "deck", "track", "curb", "marking", "rail", "sleeper", "ballast", "bridge"];

/// everything on the ground the map holds, set on `ground` where the map has terrain
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    let pal = palette::load()?;
    let lay = layers::Layers::new(&pal)?;
    let mut b = Builder::new(ground.cloned());
    terrain::draw(&mut b, map)?;
    surface::draw(&mut b, map, &pal, &lay)?;
    bridge::draw(&mut b, map, &lay)?;
    kerb::draw(&mut b, map)?;
    let lift = marking::draw(&mut b, map, &pal, &lay)?;
    rail::draw(&mut b, map, &lay, lift)?;
    Ok(b.finish())
}
