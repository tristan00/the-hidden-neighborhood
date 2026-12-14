//! Records: what sources state about a building beyond its shape. The building's own claim first
//! (year built, use, dwellings, storeys below ground and in the roof, and the record facts that have
//! no field of their own: style, frame, garage, historic, ...). Then the parcel's record (an
//! assessor's or cadastre's table joined to the parcel's polygon): it belongs to the parcel's main
//! building (the largest of a class a lot's main building may be, standing mostly on the parcel), and
//! fills what the building's own sources leave unstated: year built, storeys, dwellings, wall and roof
//! material (free text read through the code tables in `defs/concepts/record.toml`), style, garage.
//! A recorded storey count or wall material is observed: the building's guessed heights and wall are
//! derived again from it.

use crate::building::{self, apply_class, year_of};
use map::claims::Claim;
use observe::world::World;
use anyhow::Result;
use geo::{Area, BoundingRect, Intersects};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// record facts copied to `Building.record` when a source states them
    record_attrs: Vec<String>,
    /// the claim kind carrying a parcel's record
    parcel_kind: String,
    /// a building is on a parcel when at least this share of its footprint lies in it
    on_parcel: f64,
    /// free-text wall and roof fields read as materials: [word, material], the first word found in
    /// the text (any case) names it
    wall_words: Vec<(String, String)>,
    roof_words: Vec<(String, String)>,
}

/// the material a record's free-text field names (the first listed word it contains), if any
pub fn coded(text: &str, words: &[(String, String)]) -> Option<String> {
    let t = text.to_lowercase();
    words.iter().find(|(w, _)| t.contains(&w.to_lowercase())).map(|(_, m)| m.clone())
}

/// the building's own claim: year built, use, dwellings, storeys below ground and in the roof, record facts
fn own(b: &mut map::schema::Building, c: &Claim, d: &Def, bd: &building::Def) {
    b.year = c.s("start_date").and_then(|v| year_of(v, bd.year_valid));
    b.use_ = c.s("use").map(|s| s.to_lowercase()).unwrap_or_default();
    b.units = c.f("units").filter(|u| *u >= 0.0 && u.fract() == 0.0).map(|u| u as u32);
    b.levels_underground = c.f("levels_underground").filter(|l| *l >= 0.0);
    b.roof_levels = c.f("roof_levels").filter(|l| *l >= 0.0);
    for k in &d.record_attrs {
        if let Some(v) = c.attrs.get(k).and_then(|v| match v {
            serde_json::Value::String(s) if !s.is_empty() => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            serde_json::Value::Bool(x) => Some(x.to_string()),
            _ => None,
        }) {
            b.record.insert(k.clone(), v);
        }
    }
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("record")?;
    let bd: building::Def = w.def("building")?;
    for b in w.bld.iter_mut() {
        let c = b.claim.clone();
        own(&mut b.b, &c, &d, &bd);
    }
    let unread: Vec<String> = w.bld.iter().filter(|b| b.b.year.is_none()).filter_map(|b| b.claim.s("start_date").map(String::from)).collect();
    if !unread.is_empty() {
        w.ledger.gap("building start dates stated in a form not read as a year", format!("{} buildings: {:?}", unread.len(), map::ledger::examples(unread.iter())));
    }
    // the parcels' records, each to its main building
    let parcels: Vec<Claim> = w.facts.get(&d.parcel_kind).iter().filter(|c| c.area().is_some()).cloned().collect();
    let boxes: Vec<Option<geo::Rect>> = w.bld.iter().map(|b| b.poly.bounding_rect()).collect();
    let areas: Vec<f64> = w.bld.iter().map(|b| b.poly.unsigned_area()).collect();
    let (mut joined, mut years, mut storeys, mut units, mut walls, mut roofs, mut facts) = (0, 0, 0, 0, 0, 0, 0);
    let mut unread_walls: Vec<String> = vec![];
    let mut with_record = 0;
    for p in &parcels {
        let a = p.area().unwrap();
        let has = |k: &str| p.attrs.contains_key(k);
        let carries = ["year_built", "stories", "units", "wall_material", "roof_material"].iter().any(|k| has(k)) || d.record_attrs.iter().any(|k| has(k));
        if !carries {
            continue;
        }
        with_record += 1;
        let Some(pb) = a.bounding_rect() else { continue };
        let main = (0..w.bld.len())
            .filter(|&i| boxes[i].is_some_and(|r| r.intersects(&pb)))
            .filter(|&i| bd.class.get(&w.bld[i].b.class).is_some_and(|k| k.main))
            .filter(|&i| map::gx::inter(&w.bld[i].poly, a).unsigned_area() >= d.on_parcel * areas[i])
            .max_by(|&x, &y| areas[x].total_cmp(&areas[y]));
        let Some(i) = main else { continue };
        joined += 1;
        let b = &mut w.bld[i];
        b.b.record.insert("parcel".into(), p.key());
        if b.b.year.is_none() {
            if let Some(y) = p.s("year_built").and_then(|v| year_of(v, bd.year_valid)).or_else(|| p.f("year_built").map(|y| y as i32).filter(|y| *y >= bd.year_valid[0] && *y <= bd.year_valid[1])) {
                b.b.year = Some(y);
                years += 1;
            }
        }
        if b.b.units.is_none() {
            if let Some(u) = p.f("units").filter(|u| *u > 0.0 && u.fract() == 0.0) {
                b.b.units = Some(u as u32);
                units += 1;
            }
        }
        for k in &d.record_attrs {
            if let (false, Some(v)) = (b.b.record.contains_key(k), p.s(k)) {
                b.b.record.insert(k.clone(), v.to_string());
                facts += 1;
            }
        }
        // stated storeys and materials go on the building's claim, and its guessed values are
        // derived again from them
        let mut again = false;
        if b.claim.f("levels").is_none() {
            if let Some(l) = p.f("stories").filter(|l| *l >= bd.levels_valid[0] && *l <= bd.levels_valid[1]) {
                b.claim.attrs.insert("levels".into(), json!(l));
                storeys += 1;
                again = true;
            }
        }
        if b.claim.s("wall_material").is_none() {
            if let Some(t) = p.s("wall_material") {
                match coded(t, &d.wall_words) {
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
            if let Some(m) = p.s("roof_material").and_then(|t| coded(t, &d.roof_words)) {
                b.claim.attrs.insert("roof_material".into(), json!(m));
                roofs += 1;
            }
        }
        if again {
            let class = b.b.class.clone();
            let keep: Vec<String> = b.b.inferred.iter().filter(|x| x.starts_with("class")).cloned().collect();
            apply_class(b, &bd, &class, "");
            for k in keep {
                if !b.b.inferred.contains(&k) {
                    b.b.inferred.push(k);
                }
            }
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
    w.ledger.observe("buildings with a stated year built", w.bld.iter().filter(|b| b.b.year.is_some()).count());
    w.ledger.observe("buildings with a stated use", w.bld.iter().filter(|b| !b.b.use_.is_empty()).count());
    w.ledger.observe("buildings with a stated dwelling count", w.bld.iter().filter(|b| b.b.units.is_some()).count());
    w.ledger.observe("buildings with stated storeys below ground", w.bld.iter().filter(|b| b.b.levels_underground.is_some()).count());
    w.ledger.observe("buildings with stated storeys in the roof", w.bld.iter().filter(|b| b.b.roof_levels.is_some()).count());
    w.ledger.observe("buildings with record facts (style, frame, garage, historic, ...)", w.bld.iter().filter(|b| b.b.record.keys().any(|k| k != "parcel")).count());
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::tests_util::{rect, world};
    use serde_json::json;

    /// a parcel's assessor record reaches its main building only (not the garage behind it): year,
    /// storeys (heights derived again), dwellings, coded wall material, style; the house's own
    /// stated year is kept
    #[test]
    fn a_parcel_record_reaches_its_main_building() {
        let mut w = world(vec![
            rect("building", "house", 0.0, 0.0, 10.0, 8.0, &[("type", json!("house"))]),
            rect("building", "garage", 14.0, 0.0, 18.0, 5.0, &[("type", json!("garage"))]),
            rect("building", "old", 40.0, 0.0, 50.0, 8.0, &[("type", json!("house")), ("start_date", json!("1890"))]),
            rect("parcel", "p1", -2.0, -2.0, 20.0, 20.0, &[("year_built", json!(1925)), ("stories", json!(2.0)), ("units", json!(1)), ("wall_material", json!("VINYL SIDING")), ("style", json!("COLONIAL"))]),
            rect("parcel", "p2", 38.0, -2.0, 52.0, 20.0, &[("year_built", json!("1950"))]),
        ]);
        for c in ["building", "record"] {
            crate::run(c, &mut w).unwrap().unwrap();
        }
        let by = |fid: &str| w.bld.iter().find(|b| b.claim.fid == fid).unwrap().b.clone();
        let h = by("house");
        assert_eq!((h.year, h.units, h.levels, h.wall_material.as_str()), (Some(1925), Some(1), 2.0, "siding"));
        assert!(!h.inferred.iter().any(|x| x == "levels" || x == "wall_material"), "{:?}", h.inferred);
        assert_eq!(h.record.get("style").map(String::as_str), Some("COLONIAL"));
        assert_eq!(by("garage").year, None);
        assert_eq!(by("old").year, Some(1890));
    }

    #[test]
    fn free_text_materials_read_through_the_code_table() {
        let words = vec![("brick".to_string(), "brick".to_string()), ("frame".to_string(), "siding".to_string())];
        assert_eq!(super::coded("BRICK VENEER", &words).as_deref(), Some("brick"));
        assert_eq!(super::coded("Wood Frame", &words).as_deref(), Some("siding"));
        assert_eq!(super::coded("ADOBE", &words), None);
    }
}
