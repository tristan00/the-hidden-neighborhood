//! Ground surfaces, each kind in its layer, its palette colour and its material (asphalt, paving,
//! grass, water, ...: defs/render/surfaces.toml, so the material table can give each its look), in
//! the unstated colour where neither table has the kind. A raised surface (a sidewalk behind a
//! kerb) shows its edge down to the ground. Every surface lies on the ground with its smooth normals
//! (water at the level the terrain gives over it); one the table sinks lies `sunk` under the ground
//! with a `rim` round it where the table gives one (a pool's coping). Asphalt near a street whose
//! source states its smoothness is drawn worn by it.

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
    wear: Wear,
}

/// road wear by the smoothness a street's source states (VIS-122, STR099): a surface of `kinds`
/// takes the nearest street within `reach` (m) and is drawn `share[smoothness]` of the way to `worn`
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wear {
    kinds: Vec<String>,
    reach: f64,
    worn: Rgb,
    share: BTreeMap<String, f64>,
}

/// the smoothness of the nearest street within reach of p that states one
fn smoothness(map: &Map, p: [f64; 2], reach: f64) -> Option<&str> {
    let seg = |a: [f64; 2], b: [f64; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
        ((a[0] + dx * t - p[0]).powi(2) + (a[1] + dy * t - p[1]).powi(2)).sqrt()
    };
    map.streets
        .iter()
        .filter_map(|st| Some((st.attrs.get("smoothness")?, st.line.windows(2).map(|w| seg(w[0], w[1])).fold(f64::INFINITY, f64::min))))
        .filter(|(_, d)| *d <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(s, _)| s.as_str())
}

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let c = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t.clamp(0.0, 1.0)).round() as u8;
    [c(a[0], b[0]), c(a[1], b[1]), c(a[2], b[2])]
}

pub fn draw(b: &mut Builder, map: &Map, pal: &Palette, lay: &Layers) -> Result<()> {
    let d: Def = map::defs::load("render/surfaces")?;
    let none = Kind { material: "ground".into(), ..Default::default() };
    for s in &map.surfaces {
        let k = d.kind.get(&s.kind).unwrap_or(&none);
        let mut colour = match (pal.surface.get(&s.kind), d.kind.contains_key(&s.kind)) {
            (Some(c), true) => *c,
            _ => d.unstated,
        };
        if d.wear.kinds.contains(&s.kind) {
            let ring = s.rings.first().map(|r| r.as_slice()).unwrap_or(&[]);
            if !ring.is_empty() {
                let n = ring.len() as f64;
                let c = ring.iter().fold([0.0, 0.0], |a, q| [a[0] + q[0] / n, a[1] + q[1] / n]);
                if let Some(share) = smoothness(map, c, d.wear.reach).and_then(|x| d.wear.share.get(x)) {
                    colour = mix(colour, d.wear.worn, *share);
                }
            }
        }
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
