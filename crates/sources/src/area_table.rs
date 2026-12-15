//! A statistics table for the small area holding the place, from services that answer by area
//! code rather than by box (census tables): the area is looked up at the point first (`lookups`,
//! as in `json_records`), then the area's table (CSV, or a JSON array of observations when
//! `records` is set) is read and pivoted into one record, category -> value, with the lookups'
//! values beside them; the manifest's rules make the claim, placed at the centre (the area's
//! outline is not part of the answer).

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

fn comma() -> char {
    ','
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    lookups: Vec<Lookup>,
    /// the area's table (CSV, or JSON when `records` is set), with the lookups' {names}
    url: String,
    /// CSV column name (or JSON pointer inside each element of `records`) for the category key
    key_column: String,
    /// CSV column name (or JSON pointer inside each element of `records`) for the observation value
    value_column: String,
    /// field separator for CSV tables (default ',')
    #[serde(default = "comma")]
    delimiter: char,
    /// JSON pointer to the array of observation objects (when set, the table is parsed as JSON
    /// instead of CSV, and `key_column` / `value_column` are JSON pointers within each item)
    #[serde(default)]
    records: Option<String>,
}

/// CSV table as one record: category -> value (a number where it reads as one)
fn pivot_csv(text: &str, key: &str, value: &str, delim: char) -> Result<BTreeMap<String, Value>> {
    let t = Table::with_delim(text, delim)?;
    let (k, v) = (t.need(key)?, t.need(value)?);
    Ok(t.map(|r| {
        let x = at(&r, v);
        (at(&r, k).to_string(), x.parse::<f64>().map(Value::from).unwrap_or_else(|_| Value::String(x.to_string())))
    })
    .collect())
}

/// JSON array of observations as one record: category -> value
fn pivot_json(bytes: &[u8], records_ptr: &str, key_ptr: &str, value_ptr: &str) -> Result<BTreeMap<String, Value>> {
    let v: Value = serde_json::from_slice(bytes).context("parsing JSON statistics table")?;
    let rows = v.pointer(records_ptr).and_then(|r| r.as_array()).with_context(|| format!("no array at {records_ptr}"))?;
    let mut out = BTreeMap::new();
    for r in rows {
        let Some(k) = r.pointer(key_ptr).and_then(|x| x.as_str().map(String::from).or_else(|| x.as_i64().map(|i| i.to_string()))) else {
            continue;
        };
        if let Some(val) = r.pointer(value_ptr).filter(|x| !x.is_null()) {
            out.insert(k, val.clone());
        }
    }
    Ok(out)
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
    let ext = if p.records.is_some() { "json" } else { "csv" };
    let (b, hit) = net::cached_bytes(&dir.join(format!("{}.{ext}", net::hash8(&url))), || net::get_opt_named(&url)?.with_context(|| format!("404 from {url}")))?;
    let mut fields = match &p.records {
        Some(ptr) => pivot_json(&b, ptr, &p.key_column, &p.value_column),
        None => pivot_csv(&String::from_utf8_lossy(&b), &p.key_column, &p.value_column, p.delimiter),
    }
    .with_context(|| format!("{}: the table at {url}", m.id))?;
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

    #[test]
    fn pivot_json_extracts_melodi_observations() {
        let body = br#"{"observations":[
            {"dimensions":{"CARS":"C0"},"measures":{"OBS_VALUE_NIVEAU":{"value":31342.75}}},
            {"dimensions":{"CARS":"C1"},"measures":{"OBS_VALUE_NIVEAU":{"value":22919.41}}},
            {"dimensions":{"CARS":"_T"},"measures":{"OBS_VALUE_NIVEAU":{"value":59368.54}}}
        ]}"#;
        let fields = pivot_json(body, "/observations", "/dimensions/CARS", "/measures/OBS_VALUE_NIVEAU/value").unwrap();
        assert_eq!(fields["C0"].as_f64(), Some(31342.75));
        assert_eq!(fields["C1"].as_f64(), Some(22919.41));
        assert_eq!(fields["_T"].as_f64(), Some(59368.54));
    }
}
