//! Plants as pieces: trees by crown form (palms with their rosette of leaves) and shrubs. Each
//! drawn thing is one module with its values in defs/render/<module>.toml; crown and shrub colours
//! come from defs/render/palette.toml, shared with the plan.

mod palms;
mod shrubs;
mod trees;

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece, Rgb};
use serde::Deserialize;

/// material keys (defs/render/materials.toml)
pub const MATERIALS: &[&str] = &["bark", "foliage"];

/// the colours plants share with the plan (defs/render/palette.toml)
#[derive(Deserialize)]
struct Palette {
    shrub: Rgb,
    tree: Rgb,
}

/// every tree and shrub the map holds, set on `ground` where the map has terrain
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    let pal: Palette = map::defs::load("render/palette")?;
    let mut b = Builder::new(ground.cloned());
    trees::draw(&mut b, map, pal.tree)?;
    shrubs::draw(&mut b, map, pal.shrub);
    Ok(b.finish())
}

#[cfg(test)]
mod tests;
