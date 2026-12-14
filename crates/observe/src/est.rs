//! Measured values. Any value in a definition may be written as a measurement:
//!
//! ```toml
//! width = { measure = "median", kind = "road", attr = "width", where = { class = "residential" },
//!           valid = [2.0, 30.0], min_samples = 5, default = 9.0 }
//! ```
//!
//! measure: `median` (or `quantile` with `q`; `divide_by` takes attr / another attr; attr `@area`
//! and `@length` are the claim's own size), `share` (of claims having `attr` whose value matches
//! `yes`), `mode` (most common value), `spacing` (median distance to the nearest other claim).
//! It is resolved from evidence claims around the place; the ledger records every value as measured
//! (with its sample count) or as the default. A table with `per` expands one template per key:
//!
//! ```toml
//! [width]
//! per = "class"
//! keys = { residential = 9.0, primary = 14.0 }   # key = default
//! template = { measure = "median", kind = "road", attr = "width", min_samples = 5 }
//! ```

use map::claims::{matches, ByKind, Claim, Geom};
use map::ledger::Ledger;
use anyhow::{bail, Context, Result};
use std::collections::BTreeMap;
use toml::Value;

/// the first of the `|`-separated attributes the claim has
pub fn first_attr<'a>(c: &'a Claim, attr: &str) -> Option<&'a serde_json::Value> {
    attr.split('|').find_map(|a| c.attrs.get(a).filter(|v| !v.is_null()))
}

fn txt(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

fn where_ok(c: &Claim, w: Option<&Value>) -> bool {
    let Some(Value::Table(t)) = w else { return true };
    t.iter().all(|(k, p)| matches(c.s(k), p.as_str().unwrap_or("")))
}

fn resolve_one(t: &toml::Table, path: &str, ev: &ByKind, ledger: &mut Ledger) -> Result<Value> {
    let get = |k: &str| t.get(k).with_context(|| format!("measured value {path} needs `{k}`"));
    let how = get("measure")?.as_str().context("measure")?;
    let kind = get("kind")?.as_str().context("kind")?;
    let default = get("default")?.clone();
    let min = get("min_samples")?.as_integer().context("min_samples")? as usize;
    let claims: Vec<&Claim> = ev.get(kind).iter().filter(|c| where_ok(c, t.get("where"))).collect();
    let attr = || -> Result<&str> { get("attr")?.as_str().context("attr") };
    let (val, n): (Option<Value>, usize) = match how {
        "median" | "quantile" => {
            let q = if how == "median" { 0.5 } else { get("q")?.as_float().context("q")? };
            let valid: Option<(f64, f64)> = t.get("valid").and_then(|v| v.as_array()).map(|a| (a[0].as_float().unwrap_or(f64::MIN), a[1].as_float().unwrap_or(f64::MAX)));
            let a = attr()?;
            let div = t.get("divide_by").and_then(|v| v.as_str());
            let mut xs: Vec<f64> = claims
                .iter()
                .filter_map(|c| {
                    let x = match a {
                        "@area" => c.area().map(geo::Area::unsigned_area)?,
                        "@length" => c.line().map(|l| map::gx::length(l))?,
                        _ => first_attr(c, a).and_then(map::claims::parse_num)?,
                    };
                    match div {
                        None => Some(x),
                        Some(d) => first_attr(c, d).and_then(map::claims::parse_num).filter(|y| *y > 0.0).map(|y| x / y),
                    }
                })
                .filter(|x| valid.is_none_or(|(lo, hi)| *x >= lo && *x <= hi))
                .collect();
            xs.sort_by(|a, b| a.total_cmp(b));
            let n = xs.len();
            (if n >= min && n > 0 { Some(Value::Float(xs[((n - 1) as f64 * q).round() as usize])) } else { None }, n)
        }
        "share" => {
            let a = attr()?;
            let yes = get("yes")?.as_str().context("yes")?;
            let vals: Vec<String> = claims.iter().filter_map(|c| first_attr(c, a)).map(txt).collect();
            let n = vals.len();
            let k = vals.iter().filter(|v| matches(Some(v), yes)).count();
            (if n >= min && n > 0 { Some(Value::Float(k as f64 / n as f64)) } else { None }, n)
        }
        "mode" => {
            let a = attr()?;
            let mut cnt: BTreeMap<String, usize> = BTreeMap::new();
            for c in &claims {
                if let Some(v) = first_attr(c, a) {
                    *cnt.entry(txt(v).to_lowercase()).or_default() += 1;
                }
            }
            let n: usize = cnt.values().sum();
            let best = cnt.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(k, _)| k.clone());
            (if n >= min { best.map(Value::String) } else { None }, n)
        }
        "spacing" => {
            let pts: Vec<geo::Coord> = claims.iter().filter_map(|c| if let Geom::Point(p) = c.geom { Some(p) } else { None }).collect();
            let mut ds: Vec<f64> = pts
                .iter()
                .enumerate()
                .filter_map(|(i, p)| pts.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, q)| ((p.x - q.x).powi(2) + (p.y - q.y).powi(2)).sqrt()).min_by(|a, b| a.total_cmp(b)))
                .collect();
            ds.sort_by(|a, b| a.total_cmp(b));
            let n = ds.len();
            (if n >= min && n > 0 { Some(Value::Float(ds[n / 2])) } else { None }, n)
        }
        _ => bail!("{path}: unknown measure {how}"),
    };
    let measured = val.is_some();
    let v = val.unwrap_or(default);
    let j: serde_json::Value = serde_json::to_value(&v)?;
    ledger.param(path, j, measured, n);
    Ok(v)
}

fn expand(t: &toml::Table, path: &str) -> Result<Value> {
    let per = t.get("per").and_then(|v| v.as_str()).with_context(|| format!("{path}: per"))?;
    let keys = t.get("keys").and_then(|v| v.as_table()).with_context(|| format!("{path}: keys"))?;
    let tpl = t.get("template").and_then(|v| v.as_table()).with_context(|| format!("{path}: template"))?;
    let mut out = toml::Table::new();
    for (k, d) in keys {
        let mut m = tpl.clone();
        let mut w = m.get("where").and_then(|v| v.as_table()).cloned().unwrap_or_default();
        w.insert(per.into(), Value::String(k.clone()));
        m.insert("where".into(), Value::Table(w));
        m.insert("default".into(), d.clone());
        out.insert(k.clone(), Value::Table(m));
    }
    Ok(Value::Table(out))
}

/// Resolve every measured value inside `v`, in place.
pub fn resolve(v: &mut Value, path: &str, ev: &ByKind, ledger: &mut Ledger) -> Result<()> {
    if let Value::Table(t) = v {
        if t.contains_key("per") && t.contains_key("template") {
            *v = expand(t, path)?;
            return resolve(v, path, ev, ledger);
        }
        if t.contains_key("measure") {
            *v = resolve_one(t, path, ev, ledger)?;
            return Ok(());
        }
        for (k, x) in t.iter_mut() {
            resolve(x, &format!("{path}.{k}"), ev, ledger)?;
        }
    } else if let Value::Array(a) = v {
        for (i, x) in a.iter_mut().enumerate() {
            resolve(x, &format!("{path}[{i}]"), ev, ledger)?;
        }
    }
    Ok(())
}
