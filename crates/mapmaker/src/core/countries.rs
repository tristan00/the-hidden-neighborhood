//! The country a point lies in, from a world map of country outlines fetched by code (defs
//! countries.toml). A manifest that names the countries its service covers is used only for a
//! place inside one of them: national services answer blank, black or fill images, or errors,
//! outside their own country, and a rectangle around a country covers its neighbours too.

use crate::core::{defs, net};
use anyhow::{Context, Result};
use geo::{Contains, MultiPolygon, Point, Polygon};
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// GeoJSON of country outlines
    url: String,
    /// property holding the country's code
    code_field: String,
}

static D: OnceLock<Def> = OnceLock::new();
static WORLD: OnceLock<Vec<(String, MultiPolygon<f64>)>> = OnceLock::new();

fn ring(v: &serde_json::Value) -> Vec<(f64, f64)> {
    v.as_array().map(|a| a.iter().filter_map(|p| Some((p[0].as_f64()?, p[1].as_f64()?))).collect()).unwrap_or_default()
}

fn polygon(rings: &serde_json::Value) -> Option<Polygon<f64>> {
    let rs = rings.as_array()?;
    let outer = ring(rs.first()?);
    Some(Polygon::new(outer.into(), rs.iter().skip(1).map(|r| ring(r).into()).collect()))
}

fn world() -> Result<&'static Vec<(String, MultiPolygon<f64>)>> {
    if let Some(w) = WORLD.get() {
        return Ok(w);
    }
    let d = defs::once(&D, "countries");
    let path = net::cache_root().join("countries").join(format!("{}.geojson", net::hash8(&d.url)));
    let (b, _) = net::cached_bytes(&path, || net::get(&d.url))?;
    let v: serde_json::Value = serde_json::from_slice(&b).context("country outlines")?;
    let mut out = vec![];
    for f in v["features"].as_array().context("country outlines: no features")? {
        let code = f["properties"][&d.code_field].as_str().unwrap_or("").to_string();
        let g = &f["geometry"];
        let polys: Vec<Polygon<f64>> = match g["type"].as_str() {
            Some("Polygon") => polygon(&g["coordinates"]).into_iter().collect(),
            Some("MultiPolygon") => g["coordinates"].as_array().map(|a| a.iter().filter_map(polygon).collect()).unwrap_or_default(),
            _ => vec![],
        };
        if !code.is_empty() && !polys.is_empty() {
            out.push((code, MultiPolygon(polys)));
        }
    }
    let _ = WORLD.set(out);
    Ok(WORLD.get().expect("set above"))
}

/// the code of the country holding the point, or None at sea or off the outlines
pub fn at(lat: f64, lon: f64) -> Result<Option<String>> {
    let p = Point::new(lon, lat);
    Ok(world()?.iter().find(|(_, m)| m.contains(&p)).map(|(c, _)| c.clone()))
}
