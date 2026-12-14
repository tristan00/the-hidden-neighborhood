//! OpenStreetMap by tile. Each tile is asked of the Overpass servers in turn (each tile starting at
//! a different one) and then of the OSM API, which serves the same data. The manifest's rules turn
//! tags into claims, so nothing downstream reads OSM keys.

use sources_core::Got;
use map::claims::{Claim, Geom};
use map::gx::{self, P};
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::{tile_bbox, tiles_covering, Proj};
use anyhow::{bail, Context, Result};
use geo::{Area, Contains, LineString, MultiPolygon, Polygon};
use sources_core::net::NetMap;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    overpass: Vec<String>,
    /// the OSM API map call (same data, raw), used when every Overpass endpoint fails; selectors
    /// are then applied here
    api: String,
    /// a box the API refuses (too many nodes) is split in four, at most this many times
    api_split_depth: u32,
    timeout_s: u32,
    /// optional tag selectors, e.g. `["building"]["building:levels"]`, for evidence queries
    #[serde(default)]
    selectors: Vec<String>,
}

fn overpass_query(p: &Params, b: (f64, f64, f64, f64)) -> String {
    let bb = format!("{},{},{},{}", b.0, b.1, b.2, b.3);
    let body = if p.selectors.is_empty() {
        format!("way({bb});node({bb})(if:count_tags()>0);relation[\"type\"=\"multipolygon\"]({bb});")
    } else {
        p.selectors.iter().map(|s| format!("way{s}({bb});node{s}({bb});")).collect::<String>()
    };
    format!("[out:json][timeout:{}];({body});out body geom qt;", p.timeout_s)
}

fn valid_overpass(b: &[u8]) -> Result<()> {
    let v: Value = serde_json::from_slice(b).with_context(|| format!("not JSON: {}", net::excerpt(b)))?;
    if let Some(r) = v.get("remark").and_then(|r| r.as_str()) {
        if r.contains("error") || r.contains("timed out") || r.contains("Error") {
            bail!("server remark: {r}");
        }
    }
    if v.get("elements").and_then(|e| e.as_array()).is_none() {
        bail!("no elements");
    }
    Ok(())
}

/// The OSM API's raw answer turned into Overpass `out geom` form (ways and multipolygon members carry geometry).
/// a selector of the forms `["k"]` and `["k"="v"]` (several in a row) holds for these tags
fn selector_holds(sel: &str, tags: &serde_json::Map<String, Value>) -> Result<bool> {
    let inner = sel.trim().strip_prefix('[').and_then(|x| x.strip_suffix(']')).with_context(|| format!("selector {sel}: not [..]"))?;
    for part in inner.split("][") {
        let unq = |x: &str| x.trim().strip_prefix('"').and_then(|y| y.strip_suffix('"')).map(String::from);
        let ok = match part.split_once('=') {
            None => tags.contains_key(&unq(part).with_context(|| format!("selector {sel}: {part} is not a quoted key"))?),
            Some((k, v)) => {
                let (k, v) = (unq(k).with_context(|| format!("selector {sel}: bad key"))?, unq(v).with_context(|| format!("selector {sel}: bad value"))?);
                tags.get(&k).and_then(|x| x.as_str()) == Some(v.as_str())
            }
        };
        if !ok {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The OSM API is asked by tiles of this zoom whatever the manifest's tile zoom, and its answers
/// are kept in one cache shared by every OSM manifest: the map and its evidence queries read the
/// same answers instead of each asking the API (one request at a time) for the same ground.
const API_ZOOM: u32 = 14;

/// the OSM API's elements over tile (x, y) at zoom z, from the shared answer of the API_ZOOM tile
/// holding it; with selectors only the elements one of them holds for are kept
fn api_tile(p: &Params, z: u32, x: u32, y: u32) -> Result<Vec<Value>> {
    let pz = z.min(API_ZOOM);
    let (px, py) = (x >> (z - pz), y >> (z - pz));
    let path = net::cache_root().join("osm_api").join(format!("{pz}_{px}_{py}.json"));
    // one request per shared tile even when two manifests want it at once
    static LOCKS: std::sync::OnceLock<std::sync::Mutex<BTreeMap<std::path::PathBuf, std::sync::Arc<std::sync::Mutex<()>>>>> = std::sync::OnceLock::new();
    let lock = LOCKS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).entry(path.clone()).or_default().clone();
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (bytes, _) = net::cached_bytes(&path, || Ok(serde_json::to_vec(&api_box(p, tile_bbox(px, py, pz), 0)?)?))?;
    let all: Vec<Value> = serde_json::from_slice(&bytes)?;
    let b = tile_bbox(x, y, z);
    let inside = |q: &Value| q["lat"].as_f64().zip(q["lon"].as_f64()).is_some_and(|(la, lo)| b.0 <= la && la <= b.2 && b.1 <= lo && lo <= b.3);
    let mut out = vec![];
    for e in all {
        let here = pz == z
            || inside(&e)
            || e["geometry"].as_array().is_some_and(|g| g.iter().any(inside))
            || e["members"].as_array().is_some_and(|ms| ms.iter().any(|m| m["geometry"].as_array().is_some_and(|g| g.iter().any(inside))));
        let keep = here
            && (p.selectors.is_empty() || {
                let tags = e["tags"].as_object().cloned().unwrap_or_default();
                let mut any = false;
                for s in &p.selectors {
                    any |= selector_holds(s, &tags)?;
                }
                any
            });
        if keep {
            out.push(e);
        }
    }
    Ok(out)
}

/// the OSM API's elements in a box (south, west, north, east), split in four where it refuses
/// the box as too large
fn api_box(p: &Params, b: (f64, f64, f64, f64), depth: u32) -> Result<Vec<Value>> {
    let url = format!("{}?bbox={},{},{},{}", p.api, b.1, b.0, b.3, b.2);
    match net::get_json(&url) {
        Ok(raw) => Ok(api_to_geom(&raw)?["elements"].as_array().cloned().unwrap_or_default()),
        Err(e) if depth < p.api_split_depth && format!("{e:#}").contains("400") => {
            let (my, mx) = ((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0);
            let mut out = vec![];
            for q in [(b.0, b.1, my, mx), (b.0, mx, my, b.3), (my, b.1, b.2, mx), (my, mx, b.2, b.3)] {
                out.extend(api_box(p, q, depth + 1)?);
            }
            Ok(out)
        }
        Err(e) => Err(e),
    }
}

fn api_to_geom(v: &Value) -> Result<Value> {
    let els = v["elements"].as_array().context("API answer has no elements")?;
    let mut nodes: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    let mut ways: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for e in els {
        match e["type"].as_str() {
            Some("node") => {
                nodes.insert(e["id"].as_i64().unwrap_or(0), (e["lat"].as_f64().unwrap_or(0.0), e["lon"].as_f64().unwrap_or(0.0)));
            }
            Some("way") => {
                ways.insert(e["id"].as_i64().unwrap_or(0), e["nodes"].as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default());
            }
            _ => {}
        }
    }
    let geom = |ids: &[i64]| -> Option<Value> {
        let pts: Option<Vec<Value>> = ids.iter().map(|i| nodes.get(i).map(|(la, lo)| serde_json::json!({"lat": la, "lon": lo}))).collect();
        pts.map(Value::Array)
    };
    let mut out = vec![];
    for e in els {
        let mut e = e.clone();
        match e["type"].as_str() {
            Some("node") if e.get("tags").is_none() => continue,
            Some("way") => {
                let ids: Vec<i64> = e["nodes"].as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default();
                // a way whose nodes the API did not return (outside the box) is incomplete: skip it
                let Some(g) = geom(&ids) else { continue };
                e["geometry"] = g;
            }
            Some("relation") => {
                if e["tags"]["type"].as_str() != Some("multipolygon") {
                    continue;
                }
                let mut members = vec![];
                for m in e["members"].as_array().cloned().unwrap_or_default() {
                    if m["type"].as_str() == Some("way") {
                        if let Some(ids) = ways.get(&m["ref"].as_i64().unwrap_or(0)) {
                            if let Some(g) = geom(ids) {
                                let mut m = m.clone();
                                m["geometry"] = g;
                                members.push(m);
                            }
                        }
                    }
                }
                e["members"] = Value::Array(members);
            }
            _ => {}
        }
        out.push(e);
    }
    Ok(serde_json::json!({"elements": out}))
}

fn pts_of(g: &Value, proj: &Proj) -> Vec<P> {
    g.as_array().map(|a| a.iter().map(|q| proj.fwd(q["lat"].as_f64().unwrap_or(0.0), q["lon"].as_f64().unwrap_or(0.0))).collect()).unwrap_or_default()
}

/// join open member ways into closed rings
fn join_rings(mut parts: Vec<Vec<P>>) -> Vec<Vec<P>> {
    let eps = gx::gd().eps_len.sqrt();
    let mut rings = vec![];
    while let Some(mut cur) = parts.pop() {
        loop {
            if cur.len() > 2 && gx::dist(cur[0], *cur.last().unwrap()) < eps {
                break;
            }
            let end = *cur.last().unwrap();
            let Some(i) = parts.iter().position(|p| gx::dist(p[0], end) < eps || gx::dist(*p.last().unwrap(), end) < eps) else { break };
            let mut p = parts.remove(i);
            if gx::dist(p[0], end) >= eps {
                p.reverse();
            }
            cur.extend(p.into_iter().skip(1));
        }
        if cur.len() > 3 && gx::dist(cur[0], *cur.last().unwrap()) < eps {
            rings.push(cur);
        }
    }
    rings
}

fn multipolygon(e: &Value, proj: &Proj) -> Option<MultiPolygon> {
    let mut outer = vec![];
    let mut inner = vec![];
    for m in e["members"].as_array()? {
        let pts = pts_of(&m["geometry"], proj);
        if pts.len() < 2 {
            continue;
        }
        if m["role"].as_str() == Some("inner") {
            inner.push(pts);
        } else {
            outer.push(pts);
        }
    }
    let outer = join_rings(outer);
    let inner = join_rings(inner);
    let mut polys: Vec<Polygon> = outer.into_iter().map(|r| Polygon::new(LineString::new(r), vec![])).collect();
    for h in inner {
        if let Some(p) = polys.iter_mut().find(|p| p.contains(&h[0])) {
            p.interiors_push(LineString::new(h));
        }
    }
    (!polys.is_empty()).then(|| MultiPolygon(polys))
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let tiles = tiles_covering(proj.bbox(half), m.tile_zoom);
    let dir = net::cache_root().join(&m.id);
    let numbered: Vec<(usize, (u32, u32))> = tiles.iter().copied().enumerate().collect();
    let results: Vec<Result<(Value, bool)>> = numbered
        .net_map(|&(k, (x, y))| {
            let b = tile_bbox(x, y, m.tile_zoom);
            let q = overpass_query(&p, b);
            let path = dir.join(format!("{}_{}_{}_{}.json", m.tile_zoom, x, y, net::hash8(&q)));
            let (bytes, hit) = net::cached_bytes(&path, || {
                match net::post_form(&p.overpass, k, &[("data", &q)], valid_overpass) {
                    Ok(b) => Ok(b),
                    Err(e) => {
                        let els = api_tile(&p, m.tile_zoom, x, y).with_context(|| format!("Overpass failed ({e:#}) and so did the OSM API"))?;
                        Ok(serde_json::to_vec(&serde_json::json!({ "elements": els }))?)
                    }
                }
            })?;
            Ok((serde_json::from_slice(&bytes)?, hit))
        });
    let mut seen: BTreeSet<(String, i64)> = BTreeSet::new();
    let mut claims = vec![];
    let mut all_hit = true;
    for r in results {
        let (v, hit) = r.with_context(|| format!("{}: a tile could not be fetched", m.id))?;
        all_hit &= hit;
        for e in v["elements"].as_array().cloned().unwrap_or_default() {
            let ty = e["type"].as_str().unwrap_or("").to_string();
            let id = e["id"].as_i64().unwrap_or(0);
            if !seen.insert((ty.clone(), id)) {
                continue;
            }
            let Some(tags) = e["tags"].as_object() else { continue };
            let fields: BTreeMap<String, Value> = tags.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            let mut geoms: Vec<(&str, Geom)> = vec![];
            match ty.as_str() {
                "node" => geoms.push(("point", Geom::Point(proj.fwd(e["lat"].as_f64().unwrap_or(0.0), e["lon"].as_f64().unwrap_or(0.0))))),
                "way" => {
                    let pts = pts_of(&e["geometry"], proj);
                    if pts.len() < 2 {
                        continue;
                    }
                    let closed = pts.len() > 3 && pts[0] == *pts.last().unwrap();
                    if closed {
                        let poly = Polygon::new(LineString::new(pts.clone()), vec![]);
                        if poly.unsigned_area() > 0.0 {
                            geoms.push(("area", Geom::Area(MultiPolygon(vec![poly]))));
                        }
                    }
                    geoms.push(("line", Geom::Line(pts)));
                }
                "relation" => {
                    if let Some(a) = multipolygon(&e, proj) {
                        geoms.push(("area", Geom::Area(a)));
                    }
                }
                _ => {}
            }
            for (gk, g) in geoms {
                for (kind, attrs) in m.apply(&fields, gk) {
                    claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: format!("{}/{}", ty, id), kind, geom: g.clone(), attrs, priority: m.priority, attrs_only: false });
                }
            }
        }
    }
    Ok(Got::Claims(claims, all_hit, String::new()))
}
