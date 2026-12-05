use std::collections::BTreeMap;
use std::sync::Arc;

use area::grid::SpatialGrid;

use super::body::Body;
use super::judge::{judge, Grip, LinkKind, Verdict, ROOF_SLIDE_DEG};
use super::shape::{Fit, Shape};
use super::traits::Traits;
use crate::map::{self, DrainNode, DrainNodeKind, DrainPipe, DrainPipeKind, Drainpipe, Fence, FenceMaterial, Gap, Interior, MapData, Opening, Owner, Passage, PropKind, RoofLink, Solid, Vec2, FENCE_TOP_HALF_WIDTH, NEVER, ROOF_THICK_M};
pub use crate::map::{bbox, derive_roof_links, nearest_on_boundary, MAX_ROOF_DZ_M, MAX_ROOF_GAP_M};
use crate::species::Ability;

pub const CELL_M: f32 = 8.0;
pub const BAND: f32 = FENCE_TOP_HALF_WIDTH;
pub const EPS: f32 = 1e-3;
pub const WALL_SKIN_M: f32 = 0.05;
const LEAN: f32 = 1.0;
const ROOM_STEPS: usize = 8;
const LOW_STEP_M: f32 = 1.5;
const NEAR_BUILDING_M: f32 = 1.3;
const LOW_SLACK_M: f32 = 0.5;
const SAMPLE_M: f32 = 0.12;
const NEAR_CELL_M: f32 = 2.0;
const ENTRY_NEAR_M: f32 = 0.5;
const POOL_DEEP_M: f32 = 1.2;
pub const SLOP_M: f32 = 0.004;
const KERB_NEAR_M: f32 = 1.0;
const FLOAT_DEPTH: f32 = 0.22;
pub const AFLOAT: f32 = 0.9;
pub const CANOPY_FRACTION: f32 = 0.6;
pub const DEFAULT_TREE: (f32, f32, f32, f32) = (9.0, 0.15, 3.15, 2.0);

pub fn fence_grip(material: FenceMaterial) -> Grip {
    match material {
        FenceMaterial::Wood => Grip::Rails,
        FenceMaterial::Metal | FenceMaterial::GuardRail => Grip::Smooth,
        FenceMaterial::ChainLink | FenceMaterial::Hedge => Grip::Mesh,
        FenceMaterial::Brick | FenceMaterial::Stone | FenceMaterial::TrafficBarrier => Grip::Rough,
    }
}

pub fn wall_grip(wall: crate::map::WallKind) -> Grip {
    if wall.is_wood() {
        Grip::Rails
    } else if wall.is_rough() {
        Grip::Rough
    } else {
        Grip::Smooth
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }
    pub fn xy(self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }
    pub fn at(p: Vec2, z: f32) -> Vec3 {
        Vec3 { x: p.x, y: p.y, z }
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeInfo {
    pub pos: Vec2,
    pub base_m: f32,
    pub height_m: f32,
    pub trunk_radius_m: f32,
    pub crown_radius_m: f32,
    pub lowest_branch_m: f32,
    pub hollow_m: Option<f32>,
    pub nest: bool,
}

impl TreeInfo {
    pub fn all(map: &MapData) -> Vec<Self> {
        let mut trees = Vec::new();
        let mut has_record = vec![false; map.props.len()];
        for t in &map.trees {
            let pi = t.prop as usize;
            if let Some(p) = map.props.get(pi) {
                has_record[pi] = true;
                trees.push(TreeInfo { pos: p.pos, base_m: map.ground_height(p.pos), height_m: t.height_m, trunk_radius_m: t.trunk_radius_m, crown_radius_m: t.crown_radius_m, lowest_branch_m: t.lowest_branch_m, hollow_m: t.hollow_m, nest: t.nest });
            }
        }
        for (i, p) in map.props.iter().enumerate() {
            if p.kind == PropKind::Tree && !has_record[i] {
                let (height_m, trunk_radius_m, crown_radius_m, lowest_branch_m) = DEFAULT_TREE;
                trees.push(TreeInfo { pos: p.pos, base_m: map.ground_height(p.pos), height_m, trunk_radius_m, crown_radius_m, lowest_branch_m, hollow_m: None, nest: false });
            }
        }
        trees
    }

    pub fn canopy_z(&self) -> f32 {
        self.base_m + CANOPY_FRACTION * self.height_m
    }

    pub fn bough_z(&self) -> f32 {
        self.base_m + self.lowest_branch_m.min(CANOPY_FRACTION * self.height_m - 0.8).max(1.2)
    }

    pub fn bough_radius(&self) -> f32 {
        (self.crown_radius_m * 0.78).max(self.trunk_radius_m + 0.8)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FenceSeg {
    pub fence: u32,
    pub a: Vec2,
    u: Vec2,
    pub len: f32,
    pub s_start: f32,
}

impl FenceSeg {
    pub fn local(&self, p: Vec2) -> (f32, f32) {
        let d = p - self.a;
        (d.dot(self.u), d.dot(self.u.perp()))
    }
    pub fn normal(&self) -> Vec2 {
        self.u.perp()
    }
    pub fn point_at(&self, s: f32) -> Vec2 {
        self.a + self.u * s
    }
}

#[derive(Clone, Copy, Debug)]
enum Item {
    Seg(u32),
    Tree(u32),
    Pipe(u32),
    Building(u32),
    DrainNode(u32),
    DrainPipe(u32),
}

#[derive(Clone, Copy, Debug)]
pub struct BandHit {
    pub seg: FenceSeg,
    pub s: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Other {
    pub id: u32,
    pub at: Vec3,
    pub heading: f32,
    pub fit: Fit,
}

impl Other {
    pub fn gap(&self, nose: Vec2, tail: Vec2) -> Gap {
        let (a, b) = self.ends();
        let mut g = map::seg_gap(a, b, nose, tail);
        g.d -= self.fit.r;
        g
    }

    pub fn ends(&self) -> (Vec2, Vec2) {
        let (s, c) = self.heading.sin_cos();
        let (p, dir) = (self.at.xy(), Vec2::new(c, s));
        (p + dir * self.fit.ahead, p - dir * self.fit.behind)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub solids: Vec<Solid>,
    cells: BTreeMap<(i32, i32), Vec<u32>>,
}

#[derive(Clone, Debug, Default)]
pub struct Around {
    pub others: Vec<Other>,
    cells: BTreeMap<(i32, i32), Vec<u32>>,
    layers: [Arc<Layer>; 2],
}

fn near_cell(p: Vec2) -> (i32, i32) {
    ((p.x / NEAR_CELL_M).floor() as i32, (p.y / NEAR_CELL_M).floor() as i32)
}

fn file(cells: &mut BTreeMap<(i32, i32), Vec<u32>>, i: usize, (lo, hi): (Vec2, Vec2)) {
    let pad = Vec2::new(crate::map::SOLID_REACH_M, crate::map::SOLID_REACH_M);
    let (a, b) = (near_cell(lo - pad), near_cell(hi + pad));
    for c in (a.1..=b.1).flat_map(|y| (a.0..=b.0).map(move |x| (x, y))) {
        cells.entry(c).or_default().push(i as u32);
    }
}

impl Layer {
    pub fn new(solids: Vec<Solid>) -> Layer {
        let mut cells = BTreeMap::new();
        for (i, s) in solids.iter().enumerate() {
            file(&mut cells, i, s.form.bounds());
        }
        Layer { solids, cells }
    }

    pub fn near(&self, p: Vec2) -> impl Iterator<Item = &Solid> {
        self.cells.get(&near_cell(p)).into_iter().flatten().map(|&i| &self.solids[i as usize])
    }
}

impl Around {
    pub fn new(others: Vec<Other>, layers: [Arc<Layer>; 2]) -> Around {
        let mut cells = BTreeMap::new();
        for (i, o) in others.iter().enumerate() {
            let reach = Vec2::new(o.fit.ahead.max(o.fit.behind) + o.fit.r, o.fit.ahead.max(o.fit.behind) + o.fit.r);
            file(&mut cells, i, (o.at.xy() - reach, o.at.xy() + reach));
        }
        Around { others, cells, layers }
    }

    pub fn with(&self, others: Vec<Other>) -> Around {
        Around::new(others, self.layers.clone())
    }

    pub fn bodies(&self, p: Vec2) -> impl Iterator<Item = &Other> {
        self.cells.get(&near_cell(p)).into_iter().flatten().map(|&i| &self.others[i as usize])
    }

    pub fn solids(&self, p: Vec2) -> impl Iterator<Item = &Solid> {
        self.layers.iter().flat_map(move |l| l.near(p))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub owner: Owner,
    pub depth: f32,
    pub n: Vec2,
    pub lo: f32,
    pub hi: f32,
    pub base: f32,
}

#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub w: &'a World3D,
    pub t: &'a Traits,
    pub shape: &'a Shape,
    pub around: &'a Around,
    pub me: u32,
    pub over: f32,
}

impl Scene<'_> {
    fn solids(&self, p: Vec2, f: &mut dyn FnMut(&Solid)) {
        let home = self.w.building_at(p).map(Owner::Building);
        self.w.map.solids_near(p, &mut |_, s| {
            if !(s.roof.is_some() && Some(s.owner) == home) {
                f(s);
            }
        });
        self.around.solids(p).for_each(f);
    }

    pub fn floor(&self, p: Vec2, z: f32, reach: f32) -> f32 {
        if let Some((df, _)) = self.w.drain_span(self.t, p, z, reach) {
            if self.w.in_drain(p, z) || df < self.w.map.ground_height(p) - 0.015 {
                return df;
            }
        }
        let mut best = self.w.floor(self.t, p, z, reach);
        let top = z + reach;
        if self.w.in_pool(self.t, p) {
            return best;
        }
        self.solids(p, &mut |s| {
            if s.stand_cm <= 0.0 || !self.stands(s.stand_cm) {
                return;
            }
            let hi = s.span(&self.w.map, p).1;
            let on_wire = matches!(s.owner, Owner::Wire(_)) && (hi - z).abs() <= 0.35 && s.form.gap(p, p).d <= 0.1;
            let cap = if on_wire { top.max(z + 0.22) } else { top };
            if (s.form.covers(p) || on_wire) && hi > best && hi <= cap {
                best = hi;
            }
        });
        best
    }

    pub fn ledges(&self, p: Vec2, z: f32) -> bool {
        if self.w.in_drain(p, z) {
            return false;
        }
        let (above, top) = (z + self.over, z + self.t.step_up_m());
        let mut any = self.w.map.kerb_edge(p).abs() < KERB_NEAR_M || self.w.buildings_near(p).any(|bi| self.w.lows[bi as usize] <= top || self.w.interior(bi).is_some() && map::point_in_polygon(p, &self.w.map.buildings[bi as usize].footprint));
        self.solids(p, &mut |s| {
            let (lo, hi) = s.span(&self.w.map, p);
            any |= s.stand_cm > 0.0 && (hi > above && hi <= top + 0.1 || s.roof.is_some() && lo <= top);
        });
        any
    }

    pub fn crowded(&self, b: &Body) -> bool {
        let x = Other { id: self.me, at: b.pos, heading: b.heading, fit: b.fit() };
        let (nose, tail) = x.ends();
        self.around.bodies(b.pos.xy()).any(|o| o.id != self.me && o.gap(nose, tail).d < x.fit.r)
    }

    fn stands(&self, width_cm: f32) -> bool {
        width_cm >= NEVER || judge(self.t, &LinkKind::FenceTop { width_cm }).allowed()
    }

    pub fn press(&self, at: Vec3, heading: f32, fit: Fit, each: &mut dyn FnMut(Contact)) {
        let (sin, cos) = heading.sin_cos();
        let (dir, xy) = (Vec2::new(cos, sin), at.xy());
        let end = |s: f32| xy + dir * s;
        let (nose, tail) = (end(fit.ahead), end(-fit.behind));
        let stride = self.over + EPS;
        let mut slopes: Option<(f32, f32)> = None;
        let mut base = |on: Vec2| {
            let s = (on - xy).dot(dir);
            let tip = |p: Vec2, far: f32| {
                let give = LEAN * far;
                let rise = self.floor(p, at.z, give) - at.z;
                let ledge = rise > 2.0 * stride && self.floor(p.lerp(xy, 0.5), at.z, give) - at.z < 0.25 * rise;
                if rise.abs() <= give + 0.1 && !ledge { rise.clamp(-give, give) / far } else { 0.0 }
            };
            let (up, down) = *slopes.get_or_insert_with(|| if fit.ahead + fit.behind < 1e-3 { (0.0, 0.0) } else { (tip(end(fit.ahead + 0.5 * fit.r), fit.ahead + 0.5 * fit.r), tip(end(-fit.behind - 0.5 * fit.r), fit.behind + 0.5 * fit.r)) });
            at.z + if s >= 0.0 { up * s } else { -down * s }
        };
        let lean = LEAN * (fit.ahead.max(fit.behind) + fit.r);
        let mut touch = |owner: Owner, g: Gap, lo: f32, hi: f32, over: f32, mid: bool| {
            let depth = fit.r - g.d;
            if depth <= 0.0 || hi <= at.z + over - lean || lo >= at.z + fit.height + lean {
                return;
            }
            let b = if !mid && (hi <= at.z + over + lean || lo >= at.z + fit.height - lean) { base(g.at) } else { at.z };
            if hi > b.max(at.z) + over && lo < b + fit.height {
                each(Contact { owner, depth, n: g.n, lo, hi, base: b });
            }
        };
        let underground = self.w.in_drain(xy, at.z);
        if !underground {
            self.solids(xy, &mut |s| {
                let g = s.form.gap(nose, tail);
                if g.d < fit.r && !(s.pass_cm > 0.0 && fit.r <= self.shape.slim + EPS && judge(self.t, &LinkKind::Squeeze { w_cm: s.pass_cm, h_cm: s.pass_cm }).allowed()) {
                    let mid = s.form.covers(xy);
                    let (lo, hi) = s.span(&self.w.map, if mid { xy } else { g.at });
                    if matches!(s.owner, Owner::Wire(_)) && self.stands(s.stand_cm) && (hi - at.z).abs() <= 0.35 {
                        return;
                    }
                    touch(s.owner, g, lo, hi, stride, mid);
                }
            });
        }
        for o in self.around.bodies(xy).filter(|o| o.id != self.me) {
            let mut g = o.gap(nose, tail);
            if g.d == -o.fit.r {
                let d = xy - o.at.xy();
                let side = if o.id > self.me { 1.0 } else { -1.0 };
                g.n = if d.len() > 1e-3 { d.norm() } else { dir.perp() * side };
            }
            touch(Owner::Body(o.id), g, o.at.z, o.at.z + o.fit.height, 0.02, true);
        }
        if underground {
            self.drain_walls(at, dir, fit, &mut base, each);
            return;
        }
        for bi in self.w.buildings_near(xy) {
            let b = &self.w.map.buildings[bi as usize];
            if self.w.let_in(self.t, bi, at) {
                self.rooms(bi, at, dir, fit, &mut base, each);
                continue;
            }
            let mut g = map::poly_gap(&b.footprint, nose, tail);
            g.d -= WALL_SKIN_M;
            if g.d < fit.r {
                let depth = fit.r - g.d;
                let on = base(g.at);
                let low = self.w.lows[bi as usize];
                let top = if low > on.max(at.z) + stride { low } else { map::roof_height(b, map::nearest_on_boundary(&b.footprint, g.at).0) };
                if top > on.max(at.z) + stride {
                    let sv = map::shed_void(b);
                    let lo = if sv > 0.0 { b.base_m + sv } else { f32::NEG_INFINITY };
                    if lo < on + fit.height {
                        each(Contact { owner: Owner::Building(bi), depth, n: g.n, lo, hi: top, base: on });
                    }
                }
            }
        }
    }

    fn sample_wall_contacts(xy: Vec2, dir: Vec2, fit: Fit, owner: Owner, base: &mut dyn FnMut(Vec2) -> f32, shut: impl Fn(Vec2, f32) -> Option<f32>, each: &mut dyn FnMut(Contact)) {
        let n = ((fit.ahead + fit.behind) / SAMPLE_M).ceil().max(1.0);
        let side = dir.perp();
        let mut test = |s: f32, l: f32| {
            let p = xy + dir * s + side * l;
            let off = if l == 0.0 { dir * s } else { side * l };
            let d = off.len().max(1e-3);
            let unit = off / d;
            let z = base(p);
            let Some(lo) = shut(p, z) else { return };
            let deep = fit.r.min(d);
            let depth = (1..ROOM_STEPS).map(|k| deep * k as f32 / ROOM_STEPS as f32).find(|&m| shut(p - unit * m, z).is_none()).unwrap_or(deep);
            each(Contact { owner, depth, n: -unit, lo, hi: NEVER, base: z });
        };
        for k in 0..=n as usize {
            let s = -fit.behind + (fit.ahead + fit.behind) * k as f32 / n;
            [-fit.r, 0.0, fit.r].into_iter().for_each(|l| test(s, l));
        }
        test(fit.ahead + fit.r, 0.0);
        test(-fit.behind - fit.r, 0.0);
    }

    fn drain_walls(&self, at: Vec3, dir: Vec2, fit: Fit, base: &mut dyn FnMut(Vec2) -> f32, each: &mut dyn FnMut(Contact)) {
        let w = self.w;
        Self::sample_wall_contacts(at.xy(), dir, fit, Owner::Drain, base, |p, z| {
            let surf = w.map.ground_height(p);
            if z >= surf - 0.06 {
                return None;
            }
            if w.drain_nodes_near(p).any(|n| {
                w.drain_node_fits(self.t, n)
                    && n.chute_span(&w.map).is_some_and(|(o, _, hw, _, _)| o.dist(p) <= hw + 0.45 && z >= surf - 0.35)
            }) {
                return None;
            }
            match w.drain_span(self.t, p, z, self.t.stride_up_m().max(0.28)) {
                Some((_, ceil)) if ceil < z + fit.height - EPS => Some(ceil),
                Some(_) => None,
                None => Some(f32::NEG_INFINITY),
            }
        }, each);
    }

    fn rooms(&self, bi: u32, at: Vec3, dir: Vec2, fit: Fit, base: &mut dyn FnMut(Vec2) -> f32, each: &mut dyn FnMut(Contact)) {
        let (w, xy) = (self.w, at.xy());
        let b = &w.map.buildings[bi as usize];
        let reach = fit.ahead.max(fit.behind) + fit.r;
        let Some(it) = w.interior(bi).map(|it| it.within(xy, reach)) else { return };
        let open = it.walls.is_empty() && it.furniture.is_empty() && map::dist_to_boundary(&b.footprint, xy) > map::OUTER_WALL_M + reach;
        if open && it.level_at(b, xy, at.z + 0.03).is_some() {
            return;
        }
        Self::sample_wall_contacts(xy, dir, fit, Owner::Building(bi), base, |p, z| {
            (map::point_in_polygon(p, &b.footprint) && w.below_roof(bi, p, z) && !it.is_free(b, p, z + 0.03, &|ps| w.passage_fits(self.t, ps)))
                .then_some(f32::NEG_INFINITY)
        }, each);
    }

    pub fn excess(&self, at: Vec3, heading: f32, fit: Fit) -> f32 {
        let mut sum = 0.0;
        self.press(at, heading, fit, &mut |c| sum += (c.depth - SLOP_M).max(0.0));
        sum
    }

    pub fn push(&self, at: Vec3, heading: f32, fit: Fit) -> Vec2 {
        let mut deepest: [Option<Contact>; 6] = [None; 6];
        self.press(at, heading, fit, &mut |c| {
            let slot = deepest.iter().position(|d| d.is_none_or(|d| d.owner == c.owner));
            if let Some(d) = slot.map(|i| &mut deepest[i]).filter(|d| d.is_none_or(|d| c.depth > d.depth)) {
                *d = Some(c);
            }
        });
        deepest.into_iter().flatten().fold(Vec2::ZERO, |v, c| v + c.n * (c.depth - 0.5 * SLOP_M).max(0.0))
    }

    pub fn wet(&self, p: Vec2) -> bool {
        self.w.is_water_or_oob(self.t, p)
    }

    pub fn wet_at(&self, p: Vec2, z: f32) -> bool {
        if !self.w.map.in_bounds(p) {
            return true;
        }
        if self.w.in_drain(p, z) || self.w.map.in_underpass(p, z).is_some() {
            return false;
        }
        self.w.is_water_or_oob(self.t, p)
    }

    pub fn too_steep(&self, p: Vec2, z: f32) -> bool {
        self.w.building_at(p).is_some_and(|bi| (z - map::roof_height(&self.w.map.buildings[bi as usize], p)).abs() <= EPS && self.w.roof_pitch_deg(bi) > ROOF_SLIDE_DEG)
    }
}

pub struct World3D {
    map: MapData,
    grid: SpatialGrid<Item>,
    segs: Vec<FenceSeg>,
    trees: Vec<TreeInfo>,
    links: Vec<RoofLink>,
    pools: Vec<(Vec<Vec2>, f32)>,
    lows: Vec<f32>,
    boxes: Vec<(Vec2, Vec2)>,
}

fn lowest_roof(b: &map::Building) -> f32 {
    let (lo, hi) = bbox(&b.footprint);
    let across = |a: f32, b: f32| (0..=((b - a) / LOW_STEP_M).ceil() as usize).map(move |k| a + k as f32 * LOW_STEP_M);
    let inside = across(lo.y, hi.y).flat_map(|y| across(lo.x, hi.x).map(move |x| Vec2::new(x, y))).filter(|p| point_in_polygon(*p, &b.footprint));
    inside.chain(b.footprint.iter().copied()).map(|p| map::roof_height(b, p)).fold(b.base_m + b.height, f32::min) - LOW_SLACK_M
}

pub use area::geom::point_in_polygon;

impl World3D {
    pub fn build(map: &MapData) -> World3D {
        let mut map = map.clone();
        map.build_index();
        let mut grid = SpatialGrid::<Item>::from_size(map.width, map.height, CELL_M);
        let mut add = |item: Item, lo: Vec2, hi: Vec2, r: f32| {
            let pad = Vec2::new(r, r);
            grid.insert_rect(lo - pad, hi + pad, item);
        };
        let mut segs = Vec::new();
        for (fi, f) in map.fences.iter().enumerate() {
            let mut s_start = 0.0;
            for pair in f.points.windows(2) {
                let d = pair[1] - pair[0];
                let len = d.len();
                if len >= 1e-3 {
                    let seg = FenceSeg { fence: fi as u32, a: pair[0], u: d / len, len, s_start };
                    let (lo, hi) = bbox(pair);
                    add(Item::Seg(segs.len() as u32), lo, hi, 0.6);
                    segs.push(seg);
                }
                s_start += len;
            }
        }
        let trees = TreeInfo::all(&map);
        for (i, t) in trees.iter().enumerate() {
            add(Item::Tree(i as u32), t.pos, t.pos, t.crown_radius_m + 0.6);
        }
        for (i, d) in map.drainpipes.iter().enumerate() {
            add(Item::Pipe(i as u32), d.pos, d.pos, 0.6);
        }
        let boxes: Vec<(Vec2, Vec2)> = map.buildings.iter().map(|b| bbox(&b.footprint)).collect();
        for (i, &(lo, hi)) in boxes.iter().enumerate() {
            add(Item::Building(i as u32), lo, hi, NEAR_BUILDING_M);
        }
        for (i, n) in map.drain_nodes.iter().enumerate() {
            let mut pts = vec![n.pos, n.chamber_pos()];
            if let Some((o, c, _, _, _)) = n.chute_span(&map) {
                pts.push(o);
                pts.push(c);
            }
            let (lo, hi) = bbox(&pts);
            add(Item::DrainNode(i as u32), lo, hi, n.radius_m + 1.0);
        }
        for (i, p) in map.drain_pipes.iter().enumerate() {
            let (a, b) = p.ends(&map.drain_nodes);
            let (lo, hi) = bbox(&[a, b]);
            add(Item::DrainPipe(i as u32), lo, hi, p.radius_m + 0.6);
        }
        let mut links = if map.roof_links.is_empty() { derive_roof_links(&map) } else { map.roof_links.clone() };
        links.extend(map::derive_canopy_links(&map));
        let mut pools: Vec<(Vec<Vec2>, f32)> = map.yard_objects.iter().filter_map(|y| match y.kind {
            map::YardKind::Pool if y.height_m <= 0.5 => Some((y.outline.clone(), map.yard_base(&y.outline) + map::WATER_RISE)),
            map::YardKind::HotTub => Some((y.outline.clone(), map.yard_base(&y.outline) + y.height_m - 0.12)),
            _ => None,
        }).collect();
        for p in map.props.iter().filter(|p| p.kind.fixture() == Some(area::FixtureKind::Fountain)) {
            pools.push((crate::map::ring_poly(p.pos, 1.8, 16), map.ground_height(p.pos) + 0.44));
        }
        let lows = map.buildings.iter().map(lowest_roof).collect();
        World3D { map, grid, segs, trees, links, pools, lows, boxes }
    }

    pub fn map(&self) -> &MapData {
        &self.map
    }

    pub fn links(&self) -> &[RoofLink] {
        &self.links
    }
    pub fn trees(&self) -> &[TreeInfo] {
        &self.trees
    }

    fn cell(&self, p: Vec2) -> &[Item] {
        &self.grid.cells[self.grid.bounds.slot(p)]
    }

    pub fn surface_height(&self, p: Vec2) -> f32 {
        map::surface_height(&self.map, p)
    }

    pub fn building_at(&self, p: Vec2) -> Option<u32> {
        self.buildings_within(p, 0.0).find(|i| self.map.buildings[*i as usize].contains(p))
    }

    fn buildings_within(&self, p: Vec2, reach: f32) -> impl Iterator<Item = u32> + '_ {
        let holds = move |(lo, hi): &(Vec2, Vec2)| p.x >= lo.x - reach && p.x <= hi.x + reach && p.y >= lo.y - reach && p.y <= hi.y + reach;
        self.cell(p).iter().filter_map(move |it| match it {
            Item::Building(i) if holds(&self.boxes[*i as usize]) => Some(*i),
            _ => None,
        })
    }

    pub fn buildings_near(&self, p: Vec2) -> impl Iterator<Item = u32> + '_ {
        self.buildings_within(p, NEAR_BUILDING_M)
    }

    fn water(&self, p: Vec2) -> Option<(f32, f32)> {
        let pond = self.map.water_at(p).map(|level| (level, level - self.map.ground_height(p)));
        pond.or_else(|| self.pools.iter().find(|y| map::point_in_polygon(p, &y.0)).map(|y| (y.1, POOL_DEEP_M)))
    }

    fn water_at(&self, t: &Traits, p: Vec2) -> Option<f32> {
        t.can(Ability::Swim).then(|| self.water(p)).flatten().map(|w| w.0)
    }

    pub fn is_water_or_oob(&self, t: &Traits, p: Vec2) -> bool {
        !self.map.in_bounds(p) || !t.can(Ability::Swim) && self.water(p).is_some()
    }

    fn in_pool(&self, t: &Traits, p: Vec2) -> bool {
        t.can(Ability::Swim) && self.pools.iter().any(|y| map::point_in_polygon(p, &y.0))
    }

    pub fn wet(&self, t: &Traits, p: Vec2) -> f32 {
        let depth = self.water(p).map_or(0.0, |w| w.1);
        (depth / (FLOAT_DEPTH * t.length_m())).clamp(0.0, 1.0)
    }

    pub fn afloat(&self, t: &Traits, p: Vec2) -> Option<f32> {
        self.water_at(t, p).filter(|_| self.wet(t, p) > AFLOAT)
    }

    pub fn bands_at(&self, p: Vec2) -> impl Iterator<Item = BandHit> + '_ {
        self.cell(p).iter().filter_map(move |it| {
            let Item::Seg(i) = it else { return None };
            let seg = self.segs[*i as usize];
            let (s, lat) = seg.local(p);
            (s >= 0.0 && s <= seg.len && lat.abs() <= BAND).then_some(BandHit { seg, s: seg.s_start + s })
        })
    }

    pub fn fence(&self, i: u32) -> &Fence {
        &self.map.fences[i as usize]
    }

    pub fn pipes_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = &Drainpipe> + '_ {
        self.cell(p).iter().filter_map(move |it| match it {
            Item::Pipe(i) if self.map.drainpipes[*i as usize].pos.dist(p) <= r => Some(&self.map.drainpipes[*i as usize]),
            _ => None,
        })
    }

    pub fn drain_nodes_near(&self, p: Vec2) -> impl Iterator<Item = &DrainNode> + '_ {
        self.cell(p).iter().filter_map(move |it| match it {
            Item::DrainNode(i) => Some(&self.map.drain_nodes[*i as usize]),
            _ => None,
        })
    }

    pub fn drain_pipes_near(&self, p: Vec2) -> impl Iterator<Item = &DrainPipe> + '_ {
        self.cell(p).iter().filter_map(move |it| match it {
            Item::DrainPipe(i) => Some(&self.map.drain_pipes[*i as usize]),
            _ => None,
        })
    }

    pub fn drain_node_fits(&self, t: &Traits, n: &DrainNode) -> bool {
        n.kind.is_entry() && judge(t, &LinkKind::Squeeze { w_cm: n.aperture_w_cm, h_cm: n.aperture_h_cm }).allowed()
    }

    pub fn drain_pipe_fits(&self, t: &Traits, p: &DrainPipe) -> bool {
        let d = p.diameter_cm();
        judge(t, &LinkKind::Squeeze { w_cm: d, h_cm: d }).allowed()
    }

    pub fn in_drain(&self, p: Vec2, z: f32) -> bool {
        if (self.map.drain_nodes.is_empty() && self.map.drain_pipes.is_empty()) || z >= self.map.ground_height(p) - 0.08 {
            return false;
        }
        self.drain_nodes_near(p).any(|n| n.contains_at(&self.map, p, z))
            || self.drain_pipes_near(p).any(|dp| dp.contains_at(&self.map.drain_nodes, p, z))
    }

    pub fn drain_span(&self, t: &Traits, p: Vec2, z: f32, reach: f32) -> Option<(f32, f32)> {
        if self.map.drain_nodes.is_empty() && self.map.drain_pipes.is_empty() {
            return None;
        }
        let surf = self.map.ground_height(p);
        let underground = z < surf - 0.08;
        let mut best: Option<(f32, f32, f32, f32)> = None;
        let mut offer = |score: f32, f: f32, c: f32| {
            let dz = (f - z).abs();
            if f <= z + reach && best.is_none_or(|(bs, bdz, _, _)| score < bs - 0.05 || (score - bs).abs() <= 0.05 && dz < bdz) {
                best = Some((score, dz, f, c));
            }
        };
        for n in self.drain_nodes_near(p) {
            if self.drain_node_fits(t, n) {
                if let Some((u, lat, f, c)) = n.chute_local(&self.map, p) {
                    let ok = if underground {
                        z >= f - reach && z <= c + 0.25
                    } else {
                        match n.kind {
                            DrainNodeKind::CurbInlet => u <= 0.55 && z <= n.surface_z + 0.06,
                            DrainNodeKind::GrateInlet => z <= n.surface_z + 0.06,
                            DrainNodeKind::CulvertPortal | DrainNodeKind::Outfall => z <= f + 0.35,
                            DrainNodeKind::Junction => false,
                        }
                    };
                    if ok {
                        let hw = (n.aperture_w_cm / 200.0).max(n.radius_m).max(0.22);
                        offer((lat.abs() / hw).min(1.0), f, c);
                    }
                }
            }
            if n.chamber_contains(p) {
                let d = n.radius_m * 200.0;
                let fits = judge(t, &LinkKind::Squeeze { w_cm: d, h_cm: d }).allowed();
                let top = n.chamber_top_z();
                let grade_portal = matches!(n.kind, DrainNodeKind::CulvertPortal | DrainNodeKind::Outfall) && z <= top + 0.1;
                if fits && (underground || grade_portal) && z >= n.invert_z - reach && z <= top + 0.15 {
                    offer(0.65, n.invert_z, top);
                }
            }
        }
        for dp in self.drain_pipes_near(p) {
            if !self.drain_pipe_fits(t, dp) {
                continue;
            }
            if let Some((_, lat, f, c)) = dp.local(&self.map.drain_nodes, p) {
                if (underground || dp.kind == DrainPipeKind::Culvert) && z >= f - reach && z <= c + 0.15 {
                    offer((lat.abs() / dp.walk_half_width().max(0.18)).min(1.0), f, c);
                }
            }
        }
        best.map(|(_, _, f, c)| (f, c))
    }

    pub fn trees_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = &TreeInfo> + '_ {
        self.cell(p).iter().filter_map(move |it| match it {
            Item::Tree(i) if self.trees[*i as usize].pos.dist(p) <= r + self.trees[*i as usize].trunk_radius_m => Some(&self.trees[*i as usize]),
            _ => None,
        })
    }

    pub fn canopies_at(&self, p: Vec2) -> impl Iterator<Item = &TreeInfo> + '_ {
        self.cell(p).iter().filter_map(move |it| match it {
            Item::Tree(i) if self.trees[*i as usize].pos.dist(p) <= self.trees[*i as usize].crown_radius_m => Some(&self.trees[*i as usize]),
            _ => None,
        })
    }

    pub fn walls_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = (u32, Vec2)> + '_ {
        self.cell(p).iter().filter_map(move |it| {
            let Item::Building(i) = it else { return None };
            let (q, d) = nearest_on_boundary(&self.map.buildings[*i as usize].footprint, p);
            (d <= r).then_some((*i, q))
        })
    }

    pub fn fences_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = (u32, Vec2)> + '_ {
        self.cell(p).iter().filter_map(move |it| {
            let Item::Seg(i) = it else { return None };
            let seg = self.segs[*i as usize];
            let (s, lat) = seg.local(p);
            (lat.abs() <= r && s >= -r && s <= seg.len + r).then(|| (seg.fence, seg.point_at(s.clamp(0.0, seg.len))))
        })
    }

    pub fn roof_pitch_deg(&self, b: u32) -> f32 {
        let b = &self.map.buildings[b as usize];
        let mut slopes: Vec<(f32, f32)> = b.roof_faces.iter().chain(&b.roof_completion).filter_map(|f| {
            let p = f.plane()?;
            let deg = p[0].hypot(p[1]).atan().to_degrees();
            let area: f32 = (0..f.vertices.len()).map(|i| {
                let (a, c) = (f.vertices[i], f.vertices[(i + 1) % f.vertices.len()]);
                a[0] * c[1] - c[0] * a[1]
            }).sum::<f32>().abs() * 0.5;
            (area > 0.05).then_some((deg, area))
        }).collect();
        if slopes.is_empty() {
            return map::pitched_roof(b).map_or(0.0, |r| r.pitch_deg());
        }
        slopes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let half = slopes.iter().map(|s| s.1).sum::<f32>() * 0.5;
        let mut acc = 0.0;
        for (deg, area) in slopes {
            acc += area;
            if acc >= half {
                return deg;
            }
        }
        0.0
    }

    pub fn interior(&self, bi: u32) -> Option<&Interior> {
        self.map.interior_of(bi as usize)
    }

    pub fn below_roof(&self, bi: u32, p: Vec2, z: f32) -> bool {
        z < self.lows[bi as usize] || z < map::roof_height(&self.map.buildings[bi as usize], p) - EPS
    }

    pub fn passage_fits(&self, t: &Traits, ps: &Passage) -> bool {
        judge(t, &LinkKind::Squeeze { w_cm: ps.gap_w_cm, h_cm: ps.gap_h_cm }).allowed()
    }

    fn let_in(&self, t: &Traits, bi: u32, at: Vec3) -> bool {
        let b = &self.map.buildings[bi as usize];
        let sv = map::shed_void(b);
        if sv > 0.0 && at.z < b.base_m + sv - 0.01 {
            return false;
        }
        let Some(it) = self.interior(bi) else { return false };
        let p = at.xy();
        b.contains(p) && self.below_roof(bi, p, at.z)
            || it.passages.iter().any(|ps| ps.kind.is_entry() && map::dist_seg(p, ps.a, ps.b) < ENTRY_NEAR_M + ps.half_width_m && at.z > ps.bottom_z - t.step_up_m() - 0.1 && at.z < ps.top_z() && self.passage_fits(t, ps))
    }

    pub fn see_through_fits(&self, t: &Traits, f: &Fence) -> bool {
        self.fence_aperture_floor(t, f, 0.0).is_some()
    }

    fn fence_aperture_floor(&self, t: &Traits, f: &Fence, z: f32) -> Option<f32> {
        f.aperture_bands().into_iter().find_map(|(floor, ceiling, width)| {
            (floor <= z + t.step_up_m() + EPS && z < ceiling && judge(t, &LinkKind::Squeeze { w_cm: width, h_cm: (ceiling - floor.max(z)) * 100.0 }).allowed()).then_some(floor)
        })
    }

    pub fn fence_climb(&self, t: &Traits, f: &Fence, z: f32) -> Verdict {
        judge(t, &LinkKind::Climb { grip: fence_grip(f.material_at(z)) }).worst(judge(t, &LinkKind::Climb { grip: fence_grip(f.material_at(f.height)) }))
    }

    pub fn opening_passable(&self, t: &Traits, o: &Opening) -> bool {
        let sill = o.bottom_cm / 100.0;
        judge(t, &LinkKind::Squeeze { w_cm: o.width_cm(), h_cm: o.height_cm() }).allowed() && sill <= t.step_up_m()
    }

    fn floor(&self, t: &Traits, p: Vec2, z: f32, reach: f32) -> f32 {
        let top = z + reach;
        let float = self.water_at(t, p).map(|level| level - FLOAT_DEPTH * t.length_m());
        if let Some(float) = float.filter(|_| self.map.water_at(p).is_none()) {
            return float;
        }
        let mut h = self.map.ground_at(p).height.max(float.unwrap_or(f32::NEG_INFINITY));
        if let Some((_, uf, _)) = self.map.in_underpass(p, z) {
            h = uf;
        }
        for bi in self.buildings_near(p) {
            let b = &self.map.buildings[bi as usize];
            if !b.contains(p) {
                continue;
            }
            let sv = map::shed_void(b);
            if sv > 0.0 && z < b.base_m + sv - 0.01 {
                continue;
            }
            let low = self.lows[bi as usize];
            let roof = if top < low { low + LOW_SLACK_M } else { map::roof_height(b, p) };
            if let Some(it) = self.interior(bi) {
                if z < roof - ROOF_THICK_M + 0.02 || it.passages.iter().any(|ps| ps.contains(p, z) && ps.top_z() >= roof - EPS) && z < roof - EPS {
                    let step = reach.max(0.05);
                    let mut floors = Vec::new();
                    it.floors_at(b, p, z, step, &|i| self.passage_fits(t, &it.passages[i]), &mut floors);
                    if let Some(f) = floors.iter().map(|f| f.0).filter(|f| *f <= z + step).max_by(f32::total_cmp) {
                        return f;
                    }
                }
            }
            if roof <= top {
                h = h.max(roof);
            }
        }
        for tr in self.canopies_at(p) {
            if tr.canopy_z() <= z + 0.05 {
                h = h.max(tr.canopy_z());
            }
            if p.dist(tr.pos) <= tr.bough_radius() && tr.bough_z() <= z + 0.05 {
                h = h.max(tr.bough_z());
            }
        }
        h
    }

    pub fn scene<'a>(&'a self, t: &'a Traits, shape: &'a Shape, around: &'a Around) -> Scene<'a> {
        Scene { w: self, t, shape, around, me: 0, over: t.stride_up_m() }
    }

    pub fn stand_height(&self, t: &Traits, p: Vec2, z: f32) -> f32 {
        let shape = Shape::of("", t);
        self.scene(t, &shape, &Around::default()).floor(p, z, t.step_up_m())
    }

    pub fn inside_wall(&self, p: Vec3) -> bool {
        if !self.map.in_bounds(p.xy()) {
            return true;
        }
        if self.in_drain(p.xy(), p.z) {
            return false;
        }
        let mut hit = p.z < self.map.ground_height(p.xy()) - EPS && self.building_at(p.xy()).is_none();
        self.map.solids_near(p.xy(), &mut |_, s| {
            let (lo, hi) = s.span(&self.map, p.xy());
            hit |= p.z >= lo && p.z < hi - EPS && s.form.covers(p.xy());
        });
        hit || self.building_at(p.xy()).is_some_and(|bi| {
            let b = &self.map.buildings[bi as usize];
            let sv = map::shed_void(b);
            !(sv > 0.0 && p.z < b.base_m + sv - EPS)
                && self.below_roof(bi, p.xy(), p.z)
                && !self.interior(bi).is_some_and(|it| it.is_free(b, p.xy(), p.z, &|_| true))
        })
    }

    pub fn top_ok(&self, t: &Traits, f: &Fence) -> bool {
        let top = f.walkable_top_cm();
        top > 0.0 && judge(t, &LinkKind::FenceTop { width_cm: top }).allowed()
    }
}
