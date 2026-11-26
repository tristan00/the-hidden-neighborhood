//! The describer's working picture of the place: flat lists of what each source shows, each item tagged with where it
//! came from so later sources can confirm, correct or replace it. [`crate::export`] turns it into the stored
//! [`area::Area`], grouped into properties and without the tags.

pub use area::geom::{bbox, dist_seg, dist_to_boundary, point_in_polygon, signed_area};
pub use area::{Category as StoreCategory, Vec2};

/// Where an item came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Osm,
    /// A parcel register's lot lines and assessor records.
    Parcels,
    /// Detected in an aerial photograph.
    Aerial,
    /// Measured in a point cloud or surface model.
    Lidar,
    /// A places database (AllThePlaces, Overture places).
    Places,
    /// Estimated by the describer from other facts (a lot line from the street layout, a row split into homes).
    Estimated,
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
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Building {
    pub kind: BuildingKind,
    pub footprint: Vec<Vec2>,
    /// Eave (wall top) height, metres: measured where `height_measured`, else a working estimate from the storeys.
    pub height: f32,
    pub height_measured: bool,
    pub wall: Option<WallKind>,
    pub roof: Roof,
    /// Storeys above ground; 0 = not known.
    pub storeys: u8,
    pub source: Source,
}

impl Building {
    pub fn new(kind: BuildingKind, footprint: Vec<Vec2>, height: f32) -> Building {
        Building { kind, footprint, height, height_measured: false, wall: None, roof: Roof::default(), storeys: 0, source: Source::Osm }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoofShape {
    /// Not known.
    Auto,
    Flat,
    Gabled,
    Hipped,
    Skillion,
    /// Several ridges and faces.
    Complex,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roof {
    pub shape: RoofShape,
    /// Ridge above the eave, metres; 0 = not known.
    pub rise_m: f32,
    /// Unit vector along the ridge; zero = not known.
    pub ridge_dir: Vec2,
    pub source: Source,
    pub clay_tile: bool,
    pub metal: bool,
    /// A photo or register showed the roof's material (so neither tile nor metal means something else).
    pub seen: bool,
}

impl Default for Roof {
    fn default() -> Roof {
        Roof { shape: RoofShape::Auto, rise_m: 0.0, ridge_dir: Vec2::new(0.0, 0.0), source: Source::Estimated, clay_tile: false, metal: false, seen: false }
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

/// A road, path or railway centreline.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub points: Vec<Vec2>,
    pub width: f32,
    pub verge_m: f32,
    /// Sidewalk width; `DEFAULT_WALK_M` until measured.
    pub walk_m: f32,
    pub walk_measured: bool,
    pub walk_sides: WalkSides,
    pub service: bool,
    pub unlit: bool,
    pub lit: bool,
    pub unpaved: bool,
    pub deck_m: f32,
    /// The street's name (OSM `name`), when it has one.
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WalkSides {
    #[default]
    Both,
    Left,
    Right,
}

/// The sidewalk a street is assumed to have until a photo measures it.
pub const DEFAULT_WALK_M: f32 = 1.5;

impl Way {
    pub fn new(points: Vec<Vec2>, width: f32) -> Way {
        Way { points, width, verge_m: 0.0, walk_m: DEFAULT_WALK_M, walk_measured: false, walk_sides: WalkSides::Both, service: false, unlit: false, lit: false, unpaved: false, deck_m: 0.0, name: None }
    }
}

pub fn dist_to_way(p: Vec2, way: &Way) -> f32 {
    area::geom::dist_to_line(p, &way.points)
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
    /// Metres; 0 = not known.
    pub height: f32,
    pub material: FenceMaterial,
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
    /// A wall of a material no source names.
    Wall,
    /// A fence of a material no source names (or a line a point cloud shows standing).
    Unknown,
}

impl Fence {
    pub fn of(points: Vec<Vec2>, height: f32, material: FenceMaterial) -> Fence {
        Fence { points, height, material, source: Source::Osm }
    }
    pub fn length(&self) -> f32 {
        area::geom::line_length(&self.points)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Tree,
    /// A point on a hedge line.
    Hedge,
    Streetlamp,
    Hydrant,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    pub kind: PropKind,
    pub pos: Vec2,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lot {
    pub outline: Vec<Vec2>,
    /// Storeys of the main building from the assessor; 0 = not known.
    pub storeys: f32,
    /// 0 = not known.
    pub year_built: u16,
    pub residential: bool,
    /// From a parcel register (else estimated from the street layout).
    pub surveyed: bool,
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
}

impl YardKind {
    /// Top above the ground when nothing measured it, metres.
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
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct YardObject {
    pub kind: YardKind,
    pub outline: Vec<Vec2>,
    pub height_m: f32,
    pub source: Source,
}

/// Opening hours, Monday first: (open, close) in minutes from midnight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hours {
    pub days: [(u16, u16); 7],
}

impl Hours {
    pub fn every_day(open: u16, close: u16) -> Hours {
        Hours { days: [(open, close); 7] }
    }
    pub const ALWAYS: Hours = Hours { days: [(0, 1440); 7] };
}

#[derive(Clone, Debug, PartialEq)]
pub struct Store {
    pub building: u32,
    pub name: String,
    pub brand: String,
    pub brand_wikidata: String,
    pub category: StoreCategory,
    pub hours: Hours,
    pub hours_known: bool,
    pub source: Source,
}

/// Everything found so far, on the square's metre grid.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub width: f32,
    pub height: f32,
    pub region: String,
    pub attribution: String,
    pub buildings: Vec<Building>,
    pub roads: Vec<Way>,
    pub paths: Vec<Way>,
    pub alleys: Vec<Way>,
    pub railways: Vec<Way>,
    pub areas: Vec<Area>,
    pub fences: Vec<Fence>,
    pub props: Vec<Prop>,
    pub lots: Vec<Lot>,
    pub yard_objects: Vec<YardObject>,
    pub stores: Vec<Store>,
    /// How the aerial photo sat on the map.
    pub photo: PhotoFit,
}

/// The aerial photo's date and the shifts that registered it (and the 15 cm photo) onto the map, metres east, north.
#[derive(Clone, Debug, Default)]
pub struct PhotoFit {
    pub date: String,
    pub shift_m: (f64, f64),
    pub fine_shift_m: Option<(f64, f64)>,
}

impl Scene {
    pub fn in_bounds(&self, p: Vec2) -> bool {
        p.x > 0.0 && p.y > 0.0 && p.x < self.width && p.y < self.height
    }
    /// Inside a building or water.
    pub fn is_blocked(&self, p: Vec2) -> bool {
        self.buildings.iter().any(|b| point_in_polygon(p, &b.footprint)) || self.areas.iter().any(|a| a.kind == AreaKind::Water && point_in_polygon(p, &a.polygon))
    }
}

/// A building's door: on the wall nearest a road (the longest wall when there are none); sheds and walls under
/// 2.4 m have none. `out` points away from the building.
pub struct Door {
    pub at: Vec2,
    pub along: Vec2,
    pub out: Vec2,
    pub wall_len: f32,
}

pub fn door_of(b: &Building, roads: &[Way]) -> Option<Door> {
    let poly = &b.footprint;
    let n = poly.len();
    if n < 3 || b.kind == BuildingKind::Shed {
        return None;
    }
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let len = |i: usize| (poly[(i + 1) % n].x - poly[i].x).hypot(poly[(i + 1) % n].y - poly[i].y);
    let score = |i: usize| {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let m = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        if roads.is_empty() {
            len(i)
        } else if len(i) < 2.5 {
            -1e6
        } else {
            -roads.iter().map(|w| dist_to_way(m, w)).fold(f32::MAX, f32::min)
        }
    };
    let edge = (0..n).max_by(|&i, &j| score(i).total_cmp(&score(j))).unwrap_or(0);
    let (a, b) = (poly[edge], poly[(edge + 1) % n]);
    let l = len(edge);
    if l < 2.4 {
        return None;
    }
    let (ux, uy) = ((b.x - a.x) / l, (b.y - a.y) / l);
    Some(Door { at: Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5), along: Vec2::new(ux, uy), out: Vec2::new(uy * s, -ux * s), wall_len: l })
}
