mod access;
pub mod connect;
pub mod furnish;
mod geom;
pub mod levels;
mod partition;
mod programme;
pub mod rooms;
mod stairs;

use map::schema::Building;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

pub use geom::Frame;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct RoomStats {
    pub n: usize,
    pub area_p10: f64,
    pub area_p50: f64,
    pub short_p10: f64,
    pub width_p50: f64,
    pub no_door: f64,
    pub one_door: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dwelling {
    pub band_m2: f64,
    pub first_band: usize,
    pub count: Vec<usize>,
    pub bedrooms: Vec<f64>,
    pub bathrooms: Vec<f64>,
    pub kitchen: Vec<f64>,
    pub hall: Vec<f64>,
    pub store: Vec<f64>,
    pub living: Vec<f64>,
    pub dining: Vec<f64>,
    pub median_area: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DoorStats {
    pub inner_p50: f64,
    pub entrance_p50: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorPlans {
    pub room: BTreeMap<String, RoomStats>,
    pub dwelling: Dwelling,
    pub links: BTreeMap<String, f64>,
    pub entry: BTreeMap<String, f64>,
    pub door: DoorStats,
}

impl FloorPlans {
    pub fn load() -> anyhow::Result<FloorPlans> {
        map::defs::load("fill/floor_plans")
    }

    pub fn kind(&self, k: &str) -> anyhow::Result<&RoomStats> {
        self.room.get(k).ok_or_else(|| anyhow::anyhow!("defs/fill/floor_plans.toml has no room kind {k}"))
    }

    pub fn band(&self, area: f64) -> usize {
        let d = &self.dwelling;
        ((area / d.band_m2).floor().max(0.0) as usize).saturating_sub(d.first_band).min(d.count.len() - 1)
    }

    pub fn links(&self, a: &str, b: &str) -> f64 {
        let (x, y) = if a <= b { (a, b) } else { (b, a) };
        self.links.get(&format!("{x}-{y}")).copied().unwrap_or(0.0)
    }
}

pub fn draw(b: &Building, what: &str) -> f64 {
    let mut h = std::hash::DefaultHasher::new();
    (&b.fid, b.id, what).hash(&mut h);
    h.finish() as f64 / u64::MAX as f64
}

pub fn interior_of(map: &map::schema::Map, bi: usize) -> Option<&map::layers::Interior> {
    map.interiors.iter().find(|i| i.building == bi)
}
