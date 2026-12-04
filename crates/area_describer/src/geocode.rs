
use crate::net;
use serde_json::Value;

const NOMINATIM: &str = "https://nominatim.openstreetmap.org/search?format=jsonv2&limit=6&q=";
const CENSUS: &str = "https://geocoding.geo.census.gov/geocoder/locations/onelineaddress?benchmark=Public_AR_Current&format=json&address=";
const MAX_HITS: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

pub fn normalise(query: &str) -> String {
    query.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn hit(name: &str, lat: f64, lon: f64) -> Option<Hit> {
    ((-85.0..=85.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then(|| Hit { name: name.to_string(), lat, lon })
}

fn coordinates(q: &str) -> Option<Hit> {
    let (lat, lon) = q.split_once([',', ' '])?;
    hit(q, lat.parse().ok()?, lon.trim().parse().ok()?)
}

fn parse_nominatim(text: &str) -> Result<Vec<Hit>, String> {
    let j: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let num = |r: &Value, k: &str| r.get(k)?.as_str()?.parse().ok();
    let rows = j.as_array().ok_or("expected a JSON array")?;
    Ok(rows.iter().filter_map(|r| hit(r.get("display_name")?.as_str()?, num(r, "lat")?, num(r, "lon")?)).collect())
}

fn parse_census(text: &str) -> Result<Vec<Hit>, String> {
    let j: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let rows = j.get("result").and_then(|r| r.get("addressMatches")?.as_array()).ok_or("expected address matches")?;
    let num = |r: &Value, k: &str| r.get("coordinates")?.get(k)?.as_f64();
    Ok(rows.iter().filter_map(|r| hit(r.get("matchedAddress")?.as_str()?, num(r, "y")?, num(r, "x")?)).collect())
}

pub fn house_number(q: &str) -> Option<&str> {
    q.split([' ', ',']).next().filter(|n| n.starts_with(|c: char| c.is_ascii_digit()) && n.chars().filter(|c| !c.is_ascii_digit()).count() <= 1)
}

pub fn has_house(number: &str, name: &str) -> bool {
    name.split([',', ' ']).any(|p| p.eq_ignore_ascii_case(number))
}

fn lacks_us_house(q: &str, hits: &[Hit]) -> bool {
    house_number(q).is_some_and(|n| hits.iter().all(|h| h.name.ends_with("United States") && !has_house(n, &h.name)))
}

fn heading(address: &str) -> Option<&'static str> {
    const HEADINGS: [(&str, &str); 8] =
        [("n", "north"), ("s", "south"), ("e", "east"), ("w", "west"), ("ne", "northeast"), ("nw", "northwest"), ("se", "southeast"), ("sw", "southwest")];
    address.to_lowercase().split(|c: char| !c.is_alphanumeric()).find_map(|w| HEADINGS.iter().find(|(s, l)| w == *s || w == *l)).map(|h| h.0)
}

fn lookup(http: &net::HttpClient, url: &str, q: &str, parse: fn(&str) -> Result<Vec<Hit>, String>) -> Result<Vec<Hit>, String> {
    let full = format!("{url}{}", net::enc(q));
    let out = http.get_retry(&full, 20, 2).map_err(|_| "Place search is unreachable.".to_string())?;
    parse(&String::from_utf8_lossy(&out))
}

pub fn search_with(http: &net::HttpClient, query: &str) -> Result<Vec<Hit>, String> {
    let q = normalise(query);
    if let Some(h) = coordinates(&q) {
        return Ok(vec![h]);
    }
    let mut hits = lookup(http, NOMINATIM, &q, parse_nominatim)?;
    if lacks_us_house(&q, &hits) {
        let mut houses = lookup(http, CENSUS, &q, parse_census).unwrap_or_default();
        houses.retain(|h| heading(&q).is_none_or(|d| heading(&h.name) == Some(d)));
        hits.splice(0..0, houses);
        hits.truncate(MAX_HITS);
    }
    Ok(hits)
}

pub fn search(query: &str) -> Result<Vec<Hit>, String> {
    search_with(&net::HttpClient::new(net::NetPolicy::default()), query)
}
