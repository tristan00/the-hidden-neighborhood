//! Source manifests (`sources/*.json`): how to get a dataset or model output, what it covers, and
//! how its records become claims. Adding a source is adding a manifest.

use crate::lexicon::{self, Lex};
use map::claims::matches;
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// tag -> pattern (see `claims::matches`); all must hold
    #[serde(rename = "match")]
    pub when: BTreeMap<String, String>,
    pub kind: String,
    /// which geometry the rule takes: point, line, area
    pub geom: String,
    /// claim attribute -> source field ("a|b": the first one present)
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
    /// constant attributes
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
    /// rules in one group: the first that matches a record wins
    #[serde(default)]
    pub group: Option<String>,
    /// code tables: claim attribute -> [pattern, value] pairs, the first matching pattern gives the
    /// value (registers publish codes, not words). A code no pair matches is not guessed: the
    /// attribute is left out and kept as `<attr>_unread` for the concept to report.
    #[serde(default)]
    pub codes: BTreeMap<String, Vec<(String, Value)>>,
    /// attributes computed from the record's values: claim attribute -> [operator, operand,
    /// operand] with operator "-" (difference), "*" (scale), or "+" (string concatenation, e.g.
    /// house number + letter "25" + "A" -> "25A"); an operand is a field name or literal.
    /// Absent operands leave the attribute unchanged (nothing is guessed).
    #[serde(default)]
    pub derive: BTreeMap<String, (String, Value, Value)>,
    /// word tables (see `lexicon`): claim attribute -> the publisher's words or codes -> the map's
    /// words, applied after `codes`; an unlisted value is kept as `<attr>_unread`. Attributes whose
    /// name starts with `_` are working values (a field a derived attribute reads), never emitted.
    #[serde(default)]
    pub words: BTreeMap<String, Lex>,
    /// values a publisher writes for "not stated" (a pattern, see `claims::matches`, e.g. CBS's
    /// -99997 for a figure kept secret): a field holding one counts as absent for this rule
    #[serde(default)]
    pub missing: Option<String>,
}

/// a number from a record's field (numbers and numeric text; "a|b": the first of them present)
/// or a constant operand
pub fn operand(fields: &BTreeMap<String, Value>, o: &Value) -> Option<f64> {
    let v = match o {
        Value::String(f) => f.split('|').find_map(|f| fields.get(f).filter(|v| !v.is_null()))?,
        v => v,
    };
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
    .filter(|x| x.is_finite())
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub license: String,
    /// where the values in this manifest come from (code tables, field meanings), for the reader
    #[serde(default)]
    #[allow(dead_code)]
    pub notes: Vec<String>,
    /// facts (fused into the map), evidence (only measures values), raster, verification, game
    /// (read by the game layer only, never by the map builder)
    pub role: String,
    pub adapter: String,
    pub priority: i64,
    /// per-attribute priorities over `priority` where this source is a better or worse authority for
    /// one attribute than for the rest (EVL-088: a measured height beats a tagged one, not a material)
    #[serde(default)]
    pub authority: std::collections::BTreeMap<String, i64>,
    /// "global", or a list of [south, west, north, east] boxes
    pub coverage: Value,
    /// the countries the service covers (defs countries.toml codes): a place outside them is out
    /// of coverage even inside a box (national services answer fill or errors abroad)
    #[serde(default)]
    pub countries: Vec<String>,
    /// a point (lat, lon) inside the coverage where the source answers with data: `mapmaker probe
    /// --all` asks every source there, so coverage is checked wherever the test places are
    #[serde(default)]
    pub sample: Option<[f64; 2]>,
    /// claim kinds the source maps completely where it covers: there, a missing object of the kind
    /// means there is none, and fill does not add one (observe and fill read it from the ledger)
    #[serde(default)]
    pub complete: Vec<String>,
    /// rasters that make this source unneeded: it is fetched after the others, and only when none
    /// of them gave a raster of these names here (a coarser model kept for where a survey is missing)
    #[serde(default)]
    pub unless: Vec<String>,
    /// sources whose claims this one reads (the QIDs tagged on OSM buildings, the speed limits on
    /// OSM roads): it is fetched after them and given their claims; a source named here must not
    /// itself read others
    #[serde(default)]
    pub reads: Vec<String>,
    /// for a raster: the name concepts know it by (several sources covering different countries
    /// provide the same raster); the id when absent
    #[serde(default)]
    pub provides: Option<String>,
    pub tile_zoom: u32,
    /// for evidence: the radius around the place the source covers
    #[serde(default)]
    pub radius_m: Option<f64>,
    /// take the rules of another manifest
    #[serde(default)]
    pub rules_from: Option<String>,
    #[serde(default)]
    pub params: Value,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

pub const ROLES: &[&str] = &["facts", "evidence", "raster", "verification", "game"];

impl Manifest {
    /// the boxes reach the square and, where the manifest names countries, the place (`country`,
    /// the country at its centre) is in one of them
    pub fn covers(&self, s: f64, w: f64, n: f64, e: f64, country: Option<&str>) -> bool {
        if !self.countries.is_empty() && !country.is_some_and(|c| self.countries.iter().any(|x| x == c)) {
            return false;
        }
        match &self.coverage {
            Value::String(g) if g == "global" => true,
            Value::Array(boxes) => boxes.iter().any(|b| {
                let v: Vec<f64> = b.as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default();
                v.len() == 4 && !(n < v[0] || s > v[2] || e < v[1] || w > v[3])
            }),
            _ => false,
        }
    }

    /// Apply the rules to one record's fields; returns (kind, attrs) for each claim it makes.
    pub fn apply(&self, fields: &BTreeMap<String, Value>, geom: &str) -> Vec<(String, BTreeMap<String, Value>)> {
        let txt = |k: &str| -> Option<String> {
            match fields.get(k)? {
                Value::String(s) => Some(s.clone()),
                Value::Null => None,
                v => Some(v.to_string()),
            }
        };
        let mut done_groups: Vec<String> = vec![];
        let mut out = vec![];
        for r in &self.rules {
            if r.geom != geom {
                continue;
            }
            let group = r.group.clone().unwrap_or_else(|| r.kind.clone());
            if done_groups.contains(&group) {
                continue;
            }
            if !r.when.iter().all(|(k, p)| matches(txt(k).as_deref(), p)) {
                continue;
            }
            done_groups.push(group);
            let kept: BTreeMap<String, Value>;
            let fields = match &r.missing {
                Some(pat) => {
                    kept = fields.iter().filter(|(_, v)| !matches(Some(&match v { Value::String(s) => s.clone(), v => v.to_string() }), pat)).map(|(k, v)| (k.clone(), v.clone())).collect();
                    &kept
                }
                None => fields,
            };
            let mut a: BTreeMap<String, Value> = r.set.clone();
            for (attr, src) in &r.attrs {
                if let Some(v) = src.split('|').find_map(|f| fields.get(f).filter(|v| !v.is_null() && v.as_str() != Some(""))) {
                    a.insert(attr.clone(), v.clone());
                }
            }
            // an operand names a field, or an attribute derived before it (in name order: a working
            // value "_h_ft" before "height")
            for (attr, (op, x, y)) in &r.derive {
                if op == "+" {
                    let s = |o: &Value| match o {
                        Value::String(k) => a.get(k).and_then(|v| match v {
                            Value::String(t) if !t.is_empty() => Some(t.clone()),
                            Value::Number(n) => Some(n.to_string()),
                            _ => None,
                        }).or_else(|| txt(k).filter(|t| !t.is_empty())),
                        Value::Number(n) => Some(n.to_string()),
                        _ => None,
                    };
                    if let (Some(p), Some(q)) = (s(x), s(y)) {
                        a.insert(attr.clone(), Value::String(format!("{p}{q}")));
                    }
                    continue;
                }
                let get = |o: &Value| operand(&a, o).or_else(|| operand(fields, o));
                let v = match (get(x), get(y), op.as_str()) {
                    (Some(p), Some(q), "-") => Some(p - q),
                    (Some(p), Some(q), "*") => Some(p * q),
                    _ => None,
                };
                if let Some(v) = v {
                    a.insert(attr.clone(), Value::from(v));
                }
            }
            for (attr, table) in &r.codes {
                let Some(raw) = a.remove(attr) else { continue };
                let code = match &raw {
                    Value::String(s) => s.clone(),
                    v => v.to_string(),
                };
                match table.iter().find(|(p, _)| matches(Some(&code), p)) {
                    Some((_, v)) if !v.is_null() => {
                        a.insert(attr.clone(), v.clone());
                    }
                    // a code the table names as stating nothing (unknown, undetermined)
                    Some(_) => {}
                    None => {
                        a.insert(format!("{attr}_unread"), raw);
                    }
                }
            }
            for (attr, l) in &r.words {
                // tables are read when the manifests are loaded (load_all), so this one is inline
                if let Lex::Inline(t) = l {
                    lexicon::translate(&mut a, &[(attr.clone(), t.clone())].into());
                }
            }
            a.retain(|k, _| !k.starts_with('_'));
            out.push((r.kind.clone(), a));
        }
        out
    }
}

impl Manifest {
    /// whether the sample point lies in the manifest's boxes (its countries are checked by probing)
    pub fn sample_in_boxes(&self) -> bool {
        self.sample.is_some_and(|[la, lo]| self.covers(la, lo, la, lo, self.countries.first().map(|c| c.as_str())))
    }

    /// the raster's name for concepts
    pub fn raster_name(&self) -> String {
        self.provides.clone().unwrap_or_else(|| self.id.clone())
    }
}

pub fn load_all(dir: &Path) -> Result<Vec<Manifest>> {
    const OPS: [&str; 3] = ["-", "*", "+"];
    let mut v: Vec<Manifest> = vec![];
    let mut names: Vec<_> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    names.sort();
    for p in names {
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(&p)?).with_context(|| format!("manifest {}", p.display()))?;
        if !ROLES.contains(&m.role.as_str()) {
            bail!("manifest {}: role must be one of {:?}", m.id, ROLES);
        }
        if let Some((a, (op, _, _))) = m.rules.iter().flat_map(|r| &r.derive).find(|(_, (op, _, _))| !OPS.contains(&op.as_str())) {
            bail!("manifest {}: derive {a}: operator {op} is not one of {OPS:?}", m.id);
        }
        if v.iter().any(|o| o.id == m.id) {
            bail!("two manifests with id {}", m.id);
        }
        v.push(m);
    }
    for m in v.iter_mut() {
        for r in m.rules.iter_mut() {
            for (a, l) in r.words.iter_mut() {
                *l = Lex::Inline(l.table().with_context(|| format!("manifest {}: words of {a}", m.id))?);
            }
        }
    }
    for m in &v {
        if let Some(r) = m.reads.iter().find(|r| !v.iter().any(|o| &o.id == *r && o.reads.is_empty())) {
            bail!("manifest {}: reads {r}, which is not a manifest that reads no others", m.id);
        }
    }
    for i in 0..v.len() {
        if let Some(from) = v[i].rules_from.clone() {
            let rules = v.iter().find(|m| m.id == from).with_context(|| format!("{}: rules_from {from} not found", v[i].id))?.rules.clone();
            v[i].rules = rules;
        }
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn derive_plus_concatenates_only_when_both_fields_present() {
        let m: Manifest = serde_json::from_value(json!({
            "id": "addr_test", "name": "test", "license": "CC0", "role": "facts",
            "adapter": "gml_wfs", "priority": 50, "tile_zoom": 0, "coverage": "global", "params": {},
            "rules": [{
                "match": {"nummer": "*"}, "kind": "address", "geom": "point",
                "attrs": {"housenumber": "nummer"},
                "derive": {"housenumber": ["+", "nummer", "bokstav"]}
            }]
        })).unwrap();
        let with_letter: BTreeMap<String, Value> = [("nummer".into(), json!("25")), ("bokstav".into(), json!("A"))].into();
        let without_letter: BTreeMap<String, Value> = [("nummer".into(), json!("25"))].into();
        assert_eq!(m.apply(&with_letter, "point")[0].1["housenumber"], json!("25A"));
        assert_eq!(m.apply(&without_letter, "point")[0].1["housenumber"], json!("25"));
    }
}

