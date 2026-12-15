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
    forward: Vec<Forward>,
    hits: usize,
    compass: Vec<Vec<String>>,
    reverse: Vec<Reverse>,
    place_parts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reverse {
    name: String,
    url: String,
    at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Forward {
    name: String,
    url: String,
    hits: String,
    lat: String,
    lon: String,
    number: String,
    street: String,
    display: String,
}

static REVERSE: OnceLock<Mutex<HashMap<(i64, i64), Vec<String>>>> = OnceLock::new();

pub fn place_names(lat: f64, lon: f64) -> Result<Vec<String>> {
    let key = ((lat * 10_000.0).round() as i64, (lon * 10_000.0).round() as i64);
    let cache = REVERSE.get_or_init(Default::default);
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(hit) = guard.get(&key) {
        return Ok(hit.clone());
    }
    let d = geo_def();
    let path = |r: &Reverse| net::cache_root().join("geocode").join(format!("rev_{}_{lat:.4}_{lon:.4}.json", r.name));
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

fn house_number(address: &str) -> Option<String> {
    let first = address.split(|c: char| c.is_whitespace() || c == ',').find(|w| !w.is_empty())?;
    first.chars().next().filter(char::is_ascii_digit).map(|_| first.to_lowercase())
}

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
