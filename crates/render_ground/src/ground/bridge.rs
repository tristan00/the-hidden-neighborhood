//! Bridges: the map gives a bridge's outline and kind but not its deck's height, so the deck is drawn
//! where the map puts it, on the ground over every layer, in the unstated colour with a kerb line
//! round it, showing the bridge is there and its height unknown (defs/render/bridges.toml).

use super::layers::Layers;
use anyhow::Result;
use map::schema::Map;
use render_kit::plane::polygons;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    unstated: Rgb,
    /// the outline drawn round a deck of unknown height: its width (m) and colour
    edge: f64,
    edge_colour: Rgb,
}

pub fn draw(b: &mut Builder, map: &Map, lay: &Layers) -> Result<()> {
    let d: Def = map::defs::load("render/bridges")?;
    let (deck, edge) = (Paint::new("bridge", d.unstated), Paint::new("bridge", d.edge_colour));
    let top = lay.top();
    for br in &map.bridges {
        for poly in polygons(&br.rings) {
            b.cap(&poly, &|_| top, &deck);
            for ring in &poly {
                for s in ring.windows(2) {
                    b.ribbon(s[0], s[1], d.edge, top + lay.step, &edge);
                }
            }
        }
    }
    Ok(())
}
