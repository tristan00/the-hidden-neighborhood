mod barrier;
mod kit;
mod wire;

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Grid, Piece};

pub use kit::has_glb_prop;

pub fn prop_of(source: &str) -> Option<usize> {
    source.strip_prefix("prop:")?.parse().ok()
}

pub const MATERIALS: &[&str] = &["barrier", "prop", "sign", "lamp", "signal", "glass/clear", "water", "fabric", "foliage", "foliage/oval", "wall", "roof", "window", "wire", "floor"];

pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    let kit = kit::load()?;
    let mut b = Builder::new(ground.cloned());
    let banks = map::ground::Ground::new(map);
    barrier::draw(&mut b, map, banks.as_ref())?;
    kit::draw(&mut b, map, kit, banks.as_ref())?;
    wire::draw(&mut b, map, banks.as_ref())?;
    Ok(b.finish())
}
