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
    aliases: Vec<Vec<String>>,
    register_radius_m: f64,
    address_tolerance_m: f64,
    place_tolerance_m: f64,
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
    name_field: String,
    address: String,
    localities: Vec<String>,
    #[serde(default)]
    regions: Vec<String>,
    street_type: [String; 2],
    country: Option<[String; 2]>,
    country_code: String,
}

static REVERSE: OnceLock<Mutex<HashMap<(i64, i64), Vec<String>>>> = OnceLock::new();

pub fn place_names(lat: f64, lon: f64) -> Result<Vec<String>> {
    let key = ((lat * 10_000.0).round() as i64, (lon * 10_000.0).round() as i64);
    let cache = REVERSE.get_or_init(Default::default);
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if !net::bypass_cache() {
        if let Some(hit) = guard.get(&key) {
            return Ok(hit.clone());
        }
    }
    let d = geo_def();
    let path = |r: &Reverse| net::cache_root().join("geocode").join(format!("rev_{}_{lat:.4}_{lon:.4}.json", r.name));
    let cached = d.reverse.iter().find(|r| net::is_fresh(&path(r), net::Ttl::Data));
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precision {
    Address,
    Street,
    Place,
}

#[derive(Debug, Clone)]
pub struct Resolution {
    pub lat: f64,
    pub lon: f64,
    pub label: String,
    pub precision: Precision,
}

#[derive(Clone, Debug)]
struct Hit {
    lat: f64,
    lon: f64,
    number: String,
    street: String,
    name: String,
    places: Vec<String>,
    regions: Vec<String>,
    postcode: String,
    country: String,
    codes: Vec<String>,
}

fn field(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.trim().to_owned(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn parse_hit(f: &Forward, h: &serde_json::Value) -> Option<Hit> {
    let text = |p: &str| h.pointer(p).map(field).unwrap_or_default();
    let lat = text(&f.lat).parse().ok()?;
    let lon = text(&f.lon).parse().ok()?;
    if !(-85.05..=85.05).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    let a = h.pointer(&f.address)?;
    let name = text(&f.name_field);
    let mut street = text(&f.street);
    if text(&f.street_type[0]) != f.street_type[1] && text(&f.number).is_empty() {
        street.clear();
    } else if street.is_empty() && text(&f.number).is_empty() {
        street.clone_from(&name);
    }
    let places = f.localities.iter().map(|k| field(&a[k])).filter(|s| !s.is_empty()).collect();
    let [country, code] = f.country.clone().unwrap_or_else(|| [field(&a["country"]), field(&a[&f.country_code])]);
    let mut codes = vec![code];
    if codes[0].eq_ignore_ascii_case("us") {
        codes.extend(["USA".into(), "United States of America".into()]);
    }
    if codes[0].eq_ignore_ascii_case("gb") { codes.push("UK".into()); }
    for (k, v) in a.as_object()? {
        if k.starts_with("ISO3166-2-") {
            if let Some((_, code)) = field(v).split_once('-').filter(|(_, code)| code.chars().all(char::is_alphabetic)) {
                codes.push(code.into());
            }
        }
    }
    Some(Hit {
        lat, lon, number: text(&f.number), street, name, places, codes,
        regions: f.regions.iter().map(|k| field(&a[k])).filter(|s| !s.is_empty()).collect(),
        postcode: field(&a["postcode"]), country,
    })
}

fn hits(f: &Forward, address: &str, n: usize) -> Result<Vec<Hit>> {
    let url = f.url.replace("{q}", &urlenc(address)).replace("{n}", &n.to_string());
    let path = net::cache_root().join("geocode").join(format!("{}_{}.json", f.name, net::hash8(address)));
    let (v, _) = net::cached_json(&path, || net::get_json(&url))?;
    Ok(v.pointer(&f.hits).and_then(|a| a.as_array()).into_iter().flatten().filter_map(|h| parse_hit(f, h)).collect())
}

fn normalized(s: &str) -> String {
    use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};
    let folded: String = s.nfd().filter(|&c| !is_combining_mark(c)).flat_map(char::to_lowercase).collect();
    folded.split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ")
}

fn street_key(s: &str) -> String {
    let d = geo_def();
    normalized(s).split_whitespace().map(|word| {
        d.aliases.iter().chain(&d.compass).find(|g| g.iter().any(|w| w == word)).map_or(word, |g| &g[0])
    }).collect::<Vec<_>>().join(" ")
}

struct Query {
    number: Option<String>,
    rest: String,
}

impl Query {
    fn new(raw: &str) -> Self {
        let (head, tail) = raw.split_once(',').unwrap_or((raw, ""));
        let mut words: Vec<_> = head.split_whitespace().collect();
        let numbered = |w: &str| w.starts_with(|c: char| c.is_ascii_digit()) && w.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '/'));
        let number = if (words.len() > 1 || !tail.trim().is_empty()) && words.first().is_some_and(|w| numbered(w)) {
            Some(words.remove(0).to_lowercase())
        } else if words.len() > 1 && numbered(words.last().unwrap()) && words.last().unwrap().len() < 5 {
            words.pop().map(str::to_lowercase)
        } else {
            None
        };
        let rest = [words.join(" "), tail.trim().to_string()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
        Self { number, rest }
    }

    fn matches(&self, hit: &Hit) -> bool {
        let rest = normalized(&self.rest);
        let local: Vec<_> = hit.places.iter().chain([&hit.postcode]).map(|s| normalized(s)).filter(|s| !s.is_empty()).collect();
        let other = hit.regions.iter().chain([&hit.country]).chain(&hit.codes).map(|s| normalized(s)).filter(|s| !s.is_empty());
        let fields: Vec<_> = local.iter().cloned().chain(other).collect();
        let suffix_matches = |suffix: &str| {
            let mut tail = suffix;
            let mut anchored = self.number.is_none();
            while !tail.is_empty() {
                let Some(key) = fields.iter().filter(|key| tail == **key || tail.strip_prefix(key.as_str()).is_some_and(|s| s.starts_with(' '))).max_by_key(|k| k.len()) else {
                    return false;
                };
                anchored |= local.contains(key);
                tail = tail[key.len()..].trim_start();
            }
            anchored
        };
        if self.number.is_none() && hit.number.is_empty() && !hit.name.is_empty() {
            let name = normalized(&hit.name);
            if rest == name || rest.strip_prefix(&name).and_then(|s| s.strip_prefix(' ')).is_some_and(suffix_matches) {
                return true;
            }
        }
        if hit.street.is_empty() || !hit.number.is_empty() && self.number.as_deref() != Some(&hit.number.to_lowercase()) {
            return false;
        }
        let count = hit.street.split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()).count();
        let mut words = rest.split_whitespace();
        let road = words.by_ref().take(count).collect::<Vec<_>>().join(" ");
        street_key(&road) == street_key(&hit.street) && suffix_matches(&words.collect::<Vec<_>>().join(" "))
    }
}

impl Hit {
    fn distance(&self, other: &Self) -> f64 {
        let p = map::proj::Proj::new(self.lat, self.lon).fwd(other.lat, other.lon);
        p.x.hypot(p.y)
    }

    fn result(&self, q: &Query) -> Resolution {
        let (head, precision) = if !self.number.is_empty() {
            (format!("{} {}", self.number, self.street), Precision::Address)
        } else if q.number.is_some() {
            (format!("Approximate street - {}", self.street), Precision::Street)
        } else {
            (if self.name.is_empty() { self.street.clone() } else { self.name.clone() }, Precision::Place)
        };
        let mut parts = vec![head];
        for part in self.places.iter().chain(&self.regions).chain([&self.postcode, &self.country]) {
            if !part.is_empty() && !parts.contains(part) {
                parts.push(part.clone());
            }
        }
        Resolution { lat: self.lat, lon: self.lon, label: parts.join(", "), precision }
    }

    fn registered(&self, point: &AddressPoint, q: &Query) -> Option<Self> {
        if Some(point.number.to_lowercase()) != q.number || street_key(&point.street) != street_key(&self.street) {
            return None;
        }
        let mut hit = self.clone();
        hit.lat = point.lat;
        hit.lon = point.lon;
        if !(0.0..=geo_def().register_radius_m).contains(&self.distance(&hit)) {
            return None;
        }
        hit.number.clone_from(&point.number);
        hit.street.clone_from(&point.street);
        if !point.postcode.is_empty() {
            if !hit.postcode.is_empty() && normalized(&point.postcode) != normalized(&hit.postcode) {
                return None;
            }
            hit.postcode.clone_from(&point.postcode);
        }
        if !point.places.is_empty() {
            if !point.places.iter().any(|a| self.places.iter().any(|b| normalized(a) == normalized(b))) {
                return None;
            }
            hit.places.clone_from(&point.places);
        }
        q.matches(&hit).then_some(hit)
    }
}

pub struct AddressPoint {
    pub lat: f64,
    pub lon: f64,
    pub number: String,
    pub street: String,
    pub places: Vec<String>,
    pub postcode: String,
}

fn choose(q: &Query, hits: &[Hit], lookup: impl FnOnce(&map::proj::Proj, f64) -> Result<Vec<AddressPoint>>) -> Result<Resolution> {
    let d = geo_def();
    let best = hits.iter().find(|h| !h.number.is_empty()).or_else(|| hits.first()).context("No verified match. Include the street and town or postcode, or choose a pin.")?;
    for h in hits {
        let limit = if !best.number.is_empty() && !h.number.is_empty() { d.address_tolerance_m } else { d.place_tolerance_m };
        anyhow::ensure!(best.distance(h) <= limit, "Ambiguous location. Add the town, postcode or country.");
    }
    if q.number.is_some() {
        let proj = map::proj::Proj::new(best.lat, best.lon);
        match lookup(&proj, d.register_radius_m) {
            Ok(claims) => {
                let mut matches = claims.iter().filter_map(|c| best.registered(c, q));
                if let Some(first) = matches.next() {
                    anyhow::ensure!((best.number.is_empty() || best.distance(&first) <= d.address_tolerance_m)
                        && matches.all(|h| first.distance(&h) <= d.address_tolerance_m),
                        "Conflicting address points. Check the postcode or choose a pin.");
                    return Ok(first.result(q));
                }
            }
            Err(e) => eprintln!("Address registry unavailable: {e:#}"),
        }
    }
    Ok(best.result(q))
}

pub fn resolve(address: &str, lookup: impl FnOnce(&map::proj::Proj, f64) -> Result<Vec<AddressPoint>>) -> Result<Resolution> {
    let d = geo_def();
    let q = Query::new(address);
    anyhow::ensure!(!q.rest.is_empty(), "Enter a street or place.");
    let mut found = vec![];
    let mut errors = vec![];
    if q.number.is_some() {
        let suffix = normalized(&q.rest);
        for f in d.forward.iter().filter(|f| f.country.as_ref().is_some_and(|names| names.iter().any(|name| suffix.ends_with(&format!(" {}", normalized(name)))))) {
            match hits(f, address, d.hits) {
                Ok(list) => {
                    found.extend(list.into_iter().filter(|h| q.matches(h)));
                    if found.iter().any(|h| !h.number.is_empty()) {
                        return choose(&q, &found, |_, _| Ok(Vec::new()));
                    }
                }
                Err(e) => errors.push(format!("{}: {e:#}", f.name)),
            }
        }
    }
    for query in std::iter::once(address).chain(q.number.as_ref().map(|_| q.rest.as_str())) {
        for f in d.forward.iter().filter(|f| f.country.is_none()) {
            match hits(f, query, d.hits) {
                Ok(list) => found.extend(list.into_iter().filter(|h| q.matches(h))),
                Err(e) => errors.push(format!("{}: {e:#}", f.name)),
            }
        }
        if !found.is_empty() {
            break;
        }
    }
    if found.is_empty() && !errors.is_empty() {
        anyhow::bail!("Could not verify this location. {}", errors.join("; "));
    }
    choose(&q, &found, lookup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const REQUEST: &str = "29 Avenue Victor Hugo, Pierrefitte-sur-Seine, France";

    fn provider(name: &str) -> &'static Forward {
        defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        geo_def().forward.iter().find(|f| f.name == name).unwrap()
    }

    fn street() -> Hit {
        parse_hit(provider("nominatim"), &json!({
            "lat":"48.9636085", "lon":"2.3631707", "category":"highway", "name":"Avenue Victor Hugo",
            "address":{"road":"Avenue Victor Hugo","city":"Saint-Denis","suburb":"Pierrefitte-sur-Seine",
                       "postcode":"93380","country":"France","country_code":"fr"}
        })).unwrap()
    }

    #[test]
    fn wrong_town_house_cannot_outrank_matching_street() {
        let wrong = parse_hit(provider("photon"), &json!({
            "geometry":{"coordinates":[1.5762856,49.0344922]},
            "properties":{"street":"Avenue Victor Hugo","city":"Bonnieres-sur-Seine","postcode":"78270",
                          "country":"France","housenumber":"29","type":"house"}
        })).unwrap();
        let q = Query::new(REQUEST);
        assert!(!q.matches(&wrong));
        assert!(q.matches(&street()));
        let result = choose(&q, &[street()], |_, _| anyhow::bail!("offline")).unwrap();
        assert_eq!(result.precision, Precision::Street);
        assert!(!result.label.contains("29"));
        assert!(result.label.contains("Pierrefitte"));
    }

    #[test]
    fn national_search_matches_former_municipality_and_checks_all_components() {
        let hit = parse_hit(provider("ign_ban"), &json!({
            "geometry":{"coordinates":[2.363694,48.964006]},
            "properties":{"street":"Avenue Victor Hugo","housenumber":"29","type":"housenumber",
                          "city":"Saint-Denis","oldcity":"Pierrefitte-sur-Seine","postcode":"93380"}
        })).unwrap();
        for address in [REQUEST, "29 av. Victor Hugo, Pierrefitte sur Seine 93380 FR", "Avenue Victor Hugo 29, Saint-Denis, France"] {
            let q = Query::new(address);
            assert!(q.matches(&hit));
            assert_eq!(hit.result(&q).precision, Precision::Address);
            assert!(hit.result(&q).label.contains("93380"));
        }
        for wrong in ["29 Rue Victor Hugo, France", "29 Avenue Victor Hugo, Bad Town, France",
                      "29 Avenue Victor Hugo, 78270, France", "29 Avenue Victor Hugo, Belgium",
                      "29 Avenue Victor Hugo, Seine", "29B Avenue Victor Hugo, France"] {
            assert!(!Query::new(wrong).matches(&hit));
        }
    }

    #[test]
    fn register_refines_street_but_conflicting_points_are_ambiguous() {
        let road = street();
        let q = Query::new(REQUEST);
        let entry = |lat| AddressPoint {
            lat, lon: 2.363694, number: "29".into(), street: "Avenue Victor Hugo".into(),
            places: vec!["Pierrefitte-sur-Seine".into(), "Saint-Denis".into()], postcode: "93380".into(),
        };
        let roads = [road];
        let hit = choose(&q, &roads, |_, _| Ok(vec![entry(48.964006)])).unwrap();
        assert_eq!((hit.lat, hit.lon, hit.precision), (48.964006, 2.363694, Precision::Address));
        assert!(choose(&q, &roads, |_, _| Ok(vec![entry(48.964006), entry(48.9628)])).is_err());
        let far = Hit { lat: 49.1, ..street() };
        assert!(choose(&q, &[street(), far], |_, _| Ok(vec![])).is_err());
    }

    #[test]
    fn state_name_cannot_stand_in_for_a_different_city() {
        let query = Query::new("350 Fifth Avenue, New York, NY, USA");
        let mut hit = parse_hit(provider("nominatim"), &json!({
            "lat":"40.91", "lon":"-73.80",
            "address":{"road":"5th Avenue","town":"Village of Pelham","house_number":"350",
                       "state":"New York","ISO3166-2-lvl4":"US-NY","country_code":"us"}
        })).unwrap();
        assert!(!query.matches(&hit));
        hit.places = vec!["New York".into()];
        assert!(query.matches(&hit));
        assert!(!Query::new("350 Fifth Avenue").matches(&hit));
    }

    #[test]
    fn direction_and_house_suffix_are_significant() {
        let h = Hit { street: "West King Street".into(), number: "12B".into(), ..street() };
        assert!(Query::new("12B W King St, Saint-Denis").matches(&h));
        assert!(!Query::new("12B East King St, Saint-Denis").matches(&h));
        assert!(!Query::new("12 West King St, Saint-Denis").matches(&h));
    }
}
