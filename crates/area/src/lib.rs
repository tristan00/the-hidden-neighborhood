//! The description of a real place: what is there, as far as the world's data shows it. `area_describer` writes one
//! (from a location and a size); `mapgen` turns one into a game map. Neither knows about the other: this crate is the
//! whole contract between them, and an `Area` stored as JSON is a complete input for `mapgen`.
//!
//! **What a value means.** Everything here is a fact about the place, never a guess for play: a value that no source
//! shows is `None` (`null` in JSON). Which kinds of survey the place had is in [`Known`], and says what an empty
//! list means: with an aerial photo, a yard with no features has none (without one, only mapped features are listed
//! and the yards are for the gamifier to fill); with a dense point cloud, a lot side with no barrier really has none.
//!
//! **Units.** Metres east (x) and north (y) of the square's south-west corner; heights in metres above the ground;
//! bearings in degrees clockwise from north. An outline is a closed ring without its closing point.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub mod geom;
pub use geom::Vec2;

/// The schema this crate reads and writes.
pub const SCHEMA: &str = "urban_life.area/1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub schema: String,
    pub place: Place,
    pub known: Known,
    pub streets: Vec<Street>,
    /// Ground that is not a lot's yard: parks, water, woods, fields, paved lots.
    pub ground: Vec<Ground>,
    pub properties: Vec<Property>,
    /// Buildings on no property (where no lot holds them).
    pub buildings: Vec<Building>,
    /// Fences, walls and hedges on no property.
    pub barriers: Vec<Barrier>,
    /// Trees on no property: street trees, park and wood trees.
    pub trees: Vec<Tree>,
    /// Street furniture a city records (street lights, hydrants). Kinds in `known.fixtures` are complete.
    pub fixtures: Vec<Fixture>,
    pub businesses: Vec<Business>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// Centre of the square (WGS84).
    pub lat: f64,
    pub lon: f64,
    /// Side of the square, metres.
    pub size_m: f32,
    /// The game's region (`na_east`, `uk_ireland`, `europe_central`, ...), for species and regional habits.
    pub region: String,
    /// ISO 3166-1 alpha-2 country code where the describer knows it (`US`, `CH`, `NL`, `FR`, `DE`).
    pub country: Option<String>,
    /// Credits for the data the description was made from.
    pub attribution: String,
}

/// Which surveys covered the place: what an absence means.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Known {
    /// Lot lines come from a parcel register (else they are estimated from the street layout: `Lot::surveyed`).
    pub lot_lines: bool,
    /// An aerial photo showed the yards: `Yard::features` lists what is in them.
    pub yards: bool,
    pub elevation: Option<Elevation>,
    /// Kinds of [`Fixture`] whose every instance is recorded.
    pub fixtures: Vec<FixtureKind>,
}

impl Known {
    /// Whether a lot side's missing barrier means none stands there (a point cloud dense enough to see a fence).
    pub fn barriers_seen(&self) -> bool {
        self.elevation == Some(Elevation::DenseCloud)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Elevation {
    /// A surface model raster: roofs and trees, not fences.
    Raster,
    /// A point cloud under 6 returns per m².
    Cloud,
    /// A point cloud of 6+ returns per m²: fences, hedges and posts stand out.
    DenseCloud,
}

// ------------------------------------------------------------------------------------------------ streets, ground

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Street {
    pub kind: StreetKind,
    pub line: Vec<Vec2>,
    /// Carriageway, kerb to kerb (a path's or track's whole width).
    pub width_m: f32,
    /// Grass strip between kerb and sidewalk.
    pub verge_m: Option<f32>,
    /// Sidewalk width; 0 = none. `None`: not known.
    pub sidewalk_m: Option<f32>,
    /// Which sides the sidewalk runs on.
    pub sidewalk_sides: Sides,
    pub lit: Option<bool>,
    pub paved: bool,
    /// A bridge deck's height over the ground (0: on the ground).
    pub deck_m: f32,
    /// The street's name as the map source gives it ("Maple Avenue", "Hoofdstraat"); `None` for an unnamed way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreetKind {
    Road,
    /// A parking aisle or private access road.
    Service,
    Alley,
    Path,
    Rail,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sides {
    #[default]
    Both,
    /// Left of the line's direction.
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ground {
    pub kind: GroundKind,
    pub outline: Vec<Vec2>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundKind {
    Park,
    Water,
    /// Farmed land: orchards, vineyards, fields.
    Field,
    Wood,
    /// Car parks and paved yards.
    Paved,
    /// Garden ground mapped outside any lot.
    Garden,
}

// ------------------------------------------------------------------------------------------------ properties

/// A lot with what stands on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Property {
    pub id: String,
    pub lot: Lot,
    /// Largest first.
    pub buildings: Vec<Building>,
    pub yard: Yard,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lot {
    pub boundary: Vec<Vec2>,
    pub area_m2: f32,
    /// The line is a parcel register's (else estimated from the streets and buildings).
    pub surveyed: bool,
    /// Holds a home rather than a shop, school or open land.
    pub residential: bool,
    /// The boundary as runs with the same barrier: each side's barrier as measured, `None` where nothing was seen.
    pub sides: Vec<Side>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Side {
    pub line: Vec<Vec2>,
    pub barrier: Option<SideBarrier>,
    /// Share of the line under tree cover in the photo.
    pub canopy: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SideBarrier {
    pub kind: BarrierKind,
    pub height_m: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Building {
    pub id: String,
    pub kind: BuildingKind,
    pub footprint: Vec<Vec2>,
    /// Wall top and roof top above the ground.
    pub eaves_m: Option<f32>,
    pub ridge_m: Option<f32>,
    pub storeys: Option<f32>,
    pub roof: Roof,
    pub wall: Option<Wall>,
    pub year_built: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildingKind {
    House,
    /// A house in a row or a semi.
    Terrace,
    Apartments,
    Shop,
    School,
    Restaurant,
    Shed,
    Garage,
    Other,
}

impl BuildingKind {
    pub fn is_outbuilding(self) -> bool {
        matches!(self, BuildingKind::Shed | BuildingKind::Garage)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Roof {
    pub shape: Option<RoofShape>,
    /// Main ridge direction, 0-180; `None` when flat or not known.
    pub ridge_bearing_deg: Option<f32>,
    pub material: Option<RoofMaterial>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoofShape {
    Flat,
    Gable,
    Hip,
    /// One slope (mono-pitch, skillion).
    Shed,
    HalfHip,
    Mansard,
    Pyramid,
    /// Several ridges and faces.
    Complex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoofMaterial {
    ClayTile,
    Metal,
    /// Seen, and neither: shingle, slate, concrete tile, membrane.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wall {
    Brick,
    Stone,
    Concrete,
    Glass,
    Metal,
    Wood,
    Plaster,
}

/// The lot minus its buildings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Yard {
    /// What stands in the yard as the map, the photo and the point cloud show it (complete where `known.yards`).
    pub features: Vec<Feature>,
    /// Fences, walls and hedges inside the lot or on its line.
    pub barriers: Vec<Barrier>,
    pub trees: Vec<Tree>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feature {
    pub kind: FeatureKind,
    pub outline: Vec<Vec2>,
    /// Top above the ground, where measured (a raised pool, a deck).
    pub height_m: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureKind {
    Pool,
    HotTub,
    Patio,
    Driveway,
    Deck,
    RaisedBed,
    GardenBed,
    Trampoline,
    PlaySet,
    Woodpile,
    Car,
    Porch,
    Greenhouse,
    Shrub,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Barrier {
    pub kind: BarrierKind,
    pub line: Vec<Vec2>,
    pub height_m: Option<f32>,
    pub material: Option<BarrierMaterial>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarrierKind {
    Fence,
    Wall,
    Hedge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarrierMaterial {
    Wood,
    Metal,
    ChainLink,
    Brick,
    Stone,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub position: Vec2,
    pub height_m: Option<f32>,
    pub crown_radius_m: Option<f32>,
}

// ------------------------------------------------------------------------------------------------ the street

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    pub kind: FixtureKind,
    pub position: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureKind {
    StreetLight,
    Hydrant,
    /// A stop sign (OSM `highway=stop`): where it stands on the road, before the junction it controls.
    StopSign,
    /// A give-way (yield) sign (OSM `highway=give_way`).
    GiveWay,
    /// Traffic signals (OSM `highway=traffic_signals`): usually the junction they control.
    TrafficSignals,
    /// A marked pedestrian crossing on the road (OSM `highway=crossing` with `crossing=marked|zebra|uncontrolled|
    /// traffic_signals`; an unmarked one is left out: there is nothing to see).
    Crossing,
}

impl FixtureKind {
    /// Traffic control recorded by the map source where someone mapped it: never complete, so it is never listed in
    /// `Known::fixtures` and a place's generated signs stay where nothing was mapped.
    pub fn is_signage(self) -> bool {
        matches!(self, FixtureKind::StopSign | FixtureKind::GiveWay | FixtureKind::TrafficSignals | FixtureKind::Crossing)
    }
}

/// A business in a building.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Business {
    /// The building's id.
    pub building: String,
    pub name: String,
    /// The chain; empty for an independent.
    pub brand: String,
    /// Wikidata id of the brand, or empty.
    pub brand_wikidata: String,
    pub category: Category,
    /// Monday first: [open, close] in minutes from midnight; close past 1440 runs into the next morning; [0, 0] is
    /// closed. `None`: not known.
    pub hours: Option<[[u16; 2]; 7]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Supermarket,
    Convenience,
    FastFood,
    Restaurant,
    Cafe,
    Bakery,
    IceCream,
    Bar,
    Alcohol,
    Pharmacy,
    Hardware,
    PetStore,
    Clothing,
    Department,
    Electronics,
    Furniture,
    Books,
    Sports,
    Bank,
    Fuel,
    Other,
}

impl Category {
    /// Food is served here (to eat in or take away).
    pub fn serves_food(self) -> bool {
        use Category::*;
        matches!(self, FastFood | Restaurant | Cafe | Bakery | IceCream | Bar)
    }

    /// From an OSM-style `key=value` tag (`shop=supermarket`, `amenity=fast_food`).
    pub fn from_tag(key: &str, value: &str) -> Category {
        use Category::*;
        match (key, value) {
            ("shop", "supermarket" | "grocery" | "greengrocer" | "butcher" | "deli" | "wholesale" | "food" | "health_food" | "frozen_food" | "seafood") => Supermarket,
            ("shop", "convenience" | "kiosk" | "newsagent" | "variety_store" | "general") => Convenience,
            ("shop", "bakery" | "pastry" | "confectionery" | "chocolate" | "doughnut") => Bakery,
            ("shop", "alcohol" | "wine" | "beverages") => Alcohol,
            ("shop", "chemist" | "pharmacy" | "nutrition_supplements" | "cosmetics" | "medical_supply") | ("amenity", "pharmacy") => Pharmacy,
            ("shop", "hardware" | "doityourself" | "garden_centre" | "trade" | "paint" | "building_materials" | "tool_hire" | "car_parts" | "tyres") => Hardware,
            ("shop", "pet" | "pet_grooming") | ("amenity", "veterinary") => PetStore,
            ("shop", "clothes" | "shoes" | "fashion" | "boutique" | "jewelry" | "bag" | "fabric" | "tailor" | "bridal") => Clothing,
            ("shop", "department_store" | "mall" | "second_hand" | "charity" | "gift" | "houseware" | "interior_decoration" | "toys" | "craft" | "party") => Department,
            ("shop", "electronics" | "mobile_phone" | "computer" | "telecommunication" | "hifi" | "appliance" | "video_games") => Electronics,
            ("shop", "furniture" | "bed" | "kitchen" | "carpet" | "lighting") => Furniture,
            ("shop", "books" | "stationery" | "copyshop" | "music" | "musical_instrument" | "art") => Books,
            ("shop", "sports" | "outdoor" | "bicycle" | "golf" | "fishing") => Sports,
            ("amenity", "fast_food" | "food_court") => FastFood,
            ("amenity", "restaurant") => Restaurant,
            ("amenity", "cafe") => Cafe,
            ("amenity", "ice_cream") | ("shop", "ice_cream") => IceCream,
            ("amenity", "bar" | "pub" | "biergarten" | "nightclub") => Bar,
            ("amenity", "bank" | "bureau_de_change") => Bank,
            ("amenity", "fuel") | ("shop", "gas") => Fuel,
            _ => Other,
        }
    }
}

// ------------------------------------------------------------------------------------------------ storage

impl Area {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("an area always serialises")
    }

    pub fn from_json(text: &str) -> Result<Area, String> {
        let a: Area = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if a.schema != SCHEMA {
            return Err(format!("schema {} is not {SCHEMA}", a.schema));
        }
        Ok(a)
    }

    /// Every building, on a property or not.
    pub fn all_buildings(&self) -> impl Iterator<Item = &Building> {
        self.properties.iter().flat_map(|p| p.buildings.iter()).chain(self.buildings.iter())
    }
}

/// Points are stored as `[x, y]` to the centimetre.
impl Serialize for Vec2 {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let r = |v: f32| (v * 100.0).round() / 100.0;
        [r(self.x), r(self.y)].serialize(s)
    }
}

impl<'de> Deserialize<'de> for Vec2 {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Vec2, D::Error> {
        let [x, y] = <[f32; 2]>::deserialize(d)?;
        Ok(Vec2 { x, y })
    }
}
