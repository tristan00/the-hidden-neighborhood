//! The ArcGIS Online catalogue: items near a place found by search terms (layers of parcels,
//! trees, orthophoto tile services). Shared by the adapters that discover their layers.

use crate::net::{self, urlenc};
use anyhow::{bail, Result};
use crate::net::NetMap;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Search {
    pub url: String,
    pub terms: Vec<String>,
    pub types: Vec<String>,
    pub page: usize,
    pub pages: usize,
    /// half-size of the search box around the place, degrees
    pub box_deg: f64,
    /// items whose extent is larger than this (deg²) are national or global layers: skipped
    pub max_extent_deg2: f64,
}

/// the server answered, and refused the request (an ArcGIS error object with a 4xx code): the layer
/// cannot serve this query, which is not a network failure
#[derive(Debug)]
pub struct Refused(String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// GET JSON from an ArcGIS REST endpoint; an error object in a 200 answer is an error, and a 4xx
/// one is `Refused`
pub fn get_json(url: &str) -> Result<Value> {
    let v = net::get_json(url)?;
    if let Some(e) = v.get("error") {
        if e["code"].as_i64().is_some_and(|c| net::CLIENT_ERRORS.contains(&c)) {
            return Err(Refused(format!("{url}: {e}")).into());
        }
        bail!("{url}: {e}");
    }
    Ok(v)
}

/// items from the catalogue near the place, filtered by extent
pub fn search_items(s: &Search, lat: f64, lon: f64, cache_key: &str) -> Result<Vec<Value>> {
    // the catalogue ranks by words, not by place: each term is also searched with the names of the
    // places the point lies in (one search per term, type and page: OR-ing them into one query per
    // name was tried and drops layers the separate searches find, e.g. a statewide parcel layer)
    let places = crate::geocode::place_names(lat, lon)?;
    let mut terms: Vec<String> = s.terms.clone();
    for t in &s.terms {
        for p in &places {
            terms.push(format!("{t} {p}"));
        }
    }
    let path = net::cache_root().join("discover").join(cache_key).join(format!("search_{:.3}_{:.3}_{}.json", lat, lon, net::hash8(&serde_json::to_string(&(terms.clone(), s.types.clone(), s.pages, s.page, s.max_extent_deg2)).unwrap())));
    let (v, _) = net::cached_json_index(&path, || {
        let bbox = format!("{},{},{},{}", lon - s.box_deg, lat - s.box_deg, lon + s.box_deg, lat + s.box_deg);
        let mut items: BTreeMap<String, Value> = BTreeMap::new();
        let mut collect = |v: &Value| {
            for it in v["results"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
                let Some(url) = it["url"].as_str() else { continue };
                let ext = &it["extent"];
                let (w, s_, e, n) = (ext[0][0].as_f64(), ext[0][1].as_f64(), ext[1][0].as_f64(), ext[1][1].as_f64());
                let (Some(w), Some(s_), Some(e), Some(n)) = (w, s_, e, n) else { continue };
                if !(w <= lon && lon <= e && s_ <= lat && lat <= n) || (e - w) * (n - s_) > s.max_extent_deg2 {
                    continue;
                }
                items.insert(url.trim_end_matches('/').to_string(), json!({"url": url.trim_end_matches('/'), "title": it["title"]}));
            }
        };
        let mut bases = Vec::with_capacity(terms.len() * s.types.len());
        for t in &terms {
            for ty in &s.types {
                bases.push(format!("{}?f=json&q={}&bbox={}&num={}", s.url, urlenc(&format!("{t} type:\"{ty}\"")), bbox, s.page));
            }
        }
        // page by page: stop following a query as soon as the server reports no further page
        // (nextStart <= 0 or fewer than a full page), avoiding wasted round trips on empty regions
        let mut active: Vec<(String, usize)> = bases.into_iter().map(|b| (b, 1usize)).collect();
        for pg in 0..s.pages {
            if active.is_empty() {
                break;
            }
            let urls: Vec<String> = active.iter().map(|(b, start)| format!("{b}&start={start}")).collect();
            let got: Vec<Result<Value>> = urls.net_map(|u| get_json(u));
            let mut next_active = Vec::new();
            for ((base, _), r) in active.into_iter().zip(got) {
                let v = r?;
                collect(&v);
                if pg + 1 < s.pages {
                    let next_start = v["nextStart"].as_i64().unwrap_or(-1);
                    if next_start > 0 {
                        next_active.push((base, next_start as usize));
                    }
                }
            }
            active = next_active;
        }
        Ok(Value::Array(items.into_values().collect()))
    })?;
    Ok(v.as_array().cloned().unwrap_or_default())
}
