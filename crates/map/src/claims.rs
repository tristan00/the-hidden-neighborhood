use crate::defs;
use geo::{Coord, MultiPolygon};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub enum Geom {
    Point(Coord),
    Line(Vec<Coord>),
    Area(MultiPolygon),
}

#[derive(Clone, Debug)]
pub struct Claim {
    pub source: String,
    pub unit: String,
    pub fid: String,
    pub kind: String,
    pub geom: Geom,
    pub attrs: BTreeMap<String, Value>,
    pub priority: i64,
    pub attrs_only: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Units {
    metres_per_foot: f64,
}
static U: OnceLock<Units> = OnceLock::new();

pub fn parse_num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => {
            let s = s.split(';').next()?.trim();
            let feet = s.ends_with('\'') || s.ends_with("ft") || s.ends_with("feet");
            let t: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect();
            let x: f64 = t.parse().ok()?;
            if feet {
                Some(x * defs::once(&U, "units").metres_per_foot)
            } else {
                Some(x)
            }
        }
        _ => None,
    }
}

impl Claim {
    pub fn s(&self, k: &str) -> Option<&str> {
        match self.attrs.get(k)? {
            Value::String(s) if !s.is_empty() => Some(s.as_str()),
            _ => None,
        }
    }
    pub fn f(&self, k: &str) -> Option<f64> {
        self.attrs.get(k).and_then(parse_num)
    }
    pub fn point(&self) -> Option<Coord> {
        match &self.geom {
            Geom::Point(p) => Some(*p),
            _ => None,
        }
    }
    pub fn line(&self) -> Option<&Vec<Coord>> {
        match &self.geom {
            Geom::Line(l) => Some(l),
            _ => None,
        }
    }
    pub fn area(&self) -> Option<&MultiPolygon> {
        match &self.geom {
            Geom::Area(a) => Some(a),
            _ => None,
        }
    }
    pub fn key(&self) -> String {
        format!("{}:{}", self.source, self.fid)
    }
}

pub fn matches(v: Option<&str>, pat: &str) -> bool {
    if pat == "*" {
        return v.is_some();
    }
    if pat == "!*" {
        return v.is_none();
    }
    if let Some(rest) = pat.strip_prefix("*!") {
        return v.is_some_and(|v| !rest.split('|').any(|p| one(p, v)));
    }
    if let Some(rest) = pat.strip_prefix('!') {
        return match v {
            None => true,
            Some(v) => !rest.split('|').any(|p| one(p, v)),
        };
    }
    match v {
        None => false,
        Some(v) => pat.split('|').any(|p| one(p, v)),
    }
}

fn one(p: &str, v: &str) -> bool {
    let (p, v) = (p.to_lowercase(), v.to_lowercase());
    if let Some(s) = p.strip_prefix('*') {
        v.ends_with(s)
    } else if let Some(s) = p.strip_suffix('*') {
        v.starts_with(s)
    } else {
        p == v
    }
}

#[derive(Default, Clone)]
pub struct ByKind(pub BTreeMap<String, Vec<Claim>>);

impl ByKind {
    pub fn new(claims: Vec<Claim>) -> Self {
        let mut m: BTreeMap<String, Vec<Claim>> = BTreeMap::new();
        for c in claims {
            m.entry(c.kind.clone()).or_default().push(c);
        }
        ByKind(m)
    }
    pub fn get(&self, kind: &str) -> &[Claim] {
        self.0.get(kind).map(|v| v.as_slice()).unwrap_or(&[])
    }
    pub fn push(&mut self, c: Claim) {
        self.0.entry(c.kind.clone()).or_default().push(c);
    }
    pub fn kinds(&self) -> impl Iterator<Item = (&String, &Vec<Claim>)> {
        self.0.iter()
    }
}
