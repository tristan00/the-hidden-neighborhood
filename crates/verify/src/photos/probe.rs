use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::path::Path;

fn pt(v: &Value) -> Option<[f64; 2]> {
    Some([v.get(0)?.as_f64()?, v.get(1)?.as_f64()?])
}

fn seg(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    super::pose::seg_dist(p, a, b)
}

fn dist(o: &Value, p: [f64; 2]) -> Option<f64> {
    let mut best: Option<f64> = None;
    let mut take = |d: f64| best = Some(best.map_or(d, |b: f64| b.min(d)));
    if let Some(q) = o.get("p").and_then(pt) {
        take((q[0] - p[0]).hypot(q[1] - p[1]));
    }
    if let Some(l) = o.get("line").and_then(Value::as_array) {
        let l: Vec<[f64; 2]> = l.iter().filter_map(pt).collect();
        for w in l.windows(2) {
            take(seg(p, w[0], w[1]));
        }
        if let [q] = l[..] {
            take((q[0] - p[0]).hypot(q[1] - p[1]));
        }
    }
    if let Some(rs) = o.get("rings").and_then(Value::as_array) {
        let rings: Vec<Vec<[f64; 2]>> = rs.iter().map(|r| r.as_array().map(|r| r.iter().filter_map(pt).collect()).unwrap_or_default()).collect();
        if super::pose::inside_rings(&rings, p) {
            take(0.0);
        }
        for r in &rings {
            for (a, b) in r.iter().zip(r.iter().cycle().skip(1)) {
                take(seg(p, *a, *b));
            }
        }
    }
    best
}

fn brief(o: &Value) -> Value {
    let mut o = o.clone();
    if let Some(m) = o.as_object_mut() {
        for k in ["line", "rings", "parts", "cells", "levels", "openings", "elements"] {
            if let Some(v) = m.get(k) {
                let n = v.as_array().map_or(0, Vec::len);
                m.insert(k.into(), json!(format!("({n} items)")));
            }
        }
    }
    o
}

pub fn default_radius() -> Result<f64> {
    Ok(map::defs::load::<super::Def>("photos")?.ground.reach)
}

pub fn probe(dir: &Path, x: f64, y: f64, radius: f64) -> Result<Value> {
    let map: Value = serde_json::from_slice(&std::fs::read(dir.join("map.json")).context("map.json")?)?;
    let mut near = vec![];
    for (layer, v) in map.as_object().into_iter().flatten() {
        for (i, o) in v.as_array().into_iter().flatten().enumerate() {
            if let Some(d) = dist(o, [x, y]).filter(|d| *d <= radius) {
                near.push((d, json!({"layer": layer, "index": i, "distance_m": d, "object": brief(o)})));
            }
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let layers: Vec<String> = near.iter().filter_map(|(_, v)| v["layer"].as_str().map(String::from)).collect();
    let ledger: Value = std::fs::read(dir.join("ledger.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let mentions = |s: &str| layers.iter().any(|l| s.contains(l.trim_end_matches('s')));
    let gaps: Vec<Value> = ledger["gaps"].as_object().into_iter().flatten().filter(|(k, _)| mentions(k)).map(|(k, v)| json!({k.clone(): v})).collect();
    let conflicts: Vec<Value> = ledger["conflicts"].as_array().into_iter().flatten().filter(|c| c.as_str().is_some_and(mentions)).cloned().collect();
    Ok(json!({"at": [x, y], "radius_m": radius, "found": near.into_iter().map(|(_, v)| v).collect::<Vec<_>>(), "ledger_gaps": gaps, "ledger_conflicts": conflicts}))
}
