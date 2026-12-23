pub mod speed;
pub mod tz;

use anyhow::{bail, Context, Result};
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
    api: String,
    country_prop: String,
    side_prop: String,
    end_prop: String,
    values: BTreeMap<String, String>,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    time_zone: Vec<tz::ZoneParams>,
    tz_rules: tz::RulesParams,
    driving_side: SideParams,
    speed_unit: speed::SpeedParams,
}

fn entity_sides(p: &SideParams, country: &str, entities: &Value) -> Option<String> {
    let mut sides: Vec<String> = vec![];
    for e in entities.as_object()?.values() {
        let matched = e["claims"][&p.country_prop].as_array().is_some_and(|sts| {
            sts.iter()
                .filter(|s| s["rank"] != "deprecated")
                .any(|s| s["mainsnak"]["datavalue"]["value"].as_str() == Some(country))
        });
        if !matched {
            continue;
        }
        for st in e["claims"][&p.side_prop].as_array().into_iter().flatten() {
            if st["rank"] == "deprecated" || st["qualifiers"].get(&p.end_prop).is_some() {
                continue;
            }
            if let Some(qid) = st["mainsnak"]["datavalue"]["value"]["id"].as_str() {
                if let Some(side) = p.values.get(qid) {
                    sides.push(side.clone());
                }
            }
        }
    }
    sides.sort();
    sides.dedup();
    (sides.len() == 1).then(|| sides.remove(0))
}

fn fetch_side(p: &SideParams, country: &str, dir: &std::path::Path) -> Result<(Option<String>, bool)> {
    let path = dir.join(format!("side_{country}.json"));
    let (v, hit) = net::cached_json(&path, || {
        let q = format!("haswbstatement:{}={country}", p.country_prop);
        let s_url = format!("{}?action=query&list=search&srsearch={}&srnamespace=0&srlimit=5&format=json", p.api, net::urlenc(&q));
        let sr = net::get_json_named(&s_url)?;
        if let Some(e) = sr.get("error") {
            bail!("wikidata search refused: {e}");
        }
        let ids: Vec<&str> = sr["query"]["search"].as_array().into_iter().flatten().filter_map(|x| x["title"].as_str()).collect();
        if ids.is_empty() {
            return Ok(json!({"entities": {}}));
        }
        let e_url = format!("{}?action=wbgetentities&format=json&props=claims&ids={}", p.api, net::urlenc(&ids.join("|")));
        let ent = net::get_json_named(&e_url)?;
        if let Some(e) = ent.get("error") {
            bail!("wikidata entity API refused: {e}");
        }
        Ok(ent)
    })?;
    Ok((entity_sides(p, country, &v["entities"]), hit))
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
    let (tz_res, side_res) = std::thread::scope(|s| {
        let tz_h = s.spawn(|| -> Result<(String, bool, &tz::ZoneParams, Vec<u8>, bool)> {
            let (zone, hit, by) = tz::zone_at(&p.time_zone, lat, lon, &dir)?;
            let (bytes, hit2) = tz::tzif(&p.tz_rules, &zone, &dir)?;
            Ok((zone, hit, by, bytes, hit2))
        });
        let side_h = s.spawn(|| -> Result<Option<(String, Option<String>, bool)>> {
            match countries::at(lat, lon)? {
                Some(c) => {
                    let (side, h) = fetch_side(&p.driving_side, &c, &dir)?;
                    Ok(Some((c, side, h)))
                }
                None => Ok(None),
            }
        });
        (tz_h.join().expect("tz thread panicked"), side_h.join().expect("driving_side thread panicked"))
    });
    let (mut hit, mut hit2) = (true, true);
    match tz_res {
        Ok((zone, h1, by, bytes, h2)) => {
            hit = h1;
            hit2 = h2;
            set(&mut a, "time_zone", json!(zone), &by.name);
            match tz::this_year().and_then(|y| tz::facts(&zone, &bytes, y)) {
                Ok(facts) => {
                    for (k, v) in facts {
                        set(&mut a, &k, v, &p.tz_rules.name);
                    }
                    if !a.contains_key("dst_start") {
                        missing.push(format!("no daylight saving time in {zone} this year"));
                    }
                }
                Err(e) => missing.push(format!("tz rules: {e:#}")),
            }
        }
        Err(e) => missing.push(format!("time zone: {e:#}")),
    }
    let mut hit3 = true;
    match side_res {
        Ok(Some((c, Some(s), h))) => {
            hit3 = h;
            set(&mut a, "driving_side", json!(s), &format!("{} ({c})", p.driving_side.name));
        }
        Ok(Some((c, None, h))) => {
            hit3 = h;
            missing.push(format!("driving side: {} states no single current side for {c}", p.driving_side.name));
        }
        Ok(None) => missing.push("driving side: the place is in no country outline".into()),
        Err(e) => missing.push(format!("driving side: {e:#}")),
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

    #[test]
    fn entity_sides_reads_current_non_deprecated_p1622_matching_p298() {
        let p = SideParams {
            api: String::new(),
            country_prop: "P298".into(),
            side_prop: "P1622".into(),
            end_prop: "P582".into(),
            values: [("Q11920728".into(), "left".into()), ("Q14565199".into(), "right".into())].into(),
            name: String::new(),
        };
        let entities = json!({
            "Q27": {
                "claims": {
                    "P298": [{"rank": "normal", "mainsnak": {"datavalue": {"value": "IRL"}}}],
                    "P1622": [
                        {"rank": "normal", "qualifiers": {"P582": [{}]}, "mainsnak": {"datavalue": {"value": {"id": "Q14565199"}}}},
                        {"rank": "normal", "mainsnak": {"datavalue": {"value": {"id": "Q11920728"}}}}
                    ]
                }
            },
            "Q99": {
                "claims": {
                    "P298": [{"rank": "normal", "mainsnak": {"datavalue": {"value": "OTHER"}}}],
                    "P1622": [{"rank": "normal", "mainsnak": {"datavalue": {"value": {"id": "Q14565199"}}}}]
                }
            }
        });
        assert_eq!(entity_sides(&p, "IRL", &entities).as_deref(), Some("left"));
    }
}
