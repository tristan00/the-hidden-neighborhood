use crate::gx::Rings;
use crate::land::{FarTree, Season, Wood};
use crate::layers::{Element, Opening};
use crate::schema::{BarrierBase, Business, Fabric, FenceHole, Pt, RoofFace, SideParking, Steps, TransitStop, Tunnel, Wire, YardObject};

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct ObservedWildlife {
    pub species: String,
    pub observations: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taxon_key: Option<u64>,
}
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedMeta {
    pub lat: f64,
    pub lon: f64,
    pub half_size: f64,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curb_height: Option<f64>,
    pub generated_by: String,
    pub attribution: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driving_side: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rates: BTreeMap<String, (f64, String)>,
    #[serde(default)]
    pub known: BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub gaps: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, serde_json::Value>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedTerrain {
    pub cell: f64,
    pub x0: f64,
    pub y0: f64,
    pub nx: usize,
    pub ny: usize,
    pub datum: f64,
    pub z: Vec<Option<f32>>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

impl ObservedTerrain {
    pub fn at(&self, p: Pt) -> Option<f64> {
        if self.nx < 2 || self.ny < 2 || self.z.len() != self.nx * self.ny {
            return None;
        }
        let fx = ((p[0] - self.x0) / self.cell).clamp(0.0, (self.nx - 1) as f64);
        let fy = ((p[1] - self.y0) / self.cell).clamp(0.0, (self.ny - 1) as f64);
        let (i, j) = ((fx as usize).min(self.nx - 2), (fy as usize).min(self.ny - 2));
        let (u, v) = (fx - i as f64, fy - j as f64);
        let z = |a: usize, b: usize| self.z[b * self.nx + a].map(|x| x as f64);
        let (z00, z10, z11, z01) = (z(i, j)?, z(i + 1, j)?, z(i + 1, j + 1)?, z(i, j + 1)?);
        if u >= v {
            Some(z00 + u * (z10 - z00) + v * (z11 - z10))
        } else {
            Some(z00 + v * (z01 - z00) + u * (z11 - z01))
        }
    }
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedStreet {
    pub id: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub class: String,
    pub line: Vec<Pt>,
    pub half: [Option<f64>; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lanes: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oneway: Option<bool>,
    pub verge: [Option<f64>; 2],
    pub sidewalk: [Option<f64>; 2],
    pub sidewalk_present: [Option<bool>; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    pub sidewalk_surface: [Option<String>; 2],
    pub bridge: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curbed: Option<bool>,
    pub shared: bool,
    #[serde(default)]
    pub cycleway: Vec<String>,
    pub cycleway_width: [Option<f64>; 2],
    pub parking: [Option<SideParking>; 2],
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attr_sources: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub context: bool,
    #[serde(default)]
    pub parking_regime: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ObservedDoor {
    pub p: Pt,
    pub dir: Pt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedPart {
    pub rings: Rings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eave: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ridge: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof_dir: Option<Pt>,
    #[serde(default)]
    pub roof_material: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof_colour: Option<[u8; 3]>,
    #[serde(default)]
    pub wall_material: Option<String>,
    #[serde(default)]
    pub wall_colour: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attr_sources: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedBuilding {
    pub id: usize,
    pub fid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    pub rings: Rings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eave: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ridge: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof_dir: Option<Pt>,
    #[serde(default)]
    pub roof_material: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof_colour: Option<[u8; 3]>,
    #[serde(default)]
    pub wall_material: Option<String>,
    #[serde(default)]
    pub wall_colour: Option<[u8; 3]>,
    #[serde(default)]
    pub typology: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub doors: Vec<ObservedDoor>,
    #[serde(default)]
    pub shop: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub business: Vec<Business>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    #[serde(default, rename = "use", skip_serializing_if = "Option::is_none")]
    pub use_: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels_underground: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof_levels: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<ObservedPart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<Opening>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<Element>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roof_faces: Vec<RoofFace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parapet: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overhang: Option<f64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub record: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attr_sources: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedLot {
    pub id: usize,
    pub rings: Rings,
    #[serde(default, rename = "use", skip_serializing_if = "Option::is_none")]
    pub land_use: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buildings: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub street: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frontage: Vec<Vec<Pt>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dwelling: Option<bool>,
    pub source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedSurface {
    pub kind: String,
    pub rings: Rings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot: Option<usize>,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lift: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_use: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedCurb {
    pub line: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowered: Option<bool>,
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ObservedGate {
    pub from: f64,
    pub to: f64,
    pub vehicle: bool,
    pub source: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedBarrier {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    pub line: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gates: Vec<ObservedGate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<FenceHole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot: Option<usize>,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<BarrierBase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub see_through: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attr_sources: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedTree {
    pub p: Pt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crown: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crown_base: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub species: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genus: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf_cycle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trunk: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<String>,
    #[serde(default)]
    pub foliage_habit: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile: Vec<f64>,
    pub source: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attr_sources: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedShrub {
    pub rings: Rings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub species: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedProp {
    pub kind: String,
    pub p: Pt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yaw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub source: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedMarking {
    pub kind: String,
    pub line: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dash: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub source: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedRail {
    pub kind: String,
    pub line: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gauge: Option<f64>,
    pub in_street: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub electrified: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voltage: Option<f64>,
    #[serde(default)]
    pub embedded: bool,
    pub source: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedBridge {
    pub kind: String,
    pub rings: Rings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub line: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deck: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parapet: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parapet_height: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedWater {
    pub rings: Rings,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_from: Option<String>,
    pub source: String,
    pub width_observed: bool,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedFarBuilding {
    pub rings: Rings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedFarRoad {
    pub line: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub class: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedHorizon {
    pub rings: Vec<f64>,
    pub bins: usize,
    pub z: Vec<Option<f32>>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

impl ObservedHorizon {
    pub fn node(&self, r: usize, b: usize) -> [f64; 3] {
        let a = std::f64::consts::TAU * (b % self.bins) as f64 / self.bins as f64;
        let d = self.rings[r];
        [d * a.cos(), d * a.sin(), self.z[r * self.bins + b % self.bins].unwrap_or(0.0) as f64]
    }
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedBackdrop {
    pub reach: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<ObservedTerrain>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buildings: Vec<ObservedFarBuilding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub trees: Vec<FarTree>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roads: Vec<ObservedFarRoad>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon: Option<ObservedHorizon>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedLanduse {
    #[serde(rename = "use")]
    pub use_: String,
    pub rings: Rings,
    pub source: String,
    pub priority: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bcr_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoning_code: Option<String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedPath {
    pub class: String,
    pub line: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_count: Option<u32>,
    #[serde(default)]
    pub steps: bool,
    pub source: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct ObservedArea {
    pub meta: ObservedMeta,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<ObservedTerrain>,
    #[serde(default)]
    pub streets: Vec<ObservedStreet>,
    #[serde(default)]
    pub surfaces: Vec<ObservedSurface>,
    #[serde(default)]
    pub curbs: Vec<ObservedCurb>,
    #[serde(default)]
    pub lots: Vec<ObservedLot>,
    #[serde(default)]
    pub buildings: Vec<ObservedBuilding>,
    #[serde(default)]
    pub barriers: Vec<ObservedBarrier>,
    #[serde(default)]
    pub trees: Vec<ObservedTree>,
    #[serde(default)]
    pub shrubs: Vec<ObservedShrub>,
    #[serde(default)]
    pub props: Vec<ObservedProp>,
    #[serde(default)]
    pub markings: Vec<ObservedMarking>,
    #[serde(default)]
    pub bridges: Vec<ObservedBridge>,
    #[serde(default)]
    pub wires: Vec<Wire>,
    #[serde(default)]
    pub rails: Vec<ObservedRail>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tunnels: Vec<Tunnel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Steps>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub yard_objects: Vec<YardObject>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transit: Vec<TransitStop>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub woods: Vec<Wood>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub water: Vec<ObservedWater>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<Season>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<ObservedBackdrop>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub landuse: Vec<ObservedLanduse>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Rings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<ObservedPath>,
    #[serde(default)]
    pub fabric: Fabric,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wildlife: Vec<ObservedWildlife>,
}

fn opt_str(s: &str) -> Option<String> {
    (!s.is_empty() && s != "unknown").then(|| s.to_string())
}

fn opt_col(c: &[u8]) -> Option<[u8; 3]> {
    (c.len() >= 3).then(|| [c[0], c[1], c[2]])
}

impl ObservedArea {
    pub fn to_unfilled_map(&self) -> crate::schema::Map {
        use crate::land::{Backdrop, FarBuilding, FarRoad, Horizon};
        use crate::schema::*;
        let mark_none = |inf: &mut Vec<String>, k: &str, missing: bool| {
            if missing {
                inf.push(format!("__none:{k}"));
            }
        };
        let terrain = self.terrain.as_ref().map(|t| {
            let mut filled = vec![];
            let z = t
                .z
                .iter()
                .enumerate()
                .map(|(i, v)| match v {
                    Some(x) => *x,
                    None => {
                        filled.push(i as u32);
                        0.0
                    }
                })
                .collect();
            Terrain { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, datum: t.datum, z, filled }
        });
        let streets = self
            .streets
            .iter()
            .map(|s| {
                let mut inf = vec![];
                mark_none(&mut inf, "half_0", s.half[0].is_none());
                mark_none(&mut inf, "half_1", s.half[1].is_none());
                mark_none(&mut inf, "lanes", s.lanes.is_none());
                mark_none(&mut inf, "oneway", s.oneway.is_none());
                mark_none(&mut inf, "verge_0", s.verge[0].is_none());
                mark_none(&mut inf, "verge_1", s.verge[1].is_none());
                mark_none(&mut inf, "sidewalk_0", s.sidewalk[0].is_none());
                mark_none(&mut inf, "sidewalk_1", s.sidewalk[1].is_none());
                mark_none(&mut inf, "curbed", s.curbed.is_none());
                if s.curbed == Some(true) {
                    inf.push("__set:curbed".into());
                }
                if let Some(p) = s.sidewalk_present[0] {
                    inf.push(format!("__sp0:{p}"));
                }
                if let Some(p) = s.sidewalk_present[1] {
                    inf.push(format!("__sp1:{p}"));
                }
                let mut attrs = s.attrs.clone();
                if let Some(sws) = &s.sidewalk_surface[0] {
                    attrs.insert("__sw_surf0".into(), sws.clone());
                }
                if let Some(sws) = &s.sidewalk_surface[1] {
                    attrs.insert("__sw_surf1".into(), sws.clone());
                }
                if !s.source.is_empty() {
                    attrs.insert("__source".into(), s.source.clone());
                }
                Street {
                    id: s.id,
                    name: s.name.clone().unwrap_or_default(),
                    class: s.class.clone(),
                    line: s.line.clone(),
                    half: [s.half[0].unwrap_or(0.0), s.half[1].unwrap_or(0.0)],
                    lanes: s.lanes.unwrap_or(0),
                    oneway: s.oneway.unwrap_or(false),
                    verge: [s.verge[0].unwrap_or(0.0), s.verge[1].unwrap_or(0.0)],
                    sidewalk: [s.sidewalk[0].unwrap_or(0.0), s.sidewalk[1].unwrap_or(0.0)],
                    surface: s.surface.clone().unwrap_or_default(),
                    bridge: s.bridge,
                    cycleway: s.cycleway.clone(),
                    cycleway_width: [s.cycleway_width[0].unwrap_or(0.0), s.cycleway_width[1].unwrap_or(0.0)],
                    parking: [s.parking[0].clone().unwrap_or_default(), s.parking[1].clone().unwrap_or_default()],
                    attrs,
                    inferred: inf,
                    filled: vec![],
                    context: s.context,
                    parking_regime: s.parking_regime.clone(),
                }
            })
            .collect();
        let buildings = self
            .buildings
            .iter()
            .map(|b| {
                let mut inf = vec![];
                mark_none(&mut inf, "kind", b.kind.is_none());
                mark_none(&mut inf, "class", b.class.is_none());
                mark_none(&mut inf, "base", b.base.is_none());
                mark_none(&mut inf, "eave", b.eave.is_none());
                mark_none(&mut inf, "ridge", b.ridge.is_none());
                mark_none(&mut inf, "levels", b.levels.is_none());
                mark_none(&mut inf, "roof", b.roof.is_none());
                mark_none(&mut inf, "roof_dir", b.roof_dir.is_none());
                mark_none(&mut inf, "roof_material", b.roof_material.is_none());
                mark_none(&mut inf, "wall_material", b.wall_material.is_none());
                let mut attrs = b.attrs.clone();
                if !b.source.is_empty() {
                    attrs.insert("__source".into(), b.source.clone());
                }
                for (k, v) in &b.attr_sources {
                    attrs.insert(format!("__src:{k}"), v.clone());
                }
                Building {
                    id: b.id,
                    fid: b.fid.clone(),
                    kind: b.kind.clone().unwrap_or_default(),
                    class: b.class.clone().unwrap_or_default(),
                    rings: b.rings.clone(),
                    base: b.base.unwrap_or(0.0),
                    eave: b.eave.unwrap_or(0.0),
                    ridge: b.ridge.unwrap_or(0.0),
                    levels: b.levels.unwrap_or(0.0),
                    roof: b.roof.clone().unwrap_or_default(),
                    roof_dir: b.roof_dir.unwrap_or([1.0, 0.0]),
                    roof_material: b.roof_material.clone().unwrap_or_default(),
                    roof_colour: b.roof_colour.map(|c| c.to_vec()).unwrap_or_default(),
                    wall_material: b.wall_material.clone().unwrap_or_default(),
                    wall_colour: b.wall_colour.map(|c| c.to_vec()).unwrap_or_default(),
                    doors: b
                        .doors
                        .iter()
                        .map(|d| Door { p: d.p, dir: d.dir, width: d.width.unwrap_or(0.0), height: d.height.unwrap_or(0.0), kind: d.kind.clone(), inferred: false, filled_by: String::new() })
                        .collect(),
                    shop: b.shop,
                    business: b.business.clone(),
                    inferred: inf,
                    year: b.year,
                    use_: b.use_.clone().unwrap_or_default(),
                    units: b.units,
                    levels_underground: b.levels_underground,
                    roof_levels: b.roof_levels,
                    parts: b
                        .parts
                        .iter()
                        .map(|p| Part {
                            rings: p.rings.clone(),
                            base: p.base.unwrap_or(-1.0),
                            eave: p.eave.unwrap_or(-1.0),
                            ridge: p.ridge.unwrap_or(-1.0),
                            levels: p.levels.unwrap_or(0.0),
                            roof: p.roof.clone().unwrap_or_default(),
                            roof_dir: p.roof_dir.unwrap_or([0.0, 0.0]),
                            roof_material: p.roof_material.clone().unwrap_or_default(),
                            roof_colour: p.roof_colour.map(|c| c.to_vec()).unwrap_or_default(),
                            wall_material: p.wall_material.clone().unwrap_or_default(),
                            wall_colour: p.wall_colour.map(|c| c.to_vec()).unwrap_or_default(),
                            source: p.source.clone(),
                            inferred: vec![],
                        })
                        .collect(),
                    filled: vec![],
                    floor: None,
                    openings: b.openings.clone(),
                    elements: b.elements.clone(),
                    roof_faces: b.roof_faces.clone(),
                    parapet: b.parapet,
                    typology: b.typology.clone(),
                    open: b.open,
                    attached_to: None,
                    record: b.record.clone(),
                    ground: b.ground,
                    overhang: b.overhang,
                    wells: vec![],
                    attrs,
                }
            })
            .collect();
        let surfaces = self
            .surfaces
            .iter()
            .map(|s| Surface {
                kind: s.kind.clone(),
                rings: s.rings.clone(),
                lot: s.lot,
                inferred: false,
                source: s.source.clone(),
                lift: s.lift.unwrap_or(-1.0),
                area_use: s.area_use.clone().unwrap_or_default(),
                filled_by: String::new(),
                material: s.material.clone().unwrap_or_default(),
                colour: s.colour.map(|c| c.to_vec()).unwrap_or_default(),
            })
            .collect();
        let curbs = self
            .curbs
            .iter()
            .map(|c| Curb { line: c.line.clone(), height: c.height.unwrap_or(-1.0), lowered: c.lowered.unwrap_or(false), inferred: c.lowered.is_none(), filled_by: String::new() })
            .collect();
        let lots = self
            .lots
            .iter()
            .map(|l| Lot {
                id: l.id,
                rings: l.rings.clone(),
                land_use: l.land_use.clone().unwrap_or_default(),
                house: None,
                buildings: l.buildings.clone(),
                street: l.street,
                frontage: l.frontage.clone(),
                driveway: false,
                source: l.source.clone(),
                flags: l.flags.clone(),
                barriers: vec![],
                attrs: l.attrs.clone(),
                filled: vec![],
                facts: l.facts.clone(),
                dwelling: l.dwelling,
                yards: vec![],
            })
            .collect();
        let barriers = self
            .barriers
            .iter()
            .map(|b| Barrier {
                kind: b.kind.clone(),
                material: b.material.clone().unwrap_or_default(),
                line: b.line.clone(),
                height: b.height.unwrap_or(-1.0),
                gates: b.gates.iter().map(|g| Gate { from: g.from, to: g.to, vehicle: g.vehicle, inferred: false, filled_by: String::new() }).collect(),
                holes: b.holes.clone(),
                lot: b.lot,
                inferred: false,
                source: b.source.clone(),
                form: b.form.clone().unwrap_or_default(),
                base: b.base.clone(),
                thickness: b.thickness,
                see_through: b.see_through,
                attr_src: b.attr_sources.clone(),
                filled_by: String::new(),
                colour: b.colour.map(|c| c.to_vec()).unwrap_or_default(),
                neighbour: None,
                attrs: b.attrs.clone(),
            })
            .collect();
        let trees = self
            .trees
            .iter()
            .map(|t| Tree {
                p: t.p,
                height: t.height.unwrap_or(-1.0),
                crown: t.crown.unwrap_or(-1.0),
                crown_base: t.crown_base.unwrap_or(-1.0),
                leaf: t.leaf.clone().unwrap_or_default(),
                species: t.species.clone().unwrap_or_default(),
                genus: t.genus.clone().unwrap_or_default(),
                leaf_cycle: t.leaf_cycle.clone().unwrap_or_default(),
                trunk: t.trunk.unwrap_or(-1.0),
                form: t.form.clone().unwrap_or_default(),
                form_from: t.attr_sources.get("form").cloned().unwrap_or_default(),
                profile: t.profile.clone(),
                source: t.source.clone(),
                inferred: false,
                filled_by: String::new(),
            })
            .collect();
        let shrubs = self
            .shrubs
            .iter()
            .map(|s| Shrub { rings: s.rings.clone(), height: s.height.unwrap_or(-1.0), source: s.source.clone(), species: s.species.clone().unwrap_or_default(), form: s.form.clone().unwrap_or_default(), inferred: false, filled_by: String::new() })
            .collect();
        let props = self
            .props
            .iter()
            .map(|p| Prop { kind: p.kind.clone(), p: p.p, yaw: p.yaw.unwrap_or(f64::NAN), height: p.height.unwrap_or(-1.0), text: p.text.clone().unwrap_or_default(), source: p.source.clone(), inferred: false, attrs: p.attrs.clone(), filled_by: String::new() })
            .collect();
        let markings = self
            .markings
            .iter()
            .map(|m| Marking { kind: m.kind.clone(), line: m.line.clone(), width: m.width.unwrap_or(-1.0), dash: m.dash.unwrap_or([-1.0, -1.0]), color: m.color.clone().unwrap_or_default(), inferred: false, filled_by: String::new(), attrs: m.attrs.clone() })
            .collect();
        let bridges = self
            .bridges
            .iter()
            .map(|b| Bridge { kind: b.kind.clone(), rings: b.rings.clone(), line: b.line.clone(), deck: b.deck.clone(), deck_from: b.deck_from.clone().unwrap_or_default(), parapet: b.parapet.clone().unwrap_or_default(), parapet_height: b.parapet_height.unwrap_or(-1.0), inferred: vec![] })
            .collect();
        let rails = self
            .rails
            .iter()
            .map(|r| Rail { kind: r.kind.clone(), line: r.line.clone(), gauge: r.gauge.unwrap_or(-1.0), in_street: r.in_street, inferred: false })
            .collect();
        let water = self
            .water
            .iter()
            .map(|w| crate::land::Water { rings: w.rings.clone(), kind: w.kind.clone(), level: w.level.unwrap_or(f64::NAN), level_from: w.level_from.clone().unwrap_or_default(), source: w.source.clone(), inferred: !w.width_observed })
            .collect();
        let backdrop = self.backdrop.as_ref().map(|bk| Backdrop {
            reach: bk.reach,
            terrain: bk.terrain.as_ref().map(|t| {
                let mut filled = vec![];
                let z = t.z.iter().enumerate().map(|(i, v)| match v { Some(x) => *x, None => { filled.push(i as u32); 0.0 } }).collect();
                Terrain { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, datum: t.datum, z, filled }
            }),
            buildings: bk.buildings.iter().map(|b| FarBuilding { rings: b.rings.clone(), height: b.height.unwrap_or(-1.0), inferred: false }).collect(),
            trees: bk.trees.clone(),
            roads: bk.roads.iter().map(|r| FarRoad { line: r.line.clone(), width: r.width.unwrap_or(-1.0) }).collect(),
            horizon: bk.horizon.as_ref().map(|h| {
                let mut filled = vec![];
                let z = h.z.iter().enumerate().map(|(i, v)| match v { Some(x) => *x, None => { filled.push(i as u32); 0.0 } }).collect();
                Horizon { rings: h.rings.clone(), bins: h.bins, z, filled }
            }),
        });
        let mut known = self.meta.known.clone();
        if !self.wildlife.is_empty() {
            if let Ok(encoded) = serde_json::to_string(&self.wildlife) {
                known.insert("__wildlife".into(), vec![encoded]);
            }
        }
        Map {
            meta: Meta {
                lat: self.meta.lat,
                lon: self.meta.lon,
                half_size: self.meta.half_size,
                label: self.meta.label.clone(),
                curb_height: self.meta.curb_height.unwrap_or(-1.0),
                generated_by: self.meta.generated_by.clone(),
                attribution: self.meta.attribution.clone(),
                driving_side: self.meta.driving_side.clone().unwrap_or_default(),
                rates: self.meta.rates.clone(),
                known,
                fabric: self.fabric.clone(),
            },
            streets,
            surfaces,
            curbs,
            lots,
            buildings,
            barriers,
            trees,
            shrubs,
            props,
            markings,
            bridges,
            wires: self.wires.clone(),
            rails,
            tunnels: self.tunnels.clone(),
            steps: self.steps.clone(),
            yard_objects: self.yard_objects.clone(),
            transit: self.transit.clone(),
            terrain,
            woods: self.woods.clone(),
            water,
            season: self.season.clone(),
            backdrop,
            interiors: vec![],
            networks: vec![],
            underpasses: vec![],
            passages: vec![],
        }
    }

    pub fn from_unfilled_map(m: &crate::schema::Map, ledger: &crate::ledger::Ledger) -> Self {
        let has = |inf: &[String], k: &str| inf.iter().any(|x| x == k);
        let terrain = m.terrain.as_ref().map(|t| {
            let mut missing = vec![false; t.z.len()];
            for &i in &t.filled {
                if let Some(slot) = missing.get_mut(i as usize) {
                    *slot = true;
                }
            }
            ObservedTerrain {
                cell: t.cell,
                x0: t.x0,
                y0: t.y0,
                nx: t.nx,
                ny: t.ny,
                datum: t.datum,
                z: t.z.iter().enumerate().map(|(i, v)| (!missing[i]).then_some(*v)).collect(),
                source: String::new(),
            }
        });
        let streets = m
            .streets
            .iter()
            .map(|s| {
                let mut attrs = s.attrs.clone();
                let source = attrs.remove("__source").unwrap_or_default();
                let sw0 = attrs.remove("__sw_surf0");
                let sw1 = attrs.remove("__sw_surf1");
                let sp = |tag: &str| {
                    if has(&s.inferred, &format!("{tag}:true")) {
                        Some(true)
                    } else if has(&s.inferred, &format!("{tag}:false")) {
                        Some(false)
                    } else {
                        None
                    }
                };
                let curbed = if has(&s.inferred, "__none:curbed") {
                    None
                } else if has(&s.inferred, "__set:curbed") {
                    Some(true)
                } else {
                    Some(false)
                };
                ObservedStreet {
                    id: s.id,
                    name: opt_str(&s.name),
                    class: s.class.clone(),
                    line: s.line.clone(),
                    half: [(!has(&s.inferred, "__none:half_0")).then_some(s.half[0]), (!has(&s.inferred, "__none:half_1")).then_some(s.half[1])],
                    lanes: (!has(&s.inferred, "__none:lanes")).then_some(s.lanes),
                    oneway: (!has(&s.inferred, "__none:oneway")).then_some(s.oneway),
                    verge: [(!has(&s.inferred, "__none:verge_0")).then_some(s.verge[0]), (!has(&s.inferred, "__none:verge_1")).then_some(s.verge[1])],
                    sidewalk: [(!has(&s.inferred, "__none:sidewalk_0")).then_some(s.sidewalk[0]), (!has(&s.inferred, "__none:sidewalk_1")).then_some(s.sidewalk[1])],
                    sidewalk_present: [sp("__sp0"), sp("__sp1")],
                    surface: opt_str(&s.surface),
                    sidewalk_surface: [sw0, sw1],
                    bridge: s.bridge,
                    curbed,
                    shared: s.class == "pedestrian" || s.class == "living_street",
                    cycleway: s.cycleway.clone(),
                    cycleway_width: [(s.cycleway_width[0] > 0.0).then_some(s.cycleway_width[0]), (s.cycleway_width[1] > 0.0).then_some(s.cycleway_width[1])],
                    parking: [(!s.parking[0].position.is_empty()).then(|| s.parking[0].clone()), (!s.parking[1].position.is_empty()).then(|| s.parking[1].clone())],
                    attrs,
                    source,
                    attr_sources: Default::default(),
                    context: s.context,
                    parking_regime: s.parking_regime.clone(),
                }
            })
            .collect();
        let buildings = m
            .buildings
            .iter()
            .map(|b| {
                let mut attrs = BTreeMap::new();
                let mut source = String::new();
                let mut attr_sources = BTreeMap::new();
                for (k, v) in &b.attrs {
                    if k == "__source" {
                        source = v.clone();
                    } else if let Some(ak) = k.strip_prefix("__src:") {
                        attr_sources.insert(ak.to_string(), v.clone());
                    } else {
                        attrs.insert(k.clone(), v.clone());
                    }
                }
                ObservedBuilding {
                    id: b.id,
                    fid: b.fid.clone(),
                    kind: (!has(&b.inferred, "__none:kind")).then(|| b.kind.clone()).and_then(|x| opt_str(&x)),
                    class: (!has(&b.inferred, "__none:class")).then(|| b.class.clone()).and_then(|x| opt_str(&x)),
                    rings: b.rings.clone(),
                    base: (!has(&b.inferred, "__none:base")).then_some(b.base),
                    eave: (!has(&b.inferred, "__none:eave")).then_some(b.eave),
                    ridge: (!has(&b.inferred, "__none:ridge")).then_some(b.ridge),
                    levels: (!has(&b.inferred, "__none:levels")).then_some(b.levels),
                    roof: (!has(&b.inferred, "__none:roof")).then(|| b.roof.clone()).and_then(|x| opt_str(&x)),
                    roof_dir: (!has(&b.inferred, "__none:roof_dir")).then_some(b.roof_dir),
                    roof_material: (!has(&b.inferred, "__none:roof_material")).then(|| b.roof_material.clone()).and_then(|x| opt_str(&x)),
                    roof_colour: opt_col(&b.roof_colour),
                    wall_material: (!has(&b.inferred, "__none:wall_material")).then(|| b.wall_material.clone()).and_then(|x| opt_str(&x)),
                    wall_colour: opt_col(&b.wall_colour),
                    doors: b.doors.iter().map(|d| ObservedDoor { p: d.p, dir: d.dir, width: (d.width > 0.0).then_some(d.width), height: (d.height > 0.0).then_some(d.height), kind: d.kind.clone(), source: String::new() }).collect(),
                    shop: b.shop,
                    business: b.business.clone(),
                    year: b.year,
                    use_: opt_str(&b.use_),
                    units: b.units,
                    levels_underground: b.levels_underground,
                    roof_levels: b.roof_levels,
                    parts: b.parts.iter().map(|p| ObservedPart {
                        rings: p.rings.clone(),
                        base: (p.base >= 0.0).then_some(p.base),
                        eave: (p.eave >= 0.0).then_some(p.eave),
                        ridge: (p.ridge >= 0.0).then_some(p.ridge),
                        levels: (p.levels > 0.0).then_some(p.levels),
                        roof: opt_str(&p.roof),
                        roof_dir: (p.roof_dir != [0.0, 0.0]).then_some(p.roof_dir),
                        roof_material: opt_str(&p.roof_material),
                        roof_colour: opt_col(&p.roof_colour),
                        wall_material: opt_str(&p.wall_material),
                        wall_colour: opt_col(&p.wall_colour),
                        source: p.source.clone(),
                        attr_sources: Default::default(),
                    }).collect(),
                    openings: b.openings.clone(),
                    elements: b.elements.clone(),
                    roof_faces: b.roof_faces.clone(),
                    parapet: b.parapet,
                    typology: b.typology.clone(),
                    open: b.open,
                    ground: b.ground,
                    overhang: b.overhang,
                    record: b.record.clone(),
                    attrs,
                    source,
                    attr_sources,
                }
            })
            .collect();
        let mut known = m.meta.known.clone();
        let wildlife: Vec<ObservedWildlife> = known
            .remove("__wildlife")
            .and_then(|v| v.into_iter().next())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        ObservedArea {
            meta: ObservedMeta {
                lat: m.meta.lat,
                lon: m.meta.lon,
                half_size: m.meta.half_size,
                label: m.meta.label.clone(),
                curb_height: (m.meta.curb_height >= 0.0).then_some(m.meta.curb_height),
                generated_by: m.meta.generated_by.clone(),
                attribution: m.meta.attribution.clone(),
                driving_side: opt_str(&m.meta.driving_side),
                rates: m.meta.rates.clone(),
                known,
                gaps: ledger.gaps.clone(),
                params: ledger.params.iter().map(|(k, v)| (k.clone(), v.value.clone())).collect(),
            },
            terrain,
            streets,
            surfaces: m.surfaces.iter().map(|s| ObservedSurface {
                kind: s.kind.clone(),
                rings: s.rings.clone(),
                lot: s.lot,
                source: s.source.clone(),
                lift: (s.lift >= 0.0).then_some(s.lift),
                area_use: opt_str(&s.area_use),
                material: opt_str(&s.material),
                colour: opt_col(&s.colour),
            }).collect(),
            curbs: m.curbs.iter().map(|c| ObservedCurb { line: c.line.clone(), height: (c.height >= 0.0).then_some(c.height), lowered: (!c.inferred).then_some(c.lowered), source: String::new() }).collect(),
            lots: m.lots.iter().map(|l| ObservedLot {
                id: l.id,
                rings: l.rings.clone(),
                land_use: opt_str(&l.land_use),
                buildings: l.buildings.clone(),
                street: l.street,
                frontage: l.frontage.clone(),
                dwelling: l.dwelling,
                source: l.source.clone(),
                flags: l.flags.clone(),
                attrs: l.attrs.clone(),
                facts: l.facts.clone(),
            }).collect(),
            buildings,
            barriers: m.barriers.iter().map(|b| ObservedBarrier {
                kind: b.kind.clone(),
                material: opt_str(&b.material),
                line: b.line.clone(),
                height: (b.height >= 0.0).then_some(b.height),
                gates: b.gates.iter().map(|g| ObservedGate { from: g.from, to: g.to, vehicle: g.vehicle, source: String::new() }).collect(),
                holes: b.holes.clone(),
                lot: b.lot,
                source: b.source.clone(),
                form: opt_str(&b.form),
                base: b.base.clone(),
                thickness: b.thickness,
                see_through: b.see_through,
                colour: opt_col(&b.colour),
                attr_sources: b.attr_src.clone(),
                attrs: b.attrs.clone(),
            }).collect(),
            trees: m.trees.iter().map(|t| ObservedTree {
                p: t.p,
                height: (t.height >= 0.0).then_some(t.height),
                crown: (t.crown >= 0.0).then_some(t.crown),
                crown_base: (t.crown_base >= 0.0).then_some(t.crown_base),
                leaf: opt_str(&t.leaf),
                species: opt_str(&t.species),
                genus: opt_str(&t.genus),
                leaf_cycle: opt_str(&t.leaf_cycle),
                trunk: (t.trunk >= 0.0).then_some(t.trunk),
                form: opt_str(&t.form),
                foliage_habit: None,
                profile: t.profile.clone(),
                source: t.source.clone(),
                attr_sources: Default::default(),
            }).collect(),
            shrubs: m.shrubs.iter().map(|s| ObservedShrub {
                rings: s.rings.clone(),
                height: (s.height >= 0.0).then_some(s.height),
                source: s.source.clone(),
                species: opt_str(&s.species),
                form: opt_str(&s.form),
            }).collect(),
            props: m.props.iter().map(|p| ObservedProp {
                kind: p.kind.clone(),
                p: p.p,
                yaw: p.yaw.is_finite().then_some(p.yaw),
                height: (p.height >= 0.0).then_some(p.height),
                text: opt_str(&p.text),
                source: p.source.clone(),
                attrs: p.attrs.clone(),
            }).collect(),
            markings: m.markings.iter().map(|mk| ObservedMarking {
                kind: mk.kind.clone(),
                line: mk.line.clone(),
                width: (mk.width >= 0.0).then_some(mk.width),
                dash: (mk.dash[0] >= 0.0).then_some(mk.dash),
                color: opt_str(&mk.color),
                source: String::new(),
                attrs: mk.attrs.clone(),
            }).collect(),
            bridges: m.bridges.iter().map(|b| ObservedBridge {
                kind: b.kind.clone(),
                rings: b.rings.clone(),
                line: b.line.clone(),
                deck: b.deck.clone(),
                deck_from: opt_str(&b.deck_from),
                parapet: opt_str(&b.parapet),
                parapet_height: (b.parapet_height >= 0.0).then_some(b.parapet_height),
                source: String::new(),
            }).collect(),
            wires: m.wires.clone(),
            rails: m.rails.iter().map(|r| ObservedRail {
                kind: r.kind.clone(),
                line: r.line.clone(),
                gauge: (r.gauge >= 0.0).then_some(r.gauge),
                in_street: r.in_street,
                electrified: None,
                voltage: None,
                embedded: false,
                source: String::new(),
            }).collect(),
            tunnels: m.tunnels.clone(),
            steps: m.steps.clone(),
            yard_objects: m.yard_objects.clone(),
            transit: m.transit.clone(),
            woods: m.woods.clone(),
            water: m.water.iter().map(|w| ObservedWater {
                rings: w.rings.clone(),
                kind: w.kind.clone(),
                level: w.level.is_finite().then_some(w.level),
                level_from: opt_str(&w.level_from),
                source: w.source.clone(),
                width_observed: !w.inferred,
            }).collect(),
            season: m.season.clone(),
            backdrop: m.backdrop.as_ref().map(|bk| ObservedBackdrop {
                reach: bk.reach,
                terrain: bk.terrain.as_ref().map(|t| {
                    let mut missing = vec![false; t.z.len()];
                    for &i in &t.filled {
                        if let Some(slot) = missing.get_mut(i as usize) {
                            *slot = true;
                        }
                    }
                    ObservedTerrain { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, datum: t.datum, z: t.z.iter().enumerate().map(|(i, v)| (!missing[i]).then_some(*v)).collect(), source: String::new() }
                }),
                buildings: bk.buildings.iter().map(|b| ObservedFarBuilding { rings: b.rings.clone(), height: (b.height >= 0.0).then_some(b.height), source: String::new() }).collect(),
                trees: bk.trees.clone(),
                roads: bk.roads.iter().map(|r| ObservedFarRoad { line: r.line.clone(), width: (r.width >= 0.0).then_some(r.width), class: String::new(), source: String::new() }).collect(),
                horizon: bk.horizon.as_ref().map(|h| {
                    let mut missing = vec![false; h.z.len()];
                    for &i in &h.filled {
                        if let Some(slot) = missing.get_mut(i as usize) {
                            *slot = true;
                        }
                    }
                    ObservedHorizon { rings: h.rings.clone(), bins: h.bins, z: h.z.iter().enumerate().map(|(i, v)| (!missing[i]).then_some(*v)).collect(), source: String::new() }
                }),
            }),
            landuse: vec![],
            blocks: vec![],
            paths: vec![],
            fabric: m.meta.fabric.clone(),
            wildlife,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unobserved_stage1_attributes_serialize_as_null() {
        let area = ObservedArea {
            streets: vec![ObservedStreet { id: 1, class: "residential".into(), ..Default::default() }],
            buildings: vec![ObservedBuilding { id: 1, ..Default::default() }],
            trees: vec![ObservedTree::default()],
            ..Default::default()
        };
        let v = serde_json::to_value(&area).unwrap();
        for k in ["wall_regime", "roof_regime", "demographic_regime", "frontage_enclosure", "era_regime", "climate_biome", "utility_overhead", "marking_convention"] {
            assert_eq!(v["fabric"].get(k), Some(&serde_json::Value::Null), "fabric.{k}");
        }
        assert_eq!(v["buildings"][0].get("wall_material"), Some(&serde_json::Value::Null));
        assert_eq!(v["buildings"][0].get("wall_colour"), Some(&serde_json::Value::Null));
        assert_eq!(v["buildings"][0].get("roof_material"), Some(&serde_json::Value::Null));
        assert_eq!(v["buildings"][0].get("typology"), Some(&serde_json::Value::Null));
        assert_eq!(v["trees"][0].get("foliage_habit"), Some(&serde_json::Value::Null));
        assert_eq!(v["streets"][0].get("parking_regime"), Some(&serde_json::Value::Null));
    }

    #[test]
    fn to_unfilled_map_preserves_wildlife_and_transit_round_trip() {
        let area = ObservedArea {
            transit: vec![TransitStop {
                p: [1.0, 2.0],
                name: "Central".into(),
                mode: "bus".into(),
                routes: "12".into(),
                headways: vec![[7.0, 19.0, 600.0]],
                source: "gtfs".into(),
            }],
            wildlife: vec![ObservedWildlife {
                species: "Vulpes vulpes".into(),
                observations: 42,
                class_name: Some("Mammalia".into()),
                order: Some("Carnivora".into()),
                family: Some("Canidae".into()),
                group: Some("mammals".into()),
                taxon_key: Some(5219243),
            }],
            ..Default::default()
        };
        let m = area.to_unfilled_map();
        assert_eq!(m.transit.len(), 1);
        assert_eq!(m.transit[0].name, "Central");
        let back = ObservedArea::from_unfilled_map(&m, &crate::ledger::Ledger::default());
        assert!(!back.meta.known.contains_key("__wildlife"));
        assert_eq!(back.transit.len(), 1);
        assert_eq!(back.wildlife, area.wildlife);
    }
}
