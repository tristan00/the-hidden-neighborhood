//! The map square on the ground and the land beyond it out to `outside_reach`, flat at the map's
//! lowest ground a layer below. Both in the unstated colour: what no surface of the map covers is
//! ground nothing says anything about (defs/render/terrain.toml), so it shows as that, not as
//! grass. The square takes the ground's smooth normals.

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
}

pub fn draw(b: &mut Builder, map: &Map) -> Result<()> {
    let d: Def = map::defs::load("render/terrain")?;
    let half = map.meta.half_size;
    b.stand(None);
    b.smooth(true);
    b.quad([-half, -half, 0.0], [half, -half, 0.0], [half, half, 0.0], [-half, half, 0.0], &Paint::new("ground", d.unstated));
    b.smooth(false);
    let o = d.outside_reach;
    b.stand(b.ground().map(|g| g.lowest()));
    let ring = [[-o, -o], [o, -o], [o, o], [-o, o]];
    let inner = [[-half, -half], [half, -half], [half, half], [-half, half]];
    let paint = Paint::new("ground", d.outside);
    for k in 0..4 {
        let (a, c) = (ring[k], ring[(k + 1) % 4]);
        let (e, f) = (inner[(k + 1) % 4], inner[k]);
        b.quad([a[0], a[1], -d.outside_drop], [c[0], c[1], -d.outside_drop], [e[0], e[1], -d.outside_drop], [f[0], f[1], -d.outside_drop], &paint);
    }
    b.stand(None);
    Ok(())
}
