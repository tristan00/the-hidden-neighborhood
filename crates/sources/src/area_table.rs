//! A statistics table for the small area holding the place, from services that answer by area
//! code rather than by box (census tables): the area is looked up at the point first (`lookups`,
//! as in `json_records`), then the area's table (CSV, one row per category) is read and turned
//! into one record, category -> value, with the lookups' values beside them; the manifest's rules
//! make the claim, placed at the centre (the area's outline is not part of the answer).

use crate::gtfs::csv::{at, Table};
use crate::json_records::{fill, resolve, Lookup};
use anyhow::{Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::Manifest;
use sources_core::{net, Got};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    lookups: Vec<Lookup>,
    /// the area's table (CSV), with the lookups' {names}
    url: String,
    /// the column naming each row's category, and the column of its value
    key_column: String,
    value_column: String,
}

/// the table as one record: category -> value (a number where it reads as one)
fn pivot(text: &str, key: &str, value: &str) -> Result<BTreeMap<String, Value>> {
    let t = Table::new(text)?;
    let (k, v) = (t.need(key)?, t.need(value)?);
    Ok(t.map(|r| {
        let x = at(&r, v);
        (at(&r, k).to_string(), x.parse::<f64>().map(Value::from).unwrap_or_else(|_| Value::String(x.to_string())))
    })
    .collect())
}

pub fn fetch(m: &Manifest, proj: &Proj, _half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (lat, lon) = proj.inv(geo::Coord { x: 0.0, y: 0.0 });
    let dir = net::cache_root().join(&m.id);
    let found = match resolve(&p.lookups, lat, lon, &dir)? {
        Ok(f) => f,
        Err(why) => return Ok(Got::Nothing(why)),
    };
    let url = fill(&p.url, &found);
    let (b, hit) = net::cached_bytes(&dir.join(format!("{}.csv", net::hash8(&url))), || net::get_opt_named(&url)?.with_context(|| format!("404 from {url}")))?;
    let mut fields = pivot(&String::from_utf8_lossy(&b), &p.key_column, &p.value_column).with_context(|| format!("{}: the table at {url}", m.id))?;
    if fields.is_empty() {
        return Ok(Got::Nothing(format!("an empty table for {found:?}")));
    }
    for (k, v) in &found {
        fields.insert(k.clone(), Value::String(v.clone()));
    }
    let claims: Vec<Claim> = m.apply(&fields, "point").into_iter().map(|(kind, attrs)| Claim { source: m.id.clone(), unit: m.id.clone(), fid: found.last().map(|f| f.1.clone()).unwrap_or_default(), kind, geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }), attrs, priority: m.priority, attrs_only: false }).collect();
    let note = format!("area {}", found.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", "));
    Ok(Got::Claims(claims, hit, note))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// a recorded Nomis table (Census 2021 TS017 household size, one LSOA) becomes one record and
    /// the manifest's rules make the census_area claim
    #[test]
    fn category_rows_become_one_record() {
        let m: Manifest = serde_json::from_value(serde_json::from_str::<Value>(include_str!("../../../sources/census_gb_nomis_household_size.json")).unwrap()).unwrap();
        let p: Params = serde_json::from_value(m.params.clone()).unwrap();
        let mut f = pivot(include_str!("../tests/data/nomis_ts017.csv"), &p.key_column, &p.value_column).unwrap();
        f.insert("lsoa".into(), json!("E01004736"));
        let got = m.apply(&f, "point");
        let (kind, a) = &got[0];
        assert_eq!(kind, "census_area");
        assert_eq!(a["households"], json!(580.0));
        assert_eq!(a["households_1_person"], json!(301.0));
        assert_eq!(a["area_id"], json!("E01004736"));
    }
}
