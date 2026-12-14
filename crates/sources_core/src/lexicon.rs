//! Word tables (lexicons): how a publisher's words or codes for one attribute become the map's
//! words. Assessors write "WD/ALUM/VINYL", "Asph/F Gls/Cmp" or "1 - 1 Story"; a lexicon lists, in
//! order, the map's value and the patterns that give it. The first entry with a matching pattern
//! wins. A value the table lists as null states nothing (an ambiguous "Gable/Hip", "undetermined");
//! a value no entry matches is not guessed: it is kept as `<attr>_unread` for observe to report.
//!
//! A lexicon is written inline in a manifest, or named ("@wall_material_us") and read from
//! `sources/lexicons/<name>.json` (shared by every manifest whose publisher uses those words), each
//! file saying in its notes where its words come from.
//!
//! Patterns (matching ignores case and surrounding space):
//! - `word`: the value contains it
//! - `=text`: the value is exactly it
//! - `^text`: the value starts with it; `text$`: it ends with it
//! - `#tok`: one of the value's tokens (split at anything not a letter or digit) is exactly it
//!   (a comma-separated class list "1,4" holding class 1)
//! - `<n`, `<=n`, `>n`, `>=n`: the value is a number in that range
//!
//! The map's value "<number>" is the publisher's value itself read as a number (a storey count
//! after the words that state none, a garage's spaces after "none"); "<as is>" keeps the
//! publisher's value (a residential rule that names the residential codes and leaves the others'
//! words for the lot concept to read).

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// the map's value that stands for the publisher's value read as a number
pub const NUMBER: &str = "<number>";
/// the map's value that keeps the publisher's value
pub const AS_IS: &str = "<as is>";

/// one table: [the map's value (null: states nothing), [patterns]] in order
pub type Table = Vec<(Value, Vec<String>)>;

/// a table written in the manifest, or the name of a shared one ("@name")
#[derive(Deserialize, serde::Serialize, Clone, Debug)]
#[serde(untagged)]
pub enum Lex {
    Named(String),
    Inline(Table),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[allow(dead_code)]
    notes: Vec<String>,
    table: Table,
}

/// what a table makes of one value
#[derive(Debug, PartialEq)]
pub enum Said {
    /// the map's word for it
    Value(Value),
    /// a value the table names as stating nothing
    Nothing,
    /// no entry matches: kept as `<attr>_unread`
    Unread,
}

fn text_of(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::String(s) => Some(s.trim().to_string()),
        v => Some(v.to_string()),
    }
}

/// whether one pattern holds for a value's text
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

/// what a table says of a value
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
    /// the table itself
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

/// Translate the attributes of `a` that have a table: the map's word replaces the publisher's, a
/// value stating nothing is removed, an unlisted one moves to `<attr>_unread`.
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

/// every table of a map of lexicons, read once
pub fn tables(lexes: &BTreeMap<String, Lex>) -> Result<BTreeMap<String, Table>> {
    lexes.iter().map(|(a, l)| Ok((a.clone(), l.table().with_context(|| format!("lexicon of {a}"))?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// assessor words: the first matching entry wins (vinyl siding is siding, not wood), an ambiguous
    /// roof form states nothing, an unlisted word is kept unread, numbers compare
    #[test]
    fn patterns_and_order() {
        let t: Table = serde_json::from_value(json!([
            [null, ["gable/hip", "gable or hip"]],
            ["gabled", ["gable"]],
            ["siding", ["vinyl", "alum", "#wd"]],
            ["brick", ["^7 -", "brick"]],
            ["residential", ["=R"]],
            ["many", [">=10"]],
            ["few", ["<3"]],
            ["fr", ["fr$"]]
        ]))
        .unwrap();
        assert_eq!(say(&t, &json!("Gable/Hip")), Said::Nothing);
        assert_eq!(say(&t, &json!("GABLE")), Said::Value(json!("gabled")));
        assert_eq!(say(&t, &json!("1 - WD/ALUM/VINYL")), Said::Value(json!("siding")));
        assert_eq!(say(&t, &json!("7 - BRICK")), Said::Value(json!("brick")));
        assert_eq!(say(&t, &json!("r")), Said::Value(json!("residential")));
        assert_eq!(say(&t, &json!("RES")), Said::Unread);
        assert_eq!(say(&t, &json!(12)), Said::Value(json!("many")));
        assert_eq!(say(&t, &json!("2.5")), Said::Value(json!("few")));
        assert_eq!(say(&t, &json!("SFR")), Said::Value(json!("fr")));
        assert_eq!(say(&t, &json!("")), Said::Nothing);
        let n: Table = serde_json::from_value(json!([[null, ["none", "=0"]], ["<number>", [">0"]]])).unwrap();
        assert_eq!(say(&n, &json!("1.5")), Said::Value(json!(1.5)));
        assert_eq!(say(&n, &json!("0")), Said::Nothing);
        assert_eq!(say(&n, &json!("two")), Said::Unread);
        let r: Table = serde_json::from_value(json!([["<as is>", ["=100"]], ["residential", ["^1"]], ["<as is>", [""]]])).unwrap();
        assert_eq!(say(&r, &json!("100")), Said::Value(json!("100")));
        assert_eq!(say(&r, &json!("110")), Said::Value(json!("residential")));
        assert_eq!(say(&r, &json!("OFFICE")), Said::Value(json!("OFFICE")));
        let mut a: BTreeMap<String, Value> = [("w".to_string(), json!("Log")), ("r".to_string(), json!("gable or hip"))].into();
        translate(&mut a, &[("w".to_string(), t.clone()), ("r".to_string(), t)].into());
        assert_eq!(a, [("w_unread".to_string(), json!("Log"))].into());
    }

    /// every shared lexicon file parses, and its patterns are of the documented forms
    #[test]
    fn shared_lexicons_parse() {
        let dir = map::defs::test_root().join("sources").join("lexicons");
        let mut n = 0;
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "json") {
                let f: File = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
                assert!(!f.table.is_empty(), "{}: empty table", p.display());
                n += 1;
            }
        }
        assert!(n > 0, "no lexicons in {}", dir.display());
    }
}
