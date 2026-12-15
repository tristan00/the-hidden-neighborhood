//! Clothing by season and weather: the insulation people wear outdoors at the air temperature
//! (clo), an outfit near it drawn by the seed, colours from the garment's palette, and in rain a
//! shell or an umbrella. A garment is drawn over the body parts it covers (the same tubes, a share
//! of their length, padded out) and its own parts (a skirt, a hood, a hat).

use crate::defs::{clothing, Garment};
use crate::math::{interp, lerp};
use crate::mesh::{Part, Shape};
use crate::random::Rng;
use crate::Weather;
use anyhow::{bail, Result};
use render_kit::Rgb;

pub struct Dressing {
    pub garments: Vec<(String, Garment, Rgb)>,
    /// a prop carried when the activity names none (an umbrella in rain)
    pub carry: String,
}

/// the insulation (clo) people wear outdoors at an air temperature (C)
pub fn need(air_c: f64) -> f64 {
    interp(&clothing().clo, air_c)
}

/// an ensemble's insulation (clo) from its garments' (ISO 9920 summation)
pub fn ensemble(garments: &[String]) -> Result<f64> {
    let c = clothing();
    let mut sum = 0.0;
    for g in garments {
        match c.garment.get(g) {
            Some(x) => sum += x.clo,
            None => bail!("defs/render/figures_clothing.toml: no garment {g}"),
        }
    }
    Ok(c.ensemble[0] + c.ensemble[1] * sum)
}

pub fn dress(seed: u64, age: f64, w: &Weather) -> Result<Dressing> {
    let c = clothing();
    let want = need(w.air_c);
    let mut r = Rng::new(seed, "outfit");
    let fit: Vec<(usize, f64)> = c.outfit.iter().enumerate().filter(|(_, o)| age >= o.min_age).map(|(i, o)| Ok((i, (ensemble(&o.garments)? - want).abs()))).collect::<Result<_>>()?;
    let Some(best) = fit.iter().map(|f| f.1).min_by(f64::total_cmp) else { bail!("defs/render/figures_clothing.toml: no outfit for age {age}") };
    let near: Vec<usize> = fit.iter().filter(|f| f.1 <= best + c.tolerance).map(|f| f.0).collect();
    let pick = near[r.pick(&near.iter().map(|i| c.outfit[*i].share).collect::<Vec<_>>())];
    let mut names = c.outfit[pick].garments.clone();
    let mut carry = String::new();
    if w.rain {
        if r.unit() < c.rain.prop_share {
            carry = c.rain.prop.clone();
        } else {
            names.push(c.rain.garment.clone());
        }
    }
    let mut garments = vec![];
    for n in names {
        let mut g = c.garment[&n].clone();
        if !g.prints.is_empty() && r.unit() < g.print_share {
            g.material = g.prints[(r.unit() * g.prints.len() as f64) as usize % g.prints.len()].clone();
        }
        let Some(pal) = c.palette.get(&g.palette).filter(|p| !p.is_empty()) else { bail!("defs/render/figures_clothing.toml: garment {n} names no palette with colours") };
        let colour = pal[(r.unit() * pal.len() as f64) as usize % pal.len()];
        garments.push((n, g, colour));
    }
    Ok(Dressing { garments, carry })
}

/// a garment over the body parts it covers: each covered tube, from and to shares of its length,
/// padded by the garment's thickness; each covered blob padded
pub fn cover(body: &[Part], g: &Garment, colour: Rgb) -> Vec<Part> {
    let mut out = vec![];
    for c in &g.cover {
        for p in body.iter().filter(|p| p.tag == c.tag) {
            let mut q = Part::plain(p.bone, p.shape.clone(), &g.material, colour);
            q.blend = p.blend;
            match &p.shape {
                Shape::Tube { a, b, r, aspect, n, cap } => {
                    let at = |t: f64| [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)];
                    // keep shoulder caps rounded and footwear compact so outerwear drapes smoothly
                    // over deltoids without puffing into square blocks or flat shelves
                    let pad0 = match c.tag.as_str() {
                        "upperarm" => g.pad * 0.55,
                        "foot" => g.pad * 0.55,
                        _ => g.pad,
                    };
                    let pad1 = match c.tag.as_str() {
                        "upperarm" => g.pad * 0.85,
                        "foot" => g.pad * 0.55,
                        _ => g.pad,
                    };
                    let pad_at = |t: f64| lerp(pad0, pad1, t);
                    let rad = |t: f64| lerp(r[0], r[1], t) + pad_at(t);
                    // the padded side radius keeps the section's shape
                    let side = |t: f64| (lerp(r[0], r[1], t) * aspect + pad_at(t)) / rad(t);
                    // a garment cut short of a part's end ends in a flat hem; internal trunk seams stay
                    // shallow so stacked segments drape as one continuous garment without rings
                    let hem = |cut: bool, own: f64| if cut { 0.0 } else { own };
                    let (c0, c1) = match c.tag.as_str() {
                        "waist" | "belly" => (hem(c.from > 0.0, cap[0].min(0.20)), hem(c.to < 1.0, cap[1].min(0.20))),
                        "chest" => (hem(c.from > 0.0, cap[0].min(0.20)), hem(c.to < 1.0, cap[1].min(0.28))),
                        "upperarm" if c.from == 0.0 => (cap[0].max(0.75), hem(c.to < 1.0, cap[1])),
                        _ => (hem(c.from > 0.0, cap[0]), hem(c.to < 1.0, cap[1])),
                    };
                    q.shape = Shape::Tube { a: at(c.from), b: at(c.to), r: [rad(c.from), rad(c.to)], aspect: lerp(side(c.from), side(c.to), 0.5), n: *n, cap: [c0, c1] };
                    q.span = [lerp(p.span[0], p.span[1], c.from), lerp(p.span[0], p.span[1], c.to)];
                }
                Shape::Ellipsoid { c: centre, radii } => {
                    let r = if c.tag == "chest" {
                        [radii[0] + g.pad * 0.78, radii[1] + g.pad * 0.58, radii[2] + g.pad * 0.22]
                    } else {
                        radii.map(|v| v + g.pad)
                    };
                    q.shape = Shape::Ellipsoid { c: *centre, radii: r };
                }
                Shape::Block { .. } => continue,
            }
            out.push(q);
        }
    }
    out
}
