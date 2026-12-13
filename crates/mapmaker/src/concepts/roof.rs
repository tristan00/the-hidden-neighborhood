//! Roofs: shape, ridge direction, material and height. Stated tags first (roof shape, levels,
//! height, direction, material); otherwise the shape most common for the building's class around
//! the place, its ridge along the footprint's long axis, its height from a measured pitch. A stated
//! total height is the ridge: the walls end below the roof.

use crate::core::claims::matches;
use crate::core::gx;
use crate::core::world::World;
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
    /// shapes with a sloped roof (the others are flat)
    pub sloped: String,
    /// roof pitch, degrees
    pub pitch: f64,
    /// a roof level is this tall
    pub level_height: f64,
    /// footprints wider than this (m, short side) get a flat roof unless stated: a pitched roof that wide is rare
    max_pitched_width: f64,
    flat: String,
    /// the image roof colours are read from, and how far inside the footprint
    colour_image: String,
    colour_inset: f64,
    /// with at least this many roofs of a class stated or measured here, that class's untold roofs
    /// take their most common shape (the place's own roofs over the class default)
    learn_min: usize,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof")?;
    let (mut stated, mut guessed, mut coloured) = (0, 0, 0);
    let (mut colour_stated, mut colour_unread) = (0usize, Vec::<String>::new());
    let img = w.rasters.iter().find(|r| r.source == d.colour_image).cloned();
    // the shapes this place's roofs are stated or measured to have, by class
    let mut seen: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for b in &w.bld {
        if let Some(s) = b.claim.s("roof_shape") {
            *seen.entry(b.b.class.clone()).or_default().entry(s.to_lowercase()).or_default() += 1;
        }
    }
    let learnt: BTreeMap<String, String> = seen
        .iter()
        .filter_map(|(class, by)| {
            let n: usize = by.values().sum();
            let (shape, _) = by.iter().max_by_key(|(_, c)| **c)?;
            (n >= d.learn_min).then(|| (class.clone(), shape.clone()))
        })
        .collect();
    for (class, shape) in &learnt {
        w.ledger.param(&format!("roof.class.{class}.shape"), serde_json::json!(shape), true, seen[class].values().sum());
    }
    for b in w.bld.iter_mut() {
        let c = &b.claim;
        let k = d.class.get(&b.b.class).unwrap_or(&d.default);
        let (_, axis, _, half_short) = gx::obb(&b.poly).unwrap_or((gx::P { x: 0.0, y: 0.0 }, gx::P { x: 1.0, y: 0.0 }, 0.0, 0.0));
        let shape = match c.s("roof_shape") {
            Some(s) => {
                stated += 1;
                s.to_lowercase()
            }
            None => {
                guessed += 1;
                b.b.inferred.push("roof".into());
                if 2.0 * half_short > d.max_pitched_width { d.flat.clone() } else { learnt.get(&b.b.class).unwrap_or(&k.shape).clone() }
            }
        };
        b.b.roof_material = match c.s("roof_material") {
            Some(m) => m.to_lowercase(),
            None => {
                b.b.inferred.push("roof_material".into());
                k.material.clone()
            }
        };
        // ridge direction: stated as a compass bearing of the ridge, else the long axis
        b.b.roof_dir = match c.f("roof_direction") {
            Some(deg) => {
                let a = deg.to_radians();
                [a.sin(), a.cos()]
            }
            None => [axis.x, axis.y],
        };
        let roof_h = if !matches(Some(&shape), &d.sloped) {
            0.0
        } else if let Some(h) = c.f("roof_height") {
            h
        } else if let Some(l) = c.f("roof_levels") {
            l * d.level_height
        } else {
            b.b.inferred.push("roof_height".into());
            half_short * d.pitch.to_radians().tan()
        };
        if c.f("height").is_some() {
            // a stated height is the top of the roof
            b.b.ridge = b.b.eave;
            b.b.eave = (b.b.ridge - roof_h).max(b.b.base);
        } else {
            b.b.ridge = b.b.eave + roof_h;
        }
        b.b.roof = shape;
        let stated_colour = c.s("roof_colour");
        if let Some(rgb) = stated_colour.and_then(crate::core::colour::parse) {
            b.b.roof_colour = rgb.to_vec();
            colour_stated += 1;
            continue;
        }
        if let Some(raw) = stated_colour {
            colour_unread.push(raw.to_string());
        }
        if let Some(img) = &img {
            if let (Some(ri), Some(gi), Some(bi)) = (img.band("red"), img.band("green"), img.band("blue")) {
                let inner = geo::Buffer::buffer(&b.poly, -d.colour_inset);
                let mut sum = [0f64; 3];
                let mut n = 0usize;
                let step = img.pixel_m();
                if let Some(r) = geo::BoundingRect::bounding_rect(&inner) {
                    let mut y = r.min().y;
                    while y <= r.max().y {
                        let mut x = r.min().x;
                        while x <= r.max().x {
                            let p = gx::P { x, y };
                            if geo::Contains::contains(&inner, &geo::Point(p)) {
                                if let (Some(rv), Some(gv), Some(bv)) = (img.at(ri, p), img.at(gi, p), img.at(bi, p)) {
                                    sum[0] += rv as f64;
                                    sum[1] += gv as f64;
                                    sum[2] += bv as f64;
                                    n += 1;
                                }
                            }
                            x += step;
                        }
                        y += step;
                    }
                }
                if n > 0 {
                    b.b.roof_colour = sum.iter().map(|s| (s / n as f64).round() as u8).collect();
                    coloured += 1;
                }
            }
        }
    }
    w.ledger.observe("roof shapes stated by a source or measured", stated);
    w.ledger.infer("roof shapes", guessed);
    w.ledger.observe("roof colours stated by a source", colour_stated);
    let unknown = w.bld.iter().filter(|b| b.b.roof_material == "unknown" && b.b.roof_colour.is_empty()).count();
    if unknown > 0 {
        w.ledger.gap("roof materials and colours", format!("{unknown} roofs: no source states the material nearby and no orthophoto gives the colour"));
    }
    if !colour_unread.is_empty() {
        w.ledger.gap("roof colours stated in a form not read (defs/colours.toml)", format!("{} roofs: {:?}", colour_unread.len(), crate::core::ledger::examples(colour_unread.iter())));
    }
    w.ledger.observe("roof colours from the orthophoto", coloured);
    Ok(())
}
