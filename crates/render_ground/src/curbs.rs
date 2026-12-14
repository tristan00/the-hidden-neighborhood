//! Curbs: a bar along each curb line as high as the map says; a lowered curb keeps its own upstand
//! where the map gives one, else `lowered_height`; a raised curb with no height of its own stands as
//! high as the map's curb height (defs/render/curbs.toml).

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    width: f64,
    lowered_height: f64,
    colour: Rgb,
}

pub fn draw(b: &mut Builder, map: &Map) -> Result<()> {
    let d: Def = map::defs::load("render/curbs")?;
    let paint = Paint::new("curb", d.colour);
    for c in &map.curbs {
        let h = if c.height > 0.0 {
            c.height
        } else if c.lowered {
            d.lowered_height
        } else {
            map.meta.curb_height
        };
        for s in c.line.windows(2) {
            b.bar(s[0], s[1], d.width, 0.0, h, &paint);
        }
    }
    Ok(())
}
