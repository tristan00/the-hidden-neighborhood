//! GBIF occurrence counts per species around the place (keyless API), for each group the manifest
//! names by a filter (a class of animals: mammals, birds): the occurrence search faceted by species
//! counts the records in the square, and each species key is named by the species API (cached
//! once, independent of place). Each species becomes a record of fields (the species API's own,
//! plus `count` and `group`) that the manifest's rules turn into claims at the centre: the animals
//! seen here, measured, for the game (no region's species table).

use anyhow::{Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::{json, Value};
use sources_core::manifest::Manifest;
use sources_core::{net::{self, NetMap}, Got};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    name: String,
    /// query terms selecting the group (e.g. classKey=359)
    filter: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// facet counts over the box: {s} {w} {n} {e} (degrees), {filter}
    count_url: String,
    /// one species by key: {key}
    species_url: String,
    /// the facet's field in the answer (e.g. SPECIES_KEY)
    facet: String,
    /// the most species asked per group (the facet limit in count_url): reaching it is noted
    facet_limit: usize,
    groups: Vec<Group>,
}

/// (species key, records) from a faceted answer
fn counts(v: &Value, facet: &str) -> Vec<(u64, u64)> {
    let f = v["facets"].as_array().and_then(|f| f.iter().find(|x| x["field"] == facet));
    f.and_then(|f| f["counts"].as_array()).map(|cs| cs.iter().filter_map(|c| Some((c["name"].as_str()?.parse().ok()?, c["count"].as_u64()?))).collect()).unwrap_or_default()
}

/// the fields of one species record: the species API's top-level values, its count and group
fn fields(species: &Value, count: u64, group: &str) -> BTreeMap<String, Value> {
    let mut f: BTreeMap<String, Value> = species.as_object().map(|o| o.iter().filter(|(_, v)| !v.is_object() && !v.is_array()).map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
    f.insert("count".into(), json!(count));
    f.insert("group".into(), json!(group));
    f
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (s, w, n, e) = proj.bbox(half);
    let dir = net::cache_root().join(&m.id);
    let mut claims = vec![];
    let mut notes = vec![];
    let mut hit = true;
    let group_counts: Vec<Result<(Value, bool)>> = p.groups.net_map(|g| {
        let url = p.count_url.replace("{s}", &format!("{s:.5}")).replace("{w}", &format!("{w:.5}")).replace("{n}", &format!("{n:.5}")).replace("{e}", &format!("{e:.5}")).replace("{filter}", &g.filter);
        let (v, h) = net::cached_json(&dir.join(format!("counts_{}.json", net::hash8(&url))), || net::get_json_named(&url))?;
        Ok((v, h))
    });
    let mut todo: Vec<(&str, u64, u64)> = vec![];
    for (g, r) in p.groups.iter().zip(group_counts) {
        let (v, h) = r?;
        hit &= h;
        let cs = counts(&v, &p.facet);
        if cs.len() >= p.facet_limit {
            notes.push(format!("{}: the {} most recorded species only", g.name, p.facet_limit));
        }
        for (k, nrec) in cs {
            todo.push((g.name.as_str(), k, nrec));
        }
    }
    let sp_dir = dir.join("species");
    let fetched: Vec<Result<Value>> = todo.net_map(|&(_, k, _)| {
        let su = p.species_url.replace("{key}", &k.to_string());
        let (sp, _) = net::cached_json(&sp_dir.join(format!("{k}.json")), || net::get_json_named(&su))?;
        Ok(sp)
    });
    for (&(gname, k, nrec), r) in todo.iter().zip(fetched) {
        let sp = r?;
        for (kind, attrs) in m.apply(&fields(&sp, nrec, gname), "point") {
            claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: format!("{gname}/{k}"), kind, geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }), attrs, priority: m.priority, attrs_only: false });
        }
    }
    if claims.is_empty() {
        return Ok(Got::Nothing(format!("no occurrence records of {} here", p.groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>().join(", "))));
    }
    Ok(Got::Claims(claims, hit, notes.join("; ")))
}
