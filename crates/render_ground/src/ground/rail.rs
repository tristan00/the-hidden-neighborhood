//! Rails: two heads a gauge apart (inner faces). A track the map says runs in a street's surface
//! (a tram line) has its heads flush in it, a groove beside each; any other lies on its own bed:
//! a ballast shoulder, sleepers across it at their spacing, the rails on them
//! (defs/render/rails.toml).

use super::layers::Layers;
use anyhow::Result;
use map::schema::Map;
use render_kit::plane::dir;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    width: f64,
    colour: Rgb,
    /// a tram rail's groove beside its head
    groove: f64,
    groove_colour: Rgb,
    /// a track on its own bed: rail height over the sleepers, sleepers (length past the gauge,
    /// width, depth, spacing), ballast (shoulder past the sleepers, depth)
    rail_height: f64,
    sleeper: [f64; 4],
    sleeper_colour: Rgb,
    ballast: [f64; 2],
    ballast_colour: Rgb,
}

pub fn draw(b: &mut Builder, map: &Map, lay: &Layers, lift: f64) -> Result<()> {
    let d: Def = map::defs::load("render/rails")?;
    let rail = Paint::new("rail", d.colour);
    let groove = Paint::new("rail", d.groove_colour);
    let sleeper = Paint::new("sleeper", d.sleeper_colour);
    let ballast = Paint::new("ballast", d.ballast_colour);
    let street = lay.top() + 2.0 * lift;
    let [over, sw, sd, spacing] = d.sleeper;
    for r in &map.rails {
        let off = r.gauge / 2.0 + d.width / 2.0;
        let half = r.gauge / 2.0 + d.width + over;
        let mut along = 0.0;
        for s in r.line.windows(2) {
            let Some((u, len)) = dir(s[0], s[1]) else { continue };
            let n = [-u[1], u[0]];
            let at = |a: f64, o: f64| [s[0][0] + u[0] * a + n[0] * o, s[0][1] + u[1] * a + n[1] * o];
            // on a raised bridge deck the track stands on the deck, not the ground under it
            let deck = super::bridge::deck_under(map, b.ground(), at(len / 2.0, 0.0));
            b.stand(deck);
            if r.in_street {
                for k in [-1.0, 1.0] {
                    b.ribbon(at(0.0, off * k), at(len, off * k), d.width, street, &rail);
                    let g = off * k + (d.width + d.groove) / 2.0 * -k;
                    b.ribbon(at(0.0, g), at(len, g), d.groove, street, &groove);
                }
            } else {
                // the ballast bed with sloping shoulders, the sleepers on it, the rails on them
                let w = half + d.ballast[0];
                let bed = d.ballast[1];
                b.extrude(s[0], s[1], &[[-w - bed, 0.0], [w + bed, 0.0], [w, bed], [-w, bed]], &ballast);
                let mut a = (spacing - along % spacing) % spacing;
                while a < len {
                    b.bar(at(a, -half), at(a, half), sw, bed, bed + sd, &sleeper);
                    a += spacing;
                }
                for k in [-1.0, 1.0] {
                    b.bar(at(0.0, off * k), at(len, off * k), d.width, bed + sd, bed + sd + d.rail_height, &rail);
                }
            }
            b.stand(None);
            along += len;
        }
    }
    Ok(())
}
