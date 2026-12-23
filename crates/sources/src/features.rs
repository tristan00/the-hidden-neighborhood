use sources_core::Got;
use map::claims::{Claim, Geom};
use sources_core::manifest::Manifest;
use sources_core::net::{self, NetMap};
use sources_core::reproject::{self, Runner};
use map::proj::Proj;
use anyhow::{bail, Context, Result};
use geo::{Coord, InteriorPoint, LineString, MultiPolygon, Polygon};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    protocol: String,
    #[serde(default)]
    layer: Option<String>,
    #[serde(default)]
    ogr: Option<Runner>,
    #[serde(default)]
    tiles: Option<crate::ogr::Tiles>,
    #[serde(default)]
    areas: Option<crate::ogr::Areas>,
    url: String,
    #[serde(default)]
    page: usize,
    #[serde(default)]
    max_pages: usize,
    axis: String,
    #[serde(default)]
    crs: Option<u32>,
    #[serde(default)]
    reproject: Option<Runner>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default = "features_pointer")]
    features: String,
    #[serde(default)]
    answer_s: Option<u64>,
    #[serde(default)]
    centroid: bool,
    #[serde(default)]
    local_cache: bool,
    #[serde(default)]
    member: Option<String>,
}

fn features_pointer() -> String {
    "/features".into()
}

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

fn geom_bbox(v: &Value, bb: &mut [f64; 4]) {
    match v {
        Value::Array(a) if a.len() >= 2 && a[0].is_number() && a[1].is_number() => {
            if let (Some(x), Some(y)) = (a[0].as_f64(), a[1].as_f64()) {
                bb[0] = bb[0].min(x);
                bb[1] = bb[1].min(y);
                bb[2] = bb[2].max(x);
                bb[3] = bb[3].max(y);
            }
        }
        Value::Array(a) => {
            for x in a {
                geom_bbox(x, bb);
            }
        }
        _ => {}
    }
}

fn geom_intersects(v: &Value, x0: f64, y0: f64, x1: f64, y1: f64) -> bool {
    let mut bb = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    geom_bbox(v, &mut bb);
    bb[0].is_finite() && !(bb[2] < x0 || bb[0] > x1 || bb[3] < y0 || bb[1] > y1)
}

fn url_ext(url: &str) -> &str {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    match clean.rsplit('/').next().and_then(|n| n.rsplit_once('.')).map(|(_, e)| e) {
        Some(e) if !e.is_empty() && e.len() <= 8 && e.bytes().all(|b| b.is_ascii_alphanumeric()) => e,
        _ => "bin",
    }
}

fn fetch_box(p: &Params, (s, w, n, e): (f64, f64, f64, f64), cache: &std::path::Path, timeout_s: u64) -> Result<(Value, bool)> {
    if p.protocol == "bulk_geojson" {
        let rq = net::Req { headers: p.headers.clone(), answer_s: p.answer_s, named: true, ..Default::default() };
        let (raw, hit) = net::cached_bytes(&cache.join(format!("bulk_{}.bin", net::hash8(&p.url))), || {
            net::get_req(&p.url, &rq)?.with_context(|| format!("404 from {}", p.url))
        })?;
        let data = crate::csv_points::decompress_if_needed(&raw, p.member.as_deref().or(p.layer.as_deref()), &[".geojson", ".json"])?;
        let j: Value = serde_json::from_slice(&data).with_context(|| format!("not JSON from {}", p.url))?;
        let got = j.pointer(&p.features).and_then(|f| f.as_array()).with_context(|| format!("no features at {} in {}", p.features, p.url))?;
        let (x0, y0, x1, y1) = if p.axis == "latlon" { (s, w, n, e) } else { (w, s, e, n) };
        let filtered: Vec<Value> = got.iter().filter(|f| geom_intersects(&f["geometry"]["coordinates"], x0, y0, x1, y1)).cloned().collect();
        return Ok((Value::Array(filtered), hit));
    }
    if p.protocol == "ogr" {
        let r = p.ogr.as_ref().context("protocol ogr needs `ogr` (the runner script and its packages)")?;
        if p.local_cache {
            let rq = net::Req { headers: p.headers.clone(), answer_s: p.answer_s, named: true, ..Default::default() };
            let local_file = cache.join(format!("bulk_{}.{}", net::hash8(&p.url), url_ext(&p.url)));
            let (_, dl_hit) = net::cached_bytes(&local_file, || {
                net::get_req(&p.url, &rq)?.with_context(|| format!("404 from {}", p.url))
            })?;
            let path = match &p.member {
                Some(m) => format!("/vsizip/{}/{}", local_file.display().to_string().replace('\\', "/"), m.trim_start_matches('/')),
                None => local_file.display().to_string(),
            };
            let (v, h) = crate::ogr::features(r, &path, p.layer.as_deref(), (s, w, n, e), cache, timeout_s)?;
            return Ok((v, dl_hit && h));
        }
        if let Some(a) = &p.areas {
            let path = crate::ogr::area_path(a, (s + n) / 2.0, (w + e) / 2.0, cache)?;
            return crate::ogr::features(r, &path, p.layer.as_deref(), (s, w, n, e), cache, timeout_s);
        }
        let Some(t) = &p.tiles else {
            return crate::ogr::features(r, &p.url, p.layer.as_deref(), (s, w, n, e), cache, timeout_s);
        };
        let reproject = p.reproject.as_ref().context("protocol ogr with tiles needs `reproject` (the grid's system)")?;
        let (mut all, mut hit, mut ok_tiles, mut first_err) = (vec![], true, 0usize, None);
        for path in crate::ogr::tile_paths(t, reproject, (s, w, n, e), cache)? {
            let (v, h) = match crate::ogr::features(r, &path, None, (s, w, n, e), cache, timeout_s) {
                Ok(res) => res,
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                    continue;
                }
            };
            ok_tiles += 1;
            hit &= h;
            let layer = path.rsplit('/').next().unwrap_or("").to_string();
            for mut f in v.as_array().cloned().unwrap_or_default() {
                f["properties"]["layer"] = Value::String(layer.clone());
                if let Some(id) = f["id"].as_str().map(String::from).or_else(|| f["id"].as_i64().map(|x| x.to_string())) {
                    f["id"] = Value::String(format!("{layer}:{id}"));
                }
                all.push(f);
            }
        }
        if ok_tiles == 0 {
            if let Some(e) = first_err {
                return Err(e);
            }
        }
        return Ok((Value::Array(all), hit));
    }
    fetch_http_box(p, (s, w, n, e), cache, 0)
}

fn fetch_http_box(p: &Params, (s, w, n, e): (f64, f64, f64, f64), cache: &std::path::Path, depth: u32) -> Result<(Value, bool)> {
    let rq = net::Req { headers: p.headers.clone(), answer_s: p.answer_s, named: true, ..Default::default() };
    let first = p.url.replace("{s}", &s.to_string()).replace("{w}", &w.to_string()).replace("{n}", &n.to_string()).replace("{e}", &e.to_string()).replace("{count}", &p.page.to_string());
    let mut partial: Option<Vec<Value>> = None;
    let res = net::cached_json(&cache.join(format!("{}.json", net::hash8(&first))), || {
        let mut feats: Vec<Value> = vec![];
        let mut next = Some(first.replace("{start}", "0"));
        let mut pages = 0;
        while let Some(u) = next.take() {
            pages += 1;
            if pages > p.max_pages {
                eprintln!("{first}: more than {} pages of features over the place; the first {} are kept", p.max_pages, p.max_pages);
                break;
            }
            let b = match net::get_req(&u, &rq) {
                Ok(Some(b)) => b,
                Ok(None) => return Err(anyhow::anyhow!("404 from {u}")),
                Err(err) if !feats.is_empty() => {
                    partial = Some(feats);
                    return Err(err);
                }
                Err(err) => return Err(err),
            };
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
    });
    match res {
        Ok(v) => Ok(v),
        Err(_) if partial.is_some() => Ok((Value::Array(partial.unwrap()), false)),
        Err(err) if depth == 0 && !format!("{err:#}").contains("status 401") && !format!("{err:#}").contains("status 403") && !format!("{err:#}").contains("404 from") && !format!("{err:#}").contains("left alone") => {
            let (my, mx) = ((s + n) / 2.0, (w + e) / 2.0);
            let mut merged = Vec::new();
            let mut hit = true;
            let mut ok = 0usize;
            for q in [(s, w, my, mx), (s, mx, my, e), (my, w, n, mx), (my, mx, n, e)] {
                if let Ok((v, h)) = fetch_http_box(p, q, cache, 1) {
                    ok += 1;
                    hit &= h;
                    merged.extend(v.as_array().cloned().unwrap_or_default());
                }
            }
            if ok == 0 {
                return Err(err);
            }
            Ok((Value::Array(merged), hit))
        }
        Err(err) => Err(err),
    }
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let lonlat = match p.axis.as_str() {
        "lonlat" => true,
        "latlon" => false,
        a => bail!("{}: axis must be lonlat or latlon, not {a}", m.id),
    };
    let bbox = proj.bbox(half);
    let bulk = p.protocol == "bulk_geojson" || (p.protocol == "ogr" && p.local_cache);
    let boxes: Vec<(f64, f64, f64, f64)> = if m.tile_zoom > 0 && !bulk {
        map::proj::tiles_covering(bbox, m.tile_zoom).into_iter().map(|(x, y)| map::proj::tile_bbox(x, y, m.tile_zoom)).collect()
    } else {
        vec![bbox]
    };
    let runner = || p.reproject.as_ref().with_context(|| format!("{}: coordinates in EPSG {:?} need `reproject`", m.id, p.crs));
    let boxes = match p.crs {
        Some(c) => reproject::bboxes_to(runner()?, &boxes, c)?.into_iter().map(|(x0, y0, x1, y1)| (y0, x0, y1, x1)).collect(),
        None => boxes,
    };
    let cache = net::cache_root().join(&m.id);
    let d = net::def();
    let timeout_s = if m.priority >= 50 || m.role == "raster" { d.core_timeout_s } else { d.enrichment_timeout_s };
    let fetched: Vec<Result<(Value, bool)>> = boxes.net_map(|&b| fetch_box(&p, b, &cache, timeout_s));
    let mut all: Vec<Value> = vec![];
    let mut seen = std::collections::BTreeSet::new();
    let mut hit = true;
    let mut ok_boxes = 0usize;
    let mut first_err = None;
    for res in fetched {
        let (got, h) = match res {
            Ok(v) => v,
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
                continue;
            }
        };
        ok_boxes += 1;
        hit &= h;
        for f in got.as_array().cloned().unwrap_or_default() {
            let id = f["id"].to_string();
            if f["id"].is_null() || seen.insert(id) {
                all.push(f);
            }
        }
    }
    if ok_boxes == 0 {
        if let Some(e) = first_err {
            return Err(e);
        }
    }
    if let Some(c) = p.crs {
        if !all.is_empty() {
            to_lonlat(&mut all, c, runner()?)?;
        }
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
        let (mut gk, mut geoms): (&str, Vec<Geom>) = match g["type"].as_str() {
            Some("Point") => ("point", fwd(c).map(Geom::Point).into_iter().collect()),
            Some("MultiPoint") => ("point", c.as_array().map(|a| a.iter().filter_map(fwd).map(Geom::Point).collect()).unwrap_or_default()),
            Some("LineString") => ("line", vec![Geom::Line(c.as_array().map(|a| a.iter().filter_map(fwd).collect()).unwrap_or_default())]),
            Some("MultiLineString") => ("line", c.as_array().map(|ls| ls.iter().map(|l| Geom::Line(l.as_array().map(|a| a.iter().filter_map(fwd).collect()).unwrap_or_default())).collect()).unwrap_or_default()),
            Some("Polygon") => ("area", poly(c).map(|p| Geom::Area(MultiPolygon(vec![p]))).into_iter().collect()),
            Some("MultiPolygon") => ("area", vec![Geom::Area(MultiPolygon(c.as_array().map(|a| a.iter().filter_map(poly).collect()).unwrap_or_default()))]),
            _ => continue,
        };
        if p.centroid && gk != "point" {
            geoms = geoms.into_iter().filter_map(to_point).map(Geom::Point).collect();
            gk = "point";
        }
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

fn to_point(g: Geom) -> Option<Coord> {
    match g {
        Geom::Point(p) => Some(p),
        Geom::Line(pts) => {
            if pts.is_empty() {
                return None;
            }
            if pts.len() == 1 {
                return Some(pts[0]);
            }
            let mut best = (f64::INFINITY, pts[0]);
            for w in pts.windows(2) {
                let (a, b) = (w[0], w[1]);
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let l2 = dx * dx + dy * dy;
                let t = if l2 > 0.0 { ((-a.x * dx - a.y * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let q = Coord { x: a.x + t * dx, y: a.y + t * dy };
                let d2 = q.x * q.x + q.y * q.y;
                if d2 < best.0 {
                    best = (d2, q);
                }
            }
            Some(best.1)
        }
        Geom::Area(mp) => mp.interior_point().map(|p| p.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_point_picks_closest_point_on_line_to_origin() {
        let g = Geom::Line(vec![Coord { x: -100.0, y: 10.0 }, Coord { x: 2000.0, y: 10.0 }]);
        let p = to_point(g).unwrap();
        assert!((p.x - 0.0).abs() < 1e-6);
        assert!((p.y - 10.0).abs() < 1e-6);
    }

    #[test]
    fn geom_intersects_filters_point_line_and_polygon_coords() {
        let inside = serde_json::json!([[[-0.1, 51.5], [0.0, 51.5], [0.0, 51.6]]]);
        let outside = serde_json::json!([[[-5.0, 50.0], [-4.9, 50.0], [-4.9, 50.1]]]);
        assert!(geom_intersects(&inside, -0.2, 51.4, 0.2, 51.7));
        assert!(!geom_intersects(&outside, -0.2, 51.4, 0.2, 51.7));
    }

    #[test]
    fn all_features_manifests_parse_params() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let ms = sources_core::manifest::load_all(&root.join("sources")).unwrap();
        for m in ms.into_iter().filter(|m| m.adapter == "features") {
            let p: Params = serde_json::from_value(m.params.clone()).unwrap_or_else(|e| panic!("{} params: {e}", m.id));
            assert!(matches!(p.protocol.as_str(), "wfs" | "ogc_api" | "ogr" | "bulk_geojson"), "{}: bad protocol {}", m.id, p.protocol);
            assert!(matches!(p.axis.as_str(), "lonlat" | "latlon"), "{}: bad axis {}", m.id, p.axis);
        }
    }
}
