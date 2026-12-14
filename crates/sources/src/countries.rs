//! The country a point lies in, from a world map of country outlines fetched by code (defs
//! countries.toml). A manifest that names the countries its service covers is used only for a
//! place inside one of them: national services answer blank, black or fill images, or errors,
//! outside their own country, and a rectangle around a country covers its neighbours too.

use crate::net;
use map::defs;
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
    /// a point in no outline takes the country whose outline is nearest within this (m): the
    /// outlines are generalised and leave harbours and river mouths of coastal cities outside
    near_m: f64,
    /// metres per degree used only to widen each outline's box before the nearest outline is
    /// measured (a round figure; the measure itself is exact)
    box_m_per_deg: f64,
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

/// distance (m) from a point to a segment, on a local equirectangular plane (metres per degree
/// of latitude from the mean earth radius R1 = 6 371 008.8 m of the WGS 84 ellipsoid, IUGG/Moritz,
/// "Geodetic Reference System 1980", Bulletin Geodesique 54 (1980); short distances only)
fn seg_m(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    const M_PER_DEG: f64 = 6_371_008.8 * std::f64::consts::PI / 180.0;
    let k = p.1.to_radians().cos();
    let (ax, ay, bx, by, px, py) = (a.0 * k, a.1, b.0 * k, b.1, p.0 * k, p.1);
    let (dx, dy) = (bx - ax, by - ay);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    ((px - ax - t * dx).hypot(py - ay - t * dy)) * M_PER_DEG
}

/// the code of the country holding the point; a point in no outline (a harbour the generalised
/// coast leaves out) takes the nearest outline within `near_m`; None at sea
pub fn at(lat: f64, lon: f64) -> Result<Option<String>> {
    let p = Point::new(lon, lat);
    let w = world()?;
    if let Some((c, _)) = w.iter().find(|(_, m)| m.contains(&p)) {
        return Ok(Some(c.clone()));
    }
    let d = defs::once(&D, "countries");
    let near = d.near_m;
    // only outlines whose box reaches within near_m are measured
    let deg = near / d.box_m_per_deg / lat.to_radians().cos().max(0.01);
    let mut best: Option<(f64, &String)> = None;
    for (c, m) in w {
        let Some(bb) = geo::BoundingRect::bounding_rect(m) else { continue };
        if lon < bb.min().x - deg || lon > bb.max().x + deg || lat < bb.min().y - deg || lat > bb.max().y + deg {
            continue;
        }
        for poly in &m.0 {
            for ring in std::iter::once(poly.exterior()).chain(poly.interiors()) {
                for l in ring.lines() {
                    let d = seg_m((lon, lat), (l.start.x, l.start.y), (l.end.x, l.end.y));
                    if d <= near && best.is_none_or(|(b, _)| d < b) {
                        best = Some((d, c));
                    }
                }
            }
        }
    }
    Ok(best.map(|(_, c)| c.clone()))
}
