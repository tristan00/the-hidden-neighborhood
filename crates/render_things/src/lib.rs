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

pub fn kit() -> Result<&'static Kit> {
    kit::load()
}

pub fn prop_in_state(map: &Map, i: usize, kit: &Kit, ground: Option<&Grid>, open: bool, tipped: bool) -> Result<Vec<Piece>> {
    let mut b = Builder::new(ground.cloned());
    if let Some(p) = map.props.get(i) {
        kit::one(&mut b, p, kit, open, tipped)?;
    }
    Ok(b.finish())
}

#[allow(clippy::too_many_arguments)]
pub fn thing_in_state(row: &str, p: [f64; 2], facing: Option<[f64; 2]>, kit: &Kit, ground: Option<&Grid>, open: bool, tipped: bool) -> Result<Vec<Piece>> {
    let f = facing.unwrap_or([0.0, 1.0]);
    let prop = map::schema::Prop { kind: row.into(), p, yaw: f[0].atan2(f[1]), height: 0.0, text: String::new(), source: String::new(), inferred: false, attrs: Default::default(), filled_by: String::new() };
    let mut b = Builder::new(ground.cloned());
    kit::one(&mut b, &prop, kit, open, tipped)?;
    Ok(b.finish())
}

pub fn prop_of(source: &str) -> Option<usize> {
    source.strip_prefix("prop:")?.parse().ok()
}

pub const MATERIALS: &[&str] = &["barrier", "prop", "sign", "lamp", "signal", "glass/clear", "water", "fabric", "foliage", "foliage/oval", "wall", "roof", "window", "wire", "vehicle"];

pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    pieces_except(map, ground, &BTreeSet::new())
}

pub fn pieces_except(map: &Map, ground: Option<&Grid>, skip: &BTreeSet<usize>) -> Result<Vec<Piece>> {
    let kit = kit::load()?;
    let mut b = Builder::new(ground.cloned());
    barrier::draw(&mut b, map)?;
    let cars = vehicle::Def::load()?;
    kit::draw(&mut b, map, &kit, &cars.props, skip)?;
    vehicle::draw(&mut b, Some(map), &vehicle::from_props(map, &cars), &cars);
    wire::draw(&mut b, map)?;
    Ok(b.finish())
}

pub fn game_pieces(game: &GameLayer, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    let kit = kit::load()?;
    let mut b = Builder::new(ground.cloned());
    kit::dens(&mut b, game, &kit)?;
    Ok(b.finish())
}

pub fn plant_form(form: &str) -> Result<bool> {
    Ok(barrier::Def::load()?.plant(form))
}
