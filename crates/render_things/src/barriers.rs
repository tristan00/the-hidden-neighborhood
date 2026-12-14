//! Barriers drawn by their form (defs/render/barriers.toml [form], barrier_parts.rs) over a plinth
//! where the map has one, coloured by material; gate spans in the palette's gate colour, as a bar
//! as thick as the barrier's kind. A form the map leaves unknown, or one the def does not list, is
//! a plain bar as thick as its kind.

use crate::barrier_parts::{parts, Form};
use anyhow::{ensure, Result};
use map::schema::{Barrier, Map};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// posts stand at each run's end unless one stands within this share of the spacing of it
    pub end_post_share: f64,
    /// thickness (m) by kind of a barrier whose form is not drawn (unknown); others get default
    thickness: BTreeMap<String, f64>,
    /// colour by material; default for an unknown material
    material: BTreeMap<String, Rgb>,
    /// the parts of each form (m); a form not listed is drawn as a bar of `thickness`
    form: BTreeMap<String, Form>,
}

#[derive(Deserialize)]
struct Palette {
    gate: Rgb,
}

impl Def {
    fn colour(&self, material: &str) -> Rgb {
        *self.material.get(material).unwrap_or(&self.material["default"])
    }
}

pub fn draw(b: &mut Builder, map: &Map) -> Result<()> {
    let d: Def = map::defs::load("render/barriers")?;
    ensure!(d.thickness.contains_key("default") && d.material.contains_key("default"), "defs/render/barriers.toml: [thickness] and [material] need a default entry");
    let pal: Palette = map::defs::load("render/palette")?;
    b.stand(None);
    for br in &map.barriers {
        one(b, br, &d, pal.gate);
    }
    Ok(())
}

fn one(b: &mut Builder, br: &Barrier, d: &Def, gate: Rgb) {
    let paint = Paint::new("barrier", d.colour(&br.material));
    let wid = *d.thickness.get(&br.kind).unwrap_or(&d.thickness["default"]);
    let (runs, gates) = split(br);
    for (a, e) in gates {
        b.bar(a, e, wid, 0.0, br.height, &Paint::new("gate", gate));
    }
    let plinth = br.base.as_ref().filter(|x| x.height > 0.0 && x.height < br.height);
    let z0 = plinth.map_or(0.0, |x| x.height);
    for run in &runs {
        if let (Some(x), Some(f)) = (plinth, d.form.get("plinth")) {
            parts(b, run, f, 0.0, x.height, None, d, &Paint::new("barrier", d.colour(&x.material)));
        }
        match d.form.get(&br.form) {
            Some(f) => parts(b, run, f, z0, br.height, br.thickness, d, &paint),
            None => {
                for s in run.windows(2) {
                    b.bar(s[0], s[1], wid, z0, br.height, &paint);
                }
            }
        }
    }
}

/// the line cut at its gates: the runs between them, and the gate spans
fn split(br: &Barrier) -> (Vec<Vec<Pt>>, Vec<(Pt, Pt)>) {
    let (mut runs, mut gates) = (vec![], vec![]);
    let mut cur: Vec<Pt> = vec![];
    let mut along = 0.0;
    for s in br.line.windows(2) {
        let (a, e) = (s[0], s[1]);
        let len = ((e[0] - a[0]).powi(2) + (e[1] - a[1]).powi(2)).sqrt();
        if len <= 0.0 {
            continue;
        }
        let mut cuts = vec![0.0, len];
        for g in &br.gates {
            for x in [g.from - along, g.to - along] {
                if x > 0.0 && x < len {
                    cuts.push(x);
                }
            }
        }
        cuts.sort_by(|x, y| x.total_cmp(y));
        let p = |u: f64| [a[0] + (e[0] - a[0]) * u / len, a[1] + (e[1] - a[1]) * u / len];
        for w in cuts.windows(2) {
            let mid = along + (w[0] + w[1]) / 2.0;
            if br.gates.iter().any(|g| mid >= g.from && mid <= g.to) {
                if cur.len() >= 2 {
                    runs.push(std::mem::take(&mut cur));
                }
                cur.clear();
                gates.push((p(w[0]), p(w[1])));
            } else {
                if cur.is_empty() {
                    cur.push(p(w[0]));
                }
                cur.push(p(w[1]));
            }
        }
        along += len;
    }
    if cur.len() >= 2 {
        runs.push(cur);
    }
    (runs, gates)
}
