pub mod litter;

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece};

#[derive(Clone, Copy, Debug)]
pub struct Season {
    pub leaf: f64,
    pub turn: f64,
    pub bloom: f64,
}

impl Season {
    pub const SUMMER: Season = Season { leaf: 1.0, turn: 0.0, bloom: 0.0 };
}

pub fn litter_pieces(map: &Map, ground: Option<&Grid>, season: Season) -> Result<Vec<Piece>> {
    let mut b = Builder::new(ground.cloned());
    litter::draw(&mut b, map, season)?;
    Ok(b.finish())
}
