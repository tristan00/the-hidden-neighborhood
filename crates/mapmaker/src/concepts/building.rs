//! Buildings: footprints from every building source (fused), classed by their own type, or by the
//! land use they stand on when untyped. Storeys, heights and wall materials come from the
//! building's own attributes first, then from values measured around the place; every guess is
//! marked on the building.

use crate::core::claims::{matches, Claim};
use crate::core::gx;
use crate::core::map::{Building, Business};
use crate::core::world::{Bld, World};
use anyhow::Result;
use geo::{Area, Contains, InteriorPoint, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(default)]
    when: BTreeMap<String, String>,
    /// land use the footprint stands on (from land-use areas), when untyped
    #[serde(default)]
    zone: Option<String>,
    #[serde(default)]
    area: Option<[f64; 2]>,
    /// kinds of mapped places standing inside the footprint (a shop, a place of worship)
    #[serde(default)]
    holds: Option<String>,
    class: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Class {
    pub levels: f64,
    pub floor_height: f64,
    pub plinth: f64,
    pub wall_material: String,
    /// a lot's main building may be of this class
    pub main: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub rule: Vec<Rule>,
    pub class: BTreeMap<String, Class>,
    pub min_area: f64,
    pub levels_valid: [f64; 2],
    pub height_valid: [f64; 2],
    /// shop and office points inside a building give it a shop front
    pub shop_kinds: String,
    /// a stated start date's year: its first four-digit number, when inside this range
    pub year_valid: [i32; 2],
}

/// the year in a start date ("1905", "1900-01-01Z", "~1890", "1890..1900": the first four-digit
/// number), when it lies in the valid range
pub fn year_of(v: &str, valid: [i32; 2]) -> Option<i32> {
    let b = v.as_bytes();
    (0..b.len().saturating_sub(3))
        .find(|&i| b[i..i + 4].iter().all(u8::is_ascii_digit) && (i == 0 || !b[i - 1].is_ascii_digit()) && b.get(i + 4).is_none_or(|c| !c.is_ascii_digit()))
        .and_then(|i| v[i..i + 4].parse().ok())
        .filter(|y| *y >= valid[0] && *y <= valid[1])
}

/// what the building's sources state about it beyond its shape: year built, use, dwellings,
/// storeys below ground and in the roof
fn record(b: &mut Building, c: &Claim, d: &Def) {
    b.year = c.s("start_date").and_then(|v| year_of(v, d.year_valid));
    b.use_ = c.s("use").map(|s| s.to_lowercase()).unwrap_or_default();
    b.units = c.f("units").filter(|u| *u >= 0.0 && u.fract() == 0.0).map(|u| u as u32);
    b.levels_underground = c.f("levels_underground").filter(|l| *l >= 0.0);
    b.roof_levels = c.f("roof_levels").filter(|l| *l >= 0.0);
}

fn zone_of(w: &World, b: &geo::MultiPolygon) -> Option<String> {
    let p = b.interior_point()?;
    w.facts.get("landuse").iter().filter(|c| c.area().is_some_and(|a| a.contains(&p))).filter_map(|c| c.s("use").map(String::from)).next()
}

pub fn apply_class(b: &mut Bld, d: &Def, class: &str, why: &str) {
    let k = d.class.get(class).cloned().unwrap_or_else(|| d.class["other"].clone());
    let c = &b.claim;
    b.b.class = class.to_string();
    b.b.inferred.retain(|x| x != "levels" && x != "height" && x != "wall_material");
    let levels = c.f("levels").filter(|x| *x >= d.levels_valid[0] && *x <= d.levels_valid[1]);
    let lv = levels.unwrap_or_else(|| {
        b.b.inferred.push("levels".into());
        k.levels
    });
    b.b.levels = lv;
    b.b.base = c.f("min_height").unwrap_or(0.0);
    let valid = |x: &f64| *x >= d.height_valid[0] && *x <= d.height_valid[1];
    let eave = match (c.f("height").filter(valid), c.f("eave_height").filter(valid)) {
        // a stated height is the top; the roof concept takes its own height off it
        (Some(h), _) => b.b.base + h,
        // a stated eave height (the walls' top) is where the roof starts
        (None, Some(h)) => b.b.base + h,
        (None, None) => {
            b.b.inferred.push("height".into());
            b.b.base + k.plinth + lv * k.floor_height
        }
    };
    b.b.eave = eave;
    b.b.ridge = eave;
    b.b.wall_material = match c.s("wall_material") {
        Some(m) => m.to_lowercase(),
        None => {
            b.b.inferred.push("wall_material".into());
            k.wall_material.clone()
        }
    };
    b.b.wall_colour = c.s("colour").and_then(crate::core::colour::parse).map(|c| c.to_vec()).unwrap_or_default();
    if !why.is_empty() {
        b.b.inferred.push(format!("class: {why}"));
    }
}

/// a later change of class (after heights, roofs and storeys are set): only the values still guessed
/// from the old class are guessed again from the new one; stated and measured ones are kept, and a
/// roof keeps its height above the walls
pub fn reclass(b: &mut Bld, d: &Def, rd: &super::roof::Def, learnt: &std::collections::BTreeMap<String, String>, class: &str, why: &str) {
    let k = d.class.get(class).cloned().unwrap_or_else(|| d.class["other"].clone());
    let guessed = |b: &Bld, n: &str| b.b.inferred.iter().any(|x| x == n);
    b.b.class = class.to_string();
    if guessed(b, "levels") {
        b.b.levels = k.levels;
    }
    if guessed(b, "height") {
        let roof_h = b.b.ridge - b.b.eave;
        b.b.eave = b.b.base + k.plinth + b.b.levels * k.floor_height;
        b.b.ridge = b.b.eave + roof_h;
    }
    if guessed(b, "wall_material") {
        b.b.wall_material = k.wall_material.clone();
    }
    if guessed(b, "roof") {
        let half_short = gx::obb(&b.poly).map(|(.., h)| h).unwrap_or(0.0);
        b.b.roof = super::roof::guess_shape(rd, learnt, class, half_short);
        if guessed(b, "roof_height") || b.b.ridge == b.b.eave {
            let roof_h = if matches(Some(&b.b.roof), &rd.sloped) { super::roof::guess_height(rd, half_short) } else { 0.0 };
            if !guessed(b, "roof_height") && roof_h > 0.0 {
                b.b.inferred.push("roof_height".into());
            }
            b.b.ridge = b.b.eave + roof_h;
        }
    }
    if guessed(b, "roof_material") {
        b.b.roof_material = super::roof::class_material(rd, class);
    }
    b.b.inferred.push(format!("class: {why}"));
}

/// a building from a claim with an area: classed by its own type, the land use under it, its size
pub fn make(w: &World, d: &Def, c: Claim) -> Option<Bld> {
    let a = gx::clean(c.area()?.clone());
    let area = a.unsigned_area();
    if area < d.min_area {
        return None;
    }
    let zone = zone_of(w, &a);
    let inside = |kinds: &str| w.facts.kinds().filter(|(k, _)| matches(Some(k), kinds)).flat_map(|(_, v)| v.iter()).filter(|c| c.point().is_some_and(|p| a.contains(&geo::Point(p)))).collect::<Vec<_>>();
    let class = d
        .rule
        .iter()
        .find(|r| {
            r.when.iter().all(|(k, p)| matches(c.s(k), p))
                && r.zone.as_ref().is_none_or(|z| matches(zone.as_deref(), z))
                && r.area.is_none_or(|[lo, hi]| area >= lo && area < hi)
                && r.holds.as_ref().is_none_or(|k| !inside(k).is_empty())
        })
        .map(|r| r.class.clone())
        .unwrap_or_else(|| "other".into());
    let shops = inside(&d.shop_kinds);
    let mut business: Vec<Business> = shops.iter().filter_map(|s| Some(Business { name: s.s("name")?.to_string(), category: s.s("type").unwrap_or("").to_string(), source: s.source.clone() })).collect();
    business.sort_by(|a, b| (&a.name, &a.category).cmp(&(&b.name, &b.category)));
    business.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    let mut b = Bld {
        b: Building { fid: c.key(), kind: c.s("type").unwrap_or("yes").to_string(), rings: gx::rings_of(&a), shop: !shops.is_empty(), business, ..Default::default() },
        poly: a,
        claim: c,
    };
    apply_class(&mut b, d, &class, "");
    record(&mut b.b, &b.claim, d);
    Some(b)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building")?;
    let mut claims: Vec<Claim> = w.facts.get("building").to_vec();
    // one spot holds one building: where two distinct footprints overlap (outline error), the
    // higher-priority source keeps the overlap and the other's outline yields
    claims.sort_by(|a, b| b.priority.cmp(&a.priority));
    let mut kept: Vec<geo::MultiPolygon> = vec![];
    let mut trimmed = 0;
    for c in claims.iter_mut() {
        let Some(a) = c.area().cloned() else { continue };
        let bb = geo::BoundingRect::bounding_rect(&a);
        let near: Vec<&geo::MultiPolygon> = kept
            .iter()
            .filter(|k| match (bb, geo::BoundingRect::bounding_rect(*k)) {
                (Some(x), Some(y)) => !(x.max().x < y.min().x || y.max().x < x.min().x || x.max().y < y.min().y || y.max().y < x.min().y),
                _ => false,
            })
            .collect();
        let mut a2 = a.clone();
        for k in near {
            if a2.intersects(k) {
                a2 = geo::BooleanOps::difference(&a2, k);
            }
        }
        if (a2.unsigned_area() - a.unsigned_area()).abs() > gx::gd().sliver_area {
            trimmed += 1;
            c.geom = crate::core::claims::Geom::Area(a2.clone());
        }
        kept.push(a2);
    }
    w.ledger.infer("building outlines trimmed where a better source's footprint overlaps them", trimmed);
    let mut out = vec![];
    for c in claims {
        if let Some(b) = make(w, &d, c) {
            out.push(b);
        }
    }
    w.ledger.infer("building storeys", out.iter().filter(|b| b.b.inferred.iter().any(|x| x == "levels")).count());
    w.ledger.observe("building wall colours stated", out.iter().filter(|b| !b.b.wall_colour.is_empty()).count());
    let unknown = out.iter().filter(|b| b.b.wall_material == "unknown").count();
    if unknown > 0 {
        w.ledger.gap("building wall materials", format!("{unknown} buildings: no source states their material here or nearby"));
    }
    w.ledger.observe("building wall materials stated", out.iter().filter(|b| !b.b.inferred.iter().any(|x| x == "wall_material")).count());
    // codes a source's code table does not name (sources/*.json "codes")
    for attr in ["wall_material", "roof_material", "type"] {
        let key = format!("{attr}_unread");
        let codes: Vec<String> = out.iter().filter_map(|b| b.claim.attrs.get(&key).map(|v| v.to_string())).collect();
        if !codes.is_empty() {
            w.ledger.gap(&format!("building {attr} codes no code table names"), format!("{} buildings: {:?}", codes.len(), crate::core::ledger::examples(codes.iter())));
        }
    }
    let unread: Vec<String> = out.iter().filter(|b| b.b.wall_colour.is_empty()).filter_map(|b| b.claim.s("colour").map(String::from)).collect();
    if !unread.is_empty() {
        w.ledger.gap("building wall colours stated in a form not read (defs/colours.toml)", format!("{} buildings: {:?}", unread.len(), crate::core::ledger::examples(unread.iter())));
    }
    w.ledger.infer("building wall materials", out.iter().filter(|b| b.b.inferred.iter().any(|x| x == "wall_material")).count());
    w.ledger.observe("buildings with a stated year built", out.iter().filter(|b| b.b.year.is_some()).count());
    w.ledger.observe("buildings with a stated use", out.iter().filter(|b| !b.b.use_.is_empty()).count());
    w.ledger.observe("buildings with a stated dwelling count", out.iter().filter(|b| b.b.units.is_some()).count());
    w.ledger.observe("buildings with stated storeys below ground", out.iter().filter(|b| b.b.levels_underground.is_some()).count());
    w.ledger.observe("buildings with stated storeys in the roof", out.iter().filter(|b| b.b.roof_levels.is_some()).count());
    let unread: Vec<String> = out.iter().filter(|b| b.b.year.is_none()).filter_map(|b| b.claim.s("start_date").map(String::from)).collect();
    if !unread.is_empty() {
        w.ledger.gap("building start dates stated in a form not read as a year", format!("{} buildings: {:?}", unread.len(), crate::core::ledger::examples(unread.iter())));
    }
    w.ledger.observe("buildings", out.len());
    w.bld = out;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn start_dates_read_as_years() {
        let v = [1000, 2100];
        assert_eq!(super::year_of("1905", v), Some(1905));
        assert_eq!(super::year_of("1900-01-01Z", v), Some(1900));
        assert_eq!(super::year_of("~1890", v), Some(1890));
        assert_eq!(super::year_of("1890..1900", v), Some(1890));
        assert_eq!(super::year_of("C19", v), None);
        assert_eq!(super::year_of("12345", v), None);
        assert_eq!(super::year_of("0950", v), None);
    }
}
