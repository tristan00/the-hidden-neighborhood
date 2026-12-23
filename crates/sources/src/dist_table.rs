use crate::json_records::{resolve, Lookup};
use anyhow::{Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::Manifest;
use sources_core::{net, Got};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    lookups: Vec<Lookup>,
    #[serde(default)]
    via: Vec<Via>,
    url: String,
    name: String,
    fixed: BTreeMap<String, String>,
    bin_column: String,
    bins: BTreeMap<String, [i32; 2]>,
    weight_column: String,
    options: BTreeMap<String, String>,
    #[serde(default)]
    values: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Via {
    name: String,
    url: String,
    key: String,
    equals: String,
    #[serde(default)]
    strip_after: Option<String>,
}

fn subst(t: &str, found: &[(String, String)]) -> String {
    found.iter().fold(t.to_string(), |u, (k, v)| u.replace(&format!("{{{k}}}"), v))
}

fn via_value(text: &str, key: &str, want: &str, strip_after: Option<&str>) -> Result<String> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty());
    let head: Vec<&str> = lines.next().context("an empty table")?.split('\t').collect();
    let k = head.iter().position(|h| *h == key).with_context(|| format!("no column {key}"))?;
    let row: Vec<&str> = lines.map(|l| l.split('\t').collect::<Vec<_>>()).find(|r| r.get(k) == Some(&want)).with_context(|| format!("no row with {key} {want}"))?;
    let mut out = head
        .iter()
        .enumerate()
        .filter_map(|(i, h)| Some((h.strip_prefix("Option=")?, row.get(i)?.parse::<f64>().ok()?)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(h, _)| h.to_string())
        .context("no option columns")?;
    if let Some(sep) = strip_after {
        if let Some((h, _)) = out.split_once(sep) {
            out = h.trim().to_string();
        }
    }
    Ok(out)
}

fn pool(text: &str, p: &Params, found: &[(String, String)]) -> Result<BTreeMap<String, BTreeMap<String, f64>>> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty());
    let head: Vec<&str> = lines.next().context("an empty table")?.split('\t').collect();
    let col = |n: &str| head.iter().position(|h| *h == n).with_context(|| format!("no column {n}"));
    let fixed: Vec<(usize, String)> = p.fixed.iter().map(|(c, v)| Ok((col(c)?, subst(v, found)))).collect::<Result<_>>()?;
    let (bin, weight) = (col(&p.bin_column)?, col(&p.weight_column)?);
    let options: Vec<(usize, &String)> = p.options.iter().map(|(c, v)| Ok((col(c)?, v))).collect::<Result<_>>()?;
    let mut out: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    for l in lines {
        let r: Vec<&str> = l.split('\t').collect();
        if !fixed.iter().all(|(i, v)| r.get(*i).is_some_and(|x| x == v)) {
            continue;
        }
        let w: f64 = r.get(weight).and_then(|x| x.parse().ok()).unwrap_or(0.0);
        let b = r.get(bin).copied().unwrap_or("").to_string();
        for (i, v) in &options {
            let share: f64 = r.get(*i).and_then(|x| x.parse().ok()).unwrap_or(0.0);
            let value = match v.strip_prefix('@') {
                Some(c) => p.values.get(r.get(col(c)?).copied().unwrap_or("")).cloned().unwrap_or_default(),
                None => (*v).clone(),
            };
            if share > 0.0 && !value.is_empty() {
                *out.entry(b.clone()).or_default().entry(value).or_default() += share * w;
            }
        }
    }
    Ok(out)
}

pub fn fetch(m: &Manifest, proj: &Proj, _half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (lat, lon) = proj.inv(geo::Coord { x: 0.0, y: 0.0 });
    let dir = net::cache_root().join(&m.id);
    let mut found = match resolve(&p.lookups, lat, lon, &dir)? {
        Ok(f) => f,
        Err(why) => return Ok(Got::Nothing(why)),
    };
    for v in &p.via {
        let (t, _) = net::cached_bytes(&dir.join(format!("{}.tsv", net::hash8(&v.url))), || net::get_opt_named(&v.url)?.with_context(|| format!("404 from {}", v.url)))?;
        let want = subst(&v.equals, &found);
        let x = via_value(&String::from_utf8_lossy(&t), &v.key, &want, v.strip_after.as_deref()).with_context(|| format!("{}: {}", m.id, v.url))?;
        found.push((v.name.clone(), x));
    }
    let (b, hit) = net::cached_bytes(&dir.join(format!("{}.tsv", net::hash8(&p.url))), || net::get_opt_named(&p.url)?.with_context(|| format!("404 from {}", p.url)))?;
    let pooled = pool(&String::from_utf8_lossy(&b), &p, &found).with_context(|| format!("{}: the table at {}", m.id, p.url))?;
    let mut attrs = BTreeMap::new();
    for (bin, shares) in &pooled {
        let Some([lo, hi]) = p.bins.get(bin) else { continue };
        let total: f64 = shares.values().sum();
        for (v, s) in shares.iter().filter(|_| total > 0.0) {
            let k = format!("prior:{}:{lo}:{hi}:{v}", p.name);
            attrs.insert(format!("{k}:inferred"), Value::from(m.id.clone()));
            attrs.insert(k, Value::from(s / total));
        }
    }
    if attrs.is_empty() {
        return Ok(Got::Nothing(format!("no rows for {found:?}")));
    }
    let claim = Claim { source: m.id.clone(), unit: m.id.clone(), fid: found.iter().map(|f| f.1.clone()).collect::<Vec<_>>().join("/"), kind: "site_rate".into(), geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }), attrs, priority: m.priority, attrs_only: false };
    Ok(Got::Claims(vec![claim], hit, format!("{} for {}", p.name, found.iter().map(|(k, v)| format!("{k} {v}")).collect::<Vec<_>>().join(", "))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn via_value_picks_top_option_and_strips_suffix() {
        let tsv = "Dependency=County\tOption=2A - Hot\tOption=3A - Warm\nFL, Pasco County\t1.0\t0.0\n";
        assert_eq!(via_value(tsv, "Dependency=County", "FL, Pasco County", Some(" -")).unwrap(), "2A");
        assert_eq!(via_value(tsv, "Dependency=County", "FL, Pasco County", None).unwrap(), "2A - Hot");
    }
}
