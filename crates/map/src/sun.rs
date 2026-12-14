//! The sun's elevation at a UTC time and place (coefficients in `defs/sun.toml`).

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

/// "YYYY-MM-DD hh:mm:ss[.fff]" (or with a T) -> (year, day of year from 1, minutes since midnight)
pub fn parse_utc(s: &str) -> Option<(i64, u32, f64)> {
    let s = s.trim();
    let (date, time) = s.split_once([' ', 'T'])?;
    let mut d = date.split('-');
    let (y, m, day): (i64, u32, u32) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    // a stated UTC offset ("+02:00", "-0500") is taken off to give UTC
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
    // an offset that crosses midnight moves the minute outside 0..1440; the sun position
    // only needs the day of year to within a day
    Some((y, doy, h * MIN_PER_HOUR + mi + sec / MIN_PER_HOUR - offset_min))
}

/// degrees above the horizon (negative below) at `utc` ("YYYY-MM-DD hh:mm:ss") seen from lat, lon (degrees)
pub fn elevation(utc: &str, lat: f64, lon: f64) -> Option<f64> {
    let d = defs::once(&D, "sun");
    let (y, doy, minutes) = parse_utc(utc)?;
    let days = year_days(y) as f64;
    let g = 2.0 * PI / days * (doy as f64 - 1.0 + (minutes / MIN_PER_HOUR - NOON_HOUR) / HOURS_PER_DAY);
    let e = &d.eqtime;
    let eqtime = d.eqtime_scale * (e[0] + e[1] * g.cos() + e[2] * g.sin() + e[3] * (2.0 * g).cos() + e[4] * (2.0 * g).sin());
    let c = &d.decl;
    let decl = c[0] + c[1] * g.cos() + c[2] * g.sin() + c[3] * (2.0 * g).cos() + c[4] * (2.0 * g).sin() + c[5] * (3.0 * g).cos() + c[6] * (3.0 * g).sin();
    // true solar time: the earth turns 360 degrees of longitude a day
    let solar = minutes + eqtime + lon * MIN_PER_DAY / DEG_TURN;
    let hour_angle = (solar / MIN_PER_DAY * DEG_TURN - DEG_HALF_TURN).to_radians();
    let lat = lat.to_radians();
    let cos_zenith = (lat.sin() * decl.sin() + lat.cos() * decl.cos() * hour_angle.cos()).clamp(-1.0, 1.0);
    Some(DEG_RIGHT - cos_zenith.acos().to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noon_and_midnight() {
        defs::init(&defs::test_root());
        // Raleigh at the June solstice: local solar noon is near 17:20 UTC, the sun about 77.6 degrees up
        let noon = elevation("2019-06-21 17:20:00", 35.86, -78.61).unwrap();
        assert!((noon - 77.6).abs() < 0.5, "{noon}");
        // the photos stamped 04:22 UTC there (00:22 local) show night
        assert!(elevation("2019-06-10 04:22:10.000", 35.86, -78.61).unwrap() < -6.0);
        assert!(elevation("2019-04-25 15:01:40.000", 35.86, -78.61).unwrap() > 30.0);
        assert!(parse_utc("2019-02-30 00:00:00").is_none());
        assert!(parse_utc("").is_none());
        // a stated offset gives the same instant as UTC
        assert_eq!(parse_utc("2022-02-02T16:42:25+02:00"), parse_utc("2022-02-02 14:42:25"));
        assert_eq!(parse_utc("2022-02-02T09:42:25-05:00"), parse_utc("2022-02-02T14:42:25Z"));
    }
}
