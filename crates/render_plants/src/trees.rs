//! Trees: a trunk to the crown's middle, the crown a solid of revolution with its form's outline
//! (defs/render/trees.toml [form]); a palm: a trunk to its top and a rosette of leaves (palms.rs).
//! Each stands on the ground at its trunk.

use anyhow::{ensure, Result};
use map::schema::Map;
use render_kit::{scale, Builder, Paint, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    trunk: Rgb,
    trunk_ratio: f64,
    trunk_min: f64,
    trunk_sides: usize,
    crown_segments: usize,
    needle_dim: f64,
    /// leaf type (or default) -> form drawn for a crown with no form
    unknown_form: BTreeMap<String, String>,
    form: BTreeMap<String, Form>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Form {
    /// [height up the crown 0..1, radius share 0..1]
    outline: Vec<[f64; 2]>,
}

fn load() -> Result<Def> {
    let d: Def = map::defs::load("render/trees")?;
    ensure!(d.unknown_form.contains_key("default"), "defs/render/trees.toml: unknown_form needs a default entry");
    for f in d.unknown_form.values() {
        ensure!(d.form.contains_key(f), "defs/render/trees.toml: unknown_form names {f}, which has no [form.{f}]");
    }
    for (name, f) in &d.form {
        ensure!(name == crate::palms::FORM || (f.outline.len() >= 2 && f.outline.windows(2).all(|w| w[1][0] > w[0][0])), "defs/render/trees.toml: [form.{name}] outline needs points of rising t");
    }
    Ok(d)
}

pub fn draw(b: &mut Builder, map: &Map, crown: Rgb) -> Result<()> {
    let d = load()?;
    let palms = crate::palms::Def::load()?;
    let bark = Paint::new("bark", d.trunk);
    for tr in &map.trees {
        b.stand(b.ground().map(|g| g.at(tr.p)));
        let r = if tr.trunk > 0.0 { tr.trunk / 2.0 } else { (tr.crown * d.trunk_ratio).max(d.trunk_min) };
        let form = if tr.form.is_empty() || !d.form.contains_key(&tr.form) { d.unknown_form.get(&tr.leaf).unwrap_or(&d.unknown_form["default"]).as_str() } else { tr.form.as_str() };
        let leaves = Paint::new("foliage", if tr.leaf == "needleleaved" { scale(crown, d.needle_dim) } else { crown });
        if form == crate::palms::FORM {
            b.cylinder(tr.p, r, 0.0, tr.height, d.trunk_sides, &bark);
            crate::palms::draw(b, [tr.p[0], tr.p[1], tr.height], tr.crown / 2.0, &palms, &leaves);
            continue;
        }
        let mid = (tr.crown_base + tr.height) / 2.0;
        b.cylinder(tr.p, r, 0.0, mid, d.trunk_sides, &bark);
        if tr.height <= tr.crown_base {
            continue;
        }
        b.revolve(tr.p, tr.crown / 2.0, tr.crown_base, tr.height, &d.form[form].outline, d.crown_segments, &leaves);
    }
    b.stand(None);
    Ok(())
}
