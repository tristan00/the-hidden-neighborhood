//! The map square on the ground and the land beyond it: what the map's backdrop states
//! (beyond.rs), and past that, where the map holds no horizon, flat at the map's lowest ground a
//! layer below out to `outside_reach`. Both in the unstated colour: what no surface of the map covers is
//! ground nothing says anything about (defs/render/terrain.toml), so it shows as that, not as
//! grass. The square takes the ground's smooth normals.

use super::beyond;
use super::palette::Palette;
use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    unstated: Rgb,
    outside: Rgb,
    outside_reach: f64,
    /// how far under the map square the land beyond lies (m)
    outside_drop: f64,
    beyond: beyond::Def,
}

/// blends the neutral outside ground tone with the area-weighted natural land cover of the map so
/// the surrounding countryside matches the local biome (woodland/meadow vs arid sand/rock)
fn beyond_colour(map: &Map, pal: &Palette, fallback: Rgb) -> Rgb {
    const NATURAL: &[&str] = &["grass", "lawn", "vegetation", "long_grass", "scrub", "forest_floor", "wetland", "allotment", "bare", "sand", "rock", "clay", "gravel"];
    let (mut wr, mut wg, mut wb, mut wsum) = (0.0, 0.0, 0.0, 0.0);
    for s in &map.surfaces {
        if !NATURAL.contains(&s.kind.as_str()) {
            continue;
        }
        let Some(&c) = pal.surface.get(&s.kind) else { continue };
        let Some(ring) = s.rings.first() else { continue };
        if ring.len() < 3 {
            continue;
        }
        let area = render_kit::plane::signed_area(render_kit::plane::open_ring(ring)).abs();
        if area <= 0.0 {
            continue;
        }
        wr += c[0] as f64 * area;
        wg += c[1] as f64 * area;
        wb += c[2] as f64 * area;
        wsum += area;
    }
    if wsum <= 0.0 {
        return fallback;
    }
    let blend = 0.72;
    let mix = |mean: f64, fb: u8| (mean * blend + fb as f64 * (1.0 - blend)).clamp(0.0, 255.0).round() as u8;
    [mix(wr / wsum, fallback[0]), mix(wg / wsum, fallback[1]), mix(wb / wsum, fallback[2])]
}

pub fn draw(b: &mut Builder, map: &Map, pal: &Palette) -> Result<()> {
    let d: Def = map::defs::load("render/terrain")?;
    let half = map.meta.half_size;
    let outside = beyond_colour(map, pal, d.outside);
    b.stand(None);
    b.smooth(true);
    b.quad([-half, -half, 0.0], [half, -half, 0.0], [half, half, 0.0], [-half, half, 0.0], &Paint::new("ground", d.unstated));
    b.smooth(false);
    b.stand(Some(0.0));
    let back = map.backdrop.as_ref();
    let covered = back.and_then(|k| beyond::draw(b, k, pal, &d.beyond, outside, half, d.outside_drop)).unwrap_or(half);
    if back.is_some_and(|k| k.horizon.is_some()) {
        b.stand(None);
        return Ok(());
    }
    let o = d.outside_reach.max(covered);
    b.stand(b.ground().map(|g| g.lowest()));
    let ring = [[-o, -o], [o, -o], [o, o], [-o, o]];
    let inner = [[-covered, -covered], [covered, -covered], [covered, covered], [-covered, covered]];
    let paint = Paint::new("ground", outside);
    for k in 0..4 {
        let (a, c) = (ring[k], ring[(k + 1) % 4]);
        let (e, f) = (inner[(k + 1) % 4], inner[k]);
        b.quad([a[0], a[1], -d.outside_drop], [c[0], c[1], -d.outside_drop], [e[0], e[1], -d.outside_drop], [f[0], f[1], -d.outside_drop], &paint);
    }
    b.stand(None);
    Ok(())
}
