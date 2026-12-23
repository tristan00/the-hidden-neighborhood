use crate::building::{self, year_of};
use map::claims::Claim;
use observe::world::World;
use anyhow::Result;
use geo::{Area, BoundingRect, Contains, Intersects};
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    record_attrs: Vec<String>,
    parcel_kind: String,
    on_parcel: f64,
    wall_words: Vec<(String, String)>,
    roof_words: Vec<(String, String)>,
}

pub fn coded(text: &str, words: &[(String, String)]) -> Option<String> {
    let t = text.to_lowercase();
    words.iter().find(|(w, _)| t.contains(&w.to_lowercase())).map(|(_, m)| m.clone())
}

fn val_str(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(x) => Some(x.to_string()),
        _ => None,
    }
}

fn claim_year(c: &Claim, keys: &[&str], valid: [i32; 2]) -> Option<i32> {
    keys.iter().find_map(|k| {
        c.s(k)
            .and_then(|v| year_of(v, valid))
            .or_else(|| c.f(k).filter(|y| y.fract() == 0.0).map(|y| y as i32).filter(|y| *y >= valid[0] && *y <= valid[1]))
    })
}

fn estimated_use_contradicts(class: &str, use_: &str) -> bool {
    match class {
        "industrial" | "commercial" | "civic" | "outbuilding" => use_ == "residential",
        "house" | "apartments" => use_ == "non_residential",
        _ => false,
    }
}

fn own(b: &mut map::area::ObservedBuilding, c: &Claim, d: &Def, bd: &building::Def, conflicts: &mut Vec<String>) {
    b.year = claim_year(c, &["start_date"], bd.year_valid);
    if b.year.is_some() {
        b.attr_sources.insert("year".into(), c.source.clone());
    }
    let raw_use = c.s("use").map(|s| s.to_lowercase()).unwrap_or_default();
    b.use_ = if !raw_use.is_empty() && is_estimated(c, "use") && estimated_use_contradicts(b.class.as_deref().unwrap_or(""), &raw_use) {
        conflicts.push(format!("building {}: estimated use {:?} ignored for class {:?}", c.key(), raw_use, b.class));
        None
    } else if raw_use.is_empty() {
        None
    } else {
        b.attr_sources.insert("use".into(), c.source.clone());
        Some(raw_use)
    };
    b.units = c.f("units").filter(|u| *u >= 0.0 && u.fract() == 0.0).map(|u| u as u32);
    if b.units.is_some() {
        b.attr_sources.insert("units".into(), c.source.clone());
    }
    b.levels_underground = c.f("levels_underground").filter(|l| *l >= 0.0);
    b.roof_levels = c.f("roof_levels").filter(|l| *l >= 0.0);
    for k in ["built_form", "gsi_class", "storeys_total"] {
        if let Some(v) = c.attrs.get(k).and_then(val_str) {
            b.record.insert(k.into(), v);
        }
    }
    for k in &d.record_attrs {
        if let Some(v) = c.attrs.get(k).and_then(val_str) {
            b.record.insert(k.clone(), v);
        }
    }
}

fn parcel_str<'a>(p: &'a Claim, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| p.s(k))
}

fn parcel_num(p: &Claim, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| p.f(k))
}

fn parcel_val(p: &Claim, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| p.attrs.get(*k).and_then(val_str))
}

fn is_estimated(c: &Claim, key: &str) -> bool {
    c.attrs.get("estimated").and_then(|v| v.as_array()).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(key)))
}

const PARCEL_DIRECT_KEYS: &[&str] = &[
    "year_built", "building_start_date",
    "stories", "building_levels",
    "units", "building_units",
    "wall_material", "building_wall_material", "exterior_wall", "ext_wall", "wall_type", "cladding",
    "roof_material", "building_roof_material",
    "roof_shape", "building_roof_shape",
    "building_garage_spaces", "building_living_area",
    "garages_detached", "carports",
    "foundation",
];

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("record")?;
    let bd: building::Def = w.def("building")?;
    for b in w.bld.iter_mut() {
        let c = b.claim.clone();
        own(&mut b.b, &c, &d, &bd, &mut w.ledger.conflicts);
    }
    let unread: Vec<String> = w.bld.iter().filter(|b| b.b.year.is_none()).filter_map(|b| b.claim.attrs.get("start_date").and_then(val_str)).collect();
    if !unread.is_empty() {
        w.ledger.gap("building start dates stated in a form not read as a year", format!("{} buildings: {:?}", unread.len(), map::ledger::examples(unread.iter())));
    }
    let parcels: Vec<Claim> = w.facts.get(&d.parcel_kind).iter().filter(|c| c.area().is_some()).cloned().collect();
    let boxes: Vec<Option<geo::Rect>> = w.bld.iter().map(|b| b.poly.bounding_rect()).collect();
    let areas: Vec<f64> = w.bld.iter().map(|b| b.poly.unsigned_area()).collect();
    let (mut joined, mut years, mut storeys, mut units, mut walls, mut roofs, mut facts) = (0, 0, 0, 0, 0, 0, 0);
    let mut unread_walls: Vec<String> = vec![];
    let mut with_record = 0;
    for p in &parcels {
        let a = p.area().unwrap();
        let has = |k: &str| p.attrs.contains_key(k);
        let carries = PARCEL_DIRECT_KEYS.iter().any(|k| has(k))
            || d.record_attrs.iter().any(|k| has(k) || has(&format!("building_{k}")));
        if !carries {
            continue;
        }
        with_record += 1;
        let Some(pb) = a.bounding_rect() else { continue };
        let main = (0..w.bld.len())
            .filter(|&i| boxes[i].is_some_and(|r| r.intersects(&pb)))
            .filter(|&i| w.bld[i].b.class.as_deref().is_none_or(|cl| bd.class.get(cl).is_some_and(|k| k.main)))
            .filter(|&i| map::gx::inter(&w.bld[i].poly, a).unsigned_area() >= d.on_parcel * areas[i])
            .max_by(|&x, &y| areas[x].total_cmp(&areas[y]));
        let Some(i) = main else { continue };
        joined += 1;
        let b = &mut w.bld[i];
        b.b.record.insert("parcel".into(), p.key());
        if b.b.year.is_none() || is_estimated(&b.claim, "start_date") {
            if let Some(y) = claim_year(p, &["year_built", "building_start_date"], bd.year_valid) {
                b.b.year = Some(y);
                years += 1;
            }
        }
        if b.b.units.is_none() || is_estimated(&b.claim, "units") {
            if let Some(u) = parcel_num(p, &["units", "building_units"]).filter(|u| *u > 0.0 && u.fract() == 0.0) {
                b.b.units = Some(u as u32);
                units += 1;
            }
        }
        for k in &d.record_attrs {
            if b.b.record.contains_key(k) && !is_estimated(&b.claim, k) {
                continue;
            }
            let prefixed = format!("building_{k}");
            let alias = match k.as_str() {
                "garage_cars" => Some("building_garage_spaces"),
                "floor_area" => Some("building_living_area"),
                _ => None,
            };
            let v = match alias {
                Some(al) => parcel_val(p, &[k.as_str(), prefixed.as_str(), al]),
                None => parcel_val(p, &[k.as_str(), prefixed.as_str()]),
            };
            if let Some(v) = v {
                b.b.record.insert(k.clone(), v);
                facts += 1;
            }
        }
        if !b.b.record.contains_key("garage") {
            if let Some(gd) = parcel_num(p, &["garages_detached"]).filter(|n| *n > 0.0) {
                b.b.record.insert("garage".into(), "detached".into());
                b.b.record.entry("garage_cars".into()).or_insert_with(|| (gd.round() as u32).to_string());
                facts += 1;
            } else if parcel_num(p, &["carports"]).is_some_and(|n| n > 0.0) {
                b.b.record.insert("garage".into(), "carport".into());
                facts += 1;
            }
        }
        let mut again = false;
        if b.claim.f("levels").is_none() || is_estimated(&b.claim, "levels") {
            if let Some(l) = parcel_num(p, &["stories", "building_levels"]).filter(|l| *l >= bd.levels_valid[0] && *l <= bd.levels_valid[1]) {
                b.claim.attrs.insert("levels".into(), json!(l));
                storeys += 1;
                again = true;
            }
        }
        if b.claim.s("wall_material").is_none() {
            if let Some(t) = parcel_str(p, &["wall_material", "building_wall_material", "exterior_wall", "ext_wall", "wall_type", "cladding"]) {
                match coded(t, &d.wall_words).or_else(|| crate::walls::normalize_wall_tag(t)) {
                    Some(m) => {
                        b.claim.attrs.insert("wall_material".into(), json!(m));
                        walls += 1;
                        again = true;
                    }
                    None => unread_walls.push(t.to_string()),
                }
            }
        }
        if b.claim.s("roof_material").is_none() {
            if let Some(m) = parcel_str(p, &["roof_material", "building_roof_material"]).and_then(|t| coded(t, &d.roof_words).or_else(|| crate::walls::normalize_roof_tag(t))) {
                b.claim.attrs.insert("roof_material".into(), json!(m));
                roofs += 1;
            }
        }
        if b.claim.s("roof_shape").is_none() {
            if let Some(rs) = parcel_str(p, &["roof_shape", "building_roof_shape"]) {
                b.claim.attrs.insert("roof_shape".into(), json!(rs));
            }
        }
        if again {
            building::apply_observed(b, &bd, None);
        }
    }
    if parcels.is_empty() {
        w.ledger.gap("parcel records joined to buildings", format!("no {} claims here", d.parcel_kind));
    } else if with_record == 0 {
        w.ledger.gap("parcel records joined to buildings", format!("{} parcels, none carrying a year, storeys, dwellings, materials or record facts", parcels.len()));
    }
    if !unread_walls.is_empty() {
        w.ledger.gap("parcel wall materials no word in defs/concepts/record.toml names", format!("{} parcels: {:?}", unread_walls.len(), map::ledger::examples(unread_walls.iter())));
    }
    w.ledger.observe("parcel records joined to the parcel's main building", joined);
    w.ledger.observe("building years built from the parcel's record", years);
    w.ledger.observe("building storeys from the parcel's record", storeys);
    w.ledger.observe("building dwelling counts from the parcel's record", units);
    w.ledger.observe("building wall materials from the parcel's record", walls);
    w.ledger.observe("building roof materials from the parcel's record", roofs);
    w.ledger.observe("building record facts (style, frame, garage, ...) from the parcel's record", facts);
    let addresses = w.addresses(true);
    let mut addr_units = 0;
    if !addresses.is_empty() {
        for (b, bb) in w.bld.iter_mut().zip(&boxes) {
            if b.b.units.is_some() {
                continue;
            }
            let Some(r) = bb else { continue };
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            for (p, key) in &addresses {
                if p.x >= r.min().x && p.x <= r.max().x && p.y >= r.min().y && p.y <= r.max().y && b.poly.contains(&geo::Point(*p)) {
                    seen.insert(key.as_str());
                }
            }
            if seen.len() >= 2 {
                b.b.units = Some(seen.len() as u32);
                addr_units += 1;
            }
        }
    }
    w.ledger.observe("building dwelling counts from distinct mapped addresses inside the footprint", addr_units);
    w.ledger.observe("buildings with a stated year built", w.bld.iter().filter(|b| b.b.year.is_some()).count());
    w.ledger.observe("buildings with a stated use", w.bld.iter().filter(|b| b.b.use_.is_some()).count());
    w.ledger.observe("buildings with a stated dwelling count", w.bld.iter().filter(|b| b.b.units.is_some()).count());
    w.ledger.observe("buildings with stated storeys below ground", w.bld.iter().filter(|b| b.b.levels_underground.is_some()).count());
    w.ledger.observe("buildings with stated storeys in the roof", w.bld.iter().filter(|b| b.b.roof_levels.is_some()).count());
    w.ledger.observe("buildings with record facts (style, frame, garage, historic, ...)", w.bld.iter().filter(|b| b.b.record.keys().any(|k| k != "parcel")).count());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::Geom;

    #[test]
    fn parcel_prefixed_cama_helpers_read_building_attributes() {
        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert("building_start_date".into(), json!("1964"));
        attrs.insert("building_levels".into(), json!(2.0));
        attrs.insert("building_bedrooms".into(), json!(3));
        attrs.insert("building_living_area".into(), json!(142.5));
        let p = Claim {
            source: "cama".into(),
            unit: "cama".into(),
            fid: "1".into(),
            kind: "parcel".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs,
            priority: 45,
            attrs_only: false,
        };
        assert_eq!(parcel_str(&p, &["year_built", "building_start_date"]), Some("1964"));
        assert_eq!(parcel_num(&p, &["stories", "building_levels"]), Some(2.0));
        assert_eq!(parcel_val(&p, &["bedrooms", "building_bedrooms"]).as_deref(), Some("3"));
        assert_eq!(parcel_val(&p, &["floor_area", "building_floor_area", "building_living_area"]).as_deref(), Some("142.5"));
    }

    #[test]
    fn claim_year_reads_both_string_and_numeric_start_date() {
        let mk = |v: serde_json::Value| Claim {
            source: "bdnb".into(),
            unit: "bdnb".into(),
            fid: "1".into(),
            kind: "building".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: [("start_date".into(), v)].into(),
            priority: 40,
            attrs_only: false,
        };
        assert_eq!(claim_year(&mk(json!(1939)), &["start_date"], [1600, 2030]), Some(1939));
        assert_eq!(claim_year(&mk(json!(1939.0)), &["start_date"], [1600, 2030]), Some(1939));
        assert_eq!(claim_year(&mk(json!("1964-05")), &["start_date"], [1600, 2030]), Some(1964));
        assert_eq!(claim_year(&mk(json!(0)), &["start_date"], [1600, 2030]), None);
    }

    #[test]
    fn is_estimated_flags_only_listed_keys() {
        let c = Claim {
            source: "nsi".into(),
            unit: "nsi".into(),
            fid: "1".into(),
            kind: "building".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: [("estimated".into(), json!(["start_date", "floor_area"]))].into(),
            priority: 40,
            attrs_only: false,
        };
        assert!(is_estimated(&c, "start_date"));
        assert!(is_estimated(&c, "floor_area"));
        assert!(!is_estimated(&c, "levels"));
    }

    #[test]
    fn estimated_use_contradicting_class_is_rejected() {
        assert!(estimated_use_contradicts("industrial", "residential"));
        assert!(estimated_use_contradicts("commercial", "residential"));
        assert!(estimated_use_contradicts("outbuilding", "residential"));
        assert!(estimated_use_contradicts("house", "non_residential"));
        assert!(!estimated_use_contradicts("house", "residential"));
        assert!(!estimated_use_contradicts("commercial", "non_residential"));
        assert!(!estimated_use_contradicts("other", "residential"));
    }
}
