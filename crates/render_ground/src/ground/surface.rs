//! Ground surfaces, each kind in its layer, its palette colour and its material (asphalt, paving,
//! grass, water, ...: defs/render/surfaces.toml, so the material table can give each its look), in
//! the unstated colour where neither table has the kind. A raised surface (a sidewalk behind a
//! kerb) shows its edge down to the ground. Every surface lies on the ground with its smooth normals
//! (water at the level the terrain gives over it); one the table sinks lies `sunk` under the ground
//! with a `rim` round it where the table gives one (a pool's coping).

use super::layers::Layers;
use super::palette::Palette;
use anyhow::Result;
use map::schema::Map;
use render_kit::plane::{grow, open_ring, polygons};
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Kind {
    material: String,
    sunk: f64,
    /// a rim this wide, this high over the ground, in this colour
    rim: [f64; 2],
    rim_colour: Rgb,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    unstated: Rgb,
    kind: BTreeMap<String, Kind>,
}

pub fn draw(b: &mut Builder, map: &Map, pal: &Palette, lay: &Layers) -> Result<()> {
    let d: Def = map::defs::load("render/surfaces")?;
    let none = Kind { material: "ground".into(), ..Default::default() };
    for s in &map.surfaces {
        let k = d.kind.get(&s.kind).unwrap_or(&none);
        let colour = match (pal.surface.get(&s.kind), d.kind.contains_key(&s.kind)) {
            (Some(c), true) => *c,
            _ => d.unstated,
        };
        let paint = Paint::new(&k.material, colour);
        let z = lay.of(&s.kind);
        for poly in polygons(&s.rings) {
            b.smooth(true);
            b.cap(&poly, &|_| z + s.lift - k.sunk, &paint);
            if k.rim[0] > 0.0 {
                let outer = grow(open_ring(poly[0]), k.rim[0]);
                let inner: Vec<_> = poly[0].iter().rev().copied().collect();
                b.cap(&[&outer, &inner], &|_| z + k.rim[1], &Paint::new("concrete", k.rim_colour));
            }
            b.smooth(false);
            if s.lift > 0.0 {
                for ring in &poly {
                    b.walls(open_ring(ring), 0.0, &|_| z + s.lift, &paint);
                }
            }
        }
    }
    Ok(())
}
