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

use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    overpass: Vec<String>,
    api: String,
    api_split_depth: u32,
    timeout_s: u32,
    #[serde(default)]
    selectors: Vec<String>,
}

fn overpass_query(p: &Params, b: (f64, f64, f64, f64), timeout_s: u32) -> String {
    let bb = format!("{},{},{},{}", b.0, b.1, b.2, b.3);
    let body = if p.selectors.is_empty() {
        format!("way({bb});node({bb})(if:count_tags()>0);relation[\"type\"=\"multipolygon\"]({bb});")
    } else {
        p.selectors.iter().map(|s| format!("way{s}({bb});node{s}({bb});")).collect::<String>()
    };
    format!("[out:json][timeout:{timeout_s}];({body});out body geom qt;")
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

fn api_box(p: &Params, b: (f64, f64, f64, f64), depth: u32, deadline: Instant) -> Result<Vec<Value>> {
    if Instant::now() >= deadline {
        bail!("OSM API deadline exceeded");
    }
    net::check_host(&p.api)?;
    let url = format!("{}?bbox={},{},{},{}", p.api, b.1, b.0, b.3, b.2);
    match net::get_json(&url) {
        Ok(raw) => {
            let els = api_to_geom(&raw)?["elements"].as_array().cloned().unwrap_or_default();
            if p.selectors.is_empty() {
                return Ok(els);
            }
            let mut filtered = Vec::new();
            for e in els {
                let tags = e["tags"].as_object().cloned().unwrap_or_default();
                let mut any = false;
                for s in &p.selectors {
                    any |= selector_holds(s, &tags)?;
                }
                if any {
                    filtered.push(e);
                }
            }
            Ok(filtered)
        }
        Err(e) if depth < p.api_split_depth.min(2) && Instant::now() < deadline && format!("{e:#}").contains("400") => {
            let (my, mx) = ((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0);
            let mut out = vec![];
            for q in [(b.0, b.1, my, mx), (b.0, mx, my, b.3), (my, b.1, b.2, mx), (my, mx, b.2, b.3)] {
                out.extend(api_box(p, q, depth + 1, deadline)?);
            }
            Ok(out)
        }
        Err(e) => Err(e),
    }
}

fn overpass_tile(p: &Params, k: usize, b: (f64, f64, f64, f64), mirror_s: u64, deadline: Instant) -> Result<Vec<u8>> {
    if Instant::now() >= deadline {
        bail!("Overpass deadline exceeded");
    }
    let q = overpass_query(p, b, mirror_s as u32);
    match net::post_form(&p.overpass, k, &[("data", &q)], mirror_s, valid_overpass) {
        Ok(bytes) => Ok(bytes),
        Err(e) => {
            let any_healthy = p.overpass.iter().any(|u| net::check_host(u).is_ok());
            if !any_healthy || Instant::now() >= deadline {
                return Err(e);
            }
            let sub_s = mirror_s.min(12);
            let (my, mx) = ((b.0 + b.2) / 2.0, (b.1 + b.3) / 2.0);
            let quads = [(b.0, b.1, my, mx), (b.0, mx, my, b.3), (my, b.1, b.2, mx), (my, mx, b.2, b.3)];
            let mut merged = Vec::new();
            for (qi, &qb) in quads.iter().enumerate() {
                if Instant::now() >= deadline {
                    bail!("Overpass split-bbox deadline exceeded");
                }
                let qq = overpass_query(p, qb, sub_s as u32);
                let qb_bytes = net::post_form(&p.overpass, k + qi, &[("data", &qq)], sub_s, valid_overpass)?;
                let v: Value = serde_json::from_slice(&qb_bytes)?;
                merged.extend(v["elements"].as_array().cloned().unwrap_or_default());
            }
            Ok(serde_json::to_vec(&serde_json::json!({ "elements": merged }))?)
        }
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
    let mirror_s = (p.timeout_s as u64).clamp(5, 18);
    let deadline = Instant::now() + Duration::from_secs(net::def().core_timeout_s.max(p.timeout_s as u64).max(60));
    let numbered: Vec<(usize, (u32, u32))> = tiles.iter().copied().enumerate().collect();
    let results: Vec<Result<(Value, bool)>> = numbered
        .net_map(|&(k, (x, y))| {
            let b = tile_bbox(x, y, m.tile_zoom);
            let q = overpass_query(&p, b, p.timeout_s);
            let path = dir.join(format!("{}_{}_{}_{}.json", m.tile_zoom, x, y, net::hash8(&q)));
            let (bytes, hit) = net::cached_bytes(&path, || {
                match overpass_tile(&p, k, b, mirror_s, deadline) {
                    Ok(b) => Ok(b),
                    Err(e) => {
                        let els = api_box(&p, b, 0, deadline).with_context(|| format!("Overpass failed ({e:#}) and so did the OSM API"))?;
                        Ok(serde_json::to_vec(&serde_json::json!({ "elements": els }))?)
                    }
                }
            })?;
            Ok((serde_json::from_slice(&bytes)?, hit))
        });
    let mut seen: BTreeSet<(String, i64)> = BTreeSet::new();
    let mut claims = vec![];
    let mut all_hit = true;
    let mut ok_tiles = 0usize;
    let mut failed_tiles = 0usize;
    let mut first_err = None;
    for r in results {
        let (v, hit) = match r {
            Ok(v) => v,
            Err(e) => {
                failed_tiles += 1;
                if first_err.is_none() {
                    first_err = Some(e);
                }
                continue;
            }
        };
        ok_tiles += 1;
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
    if ok_tiles == 0 {
        return Err(first_err.unwrap_or_else(|| anyhow::anyhow!("{}: no tile could be fetched", m.id)));
    }
    let note = if failed_tiles > 0 {
        format!("{ok_tiles} tile(s) fetched, {failed_tiles} skipped")
    } else {
        String::new()
    };
    Ok(Got::Claims(claims, all_hit, note))
}
