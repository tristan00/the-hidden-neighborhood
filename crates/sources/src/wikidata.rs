//! Wikidata over SPARQL GET (keyless; the endpoint the manifest names, each host as defs/net.toml limits it). The
//! items asked are the QIDs other sources' claims carry (`wikidata=` on OSM buildings,
//! `brand:wikidata=` on shops), named by the manifest's `reads` and `qid_attr`; they are asked in
//! chunks. Each answer row becomes fields (variable -> value, an entity URI shortened to its QID),
//! the manifest's rules turn those into attributes, and each claim that carried the QID gets them
//! as an attributes-only claim of the rule's kind over its own geometry (so the facts attach to
//! the object the QID was tagged on, never make one). `sparql` is also used by `place`.

use anyhow::{bail, Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::Manifest;
use sources_core::{net, Got};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// equivalent SPARQL endpoints (GET ?query=), asked in turn until one answers
    endpoints: Vec<String>,
    /// the query; {values} becomes the chunk's items as `wd:Q1 wd:Q2 ...`
    query: String,
    /// items per query
    chunk: usize,
    /// the answer variable that holds the item
    key: String,
    /// the claim attribute (of the sources this one `reads`) holding QIDs ("Q1" or "Q1;Q2")
    qid_attr: String,
}

/// the prefix of an entity's URI in an answer (Wikidata's concept URIs, wikidata.org/wiki/Wikidata:Identifiers)
const ENTITY_PREFIX: &str = "http://www.wikidata.org/entity/";
/// XML Schema numeric datatypes, whose literals are numbers (SPARQL 1.1 Query Results JSON, W3C)
const NUMERIC: [&str; 4] = ["http://www.w3.org/2001/XMLSchema#integer", "http://www.w3.org/2001/XMLSchema#decimal", "http://www.w3.org/2001/XMLSchema#double", "http://www.w3.org/2001/XMLSchema#float"];

/// a binding of a SPARQL JSON answer as a value: an entity URI as its QID, a numeric literal as a
/// number, anything else as text
fn binding(b: &Value) -> Option<Value> {
    let v = b["value"].as_str()?;
    if b["type"] == "uri" {
        return Some(Value::String(v.strip_prefix(ENTITY_PREFIX).unwrap_or(v).to_string()));
    }
    if b["datatype"].as_str().is_some_and(|d| NUMERIC.contains(&d)) {
        if let Ok(x) = v.parse::<f64>() {
            return Some(serde_json::json!(x));
        }
    }
    Some(Value::String(v.to_string()))
}

/// the rows of a SPARQL JSON answer
pub fn rows(answer: &Value) -> Result<Vec<BTreeMap<String, Value>>> {
    let bs = answer["results"]["bindings"].as_array().with_context(|| format!("not a SPARQL JSON answer: {}", net::excerpt(answer.to_string().as_bytes())))?;
    Ok(bs.iter().map(|r| r.as_object().map(|o| o.iter().filter_map(|(k, b)| Some((k.clone(), binding(b)?))).collect()).unwrap_or_default()).collect())
}

/// one query's answer rows from the first endpoint that answers, cached under `dir` by the query
/// text (the endpoints serve the same data, so the answer is the query's whichever gave it)
pub fn sparql(endpoints: &[String], query: &str, dir: &std::path::Path) -> Result<(Vec<BTreeMap<String, Value>>, bool)> {
    let path = dir.join(format!("{}.json", net::hash8(query)));
    let (v, hit) = net::cached_json(&path, || {
        let rq = net::Req { headers: [("Accept".to_string(), "application/sparql-results+json".to_string())].into(), named: true, ..Default::default() };
        let mut errs = vec![];
        for endpoint in endpoints {
            let url = format!("{endpoint}?query={}", net::urlenc(query));
            match net::get_req(&url, &rq) {
                Ok(Some(b)) => match serde_json::from_slice(&b) {
                    Ok(v) => return Ok(v),
                    Err(e) => errs.push(format!("not JSON from {endpoint} ({e}): {}", net::excerpt(&b))),
                },
                Ok(None) => errs.push(format!("404 from {endpoint}")),
                Err(e) => errs.push(format!("{e:#}")),
            }
        }
        bail!("no SPARQL endpoint answered: {}", errs.join("; "))
    })?;
    Ok((rows(&v)?, hit))
}

/// the QIDs in an attribute value: "Q1", "Q1;Q2" (OSM's multi-value separator)
fn qids(v: &Value) -> Vec<String> {
    let s = match v {
        Value::String(s) => s.as_str(),
        _ => return vec![],
    };
    s.split(';').map(str::trim).filter(|q| q.len() > 1 && q.starts_with('Q') && q[1..].chars().all(|c| c.is_ascii_digit())).map(String::from).collect()
}

/// the rows of one item merged: for each variable the first row that binds it
fn merge(rows: &[BTreeMap<String, Value>], key: &str) -> BTreeMap<String, BTreeMap<String, Value>> {
    let mut by: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    for r in rows {
        let Some(Value::String(q)) = r.get(key) else { continue };
        let e = by.entry(q.clone()).or_default();
        for (k, v) in r {
            e.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    by
}

fn geom_kind(g: &Geom) -> &'static str {
    match g {
        Geom::Point(_) => "point",
        Geom::Line(_) => "line",
        Geom::Area(_) => "area",
    }
}

/// the attribute claims for the read claims, given each item's merged fields
fn attach(m: &Manifest, p: &Params, given: &[Claim], facts: &BTreeMap<String, BTreeMap<String, Value>>) -> Vec<Claim> {
    let mut out = vec![];
    for c in given {
        for q in c.attrs.get(&p.qid_attr).map(qids).unwrap_or_default() {
            let Some(fields) = facts.get(&q) else { continue };
            for (kind, attrs) in m.apply(fields, geom_kind(&c.geom)) {
                if attrs.is_empty() {
                    continue;
                }
                out.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: format!("{}/{}/{q}", c.source, c.fid), kind, geom: c.geom.clone(), attrs, priority: m.priority, attrs_only: true });
            }
        }
    }
    out
}

pub fn fetch(m: &Manifest, _proj: &Proj, _half: f64, given: &[Claim]) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    if p.chunk == 0 || !p.query.contains("{values}") {
        bail!("{}: chunk must be positive and the query must hold {{values}}", m.id);
    }
    let all: BTreeSet<String> = given.iter().filter_map(|c| c.attrs.get(&p.qid_attr)).flat_map(qids).collect();
    if all.is_empty() {
        return Ok(Got::Nothing(format!("no claim of {:?} here carries {}", m.reads, p.qid_attr)));
    }
    let list: Vec<&String> = all.iter().collect();
    let dir = net::cache_root().join(&m.id);
    let mut rs = vec![];
    let mut hit = true;
    for ch in list.chunks(p.chunk) {
        let values: Vec<String> = ch.iter().map(|q| format!("wd:{q}")).collect();
        let (r, h) = sparql(&p.endpoints, &p.query.replace("{values}", &values.join(" ")), &dir)?;
        hit &= h;
        rs.extend(r);
    }
    let facts = merge(&rs, &p.key);
    let claims = attach(m, &p, given, &facts);
    let note = format!("{} items asked, {} with facts", all.len(), facts.len());
    if claims.is_empty() {
        return Ok(Got::Nothing(note));
    }
    Ok(Got::Claims(claims, hit, note))
}
