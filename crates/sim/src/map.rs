
use crate::core::hash::Hasher;
use crate::core::SimError;
pub use area::{BarrierBase, BarrierForm, FootAccess, LeafCycle, LeafType, ParkingKind, RoofFace, Sides, StreetSurface, TreeGenus};
mod terrain;

mod interior;
pub use interior::{
    dist_seg, dist_to_boundary, Furniture, FurnitureKind, InnerWall, Interior, Level, LevelKind, Passage, PassageKind, Room, RoomKind, Spot, Stash,
    StashKind, Window, INNER_WALL_HALF_M, OUTER_WALL_M, ROOF_THICK_M, SLAB_M, STOREY_CLEAR_M,
};
mod stores;
pub use stores::{Hours, Store, StoreCategory};
mod roofs;
pub use roofs::{bbox, derive_roof_links, nearest_on_boundary, MAX_ROOF_DZ_M, MAX_ROOF_GAP_M};
mod surface;
pub use surface::{
    dist_to_way, door_of, is_rectangle, kerb_runs, longest_edge_dir, yard_is_surface, outset, pitched_roof, prop_yaw, roof_height, signed_area, surface_height, vary, Door,
    PitchedRoof, RoofForm, Surface, SurfaceKind, WayKind, ASPHALT_TOP, DECK_SIZE, DECK_TOP, FENCE_TOP_HALF_WIDTH, GRASS_TOP, KERB_HALF_WIDTH,
    KERB_TOP, PATH_EDGE_EXTRA, PATH_EDGE_TOP, PATH_TOP, PAVEMENT_EXTRA, PAVEMENT_TOP, RAIL_MIN_WIDTH, RAIL_TOP, ROOF_EAVE_DROP,
    ROOF_OVERHANG, STEP_HALF_ALONG, STEP_HALF_OUT, STEP_OUT, STEP_TOP,
};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Vec2 {
        Vec2 { x, y }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Clone, Debug, PartialEq)]
pub struct Building {
    pub kind: BuildingKind,
    pub kind_source: Source,
    pub footprint: Vec<Vec2>,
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
    /// The year it was built where a register says (for how it is drawn: its era's windows and trim).
    pub year: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoofShape {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roof {
    pub shape: RoofShape,
    pub rise_m: f32,
    pub ridge_dir: Vec2,
    pub source: Source,
    pub clay_tile: bool,
    pub metal: bool,
    pub colour: Option<[u8; 3]>,
}

impl Default for Roof {
    fn default() -> Roof {
        Roof { shape: RoofShape::Auto, rise_m: 0.0, ridge_dir: Vec2::new(0.0, 0.0), source: Source::Generated, clay_tile: false, metal: false, colour: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallKind {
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
        matches!(self, WallKind::Brick | WallKind::Stone | WallKind::Wood | WallKind::Plaster)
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
        Building { kind, kind_source: Source::Generated, footprint, height, base_m: 0.0, ground_elevation_m: None, wall: kind.default_wall(), wall_source: Source::Generated, wall_colour: None, roof_faces: Vec::new(), roof_completion: Vec::new(), roof: Roof::default(), storeys: 0.0, entrance: None, year: None }
    }

    pub fn storey_count(&self) -> u8 {
        if self.storeys > 0.0 {
            self.storeys.floor().clamp(1.0, 60.0) as u8
        } else {
            ((self.height - 0.4) / 2.9).round().clamp(1.0, 60.0) as u8
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub points: Vec<Vec2>,
    pub width: f32,
    pub verge_m: f32,
    pub walk_m: f32,
    pub walk_sides: WalkSides,
    pub service: bool,
    pub unlit: bool,
    pub lit: bool,
    pub unpaved: bool,
    pub bridge: bool,
    pub deck_elevation_m: Option<f32>,
    pub foot_access: Option<FootAccess>,
    pub name: Option<String>,
    pub surface: Option<StreetSurface>,
    pub oneway: Option<bool>,
    pub lanes: Option<u8>,
    pub center_marking: Option<bool>,
    pub cycle_lane_sides: Option<Sides>,
    pub parking_left: Option<ParkingKind>,
    pub parking_right: Option<ParkingKind>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WalkSides {
    #[default]
    Both,
    Left,
    Right,
}

pub const DEFAULT_WALK_M: f32 = PAVEMENT_EXTRA * 0.5;
pub const PARKED_CAR_LENGTH_M: f32 = 4.6;
pub const PARKED_CAR_WIDTH_M: f32 = 1.85;
pub const CYCLE_LANE_WIDTH_M: f32 = 1.6;

pub fn parking_angle(kind: ParkingKind) -> f32 {
    match kind { ParkingKind::Diagonal => std::f32::consts::FRAC_PI_4, ParkingKind::Perpendicular => std::f32::consts::FRAC_PI_2, _ => 0.0 }
}

pub fn parking_depth(kind: ParkingKind) -> f32 {
    if kind == ParkingKind::None { return 0.0 }
    let a = parking_angle(kind);
    PARKED_CAR_WIDTH_M * a.cos().abs() + PARKED_CAR_LENGTH_M * a.sin().abs() + 0.25
}

impl Way {
    pub fn new(points: Vec<Vec2>, width: f32) -> Way {
        Way { points, width, verge_m: 0.0, walk_m: DEFAULT_WALK_M, walk_sides: WalkSides::Both, service: false, unlit: false, lit: false, unpaved: false, bridge: false, deck_elevation_m: None, foot_access: None, name: None, surface: None, oneway: None, lanes: None, center_marking: None, cycle_lane_sides: None, parking_left: None, parking_right: None }
    }
    pub fn is_bridge(&self) -> bool { self.bridge || self.deck_elevation_m.is_some() }
    pub fn along_to(&self, seg: usize) -> f32 {
        self.points.windows(2).take(seg).map(|s| (s[1].x - s[0].x).hypot(s[1].y - s[0].y)).sum()
    }
    pub fn walk_on(&self, left: bool) -> f32 {
        match (self.walk_sides, left) {
            (WalkSides::Both, _) | (WalkSides::Left, true) | (WalkSides::Right, false) => self.walk_m,
            _ => 0.0,
        }
    }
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
        self.width * 0.5 + self.verge_m + self.walk_m
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaKind {
    Yard,
    Park,
    Water,
    Field,
    Wood,
    Paved,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub kind: AreaKind,
    pub polygon: Vec<Vec2>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fence {
    pub points: Vec<Vec2>,
    pub height: f32,
    pub material: FenceMaterial,
    pub form: Option<BarrierForm>,
    pub colour: Option<[u8; 3]>,
    pub base: Option<BarrierBase>,
    pub top_width_cm: f32,
    pub see_through_cm: f32,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FenceMaterial {
    Wood,
    Metal,
    ChainLink,
    Brick,
    Stone,
    Hedge,
}

impl FenceMaterial {
    pub fn default_top_width_cm(self) -> f32 {
        match self {
            FenceMaterial::Wood => 9.0,
            FenceMaterial::Brick | FenceMaterial::Stone => 22.0,
            FenceMaterial::Metal => 3.0,
            FenceMaterial::ChainLink | FenceMaterial::Hedge => 0.0,
        }
    }

    pub fn default_see_through_cm(self) -> f32 {
        match self {
            FenceMaterial::ChainLink => 5.0,
            FenceMaterial::Metal => 11.0,
            _ => 0.0,
        }
    }
}

impl From<area::BarrierMaterial> for FenceMaterial {
    fn from(material: area::BarrierMaterial) -> Self {
        match material {
            area::BarrierMaterial::Wood => Self::Wood,
            area::BarrierMaterial::Metal => Self::Metal,
            area::BarrierMaterial::ChainLink => Self::ChainLink,
            area::BarrierMaterial::Brick => Self::Brick,
            area::BarrierMaterial::Stone => Self::Stone,
        }
    }
}

impl Fence {
    pub fn resolved_form(&self) -> BarrierForm {
        self.form.unwrap_or(match self.material {
            FenceMaterial::ChainLink => BarrierForm::ChainLink,
            FenceMaterial::Metal => BarrierForm::Picket,
            FenceMaterial::Wood if self.height < 1.5 || self.see_through_cm > 0.0 => BarrierForm::Picket,
            _ => BarrierForm::Panel,
        })
    }
    pub fn horizontal_members(&self) -> Vec<(f32, f32)> {
        let bottom = self.base.map_or(0.0, |b| b.height_m);
        let top = (self.height - 0.04).max(bottom);
        match self.resolved_form() {
            BarrierForm::Rail | BarrierForm::Slat => {
                let slat = self.resolved_form() == BarrierForm::Slat;
                let count = if slat { ((top - bottom) / 0.16).ceil().max(1.0) as usize } else { 3 };
                let half = if slat { 0.055 } else { 0.06 };
                (0..count).map(|i| { let y = bottom + (top - bottom) * (i as f32 + 0.5) / count as f32; ((y - half).max(bottom), (y + half).min(top)) }).collect()
            }
            BarrierForm::Picket if self.material == FenceMaterial::Metal => vec![(bottom + 0.06, bottom + 0.10), (top - 0.08, top - 0.04)],
            BarrierForm::Picket => [bottom + 0.3, bottom + (top - bottom) * 0.8].into_iter().filter(|&y| y < top).map(|y| ((y - 0.03).max(bottom), (y + 0.03).min(top))).collect(),
            _ => Vec::new(),
        }
    }
    pub fn upper_gap_cm(&self) -> f32 {
        match self.resolved_form() {
            BarrierForm::Panel => 0.0,
            BarrierForm::ChainLink => if self.see_through_cm > 0.0 { self.see_through_cm } else { 5.0 },
            BarrierForm::Picket => if self.see_through_cm > 0.0 { self.see_through_cm } else if self.material == FenceMaterial::Metal { 10.8 } else { 13.0 },
            _ => (self.points.windows(2).map(|s| (s[1].x - s[0].x).hypot(s[1].y - s[0].y)).fold(0.0, f32::max).min(2.0) - 0.1).max(0.0) * 100.0,
        }
    }
    pub fn aperture_bands(&self) -> Vec<(f32, f32, f32)> {
        let width = self.upper_gap_cm();
        let bottom = self.base.map_or(0.0, |b| b.height_m);
        let top = (self.height - 0.04).max(bottom);
        if width <= 0.0 { return Vec::new(); }
        if self.resolved_form() == BarrierForm::ChainLink {
            let height = width / 100.0;
            let rows = ((top - bottom) / (height + 0.007)).ceil().max(0.0) as usize;
            return (0..rows).map(|i| { let y = bottom + i as f32 * (height + 0.007); (y, (y + height).min(top), width) }).collect();
        }
        let mut bands = Vec::new();
        let mut y = bottom;
        for (lo, hi) in self.horizontal_members() {
            if lo > y { bands.push((y, lo, width)); }
            y = y.max(hi);
        }
        if y < top { bands.push((y, top, width)); }
        bands
    }
    pub fn gap_cm_at(&self, height_m: f32) -> f32 {
        self.aperture_bands().into_iter().find(|&(lo, hi, _)| height_m >= lo && height_m < hi).map_or(0.0, |(_, _, width)| width)
    }
    pub fn material_at(&self, height_m: f32) -> FenceMaterial {
        self.base.filter(|b| height_m < b.height_m).map_or(if self.resolved_form() == BarrierForm::ChainLink { FenceMaterial::ChainLink } else { self.material }, |b| b.material.into())
    }
    pub fn new(points: Vec<Vec2>, height: f32) -> Fence {
        Fence::of(points, height, FenceMaterial::Wood)
    }

    pub fn of(points: Vec<Vec2>, height: f32, material: FenceMaterial) -> Fence {
        Fence { points, height, material, form: None, colour: None, base: None, top_width_cm: material.default_top_width_cm(), see_through_cm: material.default_see_through_cm(), source: Source::Generated }
    }

    pub fn length(&self) -> f32 {
        self.points.windows(2).map(|s| ((s[1].x - s[0].x).powi(2) + (s[1].y - s[0].y).powi(2)).sqrt()).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningKind {
    Gap,
    Hole,
    Gate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    pub source: Source,
    pub fence: u32,
    pub s0: f32,
    pub s1: f32,
    pub bottom_cm: f32,
    pub top_cm: f32,
    pub kind: OpeningKind,
}

impl Opening {
    pub fn human_passable(&self, fence_height_m: f32) -> bool {
        matches!(self.kind, OpeningKind::Gate | OpeningKind::Gap) && self.s1 - self.s0 >= 0.7 && self.bottom_cm < 10.0 && self.top_cm >= (fence_height_m * 100.0 - 5.0).min(175.0)
    }
    pub fn width_cm(&self) -> f32 {
        (self.s1 - self.s0) * 100.0
    }
    pub fn height_cm(&self) -> f32 {
        self.top_cm - self.bottom_cm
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
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tree {
    pub prop: u32,
    pub height_m: f32,
    pub trunk_radius_m: f32,
    pub crown_radius_m: f32,
    pub lowest_branch_m: f32,
    pub palm: bool,
    pub source: Source,
    pub height_measured: bool,
    pub leaf_type: Option<LeafType>,
    pub leaf_cycle: Option<LeafCycle>,
    pub genus: Option<TreeGenus>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Bin,
    Dumpster,
    Bench,
    Tree,
    Streetlamp,
    Drain,
    Compost,
    Deck,
    Hedge,
    Hydrant,
    Mailbox,
    PostBox,
    UtilityPole,
    StreetSign,
    StopSign,
    GiveWaySign,
    TrafficLight,
    SpeedLimitSign,
    SpeedZoneSign,
}

impl PropKind {
    pub fn solid_box(self) -> Option<(f32, f32, f32)> {
        match self {
            PropKind::Bin => Some((0.62, 0.7, 1.0)),
            PropKind::Dumpster => Some((3.0, 1.4, 1.3)),
            PropKind::Compost => Some((1.0, 1.0, 0.8)),
            PropKind::Bench => Some((1.6, 0.5, 0.48)),
            PropKind::Hydrant => Some((0.32, 0.32, 0.8)),
            PropKind::Mailbox => Some((0.2, 0.2, 1.2)),
            PropKind::PostBox => Some((0.55, 0.55, 1.6)),
            PropKind::UtilityPole => Some((0.3, 0.3, 9.0)),
            PropKind::StreetSign | PropKind::StopSign | PropKind::GiveWaySign | PropKind::SpeedLimitSign | PropKind::SpeedZoneSign => Some((0.08, 0.08, 2.6)),
            PropKind::TrafficLight => Some((0.16, 0.16, 3.4)),
            PropKind::Streetlamp => Some((0.25, 0.25, 4.6)),
            PropKind::Tree | PropKind::Drain | PropKind::Deck | PropKind::Hedge => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    pub kind: PropKind,
    pub pos: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixtureDetail {
    pub prop: u32,
    pub height_m: Option<f32>,
    pub speed_limit_kph: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crossing {
    pub at: Vec2,
    pub along: Vec2,
    pub width: f32,
    pub zebra: bool,
}

impl MapData {
    pub fn facing_of(&self, p: Vec2) -> Option<Vec2> {
        self.prop_facing.iter().find(|(q, _)| (q.x - p.x).hypot(q.y - p.y) < 0.05).map(|(_, f)| *f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Osm,
    Parcels,
    Aerial,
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
            YardKind::Greenhouse => 2.2,
            YardKind::Shrub => 0.9,
            YardKind::Bay => 3.1,
            YardKind::Steps => 0.5,
        }
    }
}

pub const CAR_CLEARANCE_M: f32 = 0.2;

#[derive(Clone, Debug, PartialEq)]
pub struct YardObject {
    pub kind: YardKind,
    pub outline: Vec<Vec2>,
    pub height_m: f32,
    pub colour: Option<[u8; 3]>,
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
    /// ISO country code of the place ("GB", "NL"), empty where unknown.
    pub country: String,
    /// The place's centre in degrees: where the sun stands.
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
    pub index: ObstacleIndex,
}

const GRID_CELL_M: f32 = 8.0;

#[derive(Debug)]
pub struct ObstacleGrid {
    w: usize,
    h: usize,
    cells: Vec<Vec<u32>>,
    buildings: usize,
    areas: usize,
    other_counts: [usize; 8],
    surf: surface::SurfaceGrid,
}

const LAKE_BIT: u32 = 1 << 31;

impl ObstacleGrid {
    fn build(map: &MapData) -> ObstacleGrid {
        let w = (map.width / GRID_CELL_M).ceil().max(1.0) as usize + 1;
        let h = (map.height / GRID_CELL_M).ceil().max(1.0) as usize + 1;
        let mut cells = vec![Vec::new(); w * h];
        let mut add = |id: u32, poly: &[Vec2]| {
            if poly.is_empty() {
                return;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
            for p in poly {
                x0 = x0.min(p.x);
                y0 = y0.min(p.y);
                x1 = x1.max(p.x);
                y1 = y1.max(p.y);
            }
            let clamp = |v: f32, n: usize| ((v / GRID_CELL_M).floor().max(0.0) as usize).min(n - 1);
            for cy in clamp(y0, h)..=clamp(y1, h) {
                for cx in clamp(x0, w)..=clamp(x1, w) {
                    cells[cy * w + cx].push(id);
                }
            }
        };
        for (i, b) in map.buildings.iter().enumerate() {
            add(i as u32, &b.footprint);
        }
        for (i, a) in map.areas.iter().enumerate() {
            if a.kind == AreaKind::Water {
                add(LAKE_BIT | i as u32, &a.polygon);
            }
        }
        ObstacleGrid { w, h, cells, buildings: map.buildings.len(), areas: map.areas.len(), other_counts: Self::counts(map), surf: surface::SurfaceGrid::build(map, GRID_CELL_M, w, h) }
    }

    fn counts(map: &MapData) -> [usize; 8] {
        [map.roads.len(), map.paths.len(), map.alleys.len(), map.railways.len(), map.fences.len(), map.props.len(), map.yard_objects.len(), map.things.len()]
    }

    fn matches(&self, map: &MapData) -> bool {
        self.buildings == map.buildings.len() && self.areas == map.areas.len() && self.other_counts == Self::counts(map)
    }

    fn blocked(&self, map: &MapData, p: Vec2) -> bool {
        let cx = ((p.x / GRID_CELL_M).floor().max(0.0) as usize).min(self.w - 1);
        let cy = ((p.y / GRID_CELL_M).floor().max(0.0) as usize).min(self.h - 1);
        self.cells[cy * self.w + cx].iter().any(|&id| {
            if id & LAKE_BIT != 0 {
                point_in_polygon(p, &map.areas[(id & !LAKE_BIT) as usize].polygon) && !map.on_bridge(p)
            } else {
                point_in_polygon(p, &map.buildings[id as usize].footprint)
            }
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct ObstacleIndex(Option<std::sync::Arc<ObstacleGrid>>);

impl ObstacleIndex {
    fn surface_grid(&self, map: &MapData) -> Option<&surface::SurfaceGrid> {
        self.0.as_ref().filter(|g| g.matches(map)).map(|g| &g.surf)
    }
}

impl PartialEq for ObstacleIndex {
    fn eq(&self, _: &ObstacleIndex) -> bool {
        true
    }
}

pub fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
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

    pub fn in_bounds(&self, p: Vec2) -> bool {
        p.x >= 0.0 && p.y >= 0.0 && p.x <= self.width && p.y <= self.height
    }

    pub fn is_blocked(&self, p: Vec2) -> bool {
        if !self.in_bounds(p) {
            return true;
        }
        if let Some(grid) = self.index.0.as_ref().filter(|g| g.matches(self)) {
            return grid.blocked(self, p);
        }
        self.is_blocked_scan(p)
    }

    pub fn is_blocked_scan(&self, p: Vec2) -> bool {
        !self.in_bounds(p)
            || self.buildings.iter().any(|b| point_in_polygon(p, &b.footprint))
            || self.areas.iter().any(|a| a.kind == AreaKind::Water && point_in_polygon(p, &a.polygon)) && !self.on_bridge(p)
    }

    pub fn on_bridge(&self, p: Vec2) -> bool {
        self.paths.iter().chain(&self.roads).chain(&self.alleys).any(|w| w.is_bridge() && dist_to_way(p, w) <= w.width * 0.5)
    }

    pub fn index_ready(&self) -> bool {
        self.index.0.as_ref().is_some_and(|g| g.matches(self))
    }

    pub fn build_index(&mut self) {
        self.index = ObstacleIndex(Some(std::sync::Arc::new(ObstacleGrid::build(self))));
    }

    pub fn validate(&self) -> Result<(), SimError> {
        let bad = |m: String| Err(SimError::InvalidMap(m));
        if !(self.width.is_finite() && self.height.is_finite() && self.width > 0.0 && self.height > 0.0)
        {
            return bad(format!("bad size {}x{}", self.width, self.height));
        }
        if self.terrain.as_ref().is_some_and(|t| !t.valid()) { return bad("invalid terrain grid".to_owned()); }
        let finite = |p: &Vec2| p.x.is_finite() && p.y.is_finite();
        let ok_pt = |p: &Vec2| finite(p) && self.in_bounds(*p);
        for (i, b) in self.buildings.iter().enumerate() {
            if b.footprint.len() < 3 {
                return bad(format!("building {i}: footprint needs >= 3 points"));
            }
            if !b.footprint.iter().all(ok_pt) {
                return bad(format!("building {i}: footprint point out of bounds or non-finite"));
            }
            if !(b.height.is_finite() && b.height > 0.0 && b.base_m.is_finite()) {
                return bad(format!("building {i}: height must be positive"));
            }
            if b.roof_faces.iter().chain(&b.roof_completion).any(|f| f.vertices.len() < 3 || f.vertices.iter().flatten().any(|v| !v.is_finite())) { return bad(format!("building {i}: invalid roof face")); }
        }
        for (what, ways) in [("road", &self.roads), ("path", &self.paths), ("alley", &self.alleys), ("railway", &self.railways)] {
            for (i, w) in ways.iter().enumerate() {
                if w.points.len() < 2 || !w.points.iter().all(ok_pt) {
                    return bad(format!("{what} {i}: needs >= 2 in-bounds points"));
                }
                if !(w.width.is_finite() && w.width > 0.0) {
                    return bad(format!("{what} {i}: width must be positive"));
                }
                if !(w.verge_m.is_finite() && w.verge_m >= 0.0 && w.walk_m.is_finite() && w.walk_m >= 0.0) {
                    return bad(format!("{what} {i}: verge and sidewalk must be >= 0"));
                }
            }
        }
        for (i, a) in self.areas.iter().enumerate() {
            if a.polygon.len() < 3 || !a.polygon.iter().all(ok_pt) {
                return bad(format!("area {i}: needs >= 3 in-bounds points"));
            }
        }
        for (i, f) in self.fences.iter().enumerate() {
            if f.points.len() < 2 || !f.points.iter().all(ok_pt) {
                return bad(format!("fence {i}: needs >= 2 in-bounds points"));
            }
            if !(f.height.is_finite() && f.height > 0.0) {
                return bad(format!("fence {i}: height must be positive"));
            }
            if f.base.is_some_and(|b| !b.height_m.is_finite() || b.height_m <= 0.0 || b.height_m >= f.height) {
                return bad(format!("fence {i}: base height must be positive and below total height"));
            }
        }
        for (i, p) in self.props.iter().enumerate() {
            if !ok_pt(&p.pos) {
                return bad(format!("prop {i}: position out of bounds"));
            }
        }
        for (i, t) in self.things.iter().enumerate() {
            if !ok_pt(&t.pos) || !finite(&t.facing) || !t.radius_m.is_finite() || t.radius_m <= 0.0 || !t.height_m.is_finite() || t.height_m <= 0.0 {
                return bad(format!("thing {i}: invalid position, radius or height"));
            }
        }
        for (i, f) in self.fixture_details.iter().enumerate() {
            if f.prop as usize >= self.props.len() || f.height_m.is_some_and(|h| !h.is_finite() || h <= 0.0) {
                return bad(format!("fixture {i}: invalid prop or height"));
            }
        }
        for (i, f) in self.fences.iter().enumerate() {
            if !(f.top_width_cm.is_finite() && f.top_width_cm >= 0.0 && f.see_through_cm.is_finite() && f.see_through_cm >= 0.0) {
                return bad(format!("fence {i}: top_width_cm must be >= 0"));
            }
        }
        for (i, o) in self.openings.iter().enumerate() {
            let Some(f) = self.fences.get(o.fence as usize) else {
                return bad(format!("opening {i}: fence {} does not exist", o.fence));
            };
            if !(o.s0.is_finite() && o.s1.is_finite() && 0.0 <= o.s0 && o.s0 < o.s1 && o.s1 <= f.length() + 1e-3) {
                return bad(format!("opening {i}: s0..s1 must lie inside its fence"));
            }
            if !(o.bottom_cm.is_finite() && o.top_cm.is_finite() && 0.0 <= o.bottom_cm && o.bottom_cm < o.top_cm) {
                return bad(format!("opening {i}: needs 0 <= bottom_cm < top_cm"));
            }
            if o.top_cm > f.height * 100.0 + 1e-3 {
                return bad(format!("opening {i}: taller than its fence"));
            }
        }
        for (i, d) in self.drainpipes.iter().enumerate() {
            if !ok_pt(&d.pos) || d.building as usize >= self.buildings.len() {
                return bad(format!("drainpipe {i}: position out of bounds or building missing"));
            }
            if !(d.top_m.is_finite() && d.top_m > 0.0 && d.diameter_cm.is_finite() && d.diameter_cm > 0.0) {
                return bad(format!("drainpipe {i}: top_m and diameter_cm must be positive"));
            }
        }
        for (i, t) in self.trees.iter().enumerate() {
            if self.props.get(t.prop as usize).map(|p| p.kind) != Some(PropKind::Tree) {
                return bad(format!("tree {i}: prop {} is not a tree", t.prop));
            }
            let ok = [t.height_m, t.trunk_radius_m, t.crown_radius_m, t.lowest_branch_m].iter().all(|v| v.is_finite() && *v > 0.0);
            if !ok || t.lowest_branch_m >= t.height_m {
                return bad(format!("tree {i}: sizes must be positive and the lowest branch below the top"));
            }
        }
        for (i, r) in self.roof_links.iter().enumerate() {
            let n = self.buildings.len() as u32;
            let numbers_ok = finite(&r.from) && finite(&r.to) && r.gap_m.is_finite() && r.dz.is_finite() && r.gap_m >= 0.0;
            if !numbers_ok || r.a >= n || r.b >= n {
                return bad(format!("roof link {i}: bad buildings or non-finite numbers"));
            }
        }
        for (i, l) in self.lots.iter().enumerate() {
            if l.outline.len() < 3 || !l.outline.iter().all(ok_pt) || !(l.storeys.is_finite() && l.storeys >= 0.0) {
                return bad(format!("lot {i}: needs >= 3 in-bounds points and storeys >= 0"));
            }
        }
        for (i, y) in self.yard_objects.iter().enumerate() {
            if y.outline.len() < 3 || !y.outline.iter().all(ok_pt) || !(y.height_m.is_finite() && y.height_m >= 0.0) {
                return bad(format!("yard object {i}: needs >= 3 in-bounds points and height >= 0"));
            }
        }
        for (i, b) in self.buildings.iter().enumerate() {
            let r = &b.roof;
            if !(r.rise_m.is_finite() && r.rise_m >= 0.0 && r.ridge_dir.x.is_finite() && r.ridge_dir.y.is_finite()) {
                return bad(format!("building {i}: bad roof"));
            }
        }
        let mut last: Option<u32> = None;
        for (k, it) in self.interiors.iter().enumerate() {
            if it.building as usize >= self.buildings.len() || last.is_some_and(|l| l >= it.building) {
                return bad(format!("interior {k}: building {} missing or out of order", it.building));
            }
            last = Some(it.building);
            if let Err(m) = validate_interior(it) {
                return bad(format!("interior {k} (building {}): {m}", it.building));
            }
        }
        for (k, st) in self.stores.iter().enumerate() {
            if st.building as usize >= self.buildings.len() || (k > 0 && self.stores[k - 1].building > st.building) {
                return bad(format!("store {k}: building {} missing or out of order", st.building));
            }
            if st.hours.days.iter().any(|&(o, c)| c != 0 && (c <= o || c > 2880)) {
                return bad(format!("store {k}: bad hours"));
            }
        }
        if !ok_pt(&self.spawn) || self.is_blocked(self.spawn) {
            return bad("spawn is out of bounds or inside a building/water".to_string());
        }
        Ok(())
    }

    pub fn content_hash(&self) -> u64 {
        let mut h = Hasher::new();
        let pt = |h: &mut Hasher, p: &Vec2| {
            h.write_f32(p.x);
            h.write_f32(p.y);
        };
        h.write_bytes(self.name.as_bytes());
        h.write_u8(0);
        h.write_bytes(self.region.as_bytes());
        h.write_u8(0);
        h.write_bytes(self.country.as_bytes());
        h.write_u8(0);
        h.write_u64(self.lat_lon.0.to_bits());
        h.write_u64(self.lat_lon.1.to_bits());
        h.write_bytes(self.attribution.as_bytes());
        h.write_u8(0);
        h.write_f32(self.width);
        h.write_f32(self.height);
        if let Some(t) = &self.terrain {
            h.write_u64(t.width as u64);
            h.write_u64(t.height as u64);
            h.write_f32(t.spacing_m);
            h.write_f32(t.origin.x);
            h.write_f32(t.origin.y);
            h.write_f32(t.reference_m);
            for z in &t.elevations_m { h.write_f32(z.unwrap_or(f32::NAN)); }
        }
        pt(&mut h, &self.spawn);
        h.write_u64(self.buildings.len() as u64);
        for b in &self.buildings {
            h.write_u8(b.kind as u8);
            h.write_u8(b.wall as u8);
            h.write_u8(b.wall_source as u8);
            h.write_u8(b.kind_source as u8);
            if let Some(c) = b.wall_colour {
                h.write_u8(0xC1);
                h.write_bytes(&c);
            }
            if let Some(e) = b.entrance {
                h.write_u8(0xE0);
                h.write_u64(e as u64);
            }
            h.write_f32(b.height);
            h.write_f32(b.base_m);
            if let Some(z) = b.ground_elevation_m { h.write_u8(0xE1); h.write_f32(z); }
            for faces in [&b.roof_faces, &b.roof_completion] {
                h.write_u64(faces.len() as u64);
                for face in faces {
                    h.write_u64(face.vertices.len() as u64);
                    for v in face.vertices.iter().flatten() { h.write_f32(*v); }
                }
            }
            h.write_u64(b.year.map_or(0, |y| y as u64 + 1));
            h.write_u8(b.roof.shape as u8);
            h.write_f32(b.roof.rise_m);
            h.write_u8(b.roof.clay_tile as u8 | (b.roof.metal as u8) << 1);
            if let Some(c) = b.roof.colour {
                h.write_u8(0xC0);
                h.write_bytes(&c);
            }
            pt(&mut h, &b.roof.ridge_dir);
            h.write_u8(b.roof.source as u8);
            h.write_f32(b.storeys);
            h.write_u64(b.footprint.len() as u64);
            b.footprint.iter().for_each(|p| pt(&mut h, p));
        }
        for ways in [&self.roads, &self.paths, &self.alleys, &self.railways] {
            h.write_u64(ways.len() as u64);
            for w in ways {
                h.write_f32(w.width);
                h.write_f32(w.verge_m);
                h.write_f32(w.walk_m);
                h.write_u8(w.surface.map_or(0, |v| v as u8 + 1));
                h.write_u8(w.oneway.map_or(0, |v| v as u8 + 1));
                h.write_u8(w.lanes.unwrap_or(0));
                h.write_u8(w.center_marking.map_or(0, |v| v as u8 + 1));
                h.write_u8(w.cycle_lane_sides.map_or(0, |v| v as u8 + 1));
                h.write_u8(w.parking_left.map_or(0, |v| v as u8 + 1));
                h.write_u8(w.parking_right.map_or(0, |v| v as u8 + 1));
                if w.walk_sides != WalkSides::Both {
                    h.write_u8(w.walk_sides as u8);
                }
                if w.unlit || w.unpaved || w.lit {
                    h.write_u8(0x40 | (w.unlit as u8) | ((w.unpaved as u8) << 1) | ((w.lit as u8) << 2));
                }
                if let Some(n) = &w.name {
                    h.write_u8(0x80);
                    h.write_bytes(n.as_bytes());
                    h.write_u8(0);
                }
                h.write_u8(w.bridge as u8);
                if let Some(height) = w.deck_elevation_m { h.write_f32(height); }
                h.write_u8(w.foot_access.map_or(0, |a| a as u8 + 1));
                h.write_u64(w.points.len() as u64);
                w.points.iter().for_each(|p| pt(&mut h, p));
            }
        }
        h.write_u64(self.areas.len() as u64);
        for a in &self.areas {
            h.write_u8(a.kind as u8);
            h.write_u64(a.polygon.len() as u64);
            a.polygon.iter().for_each(|p| pt(&mut h, p));
        }
        h.write_u64(self.fences.len() as u64);
        for f in &self.fences {
            h.write_f32(f.height);
            h.write_u8(f.material as u8);
            h.write_u8(f.form.map_or(0, |v| v as u8 + 1));
            if let Some(c) = f.colour { h.write_u8(0xC2); h.write_bytes(&c); }
            h.write_u8(u8::from(f.base.is_some()));
            if let Some(b) = f.base {
                h.write_f32(b.height_m); h.write_u8(b.material as u8);
                h.write_u8(u8::from(b.colour.is_some()));
                if let Some(c) = b.colour { h.write_bytes(&c); }
            }
            h.write_f32(f.top_width_cm);
            h.write_f32(f.see_through_cm);
            h.write_u64(f.points.len() as u64);
            f.points.iter().for_each(|p| pt(&mut h, p));
        }
        h.write_u64(self.props.len() as u64);
        for p in &self.props {
            h.write_u8(p.kind as u8);
            pt(&mut h, &p.pos);
        }
        h.write_u64(self.openings.len() as u64);
        h.write_u64(self.fixture_details.len() as u64);
        for f in &self.fixture_details {
            h.write_u64(f.prop as u64);
            h.write_f32(f.height_m.unwrap_or(0.0));
            h.write_u64(f.speed_limit_kph.unwrap_or(0) as u64);
        }
        h.write_u64(self.things.len() as u64);
        for t in &self.things {
            h.write_u8(t.kind as u8); pt(&mut h, &t.pos); pt(&mut h, &t.facing);
            h.write_f32(t.radius_m); h.write_f32(t.height_m);
            h.write_u8(t.seeds); h.write_u8(t.growing as u8); h.write_u64(t.look as u64);
            for i in [t.property, t.from_prop, t.from_yard] { h.write_u64(i.map_or(0, |i| i as u64 + 1)); }
        }
        for o in &self.openings {
            h.write_u64(o.fence as u64);
            [o.s0, o.s1, o.bottom_cm, o.top_cm].iter().for_each(|v| h.write_f32(*v));
            h.write_u8(o.kind as u8);
            h.write_u8(o.source as u8);
        }
        h.write_u64(self.drainpipes.len() as u64);
        for d in &self.drainpipes {
            pt(&mut h, &d.pos);
            h.write_u64(d.building as u64);
            h.write_f32(d.top_m);
            h.write_f32(d.diameter_cm);
            h.write_u8(d.material as u8);
        }
        h.write_u64(self.trees.len() as u64);
        for t in &self.trees {
            h.write_u64(t.prop as u64);
            [t.height_m, t.trunk_radius_m, t.crown_radius_m, t.lowest_branch_m].iter().for_each(|v| h.write_f32(*v));
            h.write_u8(t.palm as u8);
            h.write_u8(t.leaf_type.map_or(0, |v| v as u8 + 1));
            h.write_u8(t.leaf_cycle.map_or(0, |v| v as u8 + 1));
            h.write_u8(t.genus.map_or(0, |v| v as u8 + 1));
        }
        h.write_u64(self.roof_links.len() as u64);
        for r in &self.roof_links {
            h.write_u64(r.a as u64);
            h.write_u64(r.b as u64);
            pt(&mut h, &r.from);
            pt(&mut h, &r.to);
            h.write_f32(r.gap_m);
            h.write_f32(r.dz);
        }
        h.write_u64(self.lots.len() as u64);
        for l in &self.lots {
            h.write_f32(l.storeys);
            h.write_u64(l.year_built as u64);
            h.write_u8(l.residential as u8);
            h.write_u64(l.outline.len() as u64);
            l.outline.iter().for_each(|p| pt(&mut h, p));
        }
        h.write_u64(self.yard_objects.len() as u64);
        for y in &self.yard_objects {
            h.write_u8(y.kind as u8);
            h.write_u8(y.source as u8);
            h.write_f32(y.height_m);
            if let Some(c) = y.colour { h.write_u8(0xC3); h.write_bytes(&c); }
            h.write_u64(y.outline.len() as u64);
            y.outline.iter().for_each(|p| pt(&mut h, p));
        }
        h.write_u64(self.stores.len() as u64);
        for st in &self.stores {
            h.write_u64(st.building as u64);
            for s in [&st.name, &st.brand, &st.brand_wikidata] {
                h.write_bytes(s.as_bytes());
                h.write_u8(0);
            }
            if let Some(c) = st.brand_colour {
                h.write_bytes(&c);
            }
            h.write_u8(st.category as u8);
            for (o, c) in st.hours.days {
                h.write_u64(((o as u64) << 16) | c as u64);
            }
            h.write_u8(st.hours_known as u8);
            h.write_u8(st.source as u8);
        }
        h.write_u64(self.interiors.len() as u64);
        for it in &self.interiors {
            h.write_u64(it.building as u64);
            h.write_u64(it.levels.len() as u64);
            for l in &it.levels {
                h.write_u8(l.kind as u8);
                h.write_f32(l.floor_z);
                h.write_f32(l.ceiling_z);
            }
            h.write_u64(it.rooms.len() as u64);
            for r in &it.rooms {
                h.write_u8(r.level);
                h.write_u8(r.kind as u8);
                h.write_u64(r.outline.len() as u64);
                r.outline.iter().for_each(|p| pt(&mut h, p));
            }
            h.write_u64(it.walls.len() as u64);
            for w in &it.walls {
                h.write_u8(w.level);
                pt(&mut h, &w.a);
                pt(&mut h, &w.b);
            }
            h.write_u64(it.passages.len() as u64);
            for p in &it.passages {
                h.write_u8(p.kind as u8);
                pt(&mut h, &p.a);
                pt(&mut h, &p.b);
                [p.half_width_m, p.bottom_z, p.rise_m, p.headroom_m, p.gap_w_cm, p.gap_h_cm].iter().for_each(|v| h.write_f32(*v));
            }
            h.write_u64(it.furniture.len() as u64);
            for f in &it.furniture {
                h.write_u8(f.kind as u8);
                h.write_u8(f.level);
                pt(&mut h, &f.centre);
                pt(&mut h, &f.along);
                pt(&mut h, &f.half);
            }
            h.write_u64(it.stashes.len() as u64);
            for s in &it.stashes {
                h.write_u8(s.kind as u8);
                h.write_u8(s.level);
                pt(&mut h, &s.pos);
                h.write_f32(s.z);
            }
            h.write_u64(it.windows.len() as u64);
            for w in &it.windows {
                h.write_u8(w.level);
                pt(&mut h, &w.a);
                pt(&mut h, &w.b);
                h.write_f32(w.sill_z);
                h.write_f32(w.top_z);
            }
        }
        h.write_u64(self.sign_names.len() as u64);
        for (p, n, d) in &self.sign_names {
            pt(&mut h, p);
            pt(&mut h, d);
            h.write_bytes(n.as_bytes());
            h.write_u8(0);
        }
        h.write_u64(self.prop_facing.len() as u64);
        for (p, f) in &self.prop_facing {
            pt(&mut h, p);
            pt(&mut h, f);
        }
        h.write_u64(self.crossings.len() as u64);
        for c in &self.crossings {
            pt(&mut h, &c.at);
            pt(&mut h, &c.along);
            h.write_f32(c.width);
            h.write_u8(c.zebra as u8);
        }
        h.finish()
    }
}

fn validate_interior(it: &Interior) -> Result<(), String> {
    let fin = |v: f32| v.is_finite();
    let fin2 = |p: &Vec2| p.x.is_finite() && p.y.is_finite();
    if it.levels.is_empty() {
        return Err("no levels".into());
    }
    for (i, l) in it.levels.iter().enumerate() {
        if !(fin(l.floor_z) && fin(l.ceiling_z) && l.ceiling_z > l.floor_z) {
            return Err(format!("level {i}: needs floor < ceiling"));
        }
        if i > 0 && it.levels[i - 1].ceiling_z > l.floor_z + 1e-3 {
            return Err(format!("level {i} overlaps the one below"));
        }
    }
    let nl = it.levels.len();
    if it.rooms.iter().any(|r| r.level as usize >= nl || r.outline.len() < 3 || !r.outline.iter().all(fin2)) {
        return Err("bad room".into());
    }
    if it.walls.iter().any(|w| w.level as usize >= nl || !fin2(&w.a) || !fin2(&w.b)) {
        return Err("bad inner wall".into());
    }
    for (i, p) in it.passages.iter().enumerate() {
        let nums = [p.half_width_m, p.bottom_z, p.rise_m, p.headroom_m, p.gap_w_cm, p.gap_h_cm];
        if !(fin2(&p.a) && fin2(&p.b) && nums.iter().all(|v| fin(*v))) || p.length() < 1e-3 || p.half_width_m <= 0.0 || p.headroom_m <= 0.0 || p.gap_w_cm <= 0.0 || p.gap_h_cm <= 0.0 {
            return Err(format!("passage {i}: needs a length, a width, headroom and an aperture"));
        }
    }
    if it.furniture.iter().any(|f| f.level as usize >= nl || !fin2(&f.centre) || !fin2(&f.along) || !(f.half.x > 0.0 && f.half.y > 0.0)) {
        return Err("bad furniture".into());
    }
    if it.stashes.iter().any(|s| s.level as usize >= nl || !fin2(&s.pos) || !fin(s.z)) {
        return Err("bad stash".into());
    }
    if it.windows.iter().any(|w| w.level as usize >= nl || !(w.top_z > w.sill_z)) {
        return Err("bad window".into());
    }
    Ok(())
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
    vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
}

pub fn test_map() -> MapData {
    let house = |x0, y0, x1, y1| Building::new(BuildingKind::House, rect(x0, y0, x1, y1), 7.0);
    let yard = |x0, y0, x1, y1| Area { kind: AreaKind::Yard, polygon: rect(x0, y0, x1, y1) };
    let bin = |x, y| Prop { kind: PropKind::Bin, pos: Vec2::new(x, y) };
    MapData {
        terrain: None,
        fixture_details: Vec::new(),
        things: Vec::new(),
        name: "test-map".to_string(),
        width: 200.0,
        height: 200.0,
        spawn: Vec2::new(100.0, 60.0),
        buildings: vec![
            house(20.0, 70.0, 34.0, 84.0),
            house(44.0, 70.0, 58.0, 84.0),
            house(130.0, 70.0, 144.0, 84.0),
            house(20.0, 116.0, 34.0, 130.0),
            house(44.0, 116.0, 58.0, 130.0),
            house(130.0, 116.0, 144.0, 130.0),
            Building::new(BuildingKind::Shop, rect(160.0, 116.0, 180.0, 132.0), 5.0),
            Building::new(BuildingKind::Shed, rect(24.0, 56.0, 28.0, 60.0), 2.5),
        ],
        roads: vec![
            Way::new(vec![Vec2::new(0.0, 100.0), Vec2::new(200.0, 100.0)], 8.0),
            Way::new(vec![Vec2::new(100.0, 100.0), Vec2::new(100.0, 200.0)], 6.0),
        ],
        paths: vec![Way::new(vec![Vec2::new(100.0, 96.0), Vec2::new(100.0, 40.0), Vec2::new(70.0, 20.0)], 1.5)],
        alleys: Vec::new(),
        railways: Vec::new(),
        region: String::new(),
        country: String::new(),
        lat_lon: (43.67, -79.40),
        attribution: String::new(),
        areas: vec![
            yard(16.0, 40.0, 62.0, 68.0),
            yard(126.0, 40.0, 148.0, 68.0),
            yard(16.0, 132.0, 62.0, 150.0),
            yard(126.0, 132.0, 148.0, 150.0),
            Area { kind: AreaKind::Park, polygon: rect(70.0, 10.0, 125.0, 38.0) },
            Area {
                kind: AreaKind::Water,
                polygon: vec![
                    Vec2::new(90.0, 18.0),
                    Vec2::new(105.0, 16.0),
                    Vec2::new(108.0, 26.0),
                    Vec2::new(95.0, 30.0),
                ],
            },
        ],
        fences: vec![
            Fence::new(vec![Vec2::new(16.0, 40.0), Vec2::new(62.0, 40.0), Vec2::new(62.0, 68.0)], 1.8),
            Fence::new(vec![Vec2::new(126.0, 40.0), Vec2::new(148.0, 40.0), Vec2::new(148.0, 68.0)], 1.2),
        ],
        index: Default::default(),
        openings: Vec::new(),
        drainpipes: Vec::new(),
        trees: Vec::new(),
        roof_links: Vec::new(),
        lots: Vec::new(),
        yard_objects: Vec::new(),
        interiors: Vec::new(),
        stores: Vec::new(),
        sign_names: Vec::new(),
        prop_facing: Vec::new(),
        crossings: Vec::new(),
        props: vec![
            bin(36.0, 72.0),
            bin(60.0, 72.0),
            bin(146.0, 72.0),
            bin(36.0, 118.0),
            Prop { kind: PropKind::Dumpster, pos: Vec2::new(158.0, 134.0) },
            Prop { kind: PropKind::Bench, pos: Vec2::new(80.0, 14.0) },
            Prop { kind: PropKind::Tree, pos: Vec2::new(115.0, 30.0) },
            Prop { kind: PropKind::Streetlamp, pos: Vec2::new(96.0, 104.5) },
            Prop { kind: PropKind::Streetlamp, pos: Vec2::new(40.0, 95.5) },
            Prop { kind: PropKind::Drain, pos: Vec2::new(104.0, 96.0) },
        ],
    }
}
