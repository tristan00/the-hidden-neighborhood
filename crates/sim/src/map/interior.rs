
use super::{point_in_polygon, roof_height, Building, Vec2};

pub const OUTER_WALL_M: f32 = 0.25;
pub const INNER_WALL_HALF_M: f32 = 0.06;
pub const SLAB_M: f32 = 0.25;
pub const ROOF_THICK_M: f32 = 0.15;
pub const STOREY_CLEAR_M: f32 = 2.5;
const EPS: f32 = 1e-3;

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
        let (dx, dy) = (self.b.x - self.a.x, self.b.y - self.a.y);
        let len = dx.hypot(dy).max(1e-6);
        (Vec2::new(dx / len, dy / len), len)
    }
    pub fn along(&self, p: Vec2) -> Option<f32> {
        let (u, len) = self.frame();
        let (dx, dy) = (p.x - self.a.x, p.y - self.a.y);
        let s = dx * u.x + dy * u.y;
        let lat = -dx * u.y + dy * u.x;
        (s >= -EPS && s <= len + EPS && lat.abs() <= self.half_width_m + EPS).then(|| (s / len).clamp(0.0, 1.0))
    }
    pub fn floor_at(&self, t: f32) -> f32 {
        self.bottom_z + self.rise_m * t
    }
    pub fn top_z(&self) -> f32 {
        self.bottom_z + self.rise_m.max(0.0) + self.headroom_m
    }
    pub fn contains(&self, p: Vec2, z: f32) -> bool {
        self.along(p).is_some_and(|t| {
            let f = self.floor_at(t);
            z >= f - 0.02 && z <= f + self.headroom_m + EPS
        })
    }
    pub fn centre(&self) -> Vec2 {
        Vec2::new((self.a.x + self.b.x) * 0.5, (self.a.y + self.b.y) * 0.5)
    }
    pub fn length(&self) -> f32 {
        self.frame().1
    }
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
        let (dx, dy) = (p.x - self.centre.x, p.y - self.centre.y);
        let s = dx * self.along.x + dy * self.along.y;
        let l = -dx * self.along.y + dy * self.along.x;
        s.abs() <= self.half.x + EPS && l.abs() <= self.half.y + EPS
    }
    pub fn corners(&self) -> [Vec2; 4] {
        let (u, v) = (self.along, Vec2::new(-self.along.y, self.along.x));
        let c = |a: f32, b: f32| Vec2::new(self.centre.x + u.x * a * self.half.x + v.x * b * self.half.y, self.centre.y + u.y * a * self.half.x + v.y * b * self.half.y);
        [c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0)]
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

pub fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-12 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
    (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
}

pub fn dist_to_boundary(poly: &[Vec2], p: Vec2) -> f32 {
    let n = poly.len();
    (0..n).map(|i| dist_seg(p, poly[i], poly[(i + 1) % n])).fold(f32::INFINITY, f32::min)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    Room { level: usize, floor: f32 },
    Passage { i: usize, floor: f32 },
    Solid,
}

impl Interior {
    pub fn level_at(&self, b: &Building, p: Vec2, z: f32) -> Option<usize> {
        self.levels.iter().position(|l| z >= l.floor_z - 0.02 && z < self.ceiling(b, l, p))
    }

    pub fn ceiling(&self, b: &Building, l: &Level, p: Vec2) -> f32 {
        if l.kind == LevelKind::Attic {
            l.ceiling_z.min(roof_height(b, p) - ROOF_THICK_M)
        } else {
            l.ceiling_z
        }
    }

    pub fn on_floor(&self, b: &Building, li: usize, p: Vec2) -> bool {
        if !point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < OUTER_WALL_M {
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

    pub fn room_at(&self, li: usize, p: Vec2) -> Option<&Room> {
        self.rooms.iter().find(|r| r.level as usize == li && point_in_polygon(p, &r.outline))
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
                Some(f) if f.kind.open_under() => {
                    let top = l.floor_z + f.kind.top_m();
                    if z >= top - 0.05 {
                        top
                    } else {
                        l.floor_z
                    }
                }
                Some(f) => l.floor_z + f.kind.top_m(),
                None => l.floor_z,
            };
            out.push((floor, Spot::Room { level: li, floor }));
        }
        for (i, ps) in self.passages.iter().enumerate() {
            let Some(t) = ps.along(p) else { continue };
            if !fits(i) {
                continue;
            }
            let f0 = ps.floor_at(t);
            if ps.kind.is_shaft() {
                let mut best = f0;
                for l in &self.levels {
                    if l.floor_z > best && l.floor_z <= z + reach && l.floor_z <= f0 + ps.headroom_m {
                        best = l.floor_z;
                    }
                }
                if z >= f0 - reach && z <= f0 + ps.headroom_m + EPS {
                    out.push((best, Spot::Passage { i, floor: best }));
                }
            } else if z >= f0 - reach && z <= f0 + ps.headroom_m + EPS {
                out.push((f0, Spot::Passage { i, floor: f0 }));
            }
        }
    }

    pub fn in_stairwell(&self, li: usize, p: Vec2) -> bool {
        let Some(l) = self.levels.get(li) else { return false };
        self.passages.iter().any(|s| {
            s.kind == PassageKind::Stair
                && (s.floor_at(1.0) - l.floor_z).abs() < 0.05
                && s.along(p).is_some_and(|t| t < 0.85)
        })
    }

    pub fn is_free(&self, b: &Building, p: Vec2, z: f32, fits: &dyn Fn(&Passage) -> bool) -> bool {
        if let Some(li) = self.level_at(b, p, z) {
            if self.on_floor(b, li, p) {
                let l = &self.levels[li];
                match self.furniture_at(li, p) {
                    Some(f) if !f.kind.open_under() => {
                        if z >= l.floor_z + f.kind.top_m() - EPS {
                            return true;
                        }
                    }
                    Some(f) => {
                        let top = l.floor_z + f.kind.top_m();
                        if z < top - 0.06 || z >= top - EPS {
                            return true;
                        }
                    }
                    None => return true,
                }
            }
        }
        self.passages.iter().any(|ps| ps.contains(p, z) && fits(ps))
    }

    pub fn entries(&self) -> impl Iterator<Item = (usize, &Passage)> {
        self.passages.iter().enumerate().filter(|(_, p)| p.kind.is_entry())
    }
}
