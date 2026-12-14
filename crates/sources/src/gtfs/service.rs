//! Headways at the place's stops from one GTFS feed's tables (GTFS Schedule reference,
//! https://gtfs.org/schedule/reference/): the stops near the place (stops.txt), their departures
//! (stop_times.txt) with each trip's route and service (trips.txt, routes.txt), the service day
//! measured (the date of calendar.txt / calendar_dates.txt with the most departures at these
//! stops, `defs/transit.toml`), and per stop the departures in each period of that day.

use super::csv::{at, Table};
use anyhow::{Context, Result};
use jiff::civil::Date;
use map::units::MIN_PER_HOUR;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Period {
    pub name: String,
    pub from_h: f64,
    pub to_h: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitDef {
    pub max_days: i64,
    pub period: Vec<Period>,
}

/// the calendar.txt columns of the days of the week, Monday first (GTFS reference, calendar.txt)
const WEEKDAYS: &[&str] = &["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
/// calendar_dates.txt exception_type: service added, service removed on the date
const ADDED: &str = "1";
const REMOVED: &str = "2";

/// a GTFS date (YYYYMMDD)
fn date(s: &str) -> Option<Date> {
    Date::strptime("%Y%m%d", s.trim()).ok()
}

/// a GTFS time (H:MM:SS, hours may pass 24) in seconds of the service day
fn secs(s: &str) -> Option<f64> {
    let mut it = s.trim().split(':').map(|x| x.parse::<f64>().ok());
    let (h, m, s) = (it.next()??, it.next()??, it.next()??);
    Some((h * MIN_PER_HOUR + m) * MIN_PER_HOUR + s)
}

/// the feed's tables by file name
pub type Files = BTreeMap<String, String>;

/// one stop near the place: id, name, position (degrees)
pub struct Stop {
    pub id: String,
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

/// the stops for which `near(lat, lon)` holds
pub fn stops(files: &Files, near: &dyn Fn(f64, f64) -> bool) -> Result<Vec<Stop>> {
    let t = Table::new(files.get("stops.txt").context("no stops.txt")?)?;
    let (id, name, la, lo) = (t.need("stop_id")?, t.col("stop_name"), t.need("stop_lat")?, t.need("stop_lon")?);
    let kind = t.col("location_type");
    let mut out = vec![];
    for r in t {
        // stops and platforms (location_type empty or 0); stations, entrances and nodes have no departures
        if kind.is_some_and(|k| !matches!(at(&r, k), "" | "0")) {
            continue;
        }
        let (Ok(lat), Ok(lon)) = (at(&r, la).parse::<f64>(), at(&r, lo).parse::<f64>()) else { continue };
        if near(lat, lon) {
            out.push(Stop { id: at(&r, id).to_string(), name: name.map(|n| at(&r, n).to_string()).unwrap_or_default(), lat, lon });
        }
    }
    Ok(out)
}

/// the services running on each date: (date, services)
fn service_days(files: &Files, max_days: i64) -> Result<BTreeMap<Date, BTreeSet<String>>> {
    let mut days: BTreeMap<Date, BTreeSet<String>> = BTreeMap::new();
    if let Some(cal) = files.get("calendar.txt") {
        let t = Table::new(cal)?;
        let (sid, st, en) = (t.need("service_id")?, t.need("start_date")?, t.need("end_date")?);
        let wd: Vec<usize> = WEEKDAYS.iter().map(|d| t.need(d)).collect::<Result<_>>()?;
        for r in t {
            let (Some(a), Some(b)) = (date(at(&r, st)), date(at(&r, en))) else { continue };
            let mut d = a;
            let mut n = 0;
            while d <= b && n < max_days {
                if at(&r, wd[d.weekday().to_monday_zero_offset() as usize]) == ADDED {
                    days.entry(d).or_default().insert(at(&r, sid).to_string());
                }
                d = d.tomorrow()?;
                n += 1;
            }
        }
    }
    if let Some(cd) = files.get("calendar_dates.txt") {
        let t = Table::new(cd)?;
        let (sid, dt, ex) = (t.need("service_id")?, t.need("date")?, t.need("exception_type")?);
        for r in t {
            let Some(d) = date(at(&r, dt)) else { continue };
            let e = days.entry(d).or_default();
            match at(&r, ex) {
                ADDED => e.insert(at(&r, sid).to_string()),
                REMOVED => e.remove(at(&r, sid)),
                _ => false,
            };
        }
    }
    Ok(days)
}

/// per stop near the place, its fields for the manifest's rules: stop_id, stop_name, routes (the
/// route names with departures that day), route_type (the most frequent), departures (that day),
/// headway_s (period -> seconds between departures, for periods with any), service_date
pub fn headways(files: &Files, near: &[Stop], d: &TransitDef) -> Result<Vec<(usize, BTreeMap<String, Value>)>> {
    let idx: HashMap<&str, usize> = near.iter().enumerate().map(|(i, s)| (s.id.as_str(), i)).collect();
    let t = Table::new(files.get("stop_times.txt").context("no stop_times.txt")?)?;
    let (tid, sid, dep, arr) = (t.need("trip_id")?, t.need("stop_id")?, t.col("departure_time"), t.col("arrival_time"));
    let mut deps: Vec<(usize, String, f64)> = vec![];
    for r in t {
        let Some(&i) = idx.get(at(&r, sid)) else { continue };
        let tm = dep.and_then(|c| secs(at(&r, c))).or_else(|| arr.and_then(|c| secs(at(&r, c))));
        if let Some(x) = tm {
            deps.push((i, at(&r, tid).to_string(), x));
        }
    }
    let wanted: BTreeSet<&str> = deps.iter().map(|x| x.1.as_str()).collect();
    let t = Table::new(files.get("trips.txt").context("no trips.txt")?)?;
    let (ttid, rid, svc) = (t.need("trip_id")?, t.need("route_id")?, t.need("service_id")?);
    let trips: HashMap<String, (String, String)> = t.filter(|r| wanted.contains(at(r, ttid))).map(|r| (at(&r, ttid).to_string(), (at(&r, rid).to_string(), at(&r, svc).to_string()))).collect();
    let t = Table::new(files.get("routes.txt").context("no routes.txt")?)?;
    let (rrid, short, long, rtype) = (t.need("route_id")?, t.col("route_short_name"), t.col("route_long_name"), t.need("route_type")?);
    let routes: HashMap<String, (String, String)> = t
        .map(|r| {
            let name = short.map(|c| at(&r, c)).filter(|s| !s.is_empty()).or_else(|| long.map(|c| at(&r, c))).unwrap_or("").to_string();
            (at(&r, rrid).to_string(), (name, at(&r, rtype).to_string()))
        })
        .collect();
    let mut per_service: HashMap<&str, usize> = HashMap::new();
    for (_, trip, _) in &deps {
        if let Some((_, s)) = trips.get(trip) {
            *per_service.entry(s.as_str()).or_default() += 1;
        }
    }
    let days = service_days(files, d.max_days)?;
    let best = days.iter().map(|(day, ss)| (ss.iter().map(|s| per_service.get(s.as_str()).copied().unwrap_or(0)).sum::<usize>(), *day)).filter(|(n, _)| *n > 0).max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let Some((_, day)) = best else { return Ok(vec![]) };
    let running = &days[&day];
    let s_per_h = MIN_PER_HOUR * MIN_PER_HOUR;
    let mut by_stop: BTreeMap<usize, Vec<(f64, &str, &str)>> = BTreeMap::new();
    for (i, trip, x) in &deps {
        let Some((r, s)) = trips.get(trip) else { continue };
        if !running.contains(s) {
            continue;
        }
        let (name, ty) = routes.get(r).map(|(n, t)| (n.as_str(), t.as_str())).unwrap_or(("", ""));
        by_stop.entry(*i).or_default().push((*x, name, ty));
    }
    let mut out = vec![];
    for (i, v) in by_stop {
        let mut f = BTreeMap::new();
        let names: BTreeSet<&str> = v.iter().map(|x| x.1).filter(|n| !n.is_empty()).collect();
        let mut types: BTreeMap<&str, usize> = BTreeMap::new();
        for x in &v {
            *types.entry(x.2).or_default() += 1;
        }
        let mut hw = serde_json::Map::new();
        for p in &d.period {
            let n = v.iter().filter(|x| x.0 >= p.from_h * s_per_h && x.0 < p.to_h * s_per_h).count();
            if n > 0 {
                hw.insert(p.name.clone(), json!(((p.to_h - p.from_h) * s_per_h / n as f64).round()));
            }
        }
        f.insert("stop_id".into(), json!(near[i].id));
        f.insert("stop_name".into(), json!(near[i].name));
        f.insert("routes".into(), json!(names));
        if let Some((ty, _)) = types.iter().max_by_key(|(_, n)| **n) {
            f.insert("route_type".into(), json!(ty));
        }
        f.insert("departures".into(), json!(v.len()));
        f.insert("headway_s".into(), Value::Object(hw));
        f.insert("service_date".into(), json!(day.to_string()));
        out.push((i, f));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a small recorded feed (COTA, Columbus: three stops near Clintonville, their trips and
    /// calendar, trimmed): the busiest service day is chosen, and headways per period follow
    #[test]
    fn headways_on_the_busiest_day() {
        map::defs::init(&map::defs::test_root());
        let d: TransitDef = map::defs::load("transit").unwrap();
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/gtfs_sample");
        let files: Files = ["stops.txt", "routes.txt", "trips.txt", "stop_times.txt", "calendar.txt", "calendar_dates.txt"]
            .iter()
            .filter_map(|f| Some((f.to_string(), std::fs::read_to_string(format!("{dir}/{f}")).ok()?)))
            .collect();
        let near = stops(&files, &|_, _| true).unwrap();
        assert!(!near.is_empty());
        let got = headways(&files, &near, &d).unwrap();
        assert!(!got.is_empty());
        let (_, f) = &got[0];
        assert!(f["departures"].as_u64().unwrap() > 0);
        assert!(f["headway_s"].as_object().unwrap().values().all(|h| h.as_f64().unwrap() > 0.0));
        assert_eq!(secs("25:01:30"), Some(90090.0));
        assert_eq!(date("20261213").map(|d| d.to_string()), Some("2026-12-13".to_string()));
    }
}
