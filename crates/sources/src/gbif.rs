//! GBIF occurrence counts of plant genera around the place (keyless API): one evidence claim per
//! genus of `defs/flora.toml` with its number of occurrence records in the square. A measured local
//! genus mix, for trees whose name no source gives. Genus names become GBIF keys through the
//! species-match API (each cached once, independent of place).

use sources_core::Got;
use map::claims::{Claim, Geom};
use sources_core::manifest::Manifest;
use sources_core::net::{self, NetMap};
use map::proj::Proj;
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
    let flora = map::defs::raw("flora")?;
    let genera: Vec<String> = flora.get("genus").and_then(|g| g.as_table()).context("defs/flora.toml has no [genus]")?.keys().cloned().collect();
    let match_dir = net::cache_root().join(&m.id).join("match");
    let matched: Vec<Result<Value>> = genera.net_map(|g| {
        let url = p.match_url.replace("{name}", g);
        let (v, _) = net::cached_json(&match_dir.join(format!("{g}_{}.json", net::hash8(&url))), || net::get_json(&url))?;
        Ok(v)
    });
    let mut keys: BTreeMap<u64, String> = BTreeMap::new();
    let mut unmatched = vec![];
    for (g, r) in genera.iter().zip(matched) {
        let v = r?;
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpeciesParams {
    /// the definition file and its array of tables naming the species: each row's `name` (the
    /// game's id) and `taxon` (the scientific name GBIF matches)
    names_def: String,
    names_table: String,
    /// scientific name -> key: {name}
    match_url: String,
    /// facet counts of species keys over the box: {s} {w} {n} {e}, {taxa}
    count_url: String,
    min_confidence: i64,
    /// widen the search square through `widen_m` (m) when the local box has fewer total records
    /// than `min_total_records` (sparse citizen-science coverage in smaller towns)
    #[serde(default)]
    min_total_records: u64,
    #[serde(default)]
    widen_m: Vec<f64>,
}

/// GBIF occurrence counts of the species a definition table names, in the square: one claim per
/// species with records (`animal_records`: name, taxon, records). Species with no records here make
/// no claim; a name GBIF does not match exactly is an error (the table is wrong, not the place).
pub fn fetch_species(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: SpeciesParams = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let def = map::defs::raw(&p.names_def)?;
    let rows = def.get(&p.names_table).and_then(|t| t.as_array()).with_context(|| format!("defs/{}.toml has no [[{}]]", p.names_def, p.names_table))?;
    let parsed: Vec<(&str, &str)> = rows
        .iter()
        .map(|r| {
            let (Some(name), Some(taxon)) = (r.get("name").and_then(|v| v.as_str()), r.get("taxon").and_then(|v| v.as_str())) else {
                bail!("defs/{}.toml [[{}]]: a row without name and taxon", p.names_def, p.names_table)
            };
            Ok((name, taxon))
        })
        .collect::<Result<_>>()?;
    let match_dir = net::cache_root().join(&m.id).join("match");
    let matched: Vec<Result<Value>> = parsed.net_map(|&(name, taxon)| {
        let url = p.match_url.replace("{name}", &net::urlenc(taxon));
        let (v, _) = net::cached_json(&match_dir.join(format!("{}_{}.json", name, net::hash8(&url))), || net::get_json(&url))?;
        Ok(v)
    });
    let mut keys: BTreeMap<u64, (String, String)> = BTreeMap::new();
    for (&(name, taxon), r) in parsed.iter().zip(matched) {
        let v = r?;
        let ok = v["matchType"] == "EXACT" && v["canonicalName"] == taxon && v["confidence"].as_i64().unwrap_or(0) >= p.min_confidence;
        match (ok, v["usageKey"].as_u64()) {
            (true, Some(k)) => {
                keys.insert(k, (name.to_string(), taxon.to_string()));
            }
            _ => bail!("{}: {taxon} ({name}) has no exact GBIF match", m.id),
        }
    }
    let taxa: Vec<String> = keys.keys().map(|k| format!("taxonKey={k}")).collect();
    let taxa_q = taxa.join("&");
    let mut best_counts = vec![];
    let mut best_total = 0u64;
    let mut used_half = half;
    let mut hit = true;
    for r in std::iter::once(half).chain(p.widen_m.iter().copied()) {
        let (s, w, n, e) = proj.bbox(r);
        let url = p.count_url.replace("{s}", &format!("{s:.5}")).replace("{w}", &format!("{w:.5}")).replace("{n}", &format!("{n:.5}")).replace("{e}", &format!("{e:.5}")).replace("{taxa}", &taxa_q);
        let (v, h) = net::cached_json(&net::cache_root().join(&m.id).join(format!("counts_{}.json", net::hash8(&url))), || net::get_json(&url))?;
        hit &= h;
        let counts = v["facets"].as_array().and_then(|f| f.iter().find(|x| x["field"] == "SPECIES_KEY")).and_then(|f| f["counts"].as_array()).cloned().unwrap_or_default();
        let total: u64 = counts.iter().filter_map(|c| c["count"].as_u64()).sum();
        if total >= best_total {
            best_total = total;
            best_counts = counts;
            used_half = r;
        }
        if total >= p.min_total_records {
            break;
        }
    }
    let mut claims = vec![];
    for c in best_counts {
        let (Some(k), Some(nrec)) = (c["name"].as_str().and_then(|s| s.parse::<u64>().ok()), c["count"].as_u64()) else { continue };
        let Some((name, taxon)) = keys.get(&k) else { continue };
        let mut attrs = BTreeMap::new();
        attrs.insert("name".to_string(), Value::String(name.clone()));
        attrs.insert("taxon".to_string(), Value::String(taxon.clone()));
        attrs.insert("records".to_string(), json!(nrec));
        claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: format!("species/{k}"), kind: "animal_records".into(), geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }), attrs, priority: m.priority, attrs_only: false });
    }
    if claims.is_empty() {
        return Ok(Got::Nothing("no occurrence records of these species here".into()));
    }
    let note = if used_half > half { format!("widened to {:.0} km ({best_total} records)", used_half / map::units::decimal_scale(3)) } else { String::new() };
    Ok(Got::Claims(claims, hit, note))
}
