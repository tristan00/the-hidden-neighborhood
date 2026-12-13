//! Address to coordinates (Nominatim), cached. Settings in `defs/geocoder.toml`.

use crate::core::defs;
use crate::core::net::{self, urlenc};
use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GeoDef {
    url: String,
    reverse_url: String,
    /// address parts naming the places a point lies in, smallest first
    place_parts: Vec<String>,
}

/// names of the places a point lies in (town, county, state, ...), smallest first, cached
pub fn place_names(lat: f64, lon: f64) -> Result<Vec<String>> {
    let d: GeoDef = defs::load("geocoder")?;
    let url = format!("{}?format=jsonv2&zoom=10&lat={lat:.4}&lon={lon:.4}", d.reverse_url);
    let path = net::cache_root().join("geocode").join(format!("rev_{lat:.4}_{lon:.4}.json"));
    let (v, _) = net::cached_json(&path, || net::get_json(&url))?;
    let addr = v.get("address").with_context(|| format!("reverse geocoder gave no address for {lat},{lon}"))?;
    let mut out: Vec<String> = vec![];
    for p in &d.place_parts {
        if let Some(n) = addr.get(p).and_then(|x| x.as_str()) {
            if !out.iter().any(|o| o == n) {
                out.push(n.to_string());
            }
        }
    }
    Ok(out)
}

pub fn geocode(address: &str) -> Result<(f64, f64, String)> {
    let d: GeoDef = defs::load("geocoder")?;
    let url = format!("{}?format=jsonv2&limit=1&q={}", d.url, urlenc(address));
    let path = net::cache_root().join("geocode").join(format!("{}.json", net::hash8(address)));
    let (v, _) = net::cached_json(&path, || net::get_json(&url))?;
    let r = v.as_array().and_then(|a| a.first()).with_context(|| format!("no place found for {address:?}"))?;
    let lat: f64 = r["lat"].as_str().context("lat")?.parse()?;
    let lon: f64 = r["lon"].as_str().context("lon")?.parse()?;
    Ok((lat, lon, r["display_name"].as_str().unwrap_or(address).to_string()))
}
