//! A palm's leaves: blades from the top of the trunk outward to the crown radius, arching over,
//! their tips hanging, seen from above and below (defs/render/palms.toml).

use anyhow::{ensure, Result};
use render_kit::{Builder, Paint, P3};
use serde::Deserialize;

/// the crown form drawn as a palm (defs/render/trees.toml [form.palm])
pub const FORM: &str = "palm";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    fronds: usize,
    width: f64,
    /// a leaf's midrib: [share of the crown radius out, height over its base in crown radii, width share]
    blade: Vec<[f64; 3]>,
}

impl Def {
    pub fn load() -> Result<Def> {
        let d: Def = map::defs::load("render/palms")?;
        ensure!(d.blade.len() >= 2, "defs/render/palms.toml: blade needs two points or more");
        Ok(d)
    }
}

pub fn draw(b: &mut Builder, top: P3, r: f64, p: &Def, paint: &Paint) {
    let w = r * p.width / 2.0;
    for i in 0..p.fronds {
        let a = std::f64::consts::TAU * i as f64 / p.fronds as f64;
        let (dx, dy) = (a.cos(), a.sin());
        let at = |[f, z, wd]: [f64; 3], side: f64| -> P3 { [top[0] + dx * r * f - dy * w * wd * side, top[1] + dy * r * f + dx * w * wd * side, top[2] + z * r] };
        let sections: Vec<(P3, P3)> = p.blade.iter().map(|q| (at(*q, -1.0), at(*q, 1.0))).collect();
        b.loft(&sections, true, paint);
    }
}
