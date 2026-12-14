//! What the map holds beyond what is observed outside: openings and facade elements on buildings,
//! interiors, and networks (drains, power, telecom). Each object that nothing observes names the
//! fill module that made it in `filled_by`; empty means observed or inferred from observation.

use crate::gx::Rings;
use crate::schema::Pt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// an opening in a wall: a window, door, shopfront, garage door, vent
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Opening {
    /// window, door, shopfront, garage_door, vent, ... (`defs/fill/facade.toml` kinds)
    pub kind: String,
    /// the building part whose walls hold it (index into `parts`); none: the building's own rings
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<usize>,
    /// the ring (index into the building's or the part's `rings`; 0 the outline)
    #[serde(default)]
    pub ring: usize,
    /// the wall: the edge of that ring from its point `edge` to the next
    pub edge: usize,
    /// distance (m) of the opening's centre along that edge from its first point; an opening on a
    /// run of nearly straight edges (a curved wall) may reach on past the edge's ends
    pub along: f64,
    /// height (m) of the opening's bottom over the base of the building (or of its part)
    pub sill: f64,
    pub width: f64,
    pub height: f64,
    /// how deep (m) the frame sits behind the wall face
    #[serde(default)]
    pub reveal: f64,
    /// form keys the renderer draws by (frame, bars, panes, shutter, ...)
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    /// the source that observed it, when one did
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
}

/// something built onto a building: balcony, canopy, dormer, porch, steps, fire escape, sign,
/// awning, chimney, drainpipe, ... (`defs/render/elements.toml` says how each is drawn)
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Element {
    pub kind: String,
    /// where it stands: the point on the wall or roof it hangs from, in plan
    pub p: Pt,
    /// outward unit direction (away from the wall)
    pub dir: Pt,
    /// height (m) of its bottom over the ground
    pub z: f64,
    /// width along the wall, depth out from it, height (m)
    pub size: [f64; 3],
    /// a sign's or plate's text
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

/// the inside of one building
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Interior {
    pub building: usize,
    pub levels: Vec<Level>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

/// one storey (or basement, crawlspace, attic): its floor height over the ground and what is on it
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Level {
    /// basement, storey, crawlspace, attic
    pub kind: String,
    /// floor height (m) over the building's base; negative below ground
    pub z: f64,
    /// clear height (m) floor to ceiling
    pub height: f64,
    /// the floor inside the outer walls (where the building's volume reaches this level)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Rings,
    pub rooms: Vec<Room>,
    /// inner walls as centre lines
    pub walls: Vec<InnerWall>,
    pub doors: Vec<InnerDoor>,
    pub stairs: Vec<Stair>,
    /// hollows inside walls and floors an animal can move through: wall cavities, pipe chases
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cavities: Vec<Cavity>,
    /// furniture and fittings: the same props as outdoors, placed on this level
    pub furniture: Vec<crate::schema::Prop>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Room {
    /// kitchen, living, bedroom, bathroom, hall, garage, shop, office, store, ...
    pub kind: String,
    pub rings: Rings,
    /// floor finish
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub floor: String,
    /// the dwelling or business the room belongs to (rooms shared by all of them have none)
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
    /// unit direction across the wall
    pub dir: Pt,
    pub width: f64,
    /// door, opening (no leaf), garage_door, cat_flap, ...
    pub kind: String,
    /// the two rooms it joins (indices into the level's rooms)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<usize>,
    #[serde(default)]
    pub height: f64,
    /// the gap (m) under a closed leaf
    #[serde(default)]
    pub gap: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Stair {
    /// the stair's foot and head in plan
    pub from: Pt,
    pub to: Pt,
    pub width: f64,
    /// the level index it climbs to
    pub to_level: usize,
    /// stair (flights of steps) or hatch (an opening in the ceiling, reached by a ladder)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// where the walking line turns between `from` and `to` (a landing between two flights)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<Pt>,
    /// the height (m) of each riser, and the risers on the whole climb
    #[serde(default)]
    pub rise: f64,
    #[serde(default)]
    pub risers: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

/// a hollow in the structure: a wall cavity along `line`, or a vertical chase at `line[0]` rising
/// to `to_level`
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Cavity {
    /// wall_cavity, chase
    pub kind: String,
    pub line: Vec<Pt>,
    /// clear width (m) of the hollow
    pub width: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_level: Option<usize>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

/// pipes or cables joining points: storm drains, sewers, power, telecom
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Network {
    /// storm_drain, sewer, power, telecom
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
    /// inlet, manhole, junction, outfall, pole, cabinet, ...
    pub kind: String,
    pub p: Pt,
    /// height (m) over the ground; negative below
    pub z: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Link {
    pub a: usize,
    pub b: usize,
    /// pipe diameter or cable count
    pub size: f64,
}
