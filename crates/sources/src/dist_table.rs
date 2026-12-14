//! A housing-characteristics distribution table (NREL ResStock's TSVs): rows of option shares
//! conditioned on dependency columns. The rows matching the place (fixed dependencies filled from
//! lookups at the point, as `json_records`: the state) are pooled by their sample weight within
//! each bin of the binning column (the vintage), the options mapped to the map's values; out comes
//! one `site_rate` claim whose rates `prior:<name>:<lo>:<hi>:<value>` are each value's share among
//! objects built in years lo-hi. fill/attribute draws from them where the place observes too few.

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
    /// values read from other tables of the same kind after the lookups: the option most of the
    /// row whose `key` column holds `equals` (filled from the lookups) falls in, as {name}
    /// (ResStock's State -> Census Division RECS)
    #[serde(default)]
    via: Vec<Via>,
    /// the table (TSV, `#` lines are comments)
    url: String,
    /// the prior's name in the rates
    name: String,
    /// dependency columns that must equal a lookup's value: column -> {name}
    fixed: BTreeMap<String, String>,
    /// the binning column and each of its values' years [first, last]
    bin_column: String,
    bins: BTreeMap<String, [i32; 2]>,
    /// the column weighting a row in the pool
    weight_column: String,
    /// option columns -> the map's value; "@<column>" takes the row's value of that column
    /// through `values`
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
}

/// a value template filled from the lookups as written (not URL-encoded: it is compared with a
/// table's cells)
fn subst(t: &str, found: &[(String, String)]) -> String {
    found.iter().fold(t.to_string(), |u, (k, v)| u.replace(&format!("{{{k}}}"), v))
}

/// the option column (its name after "Option=") holding the largest share in the row whose `key`
/// column equals `want`
fn via_value(text: &str, key: &str, want: &str) -> Result<String> {
    let mut lines = text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty());
    let head: Vec<&str> = lines.next().context("an empty table")?.split('\t').collect();
    let k = head.iter().position(|h| *h == key).with_context(|| format!("no column {key}"))?;
    let row: Vec<&str> = lines.map(|l| l.split('\t').collect::<Vec<_>>()).find(|r| r.get(k) == Some(&want)).with_context(|| format!("no row with {key} {want}"))?;
    head.iter()
        .enumerate()
        .filter_map(|(i, h)| Some((h.strip_prefix("Option=")?, row.get(i)?.parse::<f64>().ok()?)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(h, _)| h.to_string())
        .context("no option columns")
}

/// value shares per bin, pooled over the matching rows by weight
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
        let x = via_value(&String::from_utf8_lossy(&t), &v.key, &want).with_context(|| format!("{}: {}", m.id, v.url))?;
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
            // the source named with each rate, so a merge with another site_rate claim keeps it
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
    #[test]
    fn rows_pool_by_weight_and_take_a_column_value() {
        let p: super::Params = serde_json::from_value(serde_json::json!({
            "lookups": [], "url": "", "name": "wall", "fixed": {"Dependency=State": "{state}"},
            "bin_column": "Dependency=Vintage", "bins": {"1940-59": [1940, 1959]}, "weight_column": "source_weight",
            "options": {"Option=Vinyl": "siding", "Option=None": "@Dependency=Wall Type"}, "values": {"Brick": "brick"}
        })).unwrap();
        let t = "# a comment\nDependency=Wall Type\tDependency=State\tDependency=Vintage\tOption=Vinyl\tOption=None\tsource_weight\nBrick\tOH\t1940-59\t0.25\t0.75\t100\nWood\tOH\t1940-59\t1\t0\t100\nBrick\tNY\t1940-59\t0\t1\t999\n";
        let out = super::pool(t, &p, &[("state".into(), "OH".into())]).unwrap();
        let s = &out["1940-59"];
        assert!((s["siding"] - 125.0).abs() < 1e-9 && (s["brick"] - 75.0).abs() < 1e-9);
    }
}
