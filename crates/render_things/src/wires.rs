//! Wires: a thin bar along each wire at the height the map gives (defs/render/wires.toml).

use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    width: f64,
    colour: Rgb,
}

pub fn draw(b: &mut Builder, map: &Map) -> Result<()> {
    let d: Def = map::defs::load("render/wires")?;
    let paint = Paint::new("wire", d.colour);
    b.stand(None);
    for w in &map.wires {
        for s in w.line.windows(2) {
            b.bar(s[0], s[1], d.width, w.height - d.width / 2.0, w.height + d.width / 2.0, &paint);
        }
    }
    Ok(())
}
