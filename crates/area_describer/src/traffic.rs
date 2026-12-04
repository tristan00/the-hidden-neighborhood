use crate::build::{v2, Projection};
use crate::found::{Found, StreetFact};
use crate::layers::{self, Endpoint, Shape, within};
use crate::net::{enc, HttpClient};
use area::Vec2;
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::sync::OnceLock;

#[derive(Clone, Debug, Deserialize)]
pub struct Provider {
    pub name: String,
    pub covers: (f64, f64, f64, f64),
    pub url: String,
    pub fields: Vec<String>,
    pub name_field: String,
    pub attribution: String,
}

fn providers() -> &'static [Provider] {
    static P: OnceLock<Vec<Provider>> = OnceLock::new();
    P.get_or_init(|| serde_json::from_str(include_str!("../models/aadt.json")).expect("aadt.json is valid JSON"))
}

pub fn covers(lat: f64, lon: f64) -> bool {
    crate::os_openmap::covers(lat, lon)
        || crate::swiss::covers(lat, lon)
        || providers().iter().any(|p| within(lat, lon, p.covers))
}

pub fn fetch(http: &HttpClient, lat: f64, lon: f64, proj: &Projection) -> Result<Found, String> {
    if crate::os_openmap::covers(lat, lon) {
        return uk_dft(http, lat, lon, proj);
    }
    if crate::swiss::covers(lat, lon) {
        if let Ok(found) = ch_are_aadt(http, proj) {
            return Ok(found);
        }
    }
    for p in providers().iter().filter(|p| within(lat, lon, p.covers)) {
        if let Ok(found) = arcgis_aadt(http, p, proj) {
            return Ok(found);
        }
    }
    Err("no open AADT traffic data in square".into())
}

fn parse_u32(v: &Value) -> Option<u32> {
    v.as_u64()
        .or_else(|| v.as_f64().filter(|x| x.is_finite() && *x > 0.0).map(|x| x.round() as u64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()).filter(|x| x.is_finite() && *x > 0.0).map(|x| x.round() as u64))
        .filter(|&n| n > 0 && n < 1_000_000)
        .map(|n| n as u32)
}

fn arcgis_aadt(http: &HttpClient, p: &Provider, proj: &Projection) -> Result<Found, String> {
    let mut fields = p.fields.clone();
    if !p.name_field.is_empty() && !fields.contains(&p.name_field) {
        fields.push(p.name_field.clone());
    }
    let ep = Endpoint::ArcGis { url: Cow::Owned(p.url.clone()), filter: Cow::Borrowed("1=1"), fields: Cow::Owned(fields.join(",")) };
    let j = layers::fetch(http, &p.name, &ep, crate::lidar::buffered(proj.bbox(), 40.0))?;
    let mut out = Found { title: p.attribution.clone(), source: crate::authority::SourceKind::Register, ..Default::default() };
    for item in layers::items(&j, proj) {
        let Some(aadt) = p.fields.iter().find_map(|k| item.num(k).filter(|&x| x > 0.0 && x < 1_000_000.0).map(|x| x.round() as u32)) else { continue };
        let name = (!p.name_field.is_empty()).then(|| item.str(&p.name_field).trim()).filter(|s| !s.is_empty()).map(str::to_string);
        for pt in item.points() {
            out.streets.push(StreetFact { line: vec![pt], aadt: Some(aadt), name: name.clone(), ..Default::default() });
        }
        for seg in item.lines() {
            out.streets.push(StreetFact { line: seg.clone(), aadt: Some(aadt), name: name.clone(), ..Default::default() });
        }
    }
    if out.streets.is_empty() {
        Err(format!("{}: no traffic counts in square", p.name))
    } else {
        Ok(out)
    }
}

fn uk_dft(http: &HttpClient, lat: f64, lon: f64, proj: &Projection) -> Result<Found, String> {
    let codes = crate::demographics::uk_postcode_codes(http, lat, lon)?;
    let ons = codes.get("admin_district").and_then(Value::as_str).ok_or("DfT: missing admin_district")?;
    let las = http.get_json(&format!("https://roadtraffic.dft.gov.uk/api/local-authorities?filter[ons_code]={}", enc(ons)), 25, 2)?;
    let la_id = las.as_array().and_then(|a| a.first()).and_then(|r| r.get("id")).and_then(Value::as_u64).ok_or("DfT: no local authority match")?;
    let mut out = Found { title: "DfT Road Traffic Statistics AADF (Open Government Licence v3)".into(), source: crate::authority::SourceKind::Register, ..Default::default() };
    let pad = 800.0f32;
    let size = proj.size as f32;
    for year in [2024u32, 2023] {
        let u = format!("https://roadtraffic.dft.gov.uk/api/average-annual-daily-flow?filter[local_authority_id]={la_id}&filter[year]={year}&page[size]=500");
        let Ok(v) = http.get_json(&u, 30, 2) else { continue };
        let Some(rows) = v.get("data").and_then(Value::as_array) else { continue };
        for r in rows {
            let Some(la) = r.get("latitude").and_then(|x| x.as_f64().or_else(|| x.as_str()?.parse().ok())) else { continue };
            let Some(lo) = r.get("longitude").and_then(|x| x.as_f64().or_else(|| x.as_str()?.parse().ok())) else { continue };
            let Some(aadt) = r.get("all_motor_vehicles").and_then(parse_u32) else { continue };
            let pt = v2(proj.project((la, lo)));
            if pt.x >= -pad && pt.y >= -pad && pt.x <= size + pad && pt.y <= size + pad {
                let name = r.get("road_name").and_then(Value::as_str).map(str::to_string);
                out.streets.push(StreetFact { line: vec![Vec2::new(pt.x, pt.y)], aadt: Some(aadt), name, ..Default::default() });
            }
        }
        if !out.streets.is_empty() {
            return Ok(out);
        }
    }
    Err("DfT: no AADF count points near square".into())
}

fn ch_are_aadt(http: &HttpClient, proj: &Projection) -> Result<Found, String> {
    let (s, w, n, e) = crate::lidar::buffered(proj.bbox(), 40.0);
    let url = format!(
        "https://api3.geo.admin.ch/rest/services/api/MapServer/identify?geometry={w:.6},{s:.6},{e:.6},{n:.6}&geometryType=esriGeometryEnvelope&layers=all:ch.are.belastung-personenverkehr-strasse&sr=4326&tolerance=0&returnGeometry=true&geometryFormat=geojson"
    );
    let j = http.get_json(&url, 30, 2)?;
    let results = j.get("results").and_then(Value::as_array).ok_or("CH ARE AADT: missing results")?;
    let mut out = Found { title: "Swiss Federal Office for Spatial Development (ARE) Traffic Load (geo.admin.ch)".into(), source: crate::authority::SourceKind::Register, ..Default::default() };
    for r in results {
        let Some(aadt) = r.get("properties").and_then(|p| p.get("dtv_fzg").or_else(|| p.get("dwv_fzg"))).and_then(parse_u32) else { continue };
        if let Some(geom) = r.get("geometry") {
            for shape in layers::shapes(geom, proj) {
                if let Shape::Line(seg) = shape {
                    out.streets.push(StreetFact { line: seg, aadt: Some(aadt), name: None, ..Default::default() });
                }
            }
        }
    }
    if out.streets.is_empty() {
        Err("CH ARE AADT: no traffic counts in square".into())
    } else {
        Ok(out)
    }
}
