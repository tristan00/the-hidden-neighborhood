//! A point probe of the built map (EVL-110): everything in map.json within a radius of a spot,
//! with its source, inferred mark, filled marks and lot, nearest first, and the ledger's notes on
//! the kinds found, so a photo mismatch at that spot is explained in seconds (which claim, which
//! source, what was dropped and why). It reads any layer of the map the same way: an object of a
//! layer is near when its point (`p`), line (`line`) or rings (`rings`) come within the radius.

use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::path::Path;

fn pt(v: &Value) -> Option<[f64; 2]> {
    Some([v.get(0)?.as_f64()?, v.get(1)?.as_f64()?])
}

fn seg(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    super::pose::seg_dist(p, a, b)
}

/// distance from `p` to an object's geometry (0 inside its rings), None when it has none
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

/// an object without its geometry arrays (kept short for reading)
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

/// the radius a probe takes by default: the farthest a photo's ground pixel is placed on the plan
/// (defs/photos.toml ground.reach), so a probe at a photo's spot covers what its ground shows
pub fn default_radius() -> Result<f64> {
    Ok(map::defs::load::<super::Def>("photos")?.ground.reach)
}

/// everything within `radius` of (x, y) in `<dir>/map.json`, nearest first, and the ledger's gaps
/// and conflicts mentioning the layers found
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
    // the ledger's notes on those kinds (its keys and lines name kinds in the singular, e.g. "barrier")
    let ledger: Value = std::fs::read(dir.join("ledger.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let mentions = |s: &str| layers.iter().any(|l| s.contains(l.trim_end_matches('s')));
    let gaps: Vec<Value> = ledger["gaps"].as_object().into_iter().flatten().filter(|(k, _)| mentions(k)).map(|(k, v)| json!({k.clone(): v})).collect();
    let conflicts: Vec<Value> = ledger["conflicts"].as_array().into_iter().flatten().filter(|c| c.as_str().is_some_and(mentions)).cloned().collect();
    Ok(json!({"at": [x, y], "radius_m": radius, "found": near.into_iter().map(|(_, v)| v).collect::<Vec<_>>(), "ledger_gaps": gaps, "ledger_conflicts": conflicts}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_objects_of_any_layer_by_their_geometry() {
        let dir = std::env::temp_dir().join("verify_probe");
        std::fs::create_dir_all(&dir).unwrap();
        let map = json!({
            "buildings": [{"rings": [[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]], "source": "osm"}],
            "barriers": [{"line": [[20.0, 0.0], [20.0, 10.0]], "kind": "fence", "source": "lidar"}],
            "trees": [{"p": [3.0, 3.0], "source": "city"}],
            "meta": {"lat": 0.0},
        });
        std::fs::write(dir.join("map.json"), serde_json::to_vec(&map).unwrap()).unwrap();
        std::fs::write(dir.join("ledger.json"), br#"{"gaps": {"barrier form": "1 of 1 unknown"}, "conflicts": ["tree a vs b"]}"#).unwrap();
        let r = probe(&dir, 5.0, 5.0, 4.0).unwrap();
        let found: Vec<&str> = r["found"].as_array().unwrap().iter().map(|f| f["layer"].as_str().unwrap()).collect();
        // inside the building (0 m), then the tree; the fence 15 m away is out of reach
        assert_eq!(found, vec!["buildings", "trees"]);
        assert_eq!(r["ledger_conflicts"].as_array().unwrap().len(), 1);
        assert_eq!(probe(&dir, 18.0, 5.0, 4.0).unwrap()["found"][0]["object"]["kind"], "fence");
    }
}
