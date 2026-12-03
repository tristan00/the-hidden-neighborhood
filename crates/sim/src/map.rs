pub use area::geom::{bbox, centroid, dist_seg, dist_to_boundary, point_in_polygon, signed_area};
pub use area::{
    BarrierBase, BarrierForm, CrossingMarkings, FixtureKind, FootAccess, KerbKind, LeafCycle, LeafType, ParkingKind, RoofFace, Sides, Smoothness,
    StreetClass, StreetSurface, TreeGenus, Vec2, WireKind,
};

mod fence;
pub use fence::{Fence, FenceMaterial, Opening, OpeningKind};
mod props;
pub use props::{fixture_size, is_fruit_tree, FixtureDetail, Prop, PropKind, Tree};
mod index;
pub use index::{ObstacleGrid, ObstacleIndex};
mod mutate;
mod validate;
mod hash;
mod sample;
pub use sample::test_map;
mod terrain;
mod interior;
pub use interior::{
    Furniture, FurnitureKind, InnerWall, Interior, Level, LevelKind, Passage, PassageKind, Room, RoomKind, Spot, Stash, StashKind, Window,
    INNER_WALL_HALF_M, OUTER_WALL_M, ROOF_THICK_M, SLAB_M, STOREY_CLEAR_M,
};
mod stores;
pub use stores::{Hours, Store, StoreCategory};
mod roofs;
pub use roofs::{derive_roof_links, nearest_on_boundary, MAX_ROOF_DZ_M, MAX_ROOF_GAP_M};
mod car;
pub use car::{car_forms, car_pick, car_pose, car_sized, car_solids, car_stir, smax, CarForm, BED_M, CAR_FORMS};
mod fixture_solids;
pub use fixture_solids::{cabinet_size, gym_kind, model_key};
mod fronts;
pub use fronts::{dense_core, era, front_of, porch_floors, porch_steps, shop_slots, style, Era, Front, ShopSlot, Style, BAY, PORCH_DEEP, PORCH_FLOOR};
mod ground;
pub use ground::{Cover, Ground, BANK_M, GRASS_TOP, KERB_M};
mod play_solids;
mod roof_pieces;
pub use roof_pieces::{roof_pieces, PieceKind, RoofPiece};
mod solids;
pub use solids::{
    car_front, hedge_half, low_signs, poly_gap, porch_door, porch_turned, retaining, ring_poly, seg_gap, sign_plates, thing_solids, tree_stem, trunk_flare,
    yard_axes, Form, Gap, Owner, SignPlate, Solid, COPING, FENCE_CAP, GATE_SWING, HEDGE_REACH, NEVER, PARAPET_OUT, PARAPET_RISE, PIER, POOL_APRON,
    POOL_RIM, PORCH_HEAD,
};
mod surface;
pub use surface::{
    dist_to_way, door_of, is_rectangle, longest_edge_dir, outset, pitched_roof, prop_yaw, roof_height, surface_height, vary, Door, PitchedRoof,
    RoofForm, Surface, SurfaceKind, WayKind, DECK_SIZE, DECK_TOP, FENCE_TOP_HALF_WIDTH, RAIL_MIN_WIDTH, ROOF_EAVE_DROP, ROOF_OVERHANG,
    SOLID_REACH_M, STEP_HALF_ALONG, STEP_HALF_OUT, STEP_OUT, STEP_TOP,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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

#[derive(Clone, Debug, PartialEq)]
pub struct BuildingPart {
    pub outline: Vec<Vec2>,
    pub storeys: f32,
    pub base_m: f32,
    pub top_m: f32,
    pub roof: Roof,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Building {
    pub kind: BuildingKind,
    pub kind_source: Source,
    pub footprint: Vec<Vec2>,
    pub holes: Vec<Vec<Vec2>>,
    pub parts: Vec<BuildingPart>,
    pub height: f32,
    pub base_m: f32,
    pub ground_elevation_m: Option<f32>,
    pub wall: WallKind,
    pub wall_source: Source,
    pub wall_colour: Option<[u8; 3]>,
    pub roof_faces: Vec<RoofFace>,
    pub roof_completion: Vec<RoofFace>,
    pub roof: Roof,
    pub storeys: f32,
    pub entrance: Option<u32>,
    pub entrance_t: Option<f32>,
    pub secondary_entrances: Vec<(u32, f32)>,
    pub year: Option<u16>,
    pub style: Option<area::HouseStyle>,
    pub purpose: Option<String>,
    pub units: u16,
    pub frame: Option<area::Frame>,
    pub basement: Option<bool>,
    pub solar: bool,
    pub garage: Option<area::GarageRecord>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RoofShape {
    #[default]
    Auto,
    Flat,
    Gabled,
    Hipped,
    Skillion,
    HalfHip,
    Mansard,
    Gambrel,
    Pyramid,
    Complex,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Roof {
    pub shape: RoofShape,
    pub rise_m: f32,
    pub ridge_dir: Vec2,
    pub source: Source,
    pub material: Option<area::RoofMaterial>,
    pub colour: Option<[u8; 3]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WallKind {
    #[default]
    Brick,
    Stone,
    Concrete,
    Glass,
    Metal,
    Wood,
    Plaster,
}

impl WallKind {
    pub fn is_rough(self) -> bool {
        matches!(self, WallKind::Brick | WallKind::Stone | WallKind::Wood)
    }

    pub fn is_wood(self) -> bool {
        self == WallKind::Wood
    }
}

impl BuildingKind {
    pub fn default_wall(self) -> WallKind {
        match self {
            BuildingKind::House | BuildingKind::Terrace | BuildingKind::Restaurant | BuildingKind::School => WallKind::Brick,
            BuildingKind::Apartments | BuildingKind::Garage | BuildingKind::Other => WallKind::Concrete,
            BuildingKind::Shop | BuildingKind::Greenhouse => WallKind::Glass,
            BuildingKind::Shed => WallKind::Wood,
        }
    }
}

impl Building {
    pub fn new(kind: BuildingKind, footprint: Vec<Vec2>, height: f32) -> Building {
        Building { kind, footprint, height, wall: kind.default_wall(), ..Default::default() }
    }

    pub fn contains(&self, p: Vec2) -> bool {
        point_in_polygon(p, &self.footprint) && !self.holes.iter().any(|h| point_in_polygon(p, h))
    }

    pub fn storey_count(&self) -> u8 {
        if self.storeys > 0.0 {
            self.storeys.floor().clamp(1.0, 60.0) as u8
        } else {
            ((self.height - 0.4) / 2.9).round().clamp(1.0, 60.0) as u8
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Way {
    pub points: Vec<Vec2>,
    pub width: f32,
    pub edges: [Edge; 2],
    pub drawn: bool,
    pub steps: bool,
    pub class: Option<StreetClass>,
    pub turn_start_m: f32,
    pub turn_end_m: f32,
    pub service: bool,
    pub unlit: bool,
    pub lit: bool,
    pub unpaved: bool,
    pub bridge: bool,
    pub deck_elevation_m: Option<f32>,
    pub foot_access: Option<FootAccess>,
    pub name: Option<String>,
    pub surface: Option<StreetSurface>,
    pub sidewalk_surface: Option<StreetSurface>,
    pub sidewalk_modelled: bool,
    pub oneway: Option<bool>,
    pub lanes: Option<u8>,
    pub center_marking: Option<bool>,
    pub cycle_lane_sides: Option<Sides>,
    pub parking_left: Option<ParkingKind>,
    pub parking_right: Option<ParkingKind>,
    pub speed_limit_kph: Option<u16>,
    pub smoothness: Option<Smoothness>,
    pub handrail: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edge {
    pub kerb_m: f32,
    pub verge_m: f32,
    pub walk_m: f32,
}

impl Edge {
    pub fn reach(&self) -> f32 {
        self.verge_m + self.walk_m
    }
    pub fn max(self, o: Edge) -> Edge {
        let walk = if self.walk_m >= o.walk_m { self } else { o };
        Edge { kerb_m: self.kerb_m.max(o.kerb_m), ..walk }
    }
    pub fn holds(&self, d: f32) -> bool {
        self.walk_m > 0.0 && d >= self.verge_m && d <= self.reach()
    }
}

pub const DEFAULT_WALK_M: f32 = 1.8;
pub const PARKED_CAR_LENGTH_M: f32 = 4.6;
pub const PARKED_CAR_WIDTH_M: f32 = 1.85;
pub const CYCLE_LANE_WIDTH_M: f32 = 1.6;

pub fn parking_angle(kind: ParkingKind) -> f32 {
    match kind {
        ParkingKind::Diagonal => std::f32::consts::FRAC_PI_4,
        ParkingKind::Perpendicular => std::f32::consts::FRAC_PI_2,
        _ => 0.0,
    }
}

pub fn parking_depth(kind: ParkingKind) -> f32 {
    if kind == ParkingKind::None {
        return 0.0;
    }
    let a = parking_angle(kind);
    PARKED_CAR_WIDTH_M * a.cos().abs() + PARKED_CAR_LENGTH_M * a.sin().abs() + 0.25
}

impl Way {
    pub fn new(points: Vec<Vec2>, width: f32) -> Way {
        Way { points, width, edges: [Edge { kerb_m: KERB_M, verge_m: 0.0, walk_m: DEFAULT_WALK_M }; 2], drawn: true, ..Default::default() }
    }
    pub fn is_bridge(&self) -> bool { self.bridge || self.deck_elevation_m.is_some() }
    pub fn along_to(&self, seg: usize) -> f32 { self.points.windows(2).take(seg).map(|s| s[0].dist(s[1])).sum() }
    pub fn at(&self, along: f32) -> (Vec2, Vec2) {
        let mut left = along;
        let mut out = (self.points[0], Vec2::new(1.0, 0.0));
        for s in self.points.windows(2) {
            let len = s[0].dist(s[1]);
            if len < 1e-3 { continue }
            let u = (s[1] - s[0]) / len;
            out = (s[0] + u * left.clamp(0.0, len), u);
            if left <= len { break }
            left -= len;
        }
        out
    }
    pub fn edge(&self, left: bool) -> Edge { self.edges[usize::from(!left)] }
    pub fn kerbed(&self) -> bool { self.edges.iter().any(|e| e.kerb_m > 0.0) }
    pub fn walked(&self) -> bool { self.edges.iter().any(|e| e.walk_m > 0.0) }
    pub fn turns(&self) -> f32 { self.turn_start_m + self.turn_end_m }
    pub fn cycle_width(&self, left: bool) -> f32 {
        if matches!((self.cycle_lane_sides, left), (Some(Sides::Both), _) | (Some(Sides::Left), true) | (Some(Sides::Right), false)) { CYCLE_LANE_WIDTH_M } else { 0.0 }
    }
    pub fn reserve_width(&self, left: bool) -> f32 {
        self.cycle_width(left) + parking_depth(if left { self.parking_left } else { self.parking_right }.unwrap_or(ParkingKind::None))
    }
    pub fn travel_bounds(&self) -> (f32, f32) {
        (-self.width * 0.5 + self.reserve_width(false), self.width * 0.5 - self.reserve_width(true))
    }
    pub fn outer_half(&self) -> f32 {
        self.width * 0.5 + self.edges[0].reach().max(self.edges[1].reach())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AreaKind {
    #[default]
    Yard,
    Park,
    Water,
    Wetland,
    Field,
    Wood,
    Paved,
    Carriageway,
    Bay,
    Cycleway,
    Footway,
    Platform,
    Hump,
    Grass,
    Planting,
    Shrubs,
    Bare,
    Pitch,
    Playground,
    CarPark,
    Forecourt,
    Apron,
    Pit,
}

pub fn desert_at(lat: f64, lon: f64) -> bool {
    (31.0..37.6).contains(&lat) && (-118.0..-104.0).contains(&lon) && !(lon < -117.0 && lat < 34.3)
}

impl AreaKind {
    pub fn lot(self) -> bool { matches!(self, AreaKind::Paved | AreaKind::CarPark) }
    pub fn carriage(self) -> bool { matches!(self, AreaKind::Carriageway | AreaKind::Bay | AreaKind::Cycleway | AreaKind::Hump) }
    pub fn street(self) -> bool { self.carriage() || matches!(self, AreaKind::Footway | AreaKind::Platform) }
    pub fn green(self) -> bool {
        matches!(self, AreaKind::Park | AreaKind::Wetland | AreaKind::Field | AreaKind::Wood | AreaKind::Shrubs | AreaKind::Grass | AreaKind::Pitch | AreaKind::Playground)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Area {
    pub kind: AreaKind,
    pub polygon: Vec<Vec2>,
    pub holes: Vec<Vec<Vec2>>,
    pub surface: Option<StreetSurface>,
    pub sport: Option<String>,
    pub name: Option<String>,
    pub height_m: Option<f32>,
    pub leaf_type: Option<LeafType>,
    pub capacity: Option<u16>,
}

const PLAY_LAWN_M2: f32 = 400.0;
const COMPACT: f32 = 24.0;

impl Area {
    pub fn play_lawn(&self) -> bool {
        let n = self.polygon.len();
        let rim: f32 = (0..n).map(|i| self.polygon[i].dist(self.polygon[(i + 1) % n])).sum();
        let area = signed_area(&self.polygon).abs();
        self.kind == AreaKind::Playground && self.surface.is_none() && area > PLAY_LAWN_M2 && rim * rim < COMPACT * area
    }
    pub fn new(kind: AreaKind, polygon: Vec<Vec2>) -> Area {
        Area { kind, polygon, ..Default::default() }
    }
    pub fn contains(&self, p: Vec2) -> bool {
        point_in_polygon(p, &self.polygon) && !self.holes.iter().any(|h| point_in_polygon(p, h))
    }
    pub fn edge_distance(&self, p: Vec2) -> f32 {
        self.holes.iter().map(|h| dist_to_boundary(h, p)).fold(dist_to_boundary(&self.polygon, p), f32::min)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipeMaterial {
    Pvc,
    CastIron,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drainpipe {
    pub pos: Vec2,
    pub building: u32,
    pub top_m: f32,
    pub diameter_cm: f32,
    pub material: PipeMaterial,
}

impl Drainpipe {
    pub fn load_kg(&self) -> f32 {
        match self.material {
            PipeMaterial::Pvc => 8.0,
            PipeMaterial::CastIron => 40.0,
        }
    }

    pub fn is_smooth(&self) -> bool {
        self.material == PipeMaterial::Pvc
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoofLink {
    pub a: u32,
    pub b: u32,
    pub from: Vec2,
    pub to: Vec2,
    pub gap_m: f32,
    pub dz: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crossing {
    pub at: Vec2,
    pub along: Vec2,
    pub width: f32,
    pub marks: Option<CrossingMarkings>,
    pub signals: bool,
    pub island: bool,
    pub tactile: bool,
    pub kerb: Option<KerbKind>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wire {
    pub kind: WireKind,
    pub points: Vec<Vec2>,
    pub height_m: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Kerb {
    pub points: Vec<Vec2>,
    pub kind: Option<KerbKind>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WallStyle {
    pub wall: u32,
    pub height_m: Option<f32>,
    pub material: Option<FenceMaterial>,
    pub colour: Option<[u8; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub a: Vec2,
    pub b: Vec2,
    pub width: f32,
}

pub const WATER_RISE: f32 = 0.03;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Land {
    Us,
    Gb,
    Nl,
    De,
    Fr,
}

pub fn land(country: &str) -> Land {
    match country {
        "US" | "CA" => Land::Us,
        "GB" | "IE" | "AU" | "NZ" => Land::Gb,
        "NL" | "BE" => Land::Nl,
        "FR" => Land::Fr,
        _ => Land::De,
    }
}

pub fn country(map: &MapData) -> &str {
    match map.region.as_str() {
        _ if !map.country.is_empty() => map.country.as_str(),
        "uk_ireland" => "GB",
        "na_east" | "na_west" => "US",
        "au_east" | "au_south" => "AU",
        "nz" => "NZ",
        _ => "",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    Osm,
    Parcels,
    Aerial,
    #[default]
    Generated,
    Lidar,
    Places,
    Observed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lot {
    pub outline: Vec<Vec2>,
    pub storeys: f32,
    pub year_built: u16,
    pub residential: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YardKind {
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
    Canopy,
    Greenhouse,
    Shrub,
    Bay,
    Steps,
}

impl YardKind {
    pub fn default_height_m(self) -> f32 {
        match self {
            YardKind::Pool => 0.1,
            YardKind::HotTub => 0.9,
            YardKind::Patio => 0.05,
            YardKind::Driveway => 0.02,
            YardKind::Deck => 0.45,
            YardKind::RaisedBed => 0.35,
            YardKind::GardenBed => 0.08,
            YardKind::Trampoline => 0.9,
            YardKind::PlaySet => 2.2,
            YardKind::Woodpile => 1.0,
            YardKind::Car => 1.5,
            YardKind::Porch => 0.5,
            YardKind::Canopy => 2.8,
            YardKind::Greenhouse => 2.2,
            YardKind::Shrub => 0.9,
            YardKind::Bay => 3.1,
            YardKind::Steps => 0.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct YardObject {
    pub kind: YardKind,
    pub outline: Vec<Vec2>,
    pub height_m: f32,
    pub colour: Option<[u8; 3]>,
    pub surface: Option<StreetSurface>,
    pub source: Source,
}

impl YardObject {
    pub fn step_count(&self) -> usize {
        (self.height_m / 0.18).ceil().max(1.0) as usize
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MapData {
    pub name: String,
    pub width: f32,
    pub height: f32,
    pub terrain: Option<area::Terrain>,
    pub spawn: Vec2,
    pub buildings: Vec<Building>,
    pub roads: Vec<Way>,
    pub paths: Vec<Way>,
    pub alleys: Vec<Way>,
    pub railways: Vec<Way>,
    pub region: String,
    pub country: String,
    pub kerb_m: f32,
    pub lat_lon: (f64, f64),
    pub attribution: String,
    pub areas: Vec<Area>,
    pub fences: Vec<Fence>,
    pub props: Vec<Prop>,
    pub fixture_details: Vec<FixtureDetail>,
    pub things: Vec<crate::humans::Thing>,
    pub openings: Vec<Opening>,
    pub drainpipes: Vec<Drainpipe>,
    pub trees: Vec<Tree>,
    pub roof_links: Vec<RoofLink>,
    pub lots: Vec<Lot>,
    pub yard_objects: Vec<YardObject>,
    pub interiors: Vec<Interior>,
    pub stores: Vec<Store>,
    pub sign_names: Vec<(Vec2, String, Vec2)>,
    pub prop_facing: Vec<(Vec2, Vec2)>,
    pub crossings: Vec<Crossing>,
    pub marks: Vec<Mark>,
    pub walls: Vec<Vec<Vec2>>,
    pub wall_styles: Vec<WallStyle>,
    pub wires: Vec<Wire>,
    pub kerbs: Vec<Kerb>,
    pub index: ObstacleIndex,
}

impl MapData {
    pub fn interior_of(&self, bi: usize) -> Option<&Interior> {
        self.interiors.binary_search_by_key(&(bi as u32), |it| it.building).ok().map(|k| &self.interiors[k])
    }

    pub fn stores_in(&self, bi: usize) -> &[Store] {
        let lo = self.stores.partition_point(|s| (s.building as usize) < bi);
        let hi = self.stores.partition_point(|s| (s.building as usize) <= bi);
        &self.stores[lo..hi]
    }
}
