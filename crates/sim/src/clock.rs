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

const SEC_PER_HOUR: f64 = MIN_PER_HOUR * MIN_PER_HOUR;
const SEC_PER_DAY: f64 = SEC_PER_HOUR * HOURS_PER_DAY;

#[derive(Clone, Debug)]
pub struct Clock {
    pub tick: u64,
    pub dt: f64,
    start: f64,
    lat: f64,
    lon: f64,
    sun: f64,
    sun_at: f64,
}

const EPOCH_YEAR: i64 = 1970;

fn days_to_year(y: i64) -> i64 {
    (EPOCH_YEAR..y).map(|k| year_days(k) as i64).sum()
}

pub fn parse_unix(s: &str) -> Result<f64> {
    let (y, doy, minutes) = map::sun::parse_utc(s).with_context(|| format!("not a date and time: {s:?}"))?;
    if y < EPOCH_YEAR {
        bail!("the game starts after 1970: {s}");
    }
    Ok((days_to_year(y) + doy as i64 - 1) as f64 * SEC_PER_DAY + minutes * MIN_PER_HOUR)
}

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
    pub fn secs(&self) -> f64 {
        self.tick as f64 * self.dt
    }
    pub fn unix(&self) -> f64 {
        self.start + self.secs()
    }
    pub fn utc(&self) -> String {
        utc_text(self.unix())
    }
    pub fn sun(&self) -> f64 {
        self.sun
    }
    pub fn dark(&self) -> bool {
        self.sun < def().dark_below_deg
    }
    fn solar_zone_min(&self) -> f64 {
        self.lon / DEG_TURN * HOURS_PER_DAY * MIN_PER_HOUR
    }
    fn zoned(&self, zone_min: f64) -> f64 {
        self.unix() + zone_min * MIN_PER_HOUR
    }
    pub fn hour(&self) -> f64 {
        self.hour_in(self.solar_zone_min())
    }
    pub fn hour_in(&self, zone_min: f64) -> f64 {
        self.zoned(zone_min).rem_euclid(SEC_PER_DAY) / SEC_PER_HOUR
    }
    pub fn day(&self) -> i64 {
        (self.zoned(self.solar_zone_min()) / SEC_PER_DAY).floor() as i64
    }
    pub fn day_of_year_in(&self, zone_min: f64) -> u32 {
        let days = (self.zoned(zone_min) / SEC_PER_DAY).floor() as i64;
        (days - days_to_year(civil_year(days))) as u32 + 1
    }
    pub fn weekday(&self) -> u32 {
        let d = def();
        (self.day() + d.epoch_weekday as i64).rem_euclid(d.week_days as i64) as u32
    }
    pub fn day_of_year(&self) -> u32 {
        self.day_of_year_in(self.solar_zone_min())
    }
    pub fn advance(&mut self) {
        self.tick += 1;
        self.update_sun();
    }
    pub fn jump(&mut self, ticks: u64) {
        self.tick += ticks;
        self.update_sun();
    }
    pub fn shift_to_hour(&mut self, target_hour: f64) {
        let delta_h = (target_hour - self.hour()).rem_euclid(HOURS_PER_DAY);
        self.start += delta_h * SEC_PER_HOUR;
        self.sun_at = f64::MIN;
        self.update_sun();
    }
    pub fn day_secs() -> f64 {
        SEC_PER_DAY
    }
    pub fn hour_secs() -> f64 {
        SEC_PER_HOUR
    }
}
