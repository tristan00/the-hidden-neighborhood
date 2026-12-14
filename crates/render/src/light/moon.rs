//! The moon at the render time over the map's place: where it stands (the Astronomical Almanac's
//! low-precision lunar formulae, about a degree), how much of it is lit (its elongation from the
//! sun) and the light it gives (defs/render/light.toml [moon]). It is a second light of the engine's
//! atmosphere, so it draws its own disc and a faint moonlit sky; under it the night is as dark as
//! the moon and the map's lamps make it.

use super::sky::RenderTime;
use map::calendar::year_days;
use map::units::{DEG_HALF_TURN, DEG_TURN, HOURS_PER_DAY, MIN_PER_HOUR, NOON_HOUR};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct MoonDef {
    /// the epoch the series count days from (J2000.0: 2000-01-01 12:00 UTC): its year
    pub epoch_year: i64,
    /// mean longitude, mean anomaly and argument of latitude: [degrees at the epoch, degrees a day]
    pub longitude: [f64; 2],
    pub anomaly: [f64; 2],
    pub latitude_arg: [f64; 2],
    /// the leading terms: longitude += a sin(anomaly), latitude = b sin(argument of latitude)
    pub longitude_term: f64,
    pub latitude_term: f64,
    /// obliquity of the ecliptic (degrees)
    pub obliquity: f64,
    /// Greenwich mean sidereal time: [degrees at the epoch, degrees a day]
    pub sidereal: [f64; 2],
    /// illuminance of the full moon high in a clear sky (lux)
    pub full_lux: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoonAt {
    pub elevation: f64,
    pub azimuth: f64,
    /// the share of the disc that is lit, 0 (new) to 1 (full)
    pub lit: f64,
}

/// days since the epoch (noon UTC of the epoch year's first day)
fn days(t: &RenderTime, epoch: i64) -> f64 {
    let years: f64 = if t.year >= epoch { (epoch..t.year).map(|y| year_days(y) as f64).sum() } else { -(t.year..epoch).map(|y| year_days(y) as f64).sum::<f64>() };
    years + (t.day as f64 - 1.0) + (t.minutes_utc / MIN_PER_HOUR - NOON_HOUR) / HOURS_PER_DAY
}

/// right ascension and declination (radians) of an ecliptic longitude and latitude (degrees)
fn equatorial(lambda: f64, beta: f64, obliquity: f64) -> (f64, f64) {
    let (l, b, e) = (lambda.to_radians(), beta.to_radians(), obliquity.to_radians());
    let ra = (l.sin() * e.cos() - b.tan() * e.sin()).atan2(l.cos());
    let dec = (b.sin() * e.cos() + b.cos() * e.sin() * l.sin()).asin();
    (ra, dec)
}

/// the moon seen from lat, lon at time t, lit as far as its elongation from the sun (sun_azimuth,
/// sun_elevation, degrees) allows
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
    // azimuth from north, clockwise
    let azimuth = (hour_angle.sin()).atan2(hour_angle.cos() * phi.sin() - dec.tan() * phi.cos()).to_degrees() + DEG_HALF_TURN;
    // elongation: the angle between the moon and the sun as seen here
    let unit = |az: f64, el: f64| {
        let (a, e) = (az.to_radians(), el.to_radians());
        [a.sin() * e.cos(), a.cos() * e.cos(), e.sin()]
    };
    let (u, v) = (unit(azimuth, elevation.to_degrees()), unit(sun.0, sun.1));
    let cos_elong = (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).clamp(-1.0, 1.0);
    MoonAt { elevation: elevation.to_degrees(), azimuth: azimuth.rem_euclid(DEG_TURN), lit: 0.5 * (1.0 - cos_elong) }
}

/// the moon's illuminance at normal incidence above the air (lux): the full moon's, by the lit share
pub fn lux(m: &MoonAt, d: &MoonDef) -> f64 {
    if m.elevation <= 0.0 {
        return 0.0;
    }
    d.full_lux * m.lit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light::LightDef;

    #[test]
    fn full_moon_rises_opposite_the_setting_sun() {
        map::defs::init(&map::defs::test_root());
        let l = LightDef::load().unwrap();
        // 2024-04-23 was a full moon (USNO); 23:00 UTC over Paris
        let t = RenderTime { year: 2024, day: 114, minutes_utc: 23.0 * MIN_PER_HOUR };
        let s = t.sun(48.86, 2.35);
        let m = at(&t, 48.86, 2.35, (s.azimuth, s.elevation), &l.moon);
        assert!(m.lit > 0.95, "{m:?}");
        assert!(m.elevation > 0.0 && (90.0..200.0).contains(&m.azimuth), "{m:?}");
        assert!(lux(&m, &l.moon) > 0.9 * l.moon.full_lux);
        // 2024-04-08 was a new moon (the American eclipse): next to the sun, unlit
        let t = RenderTime { year: 2024, day: 99, minutes_utc: 18.0 * MIN_PER_HOUR };
        let s = t.sun(32.0, -97.0);
        let m = at(&t, 32.0, -97.0, (s.azimuth, s.elevation), &l.moon);
        assert!(m.lit < 0.05, "{m:?}");
    }
}
