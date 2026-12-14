//! Bridges: the map gives an outline only (no deck height), drawn as a deck over the ground layers
//! (defs/render/bridges.toml).

use crate::layers::Layers;
use anyhow::Result;
use map::schema::Map;
use render_kit::plane::polygons;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    colour: Rgb,
}

pub fn draw(b: &mut Builder, map: &Map, lay: &Layers) -> Result<()> {
    let d: Def = map::defs::load("render/bridges")?;
    let paint = Paint::new("bridge", d.colour);
    let top = lay.top();
    for br in &map.bridges {
        for poly in polygons(&br.rings) {
            b.cap(&poly, &|_| top, &paint);
        }
    }
    Ok(())
}
