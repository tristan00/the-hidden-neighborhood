//! Rails: two heads a gauge apart (inner faces), two marking lifts over the top layer
//! (defs/render/rails.toml).

use crate::layers::Layers;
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

pub fn draw(b: &mut Builder, map: &Map, lay: &Layers, lift: f64) -> Result<()> {
    let d: Def = map::defs::load("render/rails")?;
    let paint = Paint::new("rail", d.colour);
    let z = lay.top() + 2.0 * lift;
    for r in &map.rails {
        let off = r.gauge / 2.0 + d.width / 2.0;
        for s in r.line.windows(2) {
            let Some((u, _)) = render_kit::plane::dir(s[0], s[1]) else { continue };
            let n = [-u[1], u[0]];
            for k in [-1.0, 1.0] {
                let o = [n[0] * off * k, n[1] * off * k];
                b.ribbon([s[0][0] + o[0], s[0][1] + o[1]], [s[1][0] + o[0], s[1][1] + o[1]], d.width, z, &paint);
            }
        }
    }
    Ok(())
}
