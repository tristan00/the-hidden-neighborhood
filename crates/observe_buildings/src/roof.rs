use map::claims::matches;
use map::gx;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassRoof {
    shape: String,
    material: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    class: BTreeMap<String, ClassRoof>,
    default: ClassRoof,
    pub sloped: String,
    pub pitch: f64,
    pub level_height: f64,
    pub min_storey_eave: f64,
    pub min_rise: f64,
    max_pitched_width: f64,
    pub width_step: f64,
    pub width_cells: usize,
    not_learnt: String,
    flat: String,
    pub slope_materials: String,
    generic: String,
    pub compass: Vec<String>,
    across: String,
    pub aerial: crate::ridge_aerial::Def,
    learn_min: usize,
    learn_share: f64,
}

pub fn learnt_shapes(bld: &[observe::world::Bld], d: &Def) -> (BTreeMap<String, String>, BTreeMap<String, usize>) {
    let mut seen: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for b in bld.iter().filter(|b| !b.b.inferred.iter().any(|i| i == "roof_shape")) {
        if let Some(s) = b.claim.s("roof_shape").filter(|s| !matches(Some(s), &d.not_learnt)) {
            *seen.entry(b.b.class.clone()).or_default().entry(s.to_lowercase()).or_default() += 1;
        }
    }
    let learnt = seen
        .iter()
        .filter_map(|(class, by)| {
            let n: usize = by.values().sum();
            let (shape, c) = by.iter().max_by_key(|(_, c)| **c)?;
            (n >= d.learn_min && *c as f64 >= d.learn_share * n as f64).then(|| (class.clone(), shape.clone()))
        })
        .collect();
    (learnt, seen.into_iter().map(|(c, by)| (c, by.values().sum())).collect())
}

pub fn guess_shape(d: &Def, learnt: &BTreeMap<String, String>, class: &str, half_short: f64) -> String {
    let k = d.class.get(class).unwrap_or(&d.default);
    if 2.0 * half_short > d.max_pitched_width { d.flat.clone() } else { learnt.get(class).unwrap_or(&k.shape).clone() }
}

pub fn guess_height(d: &Def, half_short: f64) -> f64 {
    half_short * d.pitch.to_radians().tan()
}

pub fn bearing(v: &serde_json::Value, compass: &[String]) -> Option<f64> {
    if let Some(x) = v.as_f64() {
        return Some(x);
    }
    let s = v.as_str()?.trim();
    if let Ok(x) = s.parse::<f64>() {
        return Some(x);
    }
    let i = compass.iter().position(|c| c.eq_ignore_ascii_case(s))?;
    Some(i as f64 / compass.len() as f64 * std::f64::consts::TAU.to_degrees())
}

pub fn material_for(d: &Def, class: &str, shape: &str) -> String {
    let m = d.class.get(class).unwrap_or(&d.default).material.as_str();
    inherit_material(d, class, shape, m).unwrap_or_else(|| m.to_string())
}

pub fn inherit_material(d: &Def, _class: &str, shape: &str, inherited: &str) -> Option<String> {
    (!matches(Some(shape), &d.sloped) && matches(Some(inherited), &d.slope_materials)).then(|| d.default.material.clone())
}

pub fn place_pitch(w: &mut World, d: &mut Def) {
    let mut angles: Vec<f64> = w.bld.iter().filter_map(|b| b.claim.f("roof_angle")).filter(|a| *a > 0.0).collect();
    if angles.len() >= d.learn_min {
        d.pitch = crate::roof_lidar::sample::quantile(&mut angles, 0.5);
        w.ledger.param("roof.pitch.place", serde_json::json!(d.pitch), true, angles.len());
    }
}

pub fn run(w: &mut World) -> Result<()> {
    let mut d: Def = w.def("roof")?;
    let (mut stated, mut guessed, mut refined, mut across, mut words) = (0, 0, 0, 0, 0);
    let (learnt, seen) = learnt_shapes(&w.bld, &d);
    for (class, shape) in &learnt {
        w.ledger.param(&format!("roof.class.{class}.shape"), serde_json::json!(shape), true, seen[class]);
    }
    place_pitch(w, &mut d);
    let mut by: BTreeMap<String, usize> = BTreeMap::new();
    for s in w.bld.iter().filter_map(|b| b.claim.s("roof_shape")).map(|s| s.to_lowercase()).filter(|s| matches(Some(s), &d.sloped)) {
        *by.entry(s).or_default() += 1;
    }
    let sloped_mode = by.iter().max_by_key(|(_, n)| **n).map(|(s, _)| s.clone());
    let ridges = crate::ridge_aerial::Rule::learn(w, &d);
    for b in w.bld.iter_mut() {
        let c = &b.claim;
        let k = d.class.get(&b.b.class).unwrap_or(&d.default);
        let (_, axis, _, half_short) = gx::obb(&b.poly).unwrap_or((gx::P { x: 0.0, y: 0.0 }, gx::P { x: 1.0, y: 0.0 }, 0.0, 0.0));
        let wing = std::cell::OnceCell::new();
        let half_wing = || *wing.get_or_init(|| wing_half_width(&b.poly, half_short, d.width_step, d.width_cells));
        let shape = match c.s("roof_shape").map(|s| s.to_lowercase()) {
            Some(s) if matches(Some(&s), &d.generic) => {
                refined += 1;
                b.b.inferred.push("roof: stated only as sloped".into());
                let g = guess_shape(&d, &learnt, &b.b.class, half_wing());
                if matches(Some(&g), &d.sloped) { g } else { sloped_mode.clone().unwrap_or_else(|| k.shape.clone()) }
            }
            Some(s) => {
                stated += 1;
                s
            }
            None => {
                guessed += 1;
                b.b.inferred.push("roof".into());
                guess_shape(&d, &learnt, &b.b.class, half_wing())
            }
        };
        b.b.roof_material = match c.s("roof_material") {
            Some(m) => {
                let m = m.to_lowercase();
                match inherit_material(&d, &b.b.class, &shape, &m) {
                    Some(rep) => {
                        b.b.inferred.push("roof_material".into());
                        rep
                    }
                    None => m,
                }
            }
            None => {
                b.b.inferred.push("roof_material".into());
                material_for(&d, &b.b.class, &shape)
            }
        };
        let stated_dir = c.attrs.get("roof_direction").and_then(|v| bearing(v, &d.compass));
        words += (stated_dir.is_some() && c.f("roof_direction").is_none()) as usize;
        b.b.roof_dir = match stated_dir {
            Some(deg) => {
                let a = deg.to_radians();
                [a.sin(), a.cos()]
            }
            None if c.s("roof_orientation").is_some_and(|o| o.eq_ignore_ascii_case(&d.across)) => {
                across += 1;
                [-axis.y, axis.x]
            }
            None => {
                let u = ridges.as_ref().and_then(|r| r.axis(&b.poly)).unwrap_or(axis);
                if matches(Some(&shape), &d.sloped) {
                    b.b.inferred.push("roof_dir".into());
                }
                [u.x, u.y]
            }
        };
        let (roof_h, roof_h_inferred) = if !matches(Some(&shape), &d.sloped) {
            (0.0, false)
        } else if let Some(h) = c.f("roof_height").filter(|h| *h > 0.0) {
            (h, false)
        } else if let Some(l) = c.f("roof_levels").filter(|l| *l > 0.0) {
            (l * d.level_height, false)
        } else if let Some(a) = c.f("roof_angle").filter(|a| *a > 0.0 && *a < std::f64::consts::FRAC_PI_2.to_degrees()) {
            (half_wing() * a.to_radians().tan(), false)
        } else {
            b.b.inferred.push("roof_height".into());
            (guess_height(&d, half_wing()), true)
        };
        if c.f("height").is_some() {
            b.b.ridge = b.b.eave;
            let mut eave = (b.b.ridge - roof_h).max(b.b.base);
            if matches(Some(&shape), &d.sloped) {
                let ceiling = (b.b.ridge - d.min_rise).max(b.b.base);
                if roof_h_inferred {
                    let storeys = if b.b.inferred.iter().any(|x| x == "levels") { 1.0 } else { b.b.levels.max(1.0) };
                    let floor = b.b.base + d.min_storey_eave * storeys;
                    if eave < floor.min(ceiling) {
                        eave = floor.min(ceiling);
                    }
                }
                eave = eave.min(ceiling);
            }
            b.b.eave = eave;
        } else {
            b.b.ridge = b.b.eave + roof_h;
        }
        b.b.roof = shape;
    }
    w.ledger.observe("roof shapes stated by a source or measured", stated);
    w.ledger.infer("roof shapes stated only as sloped, given the place's sloped shape", refined);
    w.ledger.infer("roof shapes", guessed);
    w.ledger.observe("ridges across the footprint (roof:orientation=across)", across);
    w.ledger.observe("roof directions stated as compass words", words);
    Ok(())
}

pub fn wing_half_width(poly: &geo::MultiPolygon, half_short: f64, step: f64, max_cells: usize) -> f64 {
    let Some(r) = geo::BoundingRect::bounding_rect(poly) else { return half_short };
    let (wd, ht) = (r.width(), r.height());
    let s = step.min(half_short / 2.0).max((wd * ht / max_cells as f64).sqrt());
    if s <= 0.0 {
        return half_short;
    }
    let (nx, ny) = ((wd / s).ceil() as usize + 1, (ht / s).ceil() as usize + 1);
    let segs: Vec<(gx::P, gx::P)> = poly
        .0
        .iter()
        .flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors()))
        .flat_map(|l| l.0.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>())
        .collect();
    let mut dist = vec![0f64; nx * ny];
    for j in 0..ny {
        for i in 0..nx {
            let p = gx::P { x: r.min().x + i as f64 * s, y: r.min().y + j as f64 * s };
            if geo::Contains::contains(poly, &geo::Point(p)) {
                dist[j * nx + i] = segs.iter().map(|(a, b)| gx::seg_dist(p, *a, *b)).fold(f64::INFINITY, f64::min);
            }
        }
    }
    let mut ridge: Vec<f64> = vec![];
    for j in 0..ny {
        for i in 0..nx {
            let v = dist[j * nx + i];
            if v <= 0.0 {
                continue;
            }
            let top = (-1i64..=1).flat_map(|dj| (-1i64..=1).map(move |di| (di, dj))).all(|(di, dj)| {
                let (a, b) = (i as i64 + di, j as i64 + dj);
                a < 0 || b < 0 || a as usize >= nx || b as usize >= ny || dist[b as usize * nx + a as usize] <= v
            });
            if top {
                ridge.push(v);
            }
        }
    }
    if ridge.is_empty() {
        return half_short;
    }
    ridge.sort_by(|a, b| a.total_cmp(b));
    ridge[ridge.len() / 2]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def() -> Def {
        serde_json::from_value(serde_json::json!({
            "sloped": "gabled|hipped|skillion",
            "not_learnt": "skillion",
            "pitch": 30.0,
            "level_height": 2.5,
            "min_storey_eave": 2.134,
            "min_rise": 0.25,
            "max_pitched_width": 20.0,
            "width_step": 0.5,
            "width_cells": 4000,
            "flat": "flat",
            "slope_materials": "tile|slate",
            "generic": "sloped",
            "compass": [],
            "across": "across",
            "learn_min": 10,
            "learn_share": 0.5,
            "default": { "shape": "flat", "material": "asphalt" },
            "class": {
                "house": { "shape": "gabled", "material": "tile" },
                "industrial": { "shape": "flat", "material": "metal" }
            },
            "aerial": {
                "image": "ortho",
                "inset": 0.5,
                "min_ratio": 1.5,
                "min_pixels": 20,
                "min_checked": 20,
                "ridged": "gabled|hipped"
            }
        }))
        .unwrap()
    }

    #[test]
    fn flat_roof_never_takes_slope_only_material() {
        let d = def();
        assert_eq!(material_for(&d, "house", "gabled"), "tile");
        assert_eq!(material_for(&d, "house", "flat"), "asphalt");
        assert_eq!(material_for(&d, "industrial", "flat"), "metal");
    }
}
