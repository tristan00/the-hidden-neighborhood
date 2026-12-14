//! Datasets split into quadkey files of GeoJSON lines, listed in an index CSV (e.g. the Microsoft
//! global ML building footprints). Files are downloaded once and cut per place.

use super::Got;
use map::claims::{Claim, Geom};
use crate::manifest::Manifest;
use crate::net;
use map::proj::{quadkey, tiles_covering, Proj};
use anyhow::{Context, Result};
use flate2::read::GzDecoder;
use geo::{BoundingRect, LineString, MultiPolygon, Polygon};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    index_url: String,
    quadkey_column: String,
    url_column: String,
    kind: String,
    #[serde(default)]
    set: BTreeMap<String, Value>,
    /// claim attribute -> property name
    #[serde(default)]
    fields: BTreeMap<String, String>,
    /// a numeric property below this value means "unknown" (the dataset's own convention)
    #[serde(default)]
    unknown_below: Option<f64>,
}

fn csv_row(line: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut q = false;
    for ch in line.chars() {
        match ch {
            '"' => q = !q,
            ',' if !q => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let dir = net::cache_root().join(&m.id);
    let (idx, _) = net::cached_bytes(&dir.join("index.csv"), || net::get(&p.index_url))?;
    let idx = String::from_utf8_lossy(&idx).to_string();
    let mut lines = idx.lines();
    let head = csv_row(lines.next().context("empty index")?);
    let qc = head.iter().position(|h| *h == p.quadkey_column).context("quadkey column")?;
    let uc = head.iter().position(|h| *h == p.url_column).context("url column")?;
    let want: Vec<String> = tiles_covering(proj.bbox(half), m.tile_zoom).into_iter().map(|(x, y)| quadkey(x, y, m.tile_zoom)).collect();
    let urls: Vec<String> = lines.map(csv_row).filter(|r| r.len() > qc.max(uc) && want.iter().any(|w| w.trim_start_matches('0') == r[qc].trim_start_matches('0') || *w == r[qc])).map(|r| r[uc].clone()).collect();
    if urls.is_empty() {
        return Ok(Got::Nothing("no quadkey file covers this place".into()));
    }
    let (s, w, n, e) = proj.bbox(half);
    let place_key = format!("{:.4}_{:.4}_{}", proj.lat0, proj.lon0, half as i64);
    let cut_path = dir.join("cut").join(format!("{place_key}_{}.json", net::hash8(&urls.join(","))));
    let (cut, hit) = net::cached_json(&cut_path, || {
        let mut feats = vec![];
        for u in &urls {
            let (gz, _) = net::cached_bytes(&dir.join("files").join(format!("{}.gz", net::hash8(u))), || net::get(u))?;
            for line in BufReader::new(GzDecoder::new(&gz[..])).lines() {
                let line = line.with_context(|| format!("reading {u}"))?;
                if line.trim().is_empty() {
                    continue;
                }
                let f: Value = serde_json::from_str(&line).with_context(|| format!("a line of {u}"))?;
                let ring = &f["geometry"]["coordinates"][0];
                let inside = ring.as_array().is_some_and(|r| r.iter().any(|q| {
                    let (lo, la) = (q[0].as_f64().unwrap_or(0.0), q[1].as_f64().unwrap_or(0.0));
                    la >= s && la <= n && lo >= w && lo <= e
                }));
                if inside {
                    feats.push(f);
                }
            }
        }
        Ok(Value::Array(feats))
    })?;
    let mut claims = vec![];
    for (i, f) in cut.as_array().cloned().unwrap_or_default().into_iter().enumerate() {
        let polys: Vec<Polygon> = match f["geometry"]["type"].as_str() {
            Some("Polygon") => vec![f["geometry"]["coordinates"].clone()],
            Some("MultiPolygon") => f["geometry"]["coordinates"].as_array().cloned().unwrap_or_default(),
            _ => vec![],
        }
        .into_iter()
        .filter_map(|pc| {
            let rings: Vec<LineString> = pc.as_array()?.iter().map(|r| LineString::new(r.as_array().map(|a| a.iter().map(|q| proj.fwd(q[1].as_f64().unwrap_or(0.0), q[0].as_f64().unwrap_or(0.0))).collect()).unwrap_or_default())).collect();
            let mut it = rings.into_iter();
            Some(Polygon::new(it.next()?, it.collect()))
        })
        .collect();
        let mp = MultiPolygon(polys);
        if mp.bounding_rect().is_none() {
            continue;
        }
        let mut a = p.set.clone();
        for (attr, prop) in &p.fields {
            if let Some(v) = f["properties"].get(prop) {
                if let (Some(x), Some(lo)) = (v.as_f64(), p.unknown_below) {
                    if x < lo {
                        continue;
                    }
                }
                if !v.is_null() {
                    a.insert(attr.clone(), v.clone());
                }
            }
        }
        claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: format!("{i}_{}", net::hash8(&f["geometry"].to_string())), kind: p.kind.clone(), geom: Geom::Area(mp), attrs: a, priority: m.priority, attrs_only: false });
    }
    Ok(Got::Claims(claims, hit, String::new()))
}
