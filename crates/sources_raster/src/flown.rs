use anyhow::{bail, Context, Result};
use map::proj::{merc, Proj};
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::Manifest;
use sources_core::net;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Flown {
    #[serde(default)]
    pub stated: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub box_m: f64,
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub order: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub y: i64,
    pub m: Option<u32>,
    pub d: Option<u32>,
}

impl std::fmt::Display for Day {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.m, self.d) {
            (Some(m), Some(d)) => write!(f, "{:04}-{m:02}-{d:02}", self.y),
            _ => write!(f, "{:04}", self.y),
        }
    }
}

pub fn from_days(days: i64) -> Day {
    let y = map::calendar::civil_year(days);
    let start: i64 = if y >= EPOCH_YEAR { (EPOCH_YEAR..y).map(|k| map::calendar::year_days(k) as i64).sum() } else { -(y..EPOCH_YEAR).map(|k| map::calendar::year_days(k) as i64).sum::<i64>() };
    let mut left = days - start;
    let mut m = 1;
    for len in map::calendar::month_days(y) {
        if left < len as i64 {
            break;
        }
        left -= len as i64;
        m += 1;
    }
    Day { y, m: Some(m), d: Some(left as u32 + 1) }
}

const EPOCH_YEAR: i64 = 1970;

fn digit_runs(s: &str) -> Vec<(i64, usize)> {
    let mut out = vec![];
    let mut cur = String::new();
    for c in s.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() {
            cur.push(c);
        } else if !cur.is_empty() {
            out.push((cur.parse().unwrap_or(0), cur.len()));
            cur.clear();
        }
    }
    out
}

pub fn parse(v: &Value, order: &str) -> Option<Day> {
    let text = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let runs = digit_runs(&text);
    let ok = |y: i64, m: i64, d: i64| m >= 1 && d >= 1 && map::calendar::month_days(y).get((m - 1) as usize).is_some_and(|len| d <= *len as i64);
    match order {
        "epoch_ms" => text.trim().parse::<f64>().ok().map(|ms| from_days((ms / map::units::MS_PER_DAY).floor() as i64)),
        "year" => runs.iter().find(|r| r.1 == YEAR_DIGITS).map(|r| Day { y: r.0, m: None, d: None }),
        "dmy" => match runs.as_slice() {
            [(d, _), (m, _), (y, YEAR_DIGITS), ..] if ok(*y, *m, *d) => Some(Day { y: *y, m: Some(*m as u32), d: Some(*d as u32) }),
            _ => None,
        },
        "ymd" => match runs.as_slice() {
            [(y, YEAR_DIGITS), (m, _), (d, _), ..] if ok(*y, *m, *d) => Some(Day { y: *y, m: Some(*m as u32), d: Some(*d as u32) }),
            _ => None,
        },
        _ => None,
    }
}

const YEAR_DIGITS: usize = 4;

pub fn values(answer: &[u8], field: &str) -> Vec<Value> {
    if let Ok(j) = serde_json::from_slice::<Value>(answer) {
        let mut out = vec![];
        let mut stack = vec![&j];
        while let Some(v) = stack.pop() {
            match v {
                Value::Object(o) => {
                    if let Some(x) = o.get(field) {
                        out.push(x.clone());
                    }
                    stack.extend(o.values());
                }
                Value::Array(a) => stack.extend(a.iter()),
                _ => {}
            }
        }
        return out;
    }
    let text = String::from_utf8_lossy(answer);
    let mut out = vec![];
    let mut rest: &str = &text;
    while let Some(i) = rest.find(field) {
        let before = rest[..i].chars().next_back();
        let after = rest[i + field.len()..].trim_start();
        rest = &rest[i + field.len()..];
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let Some(v) = after.strip_prefix('=').or_else(|| after.strip_prefix(':')) else { continue };
        let v = v.trim_start().trim_start_matches(['\'', '"']);
        let end = v.find(['\'', '"', '$', '\r', '\n', '<', ',']).unwrap_or(v.len());
        out.push(Value::String(v[..end].trim().to_string()));
    }
    out
}

pub fn note(days: &[Day]) -> Option<String> {
    let newest = days.iter().max()?;
    let earliest = days.iter().min()?;
    Some(if earliest == newest { format!("flown={newest}") } else { format!("flown={newest} flown_earliest={earliest}") })
}

pub fn read(m: &Manifest, f: &Flown, proj: &Proj) -> Result<String> {
    if let Some(s) = &f.stated {
        let d = parse(&Value::String(s.clone()), &f.order).with_context(|| format!("{}: stated date {s} is not {}", m.id, f.order))?;
        return Ok(format!("flown={d} (stated by the publisher)"));
    }
    let Some(tpl) = &f.url else { bail!("{}: flown needs a url or a stated date", m.id) };
    let (lat, lon) = (proj.lat0, proj.lon0);
    let (x, y) = merc(lat, lon);
    let h = f.box_m / lat.to_radians().cos();
    let num = |v: f64| Some(Value::String(format!("{v}")));
    let url = sources_core::template::fill(tpl, &|k: &str| match k {
        "lat" => num(lat),
        "lon" => num(lon),
        "x" => num(x),
        "y" => num(y),
        "minx" => num(x - h),
        "miny" => num(y - h),
        "maxx" => num(x + h),
        "maxy" => num(y + h),
        _ => None,
    })?;
    let path = net::cache_root().join(&m.id).join("flown").join(net::hash8(&url));
    let (b, _) = net::cached_bytes(&path, || net::get(&url).with_context(|| format!("{}: flight date from {url}", m.id)))?;
    let days: Vec<Day> = values(&b, &f.field).iter().filter_map(|v| parse(v, &f.order)).collect();
    Ok(note(&days).unwrap_or_else(|| format!("flown=unknown (no {} in the metadata here: {})", f.field, net::excerpt(&b))))
}
