//! GBIF occurrence counts of plant genera around the place (keyless API): one evidence claim per
//! genus of `defs/flora.toml` with its number of occurrence records in the square. A measured local
//! genus mix, for trees whose name no source gives. Genus names become GBIF keys through the
//! species-match API (each cached once, independent of place).

use super::Got;
use crate::core::claims::{Claim, Geom};
use crate::core::manifest::Manifest;
use crate::core::net;
use crate::core::proj::Proj;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// genus name -> key: {name}
    match_url: String,
    /// facet counts over the box: {s} {w} {n} {e} (degrees), {taxa} (taxonKey=k&... for each genus)
    count_url: String,
    /// a match below this confidence (GBIF's own 0-100) is not the genus
    min_confidence: i64,
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let flora = crate::core::defs::raw("flora")?;
    let genera: Vec<String> = flora.get("genus").and_then(|g| g.as_table()).context("defs/flora.toml has no [genus]")?.keys().cloned().collect();
    let mut keys: BTreeMap<u64, String> = BTreeMap::new();
    let mut unmatched = vec![];
    for g in &genera {
        let url = p.match_url.replace("{name}", g);
        let (v, _) = net::cached_json(&net::cache_root().join(&m.id).join("match").join(format!("{g}_{}.json", net::hash8(&url))), || net::get_json(&url))?;
        // an exact accepted genus of that name: the match itself, or (a name several kingdoms or
        // ranks share is no single match) the one accepted exact genus among its alternatives
        let exact = |x: &Value| x["rank"] == "GENUS" && x["matchType"] == "EXACT" && x["canonicalName"] == g.as_str() && x["kingdom"] == "Plantae" && x["status"] == "ACCEPTED" && x["confidence"].as_i64().unwrap_or(0) >= p.min_confidence;
        let alts: Vec<&Value> = v["alternatives"].as_array().map(|a| a.iter().filter(|x| exact(x)).collect()).unwrap_or_default();
        let hit = if exact(&v) { Some(&v) } else if alts.len() == 1 { Some(alts[0]) } else { None };
        match (hit.is_some(), hit.and_then(|h| h["usageKey"].as_u64())) {
            (true, Some(k)) => {
                keys.insert(k, g.clone());
            }
            _ => unmatched.push(g.clone()),
        }
    }
    if keys.is_empty() {
        bail!("{}: no genus of defs/flora.toml matched a GBIF genus", m.id);
    }
    let (s, w, n, e) = proj.bbox(half);
    let taxa: Vec<String> = keys.keys().map(|k| format!("taxonKey={k}")).collect();
    let url = p.count_url.replace("{s}", &format!("{s:.5}")).replace("{w}", &format!("{w:.5}")).replace("{n}", &format!("{n:.5}")).replace("{e}", &format!("{e:.5}")).replace("{taxa}", &taxa.join("&"));
    let (v, hit) = net::cached_json(&net::cache_root().join(&m.id).join(format!("counts_{}.json", net::hash8(&url))), || net::get_json(&url))?;
    let counts = v["facets"].as_array().and_then(|f| f.iter().find(|x| x["field"] == "GENUS_KEY")).and_then(|f| f["counts"].as_array()).cloned().unwrap_or_default();
    let mut claims = vec![];
    for c in counts {
        let (Some(k), Some(nrec)) = (c["name"].as_str().and_then(|s| s.parse::<u64>().ok()), c["count"].as_u64()) else { continue };
        let Some(g) = keys.get(&k) else { continue };
        let mut attrs = BTreeMap::new();
        attrs.insert("genus".to_string(), Value::String(g.clone()));
        attrs.insert("records".to_string(), json!(nrec));
        claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: format!("genus/{k}"), kind: "plant_records".into(), geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }), attrs, priority: m.priority, attrs_only: false });
    }
    let note = if unmatched.is_empty() { String::new() } else { format!("genera with no exact GBIF match: {}", unmatched.join(", ")) };
    if claims.is_empty() {
        return Ok(Got::Nothing(format!("no occurrence records of these genera here. {note}")));
    }
    Ok(Got::Claims(claims, hit, note))
}
