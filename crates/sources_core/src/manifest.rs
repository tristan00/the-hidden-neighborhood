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
    #[serde(rename = "match")]
    pub when: BTreeMap<String, String>,
    pub kind: String,
    pub geom: String,
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub codes: BTreeMap<String, Vec<(String, Value)>>,
    #[serde(default)]
    pub derive: BTreeMap<String, (String, Value, Value)>,
    #[serde(default)]
    pub words: BTreeMap<String, Lex>,
    #[serde(default)]
    pub missing: Option<String>,
}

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
    #[serde(default)]
    pub notes: Vec<String>,
    pub role: String,
    pub adapter: String,
    pub priority: i64,
    #[serde(default)]
    pub authority: std::collections::BTreeMap<String, i64>,
    pub coverage: Value,
    #[serde(default)]
    pub countries: Vec<String>,
    #[serde(default)]
    pub sample: Option<[f64; 2]>,
    #[serde(default)]
    pub complete: Vec<String>,
    #[serde(default)]
    pub unless: Vec<String>,
    #[serde(default)]
    pub reads: Vec<String>,
    #[serde(default)]
    pub provides: Option<String>,
    pub tile_zoom: u32,
    #[serde(default)]
    pub radius_m: Option<f64>,
    #[serde(default)]
    pub rules_from: Option<String>,
    #[serde(default)]
    pub params: Value,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

pub const ROLES: &[&str] = &["facts", "evidence", "raster", "verification", "game"];

impl Manifest {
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
                    Some(_) => {}
                    None => {
                        a.insert(format!("{attr}_unread"), raw);
                    }
                }
            }
            for (attr, l) in &r.words {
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
    pub fn sample_in_boxes(&self) -> bool {
        self.sample.is_some_and(|[la, lo]| self.covers(la, lo, la, lo, self.countries.first().map(|c| c.as_str())))
    }

    pub fn raster_name(&self) -> String {
        self.provides.clone().unwrap_or_else(|| self.id.clone())
    }
}

pub fn load_all(dir: &Path) -> Result<Vec<Manifest>> {
    load_all_dirs(&[dir])
}

pub fn load_all_dirs(dirs: &[&Path]) -> Result<Vec<Manifest>> {
    const OPS: [&str; 3] = ["-", "*", "+"];
    let mut v: Vec<Manifest> = vec![];
    let mut names: Vec<_> = vec![];
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let mut d_names: Vec<_> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        d_names.sort();
        names.extend(d_names);
    }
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

    #[test]
    fn all_sources_manifests_are_valid() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let ms = load_all_dirs(&[&root.join("sources"), &root.join("defs/models")]).expect("load_all sources/ + defs/models/");
        assert!(!ms.is_empty());
        const ADAPTERS: &[&str] = &[
            "osm", "citygml", "arcgis_discover", "geojsonl_quadkey", "arcgis_image",
            "tiff_strips", "arcgis_tiles_discover", "model", "ept", "copc_index",
            "las_tiles", "ecw_tiles", "features", "gbif_facets", "gbif_species",
            "xyz", "wms", "pmtiles", "terrarium", "gml_wfs", "stac_cog", "join",
            "wikidata", "place", "climatology", "json_records", "csv_points",
            "street_photos", "street_read", "gtfs", "area_table", "dist_table", "discover",
        ];
        for m in &ms {
            assert!(ADAPTERS.contains(&m.adapter.as_str()), "{}: unknown adapter {}", m.id, m.adapter);
            match &m.coverage {
                Value::String(g) => assert_eq!(g, "global", "{}: invalid coverage string {g}", m.id),
                Value::Array(boxes) => {
                    assert!(!boxes.is_empty(), "{}: empty coverage boxes", m.id);
                    for b in boxes {
                        let v: Vec<f64> = b.as_array().unwrap_or_else(|| panic!("{}: box not array", m.id)).iter().filter_map(|x| x.as_f64()).collect();
                        assert_eq!(v.len(), 4, "{}: box must have 4 numbers", m.id);
                        assert!(v[0] < v[2] && v[1] < v[3], "{}: inverted box {:?}", m.id, v);
                        assert!(v[0] >= -90.0 && v[2] <= 90.0 && v[1] >= -180.0 && v[3] <= 180.0, "{}: out-of-range box {:?}", m.id, v);
                    }
                }
                _ => panic!("{}: coverage must be 'global' or array of boxes", m.id),
            }
            assert!(m.sample_in_boxes(), "{}: missing or out-of-coverage sample {:?}", m.id, m.sample);
            if m.role == "raster" {
                assert_ne!(m.provides.as_deref(), Some("dtm"), "{}: raster provides 'dtm' instead of 'dem'", m.id);
            }
            for r in &m.rules {
                assert!(matches!(r.geom.as_str(), "point" | "line" | "area" | "row"), "{}: invalid rule geom {}", m.id, r.geom);
                if r.kind == "traffic_count" {
                    assert_eq!(r.geom, "point", "{}: traffic_count must emit point geometry", m.id);
                }
            }
        }
    }
}
