//! Opening hours in the OSM `opening_hours` syntax (wiki Key:opening_hours/specification): the
//! subset shops use - "24/7", rules separated by ";", weekday ranges that may wrap ("Fr-Mo"), day
//! lists ("Mo,We"), several time spans ("08:00-12:00,14:00-18:00"), spans past midnight
//! ("22:00-02:00"), "off". Public and school holiday rules (PH, SH) are skipped. A later rule for a
//! day replaces an earlier one, as the specification says.

use map::units::{HOURS_PER_DAY, MIN_PER_HOUR};

pub const DAYS: &[&str] = &["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

/// spans (start, end hours, end may exceed 24) open on each ISO weekday (index 0 = Monday)
pub type Week = Vec<Vec<(f64, f64)>>;

fn hm(s: &str) -> Option<f64> {
    let (h, m) = s.trim().split_once(':')?;
    Some(h.parse::<f64>().ok()? + m.parse::<f64>().ok()? / MIN_PER_HOUR)
}

fn days(s: &str) -> Option<Vec<usize>> {
    let mut out = vec![];
    for part in s.split(',') {
        let part = part.trim();
        if let Some((a, b)) = part.split_once('-') {
            let (a, b) = (DAYS.iter().position(|d| *d == a.trim())?, DAYS.iter().position(|d| *d == b.trim())?);
            let mut d = a;
            loop {
                out.push(d);
                if d == b {
                    break;
                }
                d = (d + 1) % DAYS.len();
            }
        } else {
            out.push(DAYS.iter().position(|d| *d == part)?);
        }
    }
    Some(out)
}

/// the week a value describes; None when it is not in the subset read here
pub fn parse(v: &str) -> Option<Week> {
    let mut week: Week = vec![vec![]; DAYS.len()];
    let v = v.trim();
    if v == "24/7" {
        for d in week.iter_mut() {
            d.push((0.0, HOURS_PER_DAY));
        }
        return Some(week);
    }
    for rule in v.split(';').map(str::trim).filter(|r| !r.is_empty()) {
        if rule.starts_with("PH") || rule.starts_with("SH") {
            continue;
        }
        let (ds, ts) = match rule.split_once(' ') {
            Some((a, b)) if a.chars().next().is_some_and(|c| c.is_ascii_uppercase()) => (days(a)?, b.trim()),
            _ => ((0..DAYS.len()).collect(), rule),
        };
        let spans: Vec<(f64, f64)> = if ts == "off" || ts == "closed" {
            vec![]
        } else {
            ts.split(',')
                .map(|t| {
                    let (a, b) = t.split_once('-')?;
                    let (a, mut b) = (hm(a)?, hm(b)?);
                    if b <= a {
                        b += HOURS_PER_DAY;
                    }
                    Some((a, b))
                })
                .collect::<Option<Vec<_>>>()?
        };
        for d in ds {
            week[d] = spans.clone();
        }
    }
    Some(week)
}

/// open on ISO weekday `day` (1 Monday .. 7 Sunday) at `hour`: a span from the day before that runs
/// past midnight counts
pub fn open_at(w: &Week, day: u32, hour: f64) -> bool {
    let i = (day as usize + DAYS.len() - 1) % DAYS.len();
    let prev = (i + DAYS.len() - 1) % DAYS.len();
    w[i].iter().any(|(a, b)| hour >= *a && hour < *b) || w[prev].iter().any(|(_, b)| *b > HOURS_PER_DAY && hour < b - HOURS_PER_DAY)
}
