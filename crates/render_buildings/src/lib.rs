//! Buildings as pieces: walls from the base (reaching down to the lowest ground under the outline)
//! up to a flat roof at the eave or the roof form the map names, cut from planes; mapped parts
//! drawn as buildings of their own; doors, windows and shop fronts; what is built onto them
//! (element.rs, from the part table). Each drawn thing is one module
//! with its values in defs/render/<module>.toml.

mod building;
mod doors;
mod element;
mod forms;
mod parts;
mod roof;
mod shopfronts;
mod windows;

use anyhow::{ensure, Result};
use map::schema::{Building, Map};
use render_kit::plane::{bbox, inside};
use render_kit::{Builder, Grid, Piece, Pt, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

/// material keys (defs/render/materials.toml)
pub const MATERIALS: &[&str] = &["wall", "roof", "door", "window", "sign", "prop", "glass", "fabric", "foliage"];

/// wall colours by material (defs/render/walls.toml)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Walls {
    pub colour: BTreeMap<String, Rgb>,
}

/// every value the buildings are drawn with
pub struct Defs {
    pub walls: Walls,
    pub roofs: forms::Roofs,
    pub doors: doors::Def,
    pub shop: shopfronts::Def,
    pub windows: windows::Def,
}

impl Defs {
    pub fn load() -> Result<Defs> {
        let walls: Walls = map::defs::load("render/walls")?;
        ensure!(walls.colour.contains_key("default"), "defs/render/walls.toml: [colour] needs a default entry");
        Ok(Defs { walls, roofs: forms::Roofs::load()?, doors: map::defs::load("render/doors")?, shop: map::defs::load("render/shopfronts")?, windows: map::defs::load("render/windows")? })
    }
}

/// a stated colour, else the table's colour for the material, else its default
pub(crate) fn colour(stated: &[u8], table: &BTreeMap<String, Rgb>, material: &str) -> Rgb {
    match stated {
        [r, g, b] => [*r, *g, *b],
        _ => *table.get(material).unwrap_or(&table["default"]),
    }
}

/// every building the map holds, set on `ground` where the map has terrain
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    let d = Defs::load()?;
    let kit = element::load()?;
    let mut unknown_elements = BTreeMap::new();
    let mut b = Builder::new(ground.cloned());
    unknown_forms(map, &d);
    let boxes: Vec<[f64; 4]> = map.buildings.iter().map(|bl| bbox(&bl.rings)).collect();
    for bl in &map.buildings {
        // heights are measured over the ground under a building: it stands on the mean ground under
        // its outline, its walls reaching down to the lowest
        let gs: Vec<f64> = ground.map(|g| bl.rings.iter().flatten().map(|p| g.at(*p)).collect()).unwrap_or_default();
        let mean = (!gs.is_empty()).then(|| gs.iter().sum::<f64>() / gs.len() as f64);
        b.stand(mean);
        let foot = mean.map_or(0.0, |g| gs.iter().cloned().fold(f64::INFINITY, f64::min) - g);
        // a point on another building's floor (or another polygon of this one: just outside one of
        // its own walls the point is on its floor only where a second polygon stands against it)
        let on_floor = |p: Pt, me: bool| map.buildings.iter().zip(&boxes).any(|(o, bx)| (me || !std::ptr::eq(o, bl)) && p[0] >= bx[0] && p[0] <= bx[2] && p[1] >= bx[1] && p[1] <= bx[3] && inside(&o.rings, p));
        if bl.parts.is_empty() {
            whole(&mut b, bl, &d, foot);
            windows::draw(&mut b, bl, &d, &|p, _| on_floor(p, true));
        } else {
            // its own outline is not drawn: only other buildings and its parts stand against a part
            parts::draw(&mut b, bl, &d, foot, &|p| on_floor(p, false));
        }
        element::draw(&mut b, bl, &kit, &mut unknown_elements)?;
    }
    b.stand(None);
    if !unknown_elements.is_empty() {
        eprintln!("building elements with no row in defs/render/parts.toml, drawn as its unknown marker: {unknown_elements:?}");
    }
    Ok(b.finish())
}

/// a building's volume, its doors and its shop fronts
pub(crate) fn whole(b: &mut Builder, bl: &Building, d: &Defs, foot: f64) {
    building::draw(b, bl, d, foot);
    doors::draw(b, bl, &d.doors);
    shopfronts::draw(b, bl, d);
}

/// sloped roof forms the renderer has no drawing for (drawn as its default form): say which
fn unknown_forms(map: &Map, d: &Defs) {
    let mut unknown = BTreeMap::<&str, usize>::new();
    for bl in map.buildings.iter().filter(|bl| bl.parts.is_empty() && bl.ridge > bl.eave && !d.roofs.form.contains_key(&bl.roof)) {
        *unknown.entry(bl.roof.as_str()).or_default() += 1;
    }
    for p in map.buildings.iter().flat_map(|bl| &bl.parts).filter(|p| p.ridge > p.eave && !d.roofs.form.contains_key(&p.roof)) {
        *unknown.entry(p.roof.as_str()).or_default() += 1;
    }
    if !unknown.is_empty() {
        eprintln!("roof forms not in defs/render/roofs.toml [form], drawn as its default: {unknown:?}");
    }
}

#[cfg(test)]
mod tests;
