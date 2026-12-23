mod body;
mod drive;
mod element;
mod faces;
mod forms;
mod inside;
mod interior;
mod occlude;
mod openings;
mod roof;
mod structure;
mod wall;

use anyhow::{bail, ensure, Result};
use map::gx;
use map::schema::{Building, Map};
use render_kit::plane::{open_ring, polygons, signed_area};
use render_kit::{Builder, Grid, Piece, Pt, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

pub use inside::Under;

pub(crate) struct BodySpec<'a> {
    pub part: Option<usize>,
    pub rings: Vec<Vec<Pt>>,
    pub base: f64,
    pub eave: f64,
    pub ridge: f64,
    pub roof: &'a str,
    pub roof_dir: Pt,
    pub roof_material: &'a str,
    pub roof_colour: &'a [u8],
    pub wall_material: &'a str,
    pub wall_colour: &'a [u8],
    pub grounded: bool,
    pub filter_faces: bool,
    pub use_wells: bool,
    pub parent_openings: bool,
}

fn rings_area(rings: &[Vec<Pt>]) -> f64 {
    polygons(rings)
        .into_iter()
        .map(|poly| {
            poly.iter()
                .enumerate()
                .map(|(i, r)| {
                    let a = signed_area(open_ring(r)).abs();
                    if i == 0 { a } else { -a }
                })
                .sum::<f64>()
                .max(0.0)
        })
        .sum()
}

fn filter_min_area(rings: Vec<Vec<Pt>>, min_area: f64) -> Vec<Vec<Pt>> {
    let mut out = Vec::new();
    for poly in polygons(&rings) {
        let owned: Vec<Vec<Pt>> = poly.iter().map(|r| r.to_vec()).collect();
        if rings_area(&owned) >= min_area {
            out.extend(owned);
        }
    }
    out
}

pub(crate) fn resolved_bodies(bl: &Building) -> Vec<BodySpec<'_>> {
    if bl.parts.is_empty() {
        return vec![BodySpec {
            part: None,
            rings: bl.rings.clone(),
            base: bl.base,
            eave: bl.eave,
            ridge: bl.ridge,
            roof: &bl.roof,
            roof_dir: bl.roof_dir,
            roof_material: &bl.roof_material,
            roof_colour: &bl.roof_colour,
            wall_material: &bl.wall_material,
            wall_colour: &bl.wall_colour,
            grounded: true,
            filter_faces: false,
            use_wells: true,
            parent_openings: true,
        }];
    }
    let mut out = Vec::with_capacity(bl.parts.len() + 2);
    for (k, p) in bl.parts.iter().enumerate() {
        let wall_material = if p.wall_material.is_empty() { &bl.wall_material } else { &p.wall_material };
        out.push(BodySpec {
            part: Some(k),
            rings: p.rings.clone(),
            base: p.base,
            eave: p.eave,
            ridge: p.ridge,
            roof: &p.roof,
            roof_dir: p.roof_dir,
            roof_material: &p.roof_material,
            roof_colour: &p.roof_colour,
            wall_material,
            wall_colour: &p.wall_colour,
            grounded: p.base <= bl.base,
            filter_faces: true,
            use_wells: false,
            parent_openings: false,
        });
    }
    let parent_poly = gx::poly_of(&bl.rings);
    let parts_union = gx::union_all(&bl.parts.iter().map(|p| gx::poly_of(&p.rings)).collect::<Vec<_>>());
    let rem_rings = filter_min_area(gx::rings_of(&gx::clean(gx::minus(&parent_poly, &parts_union))), 2.0);
    let mut next_id = bl.parts.len();
    if !rem_rings.is_empty() && bl.eave > bl.base + 0.05 {
        out.push(BodySpec {
            part: Some(next_id),
            rings: rem_rings,
            base: bl.base,
            eave: bl.eave,
            ridge: bl.ridge,
            roof: &bl.roof,
            roof_dir: bl.roof_dir,
            roof_material: &bl.roof_material,
            roof_colour: &bl.roof_colour,
            wall_material: &bl.wall_material,
            wall_colour: &bl.wall_colour,
            grounded: true,
            filter_faces: true,
            use_wells: false,
            parent_openings: false,
        });
        next_id += 1;
    }
    let max_part_base = bl.parts.iter().map(|p| p.base).fold(bl.base, f64::max).min(bl.eave);
    if max_part_base > bl.base + 0.05 {
        let mut spans: Vec<(f64, f64)> = bl
            .parts
            .iter()
            .map(|p| (p.base.max(bl.base), p.ridge.max(p.eave).min(max_part_base)))
            .filter(|(a, c)| *c > *a + 0.01)
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut cur = bl.base;
        let mut gaps = Vec::new();
        for (a, c) in spans {
            if a > cur + 0.05 {
                gaps.push((cur, a));
            }
            cur = cur.max(c);
        }
        if cur < max_part_base - 0.05 {
            gaps.push((cur, max_part_base));
        }
        for (z0, z1) in gaps {
            let upper = gx::union_all(
                &bl.parts
                    .iter()
                    .filter(|p| p.base >= z1 - 0.05)
                    .map(|p| gx::poly_of(&p.rings))
                    .collect::<Vec<_>>(),
            );
            let gap_rings = filter_min_area(gx::rings_of(&gx::clean(gx::inter(&parent_poly, &upper))), 2.0);
            if !gap_rings.is_empty() {
                out.push(BodySpec {
                    part: Some(next_id),
                    rings: gap_rings,
                    base: z0,
                    eave: z1,
                    ridge: z1,
                    roof: "flat",
                    roof_dir: bl.roof_dir,
                    roof_material: &bl.roof_material,
                    roof_colour: &bl.roof_colour,
                    wall_material: &bl.wall_material,
                    wall_colour: &bl.wall_colour,
                    grounded: z0 <= bl.base,
                    filter_faces: false,
                    use_wells: false,
                    parent_openings: false,
                });
                next_id += 1;
            }
        }
    }
    out
}

pub(crate) fn body_roof_faces<'a>(bl: &'a Building, spec: &BodySpec<'_>) -> std::borrow::Cow<'a, [map::schema::RoofFace]> {
    if !spec.filter_faces {
        if spec.roof == "flat" && spec.part.is_some() {
            std::borrow::Cow::Borrowed(&[])
        } else {
            std::borrow::Cow::Borrowed(&bl.roof_faces)
        }
    } else if bl.roof_faces.is_empty() {
        std::borrow::Cow::Borrowed(&[])
    } else {
        let dz = spec.base - bl.base;
        std::borrow::Cow::Owned(
            bl.roof_faces
                .iter()
                .filter(|f| {
                    let n = f.ring.len();
                    if n < 3 {
                        return false;
                    }
                    let (mut sx, mut sy, mut zmin, mut zmax) = (0.0, 0.0, f64::INFINITY, f64::NEG_INFINITY);
                    for v in &f.ring {
                        sx += v[0];
                        sy += v[1];
                        zmin = zmin.min(v[2]);
                        zmax = zmax.max(v[2]);
                    }
                    let c = [sx / n as f64, sy / n as f64];
                    render_kit::plane::inside(&spec.rings, c)
                        && zmax <= spec.ridge + 2.0
                        && zmin >= spec.base - bl.base - 1.5
                })
                .map(|f| map::schema::RoofFace {
                    ring: f.ring.iter().map(|v| [v[0], v[1], v[2] - dz]).collect(),
                    source: f.source.clone(),
                    inferred: f.inferred,
                })
                .collect(),
        )
    }
}

pub(crate) fn building_foot(ground: Option<&Grid>, lift: Option<f64>, rings: &[Vec<Pt>]) -> f64 {
    match (ground, lift) {
        (Some(g), Some(z)) => {
            let mut lo = f64::INFINITY;
            for ring in rings {
                for w in ring.windows(2) {
                    let (a, c) = (w[0], w[1]);
                    let len = (c[0] - a[0]).hypot(c[1] - a[1]);
                    let n = (len / 2.0).ceil().max(1.0) as usize;
                    for k in 0..=n {
                        let f = k as f64 / n as f64;
                        lo = lo.min(g.at([a[0] + (c[0] - a[0]) * f, a[1] + (c[1] - a[1]) * f]));
                    }
                }
                if let Some(&p0) = ring.first() {
                    lo = lo.min(g.at(p0));
                }
            }
            if lo.is_finite() { (lo - z).min(0.0) - 0.45 } else { -0.45 }
        }
        _ => 0.0,
    }
}

pub fn roof_under(bl: &Building, d: &Defs) -> Option<Under> {
    inside::Under::of(bl, d)
}

pub const MATERIALS: &[&str] = &["wall", "plinth", "roof", "door", "glass", "glass/clear", "frame", "trim", "sign", "prop", "fabric", "foliage", "floor", "inner_wall", "stair"];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Walls {
    pub colour: BTreeMap<String, Rgb>,
    pub plinth: BTreeMap<String, Rgb>,
    pub finishes: Vec<String>,
    pub wear: Wear,
    pub structure: structure::Def,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wear {
    pub full_years: f64,
    pub rain_mm: f64,
}

impl Wear {
    pub fn of(&self, built: Option<i32>, year: Option<i64>, rain_mm: Option<f64>) -> f64 {
        match (built, year, rain_mm) {
            (Some(b), Some(y), Some(r)) => (((y - b as i64).max(0) as f64 / self.full_years) * (r / self.rain_mm)).clamp(0.0, 1.0),
            _ => 0.0,
        }
    }
}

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

pub(crate) fn look(stated: &[u8], table: &BTreeMap<String, Rgb>, material: &str) -> Rgb {
    match stated {
        [r, g, b] => [*r, *g, *b],
        _ => *table.get(material).unwrap_or(&table["unknown"]),
    }
}

pub fn pieces(map: &Map, ground: Option<&Grid>) -> Result<Vec<Piece>> {
    pieces_in(map, ground, None)
}

pub fn pieces_in(map: &Map, ground: Option<&Grid>, year: Option<i64>) -> Result<Vec<Piece>> {
    pieces_in_mode(map, ground, year, true, None)
}

pub fn exterior_pieces_in(map: &Map, ground: Option<&Grid>, year: Option<i64>) -> Result<Vec<Piece>> {
    pieces_in_mode(map, ground, year, false, None)
}

pub fn exterior_pieces_with_interiors(
    map: &Map,
    ground: Option<&Grid>,
    year: Option<i64>,
    glazed_buildings: &std::collections::BTreeSet<usize>,
) -> Result<Vec<Piece>> {
    pieces_in_mode(map, ground, year, false, Some(glazed_buildings))
}

pub fn interior_pieces_for(bl: &Building, it: &map::layers::Interior, ground: Option<&Grid>, d: &Defs) -> Result<Vec<Piece>> {
    let mut b = Builder::new(ground.cloned());
    let lift = match (ground, bl.ground) {
        (Some(_), None) => bail!("building {} has no ground on a map with terrain (fill/facade sets it)", bl.id),
        (_, g) => g,
    };
    b.stand(lift);
    let under = inside::Under::of(bl, d);
    interior::draw(&mut b, bl, it, d, under.as_ref());
    b.stand(None);
    Ok(b.finish())
}

fn pieces_in_mode(
    map: &Map,
    ground: Option<&Grid>,
    year: Option<i64>,
    include_interiors: bool,
    glazed_buildings: Option<&std::collections::BTreeSet<usize>>,
) -> Result<Vec<Piece>> {
    use rayon::prelude::*;
    let d = Defs::load()?;
    let rain = map.season.as_ref().and_then(|s| s.precip_mm);
    unknown(map, &d);
    let kit = element::load()?;
    let neighbours = occlude::Neighbours::new(&map.buildings, ground);
    let inside: BTreeMap<usize, &map::layers::Interior> = map.interiors.iter().map(|it| (it.building, it)).collect();
    let chunk_size = (map.buildings.len() / (rayon::current_num_threads() * 2).max(1)).clamp(8, 32);
    let batches: Vec<(Vec<Piece>, BTreeMap<String, usize>)> = map
        .buildings
        .par_chunks(chunk_size)
        .enumerate()
        .map(|(ci, slice)| -> Result<(Vec<Piece>, BTreeMap<String, usize>)> {
            let mut b = Builder::new(ground.cloned());
            let mut unknown_elements = BTreeMap::new();
            let base_idx = ci * chunk_size;
            for (k, bl) in slice.iter().enumerate() {
                let bi = base_idx + k;
                let lift = match (ground, bl.ground) {
                    (Some(_), None) => bail!("building {} has no ground on a map with terrain (fill/facade sets it)", bl.id),
                    (_, g) => g,
                };
                b.stand(lift);
                let foot = building_foot(ground, lift, &bl.rings);
                let int_opt = include_interiors.then(|| inside.get(&bi).copied()).flatten();
                let has_interior = int_opt.is_some()
                    || inside.contains_key(&bi)
                    || glazed_buildings.is_some_and(|set| set.contains(&bi));
                draw(&mut b, bi, bl, &d, foot, d.walls.wear.of(bl.year, year, rain), int_opt, has_interior, Some(&neighbours));
                let need_under = int_opt.is_some() || bl.elements.iter().any(|e| matches!(e.kind.as_str(), "gutter" | "downpipe"));
                let under = need_under.then(|| inside::Under::of(bl, &d)).flatten();
                element::draw(&mut b, bl, &d, under.as_ref(), &kit, &mut unknown_elements)?;
                drive::draw(&mut b, bl, &d.openings.drive);
                if let Some(it) = int_opt {
                    interior::draw(&mut b, bl, it, &d, under.as_ref());
                }
            }
            b.stand(None);
            Ok((b.finish(), unknown_elements))
        })
        .collect::<Result<_>>()?;
    let mut merged = Builder::new(None);
    let mut unknown_elements: BTreeMap<String, usize> = BTreeMap::new();
    for (pieces, unk_el) in batches {
        for p in pieces {
            merged.add(p);
        }
        for (k, v) in unk_el {
            *unknown_elements.entry(k).or_default() += v;
        }
    }
    if !unknown_elements.is_empty() {
        eprintln!("building elements with no row in defs/render/parts.toml, drawn as its unknown marker: {unknown_elements:?}");
    }
    Ok(merged.finish())
}

fn draw(b: &mut Builder, bi: usize, bl: &Building, d: &Defs, foot: f64, wear: f64, int_opt: Option<&map::layers::Interior>, has_interior: bool, neighbours: Option<&occlude::Neighbours>) {
    let overhang = bl.overhang.unwrap_or(0.0);
    let structure = structure::Kind::of(bl, &d.walls.structure);
    let floor = bl.floor.unwrap_or(0.0);
    let piers = bl.attrs.get("foundation").is_some_and(|f| f == "piers");
    let finish = bl.attrs.get("wall_finish").map_or("", String::as_str);
    let anchor = bl.rings.first().and_then(|r| r.first()).copied().unwrap_or([bl.id as f64, 0.0]);
    let b_ground = bl.ground.unwrap_or(0.0);
    let bodies = resolved_bodies(bl);
    for spec in bodies {
        let ops: Vec<_> = bl
            .openings
            .iter()
            .filter(|o| if spec.parent_openings { o.part.is_none() } else { o.part == spec.part })
            .collect();
        let faces = body_roof_faces(bl, &spec);
        let inside = if spec.part.is_none() {
            int_opt.is_some_and(|it| it.levels.iter().any(|l| !l.rooms.is_empty())) || (int_opt.is_none() && has_interior)
        } else {
            int_opt.is_some_and(|it| {
                it.levels.iter().any(|l| {
                    let lz0 = bl.base + l.z;
                    let lz1 = lz0 + l.height;
                    lz1 > spec.base + 0.2
                        && lz0 < spec.eave - 0.2
                        && l.rooms.iter().any(|r| {
                            r.rings
                                .first()
                                .and_then(|rr| rr.first())
                                .is_some_and(|q| render_kit::plane::inside(&spec.rings, *q))
                        })
                })
            })
        };
        let body = body::Body {
            bi,
            part: spec.part,
            ground: b_ground,
            neighbours,
            rings: &spec.rings,
            base: spec.base,
            eave: spec.eave,
            ridge: spec.ridge,
            roof: spec.roof,
            roof_dir: spec.roof_dir,
            roof_material: spec.roof_material,
            roof_colour: spec.roof_colour,
            wall_material: spec.wall_material,
            wall_colour: spec.wall_colour,
            wells: if spec.use_wells { &bl.wells } else { &[] },
            overhang,
            floor: if spec.grounded { floor } else { 0.0 },
            foot: if spec.grounded { foot } else { 0.0 },
            wear,
            inside,
            structure,
            piers: piers && spec.grounded,
            finish,
            faces: &faces,
            anchor,
        };
        body::draw(b, &body, &ops, d);
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use map::layers::{Element, Interior, Level, Room};
    use map::schema::Part;

    fn init_defs() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")));
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Pt> {
        vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]
    }

    fn clip_poly_2d(poly: Vec<[f64; 2]>, a: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
        if poly.is_empty() {
            return poly;
        }
        let ex = b[0] - a[0];
        let ey = b[1] - a[1];
        let inside = |p: [f64; 2]| ex * (p[1] - a[1]) - ey * (p[0] - a[0]) >= -1e-9;
        let intersect = |p: [f64; 2], q: [f64; 2]| -> [f64; 2] {
            let dp = ex * (p[1] - a[1]) - ey * (p[0] - a[0]);
            let dq = ex * (q[1] - a[1]) - ey * (q[0] - a[0]);
            let t = dp / (dp - dq);
            [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]
        };
        let mut out = Vec::new();
        let mut prev = *poly.last().unwrap();
        let mut prev_in = inside(prev);
        for &cur in &poly {
            let cur_in = inside(cur);
            if cur_in != prev_in {
                out.push(intersect(prev, cur));
            }
            if cur_in {
                out.push(cur);
            }
            prev = cur;
            prev_in = cur_in;
        }
        out
    }

    fn poly_area_2d(p: &[[f64; 2]]) -> f64 {
        if p.len() < 3 {
            return 0.0;
        }
        let mut a = 0.0;
        for i in 0..p.len() {
            let j = (i + 1) % p.len();
            a += p[i][0] * p[j][1] - p[j][0] * p[i][1];
        }
        (a * 0.5).abs()
    }

    fn tri_overlap_area_2d(mut a: [[f64; 2]; 3], mut b: [[f64; 2]; 3]) -> f64 {
        let orient = |t: &mut [[f64; 2]; 3]| {
            let cross = (t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[1][1] - t[0][1]) * (t[2][0] - t[0][0]);
            if cross < 0.0 {
                t.swap(1, 2);
            }
        };
        orient(&mut a);
        orient(&mut b);
        let mut poly = a.to_vec();
        for i in 0..3 {
            poly = clip_poly_2d(poly, b[i], b[(i + 1) % 3]);
            if poly.is_empty() {
                return 0.0;
            }
        }
        poly_area_2d(&poly)
    }

    fn max_coplanar_vertical_overlap(pieces: &[Piece]) -> f64 {
        let mut tris: Vec<([f64; 3], [f64; 3], [f64; 3], [f64; 3])> = Vec::new();
        for p in pieces {
            if p.material.starts_with("inner_wall/") {
                continue;
            }
            for ps in p.mesh.positions.chunks_exact(3) {
                let a = [ps[0][0] as f64, ps[0][1] as f64, ps[0][2] as f64];
                let b = [ps[1][0] as f64, ps[1][1] as f64, ps[1][2] as f64];
                let c = [ps[2][0] as f64, ps[2][1] as f64, ps[2][2] as f64];
                let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                let cr = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                let len = (cr[0] * cr[0] + cr[1] * cr[1] + cr[2] * cr[2]).sqrt();
                if len <= 1e-6 {
                    continue;
                }
                let n = [cr[0] / len, cr[1] / len, cr[2] / len];
                if n[2].abs() < 0.25 {
                    tris.push((a, b, c, n));
                }
            }
        }
        let mut worst = 0.0f64;
        for i in 0..tris.len() {
            let (a0, a1, a2, na) = tris[i];
            let da = na[0] * a0[0] + na[1] * a0[1] + na[2] * a0[2];
            let ux = if na[2].abs() < 0.9 { [-na[1], na[0], 0.0] } else { [1.0, 0.0, 0.0] };
            let ul = (ux[0] * ux[0] + ux[1] * ux[1] + ux[2] * ux[2]).sqrt();
            let u = [ux[0] / ul, ux[1] / ul, ux[2] / ul];
            let w = [na[1] * u[2] - na[2] * u[1], na[2] * u[0] - na[0] * u[2], na[0] * u[1] - na[1] * u[0]];
            let proj = |q: [f64; 3]| [q[0] * u[0] + q[1] * u[1] + q[2] * u[2], q[0] * w[0] + q[1] * w[1] + q[2] * w[2]];
            let pa = [proj(a0), proj(a1), proj(a2)];
            for j in (i + 1)..tris.len() {
                let (b0, b1, b2, nb) = tris[j];
                let dot = na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2];
                if dot < 0.999 {
                    continue;
                }
                let db = nb[0] * b0[0] + nb[1] * b0[1] + nb[2] * b0[2];
                if (da - db).abs() > 0.03 {
                    continue;
                }
                let pb = [proj(b0), proj(b1), proj(b2)];
                let area = tri_overlap_area_2d(pa, pb);
                worst = worst.max(area);
            }
        }
        worst
    }

    #[test]
    fn parts_augment_parent_hull_and_fill_vertical_gaps() {
        init_defs();
        let d = Defs::load().unwrap();
        let partial_hull = Building {
            id: 830,
            rings: vec![rect(0.0, 0.0, 20.0, 20.0)],
            base: 0.0,
            eave: 10.0,
            ridge: 10.0,
            roof: "flat".into(),
            parts: vec![Part {
                rings: vec![rect(0.0, 0.0, 4.0, 4.0)],
                base: 0.0,
                eave: 20.0,
                ridge: 20.0,
                roof: "flat".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let under = roof_under(&partial_hull, &d).expect("partial hull under");
        assert!((under.z([2.0, 2.0]).unwrap() - 20.0).abs() < 1e-3);
        assert!((under.z([12.0, 12.0]).unwrap() - 10.0).abs() < 1e-3);

        let gap_tower = Building {
            id: 237,
            rings: vec![rect(30.0, 0.0, 50.0, 20.0)],
            base: 0.0,
            eave: 100.0,
            ridge: 100.0,
            roof: "flat".into(),
            parts: vec![
                Part { rings: vec![rect(30.0, 0.0, 50.0, 20.0)], base: 0.0, eave: 24.0, ridge: 24.0, roof: "flat".into(), ..Default::default() },
                Part { rings: vec![rect(35.0, 5.0, 38.0, 8.0)], base: 82.0, eave: 86.0, ridge: 86.0, roof: "flat".into(), ..Default::default() },
                Part { rings: vec![rect(35.0, 5.0, 45.0, 15.0)], base: 86.0, eave: 100.0, ridge: 100.0, roof: "flat".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let map = Map { buildings: vec![partial_hull, gap_tower.clone()], ..Default::default() };
        let pcs = exterior_pieces_in(&map, None, None).unwrap();
        let has_uncovered_parent_roof = pcs.iter().any(|p| {
            p.material.starts_with("roof/")
                && p.mesh.positions.chunks_exact(3).any(|ps| {
                    let cx = (ps[0][0] + ps[1][0] + ps[2][0]) / 3.0;
                    let cy = (ps[0][1] + ps[1][1] + ps[2][1]) / 3.0;
                    let cz = (ps[0][2] + ps[1][2] + ps[2][2]) / 3.0;
                    cx > 6.0 && cx < 19.0 && cy > 6.0 && cy < 19.0 && (cz - 10.0).abs() < 0.05
                })
        });
        assert!(has_uncovered_parent_roof, "parent hull outside bl.parts must be rendered");
        let has_shaft_bridge = pcs.iter().any(|p| {
            p.material.starts_with("wall/")
                && p.mesh.positions.iter().any(|v| v[0] >= 34.9 && v[0] <= 45.1 && v[2] > 50.0 && v[2] < 82.5)
        });
        assert!(has_shaft_bridge, "missing vertical gap shaft [24..82] under upper part");
        let over_extruded_podium = pcs.iter().any(|p| p.mesh.positions.iter().any(|v| v[0] > 47.0 && v[2] > 30.0));
        assert!(!over_extruded_podium, "wide lower podium outer terrace should stay at 24m");
        assert!(max_coplanar_vertical_overlap(&pcs) <= 0.04);
    }

    #[test]
    fn sloped_roof_ceilings_cover_near_eaves_and_stacked_parts() {
        init_defs();
        let d = Defs::load().unwrap();
        let sloped = Building {
            id: 1,
            rings: vec![rect(0.0, 0.0, 10.0, 8.0)],
            base: 0.0,
            eave: 6.0,
            ridge: 10.0,
            roof: "gabled".into(),
            roof_dir: [1.0, 0.0],
            ..Default::default()
        };
        let it_sloped = Interior {
            building: 0,
            levels: vec![Level {
                kind: "attic".into(),
                z: 5.8,
                height: 3.2,
                outline: vec![rect(0.0, 0.0, 10.0, 8.0)],
                rooms: vec![Room { kind: "bedroom".into(), rings: vec![rect(0.0, 0.0, 10.0, 8.0)], floor: "wood".into(), unit: Some(0), filled_by: String::new() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut b = Builder::new(None);
        let under = roof_under(&sloped, &d);
        interior::draw(&mut b, &sloped, &it_sloped, &d, under.as_ref());
        let pcs = b.finish();
        let near_eave_ceiling = pcs.iter().any(|p| {
            p.material.starts_with("inner_wall")
                && p.mesh
                    .positions
                    .chunks_exact(3)
                    .zip(p.mesh.normals.chunks_exact(3))
                    .any(|(ps, ns)| {
                        ns[0][2] < -0.15
                            && ps.iter().any(|v| v[1] < 0.35 && v[2] >= 5.84)
                    })
        });
        assert!(near_eave_ceiling, "near-eave attic region where roof > lz + 0.06 must keep solid ceiling");

        let stacked = Building {
            id: 2,
            rings: vec![rect(0.0, 0.0, 12.0, 10.0)],
            base: 0.0,
            eave: 12.0,
            ridge: 12.0,
            roof: "flat".into(),
            parts: vec![
                Part { rings: vec![rect(0.0, 0.0, 12.0, 10.0)], base: 0.0, eave: 4.0, ridge: 4.0, roof: "flat".into(), ..Default::default() },
                Part { rings: vec![rect(0.0, 0.0, 6.0, 10.0)], base: 4.0, eave: 12.0, ridge: 12.0, roof: "flat".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let it_stacked = Interior {
            building: 0,
            levels: vec![Level {
                kind: "storey".into(),
                z: 8.5,
                height: 3.0,
                outline: vec![rect(0.0, 0.0, 6.0, 10.0)],
                rooms: vec![Room { kind: "living".into(), rings: vec![rect(0.0, 0.0, 6.0, 10.0)], floor: "wood".into(), unit: Some(0), filled_by: String::new() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut b2 = Builder::new(None);
        let under2 = roof_under(&stacked, &d);
        interior::draw(&mut b2, &stacked, &it_stacked, &d, under2.as_ref());
        let pcs2 = b2.finish();
        let has_upper_ceil = pcs2.iter().any(|p| {
            p.material.starts_with("inner_wall")
                && p.mesh.normals.chunks_exact(3).zip(p.mesh.positions.chunks_exact(3)).any(|(ns, ps)| {
                    let cx = (ps[0][0] + ps[1][0] + ps[2][0]) / 3.0;
                    ns[0][2] < -0.5 && cx < 5.5 && ps[0][2] > 11.0
                })
        });
        assert!(has_upper_ceil, "lower wide part must not punch hole in upper part ceiling");
    }

    #[test]
    fn party_walls_sloped_footings_decks_and_elements_deduplicate_coplanar_walls() {
        init_defs();
        let b_left = Building {
            id: 1,
            rings: vec![rect(0.0, 0.0, 5.0, 8.0)],
            base: 0.0,
            eave: 6.0,
            ridge: 6.0,
            roof: "flat".into(),
            ground: Some(0.0),
            elements: vec![
                Element { kind: "pilaster".into(), p: [0.0, 4.0], dir: [-1.0, 0.0], z: 0.0, size: [0.4, 0.2, 6.0], text: String::new(), colour: vec![], attrs: Default::default(), filled_by: String::new(), source: String::new() },
                Element { kind: "pilaster".into(), p: [0.0, 4.0], dir: [-1.0, 0.0], z: 0.0, size: [0.4, 0.2, 6.0], text: String::new(), colour: vec![], attrs: Default::default(), filled_by: String::new(), source: String::new() },
            ],
            ..Default::default()
        };
        let b_right = Building {
            id: 2,
            rings: vec![rect(5.0, 0.0, 10.0, 8.0)],
            base: 0.0,
            eave: 6.0,
            ridge: 6.0,
            roof: "flat".into(),
            ground: Some(0.0),
            ..Default::default()
        };
        let decks_short_edge = Building {
            id: 3,
            kind: "parking".into(),
            levels: 3.0,
            rings: vec![vec![[20.0, 0.0], [20.1, 0.0], [28.0, 0.0], [28.0, 8.0], [20.0, 8.0], [20.0, 0.0]]],
            base: 0.0,
            eave: 9.0,
            ridge: 9.0,
            roof: "flat".into(),
            ground: Some(0.0),
            ..Default::default()
        };
        let g = Grid {
            cell: 5.0,
            x0: 0.0,
            y0: 0.0,
            nx: 10,
            ny: 4,
            z: std::sync::Arc::from(vec![
                0.0, 0.0, 0.0, 0.0, -8.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0, -8.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0, -8.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                0.0, 0.0, 0.0, 0.0, -8.0, 0.0, 0.0, 0.0, 0.0, 0.0,
            ]),
        };
        let map = Map { buildings: vec![b_left, b_right, decks_short_edge], ..Default::default() };
        let pcs = exterior_pieces_in(&map, Some(&g), None).unwrap();
        let worst = max_coplanar_vertical_overlap(&pcs);
        assert!(worst <= 0.04, "unexpected coplanar vertical wall overlap area {worst}");
    }
}
