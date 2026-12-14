//! Buildings and roofs: footprints clear of carriageways and of each other; roof heights in order,
//! materials that fit the roof's form, a ridge direction where the form has a ridge.

use super::scene::{pts, Scene};
use super::{Check, Def};
use map::claims::matches;
use map::gx;
use geo::{Area, BooleanOps};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BuildingsDef {
    /// roof forms with no slope
    pub flat_roofs: String,
    /// roof forms whose ridge runs one way (the map gives its direction)
    pub ridge_roofs: String,
    /// roof materials that shed water only on a slope
    pub slope_materials: String,
    /// the lowest clear height (m) of a storey people live in
    pub min_storey: f64,
    /// the inferred attributes that size a building's storeys
    pub sized_by: String,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    vec![clear_of_carriageways(s, d), no_overlap(s, d), roof_heights(s, d), storeys(s, d), roof_materials(s, d), ridge_direction(s, d)]
}

/// buildings clear of carriageways: the failure names the street whose carriageway covers it and
/// whether its width was stated or inferred
fn clear_of_carriageways(s: &Scene, d: &Def) -> Check {
    let c = &d.common;
    let mut k = Check::new("buildings clear of carriageways", format!("hard: more than {} m² on a carriageway", c.overlap_area));
    for (bi, b) in s.map.buildings.iter().enumerate() {
        let poly = &s.bpolys[bi];
        k.tested += 1;
        let over = poly.intersection(&gx::parts_near(&s.carriage, poly)).unsigned_area();
        if over > c.overlap_area {
            let by = s.map.streets.iter().filter(|t| !t.bridge && t.lanes > 0).map(|t| (poly.intersection(&gx::strip(&pts(&t.line), t.half[0], t.half[1])).unsigned_area(), t)).max_by(|a, b| a.0.total_cmp(&b.0));
            let st = by.map(|(_, t)| format!(" (street {} {} '{}', carriageway {:.1}+{:.1} m, {})", t.id, t.class, t.name, t.half[0], t.half[1], if t.inferred.iter().any(|x| x == "width") { "width inferred" } else { "width stated" })).unwrap_or_default();
            k.failed.push(format!("building {} ({}) {:.1} m² on a carriageway{st}", b.id, b.class, over));
        }
    }
    k
}

/// footprints never overlap: one building per spot
fn no_overlap(s: &Scene, d: &Def) -> Check {
    let c = &d.common;
    let mut k = Check::new("buildings do not overlap", format!("hard: two footprints sharing more than {} m²", c.overlap_area));
    let bp = &s.bpolys;
    for i in 0..bp.len() {
        k.tested += 1;
        let bi = geo::BoundingRect::bounding_rect(&bp[i]);
        for j in i + 1..bp.len() {
            let (Some(a), Some(b)) = (bi, geo::BoundingRect::bounding_rect(&bp[j])) else { continue };
            if a.max().x < b.min().x || b.max().x < a.min().x || a.max().y < b.min().y || b.max().y < a.min().y {
                continue;
            }
            let o = bp[i].intersection(&bp[j]).unsigned_area();
            if o > c.overlap_area {
                k.failed.push(format!("buildings {} and {} share {:.1} m²", s.map.buildings[i].id, s.map.buildings[j].id, o));
            }
        }
    }
    k
}

/// one roofed volume: the building's own (when it has no parts) and each part
struct Volume<'a> {
    what: String,
    base: f64,
    eave: f64,
    ridge: f64,
    roof: &'a str,
    material: &'a str,
    dir: [f64; 2],
}

fn volumes<'a>(s: &Scene<'a>) -> Vec<Volume<'a>> {
    let mut out = vec![];
    for b in &s.map.buildings {
        if b.parts.is_empty() {
            out.push(Volume { what: format!("building {} ({})", b.id, b.class), base: b.base, eave: b.eave, ridge: b.ridge, roof: &b.roof, material: &b.roof_material, dir: b.roof_dir });
        }
        for (i, p) in b.parts.iter().enumerate() {
            out.push(Volume { what: format!("building {} part {i} ({})", b.id, p.source), base: p.base, eave: p.eave, ridge: p.ridge, roof: &p.roof, material: &p.roof_material, dir: p.roof_dir });
        }
    }
    out
}

/// heights in order: base under eave, eave at or under ridge; a flat roof's ridge is its eave, a
/// sloped roof's ridge stands above its eave (never clamped: a ridge equal to the eave on a gabled
/// roof is a lost roof height)
fn roof_heights(s: &Scene, d: &Def) -> Check {
    let flat = &d.buildings.flat_roofs;
    let mut k = Check::new("roof heights in order", format!("hard: base above eave, eave above ridge, a flat roof ({flat}) with ridge above eave, a sloped roof with ridge at eave"));
    // heights are written to the map's decimals: one unit of the last decimal is equal
    let e = 1.0 / map::units::decimal_scale(gx::gd().decimals);
    for v in volumes(s) {
        k.tested += 1;
        let is_flat = matches(Some(v.roof), flat);
        let fault = if v.base > v.eave + e {
            Some("base above eave")
        } else if v.eave > v.ridge + e {
            Some("eave above ridge")
        } else if is_flat && v.ridge > v.eave + e {
            Some("flat roof with ridge above eave")
        } else if !is_flat && !v.roof.is_empty() && v.ridge <= v.eave + e {
            Some("sloped roof with ridge at eave")
        } else {
            None
        };
        if let Some(f) = fault {
            k.failed.push(format!("{}: {f} ({} roof, base {:.2}, eave {:.2}, ridge {:.2})", v.what, v.roof, v.base, v.eave, v.ridge));
        }
    }
    k
}

/// a home's storeys under its eave are each at least a habitable room's height. A height or storey
/// count the builder inferred fails; two sources that disagree are flagged
fn storeys(s: &Scene, d: &Def) -> Check {
    let b = &d.buildings;
    let mut k = Check::new("home storeys at least a room high", format!("hard (height or storeys inferred) / soft (both from sources): a home whose eave over its base, shared among its storeys, is under {} m a storey", b.min_storey));
    for x in s.map.buildings.iter().filter(|x| matches(Some(&x.class), &d.common.home_classes) && x.parts.is_empty()) {
        k.tested += 1;
        let per = (x.eave - x.base) / x.levels.max(1.0);
        if per < b.min_storey {
            let txt = format!("building {} ({}): eave {:.2} m over {} storeys, {:.2} m a storey", x.id, x.class, x.eave - x.base, x.levels, per);
            if x.inferred.iter().any(|a| b.sized_by.split('|').any(|f| f == a)) { k.failed.push(txt) } else { k.flagged.push(txt) }
        }
    }
    k
}

/// a roof material that sheds water only on a slope is not on a flat roof
fn roof_materials(s: &Scene, d: &Def) -> Check {
    let b = &d.buildings;
    let mut k = Check::new("roof materials fit the roof form", format!("hard: {} on a flat roof ({})", b.slope_materials, b.flat_roofs));
    for v in volumes(s) {
        k.tested += 1;
        if matches(Some(v.roof), &b.flat_roofs) && matches(Some(v.material), &b.slope_materials) {
            k.failed.push(format!("{}: {} on a {} roof", v.what, v.material, v.roof));
        }
    }
    k
}

/// a roof whose ridge runs one way has that way
fn ridge_direction(s: &Scene, d: &Def) -> Check {
    let b = &d.buildings;
    let mut k = Check::new("ridged roofs have a ridge direction", format!("hard: a {} roof with no ridge direction", b.ridge_roofs));
    for v in volumes(s).into_iter().filter(|v| matches(Some(v.roof), &b.ridge_roofs)) {
        k.tested += 1;
        if v.dir[0] == 0.0 && v.dir[1] == 0.0 {
            k.failed.push(format!("{}: {} roof with no ridge direction", v.what, v.roof));
        }
    }
    k
}
