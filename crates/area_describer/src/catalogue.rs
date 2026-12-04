use crate::build::Projection;
use crate::found::{BuildingFact, Found};
use crate::layers::{self, Bbox, Endpoint, Item};
use crate::observations;
use crate::parcels::{Provider, ResidentialRule};
use area::{Barrier, BarrierKind, Fixture, FixtureKind, GarageRecord, Ground, GroundKind, Kerb, Tree};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;

pub struct Row {
    pub provider: Provider,
    fields: [String; 5],
}

pub struct Asset {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub covers: Bbox,
    pub endpoint: Endpoint,
    species: String,
    dbh: String,
    text: String,
}

fn rows() -> &'static [Row] {
    static R: OnceLock<Vec<Row>> = OnceLock::new();
    R.get_or_init(|| {
        let j: Value = serde_json::from_str(include_str!("../models/counties.json")).expect("the county catalogue is JSON");
        j.as_array().map_or(&[][..], Vec::as_slice).iter().filter_map(row).collect()
    })
}

fn row(j: &Value) -> Option<Row> {
    let s = |k: &str| j.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let b: Vec<f64> = j.get("bbox")?.as_array()?.iter().filter_map(Value::as_f64).collect();
    let &[south, west, north, east] = &b[..] else { return None };
    let fields = ["wall", "roof", "garage", "year", "storeys"].map(s);
    let ask = fields.iter().filter(|f| !f.is_empty()).map(String::as_str).collect::<Vec<_>>().join(",");
    Some(Row {
        provider: Provider {
            id: s("id"),
            title: s("title"),
            covers: (south, west, north, east),
            endpoint: Endpoint::ArcGis { url: Cow::Owned(s("url")), filter: Cow::Borrowed("1=1"), fields: Cow::Owned(ask) },
            storeys: (!fields[4].is_empty()).then(|| fields[4].clone()),
            year: (!fields[3].is_empty()).then(|| fields[3].clone()),
            use_field: None,
            residential: ResidentialRule::Any,
        },
        fields,
    })
}

pub fn covering(lat: f64, lon: f64) -> impl Iterator<Item = &'static Row> {
    rows().iter().filter(move |r| layers::within(lat, lon, r.provider.covers))
}

fn text(i: &Item, k: &str) -> String {
    let s = i.str(k).trim();
    if s.is_empty() { i.num(k).map_or(String::new(), |n| n.to_string()) } else { s.to_string() }
}

fn is_absent(s: &str) -> bool {
    let t = s.trim().to_ascii_lowercase();
    t.is_empty() || matches!(t.as_str(), "none" | "no" | "n" | "n/a" | "na" | "null" | "false" | "unknown" | "-" | "0" | "0.0")
}

pub fn garage(value: &str) -> Option<GarageRecord> {
    let t = value.to_ascii_lowercase();
    let first = t.split_whitespace().next().unwrap_or("");
    if is_absent(first) || is_absent(&t) {
        return None;
    }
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

pub fn read(http: &crate::net::HttpClient, r: &Row, bbox: Bbox, proj: &Projection) -> Result<(Found, Vec<crate::parcels::Parcel>), String> {
    let j = layers::fetch(http, &format!("county_{}", r.provider.id), &r.provider.endpoint, bbox)?;
    let parcels = crate::parcels::parse(&r.provider, &j);
    let mut out = Found { title: r.provider.title.clone(), source: crate::authority::SourceKind::Register, ..Default::default() };
    for i in &layers::items(&j, proj) {
        let [wall, roof, cars, year, storeys] = r.fields.each_ref().map(|k| if k.is_empty() { String::new() } else { text(i, k) });
        let fact = BuildingFact {
            storeys: crate::parcels::parse_storeys(&storeys),
            year: year.parse::<f64>().ok().filter(|y| (1700.0..=2100.0).contains(y)).map(|y| y as u16),
            wall: layers::siding(&wall),
            roof: layers::covering(&roof),
            garage: (!is_absent(&cars)).then(|| garage(&format!("{cars} {}", r.fields[2]))).flatten(),
            ..Default::default()
        };
        out.buildings.extend(i.areas().map(|(r, _)| BuildingFact { at: r.clone(), ..fact.clone() }));
    }
    Ok((out, parcels))
}

fn assets() -> &'static [Asset] {
    static A: OnceLock<Vec<Asset>> = OnceLock::new();
    A.get_or_init(|| {
        let j: Value = serde_json::from_str(include_str!("../models/assets.json")).expect("the asset catalogue is JSON");
        j.as_array().map_or(&[][..], Vec::as_slice).iter().filter_map(asset_row).collect()
    })
}

fn asset_row(j: &Value) -> Option<Asset> {
    let s = |k: &str| j.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let b: Vec<f64> = j.get("bbox")?.as_array()?.iter().filter_map(Value::as_f64).collect();
    let &[south, west, north, east] = &b[..] else { return None };
    let (species, dbh, text) = (s("species"), s("dbh"), s("text"));
    let mut cols = vec!["OBJECTID"];
    for c in [&species, &dbh, &text] {
        if !c.is_empty() {
            cols.push(c.as_str());
        }
    }
    let filter = j.get("filter").and_then(Value::as_str).unwrap_or("1=1").to_string();
    let fields = cols.join(",");
    Some(Asset {
        id: format!("asset_{}", j.get("id")?.as_str()?),
        kind: s("kind"),
        title: s("title"),
        covers: (south, west, north, east),
        endpoint: Endpoint::ArcGis { url: Cow::Owned(s("url")), filter: Cow::Owned(filter), fields: Cow::Owned(fields) },
        species,
        dbh,
        text,
    })
}

pub fn assets_covering(lat: f64, lon: f64) -> Vec<&'static Asset> {
    let mut hit: Vec<&'static Asset> = assets().iter().filter(|a| layers::within(lat, lon, a.covers)).collect();
    hit.sort_by(|a, b| ((a.covers.2 - a.covers.0) * (a.covers.3 - a.covers.1)).total_cmp(&((b.covers.2 - b.covers.0) * (b.covers.3 - b.covers.1))));
    let mut seen: HashMap<&'static str, usize> = HashMap::new();
    hit.retain(|a| {
        let n = seen.entry(a.kind.as_str()).or_insert(0);
        *n += 1;
        *n <= 2
    });
    hit
}

fn sign_of(raw: &str) -> (FixtureKind, Option<u16>) {
    let t = raw.to_ascii_uppercase();
    if t.contains("STOP") || t.starts_with("R1-1") {
        (FixtureKind::StopSign, None)
    } else if t.contains("YIELD") || t.starts_with("R1-2") {
        (FixtureKind::GiveWay, None)
    } else if t.contains("SPEED") || t.starts_with("R2-1") {
        let mph = t.split(|c: char| !c.is_ascii_digit()).filter_map(|w| w.parse::<f32>().ok()).find(|n| (5.0..=85.0).contains(n));
        (FixtureKind::SpeedLimit, mph.map(|n| (n * 1.609344).round() as u16))
    } else if t.contains("STREET NAME") || t.starts_with("D3-") {
        (FixtureKind::StreetNameSign, None)
    } else {
        (FixtureKind::TrafficSign, None)
    }
}

fn dbh_m(col: &str, covers: Bbox, raw: f64) -> Option<f32> {
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let low = col.to_ascii_lowercase();
    let clat = 0.5 * (covers.0 + covers.2);
    let clon = 0.5 * (covers.1 + covers.3);
    let metric = low.contains("cm") || (!low.contains("in") && !crate::export::in_us(clat, clon));
    Some((if !metric && raw <= 80.0 { raw * 0.0254 } else { raw * 0.01 }) as f32)
}

pub fn read_asset(http: &crate::net::HttpClient, a: &Asset, bbox: Bbox, proj: &Projection) -> Result<Found, String> {
    let j = layers::fetch(http, &a.id, &a.endpoint, bbox)?;
    let mut out = Found { title: a.title.clone(), source: crate::authority::SourceKind::Register, ..Default::default() };
    let fixed = match a.kind.as_str() {
        "hydrant" => Some(FixtureKind::Hydrant),
        "light" => Some(FixtureKind::StreetLight),
        "drain" => Some(FixtureKind::Drain),
        "manhole" => Some(FixtureKind::Manhole),
        "pole" => Some(FixtureKind::UtilityPole),
        "bench" => Some(FixtureKind::Bench),
        "postbox" => Some(FixtureKind::PostBox),
        "signal" => Some(FixtureKind::TrafficSignals),
        _ => None,
    };
    for i in &layers::items(&j, proj) {
        if let Some(k) = fixed {
            out.fixtures.extend(i.places().into_iter().map(|p| Fixture::at(k, p)));
        } else if a.kind == "sign" {
            let label = if a.text.is_empty() { String::new() } else { text(i, &a.text) };
            let (k, speed) = sign_of(&label);
            out.fixtures.extend(i.places().into_iter().map(|p| Fixture {
                speed_limit_kph: speed,
                text: (!label.is_empty() && k != FixtureKind::StopSign).then(|| label.clone()),
                ..Fixture::at(k, p)
            }));
        } else if a.kind == "tree" {
            let sp = if a.species.is_empty() { "" } else { i.str(&a.species) };
            let dbh = (!a.dbh.is_empty()).then(|| i.num(&a.dbh)).flatten().and_then(|d| dbh_m(&a.dbh, a.covers, d));
            out.public_trees = true;
            for p in i.points() {
                let mut t = Tree::at(p);
                observations::named(&mut t, sp);
                t.trunk_diameter_m = dbh;
                out.trees.push(t);
            }
        } else if a.kind == "curb" {
            out.kerbs.extend(i.lines().map(|l| Kerb { line: l.clone(), kind: None }));
        } else if a.kind == "wall" || a.kind == "fence" {
            let k = if a.kind == "wall" { BarrierKind::RetainingWall } else { BarrierKind::Fence };
            out.barriers.extend(i.lines().map(|l| Barrier { kind: k, line: l.clone(), height_m: None, material: None, form: None, colour: None, base: None }));
        } else if a.kind == "sidewalk" {
            for (o, h) in i.areas() {
                let mut g = Ground::new(GroundKind::Footway, o.clone());
                g.holes = h.clone();
                out.ground.push(g);
            }
        }
    }
    if let Some(k) = fixed {
        if out.fixtures.iter().filter(|f| f.kind == k).count() >= 8 {
            out.complete = vec![k];
        }
    } else if a.kind == "sign" && out.fixtures.iter().filter(|f| f.kind == FixtureKind::StopSign).count() >= 4 {
        out.complete = vec![FixtureKind::StopSign];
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
        assert_eq!(garage("None AttGarSF"), None);
        assert_eq!(garage("No AttGarSF"), None);
    }

    #[test]
    fn the_catalogue_reads() {
        assert!(rows().iter().all(|r| r.provider.id.len() > 2 && r.provider.covers.0 < r.provider.covers.2));
        assert!(assets().iter().all(|a| a.id.len() > 6 && a.covers.0 < a.covers.2 && a.covers.1 < a.covers.3));
        assert_eq!(sign_of("R1-1 STOP"), (FixtureKind::StopSign, None));
        assert_eq!(sign_of("SPEED LIMIT 25"), (FixtureKind::SpeedLimit, Some(40)));
    }

    #[test]
    fn dbh_units_respect_cm_suffix_and_non_us_bboxes() {
        let us = (42.0, -71.5, 42.5, -71.0);
        let ca = (50.8, -114.3, 51.2, -113.9);
        assert!((dbh_m("DBH_CM", us, 40.0).unwrap() - 0.40).abs() < 1e-5);
        assert!((dbh_m("DIAMETER", ca, 40.0).unwrap() - 0.40).abs() < 1e-5);
        assert!((dbh_m("DBH_in", ca, 20.0).unwrap() - 0.508).abs() < 1e-5);
        assert!((dbh_m("DBH", us, 20.0).unwrap() - 0.508).abs() < 1e-5);
        assert!((dbh_m("DBH", us, 100.0).unwrap() - 1.0).abs() < 1e-5);
    }
}
