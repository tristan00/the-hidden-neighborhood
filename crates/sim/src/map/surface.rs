use std::collections::BTreeMap;
use area::geom::bbox;
pub use area::geom::longest_edge_dir;
use area::grid::SpatialGrid;
use super::ground::{Cover, Ground, Streets, GRASS_TOP};
use super::{point_in_polygon, signed_area, Building, BuildingKind, MapData, PropKind, RoofShape, Vec2, Way, YardKind};

pub const STEP_TOP: f32 = 0.14;
pub const DECK_TOP: f32 = 0.305;
pub const DECK_SIZE: (f32, f32) = (3.5, 3.0);
pub const RAIL_MIN_WIDTH: f32 = 2.5;
pub const FENCE_TOP_HALF_WIDTH: f32 = 0.05;
pub const ROOF_EAVE_DROP: f32 = 0.05;
pub const ROOF_OVERHANG: f32 = 0.4;
pub const STEP_HALF_ALONG: f32 = 0.85;
pub const STEP_HALF_OUT: f32 = 0.4;
pub const STEP_OUT: f32 = 0.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceKind {
    Ground,
    Pavement,
    Road,
    Path,
    Rail,
    Step,
    Deck,
    FenceTop,
    Roof,
    Object,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub height: f32,
    pub kind: SurfaceKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WayKind {
    Road,
    Alley,
    Path,
    Rail,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Feature {
    Seg { kind: WayKind, way: u32, seg: u32 },
    Corner(u32),
    Head(u32),
    Crossing(u32),
    Area(u32),
    Deck(u32),
    Building(u32),
    Yard(u32),
}

fn raised(k: YardKind) -> bool {
    matches!(k, YardKind::Deck | YardKind::Porch | YardKind::Steps)
}

fn laid(k: YardKind) -> bool {
    matches!(k, YardKind::Patio | YardKind::Driveway | YardKind::GardenBed)
}

pub fn vary(x: f32, y: f32, salt: u32) -> u32 {
    let mut h = (x * 7.3) as i32 as u32 ^ ((y * 13.1) as i32 as u32).rotate_left(11) ^ salt.wrapping_mul(0x9E37_79B9);
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^ (h >> 13)
}

pub fn prop_yaw(pos: Vec2) -> f32 {
    ((vary(pos.x, pos.y, 5) % 1000) as f32 / 1000.0) * std::f32::consts::TAU
}

pub fn dist_to_way(p: Vec2, way: &Way) -> f32 {
    area::geom::dist_to_line(p, &way.points)
}

pub fn outset(poly: &[Vec2], d: f32) -> Vec<Vec2> {
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let n = poly.len();
    let edge_normal = |a: Vec2, b: Vec2| {
        let u = (b - a).norm();
        Vec2::new(u.y * s, -u.x * s)
    };
    (0..n)
        .map(|i| {
            let (p, prev, next) = (poly[i], poly[(i + n - 1) % n], poly[(i + 1) % n]);
            let m = edge_normal(prev, p) + edge_normal(p, next);
            let l = m.len();
            if l < 1e-4 { p } else { p + m * (d / l) }
        })
        .collect()
}

pub fn is_rectangle(poly: &[Vec2]) -> bool {
    poly.len() == 4
        && (0..4).all(|i| {
            let (u, v) = (poly[(i + 1) % 4] - poly[i], poly[(i + 2) % 4] - poly[(i + 1) % 4]);
            let l = (u.len_sq() * v.len_sq()).sqrt().max(1e-6);
            (u.dot(v) / l).abs() < 0.12
        })
}

pub(super) struct Frame {
    a: Vec2,
    pub ux: f32,
    pub uy: f32,
    pub len: f32,
}

impl Frame {
    pub fn new(a: Vec2, b: Vec2) -> Option<Frame> {
        let d = b - a;
        let len = d.len();
        (len >= 1e-3).then(|| Frame { a, ux: d.x / len, uy: d.y / len, len })
    }
    pub fn at(&self, s: f32) -> Vec2 {
        self.a + Vec2::new(self.ux, self.uy) * s
    }
    pub fn local(&self, p: Vec2) -> (f32, f32) {
        let d = p - self.a;
        (d.x * self.ux + d.y * self.uy, -d.x * self.uy + d.y * self.ux)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoofForm {
    Gable,
    Hip,
    Skillion,
    HalfHip,
    Mansard,
    Gambrel,
    Pyramid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchedRoof {
    pub corners: [Vec2; 4],
    pub eave: f32,
    pub ridge: f32,
    pub form: RoofForm,
}

impl PitchedRoof {
    pub fn ridge_ends(&self) -> (Vec2, Vec2) {
        match self.form {
            RoofForm::Skillion => (self.corners[3], self.corners[2]),
            _ => (self.corners[0].lerp(self.corners[3], 0.5), self.corners[1].lerp(self.corners[2], 0.5)),
        }
    }

    pub fn half_span(&self) -> f32 {
        self.corners[0].dist(self.corners[3]) * 0.5
    }

    pub fn hip_ridge(&self) -> (Vec2, Vec2) {
        let (r0, r1) = (self.corners[0].lerp(self.corners[3], 0.5), self.corners[1].lerp(self.corners[2], 0.5));
        let len = r0.dist(r1).max(1e-6);
        let run = match self.form {
            RoofForm::Pyramid => 0.5,
            RoofForm::HalfHip => (self.half_span() * 0.5).min(len * 0.5) / len,
            _ => self.half_span().min(len * 0.5) / len,
        };
        (r0.lerp(r1, run), r0.lerp(r1, 1.0 - run))
    }

    pub fn faces(&self) -> Vec<Vec<Vec2>> {
        let c = self.corners;
        let (r0, r1) = self.ridge_ends();
        let (h0, h1) = self.hip_ridge();
        let hip = |q: [Vec2; 4]| vec![vec![q[0], q[1], h1, h0], vec![h0, h1, q[2], q[3]], vec![q[3], q[0], h0], vec![q[1], q[2], h1]];
        match self.form {
            RoofForm::Gable => vec![vec![c[0], c[1], r1, r0], vec![r0, r1, c[2], c[3]]],
            RoofForm::Gambrel => {
                let q = [c[0].lerp(r0, 0.3), c[1].lerp(r1, 0.3), c[2].lerp(r1, 0.3), c[3].lerp(r0, 0.3)];
                vec![vec![c[0], c[1], q[1], q[0]], vec![q[0], q[1], r1, r0], vec![r0, r1, q[2], q[3]], vec![q[3], q[2], c[2], c[3]]]
            }
            RoofForm::Hip => hip(c),
            RoofForm::Skillion => vec![c.to_vec()],
            RoofForm::Pyramid => (0..4).map(|i| vec![c[i], c[(i + 1) % 4], h0]).collect(),
            RoofForm::HalfHip => {
                let (a, b, d, e) = (c[0].lerp(c[3], 0.25), c[0].lerp(c[3], 0.75), c[1].lerp(c[2], 0.25), c[1].lerp(c[2], 0.75));
                vec![vec![c[0], c[1], d, h1, h0, a], vec![b, h0, h1, e, c[2], c[3]], vec![a, b, h0], vec![e, d, h1]]
            }
            RoofForm::Mansard => {
                let q = [c[0].lerp(h0, 0.3), c[1].lerp(h1, 0.3), c[2].lerp(h1, 0.3), c[3].lerp(h0, 0.3)];
                let mut faces: Vec<_> = (0..4).map(|i| vec![c[i], c[(i + 1) % 4], q[(i + 1) % 4], q[i]]).collect();
                faces.extend(hip(q));
                faces
            }
        }
    }

    pub fn height_at(&self, p: Vec2) -> f32 {
        let (r0, r1) = (self.corners[0].lerp(self.corners[3], 0.5), self.corners[1].lerp(self.corners[2], 0.5));
        let Some(f) = Frame::new(r0, r1) else { return self.eave };
        let half = self.half_span().max(1e-3);
        let (s, lat) = f.local(p);
        let frac = match self.form {
            RoofForm::Gable | RoofForm::Gambrel => 1.0 - lat.abs() / half,
            RoofForm::Hip | RoofForm::Mansard => (1.0 - lat.abs() / half).min(s.min(f.len - s) / half.min(f.len * 0.5).max(1e-3)),
            RoofForm::HalfHip => (1.0 - lat.abs() / half).min(0.5 + 0.5 * s.min(f.len - s) / (half * 0.5).min(f.len * 0.5).max(1e-3)),
            RoofForm::Pyramid => (1.0 - lat.abs() / half).min(2.0 * s.min(f.len - s) / f.len),
            RoofForm::Skillion => 0.5 * (1.0 - if f.local(self.corners[0]).1 >= 0.0 { 1.0 } else { -1.0 } * lat / half),
        };
        let frac = if matches!(self.form, RoofForm::Mansard | RoofForm::Gambrel) {
            if frac < 0.3 { frac * 2.5 } else { 0.75 + (frac - 0.3) * (0.25 / 0.7) }
        } else { frac };
        self.eave + (self.ridge - self.eave) * frac.clamp(0.0, 1.0)
    }

    pub fn pitch_deg(&self) -> f32 {
        let run = match self.form {
            RoofForm::Skillion => 2.0 * self.half_span(),
            RoofForm::Mansard | RoofForm::Gambrel => self.half_span() / 2.5,
            _ => self.half_span(),
        };
        ((self.ridge - self.eave) / run.max(1e-3)).atan().to_degrees()
    }
}

fn oriented_rect(poly: &[Vec2], u: Vec2, grow: f32) -> [Vec2; 4] {
    let v = u.perp();
    let (mut s0, mut s1, mut t0, mut t1) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
    for &q in poly {
        let (s, t) = (q.dot(u), q.dot(v));
        (s0, s1, t0, t1) = (s0.min(s), s1.max(s), t0.min(t), t1.max(t));
    }
    let (s0, s1, t0, t1) = (s0 - grow, s1 + grow, t0 - grow, t1 + grow);
    [u * s0 + v * t0, u * s1 + v * t0, u * s1 + v * t1, u * s0 + v * t1]
}

pub fn pitched_roof(b: &Building) -> Option<PitchedRoof> {
    if !b.roof_faces.is_empty() { return None }
    let form = match b.roof.shape {
        RoofShape::Flat => return None,
        RoofShape::Gabled => RoofForm::Gable,
        RoofShape::Hipped | RoofShape::Complex => RoofForm::Hip,
        RoofShape::Skillion => RoofForm::Skillion,
        RoofShape::HalfHip => RoofForm::HalfHip,
        RoofShape::Mansard => RoofForm::Mansard,
        RoofShape::Gambrel => RoofForm::Gambrel,
        RoofShape::Pyramid => RoofForm::Pyramid,
        RoofShape::Auto if b.kind == BuildingKind::House && b.footprint.len() >= 3 && !is_rectangle(&b.footprint) => RoofForm::Gable,
        RoofShape::Auto => {
            if !matches!(b.kind, BuildingKind::House | BuildingKind::Garage | BuildingKind::Shed | BuildingKind::Restaurant) || !is_rectangle(&b.footprint) {
                return None;
            }
            let mut p = outset(&b.footprint, ROOF_OVERHANG);
            if p[1].dist(p[2]) > p[0].dist(p[1]) {
                p.rotate_left(1);
            }
            let short = p[1].dist(p[2]);
            let rise = if b.roof.rise_m > 0.0 { b.roof.rise_m } else { (short * 0.28).clamp(0.8, 2.2) };
            return Some(PitchedRoof { corners: [p[0], p[1], p[2], p[3]], eave: b.base_m + b.height - ROOF_EAVE_DROP, ridge: b.base_m + b.height + rise, form: RoofForm::Gable });
        }
    };
    if b.footprint.len() < 3 {
        return None;
    }
    let u = if b.roof.ridge_dir.len() > 1e-3 { b.roof.ridge_dir.norm() } else { longest_edge_dir(&b.footprint) };
    let corners = oriented_rect(&b.footprint, u, ROOF_OVERHANG);
    let short = corners[1].dist(corners[2]);
    let rise = if b.roof.rise_m > 0.0 {
        b.roof.rise_m
    } else if form == RoofForm::Skillion {
        (short * 0.15).clamp(0.4, 1.5)
    } else {
        (short * 0.28).clamp(0.8, 2.2)
    };
    Some(PitchedRoof { corners, eave: b.base_m + b.height - ROOF_EAVE_DROP, ridge: b.base_m + b.height + rise, form })
}

pub fn roof_height(b: &Building, p: Vec2) -> f32 {
    b.roof_faces.iter().filter_map(|f| f.height_at(p)).max_by(f32::total_cmp).map(|z| b.base_m + z)
        .or_else(|| b.roof_completion.iter().filter_map(|f| f.height_at(p)).max_by(f32::total_cmp).map(|z| b.base_m + z))
        .unwrap_or_else(|| pitched_roof(b).map_or(b.base_m + b.height, |r| r.height_at(p)))
}

#[derive(Clone, Copy, Debug)]
pub struct Door {
    pub edge: usize,
    pub at: Vec2,
    pub along: Vec2,
    pub out: Vec2,
    pub wall_len: f32,
}

impl Door {
    pub fn step_centre(&self) -> Vec2 {
        self.at + self.out * STEP_OUT
    }

    pub fn on_step(&self, p: Vec2) -> bool {
        let d = p - self.step_centre();
        d.dot(self.along).abs() <= STEP_HALF_ALONG && d.dot(self.out).abs() <= STEP_HALF_OUT
    }
}

pub fn door_of(b: &Building, roads: &[Way]) -> Option<Door> {
    let (poly, kind, n) = (&b.footprint, b.kind, b.footprint.len());
    if n < 3 || kind == BuildingKind::Shed {
        return None;
    }
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let big_store = matches!(kind, BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::Other) && signed_area(poly).abs() >= 800.0;
    let aisles: Vec<&Way> = if big_store {
        roads.iter().filter(|w| w.service && poly.iter().any(|p| dist_to_way(*p, w) <= 40.0)).collect()
    } else {
        Vec::new()
    };
    let score = |i: usize| {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let (m, len) = (a.lerp(b, 0.5), a.dist(b));
        if roads.is_empty() {
            len
        } else if len < 2.5 || (!aisles.is_empty() && len < 10.0) {
            -1e6
        } else if !aisles.is_empty() {
            let u = (b - a) / len;
            let nrm = Vec2::new(u.y * s, -u.x * s);
            let mut front = 0.0f32;
            for w in &aisles {
                for seg in w.points.windows(2) {
                    let sl = seg[0].dist(seg[1]);
                    let k = (sl / 2.0).ceil().max(1.0) as usize;
                    for j in 0..k {
                        let d = seg[0].lerp(seg[1], (j as f32 + 0.5) / k as f32) - m;
                        let (ahead, along) = (d.dot(nrm), d.dot(u));
                        if ahead > 0.0 && ahead <= 45.0 && along.abs() <= len * 0.5 + 10.0 {
                            front += sl / k as f32;
                        }
                    }
                }
            }
            front + len * 0.01
        } else {
            -roads.iter().map(|w| dist_to_way(m, w)).fold(f32::MAX, f32::min)
        }
    };
    let chosen = b.entrance.map(|e| e as usize).filter(|&e| e < n && poly[e].dist(poly[(e + 1) % n]) >= 1.0);
    let edge = chosen.unwrap_or_else(|| (0..n).max_by(|&i, &j| score(i).partial_cmp(&score(j)).unwrap()).unwrap_or(0));
    let placed = b.entrance_t.filter(|_| chosen.is_some());
    let (a, b) = (poly[edge], poly[(edge + 1) % n]);
    let len = a.dist(b);
    if len < if chosen.is_some() { 1.0 } else { 2.4 } {
        return None;
    }
    let u = (b - a) / len;
    let t = if let Some(t) = placed {
        t
    } else if (4.0..7.5).contains(&len) && matches!(kind, BuildingKind::House | BuildingKind::Terrace) {
        let m = a.lerp(b, 0.5);
        if ((m.x * 0.37).floor() as i64 + (m.y * 0.37).floor() as i64).rem_euclid(2) == 0 { 0.24 } else { 0.76 }
    } else {
        0.5
    };
    Some(Door { edge, at: a.lerp(b, t), along: u, out: Vec2::new(u.y * s, -u.x * s), wall_len: len })
}

impl MapData {
    pub fn bridge_height(&self, way: &Way, along: f32) -> f32 {
        let Some((first, last)) = way.points.first().zip(way.points.last()) else { return 0.0; };
        let total = way.along_to(way.points.len().saturating_sub(1));
        let t = (along / total.max(0.001)).clamp(0.0, 1.0);
        let bank = self.ground_height(*first) * (1.0 - t) + self.ground_height(*last) * t;
        let ramp = (total / 3.0).clamp(0.001, 8.0);
        let up = (along / ramp).clamp(0.0, 1.0).min(((total - along) / ramp).clamp(0.0, 1.0));
        let deck = way.deck_elevation_m.zip(self.terrain.as_ref()).map_or(bank + 0.15, |(z, terrain)| z - terrain.reference_m);
        bank * (1.0 - up) + deck * up
    }

    pub fn walking_snapshot(&self) -> Self {
        let mut map = Self {
            width: self.width, height: self.height, terrain: self.terrain.clone(), roads: self.roads.clone(), alleys: self.alleys.clone(), paths: self.paths.clone(), railways: self.railways.clone(),
            yard_objects: self.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::Patio | YardKind::Driveway | YardKind::Deck | YardKind::Porch | YardKind::Steps)).cloned().chain((0..self.buildings.len()).flat_map(|bi| super::porch_floors(self, bi))).collect(),
            buildings: self.buildings.iter().map(|b| {
                let mut wall = Building::new(b.kind, b.footprint.clone(), b.height);
                wall.holes = b.holes.clone();
                wall.base_m = b.base_m;
                wall.entrance = b.entrance;
                wall.entrance_t = b.entrance_t;
                wall
            }).collect(),
            props: self.props.iter().filter(|p| p.kind == PropKind::Deck).cloned().collect(),
            crossings: self.crossings.clone(), kerbs: self.kerbs.clone(), walls: self.walls.clone(),
            areas: self.areas.iter().filter(|a| a.kind.street() || matches!(a.kind, super::AreaKind::Paved | super::AreaKind::CarPark | super::AreaKind::Playground)).cloned().collect(),
            kerb_m: self.kerb_m,
            ..Self::default()
        };
        map.build_index();
        map
    }

    fn stand(&self, p: Vec2) -> (Surface, Ground) {
        let g = self.footing(p);
        let kind = match g.cover {
            c if c.carriageway() => SurfaceKind::Road,
            Cover::Sidewalk | Cover::Footway | Cover::Drive | Cover::Patio | Cover::Paved | Cover::Playground => SurfaceKind::Pavement,
            Cover::Path => SurfaceKind::Path,
            Cover::Stair => SurfaceKind::Step,
            Cover::Rail => SurfaceKind::Rail,
            _ => SurfaceKind::Ground,
        };
        (Surface { height: self.terrain_height(p) + g.lift, kind }, g)
    }

    pub fn walking_surface(&self, p: Vec2) -> (Surface, u32) {
        let (mut best, g) = self.stand(p);
        let mut support = if best.kind == SurfaceKind::Ground { 0 } else { 1 + g.of * 32 + g.cover as u32 };
        self.each_feature(p, &mut |ft| {
            let id = match ft {
                Feature::Building(i) => {
                    let b = &self.buildings[i as usize];
                    if b.base_m + STEP_TOP > best.height && self.door_cached(i as usize).is_some_and(|d| d.on_step(p)) && !b.contains(p) {
                        best = Surface { height: b.base_m + STEP_TOP, kind: SurfaceKind::Step };
                        support = 0x200000 + i;
                    }
                    return;
                }
                Feature::Seg { .. } => 0x400000,
                Feature::Yard(i) if raised(self.yard_objects[i as usize].kind) => 0x100000 + i,
                Feature::Deck(i) => 0x300000 + i,
                _ => return,
            };
            if self.raise(&mut best, ft, p) { support = id; }
        });
        (best, support)
    }

    pub fn walking_height(&self, p: Vec2) -> f32 { self.walking_surface(p).0.height }

    pub fn ways(&self, kind: WayKind) -> &[Way] {
        match kind {
            WayKind::Road => &self.roads,
            WayKind::Alley => &self.alleys,
            WayKind::Path => &self.paths,
            WayKind::Rail => &self.railways,
        }
    }

    pub fn buildings_near(&self, p: Vec2, f: &mut dyn FnMut(usize)) {
        self.each_feature(p, &mut |ft| {
            if let Feature::Building(i) = ft {
                f(i as usize);
            }
        });
    }

    pub(super) fn streets(&self) -> &Streets {
        static NONE: Streets = Streets { corners: Vec::new(), heads: Vec::new() };
        self.index.surface_grid(self).map_or(&NONE, |g| &g.streets)
    }

    pub(super) fn near_street(&self, p: Vec2) -> bool {
        self.index.surface_grid(self).is_none_or(|g| g.streeted[g.grid.bounds.slot(p)])
    }

    pub fn wall_at(&self, p: Vec2) -> Option<(Vec2, Vec2)> {
        if self.walls.is_empty() { return None }
        self.index.surface_grid(self)?.walls.get(&self.terrain.as_ref()?.cell(p)).copied()
    }

    pub(super) fn each_feature(&self, p: Vec2, f: &mut dyn FnMut(Feature)) {
        if let Some(g) = self.index.surface_grid(self) {
            g.grid.cells[g.grid.bounds.slot(p)].iter().for_each(|&ft| f(ft));
            return;
        }
        self.all_features(self.streets(), &mut |_, ft| f(ft));
    }

    fn all_features(&self, streets: &Streets, f: &mut dyn FnMut((Vec2, Vec2), Feature)) {
        let bb = |pts: &[Vec2], r: f32| {
            let (lo, hi) = bbox(pts);
            let pad = Vec2::new(r, r);
            (lo - pad, hi + pad)
        };
        for kind in [WayKind::Road, WayKind::Alley, WayKind::Path, WayKind::Rail] {
            for (wi, w) in self.ways(kind).iter().enumerate() {
                let reach = match kind {
                    WayKind::Road | WayKind::Alley => w.outer_half() + 2.0,
                    WayKind::Path => w.width * 0.5 + 1.0,
                    WayKind::Rail => w.width.max(RAIL_MIN_WIDTH) * 0.5 + 0.5,
                };
                for si in 0..w.points.len().saturating_sub(1) {
                    f(bb(&w.points[si..si + 2], reach), Feature::Seg { kind, way: wi as u32, seg: si as u32 });
                }
            }
        }
        for (i, k) in streets.corners.iter().enumerate() { f(bb(&k.bounds(), 0.0), Feature::Corner(i as u32)); }
        for (i, k) in streets.heads.iter().enumerate() { f(bb(&[k.at], k.reach() + 2.0), Feature::Head(i as u32)); }
        for (i, x) in self.crossings.iter().enumerate() { f(bb(&[x.at], x.width * 0.5 + 4.0), Feature::Crossing(i as u32)); }
        for (i, a) in self.areas.iter().enumerate() { f(bb(&a.polygon, super::ground::BANK_M + 0.3), Feature::Area(i as u32)); }
        for (pi, pr) in self.props.iter().enumerate().filter(|(_, p)| p.kind == PropKind::Deck) {
            f(bb(&[pr.pos], 2.5), Feature::Deck(pi as u32));
        }
        for (bi, b) in self.buildings.iter().enumerate() {
            f(bb(&b.footprint, STEP_OUT + STEP_HALF_OUT + STEP_HALF_ALONG + 0.5), Feature::Building(bi as u32));
        }
        for (yi, y) in self.yard_objects.iter().enumerate() {
            if raised(y.kind) || laid(y.kind) {
                f(bb(&y.outline, 0.6), Feature::Yard(yi as u32));
            }
        }
    }

    pub(super) fn door_cached(&self, bi: usize) -> Option<Door> {
        match self.index.surface_grid(self) {
            Some(g) => g.doors[bi],
            None => door_of(&self.buildings[bi], &self.roads),
        }
    }

    fn top(&self, ft: Feature, p: Vec2) -> Option<Surface> {
        let turned = |pos: Vec2, (l, w): (f32, f32)| {
            let d = p - pos;
            if d.len() > 0.5 * l.hypot(w) { return false }
            let yaw = self.facing_of(pos).map_or_else(|| prop_yaw(pos), |f| f.x.atan2(-f.y));
            (d.x * yaw.cos() + d.y * yaw.sin()).abs() <= l * 0.5 && (d.x * yaw.sin() - d.y * yaw.cos()).abs() <= w * 0.5
        };
        let (height, kind) = match ft {
            Feature::Seg { kind, way, seg } => {
                let w = &self.ways(kind)[way as usize];
                let f = Frame::new(w.points[seg as usize], w.points[seg as usize + 1]).filter(|_| w.is_bridge())?;
                let (s, lat) = f.local(p);
                if !(0.0..=f.len).contains(&s) || lat.abs() > w.width * 0.5 + 0.1 { return None }
                (self.bridge_height(w, w.along_to(seg as usize) + s), SurfaceKind::Deck)
            }
            Feature::Deck(pi) => {
                let pos = self.props[pi as usize].pos;
                if !turned(pos, DECK_SIZE) { return None }
                (self.ground_height(pos) + DECK_TOP, SurfaceKind::Deck)
            }
            Feature::Yard(yi) => {
                let y = &self.yard_objects[yi as usize];
                if !raised(y.kind) || !point_in_polygon(p, &y.outline) { return None }
                match y.kind {
                    YardKind::Steps => (self.step_height(y, p), SurfaceKind::Step),
                    kind => (self.yard_base(&y.outline) + y.height_m, if kind == YardKind::Deck { SurfaceKind::Deck } else { SurfaceKind::Object }),
                }
            }
            Feature::Building(_) | Feature::Corner(_) | Feature::Head(_) | Feature::Crossing(_) | Feature::Area(_) => return None,
        };
        Some(Surface { height, kind })
    }

    fn raise(&self, best: &mut Surface, ft: Feature, p: Vec2) -> bool {
        let top = self.top(ft, p).filter(|s| s.height > best.height);
        if let Some(s) = top { *best = s; }
        top.is_some()
    }

    pub fn thing_base(&self, t: &crate::humans::Thing) -> f32 {
        let mut best = self.stand(t.pos).0;
        self.each_feature(t.pos, &mut |ft| {
            if matches!(ft, Feature::Seg { .. } | Feature::Deck(_)) || matches!(ft, Feature::Yard(i) if matches!(self.yard_objects[i as usize].kind, YardKind::Deck | YardKind::Steps)) {
                self.raise(&mut best, ft, t.pos);
            }
        });
        best.height
    }

    pub fn step_base(&self, steps: &super::YardObject) -> f32 {
        let p = if steps.outline.len() >= 2 { steps.outline[0].lerp(steps.outline[1], 0.5) } else { Vec2::ZERO };
        self.ground_height(p) + GRASS_TOP
    }

    pub fn step_height(&self, steps: &super::YardObject, p: Vec2) -> f32 {
        let base = self.step_base(steps);
        if steps.outline.len() != 4 { return base }
        let (lo, hi) = (steps.outline[0].lerp(steps.outline[1], 0.5), steps.outline[3].lerp(steps.outline[2], 0.5));
        let d = hi - lo;
        let t = ((p - lo).dot(d) / d.len_sq().max(1e-6)).clamp(0.0, 1.0);
        base + (t * steps.step_count() as f32).ceil() / steps.step_count() as f32 * steps.height_m
    }

    pub fn ground_at(&self, p: Vec2) -> Surface {
        self.stand(p).0
    }

    pub fn surface_at(&self, p: Vec2) -> Surface {
        let mut best = self.walking_surface(p).0;
        let mut raise = |height: f32, kind: SurfaceKind| {
            if height > best.height {
                best = Surface { height, kind };
            }
        };
        self.solids_near(p, &mut |_, s| {
            if s.stand_cm > 0.0 && s.form.covers(p) {
                raise(s.span(self, p).1, if matches!(s.owner, super::Owner::Fence(_)) { SurfaceKind::FenceTop } else { SurfaceKind::Object });
            }
        });
        self.buildings_near(p, &mut |bi| {
            let b = &self.buildings[bi];
            if b.contains(p) {
                raise(roof_height(b, p), SurfaceKind::Roof);
            }
        });
        best
    }

    pub fn surface_height(&self, p: Vec2) -> f32 {
        self.surface_at(p).height
    }
}

pub fn surface_height(map: &MapData, p: Vec2) -> f32 {
    map.surface_height(p)
}

#[derive(Debug)]
pub(super) struct SurfaceGrid {
    grid: SpatialGrid<Feature>,
    streeted: Vec<bool>,
    streets: Streets,
    pub(super) doors: Vec<Option<Door>>,
    walls: BTreeMap<(i32, i32), (Vec2, Vec2)>,
}

impl SurfaceGrid {
    pub(super) fn build(map: &MapData, cell_m: f32) -> SurfaceGrid {
        let mut grid = SpatialGrid::from_size(map.width, map.height, cell_m);
        let streets = Streets::build(map);
        map.all_features(&streets, &mut |(lo, hi), ft| grid.insert_rect(lo, hi, ft));
        let doors = map.buildings.iter().map(|b| door_of(b, &map.roads)).collect();
        let streeted = grid.cells.iter().map(|c| c.iter().any(|f| matches!(f, Feature::Seg { kind: WayKind::Road | WayKind::Alley, .. } | Feature::Head(_)) || matches!(f, Feature::Area(i) if map.areas[*i as usize].kind.carriage()))).collect();
        let mut walls = BTreeMap::new();
        if let Some(t) = &map.terrain {
            for (a, b) in map.walls.iter().flat_map(|w| w.windows(2)).map(|s| (s[0], s[1])) {
                let n = (a.dist(b) / (t.spacing_m * 0.2)).ceil().max(1.0) as usize;
                for k in 0..=n { walls.entry(t.cell(a.lerp(b, k as f32 / n as f32))).or_insert((a, b)); }
            }
        }
        SurfaceGrid { grid, streeted, streets, doors, walls }
    }
}

const SOLID_CELL_M: f32 = 2.0;
pub const SOLID_REACH_M: f32 = 0.8;

#[derive(Debug)]
pub(super) struct SolidGrid {
    grid: SpatialGrid<u32>,
    solids: Vec<super::Solid>,
}

impl SolidGrid {
    pub(super) fn build(map: &MapData) -> SolidGrid {
        let solids = map.solids();
        let mut grid = SpatialGrid::from_size(map.width, map.height, SOLID_CELL_M);
        let pad = Vec2::new(SOLID_REACH_M, SOLID_REACH_M);
        for (i, s) in solids.iter().enumerate() {
            let (lo, hi) = s.form.bounds();
            grid.insert_rect(lo - pad, hi + pad, i as u32);
        }
        SolidGrid { grid, solids }
    }
}

impl MapData {
    pub fn solids_near(&self, p: Vec2, f: &mut dyn FnMut(u32, &super::Solid)) {
        match self.index.solid_grid(self) {
            Some(g) => g.grid.cells[g.grid.bounds.slot(p)].iter().for_each(|&i| f(i, &g.solids[i as usize])),
            None => self.solids().iter().enumerate().for_each(|(i, s)| f(i as u32, s)),
        }
    }
}
