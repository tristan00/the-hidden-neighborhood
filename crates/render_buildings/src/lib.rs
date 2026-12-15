//! Buildings as the map states them: each building (or each of its mapped parts) a volume with its
//! walls cut by the map's openings and its roof in the form, overhang and material the map gives,
//! standing on the ground the map says it stands on. Nothing here decides anything about the world:
//! where openings go, how a building meets the ground, how far its eaves reach and which holes are
//! light wells are the map's (fill/facade where nothing observes them). Facade elements
//! (Building.elements) are drawn by their own module, interiors (Map.interiors) by `interior`; each
//! drawn thing has its values in defs/render/<module>.toml.

mod body;
mod drive;
mod element;
mod faces;
mod forms;
mod inside;
mod interior;
mod openings;
mod roof;
mod structure;
mod wall;

use anyhow::{bail, ensure, Result};
use map::schema::{Building, Map};
use render_kit::{Builder, Grid, Piece, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

pub use inside::Under;

/// roof underside envelope of `bl` (single-volume parametric roofs, multi-part buildings, and
/// planar LoD2.2 / lidar roof faces), shared by interior geometry and indoor room lighting
pub fn roof_under(bl: &Building, d: &Defs) -> Option<Under> {
    inside::Under::of(bl, d)
}

/// material keys (defs/render/materials.toml); walls and roofs add the map's material name
/// ("wall/brick", "roof/unknown": body::key)
pub const MATERIALS: &[&str] = &["wall", "plinth", "roof", "door", "glass", "glass/clear", "frame", "trim", "sign", "prop", "fabric", "foliage", "floor", "inner_wall", "stair"];

/// wall and plinth looks by wall material (defs/render/walls.toml)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Walls {
    pub colour: BTreeMap<String, Rgb>,
    pub plinth: BTreeMap<String, Rgb>,
    /// wall finishes drawn as their own material ("material/finish": a wall_finish attr)
    pub finishes: Vec<String>,
    pub wear: Wear,
    pub structure: structure::Def,
}

/// how worn a facade is drawn (defs/render/walls.toml [wear])
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wear {
    pub full_years: f64,
    pub rain_mm: f64,
}

impl Wear {
    /// a wall's wear 0-1 from the years since its stated year and the place's yearly rain; none
    /// without a stated year, a render year or the climate's rain (nothing is invented)
    pub fn of(&self, built: Option<i32>, year: Option<i64>, rain_mm: Option<f64>) -> f64 {
        match (built, year, rain_mm) {
            (Some(b), Some(y), Some(r)) => (((y - b as i64).max(0) as f64 / self.full_years) * (r / self.rain_mm)).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }
}

/// every value the buildings are drawn with
pub struct Defs {
    pub walls: Walls,
    pub roofs: forms::Roofs,
    pub openings: openings::Def,
    pub interior: interior::Def,
}

impl Defs {
    pub fn load() -> Result<Defs> {
        let walls: Walls = map::defs::load("render/walls")?;
        ensure!(walls.colour.contains_key("unknown") && walls.plinth.contains_key("unknown"), "defs/render/walls.toml: [colour] and [plinth] need an unknown entry (no source states the material)");
        let interior: interior::Def = map::defs::load("render/interior")?;
        Ok(Defs { walls, roofs: forms::Roofs::load()?, openings: map::defs::load("render/openings")?, interior })
    }
}

/// a stated colour, else the look of the stated material (a material the table has no look for is
/// drawn as unknown, and reported)
pub(crate) fn look(stated: &[u8], table: &BTreeMap<String, Rgb>, material: &str) -> Rgb {
    match stated {
        [r, g, b] => [*r, *g, *b],
        _ => *table.get(material).unwrap_or(&table["unknown"]),
    }
}

/// every building the map holds, set on `ground` where the map has terrain, unweathered
pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    pieces_in(map, ground, None)
}

/// every building, its walls weathered by the years from their stated year to `year` (the render's)
pub fn pieces_in(map: &Map, ground: Option<&Grid>, year: Option<i64>) -> Result<Vec<Piece>> {
    pieces_in_mode(map, ground, year, true)
}

/// every building's exterior, elements, and drives without interiors (used by live play, which
/// streams nearby interiors on demand so distant buildings do not consume static RAM/VRAM)
pub fn exterior_pieces_in(map: &Map, ground: Option<&Grid>, year: Option<i64>) -> Result<Vec<Piece>> {
    pieces_in_mode(map, ground, year, false)
}

/// load the shared part kit for building elements and interior furniture (cached once per process)
pub fn element_kit() -> Result<&'static render_kit::parts::Kit> {
    element::load()
}

/// draw a single building's interior pieces (shared by static offline builds and live interior streaming)
pub fn interior_pieces_for(bl: &Building, it: &map::layers::Interior, ground: Option<&Grid>, d: &Defs, kit: &render_kit::parts::Kit) -> Result<Vec<Piece>> {
    let mut b = Builder::new(ground.cloned());
    let lift = match (ground, bl.ground) {
        (Some(_), None) => bail!("building {} has no ground on a map with terrain (fill/facade sets it)", bl.id),
        (_, g) => g,
    };
    b.stand(lift);
    let mut unknown_furniture = BTreeMap::new();
    let under = inside::Under::of(bl, d);
    interior::draw(&mut b, bl, it, d, under.as_ref(), kit, &mut unknown_furniture)?;
    b.stand(None);
    Ok(b.finish())
}

fn pieces_in_mode(map: &Map, ground: Option<&Grid>, year: Option<i64>, include_interiors: bool) -> Result<Vec<Piece>> {
    use rayon::prelude::*;
    let d = Defs::load()?;
    let rain = map.season.as_ref().and_then(|s| s.precip_mm);
    unknown(map, &d);
    let kit = element::load()?;
    let inside: BTreeMap<usize, &map::layers::Interior> = map.interiors.iter().map(|it| (it.building, it)).collect();
    let chunk_size = (map.buildings.len() / (rayon::current_num_threads() * 2).max(1)).clamp(8, 32);
    let batches: Vec<(Vec<Piece>, BTreeMap<String, usize>, BTreeMap<String, usize>)> = map
        .buildings
        .par_chunks(chunk_size)
        .enumerate()
        .map(|(ci, slice)| -> Result<(Vec<Piece>, BTreeMap<String, usize>, BTreeMap<String, usize>)> {
            let mut b = Builder::new(ground.cloned());
            let mut unknown_elements = BTreeMap::new();
            let mut unknown_furniture = BTreeMap::new();
            let base_idx = ci * chunk_size;
            for (k, bl) in slice.iter().enumerate() {
                let bi = base_idx + k;
                // the map says what ground the building's heights stand on; its walls reach down to the
                // lowest ground under its outline
                let lift = match (ground, bl.ground) {
                    (Some(_), None) => bail!("building {} has no ground on a map with terrain (fill/facade sets it)", bl.id),
                    (_, g) => g,
                };
                b.stand(lift);
                let foot = match (ground, lift) {
                    (Some(g), Some(z)) => bl.rings.iter().flatten().map(|p| g.at(*p)).fold(f64::INFINITY, f64::min) - z,
                    _ => 0.0,
                };
                let int_opt = include_interiors.then(|| inside.get(&bi).copied()).flatten();
                draw(&mut b, bl, &d, foot.min(0.0), d.walls.wear.of(bl.year, year, rain), inside.contains_key(&bi));
                let need_under = int_opt.is_some() || bl.elements.iter().any(|e| matches!(e.kind.as_str(), "gutter" | "downpipe"));
                let under = need_under.then(|| inside::Under::of(bl, &d)).flatten();
                element::draw(&mut b, bl, &d, under.as_ref(), &kit, &mut unknown_elements)?;
                drive::draw(&mut b, bl, &d.openings.drive);
                if let Some(it) = int_opt {
                    interior::draw(&mut b, bl, it, &d, under.as_ref(), &kit, &mut unknown_furniture)?;
                }
            }
            b.stand(None);
            Ok((b.finish(), unknown_elements, unknown_furniture))
        })
        .collect::<Result<_>>()?;
    let mut merged = Builder::new(None);
    let mut unknown_elements: BTreeMap<String, usize> = BTreeMap::new();
    let mut unknown_furniture: BTreeMap<String, usize> = BTreeMap::new();
    for (pieces, unk_el, unk_furn) in batches {
        for p in pieces {
            merged.add(p);
        }
        for (k, v) in unk_el {
            *unknown_elements.entry(k).or_default() += v;
        }
        for (k, v) in unk_furn {
            *unknown_furniture.entry(k).or_default() += v;
        }
    }
    if !unknown_elements.is_empty() {
        eprintln!("building elements with no row in defs/render/parts.toml, drawn as its unknown marker: {unknown_elements:?}");
    }
    if !unknown_furniture.is_empty() {
        eprintln!("furniture with no row in defs/render/parts.toml, drawn as its unknown marker: {unknown_furniture:?}");
    }
    Ok(merged.finish())
}

/// a building's volumes: its own outline, or its mapped parts (its outline not drawn), each with
/// the openings the map puts on it
fn draw(b: &mut Builder, bl: &Building, d: &Defs, foot: f64, wear: f64, inside: bool) {
    let overhang = bl.overhang.unwrap_or(0.0);
    let structure = structure::Kind::of(bl, &d.walls.structure);
    let floor = bl.floor.unwrap_or(0.0);
    let piers = bl.attrs.get("foundation").is_some_and(|f| f == "piers");
    let finish = bl.attrs.get("wall_finish").map_or("", String::as_str);
    let anchor = bl.rings.first().and_then(|r| r.first()).copied().unwrap_or([bl.id as f64, 0.0]);
    if bl.parts.is_empty() {
        let ops: Vec<_> = bl.openings.iter().filter(|o| o.part.is_none()).collect();
        let body = body::Body { rings: &bl.rings, base: bl.base, eave: bl.eave, ridge: bl.ridge, roof: &bl.roof, roof_dir: bl.roof_dir, roof_material: &bl.roof_material, roof_colour: &bl.roof_colour, wall_material: &bl.wall_material, wall_colour: &bl.wall_colour, wells: &bl.wells, overhang, floor, foot, wear, inside, structure, piers, finish, faces: &bl.roof_faces, anchor };
        body::draw(b, &body, &ops, d);
        return;
    }
    for (k, p) in bl.parts.iter().enumerate() {
        let ops: Vec<_> = bl.openings.iter().filter(|o| o.part == Some(k)).collect();
        // a part standing on the ground reaches down to it and has the ground floor; a raised one
        // starts at its own base
        let grounded = p.base <= bl.base;
        let wall_material = if p.wall_material.is_empty() { &bl.wall_material } else { &p.wall_material };
        let body = body::Body {
            rings: &p.rings,
            base: p.base,
            eave: p.eave,
            ridge: p.ridge,
            roof: &p.roof,
            roof_dir: p.roof_dir,
            roof_material: &p.roof_material,
            roof_colour: &p.roof_colour,
            wall_material,
            wall_colour: &p.wall_colour,
            wells: &[],
            overhang,
            floor: if grounded { floor } else { 0.0 },
            foot: if grounded { foot } else { 0.0 },
            wear,
            inside,
            structure,
            piers: piers && grounded,
            finish,
            faces: &[],
            anchor,
        };
        body::draw(b, &body, &ops, d);
    }
}

/// roof forms and materials the renderer has no drawing or look for: say which
fn unknown(map: &Map, d: &Defs) {
    let mut forms = BTreeMap::<&str, usize>::new();
    let mut looks = BTreeMap::<&str, usize>::new();
    let roofs = map.buildings.iter().map(|b| (b.roof.as_str(), b.roof_material.as_str(), b.wall_material.as_str()));
    let parts = map.buildings.iter().flat_map(|b| &b.parts).map(|p| (p.roof.as_str(), p.roof_material.as_str(), p.wall_material.as_str()));
    for (roof, rm, wm) in roofs.chain(parts) {
        if d.roofs.form(roof).is_none() {
            *forms.entry(roof).or_default() += 1;
        }
        if !rm.is_empty() && !d.roofs.colour.contains_key(rm) {
            *looks.entry(rm).or_default() += 1;
        }
        if !wm.is_empty() && !d.walls.colour.contains_key(wm) {
            *looks.entry(wm).or_default() += 1;
        }
    }
    if !forms.is_empty() {
        eprintln!("roof forms with no drawing in defs/render/roofs.toml [form], drawn flat: {forms:?}");
    }
    if !looks.is_empty() {
        eprintln!("materials with no look in defs/render/walls.toml or roofs.toml, drawn as unknown: {looks:?}");
    }
}
