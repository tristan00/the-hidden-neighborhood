//! Address to coordinates (the forward geocoders of `defs/geocoder.toml` in turn: the first hit
//! carrying the address's house number, and on its street's compass side where the address names
//! one; else the first geocoder's first hit), and the names of the places a point lies in (reverse: the
//! reverse geocoders of `defs/geocoder.toml` in turn), cached.

use map::defs;
use crate::net::{self, urlenc};
use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

static GEO_DEF: OnceLock<GeoDef> = OnceLock::new();
fn geo_def() -> &'static GeoDef {
    defs::once(&GEO_DEF, "geocoder")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GeoDef {
    /// forward geocoders, asked in this order
    forward: Vec<Forward>,
    /// hits asked of each
    hits: usize,
    /// compass words an address may put before or after its street name, each with its spellings
    compass: Vec<Vec<String>>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Forward {
    name: String,
    /// `{q}` (the address) and `{n}` (hits) filled in
    url: String,
    /// JSON pointer to the hits array
    hits: String,
    /// JSON pointers within a hit: latitude and longitude (numbers or strings), house number,
    /// street, and a display name
    lat: String,
    lon: String,
    number: String,
    street: String,
    display: String,
}

/// one reverse lookup at a time in a build: sources that need the place's names ask together, and
/// the first answer (cached in memory and on disk) serves the rest
static REVERSE: OnceLock<Mutex<HashMap<(i64, i64), Vec<String>>>> = OnceLock::new();

/// names of the places a point lies in (town, county, state, ...), smallest first, cached
pub fn place_names(lat: f64, lon: f64) -> Result<Vec<String>> {
    let key = ((lat * 10_000.0).round() as i64, (lon * 10_000.0).round() as i64);
    let cache = REVERSE.get_or_init(Default::default);
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = guard.get(&key) {
        return Ok(hit.clone());
    }
    let d = geo_def();
    let path = |r: &Reverse| net::cache_root().join("geocode").join(format!("rev_{}_{lat:.4}_{lon:.4}.json", r.name));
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
    guard.insert(key, out.clone());
    Ok(out)
}

/// a hit's coordinates, house number, street and name
struct Hit {
    lat: f64,
    lon: f64,
    number: String,
    street: String,
    name: String,
}

fn hits(f: &Forward, address: &str, n: usize) -> Result<Vec<Hit>> {
    let url = f.url.replace("{q}", &urlenc(address)).replace("{n}", &n.to_string());
    let path = net::cache_root().join("geocode").join(format!("{}_{}.json", f.name, net::hash8(address)));
    let (v, _) = net::cached_json(&path, || net::get_json(&url))?;
    let num = |h: &serde_json::Value, p: &str| h.pointer(p).and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok())));
    let text = |h: &serde_json::Value, p: &str| h.pointer(p).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let list = v.pointer(&f.hits).and_then(|a| a.as_array()).cloned().unwrap_or_default();
    Ok(list.iter().filter_map(|h| Some(Hit { lat: num(h, &f.lat)?, lon: num(h, &f.lon)?, number: text(h, &f.number), street: text(h, &f.street), name: text(h, &f.display) })).collect())
}

/// the address's leading house number, if it starts with one
fn house_number(address: &str) -> Option<String> {
    let first = address.split(|c: char| c.is_whitespace() || c == ',').find(|w| !w.is_empty())?;
    first.chars().next().filter(char::is_ascii_digit).map(|_| first.to_lowercase())
}

/// the compass word (as its group's first spelling) the address's words name, if any
fn compass(words: &str, groups: &[Vec<String>]) -> Option<String> {
    let ws: Vec<String> = words.split(|c: char| c.is_whitespace() || c == ',' || c == '.').map(str::to_lowercase).collect();
    groups.iter().find(|g| g.iter().any(|s| ws.contains(&s.to_lowercase()))).and_then(|g| g.first().cloned())
}

pub fn geocode(address: &str) -> Result<(f64, f64, String)> {
    let d: GeoDef = defs::load("geocoder")?;
    let number = house_number(address);
    let side = compass(address, &d.compass);
    let mut first: Option<Hit> = None;
    let mut errors = vec![];
    for f in &d.forward {
        let found = match hits(f, address, d.hits) {
            Ok(h) => h,
            Err(e) => {
                errors.push(format!("{}: {e:#}", f.name));
                continue;
            }
        };
        // a hit on the requested house number, on the street side the address names
        let good = found.iter().position(|h| number.as_ref().is_none_or(|n| h.number.to_lowercase() == *n) && side.as_ref().is_none_or(|s| compass(&h.street, &d.compass).as_ref().is_none_or(|c| c == s)));
        let mut found = found;
        if let Some(k) = good {
            let h = found.swap_remove(k);
            return Ok((h.lat, h.lon, if h.name.is_empty() { address.to_string() } else { h.name }));
        }
        if first.is_none() && !found.is_empty() {
            first = Some(found.swap_remove(0));
        }
    }
    let h = first.with_context(|| format!("no place found for {address:?}: {}", errors.join("; ")))?;
    eprintln!("geocode: no hit carries the house number of {address:?}; taking {:?}", h.name);
    Ok((h.lat, h.lon, if h.name.is_empty() { address.to_string() } else { h.name }))
}
