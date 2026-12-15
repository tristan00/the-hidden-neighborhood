//! Building parts (OSM `building:part`, Simple 3D Buildings): towers, wings, spires and setbacks
//! mapped inside a building's outline, each with its own base (`min_height`, `building:min_level`),
//! top (`height`, `building:levels`), roof shape and materials. A part belongs to the building whose
//! outline holds it. When a building has parts they are its volume and its own outline is not
//! (Simple 3D Buildings: "When a building has any building:part=* areas, the building outline is not
//! considered for 3D rendering"); the outline that no part covers (the scheme asks parts to fill the
//! outline, mappers often leave the low main body unmapped) stays a part with the building's own
//! heights, so no mapped volume is lost.
//!
//! A part's top is its stated height first: parts are small and share walls with taller parts, and
//! the lidar's cells along a shared wall mix both roofs (a 4 m wing beside a 20 m block measures 18 m
//! in San Jose), so a measured top only stands in where no height is stated, and a disagreement is
//! logged. The lidar samples leave out the smaller parts overlapping the measured one (a tower on or
//! through its podium). Then the stated storeys at the building class's storey height; else the building's own
//! heights, marked inferred.

use crate::building::Def as BDef;
use crate::{building_height, roof};
use map::claims::{matches, Claim};
use map::gx;
use map::schema::Part;
use observe::world::World;
use anyhow::Result;
use geo::{Area, BoundingRect, InteriorPoint, Intersects, MultiPolygon};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// a part's roof shape when none is stated
    unstated_roof: String,
    /// the outline's uncovered remainder: strips narrower than twice this (m) are where two sources'
    /// outlines disagree, not building
    remainder_open: f64,
}

/// whether a part claim is the same element as a building claim (directly or merged into it)
fn own_element(b: &Claim, c: &Claim) -> bool {
    b.key() == c.key() || b.attrs.get("also_from").and_then(|v| v.as_array()).is_some_and(|v| v.iter().any(|k| k.as_str() == Some(&c.key())))
}

/// the height raster building_height measures in (lidar, else a surface-minus-terrain model), when
/// the place has one
type Lidar = Option<building_height::Height>;

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_part")?;
    let bd: BDef = w.def("building")?;
    let mut rd: roof::Def = w.def("roof")?;
    roof::place_pitch(w, &mut rd);
    let hd: building_height::Def = w.def("building_height")?;
    let fd: observe::fuse::FuseDef = map::defs::load("fusion")?;
    let claims: Vec<Claim> = w.facts.get("building_part").to_vec();
    if claims.is_empty() {
        return Ok(());
    }
    let lidar: Lidar = building_height::height_raster(w, &hd).ok();
    // each part to the building whose outline it overlaps most (a raised part may overhang the
    // outline: a balcony, an upper floor over the street)
    use rayon::prelude::*;
    let boxes: Vec<Option<geo::Rect>> = w.bld.iter().map(|b| b.poly.bounding_rect()).collect();
    enum Match {
        Skip,
        SelfElem,
        Part(usize, Claim, MultiPolygon),
        Orphan(String),
    }
    let matched: Vec<Match> = claims
        .into_par_iter()
        .map(|c| {
            let Some(a) = c.area().map(|a| gx::clean(a.clone())) else { return Match::Skip };
            let (Some(p), Some(ab)) = (a.interior_point(), a.bounding_rect()) else { return Match::Skip };
            let holder = (0..w.bld.len())
                .filter(|&i| boxes[i].is_some_and(|r| r.intersects(&ab)))
                .map(|i| (i, gx::inter(&w.bld[i].poly, &a).unsigned_area()))
                .filter(|(_, o)| *o > gx::gd().sliver_area)
                .max_by(|x, y| x.1.total_cmp(&y.1))
                .map(|(i, _)| i);
            match holder {
                Some(i) if own_element(&w.bld[i].claim, &c) => Match::SelfElem,
                Some(i) => Match::Part(i, c, a),
                None if w.in_bounds(p.0) => Match::Orphan(c.key()),
                None => Match::Skip,
            }
        })
        .collect();
    let mut by: Vec<Vec<(Claim, MultiPolygon)>> = vec![vec![]; w.bld.len()];
    let mut orphans: Vec<String> = vec![];
    let mut selves = 0;
    for m in matched {
        match m {
            Match::Skip => {}
            Match::SelfElem => selves += 1,
            Match::Part(i, c, a) => by[i].push((c, a)),
            Match::Orphan(k) => orphans.push(k),
        }
    }
    struct BldPartOut {
        i: usize,
        out: Vec<Part>,
        conflicts_log: Vec<String>,
        measured: usize,
        stated: usize,
        from_levels: usize,
        inherited: usize,
        conflicts: usize,
        dropped: usize,
        roof_guess: usize,
        levels_guess: usize,
        base_guess: usize,
        rest: usize,
    }
    let built: Vec<Option<BldPartOut>> = by
        .into_par_iter()
        .enumerate()
        .map(|(i, parts)| {
            if parts.is_empty() {
                return None;
            }
            let parent = &w.bld[i].b;
            let k = bd.class.get(&parent.class).unwrap_or(&bd.class["other"]);
            let inherits = |attr: &str| parent.inferred.iter().any(|x| x == attr);
            let bases: Vec<(f64, bool)> = parts
                .iter()
                .map(|(c, _)| match (c.f("min_height").filter(|h| *h >= 0.0), c.f("min_level").filter(|l| *l > 0.0)) {
                    (Some(h), _) => (h, false),
                    (None, Some(l)) => (k.plinth + l * k.floor_height, true),
                    (None, None) => (0.0, false),
                })
                .collect();
            let part_areas: Vec<f64> = parts.iter().map(|(_, a)| a.unsigned_area()).collect();
            let part_bbs: Vec<Option<geo::Rect>> = parts.iter().map(|(_, a)| a.bounding_rect()).collect();
            let parent_area = w.bld[i].poly.unsigned_area();
            let mut out: Vec<Part> = vec![];
            let mut conflicts_log: Vec<String> = vec![];
            let (mut measured, mut stated, mut from_levels, mut inherited, mut conflicts, mut dropped) = (0, 0, 0, 0, 0, 0);
            let (mut roof_guess, mut levels_guess, mut base_guess, mut rest) = (0, 0, 0, 0);
            for (j, (c, a)) in parts.iter().enumerate() {
                let (base, base_inferred) = bases[j];
                let mut inferred: Vec<String> = vec![];
                if base_inferred {
                    inferred.push("base".into());
                    base_guess += 1;
                }
                let area = part_areas[j];
                let bb_j = part_bbs[j];
                let on_it: Vec<MultiPolygon> = parts
                    .iter()
                    .enumerate()
                    .filter(|(o, (_, b))| *o != j && part_areas[*o] < area && bb_j.zip(part_bbs[*o]).is_some_and(|(x, y)| x.intersects(&y)) && b.intersects(a))
                    .map(|(_, (_, b))| b.clone())
                    .collect();
                let exposed = if on_it.is_empty() { a.clone() } else { gx::minus(a, &gx::union_all(&on_it)) };
                let whole = area.min(parent_area) / area.max(parent_area).max(f64::MIN_POSITIVE) >= fd.part_ratio;
                let took_roof = whole && !inherits("roof") && c.s("roof_shape").is_none();
                let shape = match c.s("roof_shape") {
                    Some(s) => s.to_lowercase(),
                    None if took_roof => parent.roof.clone(),
                    None => {
                        inferred.push("roof".into());
                        roof_guess += 1;
                        d.unstated_roof.clone()
                    }
                };
                let (_, axis, _, half_short) = gx::obb(a).unwrap_or((gx::P { x: 0.0, y: 0.0 }, gx::P { x: 1.0, y: 0.0 }, 0.0, 0.0));
                let roof_h = if !matches(Some(&shape), &rd.sloped) {
                    0.0
                } else if took_roof && c.f("roof_height").is_none() && c.f("roof_levels").is_none() {
                    parent.ridge - parent.eave
                } else if let Some(h) = c.f("roof_height").filter(|h| *h > 0.0) {
                    h
                } else if let Some(l) = c.f("roof_levels").filter(|l| *l > 0.0) {
                    l * rd.level_height
                } else {
                    inferred.push("roof_height".into());
                    crate::roof::wing_half_width(a, half_short, rd.width_step, rd.width_cells) * rd.pitch.to_radians().tan()
                };
                let valid = |x: &f64| *x >= bd.height_valid[0] && *x <= bd.height_valid[1];
                let lidar_top = lidar.as_ref().and_then(|h| building_height::top_in(h, &exposed, &hd));
                let stated_top = c.f("height").filter(valid);
                if let (Some(m), Some(s)) = (lidar_top, stated_top) {
                    if (m - s).abs() > hd.conflict_m {
                        conflicts_log.push(format!("building part {}: height {:.1} m stated, {:.1} m measured in {} (stated kept)", c.key(), s, m, lidar.as_ref().map_or("", |h| h.src.as_str())));
                        conflicts += 1;
                    }
                }
                let stated_levels = c.f("levels").filter(|l| *l >= bd.levels_valid[0] && *l <= bd.levels_valid[1]);
                let plinth = if base > 0.0 { 0.0 } else { k.plinth };
                let (eave, ridge) = match (stated_top, lidar_top, stated_levels) {
                    (Some(top), _, _) | (None, Some(top), _) => {
                        if stated_top.is_some() {
                            stated += 1;
                        } else {
                            measured += 1;
                        }
                        ((top - roof_h).max(base), top)
                    }
                    (None, None, Some(l)) => {
                        from_levels += 1;
                        inferred.push("height".into());
                        let e = base + plinth + l * k.floor_height;
                        (e, e + roof_h)
                    }
                    (None, None, None) => {
                        inherited += 1;
                        inferred.push("height".into());
                        (parent.eave.max(base), parent.eave.max(base) + roof_h)
                    }
                };
                if ridge <= base {
                    conflicts_log.push(format!("building part {}: top {:.1} m at or below its base {:.1} m (left out)", c.key(), ridge, base));
                    dropped += 1;
                    continue;
                }
                let levels = match stated_levels {
                    Some(l) => l,
                    None => {
                        inferred.push("levels".into());
                        levels_guess += 1;
                        ((eave - base - plinth) / k.floor_height).round().max(1.0)
                    }
                };
                let roof_dir = match c.f("roof_direction") {
                    Some(deg) => [deg.to_radians().sin(), deg.to_radians().cos()],
                    None if took_roof => parent.roof_dir,
                    None => [axis.x, axis.y],
                };
                let wall_material = match c.s("wall_material") {
                    Some(m) => m.to_lowercase(),
                    None => {
                        if inherits("wall_material") {
                            inferred.push("wall_material".into());
                        }
                        parent.wall_material.clone()
                    }
                };
                let roof_material = match c.s("roof_material") {
                    Some(m) => m.to_lowercase(),
                    None => match roof::inherit_material(&rd, &parent.class, &shape, &parent.roof_material) {
                        Some(m) => {
                            inferred.push("roof_material".into());
                            m
                        }
                        None => {
                            if inherits("roof_material") {
                                inferred.push("roof_material".into());
                            }
                            parent.roof_material.clone()
                        }
                    },
                };
                let wall_colour = c.s("colour").and_then(map::colour::parse).map(|c| c.to_vec()).unwrap_or_else(|| parent.wall_colour.clone());
                let roof_colour = c.s("roof_colour").and_then(map::colour::parse).map(|c| c.to_vec()).unwrap_or_else(|| parent.roof_colour.clone());
                out.push(Part { rings: gx::rings_of(a), base, eave, ridge, levels, roof: shape, roof_dir, roof_material, roof_colour, wall_material, wall_colour, source: c.key(), inferred });
            }
            if out.is_empty() {
                return Some(BldPartOut { i, out, conflicts_log, measured, stated, from_levels, inherited, conflicts, dropped, roof_guess, levels_guess, base_guess, rest });
            }
            let covered = gx::union_all(&parts.iter().map(|(_, a)| a.clone()).collect::<Vec<_>>());
            let left = gx::clean(gx::open(&gx::minus(&w.bld[i].poly, &covered), d.remainder_open));
            if left.unsigned_area() > gx::gd().sliver_area {
                let roof_h = parent.ridge - parent.eave;
                let mut inferred: Vec<String> = parent.inferred.iter().filter(|x| ["height", "levels", "roof", "roof_height", "wall_material", "roof_material"].contains(&x.as_str())).cloned().collect();
                let (eave, ridge) = match lidar.as_ref().and_then(|h| building_height::top_in(h, &left, &hd)) {
                    Some(top) => {
                        inferred.retain(|x| x != "height");
                        ((parent.base + top - roof_h).max(parent.base), parent.base + top)
                    }
                    None => (parent.eave, parent.ridge),
                };
                if ridge > parent.base {
                    rest += 1;
                    out.push(Part { rings: gx::rings_of(&left), base: parent.base, eave, ridge, levels: parent.levels, roof: parent.roof.clone(), roof_dir: parent.roof_dir, roof_material: parent.roof_material.clone(), roof_colour: parent.roof_colour.clone(), wall_material: parent.wall_material.clone(), wall_colour: parent.wall_colour.clone(), source: "outline".into(), inferred });
                }
            }
            Some(BldPartOut { i, out, conflicts_log, measured, stated, from_levels, inherited, conflicts, dropped, roof_guess, levels_guess, base_guess, rest })
        })
        .collect();
    let (mut n_parts, mut n_bld, mut rest) = (0, 0, 0);
    let (mut measured, mut stated, mut from_levels, mut inherited, mut conflicts, mut dropped) = (0, 0, 0, 0, 0, 0);
    let (mut roof_guess, mut levels_guess, mut base_guess) = (0, 0, 0);
    for b in built.into_iter().flatten() {
        w.ledger.conflicts.extend(b.conflicts_log);
        measured += b.measured;
        stated += b.stated;
        from_levels += b.from_levels;
        inherited += b.inherited;
        conflicts += b.conflicts;
        dropped += b.dropped;
        roof_guess += b.roof_guess;
        levels_guess += b.levels_guess;
        base_guess += b.base_guess;
        rest += b.rest;
        if !b.out.is_empty() {
            n_parts += b.out.iter().filter(|p| p.source != "outline").count();
            n_bld += 1;
            w.bld[b.i].b.parts = b.out;
        }
    }
    w.ledger.observe("building parts", n_parts);
    w.ledger.observe("building parts that are the building's own outline (one element tagged as both; drawn as the building)", selves);
    w.ledger.observe("buildings drawn as their parts", n_bld);
    w.ledger.observe(&format!("building part tops measured in {}", lidar.as_ref().map_or("", |h| h.src.as_str())), measured);
    w.ledger.observe("building part heights stated", stated);
    w.ledger.observe("stated building part heights the lidar disagrees with", conflicts);
    w.ledger.observe("building parts with no volume (top at or below the base), left out", dropped);
    w.ledger.infer("building part heights from stated storeys", from_levels);
    w.ledger.infer("building part heights taken from the building", inherited);
    w.ledger.infer("building part bases from the stated lowest storey", base_guess);
    w.ledger.infer("building part storeys", levels_guess);
    w.ledger.infer("building part roof shapes", roof_guess);
    w.ledger.infer("building outline left uncovered by its parts, drawn with the building's heights", rest);
    if !orphans.is_empty() {
        w.ledger.gap("building parts outside every building outline (not drawn)", format!("{} parts: {:?}", orphans.len(), map::ledger::examples(orphans.iter())));
    }
    Ok(())
}
