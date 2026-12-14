//! Building interiors, in three fill modules run in this order:
//! - `levels`: the levels inside each building (crawlspace or basement, storeys, attic) and the floor
//!   each one has, from the building's observed heights, storeys and parts;
//! - `rooms`: each level's floor parted into rooms with a programme from the building's use and
//!   floor area (dwellings from a floor-plan corpus), and the inner walls between them;
//! - `connect`: inner doors as a spanning tree from the front door, stairs and hatches between
//!   levels, and the hollows in walls.
//! Values: defs/fill/interior/<module>.toml and the corpus figures in defs/fill/floor_plans.toml.
//! This file holds what they share: the corpus figures, a plan frame, and plane geometry in it.

pub mod connect;
pub mod furnish;
mod geom;
pub mod levels;
mod partition;
mod programme;
pub mod rooms;
mod stairs;

#[cfg(test)]
mod tests;

use map::schema::Building;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

pub use geom::Frame;

/// a kind of room as the floor-plan corpus measured it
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

/// dwellings by floor-area band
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

/// defs/fill/floor_plans.toml, written by tools/floor_plans.py from the corpus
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

    /// the band index of a dwelling of this floor area (the last band holds beyond it)
    pub fn band(&self, area: f64) -> usize {
        let d = &self.dwelling;
        ((area / d.band_m2).floor().max(0.0) as usize).saturating_sub(d.first_band).min(d.count.len() - 1)
    }

    /// doors counted between two kinds of room in the corpus
    pub fn links(&self, a: &str, b: &str) -> f64 {
        let (x, y) = if a <= b { (a, b) } else { (b, a) };
        self.links.get(&format!("{x}-{y}")).copied().unwrap_or(0.0)
    }
}

/// a number in 0..1 fixed by a building and a purpose: decisions where nothing observes are made
/// per building, the same on every build
pub fn draw(b: &Building, what: &str) -> f64 {
    let mut h = std::hash::DefaultHasher::new();
    (&b.fid, b.id, what).hash(&mut h);
    h.finish() as f64 / u64::MAX as f64
}

/// the interior of building `bi` in the map, if it has one
pub fn interior_of(map: &map::schema::Map, bi: usize) -> Option<&map::layers::Interior> {
    map.interiors.iter().find(|i| i.building == bi)
}
