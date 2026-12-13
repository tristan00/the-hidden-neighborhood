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

use crate::concepts::building::Def as BDef;
use crate::concepts::{building_height, roof};
use crate::core::claims::{matches, Claim};
use crate::core::gx;
use crate::core::map::Part;
use crate::core::world::World;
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
    let rd: roof::Def = w.def("roof")?;
    let hd: building_height::Def = w.def("building_height")?;
    let fd: crate::core::fuse::FuseDef = crate::core::defs::load("fusion")?;
    let claims: Vec<Claim> = w.facts.get("building_part").to_vec();
    if claims.is_empty() {
        return Ok(());
    }
    let lidar: Lidar = building_height::height_raster(w, &hd).ok();
    // each part to the building whose outline it overlaps most (a raised part may overhang the
    // outline: a balcony, an upper floor over the street)
    let boxes: Vec<Option<geo::Rect>> = w.bld.iter().map(|b| b.poly.bounding_rect()).collect();
    let mut by: Vec<Vec<(Claim, MultiPolygon)>> = vec![vec![]; w.bld.len()];
    let mut orphans: Vec<String> = vec![];
    let mut selves = 0;
    for c in claims {
        let Some(a) = c.area().map(|a| gx::clean(a.clone())) else { continue };
        let (Some(p), Some(ab)) = (a.interior_point(), a.bounding_rect()) else { continue };
        let holder = (0..w.bld.len())
            .filter(|&i| boxes[i].is_some_and(|r| r.intersects(&ab)))
            .map(|i| (i, gx::inter(&w.bld[i].poly, &a).unsigned_area()))
            .filter(|(_, o)| *o > gx::gd().sliver_area)
            .max_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(i, _)| i);
        match holder {
            // an element mapped as both the building and a part of it is the building itself
            Some(i) if own_element(&w.bld[i].claim, &c) => selves += 1,
            Some(i) => by[i].push((c, a)),
            None if w.in_bounds(p.0) => orphans.push(c.key()),
            None => {}
        }
    }
    let (mut n_parts, mut n_bld, mut rest) = (0, 0, 0);
    let (mut measured, mut stated, mut from_levels, mut inherited, mut conflicts, mut dropped) = (0, 0, 0, 0, 0, 0);
    let (mut roof_guess, mut levels_guess, mut base_guess) = (0, 0, 0);
    for (i, parts) in by.into_iter().enumerate() {
        if parts.is_empty() {
            continue;
        }
        let parent = w.bld[i].b.clone();
        let k = bd.class.get(&parent.class).unwrap_or(&bd.class["other"]).clone();
        let inherits = |attr: &str| parent.inferred.iter().any(|x| x == attr);
        // bases first (a part's base comes from its own tags only)
        let bases: Vec<(f64, bool)> = parts
            .iter()
            .map(|(c, _)| match (c.f("min_height").filter(|h| *h >= 0.0), c.f("min_level").filter(|l| *l > 0.0)) {
                (Some(h), _) => (h, false),
                (None, Some(l)) => (k.plinth + l * k.floor_height, true),
                (None, None) => (0.0, false),
            })
            .collect();
        let mut out: Vec<Part> = vec![];
        for (j, (c, a)) in parts.iter().enumerate() {
            let (base, base_inferred) = bases[j];
            let mut inferred: Vec<String> = vec![];
            if base_inferred {
                inferred.push("base".into());
                base_guess += 1;
            }
            // the smaller parts overlapping this one stand on it or rise through it (a tower on or in
            // its podium): their roofs are not this part's
            let area = a.unsigned_area();
            let on_it: Vec<MultiPolygon> = parts.iter().enumerate().filter(|(o, (_, b))| *o != j && b.unsigned_area() < area && b.intersects(a)).map(|(_, (_, b))| b.clone()).collect();
            let exposed = if on_it.is_empty() { a.clone() } else { gx::minus(a, &gx::union_all(&on_it)) };
            // a part outlining the whole building (fusion's same-extent rule) that states no roof
            // shape has the building's, when that is stated or measured
            let whole = a.unsigned_area().min(w.bld[i].poly.unsigned_area()) / a.unsigned_area().max(w.bld[i].poly.unsigned_area()).max(f64::MIN_POSITIVE) >= fd.part_ratio;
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
            } else if let Some(h) = c.f("roof_height") {
                h
            } else if let Some(l) = c.f("roof_levels") {
                l * rd.level_height
            } else {
                inferred.push("roof_height".into());
                half_short * rd.pitch.to_radians().tan()
            };
            let valid = |x: &f64| *x >= bd.height_valid[0] && *x <= bd.height_valid[1];
            let lidar_top = lidar.as_ref().and_then(|h| building_height::top_in(h, &exposed, &hd));
            let stated_top = c.f("height").filter(valid);
            if let (Some(m), Some(s)) = (lidar_top, stated_top) {
                if (m - s).abs() > hd.conflict_m {
                    w.ledger.conflicts.push(format!("building part {}: height {:.1} m stated, {:.1} m measured in {} (stated kept)", c.key(), s, m, lidar.as_ref().map_or("", |h| h.src.as_str())));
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
                // a top at or under the base: no volume to draw (logged, not repaired)
                w.ledger.conflicts.push(format!("building part {}: top {:.1} m at or below its base {:.1} m (left out)", c.key(), ridge, base));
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
                None => {
                    if inherits("roof_material") {
                        inferred.push("roof_material".into());
                    }
                    parent.roof_material.clone()
                }
            };
            let wall_colour = c.s("colour").and_then(crate::core::colour::parse).map(|c| c.to_vec()).unwrap_or_else(|| parent.wall_colour.clone());
            let roof_colour = c.s("roof_colour").and_then(crate::core::colour::parse).map(|c| c.to_vec()).unwrap_or_else(|| parent.roof_colour.clone());
            out.push(Part { rings: gx::rings_of(a), base, eave, ridge, levels, roof: shape, roof_dir, roof_material, roof_colour, wall_material, wall_colour, source: c.key(), inferred });
        }
        if out.is_empty() {
            continue;
        }
        // the outline no part covers keeps the building's own heights (measured there when it can be)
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
        n_parts += out.iter().filter(|p| p.source != "outline").count();
        n_bld += 1;
        w.bld[i].b.parts = out;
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
        w.ledger.gap("building parts outside every building outline (not drawn)", format!("{} parts: {:?}", orphans.len(), crate::core::ledger::examples(orphans.iter())));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::core::claims::{ByKind, Claim, Geom};
    use crate::core::defs;
    use crate::core::ledger::Ledger;
    use crate::core::world::{Place, World};
    use geo::{Coord, LineString, MultiPolygon, Polygon};
    use serde_json::{json, Value};

    fn rect(kind: &str, fid: &str, x0: f64, y0: f64, x1: f64, y1: f64, attrs: &[(&str, Value)]) -> Claim {
        let r = vec![Coord { x: x0, y: y0 }, Coord { x: x1, y: y0 }, Coord { x: x1, y: y1 }, Coord { x: x0, y: y1 }, Coord { x: x0, y: y0 }];
        Claim {
            source: "test".into(),
            unit: format!("test-{kind}"),
            fid: fid.into(),
            kind: kind.into(),
            geom: Geom::Area(MultiPolygon::new(vec![Polygon::new(LineString::new(r), vec![])])),
            attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
            priority: 0,
            attrs_only: false,
        }
    }

    /// a church: a nave part, a spire part standing on a base, the outline's rest uncovered; the
    /// building's own year and dwellings reach its record
    #[test]
    fn parts_keep_their_own_heights_and_the_rest_keeps_the_buildings() {
        defs::init(&defs::test_root());
        let facts = vec![
            rect("building", "b", 0.0, 0.0, 30.0, 12.0, &[("type", json!("church")), ("height", json!(14.0)), ("start_date", json!("~1872")), ("units", json!(0))]),
            rect("building_part", "nave", 0.0, 0.0, 20.0, 12.0, &[("height", json!(14.0)), ("roof_shape", json!("gabled")), ("roof_height", json!(5.0))]),
            rect("building_part", "spire", 24.0, 2.0, 30.0, 10.0, &[("min_height", json!(6.0)), ("height", json!(40.0)), ("roof_shape", json!("pyramidal")), ("roof_height", json!(22.0))]),
            rect("building_part", "stray", 60.0, 60.0, 70.0, 70.0, &[("height", json!(9.0))]),
        ];
        let place = Place { lat: 45.0, lon: 3.0, half: 100.0, label: "test".into() };
        let mut w = World::new(place, ByKind::new(facts), vec![], Ledger::default());
        for c in ["building", "roof", "building_part"] {
            crate::concepts::run(c, &mut w).unwrap();
        }
        let b = &w.bld[0].b;
        assert_eq!(b.year, Some(1872));
        assert_eq!(b.units, Some(0));
        assert_eq!(b.parts.len(), 3, "{:?}", b.parts.iter().map(|p| &p.source).collect::<Vec<_>>());
        let part = |s: &str| b.parts.iter().find(|p| p.source == s).unwrap();
        let nave = part("test:nave");
        assert_eq!((nave.base, nave.eave, nave.ridge, nave.roof.as_str()), (0.0, 9.0, 14.0, "gabled"));
        let spire = part("test:spire");
        assert_eq!((spire.base, spire.eave, spire.ridge, spire.roof.as_str()), (6.0, 18.0, 40.0, "pyramidal"));
        assert!(spire.inferred.iter().all(|x| x != "height"));
        // the 4 m strip between nave and spire no part covers keeps the building's own heights (the
        // 2 m strips beside the spire are narrower than the opening and go; the opening rounds corners)
        let rest = part("outline");
        let a = geo::Area::unsigned_area(&crate::core::gx::poly_of(&rest.rings));
        assert!(a > 36.0 && a <= 48.5, "rest {a} m2");
        assert!(rest.rings.iter().flatten().all(|p| p[0] > 19.9 && p[0] < 24.1), "{:?}", rest.rings);
        assert_eq!(rest.ridge, b.ridge);
        assert!(w.ledger.gaps.keys().any(|k| k.starts_with("building parts outside")));
    }
}
