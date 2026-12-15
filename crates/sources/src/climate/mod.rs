pub mod koppen;

use anyhow::{Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::{json, Value};
use sources_core::manifest::Manifest;
use sources_core::{net, Got};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    url: String,
    pointer: String,
    months: Vec<String>,
    annual: String,
    fill_value: f64,
    annual_values: BTreeMap<String, String>,
    monthly_values: BTreeMap<String, String>,
    frost_days: String,
    koppen_temperature: String,
    koppen_precipitation: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClimateDef {
    frost_month_days: f64,
    koppen: koppen::Koppen,
}

fn attrs(p: &Params, d: &ClimateDef, params: &Value) -> (BTreeMap<String, Value>, Vec<String>) {
    let mut missing = vec![];
    let val = |par: &str, key: &str| params[par][key].as_f64().filter(|x| x.is_finite() && *x != p.fill_value);
    let monthly = |par: &str| -> Option<Vec<f64>> { p.months.iter().map(|m| val(par, m)).collect() };
    let mut a = BTreeMap::new();
    for (attr, par) in &p.annual_values {
        match val(par, &p.annual) {
            Some(x) => {
                a.insert(attr.clone(), json!(x));
            }
            None => missing.push(attr.clone()),
        }
    }
    for (attr, par) in &p.monthly_values {
        match monthly(par) {
            Some(v) => {
                a.insert(attr.clone(), json!(v));
            }
            None => missing.push(attr.clone()),
        }
    }
    match monthly(&p.frost_days) {
        Some(v) => {
            a.insert("frost_months".into(), json!(v.iter().filter(|&&x| x >= d.frost_month_days).count()));
        }
        None => missing.push("frost_months".into()),
    }
    let tp = (monthly(&p.koppen_temperature), monthly(&p.koppen_precipitation));
    match tp {
        (Some(t), Some(pr)) => {
            let c = d.koppen.class(&t, &pr);
            if c.is_empty() {
                missing.push("koppen (on a class limit)".into());
            } else {
                a.insert("koppen".into(), json!(c));
            }
        }
        _ => missing.push("koppen".into()),
    }
    (a, missing)
}

pub fn fetch(m: &Manifest, proj: &Proj, _half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let d: ClimateDef = map::defs::load("climate")?;
    let (lat, lon) = proj.inv(geo::Coord { x: 0.0, y: 0.0 });
    let pars: BTreeSet<&String> = p.annual_values.values().chain(p.monthly_values.values()).chain([&p.frost_days, &p.koppen_temperature, &p.koppen_precipitation]).collect();
    let pars: Vec<&str> = pars.into_iter().map(|s| s.as_str()).collect();
    let url = p.url.replace("{parameters}", &pars.join(",")).replace("{lat}", &format!("{lat:.3}")).replace("{lon}", &format!("{lon:.3}"));
    let (v, hit) = net::cached_json(&net::cache_root().join(&m.id).join(format!("{}.json", net::hash8(&url))), || net::get_json_named(&url))?;
    let params = v.pointer(&p.pointer).with_context(|| format!("{}: no {} in the answer: {}", m.id, p.pointer, net::excerpt(v.to_string().as_bytes())))?;
    let (a, missing) = attrs(&p, &d, params);
    if a.is_empty() {
        return Ok(Got::Nothing(format!("no climate values here (missing: {})", missing.join(", "))));
    }
    let note = if missing.is_empty() { String::new() } else { format!("missing here: {}", missing.join(", ")) };
    let claim = Claim { source: m.id.clone(), unit: m.id.clone(), fid: "climate".into(), kind: "climate".into(), geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }), attrs: a, priority: m.priority, attrs_only: false };
    Ok(Got::Claims(vec![claim], hit, note))
}
