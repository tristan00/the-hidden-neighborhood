//! Feature services that answer GeoJSON over a lon/lat box: OGC WFS 2.0 (paged by startIndex) and
//! OGC API Features (paged by the `next` link). Records become claims through the manifest's rules,
//! like OSM's. National registers (cadastres, building registers) publish this way.

use sources_core::Got;
use map::claims::{Claim, Geom};
use sources_core::manifest::Manifest;
use sources_core::net;
use sources_core::reproject::{self, Runner};
use map::proj::Proj;
use anyhow::{bail, Context, Result};
use geo::{Coord, LineString, MultiPolygon, Polygon};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// "wfs", "ogc_api", or "ogr" (a file GDAL reads, `url` its GDAL path: crates/sources/src/ogr.rs)
    protocol: String,
    /// the layer of an "ogr" file (its first when not named)
    #[serde(default)]
    layer: Option<String>,
    /// the runner of an "ogr" file (tools/ogr_features.py and its pinned packages)
    #[serde(default)]
    ogr: Option<Runner>,
    /// an "ogr" product published by grid square (`url` unused): crates/sources/src/ogr.rs Tiles
    #[serde(default)]
    tiles: Option<crate::ogr::Tiles>,
    /// an "ogr" product published by administrative area (`url` unused): crates/sources/src/ogr.rs Areas
    #[serde(default)]
    areas: Option<crate::ogr::Areas>,
    /// request for one page over the box: {s} {w} {n} {e} (degrees); for WFS also {count} {start}
    url: String,
    /// features per page (WFS)
    #[serde(default)]
    page: usize,
    /// pages read at most; more than that is an error, not a silent cut
    #[serde(default)]
    max_pages: usize,
    /// coordinate order of the answer's positions: "lonlat" or "latlon"
    axis: String,
    /// EPSG code of a projected system the service asks and answers in: {s} {w} {n} {e} are then
    /// the box's bounds in it (south and west the least northing and easting) and the answer's
    /// positions are easting, northing, reprojected through `reproject`
    #[serde(default)]
    crs: Option<u32>,
    #[serde(default)]
    reproject: Option<Runner>,
    /// extra request headers (a PostgREST service answers GeoJSON for Accept: application/geo+json)
    #[serde(default)]
    headers: BTreeMap<String, String>,
    /// JSON pointer to the features in an answer (GeoJSON's /features unless a service nests them)
    #[serde(default = "features_pointer")]
    features: String,
    /// seconds a slow service is given to answer (defs/net.toml's request_s when absent)
    #[serde(default)]
    answer_s: Option<u64>,
}

fn features_pointer() -> String {
    "/features".into()
}

/// the features' positions from EPSG `from` to lon/lat, in one transformation
fn to_lonlat(feats: &mut [Value], from: u32, r: &Runner) -> Result<()> {
    let mut xy = vec![];
    let mut at: Vec<&mut Value> = vec![];
    for f in feats.iter_mut() {
        collect(&mut f["geometry"]["coordinates"], &mut at);
    }
    for p in &at {
        xy.extend([p[0].as_f64().unwrap_or(f64::NAN), p[1].as_f64().unwrap_or(f64::NAN)]);
    }
    let ll = reproject::transform(r, from, reproject::WGS84, &xy)?;
    for (p, c) in at.into_iter().zip(ll.chunks(2)) {
        *p = Value::from(vec![c[0], c[1]]);
    }
    Ok(())
}

/// the positions of a coordinates tree, as mutable references
fn collect<'a>(v: &'a mut Value, out: &mut Vec<&'a mut Value>) {
    let leaf = matches!(v, Value::Array(a) if a.len() >= 2 && a.iter().all(Value::is_number));
    if leaf {
        out.push(v);
    } else if let Value::Array(a) = v {
        for x in a {
            collect(x, out);
        }
    }
}

/// nested properties flattened to dotted names (a.b.c), as the rules name them
pub(crate) fn flatten(prefix: &str, v: &Value, out: &mut BTreeMap<String, Value>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten(&key, x, out);
            }
        }
        _ => {
            out.insert(prefix.to_string(), v.clone());
        }
    }
}

/// every feature over one box, page by page, cached as one answer
fn fetch_box(p: &Params, (s, w, n, e): (f64, f64, f64, f64), cache: &std::path::Path) -> Result<(Value, bool)> {
    if p.protocol == "ogr" {
        let r = p.ogr.as_ref().context("protocol ogr needs `ogr` (the runner script and its packages)")?;
        if let Some(a) = &p.areas {
            let path = crate::ogr::area_path(a, (s + n) / 2.0, (w + e) / 2.0, cache)?;
            return crate::ogr::features(r, &path, p.layer.as_deref(), (s, w, n, e), cache);
        }
        let Some(t) = &p.tiles else {
            return crate::ogr::features(r, &p.url, p.layer.as_deref(), (s, w, n, e), cache);
        };
        let reproject = p.reproject.as_ref().context("protocol ogr with tiles needs `reproject` (the grid's system)")?;
        let (mut all, mut hit) = (vec![], true);
        for path in crate::ogr::tile_paths(t, reproject, (s, w, n, e), cache)? {
            let (v, h) = crate::ogr::features(r, &path, None, (s, w, n, e), cache)?;
            hit &= h;
            // the member's name goes with each feature, so rules can tell the layers apart
            let layer = path.rsplit('/').next().unwrap_or("").to_string();
            for mut f in v.as_array().cloned().unwrap_or_default() {
                f["properties"]["layer"] = Value::String(layer.clone());
                if let Some(id) = f["id"].as_str().map(String::from).or_else(|| f["id"].as_i64().map(|x| x.to_string())) {
                    f["id"] = Value::String(format!("{layer}:{id}"));
                }
                all.push(f);
            }
        }
        return Ok((Value::Array(all), hit));
    }
    let rq = net::Req { headers: p.headers.clone(), answer_s: p.answer_s, named: true, ..Default::default() };
    let first = p.url.replace("{s}", &s.to_string()).replace("{w}", &w.to_string()).replace("{n}", &n.to_string()).replace("{e}", &e.to_string()).replace("{count}", &p.page.to_string());
    net::cached_json(&cache.join(format!("{}.json", net::hash8(&first))), || {
        let mut feats: Vec<Value> = vec![];
        let mut next = Some(first.replace("{start}", "0"));
        let mut pages = 0;
        while let Some(u) = next.take() {
            pages += 1;
            if pages > p.max_pages {
                bail!("more than {} pages of features over the place", p.max_pages);
            }
            let b = net::get_req(&u, &rq)?.with_context(|| format!("404 from {u}"))?;
            let j: Value = serde_json::from_slice(&b).with_context(|| format!("not JSON from {u}: {}", net::excerpt(&b)))?;
            let got = j.pointer(&p.features).and_then(|f| f.as_array()).with_context(|| format!("no features in the answer to {u}: {}", net::excerpt(j.to_string().as_bytes())))?;
            let k = got.len();
            feats.extend(got.iter().cloned());
            next = match p.protocol.as_str() {
                "wfs" => (k == p.page && k > 0).then(|| first.replace("{start}", &feats.len().to_string())),
                "ogc_api" => j["links"].as_array().and_then(|ls| ls.iter().find(|l| l["rel"] == "next")).and_then(|l| l["href"].as_str()).map(String::from),
                x => bail!("protocol must be wfs, ogc_api or ogr, not {x}"),
            };
        }
        Ok(Value::Array(feats))
    })
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let lonlat = match p.axis.as_str() {
        "lonlat" => true,
        "latlon" => false,
        a => bail!("{}: axis must be lonlat or latlon, not {a}", m.id),
    };
    // asked tile by tile when the manifest names a tile zoom (small answers, each cached once and
    // shared by neighbouring places; servers answer deep pages slowly), else over the box
    let bbox = proj.bbox(half);
    let boxes: Vec<(f64, f64, f64, f64)> = if m.tile_zoom > 0 {
        map::proj::tiles_covering(bbox, m.tile_zoom).into_iter().map(|(x, y)| map::proj::tile_bbox(x, y, m.tile_zoom)).collect()
    } else {
        vec![bbox]
    };
    let runner = || p.reproject.as_ref().with_context(|| format!("{}: coordinates in EPSG {:?} need `reproject`", m.id, p.crs));
    // a projected service's box: (least northing, least easting, greatest northing, greatest easting)
    let boxes = match p.crs {
        Some(c) => reproject::bboxes_to(runner()?, &boxes, c)?.into_iter().map(|(x0, y0, x1, y1)| (y0, x0, y1, x1)).collect(),
        None => boxes,
    };
    let cache = net::cache_root().join(&m.id);
    let mut all: Vec<Value> = vec![];
    let mut seen = std::collections::BTreeSet::new();
    let mut hit = true;
    for b in boxes {
        let (got, h) = fetch_box(&p, b, &cache)?;
        hit &= h;
        for f in got.as_array().cloned().unwrap_or_default() {
            // a feature crossing tiles comes once per tile
            let id = f["id"].to_string();
            if f["id"].is_null() || seen.insert(id) {
                all.push(f);
            }
        }
    }
    if let Some(c) = p.crs {
        to_lonlat(&mut all, c, runner()?)?;
    }
    let all = Value::Array(all);
    let fwd = |c: &Value| -> Option<Coord> {
        let (a, b) = (c.get(0)?.as_f64()?, c.get(1)?.as_f64()?);
        let (lon, lat) = if lonlat { (a, b) } else { (b, a) };
        Some(proj.fwd(lat, lon))
    };
    let ring = |r: &Value| -> LineString { LineString::new(r.as_array().map(|a| a.iter().filter_map(fwd).collect()).unwrap_or_default()) };
    let poly = |rs: &Value| -> Option<Polygon> {
        let rs = rs.as_array()?;
        Some(Polygon::new(ring(rs.first()?), rs[1..].iter().map(ring).collect()))
    };
    let mut claims = vec![];
    let feats = all.as_array().cloned().unwrap_or_default();
    for (i, f) in feats.iter().enumerate() {
        let g = &f["geometry"];
        let c = &g["coordinates"];
        let (gk, geoms): (&str, Vec<Geom>) = match g["type"].as_str() {
            Some("Point") => ("point", fwd(c).map(Geom::Point).into_iter().collect()),
            Some("MultiPoint") => ("point", c.as_array().map(|a| a.iter().filter_map(fwd).map(Geom::Point).collect()).unwrap_or_default()),
            Some("LineString") => ("line", vec![Geom::Line(c.as_array().map(|a| a.iter().filter_map(fwd).collect()).unwrap_or_default())]),
            Some("MultiLineString") => ("line", c.as_array().map(|ls| ls.iter().map(|l| Geom::Line(l.as_array().map(|a| a.iter().filter_map(fwd).collect()).unwrap_or_default())).collect()).unwrap_or_default()),
            Some("Polygon") => ("area", poly(c).map(|p| Geom::Area(MultiPolygon(vec![p]))).into_iter().collect()),
            Some("MultiPolygon") => ("area", vec![Geom::Area(MultiPolygon(c.as_array().map(|a| a.iter().filter_map(poly).collect()).unwrap_or_default()))]),
            _ => continue,
        };
        let mut fields = BTreeMap::new();
        flatten("", &f["properties"], &mut fields);
        let fid = f["id"].as_str().map(String::from).or_else(|| f["id"].as_i64().map(|x| x.to_string())).unwrap_or_else(|| format!("{i}"));
        for (kind, attrs) in m.apply(&fields, gk) {
            for (k, g) in geoms.iter().enumerate() {
                claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: if k == 0 { fid.clone() } else { format!("{fid}#{k}") }, kind: kind.clone(), geom: g.clone(), attrs: attrs.clone(), priority: m.priority, attrs_only: false });
            }
        }
    }
    let note = format!("{} features over the place", feats.len());
    if feats.is_empty() {
        return Ok(Got::Nothing(note));
    }
    Ok(Got::Claims(claims, hit, note))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// every position of a MultiPolygon is found (and only positions), so a projected answer is
    /// reprojected whole
    #[test]
    fn positions_of_a_coordinates_tree() {
        let mut c = serde_json::json!([[[[651890.0, 6861903.4], [651894.9, 6861911.4], [651937.1, 6861885.9], [651890.0, 6861903.4]]], [[[1.0, 2.0, 3.0], [4.0, 5.0], [6.0, 7.0], [1.0, 2.0]]]]);
        let mut at = vec![];
        collect(&mut c, &mut at);
        assert_eq!(at.len(), 8);
        assert_eq!(*at[4], serde_json::json!([1.0, 2.0, 3.0]));
    }
}
