//! Map types: what mapgen produces and sim consumes. Coordinates are metres in a local
//! plane, origin at the south-west corner, +x east, +y north.

use crate::core::hash::Hasher;
use crate::core::SimError;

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
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Building {
    pub kind: BuildingKind,
    /// Closed footprint polygon (at least 3 points, last not repeated).
    pub footprint: Vec<Vec2>,
    /// Roof height in metres.
    pub height: f32,
    /// What the walls are made of: decides whether claws grip.
    pub wall: WallKind,
    /// Roof shape and pitch: measured (LiDAR, OSM tags) or left to the kind's default.
    pub roof: Roof,
    /// Storeys above ground; 0 = unknown (derived from the height).
    pub storeys: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoofShape {
    /// Whatever the building's kind and footprint suggest (gabled houses on rectangles, else flat).
    Auto,
    Flat,
    Gabled,
    Hipped,
    /// One slope.
    Skillion,
}

/// A building's roof. `height` of the building is the eave (wall top); a pitched roof rises `rise_m` above it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roof {
    pub shape: RoofShape,
    /// Ridge above the eave, metres; 0 = the default for the footprint.
    pub rise_m: f32,
    /// Unit vector along the ridge; zero = along the footprint's longest side.
    pub ridge_dir: Vec2,
    pub source: Source,
    /// Clay (barrel or Spanish) tile: the roof over stucco in the American Southwest, California, Texas and Florida.
    /// Elsewhere a pitched roof is the place's usual shingle, slate or tile.
    pub clay_tile: bool,
    /// Sheet metal (standing seam, zinc, corrugated): churches, halls, barns, and some houses.
    pub metal: bool,
}

impl Default for Roof {
    fn default() -> Roof {
        Roof { shape: RoofShape::Auto, rise_m: 0.0, ridge_dir: Vec2::new(0.0, 0.0), source: Source::Generated, clay_tile: false, metal: false }
    }
}

/// Wall material. Rough walls can be climbed by a light clawed animal, smooth ones never.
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
    /// Brick, stone, wood and plaster give a grip; glass, metal and concrete do not.
    pub fn is_rough(self) -> bool {
        matches!(self, WallKind::Brick | WallKind::Stone | WallKind::Wood | WallKind::Plaster)
    }
}

impl BuildingKind {
    /// The wall material a building of this kind gets when nothing says otherwise.
    pub fn default_wall(self) -> WallKind {
        match self {
            BuildingKind::House | BuildingKind::Terrace | BuildingKind::Restaurant | BuildingKind::School => WallKind::Brick,
            BuildingKind::Apartments | BuildingKind::Garage | BuildingKind::Other => WallKind::Concrete,
            BuildingKind::Shop => WallKind::Glass,
            BuildingKind::Shed => WallKind::Wood,
        }
    }
}

impl Building {
    /// A building with the default wall for its kind.
    pub fn new(kind: BuildingKind, footprint: Vec<Vec2>, height: f32) -> Building {
        Building { kind, footprint, height, wall: kind.default_wall(), roof: Roof::default(), storeys: 0 }
    }

    /// Storeys above ground: the recorded number, else from the wall height (about 3 m a storey).
    pub fn storey_count(&self) -> u8 {
        if self.storeys > 0 {
            self.storeys
        } else {
            ((self.height - 0.4) / 2.9).round().clamp(1.0, 60.0) as u8
        }
    }
}

/// A road or path: a polyline with a width. Roads carry traffic, paths are footpaths. A road's `width` is its
/// carriageway (kerb to kerb); beside it on each side lie a grass verge of `verge_m` (the strip between kerb and
/// sidewalk, where street trees stand) and a sidewalk of `walk_m` (0 = none) on the sides `walk_sides` names.
/// Paths and railways ignore all three.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub points: Vec<Vec2>,
    pub width: f32,
    pub verge_m: f32,
    pub walk_m: f32,
    /// Which sides have the sidewalk: both, or only the left or the right of the way's direction (first point to
    /// last). Many streets have one on one side only.
    pub walk_sides: WalkSides,
    /// A service road (a parking aisle, a private drive into a complex, a church or shop access road): not a public
    /// street, so no street lamps, poles, stop signs or post boxes along it.
    pub service: bool,
    /// Mapped as unlit (`lit=no`): no street lamps along it.
    pub unlit: bool,
    /// Mapped as lit (`lit=yes`): street lamps along it even through a wood or fields.
    pub lit: bool,
    /// Unpaved (gravel, dirt, grass: a track): no kerb, so no drains.
    pub unpaved: bool,
    /// A bridge deck's height over the ground (0: on the ground). The way's surface is the deck, ramped down to the
    /// ground over its first and last few metres (see [`Way::deck_height`]).
    pub deck_m: f32,
    /// The street's name, when the map source gives one.
    pub name: Option<String>,
}

/// The sides of a way its sidewalk runs along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WalkSides {
    #[default]
    Both,
    /// Left of the way's direction only.
    Left,
    /// Right of the way's direction only.
    Right,
}

/// Sidewalk width either side of a road when nothing measured it: what the map had before sidewalks were measured.
pub const DEFAULT_WALK_M: f32 = PAVEMENT_EXTRA * 0.5;

impl Way {
    /// A way with the default sidewalk and no verge.
    pub fn new(points: Vec<Vec2>, width: f32) -> Way {
        Way { points, width, verge_m: 0.0, walk_m: DEFAULT_WALK_M, walk_sides: WalkSides::Both, service: false, unlit: false, lit: false, unpaved: false, deck_m: 0.0, name: None }
    }
    /// The deck's height `along` metres from the way's first point: [`Way::deck_m`], ramped from the ground over the
    /// first and last `min(8 m, a third of the way)` (stairs or ramps at a footbridge's ends).
    pub fn deck_height(&self, along: f32) -> f32 {
        if self.deck_m <= 0.0 {
            return 0.0;
        }
        let total: f32 = self.points.windows(2).map(|s| (s[1].x - s[0].x).hypot(s[1].y - s[0].y)).sum();
        let ramp = (total / 3.0).min(8.0).max(1e-3);
        let up = (along / ramp).clamp(0.0, 1.0).min(((total - along) / ramp).clamp(0.0, 1.0));
        self.deck_m * up
    }
    /// Distance along the way to the start of segment `seg`.
    pub fn along_to(&self, seg: usize) -> f32 {
        self.points.windows(2).take(seg).map(|s| (s[1].x - s[0].x).hypot(s[1].y - s[0].y)).sum()
    }
    /// Sidewalk width on one side (`left`: left of the way's direction), 0 where that side has none.
    pub fn walk_on(&self, left: bool) -> f32 {
        match (self.walk_sides, left) {
            (WalkSides::Both, _) | (WalkSides::Left, true) | (WalkSides::Right, false) => self.walk_m,
            _ => 0.0,
        }
    }
    /// Distance from the centreline to the outer edge of the sidewalk (or of the verge, or the kerb).
    pub fn outer_half(&self) -> f32 {
        self.width * 0.5 + self.verge_m + self.walk_m
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaKind {
    Yard,
    Park,
    Water,
    /// Farmed land: an orchard, vineyard, field or nursery. Rows of trees or vines, no yards, fences or sheds inside.
    Field,
    /// Woodland floor: leaf litter and undergrowth under closed tree cover.
    Wood,
    /// A paved lot: a car park, a yard or a platform of asphalt or concrete.
    Paved,
}

/// A polygonal area. `Water` areas block walking.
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
    /// Width of the top in cm; 0 = nothing to walk on.
    pub top_width_cm: f32,
    /// The gaps in the fence itself, anywhere along it, cm: chain-link mesh, the space between railings. A body
    /// that fits passes straight through; 0 = solid (boards, brick, a hedge's body).
    pub see_through_cm: f32,
    /// Where the line came from: mapped (OSM), measured (LiDAR) or generated.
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
    /// Default top width in cm: board cap 9, brick and stone 22, rail 3, mesh and hedge none.
    pub fn default_top_width_cm(self) -> f32 {
        match self {
            FenceMaterial::Wood => 9.0,
            FenceMaterial::Brick | FenceMaterial::Stone => 22.0,
            FenceMaterial::Metal => 3.0,
            FenceMaterial::ChainLink | FenceMaterial::Hedge => 0.0,
        }
    }

    /// Default see-through gap in cm: chain-link's 5 cm diamond mesh, 11 cm between railings, else solid.
    pub fn default_see_through_cm(self) -> f32 {
        match self {
            FenceMaterial::ChainLink => 5.0,
            FenceMaterial::Metal => 11.0,
            _ => 0.0,
        }
    }
}

impl Fence {
    /// A wooden board fence (the behaviour before fences had materials).
    pub fn new(points: Vec<Vec2>, height: f32) -> Fence {
        Fence::of(points, height, FenceMaterial::Wood)
    }

    pub fn of(points: Vec<Vec2>, height: f32, material: FenceMaterial) -> Fence {
        Fence { points, height, material, top_width_cm: material.default_top_width_cm(), see_through_cm: material.default_see_through_cm(), source: Source::Generated }
    }

    /// Length of the polyline in metres.
    pub fn length(&self) -> f32 {
        self.points.windows(2).map(|s| ((s[1].x - s[0].x).powi(2) + (s[1].y - s[0].y).powi(2)).sqrt()).sum()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpeningKind {
    /// Open gate or missing panel: the full height of the fence.
    Gap,
    /// A hole in or under a fence.
    Hole,
    /// A hung gate: a leaf on hinges fills `s0..s1` to the fence's height. `bottom_cm..top_cm` is what is open: the
    /// gap under a shut leaf (`top_cm` a few centimetres), or the whole height where the gate stands open (`top_cm`
    /// the fence's height). People open it whatever its state; an animal passes only through the open part.
    Gate,
}

/// A cut in fence `fence`, from `s0` to `s1` metres along its polyline, between `bottom_cm` and
/// `top_cm` above the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opening {
    pub fence: u32,
    pub s0: f32,
    pub s1: f32,
    pub bottom_cm: f32,
    pub top_cm: f32,
    pub kind: OpeningKind,
}

impl Opening {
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

/// A drainpipe running from the ground up to the eave of `building`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drainpipe {
    pub pos: Vec2,
    pub building: u32,
    pub top_m: f32,
    pub diameter_cm: f32,
    pub material: PipeMaterial,
}

impl Drainpipe {
    /// The heaviest animal its brackets hold.
    pub fn load_kg(&self) -> f32 {
        match self.material {
            PipeMaterial::Pvc => 8.0,
            PipeMaterial::CastIron => 40.0,
        }
    }
}

/// Climbing data for the `Prop::Tree` at index `prop`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tree {
    pub prop: u32,
    pub height_m: f32,
    pub trunk_radius_m: f32,
    pub crown_radius_m: f32,
    pub lowest_branch_m: f32,
    /// A palm: a bare trunk to a crown of fronds (its record puts the walkable crown, at the canopy fraction of
    /// `height_m`, where the fronds are), no limbs below.
    pub palm: bool,
    /// Where the tree's position came from (mapped, a photo crown, a LiDAR top, generated), and whether its height was
    /// measured (LiDAR) rather than guessed.
    pub source: Source,
    pub height_measured: bool,
}

/// An alley crossing between two roofs; `from` and `to` are points on the facing eaves.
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
    /// Garden compost heap / bin.
    Compost,
    /// Timber deck behind a house (also somewhere to hide underneath).
    Deck,
    /// One clipped hedge section (about 2 m long).
    Hedge,
    /// A fire hydrant at the kerb (North America, red or yellow; elsewhere mostly underground).
    Hydrant,
    /// A kerbside mailbox on a post (North American suburbs).
    Mailbox,
    /// A public post box: a red pillar box in Britain, a yellow box on a post on the Continent, a blue box in the US.
    PostBox,
    /// A timber utility pole carrying overhead wires (North America and Australia).
    UtilityPole,
    /// A street-name sign on a post at a junction (green blades in the US, a plate on low posts in Britain).
    StreetSign,
    /// A stop sign on a post (North America; elsewhere where the map source records one).
    StopSign,
    /// A give-way (yield) sign on a post: a red-bordered triangle, point down.
    GiveWaySign,
    /// A traffic signal on a pole at a signalled junction or crossing.
    TrafficLight,
}

impl PropKind {
    /// The solid block a prop is to an animal, as (length along its yaw, width across, height) in metres; `None` for
    /// what an animal walks through or that has its own record (a tree's trunk, a hedge's fence, a deck's surface, a
    /// drain in the ground). A pole's block is its post: too high to step on, a thin thing to go round.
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
            PropKind::StreetSign | PropKind::StopSign | PropKind::GiveWaySign => Some((0.08, 0.08, 2.6)),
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

/// A marked pedestrian crossing painted across a road.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crossing {
    /// Its middle, on the road's centre line.
    pub at: Vec2,
    /// The road's direction there (unit).
    pub along: Vec2,
    /// Kerb to kerb.
    pub width: f32,
    /// Zebra stripes (Britain, the Continent, Australia); else the two white lines of a North American crosswalk
    /// with a ladder between them.
    pub zebra: bool,
}

impl MapData {
    /// Which way the prop at `p` faces, when the map says (`prop_facing`).
    pub fn facing_of(&self, p: Vec2) -> Option<Vec2> {
        self.prop_facing.iter().find(|(q, _)| (q.x - p.x).hypot(q.y - p.y) < 0.05).map(|(_, f)| *f)
    }
}

/// Where a map object came from: a data source (it is really there) or the generator (it fills a gap).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Osm,
    /// A cadastral (tax-parcel) service: lot lines and assessor records.
    Parcels,
    /// Detected in an aerial photograph.
    Aerial,
    Generated,
    /// Measured in an airborne LiDAR point cloud (USGS 3DEP).
    Lidar,
    /// A places database (AllThePlaces store locators, Overture places).
    Places,
}

/// A land parcel from a tax-parcel service: the real lot lines, so yards have their real size and shape
/// and fences can stand on real boundaries.
#[derive(Clone, Debug, PartialEq)]
pub struct Lot {
    /// Closed outline (at least 3 points, last not repeated), clipped to the map.
    pub outline: Vec<Vec2>,
    /// Storeys of the main building from the assessor; 0 = unknown.
    pub storeys: f32,
    /// Year the main building was built; 0 = unknown.
    pub year_built: u16,
    /// A home (single- or multi-family) rather than shop, office, school or open land.
    pub residential: bool,
}

/// What a yard object is. Water ones also get an `AreaKind::Water` area with the same outline, which is
/// what blocks walking and holds drinkable water; the yard object is the look (coping, cover, rim).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum YardKind {
    Pool,
    HotTub,
    /// Paving behind or beside a house (slabs, pavers, concrete).
    Patio,
    Driveway,
    /// Timber deck with an outline (the point prop `PropKind::Deck` is the generated, fixed-size one).
    Deck,
    /// Timber-edged raised vegetable bed.
    RaisedBed,
    /// Bare-soil or mulched bed at ground level: vegetables or flowers.
    GardenBed,
    Trampoline,
    PlaySet,
    Woodpile,
    Car,
    /// A front porch: a raised deck before the door, under a roof on posts.
    Porch,
    /// Small glazed or plastic-covered growing house (light, translucent roof in aerial photos).
    Greenhouse,
    /// A clipped shrub or bush (foundation planting along a house, a specimen bush in a bed): dense enough that an
    /// animal goes round it or climbs onto it, never through it.
    Shrub,
    /// A bay window built out from a house's front wall (Britain's terraces and semis): solid to its top, a lead or
    /// slate flat an animal can climb onto. One or two storeys.
    Bay,
}

impl YardKind {
    /// Height of the top above the ground in metres (a pool's water is a little below it).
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
        }
    }
}

/// The open height under a parked car's body (the [`YardKind::Car`] outline), metres: a small animal that fits a
/// squeeze this low walks under it; a bigger one meets the car as something to climb.
pub const CAR_CLEARANCE_M: f32 = 0.2;

/// A back- or front-yard object with a real outline.
#[derive(Clone, Debug, PartialEq)]
pub struct YardObject {
    pub kind: YardKind,
    /// Closed outline (at least 3 points, last not repeated).
    pub outline: Vec<Vec2>,
    pub height_m: f32,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapData {
    pub name: String,
    pub width: f32,
    pub height: f32,
    /// Where a new player animal starts.
    pub spawn: Vec2,
    pub buildings: Vec<Building>,
    pub roads: Vec<Way>,
    pub paths: Vec<Way>,
    /// Service lanes / back alleys.
    pub alleys: Vec<Way>,
    /// Railway lines.
    pub railways: Vec<Way>,
    /// Region code (e.g. CA-ON, GB-LND) used for species eligibility; empty if unknown.
    pub region: String,
    /// Data attribution string (OSM/ODbL for imported maps).
    pub attribution: String,
    /// Yards, parks and water.
    pub areas: Vec<Area>,
    pub fences: Vec<Fence>,
    pub props: Vec<Prop>,
    /// Holes and gaps in fences.
    pub openings: Vec<Opening>,
    pub drainpipes: Vec<Drainpipe>,
    pub trees: Vec<Tree>,
    pub roof_links: Vec<RoofLink>,
    /// Real lot lines from a parcel service (empty where none covers the place).
    pub lots: Vec<Lot>,
    /// Pools, patios, beds, trampolines, ... with outlines (from data where it shows them).
    pub yard_objects: Vec<YardObject>,
    /// The inside of buildings, sorted by building index (at most one each).
    pub interiors: Vec<Interior>,
    /// The businesses in buildings, sorted by building index (several may share one).
    pub stores: Vec<Store>,
    /// What each street-name sign says: (where the sign stands, the names on it, " / " between the streets that meet
    /// there). Keyed by position: a `PropKind::StreetSign` prop at that spot carries it.
    pub sign_names: Vec<(Vec2, String)>,
    /// Which way a sign or signal faces (unit vector on the map, toward the traffic it speaks to), keyed by position
    /// like `sign_names`: a stop sign faces the cars coming up to it. Props not listed face where they happen to.
    pub prop_facing: Vec<(Vec2, Vec2)>,
    /// Marked pedestrian crossings on the carriageway.
    pub crossings: Vec<Crossing>,
    /// Optional acceleration structure for `is_blocked`; see [`MapData::build_index`]. Ignored by `==`.
    pub index: ObstacleIndex,
}

/// Cell size of the obstacle grid in metres.
const GRID_CELL_M: f32 = 8.0;

/// Buildings and lakes bucketed by grid cell, so a point test only meets the few polygons near it.
#[derive(Debug)]
pub struct ObstacleGrid {
    w: usize,
    h: usize,
    /// Per cell: building index, or `LAKE_BIT | area index`.
    cells: Vec<Vec<u32>>,
    buildings: usize,
    areas: usize,
    /// Roads, paths, alleys, railways, fences and props: the surface grid is stale if these change.
    other_counts: [usize; 7],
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

    fn counts(map: &MapData) -> [usize; 7] {
        [map.roads.len(), map.paths.len(), map.alleys.len(), map.railways.len(), map.fences.len(), map.props.len(), map.yard_objects.len()]
    }

    /// Whether the index was built for a map of this shape.
    fn matches(&self, map: &MapData) -> bool {
        self.buildings == map.buildings.len() && self.areas == map.areas.len() && self.other_counts == Self::counts(map)
    }

    fn blocked(&self, map: &MapData, p: Vec2) -> bool {
        let cx = ((p.x / GRID_CELL_M).floor().max(0.0) as usize).min(self.w - 1);
        let cy = ((p.y / GRID_CELL_M).floor().max(0.0) as usize).min(self.h - 1);
        self.cells[cy * self.w + cx].iter().any(|&id| {
            if id & LAKE_BIT != 0 {
                point_in_polygon(p, &map.areas[(id & !LAKE_BIT) as usize].polygon)
            } else {
                point_in_polygon(p, &map.buildings[id as usize].footprint)
            }
        })
    }
}

/// Holder for the optional [`ObstacleGrid`]: cloned with the map, never compared.
#[derive(Clone, Debug, Default)]
pub struct ObstacleIndex(Option<std::sync::Arc<ObstacleGrid>>);

impl ObstacleIndex {
    /// The surface feature grid, if built for a map of this shape.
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
    /// The interior of building `bi`, if it has one.
    pub fn interior_of(&self, bi: usize) -> Option<&Interior> {
        self.interiors.binary_search_by_key(&(bi as u32), |it| it.building).ok().map(|k| &self.interiors[k])
    }

    /// The stores in building `bi`.
    pub fn stores_in(&self, bi: usize) -> &[Store] {
        let lo = self.stores.partition_point(|s| (s.building as usize) < bi);
        let hi = self.stores.partition_point(|s| (s.building as usize) <= bi);
        &self.stores[lo..hi]
    }

    /// Whether a point is inside the map bounds.
    pub fn in_bounds(&self, p: Vec2) -> bool {
        p.x >= 0.0 && p.y >= 0.0 && p.x <= self.width && p.y <= self.height
    }

    /// Whether an animal on foot cannot stand at `p` (outside the map, in a building or in water).
    pub fn is_blocked(&self, p: Vec2) -> bool {
        if !self.in_bounds(p) {
            return true;
        }
        if let Some(grid) = self.index.0.as_ref().filter(|g| g.matches(self)) {
            return grid.blocked(self, p);
        }
        self.is_blocked_scan(p)
    }

    /// `is_blocked` by testing every building and lake: the reference the index must agree with.
    pub fn is_blocked_scan(&self, p: Vec2) -> bool {
        !self.in_bounds(p)
            || self.buildings.iter().any(|b| point_in_polygon(p, &b.footprint))
            || self.areas.iter().any(|a| a.kind == AreaKind::Water && point_in_polygon(p, &a.polygon))
    }

    /// Whether uild_index has been called for the map as it is now.
    pub fn index_ready(&self) -> bool {
        self.index.0.as_ref().is_some_and(|g| g.matches(self))
    }

    /// Build the grid that makes `is_blocked` independent of how many buildings the map has. Call it once
    /// the map is final (`Sim::new` does); if buildings or areas are added or removed afterwards the index
    /// notices and `is_blocked` falls back to the slow scan, but moving a vertex in place is not detected.
    pub fn build_index(&mut self) {
        self.index = ObstacleIndex(Some(std::sync::Arc::new(ObstacleGrid::build(self))));
    }

    /// Check structural validity. Called by `Sim::new`; mapgen should call it too.
    pub fn validate(&self) -> Result<(), SimError> {
        let bad = |m: String| Err(SimError::InvalidMap(m));
        if !(self.width.is_finite() && self.height.is_finite() && self.width > 0.0 && self.height > 0.0)
        {
            return bad(format!("bad size {}x{}", self.width, self.height));
        }
        let finite = |p: &Vec2| p.x.is_finite() && p.y.is_finite();
        let ok_pt = |p: &Vec2| finite(p) && self.in_bounds(*p);
        for (i, b) in self.buildings.iter().enumerate() {
            if b.footprint.len() < 3 {
                return bad(format!("building {i}: footprint needs >= 3 points"));
            }
            if !b.footprint.iter().all(ok_pt) {
                return bad(format!("building {i}: footprint point out of bounds or non-finite"));
            }
            if !(b.height.is_finite() && b.height > 0.0) {
                return bad(format!("building {i}: height must be positive"));
            }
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
        }
        for (i, p) in self.props.iter().enumerate() {
            if !ok_pt(&p.pos) {
                return bad(format!("prop {i}: position out of bounds"));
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

    /// Stable content hash (FNV-1a over a canonical encoding). The name is included.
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
        h.write_bytes(self.attribution.as_bytes());
        h.write_u8(0);
        h.write_f32(self.width);
        h.write_f32(self.height);
        pt(&mut h, &self.spawn);
        h.write_u64(self.buildings.len() as u64);
        for b in &self.buildings {
            h.write_u8(b.kind as u8);
            h.write_u8(b.wall as u8);
            h.write_f32(b.height);
            h.write_u8(b.roof.shape as u8);
            h.write_f32(b.roof.rise_m);
            h.write_u8(b.roof.clay_tile as u8 | (b.roof.metal as u8) << 1);
            pt(&mut h, &b.roof.ridge_dir);
            h.write_u8(b.roof.source as u8);
            h.write_u8(b.storeys);
            h.write_u64(b.footprint.len() as u64);
            b.footprint.iter().for_each(|p| pt(&mut h, p));
        }
        for ways in [&self.roads, &self.paths, &self.alleys, &self.railways] {
            h.write_u64(ways.len() as u64);
            for w in ways {
                h.write_f32(w.width);
                h.write_f32(w.verge_m);
                h.write_f32(w.walk_m);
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
                if w.deck_m > 0.0 {
                    h.write_f32(w.deck_m);
                }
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
        for o in &self.openings {
            h.write_u64(o.fence as u64);
            [o.s0, o.s1, o.bottom_cm, o.top_cm].iter().for_each(|v| h.write_f32(*v));
            h.write_u8(o.kind as u8);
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
        for (p, n) in &self.sign_names {
            pt(&mut h, p);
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

/// The hand-made 200 m x 200 m test neighbourhood: a main road and a side street, six houses
/// with yards and fences, a corner shop, a park with a pond, a footpath, bins and lamps.
pub fn test_map() -> MapData {
    let house = |x0, y0, x1, y1| Building::new(BuildingKind::House, rect(x0, y0, x1, y1), 7.0);
    let yard = |x0, y0, x1, y1| Area { kind: AreaKind::Yard, polygon: rect(x0, y0, x1, y1) };
    let bin = |x, y| Prop { kind: PropKind::Bin, pos: Vec2::new(x, y) };
    MapData {
        name: "test-map".to_string(),
        width: 200.0,
        height: 200.0,
        spawn: Vec2::new(100.0, 60.0),
        buildings: vec![
            // South side of the main road (y = 100), yards behind (south of) the houses.
            house(20.0, 70.0, 34.0, 84.0),
            house(44.0, 70.0, 58.0, 84.0),
            house(130.0, 70.0, 144.0, 84.0),
            // North side.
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
