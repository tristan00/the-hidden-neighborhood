//! Things as pieces: barriers by their form (posts, rails, bars and pickets, chain-link, panels,
//! walls with coping, hedges, road barriers, gates), props and wires. Each drawn thing is one
//! module with its values in defs/render/<module>.toml; the gate colour comes from
//! defs/render/palette.toml, shared with the plan.

mod barrier_parts;
mod barriers;
mod props;
mod wires;

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece};

/// material keys (defs/render/materials.toml)
pub const MATERIALS: &[&str] = &["barrier", "gate", "prop", "wire"];

/// every barrier, prop and wire the map holds, set on `ground` where the map has terrain
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    let mut b = Builder::new(ground.cloned());
    barriers::draw(&mut b, map)?;
    props::draw(&mut b, map)?;
    wires::draw(&mut b, map)?;
    Ok(b.finish())
}

#[cfg(test)]
mod tests;
