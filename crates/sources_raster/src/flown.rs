//! When an image was flown, read from the publisher's metadata at the place: a WMS GetFeatureInfo
//! on a tile-index layer (`Bildflugdatum = '07.03.2025'`), a JSON identify or query
//! (`"datenstand": "2025"`, `"acquisition_date": 1684627200000`), or a date the publisher states
//! for the whole layer. The date goes into the ledger note in a parseable form, `flown=YYYY-MM-DD`
//! (or `flown=YYYY` where only the year is published), with `flown_earliest=` when the image over
//! the place was flown on several days: builder imagery must be dated to be kept apart from the
//! verification photos (D4).

use anyhow::{bail, Context, Result};
use map::proj::{merc, Proj};
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::Manifest;
use sources_core::net;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Flown {
    /// the date the publisher states for the whole layer (item description, product page), when no
    /// service gives one per place
    #[serde(default)]
    pub stated: Option<String>,
    /// a metadata request: {lat} {lon} (the place's centre), {x} {y} (its EPSG:3857 metres) and
    /// {minx} {miny} {maxx} {maxy} (an EPSG:3857 box of `box_m` around it)
    #[serde(default)]
    pub url: Option<String>,
    /// half-size of the box asked about, ground metres
    #[serde(default)]
    pub box_m: f64,
    /// the field holding the date; every occurrence in the answer is read
    #[serde(default)]
    pub field: String,
    /// how the value is written: "dmy" (07.03.2025, 19-08-2025), "ymd" (2024-08-14, 2024-10-19
    /// 08:06), "year" (2025) or "epoch_ms" (ArcGIS dates)
    #[serde(default)]
    pub order: String,
}

/// a calendar date; day and month absent where only the year is published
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

/// the civil date of a day counted from 1970-01-01 (days before it are not image dates)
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

/// the year Unix time counts from (POSIX.1-2017, 4.16)
const EPOCH_YEAR: i64 = 1970;

/// the runs of digits in a text, as numbers with their digit counts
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

/// a value written in `order` read as a date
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

/// digits of a year written in full (ISO 8601-1, 5.2.2.1)
const YEAR_DIGITS: usize = 4;

/// every value of `field` in an answer: in JSON, the field anywhere in the tree; in text, each
/// `field = value`, `field: value` or `field=value` (quotes stripped)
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
        // the whole name, not the end of a longer one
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

/// the note for a set of dates: the newest, and the earliest when it differs
pub fn note(days: &[Day]) -> Option<String> {
    let newest = days.iter().max()?;
    let earliest = days.iter().min()?;
    Some(if earliest == newest { format!("flown={newest}") } else { format!("flown={newest} flown_earliest={earliest}") })
}

/// the flight date at the place, as a ledger note
pub fn read(m: &Manifest, f: &Flown, proj: &Proj) -> Result<String> {
    if let Some(s) = &f.stated {
        let d = parse(&Value::String(s.clone()), &f.order).with_context(|| format!("{}: stated date {s} is not {}", m.id, f.order))?;
        return Ok(format!("flown={d} (stated by the publisher)"));
    }
    let Some(tpl) = &f.url else { bail!("{}: flown needs a url or a stated date", m.id) };
    let (lat, lon) = (proj.lat0, proj.lon0);
    let (x, y) = merc(lat, lon);
    // Mercator metres per ground metre here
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

#[cfg(test)]
mod tests {
    use super::*;

    /// recorded answers: NRW's GetFeatureInfo (text), Hessen's (text, day-month-year with dashes),
    /// Thuringia's ($#$-separated), swisstopo's identify (JSON, a year) and the USGS NAIP raster
    /// catalogue (JSON, epoch milliseconds)
    #[test]
    fn dates_from_metadata_answers() {
        let nrw = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/flown_nrw.txt")).unwrap();
        let d: Vec<Day> = values(&nrw, "Bildflugdatum").iter().filter_map(|v| parse(v, "dmy")).collect();
        assert_eq!(note(&d).unwrap(), "flown=2025-03-07");
        let he = b"Layer 'he_dop_rgb_info'\n    flugjahr = '2025'\n    bildflug = '19-08-2025'\n";
        assert_eq!(note(&values(he, "bildflug").iter().filter_map(|v| parse(v, "dmy")).collect::<Vec<_>>()).unwrap(), "flown=2025-08-19");
        let th = b"_featuremember_$#$Name=32_642_5649$#$Erstellung=01.05.2024$#$Publikation=2024-10";
        assert_eq!(parse(&values(th, "Erstellung")[0], "dmy").unwrap().to_string(), "2024-05-01");
        let ch = br#"{"results": [{"attributes": {"datenstand": "2025", "resolution": "10 cm"}}]}"#;
        assert_eq!(note(&values(ch, "datenstand").iter().filter_map(|v| parse(v, "year")).collect::<Vec<_>>()).unwrap(), "flown=2025");
        let naip = br#"{"features": [{"attributes": {"acquisition_date": 1684627200000}}, {"attributes": {"acquisition_date": 1685836800000}}]}"#;
        let d: Vec<Day> = values(naip, "acquisition_date").iter().filter_map(|v| parse(v, "epoch_ms")).collect();
        assert_eq!(note(&d).unwrap(), "flown=2023-06-04 flown_earliest=2023-05-21");
        // a longer name ending in the field is not the field; an impossible date is not read
        assert!(values(b"xBildflugdatum = '01.01.2020'", "Bildflugdatum").is_empty());
        assert!(parse(&Value::String("31.02.2024".into()), "dmy").is_none());
    }

    #[test]
    fn civil_dates_from_day_counts() {
        assert_eq!(from_days(0).to_string(), "1970-01-01");
        // 2024 is a leap year: 29 February exists, 1 March follows it
        assert_eq!(from_days(19_782).to_string(), "2024-02-29");
        assert_eq!(from_days(19_783).to_string(), "2024-03-01");
        assert_eq!(from_days(-1).to_string(), "1969-12-31");
    }
}
