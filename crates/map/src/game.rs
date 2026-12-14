//! The game layer: written by the `game` crate to `game.json` beside `map.json`, never into the map
//! itself (made-up households, cars and animals are not map facts). Coordinates as in the map.
//! A reference to a map object is written `kind:index` (e.g. "prop:12", "building:3",
//! "interior:3/0/furniture:5"); whatever the game made has no such reference.

use crate::gx::Rings;
use crate::schema::Pt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct GameLayer {
    /// the map.json this layer was made from (its `meta.generated_by` and a hash of its bytes)
    pub map: String,
    /// the seed every draw in the layer comes from (defs/game/plan.toml)
    pub seed: u64,
    pub plan: Plan,
    /// the walk grid's frame and counts; the grid itself is made again from the map by
    /// `game::grid::Grid::build` (the same map and defs give the same grid)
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
    /// what no source gave here and was therefore left out or filled (module: what)
    pub notes: Vec<String>,
    /// what the sim's people and pets react to (defs/game/schedule.toml [reflex])
    #[serde(default)]
    pub reflexes: BTreeMap<String, f64>,
}

/// when the game starts and what the day holds
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Plan {
    /// local date and hour the game starts (ISO 8601)
    pub start: String,
    pub days: u32,
    /// hours (local solar time) the sun rises and sets on the first day
    pub sunrise: f64,
    pub sunset: f64,
    /// ISO weekdays (1 Monday .. 7 Sunday) of the weekend, from the place's calendar source
    pub weekend: Vec<u32>,
    /// ISO weekday the bins are collected; `waste_day_from` says whether a source gave it
    pub waste_day: u32,
    pub waste_day_from: String,
    /// operations (defs/game/plan.toml) whose targets exist at the place
    pub operations: Vec<Operation>,
    /// where a player starts: on the largest open ground a person walks, nearest the centre
    pub spawn: Pt,
    /// how people dress on the first day (light, mid, warm), from its length of daylight
    pub clothing: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Operation {
    pub name: String,
    /// the thing kinds it works on, and how many of them the place has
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
    /// cells by class (walk surface classes, blocked, water, barrier, ...)
    pub counts: BTreeMap<String, usize>,
}

/// One graph of the ways between the walk grid and everything off it: doors into buildings, roofs,
/// tree crowns, fence tops, drains, rooms and stairs. Walking on the ground between two nodes is a
/// path on the walk grid; a link is a way the grid does not hold.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Route {
    pub nodes: Vec<Node>,
    pub links: Vec<Link>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Node {
    /// ground, door, indoor, room, roof, tree, fence_top, drain, deck, kerb
    pub kind: String,
    pub p: Pt,
    /// height (m) over the map's datum (the ground's elevation plus what it stands on)
    pub z: f64,
    /// the steepest slope (degrees) of what it stands on: a roof's pitch (0 when level)
    #[serde(default)]
    pub slope: f64,
    /// the map object it belongs to
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    /// enter, stairs, door, climb_wall, climb_tree, climb_pipe, jump, branch, drop, pipe, deck,
    /// along_top
    pub kind: String,
    pub length: f64,
    /// height gained from a to b (negative going down)
    pub rise: f64,
    /// the narrowest gap (m) on the way: a body wider than this cannot use it (0: no limit)
    pub width: f64,
    /// true when the link can also be used from b to a
    pub both: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Roads {
    /// right or left: the side traffic keeps to, and where that was measured
    pub side: String,
    pub side_from: String,
    /// speed (m/s) through a turn sharper than `corner_deg` degrees
    pub corner_speed: f64,
    pub corner_deg: f64,
    pub nodes: Vec<Pt>,
    pub edges: Vec<RoadEdge>,
    /// nodes where a road leaves the map
    pub exits: Vec<usize>,
    /// pedestrian ways: sidewalks beside streets, pedestrian streets and paths
    pub walkways: Vec<Walkway>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct RoadEdge {
    pub a: usize,
    pub b: usize,
    /// the map street it follows; none for a link made here to join a dangling end
    pub street: Option<usize>,
    pub class: String,
    pub line: Vec<Pt>,
    /// lane centre lines: those running a to b, then those running b to a
    pub lanes: Vec<Vec<Pt>>,
    pub forward: usize,
    /// speed (m/s) on the straight (`Roads::corner_speed` at sharp corners)
    pub speed: f64,
    /// a barrier crosses it with no vehicle gate
    pub blocked: bool,
    /// made here to join a dangling end (no street maps it)
    pub inferred: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Walkway {
    /// sidewalk, pedestrian, path
    pub kind: String,
    pub street: Option<usize>,
    pub line: Vec<Pt>,
    pub width: f64,
}

/// one household's home: the building (and dwelling in it), its share of the lot, the door it
/// uses and its kerb point, and who lives there
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Home {
    pub building: usize,
    /// the dwelling's number in its building (0 in a one-dwelling building)
    pub unit: u32,
    pub lot: Option<usize>,
    pub share: Rings,
    pub door: Pt,
    /// "building:<b>/door:<i>" when the door is mapped, empty when chosen here
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub door_from: String,
    pub kerb: Pt,
    /// the walk from the door to the kerb point on the walk grid (empty when there is none)
    pub path: Vec<Pt>,
    /// the part of the share behind the building, away from the street
    pub garden: Rings,
    /// where the household's car stands in its garage, when it has one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garage: Option<Pt>,
    /// a door to the garden where the front door does not reach it (filled)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back_door: Option<Pt>,
    /// the driveway's axis from the street end to the house end, when the lot has a driveway
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<[Pt; 2]>,
    /// counts of things in the front and the back of the share
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub yard: BTreeMap<String, usize>,
    pub residents: Vec<Resident>,
    pub cars: u32,
    /// owner-occupied, where the place's demographics model gives an owner share (filled)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<bool>,
    /// attributes chosen here because nothing observed them
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Resident {
    /// adult roles (commuter, home_worker, shift, carer, student), child, senior, dog, cat
    pub role: String,
    /// a given name common for the year of birth in the place's country (census defs)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub age: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sex: String,
    /// stature (m) and walking and running speed (m/s)
    #[serde(default)]
    pub height: f64,
    #[serde(default)]
    pub walk: f64,
    #[serde(default)]
    pub run: f64,
    pub driver: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub traits: BTreeMap<String, f64>,
    /// a weekday and a weekend day
    #[serde(default)]
    pub week: [Vec<Act>; 2],
}

/// one thing a body does from an hour of the day on
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Act {
    pub at: f64,
    /// sleep, home, work, school, out, garden, bins_out, bins_in, walk_dog, shop, roam, let_out
    pub what: String,
    /// where: "home", "garden", "kerb", "away", "store:<i>", "thing:<i>", "street"
    pub place: String,
}

/// something a body can use: a bin, a bed of plants, a pet bowl, a stash in a fridge, a door
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Thing {
    /// `defs/game/things.toml` kind
    pub kind: String,
    pub p: Pt,
    pub z: f64,
    /// facing (unit vector), when it has a front (a door, a camera)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing: Option<Pt>,
    /// the home it belongs to, when one
    pub home: Option<usize>,
    /// what map object it is (e.g. "prop:12", "interior:3/0/furniture:5"), empty when made here
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
    /// open, shut, full, ... (the kind's states); empty for a thing without states
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    /// meals (or litres of water) it holds now
    #[serde(default)]
    pub stock: f64,
    /// what it sees: reach (m) and half field of view (deg), for a camera
    #[serde(default, skip_serializing_if = "is_zero")]
    pub range: f64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cone: f64,
    /// where a body stands to use it (a bed's tend spot, a play set's approach), when not at it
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
    /// defs/game/things.toml store category
    pub category: String,
    /// opening hours in OSM `opening_hours` syntax
    pub hours: String,
    /// "map" when a source states them, else "filled" (the category's default)
    pub hours_from: String,
    pub door: Pt,
}

/// someone who comes to the neighbourhood without living in it: shop staff, shoppers, passers-by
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
    /// heading (unit vector)
    pub dir: Pt,
    /// garage, drive, kerb, bay
    pub spot: String,
    pub length: f64,
    pub width: f64,
    /// road nodes from the node nearest the car to the nearest exit far enough away (a household
    /// car leaving the map)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub leave: Vec<usize>,
    /// the drive from an off-street spot (garage, drive, bay) to the carriageway, pulled straight
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub out: Vec<Pt>,
    /// the speed (m/s) it drives `out` at
    #[serde(default, skip_serializing_if = "is_zero")]
    pub out_speed: f64,
}

/// vehicles passing along a road path at a headway
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Flow {
    /// car, bus, tram, van, bicycle
    pub kind: String,
    pub path: Vec<Pt>,
    /// seconds between vehicles
    pub headway: f64,
    /// hours of the day it runs
    pub active: [f64; 2],
    pub length: f64,
    pub width: f64,
    /// where the headway comes from: "street:<i>" counts, a class default, a mode default
    pub from: String,
}

/// a species and the occurrence records of it at the place
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Presence {
    pub species: String,
    pub taxon: String,
    pub records: u64,
    pub present: bool,
}

/// a den site: a hole, nest or bed some animal of a species sleeps in
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Den {
    pub species: String,
    /// roof, chimney, hollow, drey, under, bed, earth, sett, burrow, nest
    pub kind: String,
    /// the entrance
    pub p: Pt,
    pub z: f64,
    /// outward direction of the entrance
    pub facing: Pt,
    /// entrance width and height (m)
    pub entrance: [f64; 2],
    /// more entrances (setts, burrows)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Pt>,
    pub sleeps: u32,
    pub nursery: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latrine: Option<Pt>,
    /// the map object it is in, on or under
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Animal {
    pub species: String,
    pub sex: String,
    /// the den it uses most, then the others it uses
    pub core: usize,
    pub dens: Vec<usize>,
    pub kingdom: Option<usize>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Kingdom {
    pub rings: Rings,
    /// named after the street that bounds it longest
    pub name: String,
    /// its seat: a sett, else a nursery of its least common species
    pub seat: Option<usize>,
    pub members: usize,
    pub makeup: BTreeMap<String, usize>,
}
