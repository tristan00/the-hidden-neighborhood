//! What every comparison reports with: shares, quantiles, a confusion of classes and errors of
//! numbers, each with its trivial baseline (always the commonest stated class, always the median
//! stated value) beside it. No number here is combined with another into a score.

use super::round;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// k of n as a share (null when nothing was compared)
pub(crate) fn share(k: usize, n: usize) -> Value {
    if n == 0 {
        Value::Null
    } else {
        json!(round(k as f64 / n as f64))
    }
}

/// a ratio of two measures (null when the second is zero)
pub(crate) fn ratio(a: f64, b: f64) -> Value {
    if b > 0.0 {
        json!(round(a / b))
    } else {
        Value::Null
    }
}

pub(crate) fn opt(v: Option<f64>) -> Value {
    v.map_or(Value::Null, |x| json!(round(x)))
}

pub(crate) fn quantile(v: &[f64], q: f64) -> Value {
    if v.is_empty() {
        return Value::Null;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    json!(round(s[((s.len() - 1) as f64 * q).round() as usize]))
}

pub(crate) fn median(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    Some(s[(s.len() - 1) / 2])
}

pub(crate) fn commonest(n: &BTreeMap<String, usize>) -> Option<(&String, usize)> {
    n.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(k, v)| (k, *v))
}

/// F1 of a precision and a recall (null when either is unknown)
pub(crate) fn f1(p: Option<f64>, r: Option<f64>) -> Option<f64> {
    match (p, r) {
        (Some(p), Some(r)) if p + r > 0.0 => Some(2.0 * p * r / (p + r)),
        (Some(_), Some(_)) => Some(0.0),
        _ => None,
    }
}

/// stated classes against the map's, with how the map got each value
#[derive(Default)]
pub(crate) struct Cat {
    pub(crate) stated: BTreeMap<String, usize>,
    conf: BTreeMap<String, BTreeMap<String, usize>>,
    how: BTreeMap<String, (usize, usize)>,
    right: usize,
}

impl Cat {
    pub(crate) fn add(&mut self, stated: &str, map: &str, how: &str) {
        let ok = stated == map;
        *self.stated.entry(stated.into()).or_default() += 1;
        *self.conf.entry(stated.into()).or_default().entry(map.into()).or_default() += 1;
        let e = self.how.entry(how.into()).or_default();
        e.0 += 1;
        e.1 += ok as usize;
        self.right += ok as usize;
    }
    pub(crate) fn n(&self) -> usize {
        self.stated.values().sum()
    }
    pub(crate) fn out(&self) -> Value {
        let n = self.n();
        let base = commonest(&self.stated);
        json!({
            "compared": n,
            "exact": share(self.right, n),
            "baseline": {
                "always": base.map(|b| b.0.clone()),
                "exact": share(base.map_or(0, |b| b.1), n),
            },
            "by_how": self.how.iter().map(|(k, (n, r))| (k.clone(), json!({"compared": n, "exact": share(*r, *n)}))).collect::<serde_json::Map<_, _>>(),
            "stated_to_map": self.conf,
        })
    }
}

/// stated numbers against the map's, with how the map got each value
#[derive(Default)]
pub(crate) struct Num {
    pub(crate) v: Vec<(f64, f64, String)>,
}

impl Num {
    pub(crate) fn add(&mut self, stated: f64, map: f64, how: &str) {
        self.v.push((stated, map, how.into()));
    }
    fn errors(v: &[&(f64, f64, String)]) -> Value {
        let abs: Vec<f64> = v.iter().map(|x| (x.1 - x.0).abs()).collect();
        let signed: Vec<f64> = v.iter().map(|x| x.1 - x.0).collect();
        json!({
            "compared": v.len(),
            "median_abs_error": quantile(&abs, 0.5),
            "p90_abs_error": quantile(&abs, crate::P90),
            "median_signed_error": quantile(&signed, 0.5),
        })
    }
    pub(crate) fn out(&self) -> Value {
        let all: Vec<&(f64, f64, String)> = self.v.iter().collect();
        let mut r = Self::errors(&all);
        let stated: Vec<f64> = self.v.iter().map(|x| x.0).collect();
        if let Some(m) = median(&stated) {
            let abs: Vec<f64> = stated.iter().map(|s| (m - s).abs()).collect();
            r["baseline"] = json!({"always": round(m), "median_abs_error": quantile(&abs, 0.5), "p90_abs_error": quantile(&abs, crate::P90)});
        }
        let mut hows: BTreeMap<&str, Vec<&(f64, f64, String)>> = BTreeMap::new();
        for x in &self.v {
            hows.entry(x.2.as_str()).or_default().push(x);
        }
        r["by_how"] = hows.iter().map(|(k, v)| (k.to_string(), Self::errors(v))).collect::<serde_json::Map<_, _>>().into();
        r
    }
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn baselines_sit_beside_the_scores() {
        map::defs::init(&map::defs::test_root());
        let mut c = Cat::default();
        for (s, m) in [("2", "2"), ("2", "3"), ("2", "2"), ("3", "2")] {
            c.add(s, m, "x");
        }
        let o = c.out();
        assert_eq!(o["exact"], json!(0.5));
        assert_eq!(o["baseline"]["always"], json!("2"));
        assert_eq!(o["baseline"]["exact"], json!(0.75));
        let mut n = Num::default();
        for (s, m) in [(10.0, 11.0), (12.0, 12.0), (20.0, 14.0)] {
            n.add(s, m, "x");
        }
        let o = n.out();
        assert_eq!(o["median_abs_error"], json!(1.0));
        assert_eq!(o["median_signed_error"], json!(0.0));
        assert_eq!(o["baseline"]["always"], json!(12.0));
        assert_eq!(o["baseline"]["median_abs_error"], json!(2.0));
        assert_eq!(f1(Some(0.5), Some(1.0)).map(|x| (x * 3.0).round()), Some(2.0));
    }
}
