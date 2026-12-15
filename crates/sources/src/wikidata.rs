//! Wikidata facts of items, read from the entity API (wbgetentities: the items' statements, 50 at a
//! time, with no query budget) where the manifest names `api` and `props`, else over SPARQL GET
//! (the endpoints the manifest names, each host as defs/net.toml limits it). The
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
    /// the entity API (wbgetentities); with `props`, read instead of SPARQL
    #[serde(default)]
    api: Option<String>,
    /// the answer variables read from the entity API: each from the item's first statement of a
    /// property (preferred rank first), or its label
    #[serde(default)]
    props: Vec<Prop>,
    /// equivalent SPARQL endpoints (GET ?query=), asked in turn until one answers
    #[serde(default)]
    endpoints: Vec<String>,
    /// the query; {values} becomes the chunk's items as `wd:Q1 wd:Q2 ...`
    #[serde(default)]
    query: String,
    /// items per query
    chunk: usize,
    /// the answer variable that holds the item
    key: String,
    /// the claim attribute (of the sources this one `reads`) holding QIDs ("Q1" or "Q1;Q2")
    qid_attr: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Prop {
    /// the answer variable
    var: String,
    /// the property (P...), or none for the label
    #[serde(default)]
    prop: Option<String>,
    /// the label's language (with no property)
    #[serde(default)]
    lang: Option<String>,
    /// "year": the year of a point in time; else the value itself
    #[serde(default)]
    take: Option<String>,
    /// required Wikidata unit QID for a quantity (e.g. "Q11573" for metres); others are skipped
    #[serde(default)]
    unit: Option<String>,
    /// put before a text value (e.g. "#" before a hex colour)
    #[serde(default)]
    prefix: String,
}

/// one statement's value as an answer value: an item as its QID, a quantity as its amount, a time
/// as its year (take = "year") or its text, a text as itself
fn statement_value(dv: &Value, pr: &Prop) -> Option<Value> {
    let v = &dv["value"];
    match dv["type"].as_str()? {
        "wikibase-entityid" => v["id"].as_str().map(|q| Value::String(q.to_string())),
        "quantity" => {
            if let Some(u) = &pr.unit {
                let got = v["unit"].as_str().unwrap_or("");
                if !got.ends_with(&format!("/{u}")) && got != u {
                    return None;
                }
            }
            v["amount"].as_str().and_then(|a| a.trim_start_matches('+').parse::<f64>().ok()).map(|x| serde_json::json!(x))
        }
        "time" => {
            let t = v["time"].as_str()?;
            if pr.take.as_deref() == Some("year") {
                let neg = t.starts_with('-');
                let y: f64 = t.trim_start_matches(['+', '-']).split('-').next()?.parse().ok()?;
                Some(serde_json::json!(if neg { -y } else { y }))
            } else {
                Some(Value::String(t.to_string()))
            }
        }
        "string" | "external-id" => v.as_str().map(|s| Value::String(format!("{}{s}", pr.prefix))),
        "monolingualtext" => v["text"].as_str().map(|s| Value::String(format!("{}{s}", pr.prefix))),
        _ => None,
    }
}

/// the items' rows from the entity API, cached under `dir` by the chunk's ids
fn entities(api: &str, ids: &[&String], props: &[Prop], key: &str, dir: &std::path::Path) -> Result<(Vec<BTreeMap<String, Value>>, bool)> {
    let joined = ids.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("|");
    let url = format!("{api}?action=wbgetentities&format=json&props=claims%7Clabels&ids={}", net::urlenc(&joined));
    let (v, hit) = net::cached_json(&dir.join(format!("e_{}.json", net::hash8(&url))), || {
        let v = net::get_json_named(&url)?;
        if let Some(e) = v.get("error") {
            bail!("the entity API refused: {e}");
        }
        Ok(v)
    })?;
    let mut rows = vec![];
    for (q, e) in v["entities"].as_object().cloned().unwrap_or_default() {
        let mut row: BTreeMap<String, Value> = BTreeMap::new();
        row.insert(key.to_string(), Value::String(q.clone()));
        for pr in props {
            let got = match &pr.prop {
                None => e["labels"][pr.lang.as_deref().unwrap_or("en")]["value"].as_str().map(|s| Value::String(format!("{}{s}", pr.prefix))),
                Some(p) => {
                    let sts = e["claims"][p].as_array().cloned().unwrap_or_default();
                    let mut order: Vec<&Value> = sts.iter().filter(|s| s["rank"] != "deprecated").collect();
                    order.sort_by_key(|s| s["rank"] != "preferred");
                    order.iter().find_map(|s| statement_value(&s["mainsnak"]["datavalue"], pr))
                }
            };
            if let Some(x) = got {
                row.insert(pr.var.clone(), x);
            }
        }
        rows.push(row);
    }
    Ok((rows, hit))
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
    let api = p.api.as_ref().filter(|_| !p.props.is_empty());
    if p.chunk == 0 || (api.is_none() && !p.query.contains("{values}")) {
        bail!("{}: chunk must be positive, and without api and props the query must hold {{values}}", m.id);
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
        let (r, h) = match api {
            Some(a) => entities(a, ch, &p.props, &p.key, &dir)?,
            None => {
                let values: Vec<String> = ch.iter().map(|q| format!("wd:{q}")).collect();
                sparql(&p.endpoints, &p.query.replace("{values}", &values.join(" ")), &dir)?
            }
        };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantity_unit_filter_accepts_matching_unit_and_skips_others() {
        let pr = Prop { var: "height".into(), prop: Some("P2048".into()), lang: None, take: None, unit: Some("Q11573".into()), prefix: String::new() };
        let metres = serde_json::json!({"type": "quantity", "value": {"amount": "+42.5", "unit": "http://www.wikidata.org/entity/Q11573"}});
        let feet = serde_json::json!({"type": "quantity", "value": {"amount": "+140", "unit": "http://www.wikidata.org/entity/Q3710"}});
        assert_eq!(statement_value(&metres, &pr), Some(serde_json::json!(42.5)));
        assert_eq!(statement_value(&feet, &pr), None);
    }
}
