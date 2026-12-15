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
    pub end_post_share: f64,
    pub footing: f64,
    pub gate_frame: f64,
    pub sides: usize,
    material: BTreeMap<String, Rgb>,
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

fn split(br: &Barrier) -> (Vec<Vec<Pt>>, Vec<(Pt, Pt)>) {
    let gaps: Vec<(f64, f64)> = br.gates.iter().map(|g| (g.from, g.to)).collect();
    render_kit::plane::split_gaps(&br.line, &gaps)
}
