//! Source manifests (`sources/*.json`): how to get a dataset or model output, what it covers, and
//! how its records become claims. Adding a source is adding a manifest.

use crate::core::claims::matches;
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
    /// facts (fused into the map), evidence (only measures values), raster, verification
    pub role: String,
    pub adapter: String,
    pub priority: i64,
    /// "global", or a list of [south, west, north, east] boxes
    pub coverage: Value,
    /// the countries the service covers (defs countries.toml codes): a place outside them is out
    /// of coverage even inside a box (national services answer fill or errors abroad)
    #[serde(default)]
    pub countries: Vec<String>,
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

pub const ROLES: [&str; 4] = ["facts", "evidence", "raster", "verification"];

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
            let mut a: BTreeMap<String, Value> = r.set.clone();
            for (attr, src) in &r.attrs {
                if let Some(v) = src.split('|').find_map(|f| fields.get(f).filter(|v| !v.is_null() && v.as_str() != Some(""))) {
                    a.insert(attr.clone(), v.clone());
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
            out.push((r.kind.clone(), a));
        }
        out
    }
}

impl Manifest {
    /// the raster's name for concepts
    pub fn raster_name(&self) -> String {
        self.provides.clone().unwrap_or_else(|| self.id.clone())
    }
}

pub fn load_all(dir: &Path) -> Result<Vec<Manifest>> {
    let mut v: Vec<Manifest> = vec![];
    let mut names: Vec<_> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    names.sort();
    for p in names {
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(&p)?).with_context(|| format!("manifest {}", p.display()))?;
        if !ROLES.contains(&m.role.as_str()) {
            bail!("manifest {}: role must be one of {:?}", m.id, ROLES);
        }
        if v.iter().any(|o| o.id == m.id) {
            bail!("two manifests with id {}", m.id);
        }
        v.push(m);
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

    /// a register's code table: a named code gives its word, a code stating nothing gives nothing,
    /// and a code the table does not name is kept as `<attr>_unread`, never guessed
    #[test]
    fn code_tables_translate_and_keep_unknown_codes() {
        let m: Manifest = serde_json::from_value(json!({
            "id": "t", "name": "t", "license": "t", "role": "facts", "adapter": "features", "priority": 0, "coverage": "global", "tile_zoom": 0,
            "rules": [{"match": {"usage": "*"}, "kind": "building", "geom": "area", "attrs": {"wall_material": "murs"},
                       "codes": {"wall_material": [["00", null], ["1*|01", "stone"], ["4*|04", "brick"]]}}]
        }))
        .unwrap();
        let rec = |code: &str| {
            let f: BTreeMap<String, Value> = [("usage".to_string(), json!("x")), ("murs".to_string(), json!(code))].into();
            m.apply(&f, "area").remove(0).1
        };
        assert_eq!(rec("14")["wall_material"], json!("stone"));
        assert_eq!(rec("04")["wall_material"], json!("brick"));
        assert!(rec("00").is_empty());
        // an empty field states nothing
        assert!(rec("").is_empty());
        assert_eq!(rec("77").get("wall_material"), None);
        assert_eq!(rec("77")["wall_material_unread"], json!("77"));
    }
}
