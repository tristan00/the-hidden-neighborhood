//! A value in a body table: a number, or a sum of products of numbers and named proportions
//! ("leg*0.538", "1 - head*1.4"), so one template serves every body of its plan and the
//! proportions come from the kind's row.

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

pub type Params = BTreeMap<String, f64>;

#[derive(Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum Term {
    Num(f64),
    Expr(String),
}

impl Default for Term {
    fn default() -> Term {
        Term::Num(0.0)
    }
}

pub type T3 = [Term; 3];

impl Term {
    pub fn eval(&self, p: &Params) -> Result<f64> {
        match self {
            Term::Num(v) => Ok(*v),
            Term::Expr(s) => expr(s, p).with_context(|| format!("in the term {s:?}")),
        }
    }
}

pub fn eval3(t: &T3, p: &Params) -> Result<[f64; 3]> {
    Ok([t[0].eval(p)?, t[1].eval(p)?, t[2].eval(p)?])
}

fn expr(s: &str, p: &Params) -> Result<f64> {
    let mut total = 0.0;
    let mut sign = 1.0;
    let mut term = String::new();
    let mut flush = |term: &mut String, sign: f64| -> Result<()> {
        let t = term.trim();
        if t.is_empty() {
            bail!("an empty term");
        }
        let mut v = 1.0;
        for f in t.split('*') {
            let f = f.trim();
            v *= match f.parse::<f64>() {
                Ok(n) => n,
                Err(_) => *p.get(f).with_context(|| format!("no proportion named {f:?}"))?,
            };
        }
        total += sign * v;
        term.clear();
        Ok(())
    };
    for (i, c) in s.char_indices() {
        // a sign starts a new term unless it begins the expression or follows an exponent
        let after_exp = s[..i].ends_with(['e', 'E']) && s[..i].trim_end_matches(['e', 'E']).chars().last().is_some_and(|d| d.is_ascii_digit());
        if (c == '+' || c == '-') && !term.trim().is_empty() && !after_exp {
            flush(&mut term, sign)?;
            sign = if c == '-' { -1.0 } else { 1.0 };
        } else if (c == '+' || c == '-') && term.trim().is_empty() {
            sign *= if c == '-' { -1.0 } else { 1.0 };
        } else {
            term.push(c);
        }
    }
    flush(&mut term, sign)?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_of_products() {
        let p: Params = [("leg".to_string(), 0.5), ("head".to_string(), 0.1)].into_iter().collect();
        let e = |s: &str| Term::Expr(s.into()).eval(&p).unwrap();
        assert!((e("leg*0.5") - 0.25).abs() < 1e-12);
        assert!((e("1 - head*2") - 0.8).abs() < 1e-12);
        assert!((e("-leg + head") + 0.4).abs() < 1e-12);
        assert!((e("1e-1*leg") - 0.05).abs() < 1e-12);
        assert!(Term::Expr("nope".into()).eval(&p).is_err());
    }
}
