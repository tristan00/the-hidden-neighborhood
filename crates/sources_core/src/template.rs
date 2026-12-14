//! URL and name templates filled from a record's or a tile's values.

use anyhow::{bail, Context, Result};
use serde_json::Value;

/// a template: `{v}` is the value `v`, `{v/1000}` its quotient by 1000 rounded down, `{v%100}`
/// the remainder, `{v:03}` zero-padded to 3 digits (in that order, each optional); filters after
/// `|`: `year` (the year of an epoch-milliseconds number or of an ISO date), `lower` (lower case)
/// and `after:X` (the text after the last X). A value the template names that is missing is an error.
pub fn fill(t: &str, get: &dyn Fn(&str) -> Option<Value>) -> Result<String> {
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let j = rest[i..].find('}').with_context(|| format!("unclosed {{ in {t}"))? + i;
        out.push_str(&field(&rest[i + 1..j], get).with_context(|| format!("template {t}"))?);
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn field(spec: &str, get: &dyn Fn(&str) -> Option<Value>) -> Result<String> {
    let mut filters = spec.split('|');
    let head = filters.next().unwrap_or("");
    let (head, pad) = match head.split_once(':') {
        Some((h, p)) => (h, Some(p.parse::<usize>().with_context(|| format!("width {p}"))?)),
        None => (head, None),
    };
    let (head, modulo) = match head.split_once('%') {
        Some((h, m)) => (h, Some(m.parse::<f64>().with_context(|| format!("modulus {m}"))?)),
        None => (head, None),
    };
    let (name, div) = match head.split_once('/') {
        Some((h, d)) => (h, Some(d.parse::<f64>().with_context(|| format!("divisor {d}"))?)),
        None => (head, None),
    };
    let v = get(name).with_context(|| format!("no value {name}"))?;
    let mut text = match &v {
        Value::String(s) => s.clone(),
        Value::Number(x) => x.to_string(),
        _ => bail!("{name} is {v}, not a value"),
    };
    if div.is_some() || modulo.is_some() {
        let mut x: f64 = text.parse().with_context(|| format!("{name} = {text} is not a number"))?;
        if let Some(d) = div {
            x = (x / d).floor();
        }
        if let Some(m) = modulo {
            x = x.rem_euclid(m);
        }
        text = format!("{x:.0}");
    }
    for f in filters {
        text = match f.split_once(':') {
            None if f == "year" => match text.parse::<f64>() {
                // epoch milliseconds: days since 1970-01-01 to a civil year (Hinnant's algorithm)
                Ok(ms) => map::calendar::civil_year((ms / map::units::MS_PER_DAY).floor() as i64).to_string(),
                Err(_) => text.get(..4).with_context(|| format!("{name} = {text} has no year"))?.to_string(),
            },
            None if f == "lower" => text.to_lowercase(),
            Some(("after", sep)) => text.rsplit(sep).next().unwrap_or("").to_string(),
            _ => bail!("unknown filter {f}"),
        };
    }
    if let Some(w) = pad {
        text = format!("{text:0>w$}");
    }
    Ok(text)
}
