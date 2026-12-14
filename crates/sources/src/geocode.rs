//! Address to coordinates (Nominatim), and the names of the places a point lies in (reverse: the
//! reverse geocoders of `defs/geocoder.toml` in turn), cached.

use map::defs;
use crate::net::{self, urlenc};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::sync::Mutex;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GeoDef {
    url: String,
    /// reverse geocoders, asked in this order; an answer any of them gave before (cached) serves
    reverse: Vec<Reverse>,
    /// address parts naming the places a point lies in, smallest first
    place_parts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reverse {
    /// names its answers in the cache
    name: String,
    /// `{lat}` and `{lon}` filled in
    url: String,
    /// JSON pointer to the object holding the place parts in its answer
    at: String,
}

/// one reverse lookup at a time in a build: sources that need the place's names ask together, and
/// the first answer (cached) serves the rest
static REVERSE: Mutex<()> = Mutex::new(());

/// names of the places a point lies in (town, county, state, ...), smallest first, cached
pub fn place_names(lat: f64, lon: f64) -> Result<Vec<String>> {
    let d: GeoDef = defs::load("geocoder")?;
    let path = |r: &Reverse| net::cache_root().join("geocode").join(format!("rev_{}_{lat:.4}_{lon:.4}.json", r.name));
    let _one = REVERSE.lock().unwrap_or_else(|e| e.into_inner());
    // a cached answer from any geocoder first, then each geocoder in turn
    let cached = d.reverse.iter().find(|r| path(r).exists());
    let mut errors = vec![];
    let mut answer = None;
    for r in cached.into_iter().chain(d.reverse.iter()) {
        let url = r.url.replace("{lat}", &format!("{lat:.4}")).replace("{lon}", &format!("{lon:.4}"));
        match net::cached_json(&path(r), || net::get_json(&url)) {
            Ok((v, _)) => {
                answer = Some((v, r));
                break;
            }
            Err(e) => errors.push(format!("{}: {e:#}", r.name)),
        }
    }
    let (v, r) = answer.with_context(|| format!("no reverse geocoder answered for {lat},{lon}: {}", errors.join("; ")))?;
    let addr = v.pointer(&r.at).with_context(|| format!("reverse geocoder {} gave no {} for {lat},{lon}", r.name, r.at))?;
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
