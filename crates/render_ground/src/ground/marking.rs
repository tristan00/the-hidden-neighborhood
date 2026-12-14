//! Markings: flat ribbons a lift over the top layer, in the palette's colour for theirs (its
//! `marking_default`, a neutral grey, where the map states a colour the palette lacks), dashed
//! where the map gives a dash (on, off) (defs/render/markings.toml).

use super::layers::Layers;
use super::palette::Palette;
use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Paint};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    lift: f64,
}

/// draws the markings; returns the lift (rails lie two lifts over the top layer)
pub fn draw(b: &mut Builder, map: &Map, pal: &Palette, lay: &Layers) -> Result<f64> {
    let d: Def = map::defs::load("render/markings")?;
    let z = lay.top() + d.lift;
    for mk in &map.markings {
        let paint = Paint::new("marking", *pal.marking.get(&mk.color).unwrap_or(&pal.marking_default));
        let [on, off] = mk.dash;
        let mut along = 0.0;
        for s in mk.line.windows(2) {
            let (a, e) = (s[0], s[1]);
            let len = ((e[0] - a[0]).powi(2) + (e[1] - a[1]).powi(2)).sqrt();
            if len <= 0.0 {
                continue;
            }
            // a marking the map holds on a raised bridge deck lies on the deck (none is made up
            // there: only the map's own markings are drawn)
            b.stand(super::bridge::deck_under(map, b.ground(), [(a[0] + e[0]) / 2.0, (a[1] + e[1]) / 2.0]));
            if on <= 0.0 || off <= 0.0 {
                b.ribbon(a, e, mk.width, z, &paint);
            } else {
                // each dash period's "on" span, where it overlaps this segment
                let period = on + off;
                let p = |u: f64| [a[0] + (e[0] - a[0]) * u / len, a[1] + (e[1] - a[1]) * u / len];
                let mut k = (along / period).floor();
                while k * period < along + len {
                    let (s0, s1) = ((k * period).max(along), (k * period + on).min(along + len));
                    if s1 > s0 {
                        b.ribbon(p(s0 - along), p(s1 - along), mk.width, z, &paint);
                    }
                    k += 1.0;
                }
            }
            along += len;
        }
    }
    b.stand(None);
    Ok(d.lift)
}
