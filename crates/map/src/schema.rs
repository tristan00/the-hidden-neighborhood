//! The map file: everything the renderer and the game read; more object kinds in `layers`. Coordinates are metres, x east, y north,
//! around the place's centre.

use crate::gx::Rings;
use serde::{Deserialize, Serialize};

pub type Pt = [f64; 2];

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Meta {
    pub lat: f64,
    pub lon: f64,
    pub half_size: f64,
    pub label: String,
    pub curb_height: f64,
    pub generated_by: String,
    pub attribution: Vec<String>,
    /// the side traffic keeps to ("right" or "left"), measured from the place's mapped roundabouts
    /// and divided roads; empty when nothing here shows it
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub driving_side: String,
    /// rates for the whole place a trained model predicted where no source gives them (a mean
    /// household size, storm inlets per km of street): name -> (value, the model); all inferred
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub rates: std::collections::BTreeMap<String, (f64, String)>,
    /// claim kinds a source that answered here maps completely (its manifest's `complete`), with
    /// the sources: there an absent object is none, not unknown (SRC121, LOT163, GAM319)
    #[serde(default)]
    pub known: std::collections::BTreeMap<String, Vec<String>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Street {
    pub id: usize,
    pub name: String,
    pub class: String,
    pub line: Vec<Pt>,
    /// carriageway half-widths, left and right of the line's direction
    pub half: [f64; 2],
    pub lanes: u32,
    pub oneway: bool,
    pub verge: [f64; 2],
    pub sidewalk: [f64; 2],
    pub surface: String,
    pub bridge: bool,
    /// cycleway tags: without a side, left, right (empty when not stated; `cycleway:both` fills
    /// left and right; sides follow the line's direction, which runs the way traffic does)
    #[serde(default)]
    pub cycleway: Vec<String>,
    /// stated cycleway widths left and right (0 when not stated)
    #[serde(default)]
    pub cycleway_width: [f64; 2],
    /// stated kerbside parking, left and right
    #[serde(default)]
    pub parking: [SideParking; 2],
    /// form keys nothing else in the format holds (wear, crossfall, foundation, lawn height, ...),
    /// as a source states them or the fill sets them (then also listed in `filled`); observe puts
    /// here what sources state (lit, maxspeed, smoothness, lane_markings, turn_lanes, layer, ...;
    /// defs/concepts/street.toml `attrs`)
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
    /// attributes that no source stated
    pub inferred: Vec<String>,
    /// attributes the fill stage set (nothing observed them)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<String>,
    /// the street lies beyond the map square (a context ring for views down the street): drawn,
    /// never built on
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub context: bool,
}

/// kerbside parking a source states on one side of a street: where (OSM `parking:<side>`: lane,
/// street_side, on_kerb, half_on_kerb, no, separate) and how cars stand (parallel, diagonal,
/// perpendicular); empty when not stated
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SideParking {
    pub position: String,
    pub orientation: String,
    /// depth (m, across the kerb) of the row of cars; 0 where none is stated
    pub depth: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Surface {
    pub kind: String,
    pub rings: Rings,
    pub lot: Option<usize>,
    pub inferred: bool,
    pub source: String,
    /// height (m) the surface stands above the ground: a sidewalk behind a raised curb
    #[serde(default)]
    pub lift: f64,
    /// the use of the mapped area it lies in (playground, pitch, wood ...); empty outside one
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub area_use: String,
    /// the fill module that made it; empty when observed or inferred from observation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    /// what it is made of, where its kind does not say and something observed it (a driveway's
    /// concrete, asphalt, paving or gravel)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub material: String,
    /// the surface's colour measured in the orthophoto over its visible cells (empty when not read)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colour: Vec<u8>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Curb {
    pub line: Vec<Pt>,
    pub height: f64,
    /// a lowered curb (driveway cut, crossing ramp)
    pub lowered: bool,
    /// the height or the lowering is inferred (no source states it here)
    #[serde(default)]
    pub inferred: bool,
    /// the fill module that made it; empty when observed or inferred from observation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Lot {
    pub id: usize,
    pub rings: Rings,
    #[serde(rename = "use")]
    pub land_use: String,
    pub house: Option<usize>,
    pub buildings: Vec<usize>,
    pub street: Option<usize>,
    pub frontage: Vec<Vec<Pt>>,
    pub driveway: bool,
    pub source: String,
    pub flags: Vec<String>,
    pub barriers: Vec<usize>,
    /// form keys nothing else in the format holds (wear, crossfall, foundation, lawn height, ...),
    /// as a source states them or the fill sets them (then also listed in `filled`)
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
    /// attributes the fill stage set (nothing observed them)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<String>,
    /// what the lot's source states of it (storeys, year, units, garage: absent, attached, detached,
    /// carport; garage_cars, wall, roof_cover: `defs/concepts/lot.toml` facts) and what the builder
    /// observed of it (drive_side: left, right or front of the house seen from the street;
    /// outbuilding: detached)
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub facts: std::collections::BTreeMap<String, String>,
    /// whether the lot is a dwelling: from its land use, else its main building; None when unknown
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dwelling: Option<bool>,
    /// the lot's open land split by its place around the main building: front (toward the street),
    /// back, side
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub yards: Vec<Yard>,
}

/// a part of a lot's open land and its role
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Yard {
    /// front, back, side
    pub role: String,
    pub rings: Rings,
    /// open depth (m) from the building to the lot line across the yard
    pub depth: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Door {
    pub p: Pt,
    /// outward unit normal
    pub dir: Pt,
    pub width: f64,
    pub height: f64,
    pub kind: String,
    pub inferred: bool,
    /// the fill module that made it; empty when observed or inferred from observation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Business {
    pub name: String,
    pub category: String,
    pub source: String,
    /// where the source maps it (a point inside or near the building), when it gives one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<Pt>,
    /// what the source states beyond name and category: brand, brand_wikidata, opening_hours,
    /// cuisine, drive_through, outdoor_seating, takeaway, colour, ... (keys as the source names them
    /// after its manifest's mapping)
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Building {
    pub id: usize,
    pub fid: String,
    pub kind: String,
    pub class: String,
    pub rings: Rings,
    pub base: f64,
    pub eave: f64,
    pub ridge: f64,
    pub levels: f64,
    pub roof: String,
    /// ridge direction (unit vector)
    pub roof_dir: Pt,
    pub roof_material: String,
    /// the roof's stated colour, else its mean colour in the orthophoto (empty when neither)
    pub roof_colour: Vec<u8>,
    pub wall_material: String,
    /// the walls' stated colour (empty when no source states one)
    #[serde(default)]
    pub wall_colour: Vec<u8>,
    pub doors: Vec<Door>,
    pub shop: bool,
    /// businesses mapped inside the building
    #[serde(default)]
    pub business: Vec<Business>,
    pub inferred: Vec<String>,
    /// year built (a source's start date or construction year), when one states it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    /// what the building is used for, as its source states it (OSM building:use, BD TOPO usage_1)
    #[serde(default, rename = "use", skip_serializing_if = "String::is_empty")]
    pub use_: String,
    /// dwellings in the building, when a source states the count
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<u32>,
    /// storeys below ground (a basement when above zero), when stated
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels_underground: Option<f64>,
    /// storeys inside the roof, when stated
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof_levels: Option<f64>,
    /// the building's mapped parts (towers, wings, spires, setbacks), each with its own heights and
    /// roof; when present they are the building's volume, its own outline is not (OSM Simple 3D
    /// Buildings)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
    /// attributes the fill stage set (nothing observed them)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<String>,
    /// height (m) of the ground floor over the ground at the door (steps lead up to it)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<f64>,
    /// windows, doors, shopfronts and other openings in the walls (observed `doors` stay there)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub openings: Vec<crate::layers::Opening>,
    /// what is built onto the walls and roof: balconies, canopies, dormers, porches, steps, signs
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub elements: Vec<crate::layers::Element>,
    /// the roof as planar faces (fitted to the lidar, or a wing roof's), each a 3D polygon; when
    /// present they are the roof's surface, and `roof`, `roof_dir` and `ridge` only summarise it
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roof_faces: Vec<RoofFace>,
    /// height (m) the walls rise above a flat roof's surface (a parapet), where it is measured
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parapet: Option<f64>,
    /// a roof on posts with no walls (a carport, a fuel station canopy, a shelter)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    /// the building it is built onto (an extension, an attached garage), by id, when one is found
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached_to: Option<usize>,
    /// what record sources state about the building that has no field of its own (style, frame,
    /// garage, historic, disused, ...), as the source states it
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub record: std::collections::BTreeMap<String, String>,
    /// elevation (m, over the terrain's datum) of the ground the building's heights stand on
    /// (absent on a map without terrain)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<f64>,
    /// how far (m) a pitched roof reaches past the walls at its eaves (its parts' roofs too)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overhang: Option<f64>,
    /// rings (indices into `rings`) that are light wells: holes cut straight through the roof; the
    /// other holes are courtyards a pitched roof slopes down to
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wells: Vec<usize>,
    /// form keys nothing else in the format holds (wear, crossfall, foundation, lawn height, ...),
    /// as a source states them or the fill sets them (then also listed in `filled`)
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
}

/// one planar face of a roof: its outline in plan with each corner's height (m) over the ground the
/// building stands on (as `eave` and `ridge`)
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct RoofFace {
    pub ring: Vec<[f64; 3]>,
    /// "lidar" (a plane fitted to the returns), "wing" (a wing roof over an L, T or U footprint)
    pub source: String,
    /// inferred (not measured): completed or generated
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inferred: bool,
}

/// a part of a building: heights over the ground like the building's
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Part {
    pub rings: Rings,
    pub base: f64,
    pub eave: f64,
    pub ridge: f64,
    pub levels: f64,
    pub roof: String,
    pub roof_dir: Pt,
    pub roof_material: String,
    pub roof_colour: Vec<u8>,
    pub wall_material: String,
    pub wall_colour: Vec<u8>,
    /// the part's claim, or "outline" for the building's outline left uncovered by its mapped parts
    pub source: String,
    pub inferred: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Gate {
    /// distances along the barrier line
    pub from: f64,
    pub to: f64,
    pub vehicle: bool,
    pub inferred: bool,
    /// the fill module that made it; empty when observed or inferred from observation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Barrier {
    /// fence, wall, hedge, ...; "barrier" when no source states what it is
    pub kind: String,
    /// "unknown" when no source states it
    pub material: String,
    pub line: Vec<Pt>,
    pub height: f64,
    pub gates: Vec<Gate>,
    pub lot: Option<usize>,
    pub inferred: bool,
    pub source: String,
    /// how it is built (defs/concepts/barrier.toml forms): picket, panel, chain_link, railing, rail,
    /// wall, hedge, ...; solid or open when only the lidar saw it; "unknown" when nothing says
    #[serde(default)]
    pub form: String,
    /// a solid plinth under the barrier (a low wall under railings)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<BarrierBase>,
    /// measured across the line in the lidar (m)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness: Option<f64>,
    /// share of the ground's lidar returns that come through the barrier (0 solid, 1 open)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub see_through: Option<f64>,
    /// attribute -> the source that gave it (a fact source, a raster, "place_median", "default")
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attr_src: std::collections::BTreeMap<String, String>,
    /// the fill module that made it; empty when observed or inferred from observation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    /// the colour its source states (empty when none does)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colour: Vec<u8>,
    /// the lot on its other side, when it runs on a line between two lots
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neighbour: Option<usize>,
    /// what else its source or measurement states: a hedge's species or genus, a retaining wall's
    /// high side ("left"/"right" of the line's direction)
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BarrierBase {
    pub height: f64,
    pub material: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Tree {
    pub p: Pt,
    pub height: f64,
    pub crown: f64,
    /// height of the crown's lowest branches
    pub crown_base: f64,
    pub leaf: String,
    pub species: String,
    /// botanical genus (defs/flora.toml), empty when the tree's name is not known
    #[serde(default)]
    pub genus: String,
    /// deciduous or evergreen, stated or from the genus/species; empty when unknown
    #[serde(default)]
    pub leaf_cycle: String,
    /// trunk diameter at breast height (m), stated; 0 when unknown
    #[serde(default)]
    pub trunk: f64,
    /// crown form class (defs/flora.toml forms), empty when unknown
    #[serde(default)]
    pub form: String,
    /// where the form came from: species, cultivar, genus (the tree's name), lidar (the crown's
    /// measured profile), local or gbif (the commonest of the named trees or records around)
    #[serde(default)]
    pub form_from: String,
    /// the crown's measured radius (m) at evenly spaced heights from its base (first) to its top
    /// (last), from the lidar; empty when not measured
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile: Vec<f64>,
    pub source: String,
    pub inferred: bool,
    /// the fill module that made it; empty when observed or inferred from observation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

/// a stop of a timetable source: its mode (bus, tram, rail, ...), routes, and per period of the
/// measured service day the seconds between departures ([from hour, to hour, headway s])
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct TransitStop {
    pub p: Pt,
    pub name: String,
    pub mode: String,
    pub routes: String,
    pub headways: Vec<[f64; 3]>,
    pub source: String,
}

/// a yard object (pool, hot tub, deck, raised bed, trampoline, play set, shed, ...): its outline,
/// height (the detector's drawing value where none is measured, defs/concepts/detected.toml),
/// colour and stated surface, lot, source and mark
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct YardObject {
    pub kind: String,
    pub rings: Rings,
    pub height: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub surface: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub colour: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot: Option<usize>,
    pub source: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inferred: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    /// the year it first shows in the satellite record (a pool's water index), when one shows it
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub since: String,
}

/// a body of low woody vegetation (bushes, shrub beds), its median height over the ground
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Shrub {
    pub rings: Rings,
    pub height: f64,
    pub source: String,
    /// the species (or genus) a source states (VEG66)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub species: String,
    /// its form as stated (OSM shrub:form: a hedge, a bush, topiary) or its leaf cycle
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub form: String,
    /// the outline or height is not observed (a mapped point given a size)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inferred: bool,
    /// the fill module that made it; empty when observed or inferred from observation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Prop {
    pub kind: String,
    pub p: Pt,
    pub yaw: f64,
    pub height: f64,
    pub text: String,
    pub source: String,
    pub inferred: bool,
    /// form keys the renderer draws by (colour, material, model, ...), as sources state them
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
    /// the fill module that made it; empty when observed or inferred from observation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Marking {
    pub kind: String,
    pub line: Vec<Pt>,
    pub width: f64,
    pub dash: [f64; 2],
    pub color: String,
    pub inferred: bool,
    /// the fill module that made it; empty when observed or inferred from observation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
    /// form keys the renderer draws by (crossing style, arrow turns, ...), as sources state them
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub attrs: std::collections::BTreeMap<String, String>,
}

/// a track: its centreline and the distance between the rails' inner faces (gauge, m)
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Rail {
    pub kind: String,
    pub line: Vec<Pt>,
    pub gauge: f64,
    /// the track runs in a street's surface (embedded), not on its own ballast
    pub in_street: bool,
    /// the gauge is not stated
    pub inferred: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Bridge {
    pub kind: String,
    pub rings: Rings,
    /// the deck's centreline and its height (m) over the ground at each point (0 on the banks)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub line: Vec<Pt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deck: Vec<f64>,
    /// where the deck height comes from: the lidar, or the way's layer and a cited clearance
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub deck_from: String,
    /// what runs along the deck's edges: parapet (solid) or railing, and its height (m)
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parapet: String,
    #[serde(default)]
    pub parapet_height: f64,
    /// attributes no source states
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inferred: Vec<String>,
}

/// a way under the ground (a road, rail or foot tunnel) where it lies in the map; a portal stands
/// at each end that surfaces inside the map
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Tunnel {
    pub kind: String,
    pub line: Vec<Pt>,
    pub width: f64,
    /// clear height (m) inside
    pub height: f64,
    /// the line's first and last point surface here (a portal: ramp, side and wing walls, roof)
    pub portal: [bool; 2],
    pub source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inferred: Vec<String>,
}

/// a flight of outdoor steps from its foot to its head
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Steps {
    pub line: Vec<Pt>,
    pub width: f64,
    pub count: u32,
    /// riser height (m)
    pub riser: f64,
    /// a handrail along the left and right side (going up)
    pub handrail: [bool; 2],
    pub source: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inferred: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Wire {
    pub kind: String,
    pub line: Vec<Pt>,
    pub height: f64,
    pub source: String,
    /// the fill module that made it; empty when observed or inferred from observation
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub filled_by: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Map {
    pub meta: Meta,
    pub streets: Vec<Street>,
    pub surfaces: Vec<Surface>,
    pub curbs: Vec<Curb>,
    pub lots: Vec<Lot>,
    pub buildings: Vec<Building>,
    pub barriers: Vec<Barrier>,
    pub trees: Vec<Tree>,
    #[serde(default)]
    pub shrubs: Vec<Shrub>,
    pub props: Vec<Prop>,
    pub markings: Vec<Marking>,
    pub bridges: Vec<Bridge>,
    pub wires: Vec<Wire>,
    /// rail tracks at ground level (tram tracks in a street's surface, rail on its own way)
    #[serde(default)]
    pub rails: Vec<Rail>,
    /// ways under the ground and the portals where they surface
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tunnels: Vec<Tunnel>,
    /// outdoor steps
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Steps>,
    /// every yard object found or filled, in one list (LOT106): what it is drawn as is in the
    /// layer its emit names (props, surfaces, buildings)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub yard_objects: Vec<YardObject>,
    /// public transport stops a timetable source states, with their service (STR117)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transit: Vec<TransitStop>,
    /// the ground's elevation; absent where no source measures it (the map is then flat)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<Terrain>,
    /// woods (their crowns are in `trees`)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub woods: Vec<crate::land::Wood>,
    /// water drawn flat at its measured level
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub water: Vec<crate::land::Water>,
    /// when plants are in leaf
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<crate::land::Season>,
    /// the land beyond the map square
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<crate::land::Backdrop>,
    /// building insides (fill)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interiors: Vec<crate::layers::Interior>,
    /// drains, sewers, power and telecom lines
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub networks: Vec<crate::layers::Network>,
}

/// ground elevation (m) at the nodes of a square grid, relative to `datum` (m above the source's
/// vertical datum); between nodes the ground is flat on the two triangles of each cell, split from
/// its south-west to its north-east corner
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Terrain {
    pub cell: f64,
    /// the south-west node
    pub x0: f64,
    pub y0: f64,
    /// nodes along x and y; z runs along x first, south row first
    pub nx: usize,
    pub ny: usize,
    pub datum: f64,
    pub z: Vec<f32>,
    /// nodes no raster measured, filled from their measured neighbours (indices into `z`)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled: Vec<u32>,
}

impl Terrain {
    /// the ground's height at a point (the nearest edge's beyond the grid)
    pub fn at(&self, p: Pt) -> f64 {
        let fx = ((p[0] - self.x0) / self.cell).clamp(0.0, (self.nx - 1) as f64);
        let fy = ((p[1] - self.y0) / self.cell).clamp(0.0, (self.ny - 1) as f64);
        let (i, j) = ((fx as usize).min(self.nx - 2), (fy as usize).min(self.ny - 2));
        let (u, v) = (fx - i as f64, fy - j as f64);
        let z = |a: usize, b: usize| self.z[b * self.nx + a] as f64;
        if u >= v {
            z(i, j) + u * (z(i + 1, j) - z(i, j)) + v * (z(i + 1, j + 1) - z(i + 1, j))
        } else {
            z(i, j) + v * (z(i, j + 1) - z(i, j)) + u * (z(i + 1, j + 1) - z(i, j + 1))
        }
    }

    /// repairs non-finite or corrupted/unmasked nodata elevation spikes (and adjacent ringing)
    /// by harmonic interpolation from valid neighbouring nodes; leaves clean grids untouched
    pub fn sanitize(&mut self) {
        let n = self.nx.saturating_mul(self.ny);
        if n == 0 || self.z.len() != n {
            return;
        }
        const MAX_LOCAL_REL_M: f32 = 1500.0;
        let (nx, ny) = (self.nx, self.ny);
        let nbs4 = |idx: usize| -> [Option<usize>; 4] {
            let (x, y) = (idx % nx, idx / nx);
            [(x > 0).then(|| idx - 1), (x + 1 < nx).then(|| idx + 1), (y > 0).then(|| idx - nx), (y + 1 < ny).then(|| idx + nx)]
        };
        let mut bad = vec![false; n];
        let mut any_bad = false;
        for (i, &z) in self.z.iter().enumerate() {
            if !z.is_finite() || z.abs() > MAX_LOCAL_REL_M {
                bad[i] = true;
                any_bad = true;
            }
        }
        if !any_bad {
            return;
        }
        let mut ok: Vec<f32> = self.z.iter().enumerate().filter_map(|(i, &z)| (!bad[i]).then_some(z)).collect();
        if ok.is_empty() {
            self.z.fill(0.0);
            return;
        }
        ok.sort_unstable_by(f32::total_cmp);
        let p2 = ok[(ok.len() - 1) * 2 / 100];
        let p98 = ok[(ok.len() - 1) * 98 / 100];
        let margin = ((p98 - p2) * 1.5).max(80.0);
        let (lo, hi) = (p2 - margin, p98 + margin);
        for (i, &z) in self.z.iter().enumerate() {
            if !bad[i] && (z < lo || z > hi) {
                bad[i] = true;
            }
        }
        // propagate bad mask across steep ringing halos bordering exploded cells
        let max_step = (self.cell as f32 * 1.6).clamp(3.0, 12.0);
        let mut ring_q: Vec<usize> = (0..n).filter(|&i| bad[i]).collect();
        while let Some(idx) = ring_q.pop() {
            for nb in nbs4(idx).into_iter().flatten() {
                if !bad[nb] && nbs4(nb).into_iter().flatten().any(|m| !bad[m] && (self.z[nb] - self.z[m]).abs() > max_step) {
                    bad[nb] = true;
                    ring_q.push(nb);
                }
            }
        }
        // multi-source wave fill from valid boundary cells
        let mut filled: Vec<bool> = bad.iter().map(|&b| !b).collect();
        let mut frontier: Vec<usize> = (0..n).filter(|&i| bad[i] && nbs4(i).into_iter().flatten().any(|nb| filled[nb])).collect();
        let mut next = Vec::new();
        while !frontier.is_empty() {
            next.clear();
            let mut updates = Vec::with_capacity(frontier.len());
            for &idx in &frontier {
                if filled[idx] {
                    continue;
                }
                let (mut sum, mut cnt) = (0.0f64, 0u32);
                for nb in nbs4(idx).into_iter().flatten() {
                    if filled[nb] {
                        sum += self.z[nb] as f64;
                        cnt += 1;
                    }
                }
                if cnt > 0 {
                    updates.push((idx, (sum / cnt as f64) as f32));
                }
            }
            if updates.is_empty() {
                break;
            }
            for (idx, val) in updates {
                self.z[idx] = val;
                filled[idx] = true;
                for nb in nbs4(idx).into_iter().flatten() {
                    if !filled[nb] {
                        next.push(nb);
                    }
                }
            }
            std::mem::swap(&mut frontier, &mut next);
        }
        // fallback for any isolated component + harmonic relaxation across repaired cells
        let median = ok[ok.len() / 2];
        for i in 0..n {
            if !filled[i] {
                self.z[i] = median;
            }
        }
        let bad_indices: Vec<usize> = (0..n).filter(|&i| bad[i]).collect();
        let mut scratch = vec![0.0f32; bad_indices.len()];
        for _ in 0..8 {
            for (slot, &idx) in bad_indices.iter().enumerate() {
                let (mut sum, mut cnt) = (0.0f64, 0u32);
                for nb in nbs4(idx).into_iter().flatten() {
                    sum += self.z[nb] as f64;
                    cnt += 1;
                }
                scratch[slot] = if cnt > 0 { (sum / cnt as f64) as f32 } else { self.z[idx] };
            }
            for (&idx, &val) in bad_indices.iter().zip(&scratch) {
                self.z[idx] = val;
            }
        }
    }
}

#[cfg(test)]
mod terrain_tests {
    use super::*;

    #[test]
    fn sanitize_repairs_exploded_pocket_and_ringing_halo_without_touching_clean_hills() {
        let mut t = Terrain { cell: 2.0, x0: 0.0, y0: 0.0, nx: 9, ny: 9, datum: 0.0, z: vec![0.0; 81], filled: vec![] };
        for y in 0..9 {
            for x in 0..9 {
                // gentle natural slope along x (1 m per 2 m cell = 26 deg)
                t.z[y * 9 + x] = x as f32;
            }
        }
        let clean = t.z.clone();
        t.sanitize();
        assert_eq!(t.z, clean, "clean terrain must stay untouched");
        // inject exploded nodata cell + adjacent steep ringing spire
        t.z[4 * 9 + 4] = 1.0e32;
        t.z[4 * 9 + 5] = 95.0;
        t.sanitize();
        assert!(t.z.iter().all(|v| v.is_finite() && *v >= -1.0 && *v <= 10.0), "repaired terrain must have no spikes: {:?}", t.z);
    }
}
