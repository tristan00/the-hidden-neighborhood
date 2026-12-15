//! When a frame is rendered and what the sun does then: the render time (a day and an hour of
//! local mean solar time at the map's longitude, or a stated UTC instant), the sun's position from
//! map::sun, the clear-sky daylight on the ground (direct and diffuse, thinned by cloud), the fixed
//! exposure for that daylight, and the colour of a light of a given colour temperature.

use map::units::{DEG_TURN, HOURS_PER_DAY, MIN_PER_HOUR};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TimeDef {
    pub hour: f64,
    pub day_of_year: u32,
    pub year: i64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct DaylightDef {
    pub air_mass: [f64; 3],
    pub beam: [f64; 2],
    pub diffuse_share: f64,
    pub cloud: [f64; 2],
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ExposureDef {
    pub calibration: f64,
    pub iso: f64,
    pub night_lux: f64,
}

/// Krystek's rational fit of the Planckian locus in CIE 1960 (u, v): numerator and denominator
/// coefficients of T^0, T^1, T^2
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PlanckDef {
    pub u_num: [f64; 3],
    pub u_den: [f64; 3],
    pub v_num: [f64; 3],
    pub v_den: [f64; 3],
}

/// the instant a frame shows: a year, a day of it (1 = 1 January) and minutes after midnight UTC
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderTime {
    pub year: i64,
    pub day: u32,
    pub minutes_utc: f64,
}

/// minutes the mean sun's noon at longitude `lon` lies after (east: before) noon UTC
fn lon_minutes(lon: f64) -> f64 {
    lon / DEG_TURN * HOURS_PER_DAY * MIN_PER_HOUR
}

impl RenderTime {
    /// `hour` of local mean solar time on day `day` at longitude `lon`
    pub fn solar(year: i64, day: u32, hour: f64, lon: f64) -> RenderTime {
        RenderTime { year, day, minutes_utc: hour * MIN_PER_HOUR - lon_minutes(lon) }
    }

    /// a stated instant ("YYYY-MM-DD hh:mm[:ss][+hh:mm]", as map::sun reads it)
    pub fn utc(s: &str) -> anyhow::Result<RenderTime> {
        let (year, day, minutes_utc) = map::sun::parse_utc(s).ok_or_else(|| anyhow::anyhow!("--when {s}: not a date and time (YYYY-MM-DD hh:mm:ss, with an offset if not UTC)"))?;
        Ok(RenderTime { year, day, minutes_utc })
    }

    /// local mean solar time (hours) at longitude `lon`
    pub fn hour(&self, lon: f64) -> f64 {
        ((self.minutes_utc + lon_minutes(lon)) / MIN_PER_HOUR).rem_euclid(HOURS_PER_DAY)
    }

    pub fn sun(&self, lat: f64, lon: f64) -> map::sun::SunAt {
        map::sun::at(self.year, self.day, self.minutes_utc, lat, lon)
    }
}

/// daylight on open ground (lux) and how cloud shares it out
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Daylight {
    /// on a horizontal plane, direct and diffuse together
    pub global: f64,
    /// share of the clear-sky direct beam that gets through the cloud
    pub direct: f64,
    /// the diffuse light on a horizontal plane (lux): the sky's, clear or clouded
    pub sky: f64,
}

/// the daylight with the sun `elevation` degrees up, `outside` lux outside the atmosphere, under a
/// cloud cover 0-1
pub fn daylight(elevation: f64, cloud: f64, outside: f64, d: &DaylightDef) -> Daylight {
    let cloud = cloud.clamp(0.0, 1.0);
    let clear_share = 1.0 - d.cloud[0] * cloud.powf(d.cloud[1]);
    if elevation <= 0.0 {
        // civil twilight (-6..0 deg): smooth diffuse sky decay instead of a hard cliff at sunset
        let twi = ((elevation + 6.0) / 6.0).clamp(0.0, 1.0);
        let sky = 320.0 * twi.powi(3) * clear_share;
        return Daylight { global: sky, direct: 1.0 - cloud, sky };
    }
    let [a, b, c] = d.air_mass;
    let am = 1.0 / (elevation.to_radians().sin() + a * (elevation + b).powf(-c));
    let beam = outside * d.beam[0].powf(am.powf(d.beam[1]));
    let direct = beam * elevation.to_radians().sin();
    let diffuse = d.diffuse_share * beam;
    let global = (direct + diffuse) * clear_share;
    let direct_cloudy = direct * (1.0 - cloud);
    Daylight { global, direct: 1.0 - cloud, sky: (global - direct_cloudy).max(0.0) }
}

/// the luminance (cd/m2) of the surroundings (facades, ground) of albedo `albedo` under this
/// daylight, the sun `elevation` degrees up: what lights a surface where it sees no sky
pub fn surround(elevation: f64, day: &Daylight, albedo: f64) -> f64 {
    let el = elevation.to_radians();
    let direct = (day.global - day.sky).max(0.0);
    // urban horizon obstruction attenuates low-angle direct beam on vertical facades (sin(el)^0.5)
    // so bounce light falls smoothly into golden hour instead of blowing up as 1/sin(el)
    let vertical_direct = if el > 0.0 { direct * el.cos() / (el.sin().sqrt() * std::f64::consts::PI) } else { 0.0 };
    let vertical = vertical_direct + 0.5 * day.sky + 0.5 * albedo * day.global;
    albedo * vertical / std::f64::consts::PI
}

/// effective illuminance (lux) for camera exposure: horizontal daylight plus a low-sun vertical
/// facade and glowing-horizon share so golden hour keeps rich amber contrast instead of washing out
pub fn metered_lux(elevation: f64, day: &Daylight) -> f64 {
    if elevation <= -6.0 {
        return day.global;
    }
    if elevation <= 0.0 {
        let twi = ((elevation + 6.0) / 6.0).clamp(0.0, 1.0);
        return day.global + 6500.0 * day.direct * twi.powi(3);
    }
    let el = elevation.to_radians();
    let sin_el = el.sin().max(1e-3);
    let direct = (day.global - day.sky).max(0.0);
    let vertical_beam = (direct / sin_el) * el.cos();
    let horizon_glow = 6500.0 * day.direct * (-elevation / 5.0).exp();
    day.global + 0.45 * vertical_beam * (1.0 - sin_el) + horizon_glow
}

/// the exposure value (EV at the def's ISO) an incident-light meter gives for `lux`, never below
/// the night street's illuminance
pub fn ev100(lux: f64, e: &ExposureDef) -> f64 {
    (lux.max(e.night_lux) * e.iso / e.calibration).log2()
}

/// the linear colour (brightest channel 1) of a black body at `kelvin`
pub fn blackbody(kelvin: f64, p: &PlanckDef) -> [f32; 3] {
    let poly = |c: &[f64; 3]| c[0] + c[1] * kelvin + c[2] * kelvin * kelvin;
    let (u, v) = (poly(&p.u_num) / poly(&p.u_den), poly(&p.v_num) / poly(&p.v_den));
    // CIE 1960 (u, v) to CIE 1931 (x, y) (CIE 15:2004, 8.1)
    let (x, y) = (3.0 * u / (2.0 * u - 8.0 * v + 4.0), 2.0 * v / (2.0 * u - 8.0 * v + 4.0));
    let lin = bevy::color::LinearRgba::from(bevy::color::Xyza::xyz((x / y) as f32, 1.0, ((1.0 - x - y) / y) as f32));
    let m = lin.red.max(lin.green).max(lin.blue).max(f32::EPSILON);
    [(lin.red / m).max(0.0), (lin.green / m).max(0.0), (lin.blue / m).max(0.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_hour_exposure_and_bounce_stay_well_behaved() {
        let d = DaylightDef { air_mass: [0.50572, 6.07995, 1.6364], beam: [0.7, 0.678], diffuse_share: 0.1, cloud: [0.75, 3.4] };
        let e = ExposureDef { calibration: 340.0, iso: 100.0, night_lux: 5.0 };
        let noon = daylight(60.0, 0.0, 128_000.0, &d);
        let gold = daylight(2.8, 0.0, 128_000.0, &d);
        let twilight = daylight(-3.0, 0.0, 128_000.0, &d);
        let night = daylight(-12.0, 0.0, 128_000.0, &d);
        // midday stays near EV 14.6, golden hour stays well above blown-out EV 9
        let ev_noon = ev100(metered_lux(60.0, &noon), &e);
        let ev_gold = ev100(metered_lux(2.8, &gold), &e);
        assert!(ev_noon > 14.3 && ev_noon < 15.0, "unexpected noon EV {ev_noon}");
        assert!(ev_gold > 10.3 && ev_gold < 12.5, "unexpected golden hour EV {ev_gold}");
        // low-sun surround bounce never exceeds midday surround bounce
        assert!(surround(2.8, &gold, 0.3) < surround(60.0, &noon, 0.3) * 0.25);
        // civil twilight decays smoothly to zero by nautical twilight
        assert!(twilight.global > 0.0 && twilight.global < gold.global);
        assert_eq!(night.global, 0.0);
    }
}
