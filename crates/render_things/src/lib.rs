//! Things as pieces: every prop, every interior's furniture, piece of street and yard furniture, playground and yard object
//! from the part table (`kit`), barriers by their form (`barrier`), wires hanging between their
//! points (`wire`), and vehicles as parametric bodies (`vehicle`: the map's observed cars, and
//! any the game layer holds). Values in defs/render/parts.toml, barriers.toml, wires.toml, vehicles.toml.

mod barrier;
mod kit;
pub mod vehicle;
mod wire;

use anyhow::Result;
use map::game::GameLayer;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece};

/// material keys (defs/render/materials.toml)
pub const MATERIALS: &[&str] = &["barrier", "prop", "sign", "glass", "water", "fabric", "foliage", "wall", "roof", "window", "wire", "vehicle"];

/// every barrier, prop and wire the map holds, set on `ground` where the map has terrain
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    let kit = kit::load()?;
    let mut b = Builder::new(ground.cloned());
    barrier::draw(&mut b, map)?;
    let cars = vehicle::Def::load()?;
    kit::draw(&mut b, map, &kit, &cars.props)?;
    kit::furniture(&mut b, map, &kit)?;
    vehicle::draw(&mut b, &vehicle::from_props(map, &cars), &cars);
    wire::draw(&mut b, map)?;
    Ok(b.finish())
}

/// what the game layer holds that is drawn from outside: its dens' marks
pub fn game_pieces(game: &GameLayer, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    let kit = kit::load()?;
    let mut b = Builder::new(ground.cloned());
    kit::dens(&mut b, game, &kit)?;
    Ok(b.finish())
}

/// vehicles (the map's or the game layer's), set on `ground`
pub fn vehicle_pieces(list: &[vehicle::Vehicle], ground: Option<&Grid>) -> Result<Vec<Piece>> {
    let d = vehicle::Def::load()?;
    let mut b = Builder::new(ground.cloned());
    vehicle::draw(&mut b, list, &d);
    Ok(b.finish())
}

/// whether a barrier form is a plant's (drawn by render_plants, not here)
pub fn plant_form(form: &str) -> Result<bool> {
    Ok(barrier::Def::load()?.plant(form))
}

#[cfg(test)]
mod tests;
