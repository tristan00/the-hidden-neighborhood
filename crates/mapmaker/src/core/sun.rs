//! The sun's elevation at a UTC time and place (coefficients in `defs/sun.toml`).

use crate::core::defs;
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

const MIN_PER_DAY: f64 = 24.0 * 60.0;

fn leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// "YYYY-MM-DD hh:mm:ss[.fff]" (or with a T) -> (year, day of year from 1, minutes since midnight)
pub fn parse_utc(s: &str) -> Option<(i64, u32, f64)> {
    let s = s.trim();
    let (date, time) = s.split_once([' ', 'T'])?;
    let mut d = date.split('-');
    let (y, m, day): (i64, u32, u32) = (d.next()?.parse().ok()?, d.next()?.parse().ok()?, d.next()?.parse().ok()?);
    let mut t = time.trim_end_matches('Z').split(':');
    let (h, mi, sec): (f64, f64, f64) = (t.next()?.parse().ok()?, t.next()?.parse().ok()?, t.next().unwrap_or("0").parse().ok()?);
    let month_days = [31, if leap(y) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&m) || day == 0 || day > month_days[m as usize - 1] {
        return None;
    }
    let doy = month_days[..m as usize - 1].iter().sum::<u32>() + day;
    Some((y, doy, h * 60.0 + mi + sec / 60.0))
}

/// degrees above the horizon (negative below) at `utc` ("YYYY-MM-DD hh:mm:ss") seen from lat, lon (degrees)
pub fn elevation(utc: &str, lat: f64, lon: f64) -> Option<f64> {
    let d = defs::once(&D, "sun");
    let (y, doy, minutes) = parse_utc(utc)?;
    let days = if leap(y) { 366.0 } else { 365.0 };
    let g = 2.0 * PI / days * (doy as f64 - 1.0 + (minutes / 60.0 - 12.0) / 24.0);
    let e = &d.eqtime;
    let eqtime = d.eqtime_scale * (e[0] + e[1] * g.cos() + e[2] * g.sin() + e[3] * (2.0 * g).cos() + e[4] * (2.0 * g).sin());
    let c = &d.decl;
    let decl = c[0] + c[1] * g.cos() + c[2] * g.sin() + c[3] * (2.0 * g).cos() + c[4] * (2.0 * g).sin() + c[5] * (3.0 * g).cos() + c[6] * (3.0 * g).sin();
    // true solar time: the earth turns 360 degrees of longitude a day
    let solar = minutes + eqtime + lon * MIN_PER_DAY / 360.0;
    let hour_angle = (solar / MIN_PER_DAY * 360.0 - 180.0).to_radians();
    let lat = lat.to_radians();
    let cos_zenith = (lat.sin() * decl.sin() + lat.cos() * decl.cos() * hour_angle.cos()).clamp(-1.0, 1.0);
    Some(90.0 - cos_zenith.acos().to_degrees())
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
    }
}
