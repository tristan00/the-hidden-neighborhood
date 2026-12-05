
use crate::authority::{rank, Attr, Claim, SidewalkClaim, SourceKind};
pub use area::geom::{bbox, dist_seg, dist_to_boundary, point_in_polygon, signed_area};
pub use area::{BuildingKind, Category as StoreCategory, Vec2, Wall as WallKind};

#[derive(Clone, Debug, PartialEq)]
pub struct Building {
    pub kind: BuildingKind,
    pub untyped: bool,
    pub footprint: Vec<Vec2>,
    pub holes: Vec<Vec<Vec2>>,
    pub purpose: Claim<String>,
    pub height: f32,
    pub eave: Claim<f32>,
    pub ridge: Claim<f32>,
    pub ground_elevation_m: Option<f32>,
    pub year_built: Claim<u16>,
    pub wall: Claim<WallKind>,
    pub wall_colour: Option<[u8; 3]>,
    pub roof_faces: Vec<area::RoofFace>,
    pub parts: Vec<area::BuildingPart>,
    pub roof: Roof,
    pub storeys: u8,
    pub observed_storeys: Claim<f32>,
    pub units: Claim<u16>,
    pub basement: Claim<bool>,
    pub style: Claim<area::HouseStyle>,
    pub source: SourceKind,
}

impl Building {
    pub fn new(kind: BuildingKind, footprint: Vec<Vec2>, height: f32) -> Building {
        Building { kind, untyped: false, footprint, holes: Vec::new(), purpose: Claim::default(), height, eave: Claim::default(), ridge: Claim::default(), ground_elevation_m: None, year_built: Claim::default(), wall: Claim::default(), wall_colour: None, roof_faces: Vec::new(), parts: Vec::new(), roof: Roof::default(), storeys: 0, observed_storeys: Claim::default(), units: Claim::default(), basement: Claim::default(), style: Claim::default(), source: SourceKind::Osm }
    }

    pub fn retype(&mut self, kind: BuildingKind) {
        if self.untyped && kind != self.kind && !self.ridge.is_known() && !self.observed_storeys.is_known() {
            self.height = kind.default_height();
        }
        self.kind = kind;
        self.untyped = false;
    }

    pub fn set_eave(&mut self, source: SourceKind, h: f32) -> bool {
        if self.eave.update(Attr::BuildingHeight, source, h) {
            self.height = h;
            true
        } else {
            false
        }
    }

    pub fn set_ridge(&mut self, source: SourceKind, h: f32) -> bool {
        self.ridge.update(Attr::BuildingHeight, source, h)
    }

    pub fn can_set_roof_shape(&self, source: SourceKind) -> bool {
        self.roof.shape == RoofShape::Auto || rank(source, Attr::RoofShape) >= rank(self.roof.source, Attr::RoofShape)
    }

    pub fn set_roof_shape(&mut self, source: SourceKind, shape: RoofShape) -> bool {
        if self.can_set_roof_shape(source) {
            self.roof.shape = shape;
            self.roof.source = source;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoofShape {
    Auto,
    Flat,
    Gabled,
    Hipped,
    HalfHip,
    Mansard,
    Gambrel,
    Pyramid,
    Skillion,
    Complex,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roof {
    pub shape: RoofShape,
    pub rise_m: f32,
    pub ridge_dir: Vec2,
    pub source: SourceKind,
    pub material: Claim<area::RoofMaterial>,
    pub colour: Option<[u8; 3]>,
    pub levels: Option<f32>,
}

impl Default for Roof {
    fn default() -> Roof {
        Roof { shape: RoofShape::Auto, rise_m: 0.0, ridge_dir: Vec2::new(0.0, 0.0), source: SourceKind::Default, material: Claim::default(), colour: None, levels: None }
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
    pub foot_access: Option<area::FootAccess>,
    pub name: Option<String>,
    pub surface: Option<area::StreetSurface>,
    pub oneway: Option<bool>,
    pub lanes: Option<u8>,
    pub center_marking: Option<bool>,
    pub cycle_lane_sides: Option<area::Sides>,
    pub parking_left: Option<area::ParkingKind>,
    pub parking_right: Option<area::ParkingKind>,
    pub class: Option<area::StreetClass>,
    pub speed_limit_kph: Option<u16>,
    pub smoothness: Option<area::Smoothness>,
    pub sidewalk_surface: Option<area::StreetSurface>,
    pub handrail: Option<bool>,
    pub steps: bool,
    pub width_claim: Claim<f32>,
    pub walk_claim: Claim<SidewalkClaim>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WalkSides {
    #[default]
    Both,
    Left,
    Right,
}

pub const DEFAULT_WALK_M: f32 = 1.5;

impl Way {
    pub fn new(points: Vec<Vec2>, width: f32) -> Way {
        Way { points, width, verge_m: 0.0, walk_m: DEFAULT_WALK_M, walk_sides: WalkSides::Both, service: false, unlit: false, lit: false, unpaved: false, bridge: false, deck_elevation_m: None, foot_access: None, name: None, surface: None, oneway: None, lanes: None, center_marking: None, cycle_lane_sides: None, parking_left: None, parking_right: None, class: None, speed_limit_kph: None, smoothness: None, sidewalk_surface: None, handrail: None, steps: false, width_claim: Claim::default(), walk_claim: Claim::default() }
    }

    pub fn set_width(&mut self, source: SourceKind, width: f32) -> bool {
        if self.width_claim.set(Attr::RoadWidth, source, width) {
            self.width = width;
            true
        } else {
            false
        }
    }

    pub fn set_sidewalk(&mut self, source: SourceKind, claim: SidewalkClaim) -> bool {
        if !self.walk_claim.apply_sidewalk(source, claim) {
            return false;
        }
        match self.walk_claim.value {
            Some(SidewalkClaim::Present { walk_m, verge_m, sides }) => {
                self.walk_m = walk_m.unwrap_or(DEFAULT_WALK_M);
                self.verge_m = verge_m.unwrap_or(0.0);
                self.walk_sides = sides;
            }
            Some(SidewalkClaim::Absent | SidewalkClaim::SeparatePaths) => {
                self.walk_m = 0.0;
                self.verge_m = 0.0;
            }
            None => {}
        }
        true
    }

    pub fn export_sidewalk(&self) -> (Option<f32>, Option<f32>, WalkSides, bool) {
        match self.walk_claim.value {
            Some(SidewalkClaim::Present { walk_m, verge_m, sides }) => {
                (Some(verge_m.unwrap_or(0.0)), Some(walk_m.unwrap_or(DEFAULT_WALK_M)), sides, self.walk_claim.is_modelled())
            }
            Some(SidewalkClaim::Absent) => (Some(0.0), Some(0.0), self.walk_sides, self.walk_claim.is_modelled()),
            Some(SidewalkClaim::SeparatePaths) | None => (None, None, self.walk_sides, false),
        }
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
pub struct Watercourse {
    pub lines: Vec<Vec<Vec2>>,
    pub width: f32,
    pub quads: Vec<Vec<Vec2>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub kind: AreaKind,
    pub polygon: Vec<Vec2>,
    pub ground: Option<Box<area::Ground>>,
}

impl Area {
    pub fn new(kind: AreaKind, polygon: Vec<Vec2>) -> Area {
        Area { kind, polygon, ground: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fence {
    pub points: Vec<Vec2>,
    pub height: f32,
    pub material: FenceMaterial,
    pub source: SourceKind,
    pub form: Option<area::BarrierForm>,
    pub colour: Option<[u8; 3]>,
    pub base: Option<area::BarrierBase>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FenceMaterial {
    Wood,
    Metal,
    ChainLink,
    Brick,
    Stone,
    Hedge,
    Wall,
    Retaining,
    GuardRail,
    TrafficBarrier,
    Unknown,
}

impl Fence {
    pub fn of(points: Vec<Vec2>, height: f32, material: FenceMaterial) -> Fence {
        Fence { points, height, material, source: SourceKind::Osm, form: None, colour: None, base: None }
    }
    pub fn length(&self) -> f32 {
        area::geom::line_length(&self.points)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Tree,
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
    pub storeys: f32,
    pub year_built: u16,
    pub residential: bool,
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
    pub source: SourceKind,
    pub colour: Option<[u8; 3]>,
    pub surface: Option<area::StreetSurface>,
}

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
    pub pos: Vec2,
    pub name: String,
    pub brand: String,
    pub brand_wikidata: String,
    pub category: StoreCategory,
    pub hours: Hours,
    pub hours_known: bool,
    pub source: SourceKind,
    pub cuisine: Option<String>,
    pub entrance: Option<Vec2>,
    pub drive_through: bool,
    pub outdoor_seating: bool,
    pub takeaway: bool,
}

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
    pub bare: Vec<area::Ground>,
    pub covered: Vec<area::Ground>,
    pub watercourses: Vec<Watercourse>,
    pub fences: Vec<Fence>,
    pub props: Vec<Prop>,
    pub observed_trees: Vec<area::Tree>,
    pub lidar_fixtures: Vec<area::Fixture>,
    pub lots: Vec<Lot>,
    pub yard_objects: Vec<YardObject>,
    pub stores: Vec<Store>,
    pub photo: PhotoFit,
}

#[derive(Clone, Debug, Default)]
pub struct PhotoFit {
    pub date: String,
    pub shift_m: (f64, f64),
}

impl Scene {
    pub fn in_bounds(&self, p: Vec2) -> bool {
        p.x > 0.0 && p.y > 0.0 && p.x < self.width && p.y < self.height
    }
    pub fn is_blocked(&self, p: Vec2) -> bool {
        self.buildings.iter().any(|b| point_in_polygon(p, &b.footprint)) || self.areas.iter().any(|a| a.kind == AreaKind::Water && point_in_polygon(p, &a.polygon))
    }
    pub fn on_road(&self, p: Vec2) -> bool {
        self.roads.iter().chain(&self.alleys).any(|w| dist_to_way(p, w) < w.width * 0.5)
    }
    pub fn lot_of(&self, p: Vec2) -> Option<usize> {
        self.lot_of_where(p, |_| true)
    }
    pub fn lot_of_where(&self, p: Vec2, allow: impl Fn(usize) -> bool) -> Option<usize> {
        self.lots.iter().enumerate()
            .filter(|&(i, l)| allow(i) && point_in_polygon(p, &l.outline))
            .min_by(|(_, a), (_, b)| signed_area(&a.outline).abs().total_cmp(&signed_area(&b.outline).abs()))
            .map(|(i, _)| i)
    }
    pub fn retain_buildings(&mut self, keep: &[bool]) {
        let mut remap = vec![None; self.buildings.len()];
        let mut next = 0u32;
        for (i, &k) in keep.iter().enumerate() {
            if k {
                remap[i] = Some(next);
                next += 1;
            }
        }
        let mut it = keep.iter();
        self.buildings.retain(|_| *it.next().unwrap_or(&true));
        self.stores.retain_mut(|s| {
            let Some(n) = remap.get(s.building as usize).and_then(|v| *v) else { return false };
            s.building = n;
            true
        });
    }
}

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
