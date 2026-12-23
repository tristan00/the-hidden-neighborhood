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
    pub twilight: [f64; 2],
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ExposureDef {
    pub calibration: f64,
    pub iso: f64,
    pub night_lux: f64,
    pub night_gain: [f64; 3],
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PlanckDef {
    pub u_num: [f64; 3],
    pub u_den: [f64; 3],
    pub v_num: [f64; 3],
    pub v_den: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderTime {
    pub year: i64,
    pub day: u32,
    pub minutes_utc: f64,
    pub zone_min: f64,
}

fn lon_minutes(lon: f64) -> f64 {
    lon / DEG_TURN * HOURS_PER_DAY * MIN_PER_HOUR
}

impl RenderTime {
    pub fn solar(year: i64, day: u32, hour: f64, lon: f64) -> RenderTime {
        RenderTime { year, day, minutes_utc: hour * MIN_PER_HOUR - lon_minutes(lon), zone_min: lon_minutes(lon) }
    }

    pub fn utc(s: &str) -> anyhow::Result<RenderTime> {
        let normalized = normalize_utc(s);
        let (year, day, minutes_utc, zone_min) = map::sun::parse_zoned(&normalized)
            .ok_or_else(|| anyhow::anyhow!("--when {s}: not a date and time (YYYY-MM-DD hh:mm:ss, with an offset if not UTC)"))?;
        Ok(RenderTime { year, day, minutes_utc, zone_min })
    }

    pub fn local_hour(&self) -> f64 {
        ((self.minutes_utc + self.zone_min) / MIN_PER_HOUR).rem_euclid(HOURS_PER_DAY)
    }

    pub fn hour(&self, lon: f64) -> f64 {
        ((self.minutes_utc + lon_minutes(lon)) / MIN_PER_HOUR).rem_euclid(HOURS_PER_DAY)
    }

    pub fn sun(&self, lat: f64, lon: f64) -> map::sun::SunAt {
        map::sun::at(self.year, self.day, self.minutes_utc, lat, lon)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Daylight {
    pub global: f64,
    pub direct: f64,
    pub sky: f64,
    pub beam: f64,
}

fn normalize_utc(s: &str) -> String {
    let trimmed = s.trim();
    let bytes = trimmed.as_bytes();
    let mut out = String::with_capacity(trimmed.len());
    let mut date_colons = 0u8;
    let mut in_date = true;
    for (i, &b) in bytes.iter().enumerate() {
        let c = b as char;
        if in_date && (c == ' ' || c == 'T' || c == 't') {
            in_date = false;
            out.push('T');
        } else if in_date && c == ':' && date_colons < 2 && i > 0 {
            date_colons += 1;
            out.push('-');
        } else if !in_date && c == 'z' {
            out.push('Z');
        } else {
            out.push(c);
        }
    }
    out
}

pub fn daylight(elevation: f64, cloud: f64, outside: f64, d: &DaylightDef) -> Daylight {
    let cloud = cloud.clamp(0.0, 1.0);
    let clear_share = 1.0 - d.cloud[0] * cloud.powf(d.cloud[1]);
    if elevation <= 0.0 {
        let sky = d.twilight[0] * 10f64.powf(d.twilight[1] * elevation) * clear_share;
        return Daylight { global: sky, direct: 1.0 - cloud, sky, beam: 0.0 };
    }
    let [a, b, c] = d.air_mass;
    let am = 1.0 / (elevation.to_radians().sin() + a * (elevation + b).powf(-c));
    let beam_raw = outside * d.beam[0].powf(am.powf(d.beam[1]));
    let direct = beam_raw * elevation.to_radians().sin();
    let diffuse = d.diffuse_share * beam_raw;
    let global = (direct + diffuse) * clear_share;
    let direct_cloudy = direct * (1.0 - cloud);
    Daylight {
        global,
        direct: 1.0 - cloud,
        sky: (global - direct_cloudy).max(0.0),
        beam: beam_raw * (1.0 - cloud) * clear_share,
    }
}

pub fn metered_lux(elevation: f64, day: &Daylight) -> f64 {
    if elevation <= 0.0 {
        return day.global + 1400.0 * day.direct * (elevation * 1.5).exp();
    }
    let el = elevation.to_radians();
    let sin_el = el.sin().max(1e-3);
    let direct = (day.global - day.sky).max(0.0);
    let vertical_beam = (direct / sin_el) * el.cos();
    let horizon_glow = 1400.0 * day.direct * (-elevation / 5.0).exp();
    day.global + 0.16 * vertical_beam * (1.0 - sin_el) + horizon_glow
}

pub fn ev100(lux: f64, e: &ExposureDef) -> f64 {
    let lux = lux.max(0.0) + e.night_lux;
    let [reference, slope, most] = e.night_gain;
    let gain = ((reference / lux).log2() * slope).clamp(0.0, most);
    (lux * e.iso / e.calibration).log2() - gain
}

pub fn blackbody(kelvin: f64, p: &PlanckDef) -> [f32; 3] {
    let poly = |c: &[f64; 3]| c[0] + c[1] * kelvin + c[2] * kelvin * kelvin;
    let (u, v) = (poly(&p.u_num) / poly(&p.u_den), poly(&p.v_num) / poly(&p.v_den));
    let (x, y) = (3.0 * u / (2.0 * u - 8.0 * v + 4.0), 2.0 * v / (2.0 * u - 8.0 * v + 4.0));
    let lin = bevy::color::LinearRgba::from(bevy::color::Xyza::xyz((x / y) as f32, 1.0, ((1.0 - x - y) / y) as f32));
    let m = lin.red.max(lin.green).max(lin.blue).max(f32::EPSILON);
    [(lin.red / m).max(0.0), (lin.green / m).max(0.0), (lin.blue / m).max(0.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surround(elevation: f64, day: &Daylight, albedo: f64) -> f64 {
        let el = elevation.to_radians();
        let direct = (day.global - day.sky).max(0.0);
        let vertical_direct = if el > 0.0 { direct * el.cos() / (el.sin().sqrt() * std::f64::consts::PI) } else { 0.0 };
        let vertical = vertical_direct + 0.5 * day.sky + 0.5 * albedo * day.global;
        albedo * vertical / std::f64::consts::PI
    }

    #[test]
    fn a_zoned_start_reads_back_as_its_own_civil_hour() {
        let t = RenderTime::utc("2026-06-15 20:45:00-07:00").expect("when");
        assert!((t.local_hour() - 20.75).abs() < 1e-9, "{}", t.local_hour());
        assert!((t.hour(-121.98) - 20.75).abs() > 0.1, "solar time differs from the civil clock in the west of the zone");
    }

    #[test]
    fn golden_hour_exposure_and_bounce_stay_well_behaved() {
        let d = DaylightDef { air_mass: [0.50572, 6.07995, 1.6364], beam: [0.7, 0.678], diffuse_share: 0.1, cloud: [0.75, 3.4], twilight: [420.0, 0.38] };
        let e = ExposureDef { calibration: 340.0, iso: 100.0, night_lux: 5.0, night_gain: [27_000.0, 0.5, 1.9] };
        let noon = daylight(60.0, 0.0, 128_000.0, &d);
        let gold = daylight(2.8, 0.0, 128_000.0, &d);
        let twilight = daylight(-3.0, 0.0, 128_000.0, &d);
        let night = daylight(-12.0, 0.0, 128_000.0, &d);
        let ev_noon = ev100(metered_lux(60.0, &noon), &e);
        let ev_gold = ev100(metered_lux(2.8, &gold), &e);
        assert!(ev_noon > 14.3 && ev_noon < 15.0, "unexpected noon EV {ev_noon}");
        assert!(ev_gold > 8.5 && ev_gold < 11.5, "unexpected golden hour EV {ev_gold}");
        assert!(surround(2.8, &gold, 0.3) < surround(60.0, &noon, 0.3) * 0.25);
        assert!(twilight.global > 0.0 && twilight.global < gold.global);
        assert!(night.global > 0.0 && night.global < 0.05, "{}", night.global);
        assert!(ev100(metered_lux(-3.0, &twilight), &e) < ev_gold - 5.0);
        assert!(gold.beam > 0.0 && gold.beam < noon.beam * 0.25);
        assert_eq!(daylight(45.0, 1.0, 128_000.0, &d).beam, 0.0);
        assert!(RenderTime::utc("2023-02-14T10:25:00z").is_ok());
        assert!(RenderTime::utc("2023:02:14 10:25:00+01:00").is_ok());
    }
}
