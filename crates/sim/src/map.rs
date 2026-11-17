//! Map types: what mapgen produces and sim consumes. Coordinates are metres in a local
//! plane, origin at the south-west corner, +x east, +y north.

use crate::core::hash::Hasher;
use crate::core::SimError;

mod roofs;
pub use roofs::{bbox, derive_roof_links, nearest_on_boundary, MAX_ROOF_DZ_M, MAX_ROOF_GAP_M};
mod surface;
pub use surface::{
    dist_to_way, door_of, is_rectangle, kerb_runs, outset, pitched_roof, prop_yaw, roof_height, signed_area, surface_height, vary, Door,
    PitchedRoof, Surface, SurfaceKind, WayKind, ASPHALT_TOP, DECK_SIZE, DECK_TOP, FENCE_TOP_HALF_WIDTH, GRASS_TOP, KERB_HALF_WIDTH,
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
        Building { kind, footprint, height, wall: kind.default_wall() }
    }
}

/// A road or path: a polyline with a width. Roads carry traffic, paths are footpaths.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub points: Vec<Vec2>,
    pub width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AreaKind {
    Yard,
    Park,
    Water,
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
}

impl Fence {
    /// A wooden board fence (the behaviour before fences had materials).
    pub fn new(points: Vec<Vec2>, height: f32) -> Fence {
        Fence::of(points, height, FenceMaterial::Wood)
    }

    pub fn of(points: Vec<Vec2>, height: f32, material: FenceMaterial) -> Fence {
        Fence { points, height, material, top_width_cm: material.default_top_width_cm() }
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    pub kind: PropKind,
    pub pos: Vec2,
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
    other_counts: [usize; 6],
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

    fn counts(map: &MapData) -> [usize; 6] {
        [map.roads.len(), map.paths.len(), map.alleys.len(), map.railways.len(), map.fences.len(), map.props.len()]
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

pub(crate) fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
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
            if !(f.top_width_cm.is_finite() && f.top_width_cm >= 0.0) {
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
            h.write_u64(b.footprint.len() as u64);
            b.footprint.iter().for_each(|p| pt(&mut h, p));
        }
        for ways in [&self.roads, &self.paths, &self.alleys, &self.railways] {
            h.write_u64(ways.len() as u64);
            for w in ways {
                h.write_f32(w.width);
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
        h.finish()
    }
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
            Way { points: vec![Vec2::new(0.0, 100.0), Vec2::new(200.0, 100.0)], width: 8.0 },
            Way { points: vec![Vec2::new(100.0, 100.0), Vec2::new(100.0, 200.0)], width: 6.0 },
        ],
        paths: vec![Way {
            points: vec![Vec2::new(100.0, 96.0), Vec2::new(100.0, 40.0), Vec2::new(70.0, 20.0)],
            width: 1.5,
        }],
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_map_is_valid_and_hash_is_stable() {
        let m = test_map();
        m.validate().unwrap();
        assert_eq!(m.content_hash(), test_map().content_hash());
        let mut m2 = test_map();
        m2.props[0].pos.x += 0.5;
        assert_ne!(m.content_hash(), m2.content_hash());
    }

    #[test]
    fn blocking() {
        let m = test_map();
        assert!(m.is_blocked(Vec2::new(27.0, 77.0))); // inside a house
        assert!(m.is_blocked(Vec2::new(100.0, 22.0))); // in the pond
        assert!(m.is_blocked(Vec2::new(-1.0, 5.0))); // off the map
        assert!(!m.is_blocked(Vec2::new(100.0, 60.0)));
    }

    #[test]
    fn validation_rejects_bad_maps() {
        let mut m = test_map();
        m.buildings[0].footprint.truncate(2);
        assert!(matches!(m.validate(), Err(SimError::InvalidMap(_))));
        let mut m = test_map();
        m.spawn = Vec2::new(27.0, 77.0);
        assert!(m.validate().is_err());
        let mut m = test_map();
        m.props[0].pos.x = f32::NAN;
        assert!(m.validate().is_err());
        let mut m = test_map();
        m.width = 0.0;
        assert!(m.validate().is_err());
    }
}
