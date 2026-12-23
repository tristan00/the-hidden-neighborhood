use crate::gx::Rings;
use crate::schema::Pt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Opening {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<usize>,
    #[serde(default)]
    pub ring: usize,
    pub edge: usize,
    pub along: f64,
    pub sill: f64,
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub reveal: f64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Element {
    pub kind: String,
    pub p: Pt,
    pub dir: Pt,
    pub z: f64,
    pub size: [f64; 3],
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colour: Vec<u8>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Interior {
    pub building: usize,
    pub levels: Vec<Level>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Level {
    pub kind: String,
    pub z: f64,
    pub height: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Rings,
    pub rooms: Vec<Room>,
    pub walls: Vec<InnerWall>,
    pub doors: Vec<InnerDoor>,
    pub stairs: Vec<Stair>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cavities: Vec<Cavity>,
    pub furniture: Vec<crate::schema::Prop>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Room {
    pub kind: String,
    pub rings: Rings,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub floor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<usize>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct InnerWall {
    pub line: Vec<Pt>,
    pub thickness: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct InnerDoor {
    pub p: Pt,
    pub dir: Pt,
    pub width: f64,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<usize>,
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub gap: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Stair {
    pub from: Pt,
    pub to: Pt,
    pub width: f64,
    pub to_level: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<Pt>,
    #[serde(default)]
    pub rise: f64,
    #[serde(default)]
    pub risers: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Cavity {
    pub kind: String,
    pub line: Vec<Pt>,
    pub width: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_level: Option<usize>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Network {
    pub kind: String,
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Node {
    pub kind: String,
    pub p: Pt,
    pub z: f64,
    #[serde(default)]
    pub radius: f64,
    #[serde(default)]
    pub aperture_w: f64,
    #[serde(default)]
    pub aperture_h: f64,
    #[serde(default)]
    pub sump: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub barred: bool,
    #[serde(default)]
    pub facing: Pt,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    pub size: f64,
    #[serde(default)]
    pub from_z: f64,
    #[serde(default)]
    pub to_z: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
}
