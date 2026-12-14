//! Joins: a register published as a table apart from its map (an assessor's building records kept
//! by parcel number, a building register kept by building number) adds its attributes to the claims
//! of the manifest that maps the objects. The join manifest names that manifest (`joins`), the
//! claim attribute holding the key, the table (where it is and how it is asked: by batches of keys,
//! over the place's box, or as a whole published file) and how rows become attributes (its rules,
//! applied to each row with `geom` = "row"). The dispatcher runs a join after the manifest it joins.
//!
//! Keys are compared in a normal form (`Key`): text without case or surrounding space, or only
//! their digits, optionally the first n of them (a 10-digit parcel number joined to the 14-digit
//! numbers of the units on it). A key with several rows (one per assessment year, per building
//! card, per outbuilding) takes the first after the manifest's `pick` order, or every row added
//! up (`combine` = "sum": a count of detached garages, of pools).
//!
//! A table that cannot be read fails the join (never a silent partial answer); a key without rows
//! is simply not enriched, and the ledger says how many were.

mod delimited;
mod tables;

use anyhow::{bail, Context, Result};
use map::claims::Claim;
use map::proj::Proj;
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::{load_all, Manifest};
use sources_core::Got;
use std::collections::{BTreeMap, BTreeSet};

pub use tables::Table;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// the manifest whose claims gain the attributes
    joins: String,
    /// the claim attribute holding the key
    key_attr: String,
    /// how keys are compared
    key: Key,
    table: Table,
    /// rows of one key ordered by these [field, "max" | "min"] (newest year first, first card)
    #[serde(default)]
    pick: Vec<(String, String)>,
    /// "first": the first row after `pick`; "sum": every row through the rules, numbers added
    combine: String,
}

/// the normal form of a key
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// "text" (case and surrounding space ignored) or "digits" (only its digits)
    pub form: String,
    /// for digits: only the first this many count
    #[serde(default)]
    pub first: Option<usize>,
}

impl Key {
    pub fn norm(&self, v: &Value) -> Option<String> {
        // a number written as a float ("16283060240000.0") is the integer it holds
        let t = tables::text(v)?;
        let k = match self.form.as_str() {
            "digits" => {
                let d: String = t.chars().filter(|c| c.is_ascii_digit()).collect();
                match self.first {
                    Some(n) if d.len() >= n => d[..n].to_string(),
                    Some(_) => return None,
                    None => d,
                }
            }
            _ => t.to_uppercase(),
        };
        (!k.is_empty()).then_some(k)
    }
}

/// one row's fields: column -> value
pub type Row = BTreeMap<String, Value>;

fn as_num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// rows of each key ordered by the pick fields (a missing or non-numeric value sorts last)
fn order(rows: &mut [Row], pick: &[(String, String)]) {
    rows.sort_by(|a, b| {
        for (f, how) in pick {
            let (x, y) = (a.get(f).and_then(as_num), b.get(f).and_then(as_num));
            let o = match (x, y) {
                (Some(x), Some(y)) if how == "min" => x.total_cmp(&y),
                (Some(x), Some(y)) => y.total_cmp(&x),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                _ => std::cmp::Ordering::Equal,
            };
            if o.is_ne() {
                return o;
            }
        }
        std::cmp::Ordering::Equal
    });
}

/// the attributes the rows of one key give
fn attrs_of(m: &Manifest, p: &Params, rows: &mut Vec<Row>) -> BTreeMap<String, Value> {
    order(rows, &p.pick);
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    let take = if p.combine == "sum" { rows.len() } else { rows.len().min(1) };
    for row in rows.iter().take(take) {
        for (_, a) in m.apply(row, "row") {
            for (k, v) in a {
                match (out.get(&k).and_then(as_num), as_num(&v), p.combine.as_str()) {
                    (Some(x), Some(y), "sum") => {
                        out.insert(k, Value::from(x + y));
                    }
                    _ => {
                        out.entry(k).or_insert(v);
                    }
                }
            }
        }
    }
    out
}

fn params(m: &Manifest) -> Result<Params> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    if !["first", "sum"].contains(&p.combine.as_str()) {
        bail!("{}: combine must be first or sum, not {}", m.id, p.combine);
    }
    if !["text", "digits"].contains(&p.key.form.as_str()) {
        bail!("{}: key form must be text or digits, not {}", m.id, p.key.form);
    }
    if let Some((f, h)) = p.pick.iter().find(|(_, h)| h != "max" && h != "min") {
        bail!("{}: pick {f}: {h} is not max or min", m.id);
    }
    Ok(p)
}

/// the manifest a join adds attributes to
pub fn joined_id(m: &Manifest) -> Result<String> {
    Ok(params(m)?.joins)
}

/// What the table says of the parents' keys: per parent claim (by index), the attributes its rows
/// give; whether it all came from the cache; a note for the ledger.
pub fn join(m: &Manifest, parents: &[Claim], proj: &Proj, half: f64) -> Result<(BTreeMap<usize, BTreeMap<String, Value>>, bool, String)> {
    let p = params(m)?;
    // the keys as the parents write them (sent to the table) and in normal form (matched)
    let mut raw: BTreeSet<String> = BTreeSet::new();
    let mut by_norm: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, c) in parents.iter().enumerate() {
        let Some(v) = c.attrs.get(&p.key_attr) else { continue };
        let Some(k) = p.key.norm(v) else { continue };
        raw.insert(tables::text(v).unwrap_or_default());
        by_norm.entry(k).or_default().push(i);
    }
    if by_norm.is_empty() {
        return Ok((BTreeMap::new(), true, format!("no claim of {} carries {}", p.joins, p.key_attr)));
    }
    let wanted: BTreeSet<String> = by_norm.keys().cloned().collect();
    // a table asked over a box is asked over all the parents (tiled sources reach past the place)
    let reach = parents.iter().filter_map(|c| extent(&c.geom)).fold(half, f64::max);
    let (rows, hit) = tables::rows(&m.id, &p.table, &raw.into_iter().collect::<Vec<_>>(), &wanted, &p.key, &read(m, &p), proj, reach)?;
    let mut grouped: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    for (k, r) in rows {
        if wanted.contains(&k) {
            grouped.entry(k).or_default().push(r);
        }
    }
    let mut out = BTreeMap::new();
    let mut found = 0;
    for (k, mut rs) in grouped {
        let a = attrs_of(m, &p, &mut rs);
        if a.is_empty() {
            continue;
        }
        found += 1;
        for &i in &by_norm[&k] {
            out.insert(i, a.clone());
        }
    }
    let note = format!("{found} of {} keys of {} found in the table with attributes; {} claims enriched", by_norm.len(), p.joins, out.len());
    Ok((out, hit, note))
}

/// the table's columns the manifest reads (keys, picks, rule fields, matches, derive operands):
/// services asked by key are asked for these only, never for owner or mailing columns
fn read(m: &Manifest, p: &Params) -> Vec<String> {
    let mut f: BTreeSet<String> = p.pick.iter().map(|(x, _)| x.clone()).collect();
    for r in &m.rules {
        let made: BTreeSet<&String> = r.attrs.keys().chain(r.derive.keys()).collect();
        f.extend(r.attrs.values().flat_map(|v| v.split('|')).map(String::from));
        f.extend(r.when.keys().cloned());
        for (_, x, y) in r.derive.values() {
            f.extend([x, y].into_iter().filter_map(|o| o.as_str()).flat_map(|v| v.split('|')).filter(|v| !made.contains(&v.to_string())).map(String::from));
        }
    }
    f.into_iter().collect()
}

/// how far a geometry reaches from the place's centre along either axis (m)
fn extent(g: &map::claims::Geom) -> Option<f64> {
    use geo::BoundingRect;
    let r = match g {
        map::claims::Geom::Point(p) => geo::Rect::new(*p, *p),
        map::claims::Geom::Line(l) => geo::LineString::new(l.clone()).bounding_rect()?,
        map::claims::Geom::Area(a) => a.bounding_rect()?,
    };
    Some([r.min().x, r.min().y, r.max().x, r.max().y].into_iter().map(f64::abs).fold(0.0, f64::max))
}

/// Add joined attributes to claims: an attribute the claim states is kept (the map's own source
/// first); lists (the attributes a source marks as estimated) are united.
pub fn merge(c: &mut Claim, add: &BTreeMap<String, Value>) {
    for (k, v) in add {
        match (c.attrs.get_mut(k), v) {
            (Some(Value::Array(have)), Value::Array(more)) => {
                for x in more {
                    if !have.contains(x) {
                        have.push(x.clone());
                    }
                }
            }
            (Some(_), _) => {}
            (None, v) => {
                c.attrs.insert(k.clone(), v.clone());
            }
        }
    }
}

/// A join asked alone (probing, `mapmaker probe`): the joined manifest is fetched here first, and
/// its claims that the table enriches are given.
pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let parent_id = joined_id(m)?;
    let ms = load_all(&map::defs::root().join("sources"))?;
    let parent = ms.iter().find(|x| x.id == parent_id).with_context(|| format!("{}: joins {parent_id}, which is not a manifest", m.id))?;
    let mut claims = match crate::fetch_one(parent, proj, half, &[], &[])? {
        Got::Claims(c, ..) => c,
        Got::Nothing(why) => return Ok(Got::Nothing(format!("{parent_id} has nothing here: {why}"))),
        Got::Raster(..) => bail!("{}: joins {parent_id}, which gives a raster", m.id),
    };
    let (add, hit, note) = join(m, &claims, proj, half)?;
    let mut out = vec![];
    for (i, a) in add {
        merge(&mut claims[i], &a);
        out.push(claims[i].clone());
    }
    if out.is_empty() {
        return Ok(Got::Nothing(note));
    }
    Ok(Got::Claims(out, hit, note))
}
