use crate::common::{self, Dist};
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
    #[serde(default)]
    key: BTreeMap<String, Bin>,
    attr: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bin {
    field: String,
    edges: Vec<f64>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct DefaultRule {
    pub value: toml::Value,
    pub source: String,
    #[serde(default)]
    pub default: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    layer: String,
    field: String,
    #[serde(default)]
    missing: Vec<toml::Value>,
    #[serde(default)]
    when: BTreeMap<String, Vec<String>>,
    #[serde(default = "no_keys")]
    keys: Vec<Vec<String>>,
    #[serde(default)]
    near: Option<toml::Value>,
    #[serde(default = "one_f64")]
    near_scale: f64,
    #[serde(default)]
    near_only: bool,
    #[serde(default = "draw")]
    how: String,
    #[serde(default)]
    measure: String,
    min_samples: usize,
    #[serde(default)]
    prior: Option<String>,
    #[serde(default)]
    default: Vec<DefaultRule>,
    #[serde(rename = "why")]
    _why: serde::de::IgnoredAny,
}

fn one_f64() -> f64 {
    1.0
}
fn no_keys() -> Vec<Vec<String>> {
    vec![vec![]]
}
fn draw() -> String {
    "draw".into()
}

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

struct Obj {
    at: Option<P>,
    keys: BTreeMap<String, String>,
    value: Option<Value>,
    measure: Option<f64>,
}

fn seg_crosses_street(a: P, b: P, street_segs: &[(P, P, [f64; 4])]) -> bool {
    let min_x = a.x.min(b.x);
    let max_x = a.x.max(b.x);
    let min_y = a.y.min(b.y);
    let max_y = a.y.max(b.y);
    let ab = gx::sub(b, a);
    for &(c, d, bb) in street_segs {
        if bb[2] < min_x || bb[0] > max_x || bb[3] < min_y || bb[1] > max_y {
            continue;
        }
        let cd = gx::sub(d, c);
        let denom = gx::cross(ab, cd);
        if denom.abs() <= 1e-12 {
            continue;
        }
        let ac = gx::sub(c, a);
        let t = gx::cross(ac, cd) / denom;
        let u = gx::cross(ac, ab) / denom;
        if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            return true;
        }
    }
    false
}

fn building_blocks(map: &map::schema::Map, pts: &[Option<P>]) -> Vec<usize> {
    let n = map.buildings.len();
    let mut parent: Vec<usize> = (0..n).collect();
    if n <= 1 {
        return parent;
    }
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let union = |p: &mut [usize], a: usize, b: usize| {
        let ra = find(p, a);
        let rb = find(p, b);
        if ra != rb {
            p[ra] = rb;
        }
    };
    for (i, b) in map.buildings.iter().enumerate() {
        if let Some(j) = b.attached_to.filter(|&j| j < n) {
            union(&mut parent, i, j);
        }
    }
    let mut by_street: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for lot in &map.lots {
        if let Some(st) = lot.street {
            for &bi in &lot.buildings {
                if bi < n {
                    by_street.entry(st).or_default().push(bi);
                }
            }
        }
    }
    let mut street_segs: Vec<(P, P, [f64; 4])> = Vec::new();
    for st in &map.streets {
        if st.context || st.line.len() < 2 {
            continue;
        }
        for w in st.line.windows(2) {
            let a = common::p(w[0]);
            let b = common::p(w[1]);
            street_segs.push((a, b, [a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y)]));
        }
    }
    for blds in by_street.values() {
        for idx_a in 0..blds.len() {
            let i = blds[idx_a];
            let Some(pi) = pts[i] else { continue };
            for &j in &blds[idx_a + 1..] {
                let Some(pj) = pts[j] else { continue };
                if gx::dist(pi, pj) <= 80.0 && !seg_crosses_street(pi, pj, &street_segs) {
                    union(&mut parent, i, j);
                }
            }
        }
    }
    let mut nn: Vec<f64> = pts
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            let a = (*a)?;
            pts.iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .filter_map(|(_, b)| b.map(|q| gx::dist(a, q)))
                .min_by(f64::total_cmp)
        })
        .collect();
    let step = map::median(&mut nn).map_or(25.0, |m| (m * 2.2).clamp(16.0, 38.0));
    for i in 0..n {
        let Some(pi) = pts[i] else { continue };
        for j in (i + 1)..n {
            let Some(pj) = pts[j] else { continue };
            if (pi.x - pj.x).abs() <= step && (pi.y - pj.y).abs() <= step && gx::dist(pi, pj) <= step && !seg_crosses_street(pi, pj, &street_segs) {
                union(&mut parent, i, j);
            }
        }
    }
    (0..n).map(|i| find(&mut parent, i)).collect()
}

fn key_of(o: &Value, idx: usize, k: &str, bins: &BTreeMap<String, Bin>, blocks: &[usize]) -> String {
    if k == "@block" {
        return blocks.get(idx).map_or_else(String::new, |b| b.to_string());
    }
    match bins.get(k) {
        Some(b) => match get(o, &b.field).and_then(Value::as_f64) {
            Some(x) => b.edges.iter().filter(|e| x >= **e).count().to_string(),
            None => String::new(),
        },
        None => get(o, k).map(text).unwrap_or_default(),
    }
}

fn is_filled(o: &Value, field: &str) -> bool {
    let listed = |v: Option<&Value>| v.and_then(Value::as_array).is_some_and(|a| a.iter().any(|x| x.as_str() == Some(field)));
    listed(o.get("filled"))
        || o.get("attr_src").and_then(|s| s.get(field)).and_then(Value::as_str).is_some_and(|s| s.starts_with("fill"))
        || o.get("attrs").and_then(|a| a.get("filled")).and_then(Value::as_str).is_some_and(|s| s.split(',').any(|x| x == field))
}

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
    for b in &mut c.map.buildings {
        if b.roof == "flat" && matches!(b.roof_material.as_str(), "tile" | "shingle" | "slate" | "thatch") {
            b.roof_material = "asphalt".into();
            b.inferred.push("roof_material".into());
        }
        for p in &mut b.parts {
            if p.wall_material.is_empty() || p.wall_material == "unknown" {
                p.wall_material = b.wall_material.clone();
                p.inferred.push("wall_material".into());
            }
            if p.wall_colour.is_empty() {
                p.wall_colour = b.wall_colour.clone();
            }
            if p.roof_material.is_empty() || p.roof_material == "unknown" {
                let is_flat = p.roof == "flat";
                let b_sloped = matches!(b.roof_material.as_str(), "tile" | "shingle" | "slate" | "thatch");
                p.roof_material = if is_flat && b_sloped { "asphalt".into() } else { b.roof_material.clone() };
                p.inferred.push("roof_material".into());
            } else if p.roof == "flat" && matches!(p.roof_material.as_str(), "tile" | "shingle" | "slate" | "thatch") {
                p.roof_material = "asphalt".into();
                p.inferred.push("roof_material".into());
            }
            if p.roof_colour.is_empty() {
                p.roof_colour = b.roof_colour.clone();
            }
        }
    }
    Ok(())
}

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
    let pts: Vec<Option<P>> = objs.iter().map(|o| where_of(o)).collect();
    let blocks = if row.layer == "buildings" && all_keys.iter().any(|k| k == "@block") {
        building_blocks(c.map, &pts)
    } else {
        Vec::new()
    };
    let seen: Vec<Obj> = objs
        .iter()
        .enumerate()
        .map(|(idx, o)| Obj {
            at: pts[idx],
            keys: all_keys.iter().map(|k| (k.clone(), key_of(o, idx, k, &d.key, &blocks))).collect(),
            value: get(o, &row.field).filter(|x| !missing.contains(x) && !is_filled(o, &row.field)).cloned(),
            measure: (!row.measure.is_empty()).then(|| measure(o, &row.measure)).flatten(),
        })
        .collect();
    let fabric_v = serde_json::to_value(&c.map.meta.fabric)?;
    let applies = |o: &Value| {
        row.when.iter().all(|(k, vals)| {
            let v = if let Some(sub) = k.strip_prefix("fabric.") {
                get(&fabric_v, sub).map(text).unwrap_or_default()
            } else {
                get(o, k).map(text).unwrap_or_default()
            };
            vals.iter().any(|x| *x == v) || vals.iter().any(|x| x.strip_prefix('!').is_some_and(|n| n != v))
        })
    };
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
    let default = row
        .default
        .iter()
        .find(|r| !r.default)
        .or_else(|| row.default.iter().find(|r| r.default))
        .cloned();
    let mut default_mix = default.as_ref().and_then(|d| d.value.as_table()).map(|t| {
        let mut d = Dist::default();
        d.counts = t.iter().map(|(k, v)| (k.clone(), common::num(v).unwrap_or(0.0))).collect();
        d
    });
    let default_list: Option<Vec<Value>> = default
        .as_ref()
        .and_then(|d| d.value.as_array())
        .filter(|a| !a.is_empty())
        .map(|a| a.iter().map(serde_json::to_value).collect::<Result<Vec<_>, _>>())
        .transpose()?;
    let label = format!("{}.{}", row.layer, row.field);
    let dwelling_m2 = c.map.meta.rates.get("dwelling_m2").map(|x| x.0).filter(|&v| v > 0.0);
    let mut dwelling_n = 0usize;
    let mut priors = row.prior.as_deref().map(|n| priors(&c.map.meta.rates, n)).unwrap_or_default();
    let prior_by: Option<String> = row.prior.as_deref().and_then(|n| c.map.meta.rates.iter().find(|(k, _)| k.starts_with(&format!("prior:{n}:"))).map(|(_, v)| v.1.clone()));
    let (mut near_n, mut place_n, mut prior_n, mut default_n, mut unmarked) = (0, 0, 0, 0, 0);
    let near = match &row.near {
        Some(toml::Value::String(s)) if s == "@neighbour" => {
            let pts: Vec<P> = seen.iter().filter_map(|s| s.at).collect();
            let mut nn: Vec<f64> = pts.iter().enumerate().filter_map(|(i, a)| pts.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, b)| gx::dist(*a, *b)).min_by(f64::total_cmp)).collect();
            let r = map::median(&mut nn).map(|v| v * row.near_scale.max(1.0));
            if let Some(r) = r {
                c.ledger.param(&format!("fill/attribute {}.{}/neighbour_reach", row.layer, row.field), serde_json::json!(r), true, pts.len());
            }
            r
        }
        Some(v) => common::num(v).map(|x| x * row.near_scale.max(1.0)),
        None => None,
    };
    for (idx, o) in objs.iter_mut().enumerate() {
        let already_set = get(o, &row.field).is_some_and(|x| !missing.contains(x));
        if already_set || !applies(o) {
            continue;
        }
        let s = &seen[idx];
        let mut val: Option<Value> = None;
        if let (Some(r), Some(at)) = (near, s.at) {
            for ks in &row.keys {
                let reach = if ks.iter().any(|k| k == "@block") { r.max(65.0) } else { r };
                let best = seen
                    .iter()
                    .filter(|t| t.value.is_some() && ks.iter().all(|k| t.keys[k] == s.keys[k]))
                    .filter_map(|t| t.at.map(|q| (gx::dist(q, at), t)))
                    .filter(|(dd, _)| *dd <= reach)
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
                    if let Some(r) = ratios[i].get(&b).filter(|r| r.len() >= row.min_samples).and_then(|r| {
                        let mut s = r.clone();
                        map::median(&mut s)
                    }) {
                        val = Some(serde_json::json!((m / r).round().max(1.0) as i64));
                        place_n += 1;
                        break;
                    } else if row.layer == "buildings" && row.field == "units" {
                        if let Some(dm2) = dwelling_m2 {
                            val = Some(serde_json::json!((m / dm2).round().max(1.0) as i64));
                            dwelling_n += 1;
                            break;
                        }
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
            } else if let Some(items) = &default_list {
                let mut h = (idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                if let Some(at) = s.at {
                    h ^= (at.x.to_bits().wrapping_mul(0xBF58_476D_1CE4_E5B9)) ^ (at.y.to_bits().wrapping_mul(0x94D0_49BB_1331_11EB));
                }
                for b in row.field.bytes() {
                    h = h.wrapping_mul(31).wrapping_add(b as u64);
                }
                h ^= h >> 30;
                h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                h ^= h >> 27;
                val = Some(items[(h as usize) % items.len()].clone());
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
    crate::signals::record_provenance(c.ledger, "attribute", &row.field, crate::signals::Tier::LocalNeighbour, near_n);
    crate::signals::record_provenance(
        c.ledger,
        "attribute",
        &row.field,
        crate::signals::Tier::SiteObservedDist,
        place_n + prior_n + dwelling_n,
    );
    let default_tier = if !row.when.is_empty() && row.when.keys().any(|k| k.starts_with("fabric.")) {
        crate::signals::Tier::FabricPrior
    } else {
        crate::signals::Tier::GlobalDefault
    };
    crate::signals::record_provenance(c.ledger, "attribute", &row.field, default_tier, default_n);
    if observed < row.min_samples && default.is_none() {
        c.ledger.gap(&format!("fill/attribute {label}"), format!("{observed} observed values (fewer than {}) and no cited default", row.min_samples));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::ledger::Ledger;
    use map::schema::{Building, Map};

    fn make_buildings() -> Vec<Building> {
        let mut out = vec![];
        for (i, (class, roof)) in [
            ("house", "gabled"),
            ("house", "hipped"),
            ("house", "gabled"),
            ("house", "gabled"),
            ("apartments", "flat"),
            ("commercial", "flat"),
            ("civic", "gabled"),
            ("industrial", "flat"),
            ("outbuilding", "gabled"),
        ]
        .into_iter()
        .enumerate()
        {
            let x = i as f64 * 15.0;
            out.push(Building {
                id: i + 1,
                class: class.into(),
                roof: roof.into(),
                wall_material: "unknown".into(),
                roof_material: "unknown".into(),
                rings: vec![vec![[x, 0.0], [x + 8.0, 0.0], [x + 8.0, 8.0], [x, 8.0], [x, 0.0]]],
                ..Default::default()
            });
        }
        out
    }

    #[test]
    fn explicit_global_default_and_stage1_fabric_rules_drive_fill_without_country_gates() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let raw_attr = std::fs::read_to_string(root.join("defs/fill/attribute.toml")).unwrap();
        for macro_name in ["@north_america", "@oceania", "@uk_ireland", "@west_north_europe", "@south_europe", "@east_asia"] {
            assert!(!raw_attr.contains(macro_name), "attribute.toml must not contain macro {macro_name}");
        }
        let d: Def = defs::load("fill/attribute").unwrap();
        for row in &d.attr {
            if !row.default.is_empty() {
                assert!(
                    row.default.iter().any(|c| c.default),
                    "{}.{} lacks an explicit default=true global neutral baseline",
                    row.layer,
                    row.field
                );
            }
        }

        let mut est_map = Map { buildings: make_buildings(), ..Default::default() };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut est_map, area: None, ledger: &mut ledger, country: Some("EST".into()) };
        run(&mut ctx).expect("EST neutral baseline run succeeds");
        for b in &est_map.buildings {
            assert_ne!(b.wall_material, "unknown", "class {} wall_material stayed unknown", b.class);
            assert_ne!(b.roof_material, "unknown", "class {} roof_material stayed unknown", b.class);
            assert_eq!(b.wall_colour.len(), 3, "class {} wall_colour empty", b.class);
            assert_eq!(b.roof_colour.len(), 3, "class {} roof_colour empty", b.class);
            assert!(b.year.is_some(), "class {} year missing", b.class);
        }

        let mut fabric_map = Map { buildings: make_buildings(), ..Default::default() };
        fabric_map.meta.fabric.wall_regime = Some("brick".into());
        fabric_map.meta.fabric.roof_regime = Some("metal".into());
        fabric_map.meta.fabric.era_regime = Some("pre_1940".into());
        let mut f_ledger = Ledger::default();
        let mut f_ctx = Ctx { map: &mut fabric_map, area: None, ledger: &mut f_ledger, country: Some("EST".into()) };
        run(&mut f_ctx).expect("fabric conditional run succeeds");
        assert!(fabric_map.buildings.iter().filter(|b| b.class == "house").any(|b| b.wall_material == "brick"));
        assert!(fabric_map.buildings.iter().filter(|b| b.roof != "flat").any(|b| b.roof_material == "metal"));
        assert!(fabric_map.buildings.iter().filter(|b| b.class == "house").any(|b| b.year.is_some_and(|y| y < 1940)));
    }

    #[test]
    fn block_typology_era_neighbor_propagation_fills_wall_material_and_colour() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mk_b = |id: usize, x: f64, y: f64, typ: &str, year: i32, mat: &str, col: Vec<u8>| Building {
            id,
            class: "house".into(),
            roof: "gabled".into(),
            typology: Some(typ.into()),
            year: Some(year),
            wall_material: mat.into(),
            wall_colour: col,
            roof_material: "tile".into(),
            rings: vec![vec![[x, y], [x + 8.0, y], [x + 8.0, y + 8.0], [x, y + 8.0], [x, y]]],
            ..Default::default()
        };
        let mut m = Map {
            streets: vec![map::schema::Street {
                id: 0,
                class: "residential".into(),
                line: vec![[-10.0, 15.0], [100.0, 15.0]],
                ..Default::default()
            }],
            buildings: vec![
                mk_b(0, 0.0, 0.0, "attached_house", 1925, "brick", vec![155, 95, 75]),
                mk_b(1, 12.0, 0.0, "attached_house", 1928, "unknown", vec![]),
                mk_b(2, 24.0, 0.0, "attached_house", 1922, "unknown", vec![]),
                mk_b(3, 36.0, 0.0, "attached_house", 1930, "unknown", vec![]),
                mk_b(4, 0.0, 25.0, "detached", 1995, "wood", vec![210, 200, 180]),
                mk_b(5, 14.0, 25.0, "detached", 1998, "unknown", vec![]),
            ],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: None };
        run(&mut ctx).unwrap();
        assert_eq!(m.buildings[1].wall_material, "brick");
        assert_eq!(m.buildings[2].wall_material, "brick");
        assert_eq!(m.buildings[3].wall_material, "brick");
        assert_eq!(m.buildings[1].wall_colour, vec![155, 95, 75]);
        assert_eq!(m.buildings[2].wall_colour, vec![155, 95, 75]);
        assert_eq!(m.buildings[3].wall_colour, vec![155, 95, 75]);
        assert!(m.buildings[3].filled.iter().any(|f| f == "wall_material"));
        assert!(m.buildings[3].filled.iter().any(|f| f == "wall_colour"));
        assert_eq!(m.buildings[5].wall_material, "wood");
        assert_eq!(m.buildings[5].wall_colour, vec![210, 200, 180]);
        let prov = ledger.output.get("fill_provenance").and_then(|v| v.pointer("/by_layer/attribute/metrics")).unwrap();
        assert!(prov["wall_material"]["local_neighbour"].as_u64().unwrap_or(0) >= 4);
        assert!(prov["wall_colour"]["local_neighbour"].as_u64().unwrap_or(0) >= 4);
    }

    #[test]
    fn sparse_observed_walls_use_site_observed_dist_at_min_samples_3() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mk_b = |id: usize, x: f64, y: f64, mat: &str, col: Vec<u8>| Building {
            id,
            class: "house".into(),
            roof: "gabled".into(),
            wall_material: mat.into(),
            wall_colour: col,
            roof_material: "tile".into(),
            rings: vec![vec![[x, y], [x + 8.0, y], [x + 8.0, y + 8.0], [x, y + 8.0], [x, y]]],
            ..Default::default()
        };
        let mut m = Map {
            buildings: vec![
                mk_b(0, 0.0, 0.0, "stone", vec![111, 112, 113]),
                mk_b(1, 0.0, 120.0, "stone", vec![111, 112, 113]),
                mk_b(2, 120.0, 0.0, "stone", vec![111, 112, 113]),
                mk_b(3, 200.0, 200.0, "unknown", vec![]),
            ],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: None };
        run(&mut ctx).unwrap();
        assert_eq!(m.buildings[3].wall_material, "stone");
        assert_eq!(m.buildings[3].wall_colour, vec![111, 112, 113]);
        assert!(m.buildings[3].filled.iter().any(|f| f == "wall_material"));
        assert!(m.buildings[3].filled.iter().any(|f| f == "wall_colour"));
    }
}
