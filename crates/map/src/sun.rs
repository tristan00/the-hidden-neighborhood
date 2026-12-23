use crate::calendar::{month_days, year_days};
use crate::defs;
use crate::units::{DEG_HALF_TURN, DEG_RIGHT, DEG_TURN, HOURS_PER_DAY, MIN_PER_HOUR, NOON_HOUR};
use serde::Deserialize;
use std::f64::consts::PI;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    eqtime_scale: f64,
    eqtime: [f64; 5],
    decl: [f64; 7],
}

static D: OnceLock<Def> = OnceLock::new();

const MIN_PER_DAY: f64 = HOURS_PER_DAY * MIN_PER_HOUR;

pub fn parse_utc(s: &str) -> Option<(i64, u32, f64)> {
    parse_zoned(s).map(|(y, doy, minutes, _)| (y, doy, minutes))
}

pub fn parse_zoned(s: &str) -> Option<(i64, u32, f64, f64)> {
    let s = s.trim();
    let (date, time) = s.split_once([' ', 'T'])?;
    let mut d = date.split('-');
    let (y, m, day): (i64, u32, u32) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    let time = time.trim_end_matches('Z');
    let (time, offset_min) = match time.rfind(['+', '-']) {
        Some(i) => {
            let o = time[i + 1..].replace(':', "");
            let (oh, om): (f64, f64) = (o.get(..2)?.parse().ok()?, o.get(2..).filter(|x| !x.is_empty()).unwrap_or("0").parse().ok()?);
            (&time[..i], if &time[i..i + 1] == "-" { -(oh * MIN_PER_HOUR + om) } else { oh * MIN_PER_HOUR + om })
        }
        None => (time, 0.0),
    };
    let mut t = time.split(':');
    let (h, mi, sec): (f64, f64, f64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next().unwrap_or("0").parse().ok()?);
    let month_days = month_days(y);
    if !(1..=month_days.len() as u32).contains(&m) || day == 0 || day > month_days[m as usize - 1] {
        return None;
    }
    let doy = month_days[..m as usize - 1].iter().sum::<u32>() + day;
    Some((y, doy, h * MIN_PER_HOUR + mi + sec / MIN_PER_HOUR - offset_min, offset_min))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunAt {
    pub elevation: f64,
    pub azimuth: f64,
}

pub fn elevation(utc: &str, lat: f64, lon: f64) -> Option<f64> {
    position(utc, lat, lon).map(|s| s.elevation)
}

pub fn position(utc: &str, lat: f64, lon: f64) -> Option<SunAt> {
    let (y, doy, minutes) = parse_utc(utc)?;
    Some(at(y, doy, minutes, lat, lon))
}

pub fn at(y: i64, doy: u32, minutes: f64, lat: f64, lon: f64) -> SunAt {
    let d = defs::once(&D, "sun");
    let days = year_days(y) as f64;
    let g = 2.0 * PI / days * (doy as f64 - 1.0 + (minutes / MIN_PER_HOUR - NOON_HOUR) / HOURS_PER_DAY);
    let e = &d.eqtime;
    let eqtime = d.eqtime_scale * (e[0] + e[1] * g.cos() + e[2] * g.sin() + e[3] * (2.0 * g).cos() + e[4] * (2.0 * g).sin());
    let c = &d.decl;
    let decl = c[0] + c[1] * g.cos() + c[2] * g.sin() + c[3] * (2.0 * g).cos() + c[4] * (2.0 * g).sin() + c[5] * (3.0 * g).cos() + c[6] * (3.0 * g).sin();
    let solar = minutes + eqtime + lon * MIN_PER_DAY / DEG_TURN;
    let hour_angle = (solar / MIN_PER_DAY * DEG_TURN - DEG_HALF_TURN).to_radians();
    let lat = lat.to_radians();
    let cos_zenith = (lat.sin() * decl.sin() + lat.cos() * decl.cos() * hour_angle.cos()).clamp(-1.0, 1.0);
    let from_south = hour_angle.sin().atan2(hour_angle.cos() * lat.sin() - decl.tan() * lat.cos());
    SunAt { elevation: DEG_RIGHT - cos_zenith.acos().to_degrees(), azimuth: (from_south.to_degrees() + DEG_HALF_TURN).rem_euclid(DEG_TURN) }
}
