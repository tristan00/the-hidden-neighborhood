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
                Shape::Tube { a, b, r, aspect, n, cap, end_dir } => {
                    let at = |t: f64| [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)];
                    // keep shoulder caps rounded and footwear compact while matching elbow/knee
                    // seams so sleeves and trousers drape cleanly across joints without rings
                    let pad0 = match c.tag.as_str() {
                        "upperarm" => g.pad * 0.65,
                        "foot" => g.pad * 0.55,
                        _ => g.pad,
                    };
                    let pad1 = match c.tag.as_str() {
                        "foot" => g.pad * 0.55,
                        _ => g.pad,
                    };
                    let pad_at = |t: f64| lerp(pad0, pad1, t);
                    let rad = |t: f64| lerp(r[0], r[1], t) + pad_at(t);
                    // the padded side radius keeps the section's exact shape at both ends so
                    // meeting open-joint garments (waist/belly/chest, upperarm/forearm) seal
                    let side = |t: f64| (lerp(r[0], r[1], t) * lerp(aspect[0], aspect[1], t) + pad_at(t)) / rad(t);
                    // a garment cut short of a part's end ends in a flat hem; internal open joints
                    // (cap < 0) stay open so stacked trunk/limb tubes drape as one seamless surface;
                    // waist tops always finish in a clean flat waistband hem instead of a V-bulge
                    let hem = |cut: bool, own: f64| if cut { 0.0 } else { own };
                    let (c0, c1) = match c.tag.as_str() {
                        "upperarm" if c.from == 0.0 => (cap[0].max(0.80), hem(c.to < 1.0, cap[1])),
                        "waist" => (0.0, hem(c.to < 1.0, cap[1])),
                        _ => (hem(c.from > 0.0, cap[0]), hem(c.to < 1.0, cap[1])),
                    };
                    let ed = [if c.from == 0.0 { end_dir[0] } else { None }, if c.to == 1.0 { end_dir[1] } else { None }];
                    q.shape = Shape::Tube { a: at(c.from), b: at(c.to), r: [rad(c.from), rad(c.to)], aspect: [side(c.from), side(c.to)], n: *n, cap: [c0, c1], end_dir: ed };
                    q.span = [lerp(p.span[0], p.span[1], c.from), lerp(p.span[0], p.span[1], c.to)];
                }
                Shape::Ellipsoid { c: centre, radii } => {
                    let r = if c.tag == "chest" {
                        [radii[0] + g.pad * 0.65, radii[1] + g.pad * 0.35, radii[2] + g.pad * 0.25]
                    } else if c.tag == "hips" {
                        [radii[0] + g.pad * 0.45, radii[1] + g.pad * 0.45, radii[2] + g.pad * 0.35]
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
