//! The game layer: written by the `game` crate to `game.json` beside `map.json`, never into the map
//! itself (made-up households, cars and animals are not map facts). Coordinates as in the map.

use crate::gx::Rings;
use crate::schema::Pt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct GameLayer {
    /// the map.json this layer was made from (its `meta.generated_by` and a hash of its bytes)
    pub map: String,
    pub homes: Vec<Home>,
    pub things: Vec<Thing>,
    pub dens: Vec<Den>,
    pub kingdoms: Vec<Kingdom>,
}

/// a household's home: the building, its share of the lot, the door it uses and its kerb point
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Home {
    pub building: usize,
    pub lot: Option<usize>,
    pub share: Rings,
    pub door: Pt,
    pub kerb: Pt,
    pub residents: Vec<Resident>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Resident {
    /// adult, child, senior, dog, cat
    pub role: String,
    pub age: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub traits: BTreeMap<String, f64>,
}

/// something a body can use: a bin, a bed of plants, a pet bowl, a stash in a fridge
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Thing {
    /// `defs/game/things.toml` kind
    pub kind: String,
    pub p: Pt,
    pub z: f64,
    /// the home it belongs to, when one
    pub home: Option<usize>,
    /// what map object it is (e.g. "prop:12", "interior:3/0/furniture:5"), empty when made here
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Den {
    pub species: String,
    /// roof, chimney, hollow, drey, under, earth, burrow, ...
    pub kind: String,
    pub p: Pt,
    pub z: f64,
    /// what map object it is in or under
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Kingdom {
    pub rings: Rings,
    pub name: String,
}
