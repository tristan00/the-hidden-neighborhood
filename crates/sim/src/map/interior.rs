
use super::surface::auto_roof_form;
use super::{dist_seg, dist_to_boundary, longest_edge_dir, pitched_outline, point_in_polygon, roof_height, signed_area, Building, BuildingKind, RoofShape, Vec2, SHED_VOID_M};

pub const OUTER_WALL_M: f32 = 0.25;
pub const INNER_WALL_HALF_M: f32 = 0.06;
pub const SLAB_M: f32 = 0.25;
pub const ROOF_THICK_M: f32 = 0.15;
pub const STOREY_CLEAR_M: f32 = 2.5;
const SLAB_GROUND_M: f32 = 0.14;
const MIN_STOREY_CLEAR_M: f32 = 2.1;
const STAIR_MIN_INNER_M: f32 = 2.2;
const PART_MIN_AREA_M2: f32 = 12.0;
const EPS: f32 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LevelBand {
    pub floor_z: f32,
    pub ceiling_z: f32,
    pub in_roof: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LevelPlan {
    pub eave_m: f32,
    pub ridge_m: Option<f32>,
    pub ground_z: f32,
    pub storeys: Vec<LevelBand>,
    pub attic: Option<LevelBand>,
}

impl LevelPlan {
    pub fn storey_count(&self) -> u8 {
        self.storeys.len().clamp(1, 60) as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelKind {
    Basement,
    Crawlspace,
    Storey,
    Attic,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub kind: LevelKind,
    pub floor_z: f32,
    pub ceiling_z: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomKind {
    Hall,
    Living,
    Kitchen,
    Dining,
    Bedroom,
    Bathroom,
    Utility,
    Storage,
    Office,
    GarageBay,
    Public,
    Back,
    Basement,
    Crawlspace,
    Attic,
}

impl RoomKind {
    pub fn name(self) -> &'static str {
        match self {
            RoomKind::Hall => "hall",
            RoomKind::Living => "living room",
            RoomKind::Kitchen => "kitchen",
            RoomKind::Dining => "dining room",
            RoomKind::Bedroom => "bedroom",
            RoomKind::Bathroom => "bathroom",
            RoomKind::Utility => "utility room",
            RoomKind::Storage => "storage room",
            RoomKind::Office => "office",
            RoomKind::GarageBay => "garage",
            RoomKind::Public => "front room",
            RoomKind::Back => "back room",
            RoomKind::Basement => "basement",
            RoomKind::Crawlspace => "crawlspace",
            RoomKind::Attic => "attic",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub level: u8,
    pub kind: RoomKind,
    pub outline: Vec<Vec2>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InnerWall {
    pub level: u8,
    pub a: Vec2,
    pub b: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassageKind {
    DoorGap,
    OpenDoor,
    CatFlap,
    OpenWindow,
    BrokenWindow,
    Vent,
    AirBrick,
    CrawlVent,
    PipeHole,
    BasementWindow,
    GarageDoorGap,
    SoffitGap,
    GableVent,
    RoofVent,
    Doorway,
    InnerDoorGap,
    Stair,
    Hatch,
    WallCavity,
    CavityHole,
    Duct,
    Register,
    JoistGap,
    PipeChase,
}

impl PassageKind {
    pub fn is_entry(self) -> bool {
        matches!(
            self,
            PassageKind::DoorGap
                | PassageKind::OpenDoor
                | PassageKind::CatFlap
                | PassageKind::OpenWindow
                | PassageKind::BrokenWindow
                | PassageKind::Vent
                | PassageKind::AirBrick
                | PassageKind::CrawlVent
                | PassageKind::PipeHole
                | PassageKind::BasementWindow
                | PassageKind::GarageDoorGap
                | PassageKind::SoffitGap
                | PassageKind::GableVent
                | PassageKind::RoofVent
        )
    }
    pub fn is_hidden(self) -> bool {
        matches!(self, PassageKind::WallCavity | PassageKind::CavityHole | PassageKind::Duct | PassageKind::Register | PassageKind::JoistGap | PassageKind::PipeChase)
    }
    pub fn is_shaft(self) -> bool {
        matches!(self, PassageKind::WallCavity | PassageKind::PipeChase | PassageKind::Hatch | PassageKind::RoofVent)
    }
    pub fn name(self) -> &'static str {
        match self {
            PassageKind::DoorGap => "gap under the door",
            PassageKind::OpenDoor => "open door",
            PassageKind::CatFlap => "cat flap",
            PassageKind::OpenWindow => "open window",
            PassageKind::BrokenWindow => "broken window",
            PassageKind::Vent => "vent",
            PassageKind::AirBrick => "air brick",
            PassageKind::CrawlVent => "crawlspace vent",
            PassageKind::PipeHole => "hole round a pipe",
            PassageKind::BasementWindow => "basement window",
            PassageKind::GarageDoorGap => "gap under the garage door",
            PassageKind::SoffitGap => "gap in the soffit",
            PassageKind::GableVent => "gable vent",
            PassageKind::RoofVent => "open roof vent",
            PassageKind::Doorway => "doorway",
            PassageKind::InnerDoorGap => "gap under a door",
            PassageKind::Stair => "stairs",
            PassageKind::Hatch => "loft hatch",
            PassageKind::WallCavity => "wall cavity",
            PassageKind::CavityHole => "hole into the wall",
            PassageKind::Duct => "duct",
            PassageKind::Register => "vent grille",
            PassageKind::JoistGap => "gap under the floor",
            PassageKind::PipeChase => "pipe chase",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passage {
    pub kind: PassageKind,
    pub a: Vec2,
    pub b: Vec2,
    pub half_width_m: f32,
    pub bottom_z: f32,
    pub rise_m: f32,
    pub headroom_m: f32,
    pub gap_w_cm: f32,
    pub gap_h_cm: f32,
}

impl Passage {
    fn frame(&self) -> (Vec2, f32) {
        let d = self.b - self.a;
        let len = d.len().max(1e-6);
        (d / len, len)
    }
    pub fn along(&self, p: Vec2) -> Option<f32> {
        let (u, len) = self.frame();
        let d = p - self.a;
        let (s, lat) = (d.dot(u), u.cross(d));
        (s >= -EPS && s <= len + EPS && lat.abs() <= self.half_width_m + EPS).then(|| (s / len).clamp(0.0, 1.0))
    }
    pub fn floor_at(&self, t: f32) -> f32 { self.bottom_z + self.rise_m * t }
    pub fn top_z(&self) -> f32 { self.bottom_z + self.rise_m.max(0.0) + self.headroom_m }
    pub fn contains(&self, p: Vec2, z: f32) -> bool {
        self.along(p).is_some_and(|t| { let f = self.floor_at(t); z >= f - 0.02 && z <= f + self.headroom_m + EPS })
    }
    pub fn centre(&self) -> Vec2 { (self.a + self.b) * 0.5 }
    pub fn length(&self) -> f32 { self.frame().1 }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FurnitureKind {
    Sofa,
    Armchair,
    Bed,
    Table,
    Chair,
    Desk,
    Counter,
    Fridge,
    Stove,
    Pantry,
    Bookcase,
    Wardrobe,
    Dresser,
    TvUnit,
    Toilet,
    Bath,
    Washer,
    Furnace,
    WaterHeater,
    Shelving,
    Workbench,
    Boxes,
    Car,
    ShopShelf,
    ServiceCounter,
    KitchenBin,
    Sink,
    Basin,
    Shower,
    Nightstand,
    CoffeeTable,
}

impl FurnitureKind {
    pub fn top_m(self) -> f32 {
        match self {
            FurnitureKind::Sofa | FurnitureKind::Armchair => 0.85,
            FurnitureKind::Bed => 0.6,
            FurnitureKind::Table | FurnitureKind::Desk => 0.75,
            FurnitureKind::Chair => 0.45,
            FurnitureKind::Counter | FurnitureKind::ServiceCounter | FurnitureKind::Sink | FurnitureKind::Basin => 0.9,
            FurnitureKind::Fridge => 1.8,
            FurnitureKind::Stove => 0.9,
            FurnitureKind::Pantry | FurnitureKind::Wardrobe | FurnitureKind::Shower => 2.0,
            FurnitureKind::Bookcase => 1.9,
            FurnitureKind::Dresser => 0.8,
            FurnitureKind::TvUnit | FurnitureKind::Nightstand => 0.5,
            FurnitureKind::Toilet | FurnitureKind::CoffeeTable => 0.4,
            FurnitureKind::Bath => 0.55,
            FurnitureKind::Washer => 0.85,
            FurnitureKind::Furnace => 1.5,
            FurnitureKind::WaterHeater => 1.5,
            FurnitureKind::Shelving => 1.8,
            FurnitureKind::Workbench => 0.9,
            FurnitureKind::Boxes => 0.9,
            FurnitureKind::Car => 1.45,
            FurnitureKind::ShopShelf => 1.6,
            FurnitureKind::KitchenBin => 0.65,
        }
    }
    pub fn open_under(self) -> bool {
        matches!(self, FurnitureKind::Table | FurnitureKind::Chair | FurnitureKind::Desk | FurnitureKind::Workbench | FurnitureKind::CoffeeTable)
    }
    pub fn name(self) -> &'static str {
        match self {
            FurnitureKind::Sofa => "sofa",
            FurnitureKind::Armchair => "armchair",
            FurnitureKind::Bed => "bed",
            FurnitureKind::Table => "table",
            FurnitureKind::Chair => "chair",
            FurnitureKind::Desk => "desk",
            FurnitureKind::Counter => "worktop",
            FurnitureKind::Fridge => "fridge",
            FurnitureKind::Stove => "stove",
            FurnitureKind::Pantry => "pantry cupboard",
            FurnitureKind::Bookcase => "bookcase",
            FurnitureKind::Wardrobe => "wardrobe",
            FurnitureKind::Dresser => "chest of drawers",
            FurnitureKind::TvUnit => "TV stand",
            FurnitureKind::Toilet => "toilet",
            FurnitureKind::Bath => "bath",
            FurnitureKind::Washer => "washing machine",
            FurnitureKind::Furnace => "furnace",
            FurnitureKind::WaterHeater => "water heater",
            FurnitureKind::Shelving => "shelving",
            FurnitureKind::Workbench => "workbench",
            FurnitureKind::Boxes => "boxes",
            FurnitureKind::Car => "car",
            FurnitureKind::ShopShelf => "shop shelves",
            FurnitureKind::ServiceCounter => "counter",
            FurnitureKind::KitchenBin => "kitchen bin",
            FurnitureKind::Sink => "kitchen sink",
            FurnitureKind::Basin => "wash basin",
            FurnitureKind::Shower => "shower",
            FurnitureKind::Nightstand => "bedside table",
            FurnitureKind::CoffeeTable => "coffee table",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Furniture {
    pub kind: FurnitureKind,
    pub level: u8,
    pub centre: Vec2,
    pub along: Vec2,
    pub half: Vec2,
}

impl Furniture {
    pub fn covers(&self, p: Vec2) -> bool {
        let d = p - self.centre;
        d.dot(self.along).abs() <= self.half.x + EPS && self.along.cross(d).abs() <= self.half.y + EPS
    }
    pub fn corners(&self) -> [Vec2; 4] {
        let (u, v) = (self.along * self.half.x, self.along.perp() * self.half.y);
        [self.centre - u - v, self.centre + u - v, self.centre + u + v, self.centre - u + v]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StashKind {
    Pantry,
    Fridge,
    Worktop,
    KitchenBin,
    PetFood,
    StoredFeed,
    ShopStock,
    Restaurant,
}

impl StashKind {
    pub fn name(self) -> &'static str {
        match self {
            StashKind::Pantry => "pantry",
            StashKind::Fridge => "fridge",
            StashKind::Worktop => "food on the worktop",
            StashKind::KitchenBin => "kitchen bin",
            StashKind::PetFood => "pet food",
            StashKind::StoredFeed => "sack of feed",
            StashKind::ShopStock => "shop stock",
            StashKind::Restaurant => "restaurant kitchen",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stash {
    pub kind: StashKind,
    pub level: u8,
    pub pos: Vec2,
    pub z: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub level: u8,
    pub a: Vec2,
    pub b: Vec2,
    pub sill_z: f32,
    pub top_z: f32,
}

impl Window {
    pub fn width(&self) -> f32 {
        self.a.dist(self.b)
    }

    pub fn is_storefront(&self, floor_z: f32) -> bool {
        self.sill_z - floor_z <= 0.45 && self.width() >= 2.0 && self.top_z - self.sill_z >= 1.6
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Interior {
    pub building: u32,
    pub levels: Vec<Level>,
    pub rooms: Vec<Room>,
    pub walls: Vec<InnerWall>,
    pub passages: Vec<Passage>,
    pub furniture: Vec<Furniture>,
    pub stashes: Vec<Stash>,
    pub windows: Vec<Window>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Room { level: usize, floor: f32 },
    Passage { i: usize, floor: f32 },
    Solid,
}

impl Building {
    pub fn level_plan(&self) -> LevelPlan {
        let g = if self.kind == BuildingKind::Shed && self.height >= 1.8 && self.basement != Some(true) {
            SHED_VOID_M
        } else if self.basement == Some(true) {
            0.55
        } else {
            SLAB_GROUND_M
        };
        self.level_plan_with_ground(g)
    }

    pub fn level_plan_with_ground(&self, raw_ground: f32) -> LevelPlan {
        let mut part_eave = 0.0f32;
        let mut part_storeys = 0usize;
        for p in &self.parts {
            if signed_area(&p.outline).abs() < PART_MIN_AREA_M2 {
                continue;
            }
            part_eave = part_eave.max(p.top_m);
            let ps = if p.storeys > 0.0 {
                p.storeys.floor().clamp(1.0, 60.0) as usize
            } else {
                ((p.top_m - 0.4) / 2.9).round().clamp(1.0, 60.0) as usize
            };
            part_storeys = part_storeys.max(ps);
        }
        let eave = self.height.max(part_eave);
        let fp_area = if self.footprint.len() >= 3 {
            (signed_area(&self.footprint).abs() - self.holes.iter().map(|h| signed_area(h).abs()).sum::<f32>()).max(0.0)
        } else {
            0.0
        };
        let narrow_or_wedge = if self.footprint.len() >= 3 {
            let u = longest_edge_dir(&self.footprint);
            let v = u.perp();
            let (mut s0, mut s1, mut t0, mut t1) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
            for &q in &self.footprint {
                let (s, t) = (q.dot(u), q.dot(v));
                (s0, s1, t0, t1) = (s0.min(s), s1.max(s), t0.min(t), t1.max(t));
            }
            let (iw, id) = ((s1 - s0 - 2.0 * OUTER_WALL_M).max(0.0), (t1 - t0 - 2.0 * OUTER_WALL_M).max(0.0));
            iw.min(id) < STAIR_MIN_INNER_M || (self.footprint.len() < 6 && fp_area < 0.75 * iw * id)
        } else {
            false
        };
        let single_only = matches!(self.kind, BuildingKind::Garage | BuildingKind::Shed | BuildingKind::Greenhouse) || narrow_or_wedge;
        let base_want = if self.storeys > 0.0 {
            self.storeys.floor().clamp(1.0, 60.0) as usize
        } else {
            ((self.height - 0.4) / 2.9).round().clamp(1.0, 60.0) as usize
        };
        let want = if single_only { 1 } else { base_want.max(part_storeys).clamp(1, 60) };
        let auto_form = auto_roof_form(self, want, fp_area);
        let mut ridge_m = if !self.roof_faces.is_empty() {
            let top = self.roof_faces.iter().flat_map(|f| &f.vertices).map(|v| v[2]).filter(|z| z.is_finite()).fold(f32::NEG_INFINITY, f32::max);
            (top > self.height + 0.05).then_some(top)
        } else {
            pitched_outline(&self.footprint, &self.roof, self.base_m, self.height, auto_form).map(|r| r.ridge - self.base_m)
        };
        if self.roof.shape != RoofShape::Flat && self.roof.rise_m > 0.0 {
            ridge_m = Some(ridge_m.unwrap_or(self.height).max(self.height + self.roof.rise_m));
        }
        let rise_m = ridge_m.map_or(0.0, |r| (r - eave).max(0.0));
        let commercial = matches!(self.kind, BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::School | BuildingKind::Other);
        let base_clear = if commercial { 3.6 } else { STOREY_CLEAR_M };
        let max_eave_fit = ((eave - ROOF_THICK_M - SLAB_GROUND_M + SLAB_M) / (MIN_STOREY_CLEAR_M + SLAB_M)).floor().max(1.0) as usize;
        let eave_cap = ((eave - ROOF_THICK_M) / 2.25).floor().max(1.0) as usize;
        let n_eave = want.min(max_eave_fit);
        let roof_levels = self.roof.levels.unwrap_or(0.0);
        let frac_roof = self.storeys > 0.0 && (self.storeys - self.storeys.floor()) >= 0.45;
        let want_roof = !single_only
            && ridge_m.is_some_and(|r| r - eave >= 1.5)
            && (roof_levels >= 0.5
                || (frac_roof && rise_m >= 1.8)
                || (rise_m >= 1.8 && want > n_eave && (want == n_eave + 1 || want == eave_cap + 1)));
        let eave_cap_g = if n_eave >= 2 {
            eave - ROOF_THICK_M - n_eave as f32 * MIN_STOREY_CLEAR_M - (n_eave as f32 - 1.0) * SLAB_M
        } else if want_roof {
            eave - ROOF_THICK_M - MIN_STOREY_CLEAR_M
        } else {
            eave - ROOF_THICK_M - 1.4
        };
        let roof_cap_g = if want_roof {
            ridge_m.map_or(f32::INFINITY, |r| r - ROOF_THICK_M - 1.6 - n_eave as f32 * (MIN_STOREY_CLEAR_M + SLAB_M))
        } else {
            f32::INFINITY
        };
        let ground_z = raw_ground.clamp(SLAB_GROUND_M, eave_cap_g.min(roof_cap_g).max(SLAB_GROUND_M));
        if eave - ground_z < 1.4 {
            return LevelPlan { eave_m: eave, ridge_m, ground_z, storeys: Vec::new(), attic: None };
        }
        let clear = if n_eave >= 2 {
            ((eave - ROOF_THICK_M - ground_z - (n_eave as f32 - 1.0) * SLAB_M) / n_eave as f32).min(base_clear)
        } else if want_roof {
            (eave - ROOF_THICK_M - ground_z).clamp(MIN_STOREY_CLEAR_M.min(eave - ROOF_THICK_M - ground_z), base_clear)
        } else {
            (eave - ROOF_THICK_M - ground_z).clamp(1.2, base_clear.max(eave - ROOF_THICK_M - ground_z).min(6.0))
        };
        let mut storeys = Vec::with_capacity(n_eave + usize::from(want_roof));
        for k in 0..n_eave {
            let fz = ground_z + k as f32 * (clear + SLAB_M);
            storeys.push(LevelBand { floor_z: fz, ceiling_z: fz + clear, in_roof: false });
        }
        let mut top = storeys.last().unwrap().ceiling_z;
        if want_roof {
            if let Some(ridge) = ridge_m {
                let rf_floor = top + SLAB_M;
                let rf_peak = ridge - ROOF_THICK_M;
                if rf_peak - rf_floor >= 1.6 {
                    let rf_ceil = rf_peak.min(rf_floor + base_clear);
                    storeys.push(LevelBand { floor_z: rf_floor, ceiling_z: rf_ceil, in_roof: true });
                    top = rf_ceil;
                }
            }
        }
        let attic = ridge_m.and_then(|ridge| {
            let af = top + SLAB_M;
            (!storeys.last().is_some_and(|s| s.in_roof) && ridge - af > 0.9)
                .then_some(LevelBand { floor_z: af, ceiling_z: ridge - ROOF_THICK_M, in_roof: true })
        });
        LevelPlan { eave_m: eave, ridge_m, ground_z, storeys, attic }
    }

    pub fn part_covers_level(&self, pt: &super::BuildingPart, fz: f32, cz: f32) -> bool {
        pt.base_m <= fz + 0.15 && pt.top_m >= cz - 0.45
    }

    pub fn contains_on_level(&self, kind: LevelKind, fz: f32, cz: f32, upper_storey: bool, p: Vec2, inset: f32) -> bool {
        if self.holes.iter().any(|h| point_in_polygon(p, h) || dist_to_boundary(h, p) < inset) {
            return false;
        }
        let in_part = self.parts.iter().any(|pt| {
            self.part_covers_level(pt, fz, cz)
                && point_in_polygon(p, &pt.outline)
                && dist_to_boundary(&pt.outline, p) >= inset
        });
        if kind == LevelKind::Storey && fz + 1.4 > self.height {
            if in_part {
                return true;
            }
            if self.parts.iter().any(|pt| self.part_covers_level(pt, fz, cz)) {
                return false;
            }
            if !point_in_polygon(p, &self.footprint) || dist_to_boundary(&self.footprint, p) < inset {
                return false;
            }
            let rh = roof_height(self, p) - self.base_m;
            return rh > self.height + 0.15 && rh - ROOF_THICK_M >= fz + 0.9;
        }
        if in_part {
            return true;
        }
        if !point_in_polygon(p, &self.footprint) || dist_to_boundary(&self.footprint, p) < inset {
            return false;
        }
        if upper_storey
            && self.parts.iter().any(|pt| pt.top_m >= cz - 0.45)
            && self.parts.iter().any(|pt| pt.top_m < fz + 1.4 && point_in_polygon(p, &pt.outline))
        {
            return false;
        }
        true
    }
}

impl Interior {
    pub fn level_at(&self, b: &Building, p: Vec2, z: f32) -> Option<usize> {
        self.levels.iter().position(|l| z >= l.floor_z - 0.02 && z < self.ceiling(b, l, p))
    }

    pub fn ceiling(&self, b: &Building, l: &Level, p: Vec2) -> f32 {
        let fz = l.floor_z - b.base_m;
        let cz = l.ceiling_z - b.base_m;
        if l.kind == LevelKind::Attic
            || (l.kind == LevelKind::Storey
                && cz > b.height - ROOF_THICK_M + 0.05
                && !b.parts.iter().any(|pt| b.part_covers_level(pt, fz, cz) && point_in_polygon(p, &pt.outline)))
        {
            l.ceiling_z.min(roof_height(b, p) - ROOF_THICK_M)
        } else {
            l.ceiling_z
        }
    }

    pub fn on_floor(&self, b: &Building, li: usize, p: Vec2) -> bool {
        let Some(lv) = self.levels.get(li) else { return false };
        let upper = lv.kind == LevelKind::Storey && self.levels[..li].iter().any(|p| p.kind == LevelKind::Storey);
        if !b.contains_on_level(lv.kind, lv.floor_z - b.base_m, lv.ceiling_z - b.base_m, upper, p, OUTER_WALL_M) {
            return false;
        }
        let l = li as u8;
        !self.walls.iter().any(|w| w.level == l && dist_seg(p, w.a, w.b) < INNER_WALL_HALF_M)
    }

    pub fn within(&self, p: Vec2, reach: f32) -> Interior {
        let near = |f: &&Furniture| Furniture { half: Vec2::new(f.half.x + reach, f.half.y + reach), ..**f }.covers(p);
        Interior {
            building: self.building,
            levels: self.levels.clone(),
            walls: self.walls.iter().filter(|w| dist_seg(p, w.a, w.b) < INNER_WALL_HALF_M + reach).copied().collect(),
            passages: self.passages.iter().filter(|x| dist_seg(p, x.a, x.b) < x.half_width_m + reach + EPS).cloned().collect(),
            furniture: self.furniture.iter().filter(near).copied().collect(),
            rooms: Vec::new(),
            stashes: Vec::new(),
            windows: Vec::new(),
        }
    }

    pub fn furniture_at(&self, li: usize, p: Vec2) -> Option<&Furniture> {
        self.furniture.iter().find(|f| f.level as usize == li && f.covers(p))
    }

    pub fn floors_at(&self, b: &Building, p: Vec2, z: f32, reach: f32, fits: &dyn Fn(usize) -> bool, out: &mut Vec<(f32, Spot)>) {
        for (li, l) in self.levels.iter().enumerate() {
            let ceil = self.ceiling(b, l, p);
            if ceil - l.floor_z < 0.05 || !(z >= l.floor_z - reach && z < ceil) {
                continue;
            }
            if !self.on_floor(b, li, p) || self.in_stairwell(li, p) {
                continue;
            }
            let below = |k: usize, o: &Level| o.floor_z < l.floor_z && o.floor_z <= z + EPS && z < self.ceiling(b, o, p) && self.on_floor(b, k, p);
            if z < l.floor_z - EPS && self.levels.iter().enumerate().any(|(k, o)| below(k, o)) {
                continue;
            }
            let floor = match self.furniture_at(li, p) {
                Some(f) if !f.kind.open_under() || z >= l.floor_z + f.kind.top_m() - 0.05 => l.floor_z + f.kind.top_m(),
                _ => l.floor_z,
            };
            out.push((floor, Spot::Room { level: li, floor }));
        }
        for (i, ps) in self.passages.iter().enumerate() {
            let Some(t) = ps.along(p).filter(|_| fits(i)) else { continue };
            let f0 = ps.floor_at(t);
            if z < f0 - reach || z > f0 + ps.headroom_m + EPS { continue; }
            let floor = if ps.kind.is_shaft() {
                self.levels.iter().map(|l| l.floor_z).filter(|&fz| fz > f0 && fz <= z + reach && fz <= f0 + ps.headroom_m).fold(f0, f32::max)
            } else {
                f0
            };
            out.push((floor, Spot::Passage { i, floor }));
        }
    }

    pub fn in_stairwell(&self, li: usize, p: Vec2) -> bool {
        self.levels.get(li).is_some_and(|l| {
            self.passages.iter().any(|s| s.kind == PassageKind::Stair && (s.floor_at(1.0) - l.floor_z).abs() < 0.05 && s.along(p).is_some_and(|t| t < 0.85))
        })
    }

    pub fn is_free(&self, b: &Building, p: Vec2, z: f32, fits: &dyn Fn(&Passage) -> bool) -> bool {
        if let Some(li) = self.level_at(b, p, z).filter(|&li| self.on_floor(b, li, p)) {
            let l = &self.levels[li];
            let clear = self.furniture_at(li, p).is_none_or(|f| {
                let top = l.floor_z + f.kind.top_m();
                z >= top - EPS || (f.kind.open_under() && z < top - 0.06)
            });
            if clear { return true; }
        }
        self.passages.iter().any(|ps| ps.contains(p, z) && fits(ps))
    }

    pub fn entries(&self) -> impl Iterator<Item = (usize, &Passage)> {
        self.passages.iter().enumerate().filter(|(_, p)| p.kind.is_entry())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::{BuildingPart, Roof};

    fn rect(w: f32, d: f32) -> Vec<Vec2> {
        vec![Vec2::new(0.0, 0.0), Vec2::new(w, 0.0), Vec2::new(w, d), Vec2::new(0.0, d)]
    }

    #[test]
    fn level_plan_handles_habitable_roof_plinth_parts_and_outbuildings() {
        let mut roof_lvl = Building::new(BuildingKind::House, rect(10.0, 8.0), 6.0);
        roof_lvl.storeys = 2.0;
        roof_lvl.roof = Roof { shape: RoofShape::Gabled, rise_m: 2.6, levels: Some(1.0), ..Default::default() };
        let p = roof_lvl.level_plan();
        assert_eq!(p.storeys.len(), 3);
        assert!(p.storeys[2].in_roof);
        assert!(p.attic.is_none());
        assert_eq!(roof_lvl.storey_count(), 3);

        let mut steep = Building::new(BuildingKind::House, rect(10.0, 8.0), 3.6);
        steep.storeys = 2.0;
        steep.roof = Roof { shape: RoofShape::Gabled, rise_m: 2.4, ..Default::default() };
        let ps = steep.level_plan();
        assert_eq!(ps.storeys.len(), 2);
        assert!(!ps.storeys[0].in_roof && ps.storeys[1].in_roof);
        assert!(ps.attic.is_none());

        let mut tight = Building::new(BuildingKind::House, rect(10.0, 8.0), 5.0);
        tight.storeys = 2.0;
        tight.basement = Some(true);
        let pt = tight.level_plan_with_ground(0.8);
        assert_eq!(pt.storeys.len(), 2);
        for band in &pt.storeys {
            assert!(band.ceiling_z - band.floor_z >= MIN_STOREY_CLEAR_M - 1e-3);
        }

        let mut stepped = Building::new(BuildingKind::House, rect(14.0, 10.0), 3.2);
        stepped.storeys = 1.0;
        stepped.roof.shape = RoofShape::Flat;
        stepped.parts.push(BuildingPart { outline: rect(6.0, 10.0), storeys: 2.0, base_m: 0.0, top_m: 6.4, roof: Roof::default(), wall: None, wall_colour: None });
        stepped.parts.push(BuildingPart { outline: rect(2.0, 2.0), storeys: 4.0, base_m: 0.0, top_m: 12.0, roof: Roof::default(), wall: None, wall_colour: None });
        assert_eq!(stepped.storey_count(), 2);
        assert_eq!(stepped.level_plan().storeys.len(), 2);

        for kind in [BuildingKind::Garage, BuildingKind::Shed] {
            let mut out = Building::new(kind, rect(6.0, 6.0), 6.0);
            out.storeys = 2.0;
            assert_eq!(out.storey_count(), 1);
            assert_eq!(out.level_plan().storeys.len(), 1);
        }
    }
}
