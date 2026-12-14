//! What the map holds about the land beyond single plants and surfaces: woods, standing water at
//! its level, the season plants are in, and the land beyond the map square (made by
//! crates/observe_land).

use crate::gx::Rings;
use crate::schema::{Pt, Terrain};
use serde::{Deserialize, Serialize};

/// a wood: a body of trees (a mapped wood or forest, or a large body of canopy off residential
/// lots); its crowns are in `trees`, its floor is a surface, its understory shrubs are in `shrubs`
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Wood {
    pub rings: Rings,
    /// median canopy height (m) over the wood, 0 where no canopy source measures it
    pub canopy_height: f64,
    /// share of the wood's ground under canopy
    pub cover: f64,
    /// share of the wood's ground with returns at understory height under the canopy (0 when the
    /// lidar is too sparse to tell; see `understory_seen`)
    pub understory: f64,
    pub understory_seen: bool,
    /// broadleaved, needleleaved, mixed, or empty when not known
    pub leaf: String,
    pub source: String,
}

/// standing or flowing water drawn flat at its level (terrain is never carved)
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Water {
    pub rings: Rings,
    /// pond, pool, river, stream, sea, ...
    pub kind: String,
    /// the water's surface (m) over the terrain datum
    pub level: f64,
    /// how the level was measured: "shore" (median ground along the shoreline), "bed" (lowest
    /// ground along the mapped line), "datum" (no terrain: level 0)
    pub level_from: String,
    pub source: String,
    /// the outline is not observed whole (a width from a definition, a stretch seen only in lidar)
    pub inferred: bool,
}

/// when the place's plants are in leaf, and what the imagery showed
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Season {
    /// days of the year (1-366) deciduous plants leaf out, start to colour and have dropped their
    /// leaves; None when the climate has no cold season that sets them (they are then always in leaf)
    pub leaf_out: Option<u32>,
    pub colour: Option<u32>,
    pub leaf_fall: Option<u32>,
    /// months (1-12) whose grass is dry (summer drought by the climate normals)
    pub dry_months: Vec<u32>,
    /// the year's rain and snow (mm) by the climate normals; None without them
    #[serde(default)]
    pub precip_mm: Option<f64>,
    /// months (1-12) whose mean temperature is at or under freezing (frost works on walls)
    #[serde(default)]
    pub freezing_months: Vec<u32>,
    /// the mean air temperature (C) of each month, January first (people dress for it)
    #[serde(default)]
    pub temp_c: Vec<f64>,
    /// leaf state of deciduous crowns in the orthophoto: "on", "off", or empty when not judged
    pub imagery_leaf: String,
    /// the climate source the calendar comes from; empty when the place has none
    pub source: String,
}

impl Season {
    /// share of its leaves a deciduous plant carries on day `doy`: 1 between leaf-out and the start
    /// of colouring, falling to 0 at leaf fall, 0 until leaf-out (always 1 with no cold season)
    pub fn leaf_share(&self, doy: u32) -> f64 {
        let (Some(on), Some(c), Some(off)) = (self.leaf_out, self.colour, self.leaf_fall) else { return 1.0 };
        // days since leaf-out, wrapping over the year's end (southern places leaf out late in the
        // year); the year is a common one (year 1 is not a leap year: calendar::leap)
        let n = crate::calendar::year_days(1);
        let since = |d: u32| (d.min(n) + n - on) % n;
        let (t, tc, toff) = (since(doy), since(c), since(off));
        if t <= tc {
            1.0
        } else if t < toff {
            1.0 - (t - tc) as f64 / (toff - tc).max(1) as f64
        } else {
            0.0
        }
    }
}

/// the land beyond the map square, at reduced detail, from real data
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Backdrop {
    /// distance (m) from the centre to the edge of the backdrop (square)
    pub reach: f64,
    /// ground elevation over the backdrop square, relative to the map terrain's datum
    pub terrain: Option<Terrain>,
    pub buildings: Vec<FarBuilding>,
    pub trees: Vec<FarTree>,
    pub roads: Vec<FarRoad>,
    /// the land from the backdrop's edge to the horizon
    #[serde(default)]
    pub horizon: Option<Horizon>,
}

/// The land from the backdrop's edge out to the horizon, in rings around the centre: the ground's
/// height (relative to the map's datum) at `bins` bearings on each ring, anticlockwise from east;
/// `z` runs over the bins first, the nearest ring first
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Horizon {
    pub rings: Vec<f64>,
    pub bins: usize,
    pub z: Vec<f32>,
    /// the nodes no raster value reached, filled from their neighbours
    #[serde(default)]
    pub filled: Vec<u32>,
}

impl Horizon {
    /// the node of ring `r` at bin `b`, (x, y, z)
    pub fn node(&self, r: usize, b: usize) -> [f64; 3] {
        let a = std::f64::consts::TAU * (b % self.bins) as f64 / self.bins as f64;
        let d = self.rings[r];
        [d * a.cos(), d * a.sin(), self.z[r * self.bins + b % self.bins] as f64]
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct FarBuilding {
    pub rings: Rings,
    /// height (m) over the ground: stated, else measured from the lidar, else the place's median
    pub height: f64,
    pub inferred: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct FarTree {
    pub p: Pt,
    pub height: f64,
    pub crown: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct FarRoad {
    pub line: Vec<Pt>,
    pub width: f64,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leaf_share_follows_the_calendar() {
        let s = Season { leaf_out: Some(100), colour: Some(280), leaf_fall: Some(320), ..Default::default() };
        assert_eq!(s.leaf_share(50), 0.0);
        assert_eq!(s.leaf_share(200), 1.0);
        assert!((s.leaf_share(300) - 0.5).abs() < 1e-9);
        assert_eq!(s.leaf_share(350), 0.0);
        // a southern calendar wraps over the year's end
        let s = Season { leaf_out: Some(280), colour: Some(100), leaf_fall: Some(140), ..Default::default() };
        assert_eq!(s.leaf_share(10), 1.0);
        assert_eq!(s.leaf_share(200), 0.0);
        assert_eq!(Season::default().leaf_share(10), 1.0);
    }
}
