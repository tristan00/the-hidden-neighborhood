
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub mod geom;
pub mod store;
mod terrain;
mod roof;
pub use terrain::Terrain;
pub use geom::Vec2;

pub const SCHEMA: &str = "urban_life.area/1";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kerbs: Vec<Kerb>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wires: Vec<Wire>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watercourses: Vec<Watercourse>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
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
    pub objects: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trees: bool,
    pub elevation: Option<Elevation>,
    pub fixtures: Vec<FixtureKind>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub street_surfaces: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub public_trees: bool,
}

impl Known {
    pub fn barriers_seen(&self) -> bool {
        self.objects || self.elevation == Some(Elevation::DenseCloud)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Elevation {
    Raster,
    Cloud,
    DenseCloud,
}


#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Street {
    pub kind: StreetKind,
    pub line: Vec<Vec2>,
    #[serde(default)]
    pub width_m: Option<f32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub width_modelled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sidewalk_modelled: bool,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<StreetClass>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_limit_kph: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smoothness: Option<Smoothness>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidewalk_surface: Option<StreetSurface>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handrail: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreetClass {
    Motorway,
    Arterial,
    Collector,
    Residential,
    LivingStreet,
    ParkingAisle,
    Pedestrian,
    Footway,
    Sidewalk,
    Crossing,
    Cycleway,
    Track,
    Bridleway,
    Tram,
    Railway,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Smoothness {
    Good,
    Intermediate,
    Bad,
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
    Sand,
    Rubber,
    ArtificialTurf,
    Woodchips,
    Wood,
    Clay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParkingKind {
    None,
    Parallel,
    Diagonal,
    Perpendicular,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreetKind {
    #[default]
    Road,
    Service,
    Alley,
    Path,
    Steps,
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ground {
    pub kind: GroundKind,
    pub outline: Vec<Vec2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<Vec2>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<StreetSurface>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sport: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf_type: Option<LeafType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity: Option<u16>,
}

impl Ground {
    pub fn new(kind: GroundKind, outline: Vec<Vec2>) -> Ground {
        Ground { kind, outline, ..Default::default() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroundKind {
    #[default]
    Park,
    Water,
    Wetland,
    Field,
    Wood,
    Paved,
    Garden,
    Carriageway,
    Footway,
    Cycleway,
    CarPark,
    ParkingBay,
    SpeedHump,
    Platform,
    Grass,
    Planting,
    Shrubs,
    Bare,
    Pitch,
    Playground,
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Building {
    pub id: String,
    pub kind: BuildingKind,
    pub footprint: Vec<Vec2>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holes: Vec<Vec<Vec2>>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<HouseStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<Frame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basement: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solar: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garage: Option<GarageRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entrances: Vec<Entrance>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<BuildingPart>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frame {
    Wood,
    Masonry,
    Concrete,
    Steel,
    Manufactured,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entrance {
    pub position: Vec2,
    pub main: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GarageRecord {
    pub cars: u8,
    pub attached: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildingPart {
    pub outline: Vec<Vec2>,
    pub storeys: Option<f32>,
    pub base_m: Option<f32>,
    pub top_m: Option<f32>,
    pub roof: Roof,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    #[default]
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
    Slate,
    Shingle,
    Bitumen,
    Wood,
    Glass,
    Green,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HouseStyle {
    Colonial,
    Ranch,
    Cape,
    RaisedRanch,
    SplitLevel,
    Contemporary,
    Conventional,
    Townhouse,
    MultiFamily,
    Bungalow,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<StreetSurface>,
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
    Canopy,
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
    RetainingWall,
    GuardRail,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KerbKind {
    Raised,
    Lowered,
    Flush,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kerb {
    pub line: Vec<Vec2>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<KerbKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireKind {
    Power,
    Telephone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wire {
    pub kind: WireKind,
    pub line: Vec<Vec2>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatercourseKind {
    River,
    Canal,
    Stream,
    Ditch,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Watercourse {
    pub kind: WatercourseKind,
    pub line: Vec<Vec2>,
    pub culvert: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub species: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trunk_diameter_m: Option<f32>,
}

impl Tree {
    pub fn at(position: Vec2) -> Tree {
        Tree { position, height_m: None, crown_radius_m: None, leaf_type: None, leaf_cycle: None, genus: None, species: None, trunk_diameter_m: None }
    }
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
    Gleditsia,
    Crataegus,
    Malus,
    Pyrus,
    Corylus,
    Ginkgo,
    Celtis,
    Alnus,
    Juglans,
    Ailanthus,
    Ficus,
    Eucalyptus,
    Cornus,
    Cercis,
    Zelkova,
    Koelreuteria,
    Paulownia,
    Catalpa,
    Larix,
    Taxus,
    Ilex,
    Olea,
    Prosopis,
    Parkinsonia,
    Washingtonia,
    Phoenix,
}


#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    pub kind: FixtureKind,
    pub position: Vec2,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_limit_kph: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction_deg: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossing: Option<Crossing>,
}

impl Fixture {
    pub fn at(kind: FixtureKind, position: Vec2) -> Fixture {
        Fixture { kind, position, height_m: None, speed_limit_kph: None, direction_deg: None, model: None, text: None, crossing: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crossing {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markings: Option<CrossingMarkings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signals: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tactile: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raised: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kerb: Option<KerbKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrossingMarkings {
    Marked,
    Zebra,
    Ladder,
    Lines,
    Dots,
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
    UnmarkedCrossing,
    TrafficSign,
    StreetNameSign,
    KerbRamp,
    TrafficCalming,
    TurningCircle,
    MiniRoundabout,
    Bollard,
    Gate,
    LiftGate,
    CycleBarrier,
    BusStop,
    TramStop,
    Shelter,
    Bench,
    PicnicTable,
    WasteBin,
    Recycling,
    GritBin,
    PostBox,
    PhoneBox,
    CycleStand,
    ChargingPoint,
    TicketMachine,
    VendingMachine,
    ParkingMeter,
    DrinkingFountain,
    Fountain,
    Artwork,
    Memorial,
    Flagpole,
    InformationBoard,
    Cabinet,
    Transformer,
    Mast,
    Camera,
    Defibrillator,
    Manhole,
    Drain,
    Planter,
    PlayEquipment,
    FitnessEquipment,
    Toilets,
    Pole,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_colour: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cuisine: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entrance: Option<Vec2>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drive_through: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outdoor_seating: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub takeaway: bool,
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
