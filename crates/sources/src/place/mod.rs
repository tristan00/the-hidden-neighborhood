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
    endpoints: Vec<String>,
    query: String,
    var: String,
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
    let (tz_res, side_res) = std::thread::scope(|s| {
        let tz_h = s.spawn(|| -> Result<(String, bool, &tz::ZoneParams, Vec<u8>, bool)> {
            let (zone, hit, by) = tz::zone_at(&p.time_zone, lat, lon, &dir)?;
            let (bytes, hit2) = tz::tzif(&p.tz_rules, &zone, &dir)?;
            Ok((zone, hit, by, bytes, hit2))
        });
        let side_h = s.spawn(|| -> Result<Option<(String, Vec<BTreeMap<String, Value>>, bool)>> {
            match countries::at(lat, lon)? {
                Some(c) => {
                    let (rows, h) = wikidata::sparql(&p.driving_side.endpoints, &p.driving_side.query.replace("{country}", &c), &dir)?;
                    Ok(Some((c, rows, h)))
                }
                None => Ok(None),
            }
        });
        (tz_h.join().expect("tz thread panicked"), side_h.join().expect("driving_side thread panicked"))
    });
    let (zone, hit, by, bytes, hit2) = tz_res?;
    set(&mut a, "time_zone", json!(zone), &by.name);
    for (k, v) in tz::facts(&zone, &bytes, tz::this_year()?)? {
        set(&mut a, &k, v, &p.tz_rules.name);
    }
    if !a.contains_key("dst_start") {
        missing.push(format!("no daylight saving time in {zone} this year"));
    }
    let mut hit3 = true;
    match side_res? {
        Some((c, rows, h)) => {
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
