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
struct Entry {
    code: String,
    iso2: String,
    poly: MultiPolygon<f64>,
}
static WORLD: OnceLock<Vec<Entry>> = OnceLock::new();

fn ring(v: &serde_json::Value) -> Vec<(f64, f64)> {
    v.as_array().map(|a| a.iter().filter_map(|p| Some((p[0].as_f64()?, p[1].as_f64()?))).collect()).unwrap_or_default()
}

fn polygon(rings: &serde_json::Value) -> Option<Polygon<f64>> {
    let rs = rings.as_array()?;
    let outer = ring(rs.first()?);
    Some(Polygon::new(outer.into(), rs.iter().skip(1).map(|r| ring(r).into()).collect()))
}

fn world() -> Result<&'static Vec<Entry>> {
    if let Some(w) = WORLD.get() {
        return Ok(w);
    }
    let d = defs::once(&D, "countries");
    let path = net::cache_root().join("countries").join(format!("{}.geojson", net::hash8(&d.url)));
    let (b, _) = net::cached_bytes(&path, || net::get(&d.url))?;
    let v: serde_json::Value = serde_json::from_slice(&b).context("country outlines")?;
    let mut out = vec![];
    for f in v["features"].as_array().context("country outlines: no features")? {
        let props = &f["properties"];
        let code = props[&d.code_field].as_str().unwrap_or("").to_string();
        let iso2 = props["ISO_A2_EH"]
            .as_str()
            .filter(|s| s.len() == 2 && *s != "-99")
            .or_else(|| props["ISO_A2"].as_str().filter(|s| s.len() == 2 && *s != "-99"))
            .unwrap_or("")
            .to_string();
        let g = &f["geometry"];
        let polys: Vec<Polygon<f64>> = match g["type"].as_str() {
            Some("Polygon") => polygon(&g["coordinates"]).into_iter().collect(),
            Some("MultiPolygon") => g["coordinates"].as_array().map(|a| a.iter().filter_map(polygon).collect()).unwrap_or_default(),
            _ => vec![],
        };
        if !code.is_empty() && !polys.is_empty() {
            out.push(Entry { code, iso2, poly: MultiPolygon(polys) });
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

fn find(lat: f64, lon: f64) -> Result<Option<&'static Entry>> {
    let p = Point::new(lon, lat);
    let w = world()?;
    if let Some(e) = w.iter().find(|e| e.poly.contains(&p)) {
        return Ok(Some(e));
    }
    let d = defs::once(&D, "countries");
    let near = d.near_m;
    // only outlines whose box reaches within near_m are measured
    let deg = near / d.box_m_per_deg / lat.to_radians().cos().max(0.01);
    let mut best: Option<(f64, &Entry)> = None;
    for e in w {
        let Some(bb) = geo::BoundingRect::bounding_rect(&e.poly) else { continue };
        if lon < bb.min().x - deg || lon > bb.max().x + deg || lat < bb.min().y - deg || lat > bb.max().y + deg {
            continue;
        }
        for poly in &e.poly.0 {
            for ring in std::iter::once(poly.exterior()).chain(poly.interiors()) {
                for l in ring.lines() {
                    let dist = seg_m((lon, lat), (l.start.x, l.start.y), (l.end.x, l.end.y));
                    if dist <= near && best.is_none_or(|(b, _)| dist < b) {
                        best = Some((dist, e));
                    }
                }
            }
        }
    }
    Ok(best.map(|(_, e)| e))
}

/// the code of the country holding the point; a point in no outline (a harbour the generalised
/// coast leaves out) takes the nearest outline within `near_m`; None at sea
pub fn at(lat: f64, lon: f64) -> Result<Option<String>> {
    Ok(find(lat, lon)?.map(|e| e.code.clone()))
}

/// the ISO 3166-1 alpha-2 code of the country holding the point (e.g. "DK", "FR", "US")
pub fn iso2_at(lat: f64, lon: f64) -> Result<Option<String>> {
    Ok(find(lat, lon)?.and_then(|e| (!e.iso2.is_empty()).then(|| e.iso2.clone())))
}
