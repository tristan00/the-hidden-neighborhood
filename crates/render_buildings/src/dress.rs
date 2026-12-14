//! The dress on a building's walls and eaves as the map states it (Building.elements of the kinds
//! defs/render/dress.toml lists: cornices, parapets, string courses, rustication, quoins, corner
//! boards, dados, pilasters, brackets, rafter tails, vigas, vestibules, dock bumpers, bollards):
//! each a box of the element's size standing at its point, facing its direction, from its height up;
//! a repeated piece (attrs `spacing` and `piece`) drawn every spacing along the element's width.
//! The other element kinds are drawn by their own module.

use crate::{look, Defs};
use anyhow::{ensure, Result};
use map::schema::Building;
use render_kit::{scale, Builder, Paint, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    pub material: String,
    /// absent: the building's wall look
    #[serde(default)]
    pub colour: Option<Rgb>,
    /// the colour times this
    pub shade: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dress {
    pub kind: BTreeMap<String, Kind>,
}

impl Dress {
    pub fn load() -> Result<Dress> {
        let d: Dress = map::defs::load("render/dress")?;
        for (k, v) in &d.kind {
            ensure!(crate::MATERIALS.contains(&v.material.as_str()), "defs/render/dress.toml [kind.{k}]: material {} is not one of {:?}", v.material, crate::MATERIALS);
        }
        Ok(d)
    }
}

pub fn draw(b: &mut Builder, bl: &Building, d: &Defs) {
    let wall = look(&bl.wall_colour, &d.walls.colour, &bl.wall_material);
    for e in &bl.elements {
        let Some(k) = d.dress.kind.get(&e.kind) else { continue };
        let c = scale(k.colour.unwrap_or(wall), k.shade);
        let paint = Paint::new(&k.material, c);
        let ax = [-e.dir[1], e.dir[0]];
        let [w, depth, h] = e.size;
        let num = |key: &str| e.attrs.get(key).and_then(|v| v.parse::<f64>().ok());
        match (num("spacing"), num("piece")) {
            (Some(s), Some(piece)) if s > 0.0 => {
                let n = (w / s).floor() as usize;
                for q in 0..n {
                    let t = -w / 2.0 + (q as f64 + 0.5) * w / n as f64;
                    b.boxy([e.p[0] + ax[0] * t, e.p[1] + ax[1] * t], ax, piece, depth, e.z, e.z + h, &paint);
                }
            }
            _ => b.boxy(e.p, ax, w, depth, e.z, e.z + h, &paint),
        }
    }
}
