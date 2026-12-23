use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

pub const NUMBER: &str = "<number>";
pub const AS_IS: &str = "<as is>";

pub type Table = Vec<(Value, Vec<String>)>;

#[derive(Deserialize, serde::Serialize, Clone, Debug)]
#[serde(untagged)]
pub enum Lex {
    Named(String),
    Inline(Table),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(rename = "notes")]
    _notes: serde::de::IgnoredAny,
    table: Table,
}

#[derive(Debug, PartialEq)]
pub enum Said {
    Value(Value),
    Nothing,
    Unread,
}

fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.trim().to_string()),
        v => Some(v.to_string()),
    }
}

pub fn holds(pat: &str, text: &str) -> bool {
    let t = text.trim().to_lowercase();
    let p = pat.trim().to_lowercase();
    let num = |s: &str| s.trim().parse::<f64>().ok();
    for (op, f) in [("<=", f64::le as fn(&f64, &f64) -> bool), (">=", f64::ge), ("<", f64::lt), (">", f64::gt)] {
        if let Some(rest) = p.strip_prefix(op) {
            return matches!((num(&t), num(rest)), (Some(a), Some(b)) if f(&a, &b));
        }
    }
    if let Some(rest) = p.strip_prefix('=') {
        return t == rest;
    }
    if let Some(rest) = p.strip_prefix('#') {
        return t.split(|c: char| !c.is_alphanumeric()).any(|x| x == rest);
    }
    if let Some(rest) = p.strip_prefix('^') {
        return t.starts_with(rest);
    }
    if let Some(rest) = p.strip_suffix('$') {
        return t.ends_with(rest);
    }
    t.contains(&p)
}

pub fn say(table: &Table, v: &Value) -> Said {
    let Some(t) = text_of(v) else { return Said::Nothing };
    if t.is_empty() {
        return Said::Nothing;
    }
    match table.iter().find(|(_, pats)| pats.iter().any(|p| holds(p, &t))) {
        Some((Value::Null, _)) => Said::Nothing,
        Some((Value::String(n), _)) if n == NUMBER => match t.parse::<f64>() {
            Ok(x) if x.is_finite() => Said::Value(Value::from(x)),
            _ => Said::Unread,
        },
        Some((Value::String(n), _)) if n == AS_IS => Said::Value(v.clone()),
        Some((x, _)) => Said::Value(x.clone()),
        None => Said::Unread,
    }
}

fn named(name: &str) -> Result<Table> {
    static CACHE: OnceLock<Mutex<BTreeMap<String, Table>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(t) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(name) {
        return Ok(t.clone());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        bail!("lexicon name {name}: letters, digits and _ only");
    }
    let path = map::defs::root().join("sources").join("lexicons").join(format!("{name}.json"));
    let f: File = serde_json::from_str(&std::fs::read_to_string(&path).with_context(|| format!("reading lexicon {}", path.display()))?).with_context(|| format!("parsing lexicon {}", path.display()))?;
    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(name.to_string(), f.table.clone());
    Ok(f.table)
}

impl Lex {
    pub fn table(&self) -> Result<Table> {
        match self {
            Lex::Inline(t) => Ok(t.clone()),
            Lex::Named(n) => match n.strip_prefix('@') {
                Some(name) => named(name),
                None => bail!("a named lexicon is written \"@name\", not {n}"),
            },
        }
    }
}

pub fn translate(a: &mut BTreeMap<String, Value>, tables: &BTreeMap<String, Table>) {
    for (attr, table) in tables {
        let Some(raw) = a.remove(attr) else { continue };
        match say(table, &raw) {
            Said::Value(v) => {
                a.insert(attr.clone(), v);
            }
            Said::Nothing => {}
            Said::Unread => {
                a.insert(format!("{attr}_unread"), raw);
            }
        }
    }
}

pub fn tables(lexes: &BTreeMap<String, Lex>) -> Result<BTreeMap<String, Table>> {
    lexes.iter().map(|(a, l)| Ok((a.clone(), l.table().with_context(|| format!("lexicon of {a}"))?))).collect()
}
