//! The weather of a render (defs/render/weather.toml): a named kind, stated on the command line or
//! in the pose, giving cloud cover, visibility, wetness and lying snow; and how surfaces answer.

use anyhow::{bail, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    pub cloud: f64,
    pub visibility: f64,
    pub wet: f64,
    pub snow: f64,
    pub wind: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SurfaceDef {
    pub wet_albedo: f64,
    pub wet_roughness: f64,
    pub snow_up: f64,
    pub snow_colour: [u8; 3],
    pub snow_roughness: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct WeatherDef {
    pub default: String,
    pub kind: BTreeMap<String, Kind>,
    pub surface: SurfaceDef,
}

/// the weather a frame is rendered in
#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub name: String,
    pub cloud: f64,
    /// m; 0 when only the clear atmosphere scatters
    pub visibility: f64,
    pub wet: f64,
    pub snow: f64,
    /// m/s at 10 m
    pub wind: f64,
}

impl WeatherDef {
    pub fn load() -> Result<WeatherDef> {
        let d: WeatherDef = map::defs::load("render/weather")?;
        d.get(&d.default)?;
        Ok(d)
    }

    pub fn get(&self, name: &str) -> Result<Weather> {
        match self.kind.get(name) {
            Some(k) => Ok(Weather { name: name.to_string(), cloud: k.cloud, visibility: k.visibility, wet: k.wet, snow: k.snow, wind: k.wind }),
            None => bail!("weather {name} is not in defs/render/weather.toml ({})", self.kind.keys().cloned().collect::<Vec<_>>().join(", ")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weathers_are_named() {
        map::defs::init(&map::defs::test_root());
        let d = WeatherDef::load().unwrap();
        assert_eq!(d.get(&d.default).unwrap().snow, 0.0);
        assert!(d.get("snow").unwrap().snow > 0.0);
        assert!(d.get("hail of frogs").is_err());
    }
}
