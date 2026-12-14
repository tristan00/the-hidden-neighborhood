//! The ground as pieces: the map square and the land beyond it, ground surfaces in their layers,
//! curbs, markings, rails and bridges. Each drawn thing is one module with its values in
//! defs/render/<module>.toml; the colours both the plan and the 3D view use come from
//! defs/render/palette.toml.

mod bridges;
mod curbs;
mod layers;
mod markings;
mod palette;
mod rails;
mod surfaces;
mod terrain;

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece};

/// material keys (defs/render/materials.toml)
pub const MATERIALS: &[&str] = &["ground", "curb", "marking", "rail", "bridge"];

/// everything on the ground the map holds, set on `ground` where the map has terrain
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    let pal = palette::load()?;
    let lay = layers::Layers::new(&pal)?;
    let mut b = Builder::new(ground.cloned());
    terrain::draw(&mut b, map, &pal)?;
    surfaces::draw(&mut b, map, &pal, &lay);
    bridges::draw(&mut b, map, &lay)?;
    curbs::draw(&mut b, map)?;
    let lift = markings::draw(&mut b, map, &pal, &lay)?;
    rails::draw(&mut b, map, &lay, lift)?;
    Ok(b.finish())
}

#[cfg(test)]
mod tests;
