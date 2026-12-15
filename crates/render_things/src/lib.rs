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
use std::collections::BTreeSet;

pub use render_kit::parts::Kit;

/// the part table and its font
pub fn kit() -> Result<Kit> {
    kit::load()
}

/// map prop `i` in the state the game gives it (its lid open, knocked over), set on `ground`
pub fn prop_in_state(map: &Map, i: usize, kit: &Kit, ground: Option<&Grid>, open: bool, tipped: bool) -> Result<Vec<Piece>> {
    let mut b = Builder::new(ground.cloned());
    if let Some(p) = map.props.get(i) {
        kit::one(&mut b, p, kit, open, tipped)?;
    }
    Ok(b.finish())
}

/// a thing the game made (none of the map's props) drawn by part row `row` at its place and
/// facing (unit vector; none: north), in its state
#[allow(clippy::too_many_arguments)]
pub fn thing_in_state(row: &str, p: [f64; 2], facing: Option<[f64; 2]>, kit: &Kit, ground: Option<&Grid>, open: bool, tipped: bool) -> Result<Vec<Piece>> {
    let f = facing.unwrap_or([0.0, 1.0]);
    let prop = map::schema::Prop { kind: row.into(), p, yaw: f[0].atan2(f[1]), height: 0.0, text: String::new(), source: String::new(), inferred: false, attrs: Default::default(), filled_by: String::new() };
    let mut b = Builder::new(ground.cloned());
    kit::one(&mut b, &prop, kit, open, tipped)?;
    Ok(b.finish())
}

/// the prop index a game thing stands for ("prop:12"), when it is one
pub fn prop_of(source: &str) -> Option<usize> {
    source.strip_prefix("prop:")?.parse().ok()
}

/// material keys (defs/render/materials.toml)
pub const MATERIALS: &[&str] = &["barrier", "prop", "sign", "lamp", "signal", "glass/clear", "water", "fabric", "foliage", "foliage/oval", "wall", "roof", "window", "wire", "vehicle"];

/// every barrier, prop and wire the map holds, set on `ground` where the map has terrain
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    pieces_except(map, ground, &BTreeSet::new())
}

/// as `pieces`, leaving out the props `skip` names (by index: the game's things the play layer
/// draws in their state)
pub fn pieces_except(map: &Map, ground: Option<&Grid>, skip: &BTreeSet<usize>) -> Result<Vec<Piece>> {
    let kit = kit::load()?;
    let mut b = Builder::new(ground.cloned());
    barrier::draw(&mut b, map)?;
    let cars = vehicle::Def::load()?;
    kit::draw(&mut b, map, &kit, &cars.props, skip)?;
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
