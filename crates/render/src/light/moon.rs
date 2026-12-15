use super::sky::RenderTime;
use map::calendar::year_days;
use map::units::{DEG_HALF_TURN, DEG_TURN, HOURS_PER_DAY, MIN_PER_HOUR, NOON_HOUR};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct MoonDef {
    pub epoch_year: i64,
    pub longitude: [f64; 2],
    pub anomaly: [f64; 2],
    pub latitude_arg: [f64; 2],
    pub longitude_term: f64,
    pub latitude_term: f64,
    pub obliquity: f64,
    pub sidereal: [f64; 2],
    pub full_lux: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoonAt {
    pub elevation: f64,
    pub azimuth: f64,
    pub lit: f64,
}

fn days(t: &RenderTime, epoch: i64) -> f64 {
    let years: f64 = if t.year >= epoch { (epoch..t.year).map(|y| year_days(y) as f64).sum() } else { -(t.year..epoch).map(|y| year_days(y) as f64).sum::<f64>() };
    years + (t.day as f64 - 1.0) + (t.minutes_utc / MIN_PER_HOUR - NOON_HOUR) / HOURS_PER_DAY
}

fn equatorial(lambda: f64, beta: f64, obliquity: f64) -> (f64, f64) {
    let (l, b, e) = (lambda.to_radians(), beta.to_radians(), obliquity.to_radians());
    let ra = (l.sin() * e.cos() - b.tan() * e.sin()).atan2(l.cos());
    let dec = (b.sin() * e.cos() + b.cos() * e.sin() * l.sin()).asin();
    (ra, dec)
}

pub fn at(t: &RenderTime, lat: f64, lon: f64, sun: (f64, f64), d: &MoonDef) -> MoonAt {
    let n = days(t, d.epoch_year);
    let deg = |c: [f64; 2]| (c[0] + c[1] * n).rem_euclid(DEG_TURN);
    let (l0, m, f) = (deg(d.longitude), deg(d.anomaly), deg(d.latitude_arg));
    let lambda = l0 + d.longitude_term * m.to_radians().sin();
    let beta = d.latitude_term * f.to_radians().sin();
    let (ra, dec) = equatorial(lambda, beta, d.obliquity);
    let hour_angle = (deg(d.sidereal) + lon).to_radians() - ra;
    let phi = lat.to_radians();
    let elevation = (phi.sin() * dec.sin() + phi.cos() * dec.cos() * hour_angle.cos()).asin();
    let azimuth = (hour_angle.sin()).atan2(hour_angle.cos() * phi.sin() - dec.tan() * phi.cos()).to_degrees() + DEG_HALF_TURN;
    let unit = |az: f64, el: f64| {
        let (a, e) = (az.to_radians(), el.to_radians());
        [a.sin() * e.cos(), a.cos() * e.cos(), e.sin()]
    };
    let (u, v) = (unit(azimuth, elevation.to_degrees()), unit(sun.0, sun.1));
    let cos_elong = (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).clamp(-1.0, 1.0);
    MoonAt { elevation: elevation.to_degrees(), azimuth: azimuth.rem_euclid(DEG_TURN), lit: 0.5 * (1.0 - cos_elong) }
}

pub fn lux(m: &MoonAt, d: &MoonDef) -> f64 {
    if m.elevation <= 0.0 {
        return 0.0;
    }
    d.full_lux * m.lit
}
