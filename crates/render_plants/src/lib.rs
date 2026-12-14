//! Plants as pieces: trees from one generator driven by a habit table (`tree`), shrubs and hedges
//! as plants (`shrub`). Values in defs/render/trees.toml and shrubs.toml; the shrub colour comes
//! from defs/render/palette.toml, shared with the plan.

mod shrub;
mod tree;

pub use tree::Season;

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece};

/// material keys (defs/render/materials.toml)
pub const MATERIALS: &[&str] = &["bark", "foliage", "foliage/oval", "foliage/lobed", "foliage/heart", "foliage/palmate", "foliage/wedge", "foliage/needle"];

/// every tree, shrub and hedge the map holds in full leaf, set on `ground` where the map has
/// terrain
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    pieces_in_season(map, ground, Season::SUMMER)
}

/// the same in a season (the render date's): deciduous trees carry its share of their leaves,
/// turned or in blossom by its shares
pub fn pieces_in_season(map: &Map, ground: Option<&Grid>, season: Season) -> Result<Vec<Piece>> {
    let barriers = map::defs::raw("render/barriers")?;
    let plant = |form: &str| barriers.get("form").and_then(|f| f.get(form)).and_then(|f| f.get("plant")).and_then(|p| p.as_bool()).unwrap_or(false);
    let mut b = Builder::new(ground.cloned());
    tree::draw(&mut b, map, season)?;
    shrub::draw(&mut b, map, &plant, season)?;
    Ok(b.finish())
}

#[cfg(test)]
mod tests;
