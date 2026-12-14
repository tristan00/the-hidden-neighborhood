//! Place facts: one `place` claim at the centre with the side of the road traffic keeps, the unit
//! speed limits are posted in, and the time zone with its UTC offsets and the year's daylight
//! saving transitions. Each fact comes from a source the manifest names, and the claim names it
//! (`<fact>_source`): the zone from a point service and its rules from the tz database (`tz`), the
//! driving side from Wikidata's statement on the country the place lies in (by its ISO 3166-1
//! alpha-3 code, from the country outlines of `countries`), the speed unit measured from the
//! place's own mapped limits (`speed`). A fact no source states is left out, never assumed; a
//! source that fails fails this source.

pub mod speed;
pub mod tz;

use crate::wikidata;
use anyhow::{Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::{json, Value};
use sources_core::manifest::Manifest;
use sources_core::{countries, net, Got};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SideParams {
    /// equivalent SPARQL endpoints, asked in turn
    endpoints: Vec<String>,
    /// the query; {country} becomes the place's ISO 3166-1 alpha-3 code
    query: String,
    /// the answer variable holding the side's label
    var: String,
    /// label -> left | right
    values: BTreeMap<String, String>,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// equivalent services, asked in turn
    time_zone: Vec<tz::ZoneParams>,
    tz_rules: tz::RulesParams,
    driving_side: SideParams,
    speed_unit: speed::SpeedParams,
}

/// the side named by the answer rows: one side all current statements agree on, else none
fn side_of(p: &SideParams, rows: &[BTreeMap<String, Value>]) -> Option<String> {
    let mut sides: Vec<String> = rows.iter().filter_map(|r| r.get(&p.var)?.as_str()).filter_map(|l| p.values.get(l).cloned()).collect();
    sides.sort();
    sides.dedup();
    (sides.len() == 1).then(|| sides.remove(0))
}

pub fn fetch(m: &Manifest, proj: &Proj, _half: f64, given: &[Claim]) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (lat, lon) = proj.inv(geo::Coord { x: 0.0, y: 0.0 });
    let dir = net::cache_root().join(&m.id);
    let mut a: BTreeMap<String, Value> = BTreeMap::new();
    let mut missing = vec![];
    let set = |a: &mut BTreeMap<String, Value>, k: &str, v: Value, src: &str| {
        a.insert(k.to_string(), v);
        a.insert(format!("{k}_source"), json!(src));
    };
    let (zone, hit, by) = tz::zone_at(&p.time_zone, lat, lon, &dir)?;
    set(&mut a, "time_zone", json!(zone), &by.name);
    let (bytes, hit2) = tz::tzif(&p.tz_rules, &zone, &dir)?;
    for (k, v) in tz::facts(&zone, &bytes, tz::this_year()?)? {
        set(&mut a, &k, v, &p.tz_rules.name);
    }
    if !a.contains_key("dst_start") {
        missing.push(format!("no daylight saving time in {zone} this year"));
    }
    let mut hit3 = true;
    // the ISO 3166-1 alpha-3 code the Wikidata query is asked with (no branch on which it is)
    let iso = countries::at(lat, lon)?;
    match iso {
        Some(c) => {
            let (rows, h) = wikidata::sparql(&p.driving_side.endpoints, &p.driving_side.query.replace("{country}", &c), &dir)?;
            hit3 = h;
            match side_of(&p.driving_side, &rows) {
                Some(s) => set(&mut a, "driving_side", json!(s), &format!("{} ({c})", p.driving_side.name)),
                None => missing.push(format!("driving side: {} states no single current side for {c}", p.driving_side.name)),
            }
        }
        None => missing.push("driving side: the place is in no country outline".into()),
    }
    let (unit, note) = speed::measure(&p.speed_unit, given);
    match unit {
        Some(u) => set(&mut a, "speed_unit", json!(u), &note),
        None => missing.push(format!("speed unit: {note}")),
    }
    let claim = Claim { source: m.id.clone(), unit: m.id.clone(), fid: "place".into(), kind: "place".into(), geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }), attrs: a, priority: m.priority, attrs_only: false };
    Ok(Got::Claims(vec![claim], hit && hit2 && hit3, missing.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a recorded Wikidata answer for the driving side (P1622 of GBR): the label becomes the side
    #[test]
    fn driving_side_from_the_country_statement() {
        let p: SideParams = serde_json::from_value(json!({"endpoints": ["e"], "query": "{country}", "var": "side", "values": {"left": "left", "right": "right"}, "name": "w"})).unwrap();
        let answer: Value = serde_json::from_str(include_str!("../../tests/data/wikidata_driving_side.json")).unwrap();
        let rows = wikidata::rows(&answer).unwrap();
        assert_eq!(side_of(&p, &rows).as_deref(), Some("left"));
        let both = vec![[("side".to_string(), json!("left"))].into(), [("side".to_string(), json!("right"))].into()];
        assert_eq!(side_of(&p, &both), None);
    }
}
