use crate::net;
use map::defs;
use anyhow::{Context, Result};
use geo::{BoundingRect, Contains, MultiPolygon, Point, Polygon, Rect};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    url: String,
    code_field: String,
    near_m: f64,
    box_m_per_deg: f64,
}

static D: OnceLock<Def> = OnceLock::new();
struct Entry {
    code: String,
    iso2: String,
    bb: Rect<f64>,
    poly: MultiPolygon<f64>,
}
static WORLD: OnceLock<Vec<Entry>> = OnceLock::new();

#[derive(Deserialize)]
struct FeatureCollection {
    features: Vec<Feature>,
}

#[derive(Deserialize)]
struct Feature {
    #[serde(default)]
    properties: HashMap<String, serde_json::Value>,
    geometry: Option<RawGeom>,
}

#[derive(Deserialize)]
#[serde(tag = "type", content = "coordinates")]
enum RawGeom {
    Polygon(Vec<Vec<[f64; 2]>>),
    MultiPolygon(Vec<Vec<Vec<[f64; 2]>>>),
}

fn build_poly(rings: Vec<Vec<[f64; 2]>>) -> Option<Polygon<f64>> {
    let mut it = rings.into_iter().map(|r| r.into_iter().map(|p| (p[0], p[1])).collect::<Vec<_>>().into());
    let outer = it.next()?;
    Some(Polygon::new(outer, it.collect()))
}

fn world() -> Result<&'static Vec<Entry>> {
    if let Some(w) = WORLD.get() {
        return Ok(w);
    }
    let d = defs::once(&D, "countries");
    let path = net::cache_root().join("countries").join(format!("{}.geojson", net::hash8(&d.url)));
    let (b, _) = net::cached_bytes(&path, || net::get(&d.url))?;
    let fc: FeatureCollection = serde_json::from_slice(&b).context("country outlines")?;
    let mut out = Vec::with_capacity(fc.features.len());
    for f in fc.features {
        let code = f.properties.get(&d.code_field).and_then(|v| v.as_str()).unwrap_or("").to_string();
        if code.is_empty() {
            continue;
        }
        let iso2 = f
            .properties
            .get("ISO_A2_EH")
            .and_then(|v| v.as_str())
            .filter(|s| s.len() == 2 && *s != "-99")
            .or_else(|| f.properties.get("ISO_A2").and_then(|v| v.as_str()).filter(|s| s.len() == 2 && *s != "-99"))
            .unwrap_or("")
            .to_string();
        let polys: Vec<Polygon<f64>> = match f.geometry {
            Some(RawGeom::Polygon(rings)) => build_poly(rings).into_iter().collect(),
            Some(RawGeom::MultiPolygon(mp)) => mp.into_iter().filter_map(build_poly).collect(),
            None => vec![],
        };
        if polys.is_empty() {
            continue;
        }
        let poly = MultiPolygon(polys);
        let Some(bb) = poly.bounding_rect() else { continue };
        out.push(Entry { code, iso2, bb, poly });
    }
    let _ = WORLD.set(out);
    Ok(WORLD.get().expect("set above"))
}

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
    if let Some(e) = w.iter().find(|e| lon >= e.bb.min().x && lon <= e.bb.max().x && lat >= e.bb.min().y && lat <= e.bb.max().y && e.poly.contains(&p)) {
        return Ok(Some(e));
    }
    let d = defs::once(&D, "countries");
    let near = d.near_m;
    let deg = near / d.box_m_per_deg / lat.to_radians().cos().max(0.01);
    let mut best: Option<(f64, &Entry)> = None;
    for e in w {
        let bb = e.bb;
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

pub fn at(lat: f64, lon: f64) -> Result<Option<String>> {
    Ok(find(lat, lon)?.map(|e| e.code.clone()))
}

pub fn iso2_at(lat: f64, lon: f64) -> Result<Option<String>> {
    Ok(find(lat, lon)?.and_then(|e| (!e.iso2.is_empty()).then(|| e.iso2.clone())))
}
