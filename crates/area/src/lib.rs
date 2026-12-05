
use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub mod geom;
pub mod grid;
pub mod store;
mod terrain;
mod roof;
pub use terrain::Terrain;
pub use geom::Vec2;

pub const SCHEMA: &str = "hidden_neighborhood.area/1";
pub const DESCRIBER_VERSION: u32 = 2;
pub const MIN_SIZE_M: f64 = 200.0;
pub const MAX_SIZE_M: f64 = 800.0;
pub const DEFAULT_SIZE_M: f64 = 600.0;

pub fn data_dir() -> PathBuf {
    for var in ["HIDDEN_NEIGHBORHOOD_DATA", "URBAN_LIFE_DATA"] {
        if let Some(d) = std::env::var_os(var).filter(|d| !d.is_empty()) {
            return PathBuf::from(d);
        }
    }
    if cfg!(windows) {
        if let Some(d) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(d).join("hidden_neighborhood");
        }
    }
    if let Some(d) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(d).join("hidden_neighborhood");
    }
    if let Some(h) = std::env::var_os("HOME") {
        return PathBuf::from(h).join(".local").join("share").join("hidden_neighborhood");
    }
    std::env::temp_dir().join("hidden_neighborhood")
}

pub fn areas_dir() -> PathBuf {
    data_dir().join("areas")
}

pub fn country_at(lat: f64, lon: f64) -> Option<&'static str> {
    let between = |a: f64, b: f64| (a..b).contains(&lon);
    let canada = (lat >= 49.0 && lon < -52.0 && lon > -141.0)
        || (between(-95.15, -89.5) && lat > 48.0 + (-89.5 - lon) / 5.65)
        || (between(-89.5, -84.5) && lat > 48.0)
        || (between(-84.5, -82.4) && lat > 46.3)
        || (between(-82.4, -79.8) && lat > 42.3)
        || (between(-79.8, -79.05) && lat > 43.0)
        || (between(-79.05, -76.5) && lat > 43.6)
        || (between(-76.5, -74.7) && lat > 44.1 + (lon + 76.5) * 0.5)
        || (between(-74.7, -71.5) && lat > 45.01)
        || ((45.01..49.0).contains(&lat) && (-71.5..-52.0).contains(&lon) && !(lat < 47.45 && lon < -67.8))
        || ((43.5..49.0).contains(&lat) && (-66.9..-52.0).contains(&lon));
    if canada {
        return Some("CA");
    }
    let us_boxes = [(24.4, -125.0, 49.4, -66.9), (51.0, -179.0, 71.5, -129.9), (18.5, -161.0, 22.5, -154.5), (17.8, -67.4, 18.6, -65.2)];
    if us_boxes.iter().any(|&(s, w, n, e)| (s..=n).contains(&lat) && (w..=e).contains(&lon)) {
        return Some("US");
    }
    if (45.8..47.81).contains(&lat) && (5.95..10.5).contains(&lon)
        && !(lat > 47.6 && lon > 7.6 && lat > 47.7)
        && !(lat > 47.56 && lon > 8.6 && lon < 9.6 && lat > 47.69)
    {
        return Some("CH");
    }
    if (50.75..53.6).contains(&lat) && (3.35..7.2).contains(&lon) && !(lat < 51.25 && lon < 5.8) {
        return Some("NL");
    }
    if (49.5..51.5).contains(&lat) && (2.5..6.1).contains(&lon) {
        return Some("BE");
    }
    if (42.3..51.1).contains(&lat) && (-4.9..7.7).contains(&lon) && !(lat > 50.5 && lon > 2.4) && !(lat > 47.6 && lon > 7.3) {
        return Some("FR");
    }
    if (47.27..55.1).contains(&lat) && (5.86..15.1).contains(&lon) && !(lat < 50.4 && lon > 12.6) && !(lat > 52.5 && lon > 14.2) && !(lat < 47.8 && lon > 12.9) {
        return Some("DE");
    }
    if (51.4..55.4).contains(&lat) && (-10.6..-6.0).contains(&lon) && !(lat > 54.0 && lon > -8.2) {
        return Some("IE");
    }
    if (49.9..60.9).contains(&lat) && (-8.7..1.8).contains(&lon) {
        return Some("GB");
    }
    if (-44.0..-10.0).contains(&lat) && (112.0..154.0).contains(&lon) {
        return Some("AU");
    }
    if (-47.5..-34.0).contains(&lat) && (166.0..179.0).contains(&lon) {
        return Some("NZ");
    }
    None
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub schema: String,
    #[serde(default)]
    pub describer_version: u32,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub demographics: Option<Demographics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub climate: Option<Climate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecology: Option<Ecology>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transit: Vec<TransitLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub civic: Option<Civic>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drainage: Option<Drainage>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Drainage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drain_spacing_m: Option<f32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub modelled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Demographics {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 5]>,
    pub mean_size: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub senior: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_car: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_car: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_share: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_year_built: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub single_family_share: Option<f32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub modelled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Climate {
    pub source: String,
    pub mean_temp_c: f32,
    pub min_temp_c: f32,
    pub max_temp_c: f32,
    pub precip_mm_yr: f32,
    pub humidity_pct: f32,
    pub frost_months: u8,
    pub arid: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ecology {
    pub source: String,
    pub palm_share: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evergreen_share: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tree_genera: Vec<(TreeGenus, f32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wildlife: Vec<(String, u32)>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub modelled: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitMode {
    #[default]
    Bus,
    Tram,
    Rail,
    Subway,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransitLine {
    pub name: String,
    pub mode: TransitMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headway_min: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stops: Vec<Vec2>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Civic {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waste_day: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrivingSide {
    #[default]
    Right,
    Left,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedUnit {
    #[default]
    Kph,
    Mph,
}

pub fn driving_side_for(country: Option<&str>) -> DrivingSide {
    match country.unwrap_or("") {
        "AG" | "AU" | "BB" | "BD" | "BM" | "BN" | "BS" | "BT" | "BW" | "CY" | "DM" | "FJ" | "GB" | "GD" | "GY"
        | "HK" | "ID" | "IE" | "IN" | "JM" | "JP" | "KE" | "KI" | "KN" | "KY" | "LC" | "LK" | "LS" | "MO" | "MT"
        | "MU" | "MV" | "MW" | "MY" | "MZ" | "NA" | "NP" | "NR" | "NZ" | "PG" | "PK" | "SB" | "SC" | "SG" | "SR"
        | "SZ" | "TH" | "TL" | "TO" | "TT" | "TV" | "TZ" | "UG" | "VC" | "WS" | "ZA" | "ZM" | "ZW" => DrivingSide::Left,
        _ => DrivingSide::Right,
    }
}

pub fn speed_unit_for(country: Option<&str>) -> SpeedUnit {
    match country.unwrap_or("") {
        "US" | "GB" | "LR" | "MM" | "BS" | "BZ" | "DM" | "GD" | "KN" | "LC" | "VC" | "AG" | "WS" => SpeedUnit::Mph,
        _ => SpeedUnit::Kph,
    }
}

pub fn timezone_for(lat: f64, lon: f64) -> (i16, bool) {
    if lat > 35.0 && (-11.0..32.0).contains(&lon) {
        let uk = lat > 49.8 && lon < 1.8 && !(lat < 51.0 && lon > 1.0);
        let pt = lat < 42.2 && lon < -6.2;
        return (if uk || pt { 0 } else if lon > 22.0 { 120 } else { 60 }, true);
    }
    if lat > 24.0 && (-170.0..-50.0).contains(&lon) {
        let h = if lon > -87.5 { -5 } else if lon > -101.5 { -6 } else if lon > -115.0 { -7 } else { -8 };
        let az = (31.3..37.0).contains(&lat) && (-114.8..-109.0).contains(&lon);
        return (h * 60, !az);
    }
    if lat < -10.0 && (110.0..180.0).contains(&lon) {
        if lon > 165.0 { return (720, true); }
        let m = if lon > 141.0 { 600 } else if lon > 129.0 { 570 } else { 480 };
        let dst = lat < -28.0 && lon > 129.0 && !(lon < 141.0 && lat > -26.0);
        return (m, dst && lon > 135.0 || dst && lat < -32.0);
    }
    (((lon / 15.0).round() as i16) * 60, false)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
    pub size_m: f32,
    pub region: String,
    pub country: Option<String>,
    pub attribution: String,
    #[serde(default)]
    pub driving_side: DrivingSide,
    #[serde(default)]
    pub speed_unit: SpeedUnit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utc_offset_min: Option<i16>,
    #[serde(default)]
    pub observes_dst: bool,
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
        self.elevation == Some(Elevation::DenseCloud)
    }

    pub fn cloud_elevation(&self) -> bool {
        matches!(self.elevation, Some(Elevation::Cloud | Elevation::DenseCloud))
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aadt: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aadt_modelled: bool,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub modelled: bool,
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
    #[serde(default, skip_serializing_if = "BuildingModelled::is_empty")]
    pub modelled: BuildingModelled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildingModelled {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eaves_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ridge_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storeys: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof_shape: Option<RoofShape>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof_material: Option<RoofMaterial>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<Wall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<HouseStyle>,
}

impl BuildingModelled {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<Wall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall_colour: Option<[u8; 3]>,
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

    pub fn default_height(self) -> f32 {
        match self {
            BuildingKind::House => 7.0,
            BuildingKind::Terrace | BuildingKind::School => 9.0,
            BuildingKind::Apartments => 15.0,
            BuildingKind::Shop | BuildingKind::Restaurant => 5.0,
            BuildingKind::Shed | BuildingKind::Greenhouse => 2.5,
            BuildingKind::Garage => 3.0,
            BuildingKind::Other => 6.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Roof {
    pub shape: Option<RoofShape>,
    pub ridge_bearing_deg: Option<f32>,
    pub material: Option<RoofMaterial>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<f32>,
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

impl Wall {
    pub fn is_rough(self) -> bool {
        matches!(self, Wall::Brick | Wall::Stone | Wall::Wood | Wall::Plaster)
    }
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
    TrafficBarrier,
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
    Billboard,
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
        if !matches!(a.schema.as_str(), SCHEMA | "urban_life.area/1") {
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
