//! Any attribute nothing observed, on any object: drawn from the place's own observed values of
//! that attribute (near the object first, then over the place, conditioned on the keys the table
//! names), else a cited default whose source covers the place, else left unknown. Each value set
//! is listed in its object's `filled`. The table is `defs/fill/attribute.toml`; a new attribute is
//! a row. Objects are read and written through their JSON form, so any layer and field works.

use crate::common::{self, Cited, Dist};
use crate::Ctx;
use anyhow::{Context, Result};
use map::defs;
use map::gx::{self, P};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// derived keys: a numeric field cut into bins
    #[serde(default)]
    key: BTreeMap<String, Bin>,
    attr: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bin {
    field: String,
    /// bin edges, ascending
    edges: Vec<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// the map layer, a dotted path through nested lists ("buildings", "interiors.levels.rooms")
    layer: String,
    /// the attribute; "attrs.<name>" for a form key
    field: String,
    /// values that mean "not known" (null and an absent key always do)
    #[serde(default)]
    missing: Vec<toml::Value>,
    /// only objects whose fields hold one of these values (`!value`: any value but that)
    #[serde(default)]
    when: BTreeMap<String, Vec<String>>,
    /// conditioning keys, finest first: the first set with enough samples is used
    #[serde(default = "no_keys")]
    keys: Vec<Vec<String>>,
    /// the nearest observed value within this radius (m) is taken before the place's mix, when set
    /// (neighbours built together share it: a terrace, a block)
    /// a number, or "@neighbour": the median distance from each object to its nearest neighbour
    #[serde(default)]
    near: Option<toml::Value>,
    /// only the nearby values: never the place-wide ones
    #[serde(default)]
    near_only: bool,
    /// draw (a value in the observed proportions) or per (the observed ratio to a measure)
    #[serde(default = "draw")]
    how: String,
    /// for `per`: the measure the attribute is proportional to (@area, @floor_area, @length)
    #[serde(default)]
    measure: String,
    min_samples: usize,
    /// a published distribution for the place (a source's `prior:<name>:<lo>:<hi>:<value>` rates,
    /// sources/src/dist_table.rs), drawn by the object's year where the place observes too few,
    /// before the cited default
    #[serde(default)]
    prior: Option<String>,
    #[serde(default)]
    default: Vec<Cited>,
    /// what the row is for (the synthesis rows it serves)
    #[allow(dead_code)]
    why: String,
}

fn no_keys() -> Vec<Vec<String>> {
    vec![vec![]]
}
fn draw() -> String {
    "draw".into()
}

/// the objects of a layer: (path of indices, object), depth first
fn objects<'a>(v: &'a mut Value, path: &[&str], out: &mut Vec<&'a mut Value>) {
    let Some((head, rest)) = path.split_first() else {
        out.push(v);
        return;
    };
    if let Some(Value::Array(a)) = v.get_mut(*head) {
        for o in a {
            objects(o, rest, out);
        }
    }
}

fn get<'a>(o: &'a Value, field: &str) -> Option<&'a Value> {
    field.split('.').try_fold(o, |v, k| v.get(k)).filter(|v| !v.is_null())
}

fn set(o: &mut Value, field: &str, val: Value) {
    let mut cur = o;
    let parts: Vec<&str> = field.split('.').collect();
    for k in &parts[..parts.len() - 1] {
        if !cur.get(*k).is_some_and(Value::is_object) {
            cur[*k] = Value::Object(Default::default());
        }
        cur = &mut cur[*k];
    }
    cur[parts[parts.len() - 1]] = val;
}

/// the text a value is compared and counted by
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn where_of(o: &Value) -> Option<P> {
    if let Some(p) = o.get("p").and_then(|p| serde_json::from_value::<[f64; 2]>(p.clone()).ok()) {
        return Some(common::p(p));
    }
    if let Some(r) = o.get("rings").and_then(|r| serde_json::from_value::<Vec<Vec<[f64; 2]>>>(r.clone()).ok()).and_then(|r| r.into_iter().next()) {
        return Some(common::centroid(&common::line(&r)));
    }
    let l: Vec<[f64; 2]> = o.get("line").and_then(|l| serde_json::from_value(l.clone()).ok())?;
    l.get(l.len() / 2).map(|q| common::p(*q))
}

fn measure(o: &Value, what: &str) -> Option<f64> {
    let ring = || o.get("rings").and_then(|r| serde_json::from_value::<Vec<Vec<[f64; 2]>>>(r.clone()).ok()).and_then(|r| r.into_iter().next()).map(|r| common::ring_area(&common::line(&r)));
    match what {
        "@area" => ring(),
        "@floor_area" => Some(ring()? * o.get("levels").and_then(Value::as_f64).filter(|l| *l > 0.0)?),
        "@length" => o.get("line").and_then(|l| serde_json::from_value::<Vec<[f64; 2]>>(l.clone()).ok()).map(|l| gx::length(&common::line(&l))),
        _ => None,
    }
}

/// one object as the row sees it
struct Obj {
    at: Option<P>,
    keys: BTreeMap<String, String>,
    value: Option<Value>,
    measure: Option<f64>,
}

fn key_of(o: &Value, k: &str, bins: &BTreeMap<String, Bin>) -> String {
    match bins.get(k) {
        Some(b) => match get(o, &b.field).and_then(Value::as_f64) {
            Some(x) => b.edges.iter().filter(|e| x >= **e).count().to_string(),
            None => String::new(),
        },
        None => get(o, k).map(text).unwrap_or_default(),
    }
}

/// whether an earlier fill set the attribute (then it is not an observation)
fn is_filled(o: &Value, field: &str) -> bool {
    let listed = |v: Option<&Value>| v.and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(field)));
    listed(o.get("filled"))
        || o.get("attr_src").and_then(|s| s.get(field)).and_then(Value::as_str).is_some_and(|s| s.starts_with("fill"))
        || o.get("attrs").and_then(|a| a.get("filled")).and_then(Value::as_str).is_some_and(|s| s.split(',').any(|x| x == field))
}

/// mark an attribute filled on its object: its `filled` list, else its `attr_src`, else its
/// `attrs` (key "filled"); objects the fill made whole need no mark
fn mark(o: &mut Value, field: &str) -> bool {
    if o.get("filled_by").and_then(Value::as_str).is_some_and(|s| !s.is_empty()) {
        return true;
    }
    if let Some(Value::Array(f)) = o.get_mut("filled") {
        f.push(Value::String(field.into()));
        return true;
    }
    if o.get("filled").is_none() && o.as_object().is_some_and(|m| m.contains_key("inferred") && m.get("inferred").is_some_and(Value::is_array)) {
        o["filled"] = Value::Array(vec![Value::String(field.into())]);
        return true;
    }
    if let Some(Value::Object(s)) = o.get_mut("attr_src") {
        s.insert(field.into(), Value::String("fill/attribute".into()));
        return true;
    }
    if let Some(Value::Object(a)) = o.get_mut("attrs") {
        let prev = a.get("filled").and_then(Value::as_str).unwrap_or("").to_string();
        a.insert("filled".into(), Value::String(if prev.is_empty() { field.into() } else { format!("{prev},{field}") }));
        return true;
    }
    false
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: Def = defs::load("fill/attribute")?;
    let mut v = serde_json::to_value(&*c.map)?;
    for row in &d.attr {
        fill_row(c, &d, row, &mut v)?;
    }
    *c.map = serde_json::from_value(v).context("the map after fill/attribute")?;
    Ok(())
}

/// the place's published distribution `name` by year span: ([first, last], value shares)
fn priors(rates: &BTreeMap<String, (f64, String)>, name: &str) -> Vec<([i32; 2], Dist)> {
    let mut out: Vec<([i32; 2], Dist)> = vec![];
    for (k, (share, _)) in rates {
        let Some(rest) = k.strip_prefix(&format!("prior:{name}:")) else { continue };
        let mut it = rest.splitn(3, ':');
        let (Some(lo), Some(hi), Some(v)) = (it.next().and_then(|x| x.parse().ok()), it.next().and_then(|x| x.parse().ok()), it.next()) else { continue };
        let i = match out.iter().position(|(r, _)| *r == [lo, hi]) {
            Some(i) => i,
            None => {
                out.push(([lo, hi], Dist::default()));
                out.len() - 1
            }
        };
        out[i].1.counts.insert(v.to_string(), *share);
    }
    out
}

fn fill_row(c: &mut Ctx, d: &Def, row: &Row, v: &mut Value) -> Result<()> {
    let missing: Vec<Value> = row.missing.iter().map(|m| serde_json::to_value(m)).collect::<Result<_, _>>()?;
    let path: Vec<&str> = row.layer.split('.').collect();
    let mut objs = vec![];
    objects(v, &path, &mut objs);
    let all_keys: Vec<String> = row.keys.iter().flatten().cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    let seen: Vec<Obj> = objs
        .iter()
        .map(|o| Obj {
            at: where_of(o),
            keys: all_keys.iter().map(|k| (k.clone(), key_of(o, k, &d.key))).collect(),
            value: get(o, &row.field).filter(|x| !missing.contains(x) && !is_filled(o, &row.field)).cloned(),
            measure: (!row.measure.is_empty()).then(|| measure(o, &row.measure)).flatten(),
        })
        .collect();
    // `!value` keeps every object whose field is not that value
    let applies = |o: &Value| {
        row.when.iter().all(|(k, vals)| {
            let v = get(o, k).map(text).unwrap_or_default();
            vals.iter().any(|x| *x == v) || vals.iter().any(|x| x.strip_prefix('!').is_some_and(|n| n != v))
        })
    };
    // the observed values, by key set and bucket
    let mut place: Vec<BTreeMap<Vec<String>, Dist>> = vec![BTreeMap::new(); row.keys.len()];
    let mut ratios: Vec<BTreeMap<Vec<String>, Vec<f64>>> = vec![BTreeMap::new(); row.keys.len()];
    let mut values: BTreeMap<String, Value> = BTreeMap::new();
    for (o, s) in objs.iter().zip(&seen) {
        let Some(val) = &s.value else { continue };
        if !applies(o) {
            continue;
        }
        values.insert(text(val), val.clone());
        for (i, ks) in row.keys.iter().enumerate() {
            let b: Vec<String> = ks.iter().map(|k| s.keys[k].clone()).collect();
            place[i].entry(b.clone()).or_default().add(&text(val));
            if let (Some(m), Some(x)) = (s.measure, val.as_f64()) {
                if x > 0.0 {
                    ratios[i].entry(b).or_default().push(m / x);
                }
            }
        }
    }
    let observed: usize = place.last().map(|m| m.values().map(Dist::n).sum()).unwrap_or(0);
    let default = common::cited(c, &row.default).cloned();
    // a default that is a table of values and their shares is drawn in those shares
    let mut default_mix = default.as_ref().and_then(|d| d.value.as_table()).map(|t| {
        let mut d = Dist::default();
        d.counts = t.iter().map(|(k, v)| (k.clone(), common::num(v).unwrap_or(0.0))).collect();
        d
    });
    let label = format!("{}.{}", row.layer, row.field);
    let mut priors = row.prior.as_deref().map(|n| priors(&c.map.meta.rates, n)).unwrap_or_default();
    let prior_by: Option<String> = row.prior.as_deref().and_then(|n| c.map.meta.rates.iter().find(|(k, _)| k.starts_with(&format!("prior:{n}:"))).map(|(_, v)| v.1.clone()));
    let (mut near_n, mut place_n, mut prior_n, mut default_n, mut unmarked) = (0, 0, 0, 0, 0);
    let near = match &row.near {
        Some(toml::Value::String(s)) if s == "@neighbour" => {
            let pts: Vec<P> = seen.iter().filter_map(|s| s.at).collect();
            let nn: Vec<f64> = pts.iter().enumerate().filter_map(|(i, a)| pts.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, b)| gx::dist(*a, *b)).min_by(f64::total_cmp)).collect();
            let r = common::median(nn);
            if let Some(r) = r {
                c.ledger.param(&format!("fill/attribute {}.{}/neighbour_reach", row.layer, row.field), serde_json::json!(r), true, pts.len());
            }
            r
        }
        Some(v) => common::num(v),
        None => None,
    };
    for (idx, o) in objs.iter_mut().enumerate() {
        if seen[idx].value.is_some() || !applies(o) {
            continue;
        }
        let s = &seen[idx];
        let mut val: Option<Value> = None;
        // the nearest observed value with the finest keys any neighbour within reach shares
        if let (Some(r), Some(at)) = (near, s.at) {
            for ks in &row.keys {
                let best = seen
                    .iter()
                    .filter(|t| t.value.is_some() && ks.iter().all(|k| t.keys[k] == s.keys[k]))
                    .filter_map(|t| t.at.map(|q| (gx::dist(q, at), t)))
                    .filter(|(dd, _)| *dd <= r)
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, t)) = best {
                    val = t.value.clone();
                    near_n += 1;
                    break;
                }
            }
        }
        if val.is_none() && !row.near_only {
            for (i, ks) in row.keys.iter().enumerate() {
                let b: Vec<String> = ks.iter().map(|k| s.keys[k].clone()).collect();
                if row.how == "per" {
                    let Some(m) = s.measure else { break };
                    if let Some(r) = ratios[i].get(&b).filter(|r| r.len() >= row.min_samples).and_then(|r| common::median(r.clone())) {
                        val = Some(serde_json::json!((m / r).round().max(1.0) as i64));
                        place_n += 1;
                        break;
                    }
                } else if let Some(dist) = place[i].get_mut(&b).filter(|x| x.n() >= row.min_samples) {
                    val = dist.draw().and_then(|t| values.get(&t).cloned());
                    place_n += 1;
                    break;
                }
            }
        }
        if val.is_none() {
            let year = get(o, "year").and_then(Value::as_f64);
            if let Some((_, dist)) = year.and_then(|y| priors.iter_mut().find(|(r, _)| (r[0] as f64) <= y && y <= r[1] as f64)) {
                val = dist.draw().map(Value::String);
                prior_n += 1;
            }
        }
        if val.is_none() {
            if let Some(mix) = &mut default_mix {
                val = mix.draw().map(Value::String);
                default_n += 1;
            } else if let Some(dv) = &default {
                val = Some(serde_json::to_value(&dv.value)?);
                default_n += 1;
            }
        }
        let Some(val) = val else { continue };
        set(o, &row.field, val);
        if !mark(o, &row.field) {
            unmarked += 1;
        }
    }
    c.ledger.infer(&format!("fill/attribute {label}: from nearby observed values"), near_n);
    c.ledger.infer(&format!("fill/attribute {label}: from the place's observed values ({observed} observed)"), place_n);
    if let Some(by) = &prior_by {
        c.ledger.infer(&format!("fill/attribute {label}: the place's published distribution ({by})"), prior_n);
    }
    if let Some(dv) = &default {
        c.ledger.infer(&format!("fill/attribute {label}: cited default ({})", dv.source), default_n);
    }
    c.ledger.infer(&format!("fill/attribute {label}: set on an object with no list to mark it in"), unmarked);
    if observed < row.min_samples && default.is_none() {
        c.ledger.gap(&format!("fill/attribute {label}"), format!("{observed} observed values (fewer than {}) and no default whose source covers the place", row.min_samples));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::ledger::Ledger;
    use map::schema::{Building, Map};

    fn house(x: f64, wall: &str, year: Option<i32>) -> Building {
        let r = vec![[x, 0.0], [x + 8.0, 0.0], [x + 8.0, 8.0], [x, 8.0], [x, 0.0]];
        Building { rings: vec![r], class: "house".into(), levels: 2.0, wall_material: wall.into(), year, ..Default::default() }
    }

    #[test]
    fn attribute_fills_from_the_places_observed_mix_and_marks_it() {
        map::defs::init(&map::defs::test_root());
        let mut m = Map::default();
        for i in 0..30 {
            m.buildings.push(house(i as f64 * 10.0, if i % 3 == 0 { "stone" } else { "brick" }, Some(1900)));
        }
        for i in 0..30 {
            m.buildings.push(house(400.0 + i as f64 * 10.0, "unknown", None));
        }
        let mut l = Ledger::default();
        let mut c = Ctx { map: &mut m, ledger: &mut l, country: None };
        run(&mut c).unwrap();
        let filled: Vec<&Building> = m.buildings.iter().filter(|b| b.filled.contains(&"wall_material".to_string())).collect();
        assert_eq!(filled.len(), 30);
        let stone = filled.iter().filter(|b| b.wall_material == "stone").count();
        assert_eq!(stone, 10, "a third stone, as observed");
        assert!(m.buildings[..30].iter().all(|b| b.filled.is_empty()), "observed values untouched");
    }
}
