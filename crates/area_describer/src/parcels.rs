use crate::layers::{self, Bbox, Endpoint};
use crate::osm::LatLon;
use serde::Deserialize;
use serde_json::Value;
use std::sync::OnceLock;

#[derive(Default, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ResidentialRule {
    #[default]
    Any,
    Eq { values: Vec<String> },
    Prefix { values: Vec<String>, #[serde(default)] exclude: Vec<String> },
    Suffix { values: Vec<String> },
    Contains { values: Vec<String>, #[serde(default)] ignore_case: bool },
    CsvEq { value: String },
    NumLt { max: u16 },
    AnyOf { rules: Vec<ResidentialRule> },
}

impl ResidentialRule {
    pub fn matches(&self, code: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Eq { values } => values.iter().any(|v| code.trim() == v),
            Self::Prefix { values, exclude } => values.iter().any(|p| code.starts_with(p)) && !exclude.iter().any(|e| code == e),
            Self::Suffix { values } => values.iter().any(|s| code.ends_with(s)),
            Self::Contains { values, ignore_case } => {
                if *ignore_case {
                    let up = code.to_ascii_uppercase();
                    values.iter().any(|k| up.contains(&k.to_ascii_uppercase()))
                } else {
                    values.iter().any(|k| code.contains(k))
                }
            }
            Self::CsvEq { value } => code.split(',').any(|p| p.trim() == value),
            Self::NumLt { max } => code.trim().parse::<u16>().is_ok_and(|n| n < *max),
            Self::AnyOf { rules } => rules.iter().any(|r| r.matches(code)),
        }
    }
}

#[derive(Deserialize)]
pub struct Provider {
    pub id: String,
    pub title: String,
    pub covers: (f64, f64, f64, f64),
    pub endpoint: Endpoint,
    #[serde(default)]
    pub storeys: Option<String>,
    #[serde(default)]
    pub year: Option<String>,
    #[serde(default)]
    pub use_field: Option<String>,
    #[serde(default)]
    pub residential: ResidentialRule,
}

pub fn providers() -> &'static [Provider] {
    static P: OnceLock<Vec<Provider>> = OnceLock::new();
    P.get_or_init(|| serde_json::from_str(include_str!("../models/parcels.json")).expect("parcels.json is valid JSON"))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Parcel {
    pub ring: Vec<LatLon>,
    pub storeys: Option<f32>,
    pub year_built: Option<u16>,
    pub residential: bool,
    pub surveyed: bool,
    pub source: String,
}

pub fn providers_for(lat: f64, lon: f64) -> Vec<&'static Provider> {
    providers()
        .iter()
        .filter(|p| p.covers.0 <= lat && lat <= p.covers.2 && p.covers.1 <= lon && lon <= p.covers.3)
        .filter(|p| !(crate::swiss::covers(lat, lon) && p.id == "fr_cadastre"))
        .filter(|p| p.id != "nl_brk" || crate::borders::in_netherlands(lat, lon))
        .collect()
}

pub fn parse_storeys(v: &str) -> Option<f32> {
    let v = v.trim();
    let end = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    let n: f32 = v[..end].parse().ok()?;
    let extra = match v[end..].trim().chars().next() {
        Some('H') | Some('h') | Some('A') | Some('a') => 0.5,
        _ => 0.0,
    };
    let s = n + extra;
    (s > 0.0 && s <= 60.0).then_some(s)
}

pub fn fetch(http: &crate::net::HttpClient, p: &Provider, bbox: Bbox) -> Result<Value, String> {
    layers::fetch(http, &format!("parcels_{}", p.id), &p.endpoint, bbox)
}

pub fn parse(p: &Provider, j: &Value) -> Vec<Parcel> {
    let mut out: Vec<Parcel> = Vec::new();
    for f in j.get("features").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
        let Some(ring) = f.get("geometry").and_then(layers::geojson_outer_ring) else { continue };
        let props = f.get("properties");
        let field = |k: Option<&str>| k.and_then(|k| props.and_then(|q| q.get(k)));
        let storeys = field(p.storeys.as_deref()).and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|n| n.to_string()))).and_then(|s| parse_storeys(&s));
        let year_built = field(p.year.as_deref())
            .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().get(..4)).and_then(|s| s.parse().ok())))
            .filter(|y| (1600.0..=2100.0).contains(y))
            .map(|y| y as u16);
        let residential = match p.use_field.as_deref() {
            Some(k) => {
                let code = field(Some(k)).and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|n| format!("{n}")))).unwrap_or_default();
                p.residential.matches(&code)
            }
            None => true,
        };
        let parcel = Parcel { ring, storeys, year_built, residential, surveyed: true, source: p.title.clone() };
        if let Some(same) = out.iter_mut().find(|q| q.ring == parcel.ring) {
            same.storeys = match (same.storeys, parcel.storeys) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            same.year_built = match (same.year_built, parcel.year_built) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            same.residential |= parcel.residential;
            continue;
        }
        out.push(parcel);
    }
    out.sort_by(|a, b| a.ring[0].0.total_cmp(&b.ring[0].0).then(a.ring[0].1.total_cmp(&b.ring[0].1)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parcel_providers_load_and_match_rules() {
        assert_eq!(providers().len(), 40);
        let rule = |id: &str| &providers().iter().find(|p| p.id == id).unwrap().residential;
        assert!(rule("nyc_mappluto").matches("01") && !rule("nyc_mappluto").matches("05"));
        assert!(rule("ga_fulton").matches("101") && !rule("ga_fulton").matches("100"));
        assert!(rule("wi").matches("2, 1") && !rule("wi").matches("2, 3"));
        assert!(rule("fl").matches("01") && !rule("fl").matches("10"));
        assert!(rule("ut_slco").matches("Residential Single") && rule("ut_slco").matches("Low Condo"));
        assert!(rule("co_denver").matches("sfr detached") && !rule("co_denver").matches("commercial"));
        assert!(rule("or_metro").matches("SFR") && !rule("or_metro").matches("COM"));
    }
}
