//! Barriers drawn by the form the map states (defs/render/barriers.toml [form], form.rs): fences,
//! walls with coping and piers, railings with finials, hedges (drawn by render_plants as plants),
//! guard rails and road barriers; over a plinth where the map has one; in the colour of their
//! material. The line is cut at its gates: each gate a leaf in the opening, shut (no state is
//! observed), framed and filled as its host's form. A barrier stands on the ground along its line,
//! its foot `footing` below it so no gap shows on a slope. A form the map leaves unknown, or one
//! the table lacks, is drawn as the table's `unstated` form in the unstated colour: a plain slab
//! as thick as measured that shows the map holds a barrier of no known form. A retaining wall whose
//! high side the map states stands between its two ground levels (retaining.rs).

mod form;
mod retaining;

use anyhow::{ensure, Result};
use form::{parts, Form};
use map::schema::{Barrier, Map};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// posts stand at each run's end unless one stands within this share of the spacing of it
    pub end_post_share: f64,
    /// how far a barrier's foot reaches below the ground (m)
    pub footing: f64,
    /// a gate leaf's frame: stiles and rails this wide (m)
    pub gate_frame: f64,
    /// sides of a round post cap
    pub sides: usize,
    /// colour by material; `unstated` for a material no source states
    material: BTreeMap<String, Rgb>,
    /// the parts of each form (m); `unstated` for a form no source states or the table lacks
    form: BTreeMap<String, Form>,
}

impl Def {
    pub fn load() -> Result<Def> {
        let d: Def = map::defs::load("render/barriers")?;
        ensure!(d.material.contains_key(UNSTATED) && d.form.contains_key(UNSTATED), "defs/render/barriers.toml: [material] and [form] need an {UNSTATED} entry");
        Ok(d)
    }

    fn colour(&self, material: &str) -> Rgb {
        *self.material.get(material).unwrap_or(&self.material[UNSTATED])
    }

    /// whether the form is a plant's (drawn by render_plants)
    pub fn plant(&self, form: &str) -> bool {
        self.form.get(form).is_some_and(|f| f.plant)
    }
}

const UNSTATED: &str = "unstated";

pub fn draw(b: &mut Builder, map: &Map) -> Result<()> {
    let d = Def::load()?;
    b.stand(None);
    let ground = map::ground::Ground::new(map);
    for br in map.barriers.iter().filter(|br| !d.plant(&br.form)) {
        one(b, br, &d, ground.as_ref());
    }
    Ok(())
}

fn one(b: &mut Builder, br: &Barrier, d: &Def, ground: Option<&map::ground::Ground>) {
    let (f, paint) = match d.form.get(&br.form) {
        Some(f) => (f, Paint::new("barrier", d.colour(&br.material))),
        None => (&d.form[UNSTATED], Paint::new("barrier", d.colour(UNSTATED))),
    };
    if br.kind == map::ground::RETAINING && retaining::draw(b, br, f, ground, d, &paint) {
        return;
    }
    let (runs, gates) = split(br);
    let plinth = br.base.as_ref().filter(|x| x.height > 0.0 && x.height < br.height);
    let z0 = plinth.map_or(-d.footing, |x| x.height);
    for run in &runs {
        if let (Some(x), Some(pf)) = (plinth, d.form.get("plinth")) {
            parts(b, run, pf, -d.footing, x.height, None, d, &Paint::new("barrier", d.colour(&x.material)));
        }
        parts(b, run, f, z0, br.height, br.thickness, d, &paint);
    }
    for (a, e) in gates {
        leaf(b, a, e, f, br, d, &paint);
    }
}

/// a gate shut in its opening: a frame (two stiles, a top and a bottom rail) filled as the host's
/// form without its posts
fn leaf(b: &mut Builder, a: Pt, e: Pt, f: &Form, br: &Barrier, d: &Def, paint: &Paint) {
    let fw = d.gate_frame;
    let Some((u, len)) = render_kit::plane::dir(a, e) else { return };
    if len <= 2.0 * fw {
        return;
    }
    let (a1, e1) = ([a[0] + u[0] * fw / 2.0, a[1] + u[1] * fw / 2.0], [e[0] - u[0] * fw / 2.0, e[1] - u[1] * fw / 2.0]);
    let base = br.base.as_ref().map_or(0.0, |x| x.height.min(br.height));
    for p in [a1, e1] {
        b.boxy(p, u, fw, fw, base, br.height, paint);
    }
    for z in [base, br.height - fw] {
        b.bar(a1, e1, fw / 2.0, z, z + fw, paint);
    }
    let fill = Form { post: 0.0, spacing: 0.0, ..f.clone() };
    parts(b, &[a1, e1], &fill, base, br.height, br.thickness, d, paint);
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
