//! Game time: ticks from a UTC start, the calendar day and weekday, the hour of the day at the place
//! (local mean solar time, from its longitude), and the sun's elevation there, which decides when
//! it is dark. Nothing here is a fixed hour or a hemisphere switch: night comes from the sun at the
//! place, so it moves with latitude and season. Values in `defs/sim/clock.toml`.

use anyhow::{bail, Context, Result};
use map::calendar::{civil_year, month_days, year_days};
use map::units::{DEG_TURN, HOURS_PER_DAY, MIN_PER_HOUR};
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub ticks_per_s: f64,
    pub dark_below_deg: f64,
    pub sun_every_s: f64,
    pub week_days: u32,
    pub epoch_weekday: u32,
    pub skip_step_s: f64,
}

static D: OnceLock<Def> = OnceLock::new();
pub fn def() -> &'static Def {
    map::defs::once(&D, "sim/clock")
}

/// seconds in a minute and minutes in an hour are both sixty (SI Brochure, table 8)
const SEC_PER_HOUR: f64 = MIN_PER_HOUR * MIN_PER_HOUR;
const SEC_PER_DAY: f64 = SEC_PER_HOUR * HOURS_PER_DAY;

#[derive(Clone, Debug)]
pub struct Clock {
    pub tick: u64,
    /// seconds a tick
    pub dt: f64,
    /// the start, seconds since 1970-01-01 00:00 UTC
    start: f64,
    lat: f64,
    lon: f64,
    sun: f64,
    sun_at: f64,
}

/// the year Unix time counts from (POSIX.1-2017, 4.16: seconds since 1970-01-01 00:00 UTC)
const EPOCH_YEAR: i64 = 1970;

/// days from 1970-01-01 to the first of January of year `y` (y >= 1970)
fn days_to_year(y: i64) -> i64 {
    (EPOCH_YEAR..y).map(|k| year_days(k) as i64).sum()
}

/// "YYYY-MM-DD hh:mm:ss" (UTC, or with a stated offset) as seconds since 1970
pub fn parse_unix(s: &str) -> Result<f64> {
    let (y, doy, minutes) = map::sun::parse_utc(s).with_context(|| format!("not a date and time: {s:?}"))?;
    if y < EPOCH_YEAR {
        bail!("the game starts after 1970: {s}");
    }
    Ok((days_to_year(y) + doy as i64 - 1) as f64 * SEC_PER_DAY + minutes * MIN_PER_HOUR)
}

/// seconds since 1970 as "YYYY-MM-DD hh:mm:ss" UTC
pub fn utc_text(unix: f64) -> String {
    let days = (unix / SEC_PER_DAY).floor() as i64;
    let y = civil_year(days);
    let mut doy = (days - days_to_year(y)) as u32;
    let mut m = 0;
    for (i, n) in month_days(y).iter().enumerate() {
        if doy < *n {
            m = i;
            break;
        }
        doy -= n;
    }
    let s = unix - days as f64 * SEC_PER_DAY;
    let (h, mi) = ((s / SEC_PER_HOUR).floor(), ((s % SEC_PER_HOUR) / MIN_PER_HOUR).floor());
    format!("{y:04}-{:02}-{:02} {:02}:{:02}:{:02}", m + 1, doy + 1, h as u32, mi as u32, (s % MIN_PER_HOUR).floor() as u32)
}

impl Clock {
    pub fn new(start_utc: &str, lat: f64, lon: f64) -> Result<Clock> {
        let start = parse_unix(start_utc)?;
        let mut c = Clock { tick: 0, dt: 1.0 / def().ticks_per_s, start, lat, lon, sun: 0.0, sun_at: f64::MIN };
        c.update_sun();
        Ok(c)
    }
    fn update_sun(&mut self) {
        let now = self.unix();
        if (now - self.sun_at).abs() >= def().sun_every_s {
            self.sun = map::sun::elevation(&utc_text(now), self.lat, self.lon).unwrap_or(0.0);
            self.sun_at = now;
        }
    }
    /// seconds since the start
    pub fn secs(&self) -> f64 {
        self.tick as f64 * self.dt
    }
    pub fn unix(&self) -> f64 {
        self.start + self.secs()
    }
    pub fn utc(&self) -> String {
        utc_text(self.unix())
    }
    /// the sun's elevation at the place (degrees)
    pub fn sun(&self) -> f64 {
        self.sun
    }
    pub fn dark(&self) -> bool {
        self.sun < def().dark_below_deg
    }
    /// seconds since 1970 in local mean solar time: UTC moved by the longitude (the earth turns
    /// a full turn of longitude a day)
    fn solar(&self) -> f64 {
        self.unix() + self.lon / DEG_TURN * SEC_PER_DAY
    }
    /// the hour of the day at the place, 0..24 (local mean solar time)
    pub fn hour(&self) -> f64 {
        self.solar().rem_euclid(SEC_PER_DAY) / SEC_PER_HOUR
    }
    /// the day at the place, counted from 1970-01-01
    pub fn day(&self) -> i64 {
        (self.solar() / SEC_PER_DAY).floor() as i64
    }
    /// the ISO weekday at the place: 0 Monday .. 6 Sunday
    pub fn weekday(&self) -> u32 {
        let d = def();
        (self.day() + d.epoch_weekday as i64).rem_euclid(d.week_days as i64) as u32
    }
    /// day of the year at the place, from 1
    pub fn day_of_year(&self) -> u32 {
        let days = self.day();
        (days - days_to_year(civil_year(days))) as u32 + 1
    }
    pub fn advance(&mut self) {
        self.tick += 1;
        self.update_sun();
    }
    /// jump forward by whole ticks (no body moves meanwhile)
    pub fn jump(&mut self, ticks: u64) {
        self.tick += ticks;
        self.update_sun();
    }
    /// seconds a day has
    pub fn day_secs() -> f64 {
        SEC_PER_DAY
    }
    pub fn hour_secs() -> f64 {
        SEC_PER_HOUR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_and_sun() {
        map::defs::init(&map::defs::test_root());
        assert_eq!(utc_text(parse_unix("2026-12-13 17:05:09").unwrap()), "2026-12-13 17:05:09");
        assert_eq!(utc_text(parse_unix("2024-02-29 00:00:00").unwrap()), "2024-02-29 00:00:00");
        // 2026-12-14 is a Monday; at longitude 0 local solar time is UTC
        let mut c = Clock::new("2026-12-14 12:00:00", 51.48, 0.0).unwrap();
        assert_eq!(c.weekday(), 0);
        assert!((c.hour() - 12.0).abs() < 1e-9);
        assert!(!c.dark() && c.sun() > 10.0);
        c.jump((10.0 * SEC_PER_HOUR / c.dt) as u64);
        assert!(c.dark(), "22:00 in December at Greenwich is dark");
        assert_eq!(c.day_of_year(), 348);
        // at 90 degrees east local solar noon is 06:00 UTC
        let c = Clock::new("2026-06-21 06:00:00", 0.0, 90.0).unwrap();
        assert!((c.hour() - 12.0).abs() < 1e-9 && c.sun() > 60.0);
    }
}
