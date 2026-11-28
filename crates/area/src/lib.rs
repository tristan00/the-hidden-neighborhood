
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub mod geom;
pub mod store;
mod terrain;
mod roof;
pub use terrain::Terrain;
pub use geom::Vec2;

pub const SCHEMA: &str = "urban_life.area/1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub schema: String,
    pub place: Place,
    pub known: Known,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<Terrain>,
    pub streets: Vec<Street>,
    pub ground: Vec<Ground>,
    pub properties: Vec<Property>,
    pub buildings: Vec<Building>,
    pub barriers: Vec<Barrier>,
    pub trees: Vec<Tree>,
    pub fixtures: Vec<Fixture>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<Feature>,
    pub businesses: Vec<Business>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    pub size_m: f32,
    pub region: String,
    pub country: Option<String>,
    pub attribution: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Known {
    pub lot_lines: bool,
    pub yards: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trees: bool,
    pub elevation: Option<Elevation>,
    pub fixtures: Vec<FixtureKind>,
}

impl Known {
    pub fn barriers_seen(&self) -> bool {
        self.elevation == Some(Elevation::DenseCloud)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Elevation {
    Raster,
    Cloud,
    DenseCloud,
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Street {
    pub kind: StreetKind,
    pub line: Vec<Vec2>,
    #[serde(default)]
    pub width_m: Option<f32>,
    pub verge_m: Option<f32>,
    pub sidewalk_m: Option<f32>,
    pub sidewalk_sides: Sides,
    pub lit: Option<bool>,
    pub paved: bool,
    #[serde(default)]
    pub bridge: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_elevation_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foot_access: Option<FootAccess>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<StreetSurface>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oneway: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lanes: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub center_marking: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle_lane_sides: Option<Sides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parking_left: Option<ParkingKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parking_right: Option<ParkingKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FootAccess {
    Public,
    Permissive,
    Destination,
    Private,
    No,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreetSurface {
    Asphalt,
    Concrete,
    PavingStones,
    Sett,
    Gravel,
    Dirt,
    Grass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParkingKind {
    None,
    Parallel,
    Diagonal,
    Perpendicular,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreetKind {
    Road,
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
    Field,
    Wood,
    Paved,
    Garden,
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Property {
    pub id: String,
    pub lot: Lot,
    pub buildings: Vec<Building>,
    pub yard: Yard,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lot {
    pub boundary: Vec<Vec2>,
    pub area_m2: f32,
    pub surveyed: bool,
    pub residential: bool,
    pub sides: Vec<Side>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Side {
    pub line: Vec<Vec2>,
    pub barrier: Option<SideBarrier>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_elevation_m: Option<f32>,
    pub eaves_m: Option<f32>,
    pub ridge_m: Option<f32>,
    pub storeys: Option<f32>,
    pub roof: Roof,
    pub wall: Option<Wall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall_colour: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roof_faces: Vec<RoofFace>,
    pub year_built: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildingKind {
    House,
    Terrace,
    Apartments,
    Shop,
    School,
    Restaurant,
    Shed,
    Garage,
    Greenhouse,
    Other,
}

impl BuildingKind {
    pub fn is_outbuilding(self) -> bool {
        matches!(self, BuildingKind::Shed | BuildingKind::Garage | BuildingKind::Greenhouse)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Roof {
    pub shape: Option<RoofShape>,
    pub ridge_bearing_deg: Option<f32>,
    pub material: Option<RoofMaterial>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoofShape {
    Flat,
    Gable,
    Hip,
    Shed,
    HalfHip,
    Mansard,
    Gambrel,
    Pyramid,
    Complex,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoofFace {
    pub vertices: Vec<[f32; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoofMaterial {
    ClayTile,
    Metal,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Yard {
    pub features: Vec<Feature>,
    pub barriers: Vec<Barrier>,
    pub trees: Vec<Tree>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Feature {
    pub kind: FeatureKind,
    pub outline: Vec<Vec2>,
    pub height_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<BarrierForm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<BarrierBase>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BarrierBase {
    pub height_m: f32,
    pub material: BarrierMaterial,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarrierForm {
    Panel,
    Picket,
    Rail,
    Slat,
    ChainLink,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf_type: Option<LeafType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf_cycle: Option<LeafCycle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genus: Option<TreeGenus>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeafType {
    Broadleaved,
    Needleleaved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeafCycle {
    Deciduous,
    Evergreen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeGenus {
    Acer,
    Betula,
    Platanus,
    Quercus,
    Populus,
    Salix,
    Pinus,
    Picea,
    Abies,
    Prunus,
    Tilia,
    Fraxinus,
    Ulmus,
    Aesculus,
    Cupressus,
    Liquidambar,
    Magnolia,
    Robinia,
    Fagus,
    Cedrus,
    Thuja,
    Sequoia,
    Carpinus,
    Sorbus,
}


#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    pub kind: FixtureKind,
    pub position: Vec2,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_limit_kph: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction_deg: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureKind {
    StreetLight,
    Hydrant,
    StopSign,
    GiveWay,
    TrafficSignals,
    Crossing,
    UtilityPole,
    SpeedLimit,
    SpeedZone,
}

impl FixtureKind {
    pub fn is_signage(self) -> bool {
        matches!(self, FixtureKind::StopSign | FixtureKind::GiveWay | FixtureKind::TrafficSignals | FixtureKind::Crossing | FixtureKind::SpeedLimit | FixtureKind::SpeedZone)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Business {
    pub building: String,
    pub name: String,
    pub brand: String,
    pub brand_wikidata: String,
    pub category: Category,
    pub hours: Option<[[u16; 2]; 7]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brand_colour: Option<[u8; 3]>,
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
    pub fn serves_food(self) -> bool {
        use Category::*;
        matches!(self, FastFood | Restaurant | Cafe | Bakery | IceCream | Bar)
    }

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

    pub fn all_buildings(&self) -> impl Iterator<Item = &Building> {
        self.properties.iter().flat_map(|p| p.buildings.iter()).chain(self.buildings.iter())
    }
}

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
