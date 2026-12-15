//! What is built onto a building (Building.elements: balconies, canopies, awnings, dormers, bay
//! windows, porches, steps, fire escapes, signs, chimneys, gutters, downpipes, cornices, wall fittings, ...),
//! each drawn from its row in the part table (defs/render/parts.toml, render_kit::parts): the row
//! `wall/<kind>` where there is one (a sign on a wall is not a sign on its post), else `<kind>`,
//! else the table's marker (counted and reported). It stands at its point on the wall facing away
//! from it, its foot at its height over the building's ground; its size, text, colour and numeric
//! attributes are its measures, its `form` attribute picks the row's form, and the building's floor
//! height over the ground is `floor_h`.

use crate::inside::Under;
use crate::Defs;
use anyhow::{anyhow, Result};
use map::schema::Building;
use render_kit::parts::{Kit, Thing};
use render_kit::Builder;
use std::collections::BTreeMap;

pub fn load() -> Result<&'static Kit> {
    Kit::shared(|| {
        let table = map::defs::load("render/parts").map_err(|e| format!("{e:#}"))?;
        let font = map::defs::load("render/font").map_err(|e| format!("{e:#}"))?;
        Kit::new(table, font).map_err(|e| format!("defs/render/{e}"))
    })
    .map_err(|e| anyhow!(e))
}

/// draws a building's elements (the builder stands where the building does); counts the kinds
/// drawn as the marker
pub fn draw(b: &mut Builder, bl: &Building, d: &Defs, under: Option<&Under>, kit: &Kit, unknown: &mut BTreeMap<String, usize>) -> Result<()> {
    for e in &bl.elements {
        let on_wall = format!("wall/{}", e.kind);
        let kind = if kit.table.kind.contains_key(&on_wall) { on_wall } else { e.kind.clone() };
        let mut nums = BTreeMap::new();
        for (k, v) in &e.attrs {
            if let Ok(x) = v.trim().parse::<f64>() {
                if !matches!(k.as_str(), "w" | "d" | "h") {
                    nums.insert(k.clone(), x);
                }
            }
        }
        if let Some(f) = bl.floor {
            nums.insert("floor_h".into(), f);
        }
        let mut z = e.z;
        let mut size = e.size;
        // sloped overhangs drop below the wall eave: align gutters and downpipes to the actual
        // extrapolated roof edge so gutters tuck cleanly against the fascia instead of floating
        if let Some(u) = under {
            if e.kind == "gutter" {
                if let Some(rz) = u.eave_at(e.p) {
                    let target = (rz - d.roofs.thickness * 0.55 - size[2] * 0.5).max(0.0);
                    if target < z {
                        z = target;
                    }
                }
            } else if e.kind == "downpipe" {
                if let Some(rz) = u.eave_at(e.p) {
                    let top = rz - d.roofs.thickness * 0.45;
                    if z + size[2] > top {
                        size[2] = (top - z).max(0.5);
                    }
                }
            }
        }
        if z <= 0.05 {
            if let (Some(g), Some(bg)) = (b.ground(), bl.ground) {
                let drop = kit.footprint_drop(g, &kind, e.p, e.dir, size, false, bg + z);
                if drop > 0.0 {
                    nums.insert("drop".into(), drop);
                }
            }
        }
        let colour = match e.colour.as_slice() {
            [r, g, bb] => Some([*r, *g, *bb]),
            _ => None,
        };
        let t = Thing { p: e.p, out: e.dir, z, size, nums, attrs: &e.attrs, colour, text: &e.text };
        if !kit.draw(b, &kind, &t).map_err(|err| anyhow!("defs/render/parts.toml {err}"))? {
            *unknown.entry(kind).or_default() += 1;
        }
    }
    Ok(())
}
