use crate::gx::Rings;
use crate::schema::{Pt, Terrain};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Wood {
    pub rings: Rings,
    pub canopy_height: f64,
    pub cover: f64,
    pub understory: f64,
    pub understory_seen: bool,
    pub leaf: String,
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Water {
    pub rings: Rings,
    pub kind: String,
    pub level: f64,
    pub level_from: String,
    pub source: String,
    pub inferred: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Season {
    pub leaf_out: Option<u32>,
    pub colour: Option<u32>,
    pub leaf_fall: Option<u32>,
    pub dry_months: Vec<u32>,
    #[serde(default)]
    pub precip_mm: Option<f64>,
    #[serde(default)]
    pub freezing_months: Vec<u32>,
    #[serde(default)]
    pub temp_c: Vec<f64>,
    pub imagery_leaf: String,
    pub source: String,
}

impl Season {
    pub fn leaf_share(&self, doy: u32) -> f64 {
        let (Some(on), Some(c), Some(off)) = (self.leaf_out, self.colour, self.leaf_fall) else { return 1.0 };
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

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Backdrop {
    pub reach: f64,
    pub terrain: Option<Terrain>,
    pub buildings: Vec<FarBuilding>,
    pub trees: Vec<FarTree>,
    pub roads: Vec<FarRoad>,
    #[serde(default)]
    pub horizon: Option<Horizon>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Horizon {
    pub rings: Vec<f64>,
    pub bins: usize,
    pub z: Vec<f32>,
    #[serde(default)]
    pub filled: Vec<u32>,
}

impl Horizon {
    pub fn node(&self, r: usize, b: usize) -> [f64; 3] {
        let a = std::f64::consts::TAU * (b % self.bins) as f64 / self.bins as f64;
        let d = self.rings[r];
        [d * a.cos(), d * a.sin(), self.z[r * self.bins + b % self.bins] as f64]
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct FarBuilding {
    pub rings: Rings,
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
