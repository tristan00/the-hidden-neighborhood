//! Fallen leaves (VEG72): under each leaf-litter prop fill places at a deciduous tree, leaves lie
//! flat on the ground in a disc its crown wide, as many as the season has shed (the share of the
//! tree's leaves no longer on it), each a small card in one of the litter's colours, turned at
//! random. Values in defs/render/litter.toml.

use crate::tree::Season;
use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Paint};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// the prop kind fill places (defs/fill/place.toml leaf_litter)
    kind: String,
    material: String,
    /// leaves a m2 when all are down, a leaf's length and width (m), its lift off the ground (m)
    per_m2: f64,
    leaf: [f64; 2],
    lift: f64,
    /// the crown width used where the prop states none (m)
    crown: f64,
    colours: Vec<[u8; 3]>,
}

pub fn draw(b: &mut Builder, map: &Map, season: Season) -> Result<()> {
    let d: Def = map::defs::load("render/litter")?;
    let shed = (1.0 - season.leaf).clamp(0.0, 1.0);
    if shed <= 0.0 || d.colours.is_empty() {
        return Ok(());
    }
    for (i, p) in map.props.iter().enumerate().filter(|(_, p)| p.kind == d.kind) {
        let crown = p.attrs.get("crown").and_then(|c| c.parse::<f64>().ok()).filter(|c| *c > 0.0).unwrap_or(d.crown);
        let r = crown / 2.0;
        let n = (d.per_m2 * shed * std::f64::consts::PI * r * r).round() as usize;
        let mut rng = sim::replay::rng::Rng::new(i as u64);
        for _ in 0..n {
            // uniform over the disc
            let (a, s) = (rng.f() * std::f64::consts::TAU, r * rng.f().sqrt());
            let c = [p.p[0] + a.cos() * s, p.p[1] + a.sin() * s];
            let z = b.ground().map_or(0.0, |g| g.at(c)) + d.lift;
            let t = rng.f() * std::f64::consts::TAU;
            let (l, w) = ([t.cos() * d.leaf[0] / 2.0, t.sin() * d.leaf[0] / 2.0], [-t.sin() * d.leaf[1] / 2.0, t.cos() * d.leaf[1] / 2.0]);
            let colour = d.colours[(rng.f() * d.colours.len() as f64) as usize % d.colours.len()];
            let paint = Paint::new(&d.material, colour);
            b.quad([c[0] - l[0] - w[0], c[1] - l[1] - w[1], z], [c[0] + l[0] - w[0], c[1] + l[1] - w[1], z], [c[0] + l[0] + w[0], c[1] + l[1] + w[1], z], [c[0] - l[0] + w[0], c[1] - l[1] + w[1], z], &paint);
        }
    }
    Ok(())
}
