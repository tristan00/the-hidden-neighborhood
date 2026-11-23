//! Building interiors: levels (basement or crawlspace, storeys, attic), rooms and the walls between them, stairs,
//! furniture, the food people keep, windows, and *passages*: every way through a wall, floor or ceiling, from an
//! open front door to the 9 cm cavity between two studs.
//!
//! The model is volumetric but simple. Inside a building's footprint, below its roof, everything is solid except:
//!
//! * the free space of each [`Level`]: from its floor to its ceiling, inside the outer wall
//!   ([`OUTER_WALL_M`] in from the footprint) and outside every inner wall ([`INNER_WALL_HALF_M`] either side of
//!   its line). An attic's ceiling is the underside of the roof.
//! * every [`Passage`]: a box along a short centreline `a -> b`, `half_width_m` either side, from a floor that
//!   may rise along it (stairs) up to `headroom_m` above that floor. Passages cut through the outer wall (doors,
//!   cat flaps, vents, pipe holes), through inner walls (doorways, the gap under a closed door), through the
//!   slabs between levels (stairwells, hatches, registers) and run inside walls and floors (cavities, ducts,
//!   joist gaps). Each has an aperture (`gap_w_cm` x `gap_h_cm`): a body that does not fit finds it solid.
//!
//! Furniture stands on a level's floor: a solid block up to its top, or (tables, chairs, beds on legs) a top
//! with free space underneath. The functions here are pure geometry; `traverse` turns them into movement and
//! the client into meshes.

use super::{point_in_polygon, roof_height, Building, Vec2};

/// Thickness of an outer wall, metres in from the footprint.
pub const OUTER_WALL_M: f32 = 0.25;
/// Half the thickness of an inner (partition) wall.
pub const INNER_WALL_HALF_M: f32 = 0.06;
/// Thickness of a floor slab between levels (joists and boards).
pub const SLAB_M: f32 = 0.25;
/// Thickness of a roof (rafters and boards) between the attic and the roof surface.
pub const ROOF_THICK_M: f32 = 0.15;
/// Floor-to-ceiling height of a storey.
pub const STOREY_CLEAR_M: f32 = 2.5;
/// Geometry tolerance.
const EPS: f32 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelKind {
    /// Below ground, full height.
    Basement,
    /// The low space between the ground and a raised ground floor.
    Crawlspace,
    Storey,
    /// Between the top ceiling and the roof.
    Attic,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub kind: LevelKind,
    pub floor_z: f32,
    /// For an attic, the ridge; the free space there ends under the roof.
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
    /// A garage bay (inside a garage building, or an attached one).
    GarageBay,
    /// Shop floor, restaurant dining room, classroom: the public room.
    Public,
    /// Stockroom, restaurant kitchen, staff room: the back room.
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

/// A room: a convex outline (in practice a rectangle in the building's own frame) on one level. The room's
/// floor is the part of it inside the outer wall.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub level: u8,
    pub kind: RoomKind,
    pub outline: Vec<Vec2>,
}

/// A partition wall, floor to ceiling of its level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InnerWall {
    pub level: u8,
    pub a: Vec2,
    pub b: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassageKind {
    // Through the outer wall or roof: the ways in from outside.
    /// The gap under a closed outside door.
    DoorGap,
    /// An outside door left open.
    OpenDoor,
    CatFlap,
    OpenWindow,
    /// A window with a broken or missing pane.
    BrokenWindow,
    /// Dryer, bathroom or kitchen exhaust vent with a lost flap.
    Vent,
    /// Old brick vent into the floor void.
    AirBrick,
    /// Foundation vent into a crawlspace, its screen torn or rusted.
    CrawlVent,
    /// Gap round a pipe or cable where it enters the wall.
    PipeHole,
    /// Basement window at ground level, open or broken.
    BasementWindow,
    /// The gap under a garage door.
    GarageDoorGap,
    /// Rotten or open soffit under the eave, into the attic. Reached from the roof edge.
    SoffitGap,
    /// Louvred vent high in a gable end, into the attic.
    GableVent,
    /// Roof vent or chimney flue with a lost cap: from the roof down into the attic.
    RoofVent,
    // Inside.
    /// An open doorway between rooms.
    Doorway,
    /// The gap under a closed inner door.
    InnerDoorGap,
    Stair,
    /// A loft hatch in the top ceiling, left ajar.
    Hatch,
    // Hidden.
    /// The cavity between studs inside an outer wall, running between levels: climbed inside.
    WallCavity,
    /// A hole through a wall's inner skin into its cavity: behind a cupboard, round a pipe under a sink.
    CavityHole,
    /// Heating or ventilation duct inside a floor.
    Duct,
    /// A duct's grille into a room.
    Register,
    /// The space between two floor joists, under the boards.
    JoistGap,
    /// A vertical gap round the plumbing stack, through the floors: climbed inside.
    PipeChase,
}

impl PassageKind {
    /// Whether it leads in from outside the building.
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
    /// Part of the hidden spaces: inside walls and floors.
    pub fn is_hidden(self) -> bool {
        matches!(self, PassageKind::WallCavity | PassageKind::CavityHole | PassageKind::Duct | PassageKind::Register | PassageKind::JoistGap | PassageKind::PipeChase)
    }
    /// A shaft: the body climbs up and down inside it, resting on each level's floor height on the way.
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

/// A way through: a box along `a -> b`, `half_width_m` either side of that line. Its floor is `bottom_z` at `a`
/// rising by `rise_m` to `b` (stairs; 0 elsewhere); its free space reaches `headroom_m` above the floor. A body
/// passes only if it fits the aperture `gap_w_cm` x `gap_h_cm`.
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
    /// Fraction along `a -> b` of `p` if `p` is inside the box in plan.
    pub fn along(&self, p: Vec2) -> Option<f32> {
        let (u, len) = self.frame();
        let (dx, dy) = (p.x - self.a.x, p.y - self.a.y);
        let s = dx * u.x + dy * u.y;
        let lat = -dx * u.y + dy * u.x;
        (s >= -EPS && s <= len + EPS && lat.abs() <= self.half_width_m + EPS).then(|| (s / len).clamp(0.0, 1.0))
    }
    /// Floor height at fraction `t`.
    pub fn floor_at(&self, t: f32) -> f32 {
        self.bottom_z + self.rise_m * t
    }
    pub fn top_z(&self) -> f32 {
        self.bottom_z + self.rise_m.max(0.0) + self.headroom_m
    }
    /// Whether the point is in the box's free space.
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
    /// Kitchen base units with a worktop.
    Counter,
    Fridge,
    Stove,
    /// Tall cupboard: food in a kitchen, linen or junk elsewhere.
    Pantry,
    Bookcase,
    Wardrobe,
    Dresser,
    TvUnit,
    Toilet,
    Bath,
    Washer,
    /// Furnace or boiler with its ducts.
    Furnace,
    WaterHeater,
    /// Metal or timber shelving: garages, basements, stockrooms.
    Shelving,
    Workbench,
    /// Stacked boxes and storage clutter.
    Boxes,
    /// Parked car in a garage bay.
    Car,
    /// Shop shelving or display stand on the shop floor.
    ShopShelf,
    /// Shop or restaurant counter.
    ServiceCounter,
    /// Bin by the back door or under the sink, in the kitchen.
    KitchenBin,
}

impl FurnitureKind {
    /// Height of the top above the floor, metres.
    pub fn top_m(self) -> f32 {
        match self {
            FurnitureKind::Sofa | FurnitureKind::Armchair => 0.85,
            FurnitureKind::Bed => 0.6,
            FurnitureKind::Table | FurnitureKind::Desk => 0.75,
            FurnitureKind::Chair => 0.45,
            FurnitureKind::Counter | FurnitureKind::ServiceCounter => 0.9,
            FurnitureKind::Fridge => 1.8,
            FurnitureKind::Stove => 0.9,
            FurnitureKind::Pantry | FurnitureKind::Wardrobe => 2.0,
            FurnitureKind::Bookcase => 1.9,
            FurnitureKind::Dresser => 0.8,
            FurnitureKind::TvUnit => 0.5,
            FurnitureKind::Toilet => 0.4,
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
    /// Whether there is free floor under the top (legs): an animal walks under it.
    pub fn open_under(self) -> bool {
        matches!(self, FurnitureKind::Table | FurnitureKind::Chair | FurnitureKind::Desk | FurnitureKind::Workbench)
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
        }
    }
}

/// A piece of furniture: a box of `half` (along, across) about `centre`, `along` its unit long axis, standing on
/// level `level`'s floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Furniture {
    pub kind: FurnitureKind,
    pub level: u8,
    pub centre: Vec2,
    pub along: Vec2,
    pub half: Vec2,
}

impl Furniture {
    /// Whether `p` is over the piece in plan.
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
    /// Dry food in a cupboard: cereal, crackers, flour, nuts.
    Pantry,
    Fridge,
    /// Fruit bowl or bread on a worktop or table.
    Worktop,
    /// Scraps in the kitchen bin.
    KitchenBin,
    /// Cat or dog food: a bowl, or the open bag.
    PetFood,
    /// Bird seed or dog food stored in a garage or basement.
    StoredFeed,
    /// A shop's stock on its shelves.
    ShopStock,
    /// A restaurant kitchen's stores and scraps.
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

/// Food kept indoors, at `pos` on the floor or furniture top at height `z`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stash {
    pub kind: StashKind,
    pub level: u8,
    pub pos: Vec2,
    pub z: f32,
}

/// A window in the outer wall, from `a` to `b` on the footprint, between `sill_z` and `top_z`. An open or
/// broken one is also a [`Passage`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub level: u8,
    pub a: Vec2,
    pub b: Vec2,
    pub sill_z: f32,
    pub top_z: f32,
}

/// Everything inside one building.
#[derive(Clone, Debug, PartialEq)]
pub struct Interior {
    /// Index of the building.
    pub building: u32,
    /// Bottom up; no two overlap.
    pub levels: Vec<Level>,
    pub rooms: Vec<Room>,
    pub walls: Vec<InnerWall>,
    pub passages: Vec<Passage>,
    pub furniture: Vec<Furniture>,
    pub stashes: Vec<Stash>,
    pub windows: Vec<Window>,
}

/// Distance from `p` to the segment `a`-`b`.
pub fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-12 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
    (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
}

/// Distance from `p` to the nearest edge of `poly`.
pub fn dist_to_boundary(poly: &[Vec2], p: Vec2) -> f32 {
    let n = poly.len();
    (0..n).map(|i| dist_seg(p, poly[i], poly[(i + 1) % n])).fold(f32::INFINITY, f32::min)
}

/// What is at a point inside a building (below its roof), for a body that fits every passage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// Free space of a level (and room, if one covers it); `floor` is what the body rests on (the level's floor,
    /// or a furniture top).
    Room { level: usize, floor: f32 },
    /// Inside passage `i`; `floor` is its floor under the point.
    Passage { i: usize, floor: f32 },
    Solid,
}

impl Interior {
    /// The level whose free space holds height `z` (attics clipped to the roof at `p`).
    pub fn level_at(&self, b: &Building, p: Vec2, z: f32) -> Option<usize> {
        self.levels.iter().position(|l| z >= l.floor_z - 0.02 && z < self.ceiling(b, l, p))
    }

    /// Ceiling of a level at `p`: an attic ends under the roof.
    pub fn ceiling(&self, b: &Building, l: &Level, p: Vec2) -> f32 {
        if l.kind == LevelKind::Attic {
            l.ceiling_z.min(roof_height(b, p) - ROOF_THICK_M)
        } else {
            l.ceiling_z
        }
    }

    /// Whether `p` is on the open floor of level `li` in plan: inside the outer wall, outside every inner wall.
    pub fn on_floor(&self, b: &Building, li: usize, p: Vec2) -> bool {
        if !point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < OUTER_WALL_M {
            return false;
        }
        let l = li as u8;
        !self.walls.iter().any(|w| w.level == l && dist_seg(p, w.a, w.b) < INNER_WALL_HALF_M)
    }

    /// The furniture under `p` on level `li`, if any.
    pub fn furniture_at(&self, li: usize, p: Vec2) -> Option<&Furniture> {
        self.furniture.iter().find(|f| f.level as usize == li && f.covers(p))
    }

    /// The room at `p` on level `li`.
    pub fn room_at(&self, li: usize, p: Vec2) -> Option<&Room> {
        self.rooms.iter().find(|r| r.level as usize == li && point_in_polygon(p, &r.outline))
    }

    /// Every free-space floor at `p` near height `z`, each with where it comes from. `fits(i)` says whether a body
    /// fits passage `i`; one it does not fit adds nothing. Floors are listed for the level holding `z` and for
    /// every passage whose box holds the point in plan and whose free space reaches within `reach` of `z`.
    pub fn floors_at(&self, b: &Building, p: Vec2, z: f32, reach: f32, fits: &dyn Fn(usize) -> bool, out: &mut Vec<(f32, Spot)>) {
        for (li, l) in self.levels.iter().enumerate() {
            let ceil = self.ceiling(b, l, p);
            if ceil - l.floor_z < 0.05 || !(z >= l.floor_z - reach && z < ceil) {
                continue;
            }
            if !self.on_floor(b, li, p) || self.in_stairwell(li, p) {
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
                // Rest on the highest level floor (a plate) or the shaft's bottom at or below the body.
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

    /// Whether `p` on level `li` is over the opening of a stair that comes up to that level (no floor there).
    pub fn in_stairwell(&self, li: usize, p: Vec2) -> bool {
        let Some(l) = self.levels.get(li) else { return false };
        self.passages.iter().any(|s| {
            s.kind == PassageKind::Stair
                && (s.floor_at(1.0) - l.floor_z).abs() < 0.05
                && s.along(p).is_some_and(|t| t < 0.85)
        })
    }

    /// Whether height `z` at `p` is free for a body that fits every passage (trait-free: passages count as free).
    pub fn is_free(&self, b: &Building, p: Vec2, z: f32) -> bool {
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
        self.passages.iter().any(|ps| ps.contains(p, z))
    }

    /// Passages that lead in from outside.
    pub fn entries(&self) -> impl Iterator<Item = (usize, &Passage)> {
        self.passages.iter().enumerate().filter(|(_, p)| p.kind.is_entry())
    }
}
