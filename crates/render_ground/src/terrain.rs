//! The map square in the palette's background colour, draped on the ground, and the land beyond it
//! out to `outside_reach`, flat at the map's lowest ground a layer below (defs/render/terrain.toml).

use crate::palette::Palette;
use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    outside: Rgb,
    outside_reach: f64,
}

pub fn draw(b: &mut Builder, map: &Map, pal: &Palette) -> Result<()> {
    let d: Def = map::defs::load("render/terrain")?;
    let step = crate::layers::Layers::new(pal)?.step;
    let half = map.meta.half_size;
    b.stand(None);
    b.quad([-half, -half, 0.0], [half, -half, 0.0], [half, half, 0.0], [-half, half, 0.0], &Paint::new("ground", pal.background));
    let (o, oz) = (d.outside_reach, -step);
    // the land beyond stays flat, at the map's lowest ground
    b.stand(b.ground().map(|g| g.lowest()));
    b.quad([-o, -o, oz], [o, -o, oz], [o, o, oz], [-o, o, oz], &Paint::new("ground", d.outside));
    b.stand(None);
    Ok(())
}
