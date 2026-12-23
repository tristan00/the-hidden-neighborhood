use crate::gx::Rings;
use crate::schema::Pt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct GameLayer {
    pub map: String,
    pub seed: u64,
    pub plan: Plan,
    pub grid: GridInfo,
    pub route: Route,
    pub roads: Roads,
    pub homes: Vec<Home>,
    pub things: Vec<Thing>,
    pub stores: Vec<Store>,
    pub visitors: Vec<Visitor>,
    pub cars: Vec<Car>,
    pub flows: Vec<Flow>,
    pub species: Vec<Presence>,
    pub dens: Vec<Den>,
    pub animals: Vec<Animal>,
    pub kingdoms: Vec<Kingdom>,
    pub notes: Vec<String>,
    #[serde(default)]
    pub reflexes: BTreeMap<String, f64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Plan {
    pub start: String,
    pub days: u32,
    pub sunrise: f64,
    pub sunset: f64,
    pub weekend: Vec<u32>,
    pub waste_day: u32,
    pub waste_day_from: String,
    pub operations: Vec<Operation>,
    pub spawn: Pt,
    pub clothing: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Operation {
    pub name: String,
    pub targets: BTreeMap<String, usize>,
    pub roles: Vec<String>,
    pub night_only: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct GridInfo {
    pub cell: f64,
    pub x0: f64,
    pub y0: f64,
    pub nx: usize,
    pub ny: usize,
    pub counts: BTreeMap<String, usize>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Route {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Node {
    pub kind: String,
    pub p: Pt,
    pub z: f64,
    #[serde(default)]
    pub slope: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    pub kind: String,
    pub length: f64,
    pub rise: f64,
    pub width: f64,
    pub both: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Roads {
    pub side: String,
    pub side_from: String,
    pub corner_speed: f64,
    pub corner_deg: f64,
    pub nodes: Vec<Pt>,
    pub edges: Vec<RoadEdge>,
    pub exits: Vec<usize>,
    pub walkways: Vec<Walkway>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct RoadEdge {
    pub a: usize,
    pub b: usize,
    pub street: Option<usize>,
    pub class: String,
    pub line: Vec<Pt>,
    pub lanes: Vec<Vec<Pt>>,
    pub forward: usize,
    pub speed: f64,
    pub blocked: bool,
    pub inferred: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Walkway {
    pub kind: String,
    pub street: Option<usize>,
    pub line: Vec<Pt>,
    pub width: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Home {
    pub building: usize,
    pub unit: u32,
    pub lot: Option<usize>,
    pub share: Rings,
    pub door: Pt,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub door_from: String,
    pub kerb: Pt,
    pub path: Vec<Pt>,
    pub garden: Rings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garage: Option<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_door: Option<Pt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<[Pt; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub yard: BTreeMap<String, usize>,
    pub residents: Vec<Resident>,
    pub cars: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Resident {
    pub role: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub age: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sex: String,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub walk: f64,
    #[serde(default)]
    pub run: f64,
    pub driver: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub traits: BTreeMap<String, f64>,
    #[serde(default)]
    pub week: [Vec<Act>; 2],
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Act {
    pub at: f64,
    pub what: String,
    pub place: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Thing {
    pub kind: String,
    pub p: Pt,
    pub z: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing: Option<Pt>,
    pub home: Option<usize>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(default)]
    pub stock: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub range: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cone: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Pt>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Store {
    pub building: usize,
    pub name: String,
    pub category: String,
    pub hours: String,
    pub hours_from: String,
    pub door: Pt,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Visitor {
    pub role: String,
    pub store: Option<usize>,
    pub walkway: Option<usize>,
    pub week: [Vec<Act>; 2],
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Car {
    pub home: Option<usize>,
    pub p: Pt,
    pub dir: Pt,
    pub spot: String,
    pub length: f64,
    pub width: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leave: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub out: Vec<Pt>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub out_speed: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Flow {
    pub kind: String,
    pub path: Vec<Pt>,
    pub headway: f64,
    pub active: [f64; 2],
    pub length: f64,
    pub width: f64,
    pub from: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Presence {
    pub species: String,
    pub taxon: String,
    pub records: u64,
    pub present: bool,
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub local_density: f64,
}

fn is_zero_f64(v: &f64) -> bool {
    *v == 0.0
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Den {
    pub species: String,
    pub kind: String,
    pub p: Pt,
    pub z: f64,
    pub facing: Pt,
    pub entrance: [f64; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Pt>,
    pub sleeps: u32,
    pub nursery: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latrine: Option<Pt>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Animal {
    pub species: String,
    pub sex: String,
    pub core: usize,
    pub dens: Vec<usize>,
    pub kingdom: Option<usize>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Kingdom {
    pub rings: Rings,
    pub name: String,
    pub seat: Option<usize>,
    pub members: usize,
    pub makeup: BTreeMap<String, usize>,
}
