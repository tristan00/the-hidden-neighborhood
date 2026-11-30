use crate::build::Projection;
use crate::found::{BuildingFact, Found};
use crate::json::{self, Json};
use crate::layers::{self, Bbox, Endpoint, Item};
use crate::parcels::Provider;
use area::GarageRecord;
use std::path::Path;
use std::sync::OnceLock;

pub struct Row {
    pub provider: Provider,
    fields: [&'static str; 5],
}

pub fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn rows() -> &'static [Row] {
    static R: OnceLock<Vec<Row>> = OnceLock::new();
    R.get_or_init(|| {
        let j = json::parse(include_str!("../models/counties.json")).expect("the county catalogue is JSON");
        j.as_arr().unwrap_or(&[]).iter().filter_map(row).collect()
    })
}

fn row(j: &Json) -> Option<Row> {
    let s = |k: &str| leak(j.get(k).and_then(Json::as_str).unwrap_or("").to_string());
    let b: Vec<f64> = j.get("bbox")?.as_arr()?.iter().filter_map(Json::as_f64).collect();
    let &[south, west, north, east] = &b[..] else { return None };
    let fields = ["wall", "roof", "garage", "year", "storeys"].map(s);
    let ask = fields.iter().filter(|f| !f.is_empty()).copied().collect::<Vec<_>>().join(",");
    Some(Row {
        provider: Provider {
            id: s("id"),
            title: s("title"),
            covers: (south, west, north, east),
            endpoint: Endpoint::ArcGis { url: s("url"), filter: "1=1", fields: leak(ask) },
            storeys: None,
            year: None,
            use_field: None,
            residential: |_| true,
        },
        fields,
    })
}

pub fn covering(lat: f64, lon: f64) -> impl Iterator<Item = &'static Row> {
    rows().iter().filter(move |r| { let (s, w, n, e) = r.provider.covers; (s..=n).contains(&lat) && (w..=e).contains(&lon) })
}

fn text(i: &Item, k: &str) -> String {
    let s = i.str(k).trim();
    if s.is_empty() { i.num(k).map_or(String::new(), |n| n.to_string()) } else { s.to_string() }
}

pub fn garage(value: &str) -> Option<GarageRecord> {
    let t = value.to_ascii_lowercase();
    let attached = if t.contains("att") || t.contains("built") || t.contains("basement") { Some(true) } else if t.contains("det") { Some(false) } else { None };
    let n: Option<f64> = t.split(|c: char| !c.is_ascii_digit() && c != '.').find_map(|w| w.parse().ok());
    let cars = match n {
        Some(n) if (1.0..6.5).contains(&n) => n.round() as u8,
        Some(n) if (140.0..2500.0).contains(&n) => ((n / 230.0).round() as u8).clamp(1, 4),
        Some(_) => return None,
        None if attached.is_some() => 1,
        None => return None,
    };
    Some(GarageRecord { cars, attached })
}

pub fn read(r: &Row, bbox: Bbox, proj: &Projection, cache_dir: &Path) -> Result<Found, String> {
    let j = layers::fetch(&format!("county_{}", r.provider.id), &r.provider.endpoint, bbox, cache_dir)?;
    let mut out = Found { title: r.provider.title.to_string(), ..Default::default() };
    for i in &layers::items(&j, proj) {
        let [wall, roof, cars, year, storeys] = r.fields.map(|k| if k.is_empty() { String::new() } else { text(i, k) });
        let fact = BuildingFact {
            storeys: crate::parcels::parse_storeys(&storeys),
            year: year.parse::<f64>().ok().filter(|y| (1700.0..=2100.0).contains(y)).map(|y| y as u16),
            wall: layers::siding(&wall),
            roof: layers::covering(&roof),
            garage: Some(&cars).filter(|c| !c.is_empty()).and_then(|c| garage(&format!("{c} {}", r.fields[2]))),
            ..Default::default()
        };
        out.buildings.extend(i.areas().map(|(r, _)| BuildingFact { at: r.clone(), ..fact.clone() }));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garages_read_from_counts_areas_and_words() {
        assert_eq!(garage("2"), Some(GarageRecord { cars: 2, attached: None }));
        assert_eq!(garage("484"), Some(GarageRecord { cars: 2, attached: None }));
        assert_eq!(garage("Attached Garage"), Some(GarageRecord { cars: 1, attached: Some(true) }));
        assert_eq!(garage("0"), None);
        assert_eq!(garage("None"), None);
        assert_eq!(garage("420 AttGarSF"), Some(GarageRecord { cars: 2, attached: Some(true) }));
        assert_eq!(garage("0 AttGarSF"), None);
    }

    #[test]
    fn the_catalogue_reads() {
        assert!(rows().iter().all(|r| r.provider.id.len() > 2 && r.provider.covers.0 < r.provider.covers.2));
    }
}
