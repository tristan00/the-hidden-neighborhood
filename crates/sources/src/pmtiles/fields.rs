//! A feature's fields as the rules read them: JSON text read into dotted fields, and ranged rules
//! read for one stretch of a line. A ranged field holds a list of rules, each with an optional range
//! (from-to fractions of the line's length: Overture's `between`) and an optional condition (when it
//! holds: a heading, a mode, an hour: Overture's `when`). A rule without a range holds over the
//! whole line; one with a range only over its stretch, so the line is cut at every range end and
//! each stretch is read alone. A bridge flag over 20-40 % of a segment marks that fifth, not the
//! street.
//!
//! A rule read for a stretch becomes dotted fields under the field's name, or under
//! `name[condition]` when it has a condition (`access_restrictions[heading=backward].access_type`):
//! objects nest with dots, a list of words becomes one field per word set to true
//! (`road_flags.values.is_bridge`), and of two rules stating one field the first holds.

use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub type Fields = BTreeMap<String, Value>;

/// a JSON value as dotted fields ("taxonomy.hierarchy.0")
pub fn flatten(prefix: &str, v: &Value, out: &mut Fields) {
    match v {
        Value::Object(o) => o.iter().for_each(|(k, x)| flatten(&format!("{prefix}.{k}"), x, out)),
        Value::Array(a) => a.iter().enumerate().for_each(|(i, x)| flatten(&format!("{prefix}.{i}"), x, out)),
        x => {
            out.insert(prefix.to_string(), x.clone());
        }
    }
}

/// a field's value as JSON: JSON text parsed, a JSON value as it is
fn json_of(v: &Value) -> Option<Value> {
    match v {
        Value::String(t) => serde_json::from_str(t).ok(),
        Value::Array(_) | Value::Object(_) => Some(v.clone()),
        _ => None,
    }
}

/// fields holding ranged rules (manifest `params.ranged`)
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Ranged {
    pub fields: Vec<String>,
    /// the key of a rule's [from, to] fractions
    pub range_key: String,
    /// the key of a rule's condition
    pub condition_key: String,
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(text).collect::<Vec<_>>().join("+"),
        v => v.to_string(),
    }
}

impl Ranged {
    fn rules<'a>(&self, fields: &'a Fields) -> Vec<(&'a str, Vec<Value>)> {
        self.fields
            .iter()
            .filter_map(|f| {
                let (k, v) = fields.get_key_value(f)?;
                Some((k.as_str(), json_of(v)?.as_array()?.clone()))
            })
            .collect()
    }

    fn range(&self, rule: &Value) -> Option<(f64, f64)> {
        let r = rule.get(&self.range_key)?.as_array()?;
        Some((r.first()?.as_f64()?, r.get(1)?.as_f64()?))
    }

    /// the fractions where some rule's range starts or ends, with 0 and 1, in order
    pub fn breaks(&self, fields: &Fields) -> Vec<f64> {
        let mut b = vec![0.0, 1.0];
        for (_, rules) in self.rules(fields) {
            for (s, e) in rules.iter().filter_map(|r| self.range(r)) {
                b.extend([s.clamp(0.0, 1.0), e.clamp(0.0, 1.0)]);
            }
        }
        b.sort_by(f64::total_cmp);
        b.dedup();
        b
    }

    /// whether any rule holds over a stretch only
    pub fn has_ranges(&self, fields: &Fields) -> bool {
        self.rules(fields).iter().any(|(_, rs)| rs.iter().any(|r| self.range(r).is_some()))
    }

    /// The fields as they hold at fraction `at` of the line; with `at` None (the line read here is
    /// not the whole feature, so fractions cannot be placed) only rules without a range are read.
    /// The ranged fields themselves are replaced by what they state there.
    pub fn read(&self, fields: &Fields, at: Option<f64>) -> Fields {
        let mut out = fields.clone();
        for (name, rules) in self.rules(fields) {
            out.remove(name);
            for r in &rules {
                let holds = match (self.range(r), at) {
                    (None, _) => true,
                    (Some((s, e)), Some(t)) => t >= s && t <= e,
                    (Some(_), None) => false,
                };
                if !holds {
                    continue;
                }
                let prefix = match r.get(&self.condition_key) {
                    Some(c) => {
                        let mut pairs = Fields::new();
                        flatten("", c, &mut pairs);
                        // a list in a condition (several modes) is one value
                        let mut joined: BTreeMap<String, Vec<String>> = BTreeMap::new();
                        for (k, v) in pairs {
                            let k = k.trim_start_matches('.');
                            let k = k.rsplit_once('.').filter(|(_, i)| i.parse::<usize>().is_ok()).map_or(k, |(h, _)| h);
                            joined.entry(k.to_string()).or_default().push(text(&v));
                        }
                        let cond: Vec<String> = joined.into_iter().map(|(k, v)| format!("{k}={}", v.join("+"))).collect();
                        format!("{name}[{}]", cond.join(","))
                    }
                    None => name.to_string(),
                };
                let Some(o) = r.as_object() else { continue };
                for (k, v) in o.iter().filter(|(k, _)| **k != self.range_key && **k != self.condition_key) {
                    put(&format!("{prefix}.{k}"), v, &mut out);
                }
            }
        }
        out
    }
}

/// one stated value into dotted fields: the first rule stating a field holds
fn put(key: &str, v: &Value, out: &mut Fields) {
    match v {
        Value::Object(o) => o.iter().for_each(|(k, x)| put(&format!("{key}.{k}"), x, out)),
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                match x {
                    Value::Object(_) | Value::Array(_) => put(&format!("{key}.{i}"), x, out),
                    Value::Null => {}
                    w => {
                        out.entry(format!("{key}.{}", text(w))).or_insert(Value::Bool(true));
                    }
                }
            }
        }
        Value::Null => {}
        x => {
            out.entry(key.to_string()).or_insert_with(|| x.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ranged() -> Ranged {
        Ranged { fields: vec!["road_flags".into(), "speed_limits".into(), "access_restrictions".into()], range_key: "between".into(), condition_key: "when".into() }
    }

    /// a bridge flag over a stretch holds only there; unranged values hold everywhere; a
    /// conditional rule is read under its condition, never as the plain value
    #[test]
    fn ranged_rules_hold_over_their_stretch_only() {
        let f: Fields = [
            ("road_flags".to_string(), json!(r#"[{"values":["is_bridge"],"between":[0.2,0.4]}]"#)),
            ("speed_limits".to_string(), json!(r#"[{"max_speed":{"value":30,"unit":"km/h"},"when":{"mode":["hgv"]}},{"max_speed":{"value":50,"unit":"km/h"}}]"#)),
            ("access_restrictions".to_string(), json!(r#"[{"access_type":"denied","when":{"heading":"backward"}}]"#)),
        ]
        .into();
        let r = ranged();
        assert!(r.has_ranges(&f));
        assert_eq!(r.breaks(&f), vec![0.0, 0.2, 0.4, 1.0]);
        let on = r.read(&f, Some(0.3));
        assert_eq!(on["road_flags.values.is_bridge"], json!(true));
        assert_eq!(on["speed_limits.max_speed.value"], json!(50));
        assert_eq!(on["speed_limits[mode=hgv].max_speed.value"], json!(30));
        assert_eq!(on["access_restrictions[heading=backward].access_type"], json!("denied"));
        assert!(!on.contains_key("road_flags"));
        let off = r.read(&f, Some(0.7));
        assert!(!off.contains_key("road_flags.values.is_bridge"));
        // a line that is not the whole feature: ranged rules cannot be placed and are left out
        let unplaced = r.read(&f, None);
        assert!(!unplaced.contains_key("road_flags.values.is_bridge"));
        assert_eq!(unplaced["speed_limits.max_speed.value"], json!(50));
    }
}
