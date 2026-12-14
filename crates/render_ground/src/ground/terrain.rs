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

pub fn draw(b: &mut Builder, map: &Map, pal: &Palette) -> Result<()> {
    let d: Def = map::defs::load("render/terrain")?;
    let half = map.meta.half_size;
    b.stand(None);
    b.smooth(true);
    b.quad([-half, -half, 0.0], [half, -half, 0.0], [half, half, 0.0], [-half, half, 0.0], &Paint::new("ground", d.unstated));
    b.smooth(false);
    b.stand(Some(0.0));
    let back = map.backdrop.as_ref();
    let covered = back.and_then(|k| beyond::draw(b, k, pal, &d.beyond, d.outside, half, d.outside_drop)).unwrap_or(half);
    if back.is_some_and(|k| k.horizon.is_some()) {
        b.stand(None);
        return Ok(());
    }
    let o = d.outside_reach.max(covered);
    b.stand(b.ground().map(|g| g.lowest()));
    let ring = [[-o, -o], [o, -o], [o, o], [-o, o]];
    let inner = [[-covered, -covered], [covered, -covered], [covered, covered], [-covered, covered]];
    let paint = Paint::new("ground", d.outside);
    for k in 0..4 {
        let (a, c) = (ring[k], ring[(k + 1) % 4]);
        let (e, f) = (inner[(k + 1) % 4], inner[k]);
        b.quad([a[0], a[1], -d.outside_drop], [c[0], c[1], -d.outside_drop], [e[0], e[1], -d.outside_drop], [f[0], f[1], -d.outside_drop], &paint);
    }
    b.stand(None);
    Ok(())
}
