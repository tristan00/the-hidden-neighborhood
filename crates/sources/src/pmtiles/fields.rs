use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub type Fields = BTreeMap<String, Value>;

pub fn flatten(prefix: &str, v: &Value, out: &mut Fields) {
    match v {
        Value::Object(o) => o.iter().for_each(|(k, x)| flatten(&format!("{prefix}.{k}"), x, out)),
        Value::Array(a) => a.iter().enumerate().for_each(|(i, x)| flatten(&format!("{prefix}.{i}"), x, out)),
        x => {
            out.insert(prefix.to_string(), x.clone());
        }
    }
}

fn json_of(v: &Value) -> Option<Value> {
    match v {
        Value::String(t) => serde_json::from_str(t).ok(),
        Value::Array(_) | Value::Object(_) => Some(v.clone()),
        _ => None,
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Ranged {
    pub fields: Vec<String>,
    pub range_key: String,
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

    pub fn has_ranges(&self, fields: &Fields) -> bool {
        self.rules(fields).iter().any(|(_, rs)| rs.iter().any(|r| self.range(r).is_some()))
    }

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
