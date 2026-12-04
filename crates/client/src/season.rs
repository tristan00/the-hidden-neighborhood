use std::sync::RwLock;

use sim::map::MapData;
use crate::geom::smooth;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Climate {
    lat: f32,
    lon: f32,
    mean: f32,
    swing: f32,
    summer_dry: f32,
    cloud: f32,
}

static CLIMATE: RwLock<Climate> = RwLock::new(Climate { lat: 45.0, lon: 0.0, mean: 12.0, swing: 8.0, summer_dry: 0.0, cloud: 0.5 });
static WEATHER: RwLock<(Option<f32>, Option<f32>)> = RwLock::new((None, None));

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Season {
    pub leaves: f32,
    pub autumn: f32,
    pub dormant: f32,
    pub dry: f32,
    pub snow: f32,
    pub cloud: f32,
}

impl Season {
    pub fn wet(&self) -> f32 {
        smooth(0.86, 0.98, self.cloud) * (1.0 - self.snow)
    }
}

fn climate(lat: f32, lon: f32, region: &str, altitude: f32) -> Climate {
    let a = lat.abs();
    let europe = region.starts_with("europe") || region == "uk_ireland";
    let (mean, swing) = match region {
        "na_east" => (44.0 - 0.75 * a, 0.3 * a),
        "na_west" => (22.5 - 0.2 * a, 0.1 * a),
        _ if europe => (32.0 - 0.42 * a, 0.3 * a * (0.38 + 0.015 * (lon + 5.0)).clamp(0.3, 0.9)),
        _ => (30.0 - 0.4 * a, 0.15 * a),
    };
    let mediterranean = match region {
        "na_west" => lon < -115.0 && (30.0..45.0).contains(&a),
        "au_south" => true,
        _ if europe => a < 44.5 && lon > -10.0,
        _ => false,
    };
    let cloud = match region {
        "uk_ireland" => 0.6,
        _ if europe => 0.5,
        "na_east" => 0.4,
        _ => 0.35,
    };
    Climate { lat, lon, mean: mean - 0.0065 * altitude, swing, summer_dry: if mediterranean { 1.0 } else { 0.0 }, cloud }
}

pub fn set_place(map: &MapData) {
    let (lat, lon) = (map.lat_lon.0 as f32, map.lat_lon.1 as f32);
    let c = if let Some(cl) = &map.climate {
        let swing = ((cl.max_temp_c - cl.min_temp_c) * 0.25).clamp(2.5, 20.0);
        let dry_h = (1.0 - cl.humidity_pct / 75.0).clamp(0.0, 1.0);
        let dry_p = (1.0 - cl.precip_mm_yr / 900.0).clamp(0.0, 1.0);
        Climate {
            lat,
            lon,
            mean: cl.mean_temp_c,
            swing,
            summer_dry: if cl.arid { 1.0 } else { (dry_h * dry_p).clamp(0.0, 1.0) },
            cloud: ((cl.humidity_pct - 25.0) / 80.0).clamp(0.15, 0.75),
        }
    } else {
        let altitude = map.terrain.as_ref().map_or(0.0, |t| t.reference_m.max(0.0));
        climate(lat, lon, &map.region, altitude)
    };
    *CLIMATE.write().unwrap() = c;
}

pub fn latitude() -> f32 {
    CLIMATE.read().unwrap().lat
}

pub fn set_weather(snow: Option<f32>, cloud: Option<f32>) {
    *WEATHER.write().unwrap() = (snow, cloud);
}

pub fn now() -> Season {
    let (snow, cloud) = *WEATHER.read().unwrap();
    at(&CLIMATE.read().unwrap(), crate::lighting::day_of_year(), snow, cloud)
}

fn at(c: &Climate, day: f32, snow: Option<f32>, cloud: Option<f32>) -> Season {
    let day = day + if c.lat < 0.0 { 182.0 } else { 0.0 };
    let phase = |d: f32| std::f32::consts::TAU * (d - 20.0) / 365.0;
    let temp = |d: f32| c.mean - c.swing * phase(d).cos();
    let (t, lagged, warming) = (temp(day), temp(day - 14.0), phase(day).sin() > 0.0);
    let leaves = if warming { smooth(6.5, 12.0, lagged) } else { smooth(5.5, 11.0, lagged) };
    let late = day.rem_euclid(365.0);
    let autumn = if warming { 0.0 } else { smooth(16.0, 10.0, t) * if late < 30.0 { 1.0 } else { smooth(240.0, 280.0, late) } };
    let cold = smooth(6.0, 1.0, c.mean - c.swing) * smooth(7.5, 11.5, c.swing);
    let wobble = (sim::map::vary(c.lat * 10.0, c.lon * 10.0, day as u32) % 1000) as f32 / 1000.0 - 0.5;
    let summer = smooth(8.0, 16.0, t);
    Season {
        leaves,
        autumn,
        dormant: cold * smooth(10.0, 4.0, t),
        dry: c.summer_dry * smooth(15.0, 20.0, t),
        snow: snow.unwrap_or(smooth(-1.0, -5.0, t)),
        cloud: cloud.unwrap_or((c.cloud - 0.35 * c.summer_dry * summer + 0.8 * wobble).clamp(0.0, 1.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seasons_follow_climate() {
        let charleston = climate(32.8, -79.9, "na_east", 0.0);
        let queens = climate(40.7, -73.8, "na_east", 0.0);
        let london = climate(51.5, 0.0, "uk_ireland", 0.0);
        let sf = climate(37.8, -122.4, "na_west", 0.0);
        assert!(at(&charleston, 287.0, None, None).autumn < 0.05 && at(&charleston, 287.0, None, None).leaves > 0.95);
        assert!(at(&queens, 362.0, None, None).leaves < 0.05 && at(&queens, 362.0, None, None).dormant > 0.6);
        assert!(at(&queens, 305.0, None, None).autumn > 0.5 && at(&climate(56.0, -4.0, "uk_ireland", 0.0), 220.0, None, None).autumn == 0.0);
        assert!(at(&london, 45.0, None, None).dormant < 0.3 && at(&london, 180.0, None, None).leaves > 0.95);
        assert!(at(&sf, 182.0, None, None).dry > 0.5 && at(&london, 182.0, None, None).dry == 0.0);
        assert!(at(&climate(-33.9, 151.2, "au_east", 0.0), 10.0, None, None).leaves > 0.95);
        assert_eq!(at(&london, 30.0, Some(0.8), Some(0.2)).snow, 0.8);
    }
}
