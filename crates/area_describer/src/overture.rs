
use crate::atp::{self, BrandPoint, FetchInfo, Run};
use crate::net::HttpClient;
use serde_json::Value;
use std::time::Instant;

pub const CATALOG_URL: &str = "https://stac.overturemaps.org/catalog.json";
pub const MIN_CONFIDENCE: f64 = 0.5;

pub fn latest_release(http: &HttpClient) -> Result<String, String> {
    let b = http.get_retry(CATALOG_URL, 30, 3)?;
    let text = String::from_utf8(b).map_err(|e| e.to_string())?;
    parse_catalog(&text)
}

pub fn parse_catalog(text: &str) -> Result<String, String> {
    let j: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let rel = j.get("latest").and_then(Value::as_str).ok_or("Overture catalog: no `latest`")?;
    if rel.is_empty() || !rel.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') {
        return Err(format!("Overture catalog: odd release {rel:?}"));
    }
    Ok(rel.to_string())
}

pub fn pmtiles_url(release: &str) -> String {
    format!("https://tiles.overturemaps.org/{release}/places.pmtiles")
}

pub fn osm_category(primary: &str, basic: &str) -> String {
    let map = crate::observations::overture_categories();
    for c in [primary, basic].into_iter().filter(|c| !c.is_empty()) {
        if let Some(v) = map.get(c) {
            return v.clone();
        }
        if c.ends_with("_restaurant") {
            return "amenity=restaurant".into();
        }
        if c.ends_with("clothing_store") {
            return "shop=clothes".into();
        }
    }
    match [primary, basic].into_iter().find(|c| !c.is_empty()) {
        Some(c) => format!("overture={c}"),
        None => String::new(),
    }
}

fn nested(props: &[(String, atp::Value)], key: &str) -> Option<Value> {
    props.iter().find(|(k, _)| k == key).and_then(|(_, v)| serde_json::from_str(&v.text()).ok())
}

pub fn place_point(props: &[(String, atp::Value)], lat: f64, lon: f64) -> Option<BrandPoint> {
    let get = |k: &str| props.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.text()).unwrap_or_default();
    let status = get("operating_status");
    if !status.is_empty() && status != "open" {
        return None;
    }
    let conf = props.iter().find(|(k, _)| k == "confidence").map_or(1.0, |(_, v)| match v {
        atp::Value::F64(c) => *c,
        v => v.text().parse().unwrap_or(1.0),
    });
    if conf < MIN_CONFIDENCE {
        return None;
    }
    let brand = nested(props, "brand");
    let brand_name = brand.as_ref().and_then(|b| b.get("names")).and_then(|n| n.get("primary")).and_then(Value::as_str).unwrap_or("").to_string();
    let wikidata = brand.as_ref().and_then(|b| b.get("wikidata")).and_then(Value::as_str).unwrap_or("").to_string();
    let mut name = get("@name");
    if name.is_empty() {
        name = nested(props, "names").as_ref().and_then(|n| n.get("primary")).and_then(Value::as_str).unwrap_or("").to_string();
    }
    let mut datasets: Vec<String> = nested(props, "sources")
        .as_ref()
        .and_then(|s| {
            s.as_array().map(|a| {
                a.iter()
                    .filter(|x| x.get("provider").and_then(Value::as_str) != Some("overture"))
                    .filter_map(|x| x.get("dataset").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
        })
        .unwrap_or_default();
    datasets.sort();
    datasets.dedup();
    Some(BrandPoint {
        lat,
        lon,
        brand: brand_name,
        brand_wikidata: wikidata,
        name,
        category: osm_category(
            nested(props, "taxonomy").as_ref().and_then(|t| t.get("primary")).and_then(Value::as_str).unwrap_or(""),
            &get("basic_category"),
        ),
        opening_hours: String::new(),
        source: format!("overture:{}", if datasets.is_empty() { "unknown".to_string() } else { datasets.join("+") }),
    })
}

pub fn fetch(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<BrandPoint>, String> {
    let t = Instant::now();
    let release = latest_release(http)?;
    let url = pmtiles_url(&release);
    let mut info = FetchInfo {
        run: Some(Run { run_id: release.clone(), pmtiles_url: url.clone(), start_time: String::new(), end_time: String::new() }),
        ..Default::default()
    };
    let tiles = atp::read_tiles(http, &url, bbox, &mut info)?;
    atp::note_keys(&tiles, bbox, &mut info);
    let mut points = Vec::new();
    for (xyz, layers) in &tiles {
        for l in layers {
            for f in &l.features {
                for (lat, lon) in atp::owned_points(f, l.extent, *xyz, bbox) {
                    points.extend(place_point(&f.props, lat, lon));
                }
            }
        }
    }
    atp::sort_points(&mut points);
    info.secs = t.elapsed().as_secs_f64();
    Ok(points)
}


pub fn buildings_url(release: &str) -> String {
    format!("https://tiles.overturemaps.org/{release}/buildings.pmtiles")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Footprint {
    pub ring: Vec<crate::osm::LatLon>,
    pub height_m: Option<f64>,
    pub floors: Option<f64>,
    pub class: String,
    pub source: String,
    pub subtype: String,
    pub roof_shape: String,
    pub roof_height_m: Option<f64>,
    pub roof_material: String,
    pub facade_material: String,
    pub height_source: String,
}

use area::geom::{ll_area_m2, ll_bbox, ll_centroid, ll_inside};

pub fn fetch_buildings(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<Footprint>, String> {
    let release = latest_release(http)?;
    let url = buildings_url(&release);
    let mut info = FetchInfo::default();
    let tiles = atp::read_tiles(http, &url, bbox, &mut info)?;
    let (s, w, n, e) = bbox;
    let mut by_id: std::collections::BTreeMap<String, Footprint> = std::collections::BTreeMap::new();
    for ((x, y, z), layers) in &tiles {
        for l in layers.iter().filter(|l| l.name == "building") {
            let ext = l.extent.max(1) as f64;
            for f in &l.features {
                let Some(outer) = f.rings.first() else { continue };
                let ring: Vec<crate::osm::LatLon> =
                    outer.iter().map(|&(px, py)| atp::tile_latlon(*x as f64 + px as f64 / ext, *y as f64 + py as f64 / ext, *z)).collect();
                if ring.len() < 3 {
                    continue;
                }
                let k = ring.len() as f64;
                let (clat, clon) = (ring.iter().map(|p| p.0).sum::<f64>() / k, ring.iter().map(|p| p.1).sum::<f64>() / k);
                if !((s..=n).contains(&clat) && (w..=e).contains(&clon)) {
                    continue;
                }
                let prop = |key: &str| f.props.iter().find(|(k, _)| k == key).map(|(_, v)| v.text());
                if prop("is_underground").is_some_and(|v| v == "yes" || v == "true") {
                    continue;
                }
                let num = |key: &str| prop(key).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite() && *v > 0.0);
                let fp = Footprint {
                    ring,
                    height_m: num("height"),
                    floors: num("num_floors"),
                    class: prop("class").unwrap_or_default(),
                    source: prop("@geometry_source").unwrap_or_default(),
                    subtype: prop("subtype").unwrap_or_default(),
                    roof_shape: prop("roof_shape").unwrap_or_default(),
                    roof_height_m: num("roof_height"),
                    roof_material: prop("roof_material").unwrap_or_default(),
                    facade_material: prop("facade_material").unwrap_or_default(),
                    height_source: prop("@height_source").unwrap_or_default(),
                };
                let id = prop("id").unwrap_or_else(|| format!("{x}/{y}/{}", f.id));
                match by_id.get(&id) {
                    Some(old) if ll_area_m2(&old.ring) >= ll_area_m2(&fp.ring) => {}
                    _ => {
                        by_id.insert(id, fp);
                    }
                }
            }
        }
    }
    Ok(by_id.into_values().collect())
}

pub fn add_missing_buildings(osm: &mut crate::osm::Osm, fps: &[Footprint]) -> usize {
    use crate::osm::{LatLon, OsmWay};
    let mut existing: Vec<(Vec<LatLon>, (f64, f64, f64, f64), LatLon)> = Vec::new();
    let is_building = |t: &crate::osm::Tags| t.get("building").is_some_and(|v| v != "no");
    for w in osm.ways.iter().filter(|w| is_building(&w.tags) && w.geom.len() >= 3) {
        existing.push((w.geom.clone(), ll_bbox(&w.geom), ll_centroid(&w.geom)));
    }
    for r in osm.relations.iter().filter(|r| is_building(&r.tags)) {
        for o in r.outers.iter().filter(|o| o.len() >= 3) {
            existing.push((o.clone(), ll_bbox(o), ll_centroid(o)));
        }
    }
    let roads: Vec<LatLon> = osm.ways.iter()
        .filter(|w| w.tags.get("highway").is_some_and(|h| matches!(h.trim_end_matches("_link"), "motorway" | "trunk" | "primary" | "secondary" | "tertiary" | "residential" | "unclassified" | "living_street")) && !w.tags.contains_key("tunnel"))
        .flat_map(|w| w.geom.windows(2).flat_map(|s| {
            let n = ((s[1].0 - s[0].0).hypot(s[1].1 - s[0].1) / 3e-5).ceil().max(1.0) as usize;
            let (a, b) = (s[0], s[1]);
            (0..n).map(move |k| (a.0 + (b.0 - a.0) * k as f64 / n as f64, a.1 + (b.1 - a.1) * k as f64 / n as f64))
        }))
        .collect();
    let mut next_id = -1i64;
    let mut added = 0;
    for fp in fps {
        let c = ll_centroid(&fp.ring);
        let fb = ll_bbox(&fp.ring);
        let covered = existing.iter().any(|(r, b, ec)| {
            let overlap = b.0 <= fb.2 && fb.0 <= b.2 && b.1 <= fb.3 && fb.1 <= b.3;
            overlap && (ll_inside(c.0, c.1, r) || ll_inside(ec.0, ec.1, &fp.ring))
        });
        let on_road = || roads.iter().filter(|p| ll_inside(p.0, p.1, &fp.ring)).count() >= 4;
        if covered || on_road() {
            continue;
        }
        let mut tags = crate::osm::Tags::new();
        tags.insert("building".into(), if fp.class.is_empty() { "yes".into() } else { fp.class.clone() });
        if let Some(h) = fp.height_m {
            tags.insert("height".into(), format!("{h:.1}"));
        }
        if let Some(f) = fp.floors {
            tags.insert("building:levels".into(), format!("{f}"));
        }
        for (k, v) in [("roof:shape", &fp.roof_shape), ("roof:material", &fp.roof_material), ("building:material", &fp.facade_material), ("overture:subtype", &fp.subtype), ("overture:height_source", &fp.height_source)] {
            if !v.is_empty() {
                tags.insert(k.into(), v.clone());
            }
        }
        if let Some(h) = fp.roof_height_m {
            tags.insert("roof:height".into(), format!("{h:.1}"));
        }
        tags.insert("source".into(), format!("Overture ({})", fp.source));
        let mut geom = fp.ring.clone();
        if geom.first() != geom.last() {
            geom.push(geom[0]);
        }
        osm.ways.push(OsmWay { id: next_id, tags, geom });
        existing.push((fp.ring.clone(), fb, c));
        next_id -= 1;
        added += 1;
    }
    added
}
