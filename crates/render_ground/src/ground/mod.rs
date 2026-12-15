//! Everything on the ground the map holds, each drawn thing one file: the terrain (the map square,
//! with nothing on it but the ground the map states, and the land beyond), surfaces, kerbs,
//! markings, rails, bridge decks. Surfaces lying on the ground take its smooth normals.

mod beyond;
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
pub const MATERIALS: &[&str] = &["ground", "asphalt", "paving", "concrete", "wall/concrete", "sett", "gravel", "soil", "mulch", "litter", "grass", "water", "water/pool", "deck", "track", "curb", "marking", "rail", "sleeper", "ballast", "bridge", "foliage", "foliage/oval", "bark"];

/// everything on the ground the map holds, set on `ground` where the map has terrain
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    pieces_in(map, ground, false)
}

/// the same, with the grass in its dry colours when `dry` (a dry month of the map's season)
pub fn pieces_in(map: &Map, ground: Option<&Grid>, dry: bool) -> Result<Vec<Piece>> {
    let mut pal = palette::load()?;
    if dry {
        let d = std::mem::take(&mut pal.dry);
        pal.surface.extend(d);
    }
    let lay = layers::Layers::new(&pal)?;
    let mut b = Builder::new(ground.cloned());
    terrain::draw(&mut b, map, &pal)?;
    surface::draw(&mut b, map, &pal, &lay)?;
    bridge::draw(&mut b, map, &lay)?;
    kerb::draw(&mut b, map)?;
    let lift = marking::draw(&mut b, map, &pal, &lay)?;
    rail::draw(&mut b, map, &lay, lift)?;
    Ok(b.finish())
}
