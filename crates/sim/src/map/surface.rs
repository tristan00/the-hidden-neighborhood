
use super::{point_in_polygon, Building, BuildingKind, MapData, PropKind, RoofShape, Vec2, Way, YardKind};

pub const GRASS_TOP: f32 = 0.016;
pub const PAVEMENT_TOP: f32 = 0.02;
pub const PATH_EDGE_TOP: f32 = 0.03;
pub const PATH_TOP: f32 = 0.035;
pub const ASPHALT_TOP: f32 = 0.04;
pub const RAIL_TOP: f32 = 0.04;
pub const KERB_TOP: f32 = 0.14;
pub const KERB_HALF_WIDTH: f32 = 0.09;
pub const STEP_TOP: f32 = 0.14;
pub const DECK_TOP: f32 = 0.305;
pub const DECK_SIZE: (f32, f32) = (3.5, 3.0);
pub const PAVEMENT_EXTRA: f32 = 3.6;
pub const PATH_EDGE_EXTRA: f32 = 0.3;
pub const RAIL_MIN_WIDTH: f32 = 2.5;
pub const FENCE_TOP_HALF_WIDTH: f32 = 0.05;
pub const ROOF_EAVE_DROP: f32 = 0.05;
pub const ROOF_OVERHANG: f32 = 0.4;
pub const STEP_HALF_ALONG: f32 = 0.85;
pub const STEP_HALF_OUT: f32 = 0.4;
pub const STEP_OUT: f32 = 0.4;

const KERB_CELL: f32 = 0.25;
const KERB_CUT_MARGIN: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceKind {
    Ground,
    Pavement,
    Road,
    Path,
    Rail,
    Kerb,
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
    Joint { kind: WayKind, way: u32, vtx: u32 },
    Fence { fence: u32, seg: u32 },
    Deck(u32),
    Prop(u32),
    Building(u32),
    Yard(u32),
    Thing(u32),
}

pub fn yard_is_surface(k: YardKind) -> bool {
    !matches!(k, YardKind::Pool | YardKind::PlaySet)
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

pub fn signed_area(poly: &[Vec2]) -> f32 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        a += p.x * q.y - q.x * p.y;
    }
    a * 0.5
}

pub fn dist_to_way(p: Vec2, way: &Way) -> f32 {
    way.points
        .windows(2)
        .map(|s| {
            let (a, b) = (s[0], s[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let l2 = dx * dx + dy * dy;
            let t = if l2 < 1e-6 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
            ((p.x - (a.x + dx * t)).powi(2) + (p.y - (a.y + dy * t)).powi(2)).sqrt()
        })
        .fold(f32::MAX, f32::min)
}

pub fn outset(poly: &[Vec2], d: f32) -> Vec<Vec2> {
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let n = poly.len();
    let edge_normal = |a: Vec2, b: Vec2| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
        (dy / l * s, -dx / l * s)
    };
    (0..n)
        .map(|i| {
            let (p, prev, next) = (poly[i], poly[(i + n - 1) % n], poly[(i + 1) % n]);
            let (a, b) = (edge_normal(prev, p), edge_normal(p, next));
            let (mx, my) = (a.0 + b.0, a.1 + b.1);
            let l = (mx * mx + my * my).sqrt();
            if l < 1e-4 {
                p
            } else {
                Vec2::new(p.x + mx / l * d, p.y + my / l * d)
            }
        })
        .collect()
}

pub fn is_rectangle(poly: &[Vec2]) -> bool {
    if poly.len() != 4 {
        return false;
    }
    (0..4).all(|i| {
        let (a, b, c) = (poly[i], poly[(i + 1) % 4], poly[(i + 2) % 4]);
        let (u, v) = ((b.x - a.x, b.y - a.y), (c.x - b.x, c.y - b.y));
        let l = ((u.0 * u.0 + u.1 * u.1) * (v.0 * v.0 + v.1 * v.1)).sqrt().max(1e-6);
        ((u.0 * v.0 + u.1 * v.1) / l).abs() < 0.12
    })
}

fn lerp2(a: Vec2, b: Vec2, t: f32) -> Vec2 {
    Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn len2(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

struct Frame {
    a: Vec2,
    ux: f32,
    uy: f32,
    len: f32,
}

impl Frame {
    fn new(a: Vec2, b: Vec2) -> Option<Frame> {
        let len = len2(a, b);
        (len >= 1e-3).then(|| Frame { a, ux: (b.x - a.x) / len, uy: (b.y - a.y) / len, len })
    }
    fn local(&self, p: Vec2) -> (f32, f32) {
        let (dx, dy) = (p.x - self.a.x, p.y - self.a.y);
        (dx * self.ux + dy * self.uy, -dx * self.uy + dy * self.ux)
    }
    fn at(&self, s: f32, lat: f32) -> Vec2 {
        Vec2::new(self.a.x + self.ux * s - self.uy * lat, self.a.y + self.uy * s + self.ux * lat)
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

#[derive(Clone, Copy, Debug)]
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
            _ => (lerp2(self.corners[0], self.corners[3], 0.5), lerp2(self.corners[1], self.corners[2], 0.5)),
        }
    }

    pub fn half_span(&self) -> f32 {
        len2(self.corners[0], self.corners[3]) * 0.5
    }

    pub fn hip_ridge(&self) -> (Vec2, Vec2) {
        let (r0, r1) = (lerp2(self.corners[0], self.corners[3], 0.5), lerp2(self.corners[1], self.corners[2], 0.5));
        let len = len2(r0, r1).max(1e-6);
        let run = match self.form {
            RoofForm::Pyramid => 0.5,
            RoofForm::HalfHip => (self.half_span() * 0.5).min(len * 0.5) / len,
            _ => self.half_span().min(len * 0.5) / len,
        };
        (lerp2(r0, r1, run), lerp2(r0, r1, 1.0 - run))
    }

    pub fn faces(&self) -> Vec<Vec<Vec2>> {
        let c = self.corners;
        let (r0, r1) = self.ridge_ends();
        let (h0, h1) = self.hip_ridge();
        let hip = |q: [Vec2; 4]| vec![vec![q[0], q[1], h1, h0], vec![h0, h1, q[2], q[3]], vec![q[3], q[0], h0], vec![q[1], q[2], h1]];
        match self.form {
            RoofForm::Gable => vec![vec![c[0], c[1], r1, r0], vec![r0, r1, c[2], c[3]]],
            RoofForm::Gambrel => {
                let q = [lerp2(c[0], r0, 0.3), lerp2(c[1], r1, 0.3), lerp2(c[2], r1, 0.3), lerp2(c[3], r0, 0.3)];
                vec![vec![c[0], c[1], q[1], q[0]], vec![q[0], q[1], r1, r0], vec![r0, r1, q[2], q[3]], vec![q[3], q[2], c[2], c[3]]]
            }
            RoofForm::Hip => hip(c),
            RoofForm::Skillion => vec![c.to_vec()],
            RoofForm::Pyramid => (0..4).map(|i| vec![c[i], c[(i + 1) % 4], h0]).collect(),
            RoofForm::HalfHip => {
                let a = lerp2(c[0], c[3], 0.25);
                let b = lerp2(c[0], c[3], 0.75);
                let d = lerp2(c[1], c[2], 0.25);
                let e = lerp2(c[1], c[2], 0.75);
                vec![vec![c[0], c[1], d, h1, h0, a], vec![b, h0, h1, e, c[2], c[3]], vec![a, b, h0], vec![e, d, h1]]
            }
            RoofForm::Mansard => {
                let q = [lerp2(c[0], h0, 0.3), lerp2(c[1], h1, 0.3), lerp2(c[2], h1, 0.3), lerp2(c[3], h0, 0.3)];
                let mut faces: Vec<_> = (0..4).map(|i| vec![c[i], c[(i + 1) % 4], q[(i + 1) % 4], q[i]]).collect();
                faces.extend(hip(q));
                faces
            }
        }
    }

    pub fn height_at(&self, p: Vec2) -> f32 {
        let (r0, r1) = (lerp2(self.corners[0], self.corners[3], 0.5), lerp2(self.corners[1], self.corners[2], 0.5));
        let Some(f) = Frame::new(r0, r1) else { return self.eave };
        let half = self.half_span().max(1e-3);
        let (s, lat) = f.local(p);
        let frac = match self.form {
            RoofForm::Gable | RoofForm::Gambrel => 1.0 - lat.abs() / half,
            RoofForm::Hip | RoofForm::Mansard => {
                let run = half.min(f.len * 0.5).max(1e-3);
                (1.0 - lat.abs() / half).min(s.min(f.len - s) / run)
            }
            RoofForm::HalfHip => (1.0 - lat.abs() / half).min(0.5 + 0.5 * s.min(f.len - s) / (half * 0.5).min(f.len * 0.5).max(1e-3)),
            RoofForm::Pyramid => (1.0 - lat.abs() / half).min(2.0 * s.min(f.len - s) / f.len),
            RoofForm::Skillion => {
                let low = f.local(self.corners[0]).1;
                let sign = if low >= 0.0 { 1.0 } else { -1.0 };
                0.5 * (1.0 - sign * lat / half)
            }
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
    let v = Vec2::new(-u.y, u.x);
    let (mut s0, mut s1, mut t0, mut t1) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
    for q in poly {
        let (s, t) = (q.x * u.x + q.y * u.y, q.x * v.x + q.y * v.y);
        s0 = s0.min(s);
        s1 = s1.max(s);
        t0 = t0.min(t);
        t1 = t1.max(t);
    }
    let (s0, s1, t0, t1) = (s0 - grow, s1 + grow, t0 - grow, t1 + grow);
    let at = |s: f32, t: f32| Vec2::new(u.x * s + v.x * t, u.y * s + v.y * t);
    [at(s0, t0), at(s1, t0), at(s1, t1), at(s0, t1)]
}

pub fn longest_edge_dir(poly: &[Vec2]) -> Vec2 {
    let n = poly.len();
    let mut best = (0.0, Vec2::new(1.0, 0.0));
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let l = len2(a, b);
        if l > best.0 {
            best = (l, Vec2::new((b.x - a.x) / l, (b.y - a.y) / l));
        }
    }
    best.1
}

pub fn pitched_roof(b: &Building) -> Option<PitchedRoof> {
    if !b.roof_faces.is_empty() { return None }
    let form = match b.roof.shape {
        RoofShape::Flat => return None,
        RoofShape::Gabled => RoofForm::Gable,
        RoofShape::Hipped => RoofForm::Hip,
        RoofShape::Skillion => RoofForm::Skillion,
        RoofShape::HalfHip => RoofForm::HalfHip,
        RoofShape::Mansard => RoofForm::Mansard,
        RoofShape::Gambrel => RoofForm::Gambrel,
        RoofShape::Pyramid => RoofForm::Pyramid,
        RoofShape::Complex => RoofForm::Hip,
        RoofShape::Auto if b.kind == BuildingKind::House && b.footprint.len() >= 3 && !is_rectangle(&b.footprint) => RoofForm::Gable,
        RoofShape::Auto => {
            let pitched = matches!(b.kind, BuildingKind::House | BuildingKind::Garage | BuildingKind::Shed | BuildingKind::Restaurant)
                && is_rectangle(&b.footprint);
            if !pitched {
                return None;
            }
            let mut p = outset(&b.footprint, ROOF_OVERHANG);
            if len2(p[1], p[2]) > len2(p[0], p[1]) {
                p.rotate_left(1);
            }
            let short = len2(p[1], p[2]);
            let rise = if b.roof.rise_m > 0.0 { b.roof.rise_m } else { (short * 0.28).clamp(0.8, 2.2) };
            return Some(PitchedRoof { corners: [p[0], p[1], p[2], p[3]], eave: b.base_m + b.height - ROOF_EAVE_DROP, ridge: b.base_m + b.height + rise, form: RoofForm::Gable });
        }
    };
    if b.footprint.len() < 3 {
        return None;
    }
    let d = b.roof.ridge_dir;
    let l = d.x.hypot(d.y);
    let u = if l > 1e-3 { Vec2::new(d.x / l, d.y / l) } else { longest_edge_dir(&b.footprint) };
    let corners = oriented_rect(&b.footprint, u, ROOF_OVERHANG);
    let short = len2(corners[1], corners[2]);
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
    b.roof_faces.iter().filter_map(|f| f.height_at(area::Vec2::new(p.x, p.y))).max_by(f32::total_cmp).map(|z| b.base_m + z)
        .or_else(|| b.roof_completion.iter().filter_map(|f| f.height_at(area::Vec2::new(p.x, p.y))).max_by(f32::total_cmp).map(|z| b.base_m + z))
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
        Vec2::new(self.at.x + self.out.x * STEP_OUT, self.at.y + self.out.y * STEP_OUT)
    }

    pub fn on_step(&self, p: Vec2) -> bool {
        let c = self.step_centre();
        let (dx, dy) = (p.x - c.x, p.y - c.y);
        (dx * self.along.x + dy * self.along.y).abs() <= STEP_HALF_ALONG && (dx * self.out.x + dy * self.out.y).abs() <= STEP_HALF_OUT
    }
}

pub fn door_of(b: &Building, roads: &[Way]) -> Option<Door> {
    let poly = &b.footprint;
    let kind = b.kind;
    let n = poly.len();
    if n < 3 || b.kind == BuildingKind::Shed {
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
        let m = lerp2(a, b, 0.5);
        let len = len2(a, b);
        if roads.is_empty() {
            len
        } else if len < 2.5 || (!aisles.is_empty() && len < 10.0) {
            -1e6
        } else if !aisles.is_empty() {
            let nrm = Vec2::new((b.y - a.y) / len * s, -(b.x - a.x) / len * s);
            let mut front = 0.0f32;
            for w in &aisles {
                for seg in w.points.windows(2) {
                    let sl = len2(seg[0], seg[1]);
                    let k = (sl / 2.0).ceil().max(1.0) as usize;
                    for j in 0..k {
                        let p = lerp2(seg[0], seg[1], (j as f32 + 0.5) / k as f32);
                        let ahead = (p.x - m.x) * nrm.x + (p.y - m.y) * nrm.y;
                        let along = ((p.x - m.x) * (b.x - a.x) + (p.y - m.y) * (b.y - a.y)) / len;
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
    let chosen = b.entrance.map(|e| e as usize).filter(|&e| e < n && len2(poly[e], poly[(e + 1) % n]) >= 2.4);
    let edge = chosen.unwrap_or_else(|| (0..n).max_by(|&i, &j| score(i).partial_cmp(&score(j)).unwrap()).unwrap_or(0));
    let (a, b) = (poly[edge], poly[(edge + 1) % n]);
    let len = len2(a, b);
    if len < 2.4 {
        return None;
    }
    let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
    let t = if (4.0..7.5).contains(&len) && matches!(kind, BuildingKind::House | BuildingKind::Terrace) {
        let m = lerp2(a, b, 0.5);
        if ((m.x * 0.37).floor() as i64 + (m.y * 0.37).floor() as i64).rem_euclid(2) == 0 { 0.24 } else { 0.76 }
    } else {
        0.5
    };
    Some(Door { edge, at: lerp2(a, b, t), along: Vec2::new(ux, uy), out: Vec2::new(uy * s, -ux * s), wall_len: len })
}

pub fn kerb_runs(map: &MapData, kind: WayKind, way: usize, seg: usize) -> Vec<(f32, f32, f32)> {
    let mut out = Vec::new();
    let w = &map.ways(kind)[way];
    let (Some(f), true) = (Frame::new(w.points[seg], w.points[seg + 1]), matches!(kind, WayKind::Road | WayKind::Alley)) else {
        return out;
    };
    let n = (f.len / KERB_CELL).ceil().max(1.0) as usize;
    for side in [-1.0_f32, 1.0] {
        let mut start: Option<usize> = None;
        for j in 0..=n {
            let kept = j < n && map.kerb_cell_kept(kind, way, seg, side, j, n);
            match (kept, start) {
                (true, None) => start = Some(j),
                (false, Some(s0)) => {
                    out.push((side, s0 as f32 * f.len / n as f32, j as f32 * f.len / n as f32));
                    start = None;
                }
                _ => {}
            }
        }
    }
    out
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
            width: self.width, height: self.height, terrain: self.terrain.clone(), roads: self.roads.clone(), alleys: self.alleys.clone(), paths: self.paths.clone(),
            yard_objects: self.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::Patio | YardKind::Driveway | YardKind::Deck | YardKind::Porch | YardKind::Steps)).cloned().collect(),
            buildings: self.buildings.iter().map(|b| {
                let mut wall = Building::new(b.kind, b.footprint.clone(), b.height);
                wall.base_m = b.base_m;
                wall.entrance = b.entrance;
                wall
            }).collect(),
            props: self.props.iter().filter(|p| p.kind == PropKind::Deck).cloned().collect(),
            ..Self::default()
        };
        map.build_index();
        map
    }

    pub fn walking_surface(&self, p: Vec2) -> (Surface, u32) {
        let mut best = Surface { height: self.ground_height(p) + GRASS_TOP, kind: SurfaceKind::Ground };
        let mut support = 0;
        self.each_feature(p, &mut |ft| {
            if let Feature::Building(i) = ft {
                let b = &self.buildings[i as usize];
                if b.base_m + STEP_TOP > best.height && self.door_cached(i as usize).is_some_and(|d| d.on_step(p)) && !point_in_polygon(p, &b.footprint) {
                    best = Surface { height: b.base_m + STEP_TOP, kind: SurfaceKind::Step };
                    support = 0x200000 + i;
                }
                return;
            }
            let id = match ft {
                Feature::Seg { kind, way, .. } | Feature::Joint { kind, way, .. } => 1 + way * 4 + kind as u32,
                Feature::Yard(i) if matches!(self.yard_objects[i as usize].kind, YardKind::Patio | YardKind::Driveway | YardKind::Deck | YardKind::Porch | YardKind::Steps) => 0x100000 + i,
                Feature::Deck(i) => 0x300000 + i,
                _ => return,
            };
            let height = best.height;
            self.eval_feature(ft, p, &mut best);
            if best.height > height { support = id; }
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

    fn each_feature(&self, p: Vec2, f: &mut dyn FnMut(Feature)) {
        if let Some(grid) = self.index.surface_grid(self) {
            grid.cell(p).iter().for_each(|ft| f(*ft));
            return;
        }
        self.all_features(&mut |_, ft| f(ft));
    }

    pub(super) fn all_features(&self, f: &mut dyn FnMut((Vec2, Vec2), Feature)) {
        let bb = |pts: &[Vec2], r: f32| {
            let (mut lo, mut hi) = (Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN));
            for p in pts {
                lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
                hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
            }
            (Vec2::new(lo.x - r, lo.y - r), Vec2::new(hi.x + r, hi.y + r))
        };
        for kind in [WayKind::Road, WayKind::Alley, WayKind::Path, WayKind::Rail] {
            for (wi, w) in self.ways(kind).iter().enumerate() {
                let reach = match kind {
                    WayKind::Road | WayKind::Alley => w.width * 0.5 + (w.verge_m + w.walk_m).max(2.0 * KERB_HALF_WIDTH) + 0.5,
                    WayKind::Path => w.width * 0.5 + 0.5,
                    WayKind::Rail => w.width.max(RAIL_MIN_WIDTH) * 0.5 + 0.5,
                };
                for si in 0..w.points.len().saturating_sub(1) {
                    f(bb(&w.points[si..si + 2], reach), Feature::Seg { kind, way: wi as u32, seg: si as u32 });
                }
                if kind != WayKind::Rail {
                    for vi in 1..w.points.len().saturating_sub(1) {
                        f(bb(&w.points[vi..vi + 1], reach), Feature::Joint { kind, way: wi as u32, vtx: vi as u32 });
                    }
                }
            }
        }
        for (fi, fe) in self.fences.iter().enumerate() {
            for si in 0..fe.points.len().saturating_sub(1) {
                f(bb(&fe.points[si..si + 2], 0.3), Feature::Fence { fence: fi as u32, seg: si as u32 });
            }
        }
        for (pi, pr) in self.props.iter().enumerate() {
            if pr.kind == PropKind::Deck {
                f(bb(&[pr.pos], 2.5), Feature::Deck(pi as u32));
            } else if let Some((l, w, _)) = pr.kind.solid_box() {
                f(bb(&[pr.pos], 0.5 * l.hypot(w) + 0.01), Feature::Prop(pi as u32));
            }
        }
        for (bi, b) in self.buildings.iter().enumerate() {
            f(bb(&b.footprint, STEP_OUT + STEP_HALF_OUT + STEP_HALF_ALONG + 0.5), Feature::Building(bi as u32));
        }
        for (yi, y) in self.yard_objects.iter().enumerate() {
            if yard_is_surface(y.kind) {
                f(bb(&y.outline, 0.0), Feature::Yard(yi as u32));
            }
        }
        for (i, t) in self.things.iter().enumerate() { f(bb(&[t.pos], t.radius_m), Feature::Thing(i as u32)); }
    }

    pub(super) fn door_cached(&self, bi: usize) -> Option<Door> {
        match self.index.surface_grid(self) {
            Some(g) => g.doors[bi],
            None => door_of(&self.buildings[bi], &self.roads),
        }
    }

    fn kerb_cell_kept(&self, kind: WayKind, way: usize, seg: usize, side: f32, j: usize, n: usize) -> bool {
        let w = &self.ways(kind)[way];
        let Some(f) = Frame::new(w.points[seg], w.points[seg + 1]) else { return false };
        let m = f.at((j as f32 + 0.5) / n as f32 * f.len, side * (w.width * 0.5 + KERB_HALF_WIDTH));
        let mut cut = false;
        self.each_feature(m, &mut |ft| {
            if let Feature::Seg { kind: k2, way: w2, seg: s2 } = ft {
                if matches!(k2, WayKind::Road | WayKind::Alley) && !(k2 == kind && w2 as usize == way) {
                    let ow = &self.ways(k2)[w2 as usize];
                    if let Some(of) = Frame::new(ow.points[s2 as usize], ow.points[s2 as usize + 1]) {
                        let (s, lat) = of.local(m);
                        if s >= -KERB_CUT_MARGIN && s <= of.len + KERB_CUT_MARGIN && lat.abs() <= ow.width * 0.5 + KERB_CUT_MARGIN {
                            cut = true;
                        }
                    }
                }
            }
        });
        !cut
    }

    fn eval_feature(&self, ft: Feature, p: Vec2, best: &mut Surface) {
        let base = match ft {
            Feature::Building(bi) => self.buildings[bi as usize].base_m,
            Feature::Deck(pi) | Feature::Prop(pi) => self.ground_height(self.props[pi as usize].pos),
            Feature::Yard(yi) if self.yard_objects[yi as usize].kind == YardKind::Steps => 0.0,
            Feature::Yard(yi) if !matches!(self.yard_objects[yi as usize].kind, YardKind::Driveway | YardKind::Patio | YardKind::GardenBed) => self.yard_base(&self.yard_objects[yi as usize].outline),
            Feature::Thing(i) => self.thing_base(&self.things[i as usize]),
            _ => self.ground_height(p),
        };
        let mut raise = |height: f32, kind: SurfaceKind| {
            let height = height + base;
            if height > best.height {
                *best = Surface { height, kind };
            }
        };
        match ft {
            Feature::Seg { kind, way, seg } => {
                let w = &self.ways(kind)[way as usize];
                let Some(f) = Frame::new(w.points[seg as usize], w.points[seg as usize + 1]) else { return };
                let (s, lat) = f.local(p);
                if s < 0.0 || s > f.len {
                    return;
                }
                let left = lat >= 0.0;
                let lat = lat.abs();
                if w.is_bridge() && lat <= w.width * 0.5 + 0.1 {
                    raise(self.bridge_height(w, w.along_to(seg as usize) + s) - self.ground_height(p), SurfaceKind::Deck);
                    return;
                }
                match kind {
                    WayKind::Road | WayKind::Alley => {
                        if lat <= w.width * 0.5 {
                            raise(ASPHALT_TOP, SurfaceKind::Road);
                        } else if lat <= w.width * 0.5 + 2.0 * KERB_HALF_WIDTH {
                            let n = (f.len / KERB_CELL).ceil().max(1.0) as usize;
                            let j = ((s / f.len * n as f32) as usize).min(n - 1);
                            let side = if f.local(p).1 >= 0.0 { 1.0 } else { -1.0 };
                            if self.kerb_cell_kept(kind, way as usize, seg as usize, side, j, n) {
                                raise(KERB_TOP, SurfaceKind::Kerb);
                            }
                        }
                        let walk0 = w.width * 0.5 + w.verge_m;
                        let walk = w.walk_on(left);
                        if lat >= walk0 - 1e-4 && lat <= walk0 + walk && walk > 0.0 {
                            raise(PAVEMENT_TOP, SurfaceKind::Pavement);
                        }
                    }
                    WayKind::Path => {
                        if lat <= w.width * 0.5 {
                            raise(PATH_TOP, SurfaceKind::Path);
                        } else if lat <= (w.width + PATH_EDGE_EXTRA) * 0.5 {
                            raise(PATH_EDGE_TOP, SurfaceKind::Path);
                        }
                    }
                    WayKind::Rail => {
                        if lat <= w.width.max(RAIL_MIN_WIDTH) * 0.5 {
                            raise(RAIL_TOP, SurfaceKind::Rail);
                        }
                    }
                }
            }
            Feature::Joint { kind, way, vtx } => {
                let w = &self.ways(kind)[way as usize];
                let q = w.points[vtx as usize];
                let d = (p.x - q.x).abs().max((p.y - q.y).abs());
                match kind {
                    WayKind::Road | WayKind::Alley => {
                        if d <= w.width * 0.5 {
                            raise(ASPHALT_TOP, SurfaceKind::Road);
                        } else if d >= w.width * 0.5 + w.verge_m - 1e-4
                            && d <= w.width * 0.5 + w.verge_m + w.walk_m
                            && w.walk_m > 0.0
                            && w.walk_sides == crate::map::WalkSides::Both
                        {
                            raise(PAVEMENT_TOP, SurfaceKind::Pavement);
                        }
                    }
                    WayKind::Path => {
                        if d <= w.width * 0.5 {
                            raise(PATH_TOP, SurfaceKind::Path);
                        }
                    }
                    WayKind::Rail => {}
                }
            }
            Feature::Fence { fence, seg } => {
                let fe = &self.fences[fence as usize];
                if let Some(f) = Frame::new(fe.points[seg as usize], fe.points[seg as usize + 1]) {
                    let (s, lat) = f.local(p);
                    if s >= 0.0 && s <= f.len && lat.abs() <= FENCE_TOP_HALF_WIDTH {
                        raise(fe.height, SurfaceKind::FenceTop);
                    }
                }
            }
            Feature::Deck(pi) => {
                let pos = self.props[pi as usize].pos;
                let yaw = prop_yaw(pos);
                let (dx, dy) = (p.x - pos.x, p.y - pos.y);
                let lx = dx * yaw.cos() + dy * yaw.sin();
                let lz = dx * yaw.sin() - dy * yaw.cos();
                if lx.abs() <= DECK_SIZE.0 * 0.5 && lz.abs() <= DECK_SIZE.1 * 0.5 {
                    raise(DECK_TOP, SurfaceKind::Deck);
                }
            }
            Feature::Prop(pi) => {
                let pr = &self.props[pi as usize];
                if let Some((l, w, h)) = pr.kind.solid_box() {
                    let h = self.fixture_details.iter().find(|f| f.prop == pi).and_then(|f| f.height_m).unwrap_or(h);
                    let yaw = prop_yaw(pr.pos);
                    let (dx, dy) = (p.x - pr.pos.x, p.y - pr.pos.y);
                    let lx = dx * yaw.cos() + dy * yaw.sin();
                    let lz = dx * yaw.sin() - dy * yaw.cos();
                    if lx.abs() <= l * 0.5 && lz.abs() <= w * 0.5 {
                        raise(h, SurfaceKind::Object);
                    }
                }
            }
            Feature::Yard(yi) => {
                let y = &self.yard_objects[yi as usize];
                if point_in_polygon(p, &y.outline) {
                    if y.kind == YardKind::Steps {
                        raise(self.step_height(y, p), SurfaceKind::Step);
                        return;
                    }
                    let kind = match y.kind {
                        YardKind::Patio | YardKind::Driveway => SurfaceKind::Pavement,
                        YardKind::Deck => SurfaceKind::Deck,
                        YardKind::GardenBed => SurfaceKind::Ground,
                        _ => SurfaceKind::Object,
                    };
                    raise(y.height_m.max(GRASS_TOP), kind);
                }
            }
            Feature::Building(bi) => {
                let b = &self.buildings[bi as usize];
                if point_in_polygon(p, &b.footprint) {
                    raise(roof_height(b, p) - base, SurfaceKind::Roof);
                } else if let Some(d) = self.door_cached(bi as usize) {
                    if d.on_step(p) {
                        raise(STEP_TOP, SurfaceKind::Step);
                    }
                }
            }
            Feature::Thing(i) => {
                let t = &self.things[i as usize];
                let (r, h) = match t.kind {
                    crate::humans::ThingKind::WashingLine => (0.03, t.height_m),
                    crate::humans::ThingKind::GardenChair => (t.radius_m, 0.42),
                    _ => (t.radius_m, t.height_m),
                };
                if (p.x - t.pos.x).hypot(p.y - t.pos.y) <= r { raise(h, SurfaceKind::Object); }
            }
        }
    }

    pub fn thing_base(&self, t: &crate::humans::Thing) -> f32 {
        let mut best = Surface { height: self.ground_height(t.pos) + GRASS_TOP, kind: SurfaceKind::Ground };
        self.each_feature(t.pos, &mut |ft| {
            if matches!(ft, Feature::Seg { .. } | Feature::Joint { .. } | Feature::Deck(_))
                || matches!(ft, Feature::Yard(i) if matches!(self.yard_objects[i as usize].kind, YardKind::Patio | YardKind::Driveway | YardKind::Deck | YardKind::Steps)) {
                self.eval_feature(ft, t.pos, &mut best);
            }
        });
        best.height
    }

    pub fn step_base(&self, steps: &super::YardObject) -> f32 {
        let p = if steps.outline.len() >= 2 { lerp2(steps.outline[0], steps.outline[1], 0.5) } else { Vec2::new(0.0, 0.0) };
        self.ground_height(p) + GRASS_TOP
    }

    pub fn step_height(&self, steps: &super::YardObject, p: Vec2) -> f32 {
        let base = self.step_base(steps);
        if steps.outline.len() != 4 { return base }
        let (lo, hi) = (lerp2(steps.outline[0], steps.outline[1], 0.5), lerp2(steps.outline[3], steps.outline[2], 0.5));
        let (dx, dy) = (hi.x - lo.x, hi.y - lo.y);
        let t = (((p.x - lo.x) * dx + (p.y - lo.y) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
        base + (t * steps.step_count() as f32).ceil() / steps.step_count() as f32 * steps.height_m
    }

    pub fn surface_at(&self, p: Vec2) -> Surface {
        let mut best = Surface { height: self.ground_height(p) + GRASS_TOP, kind: SurfaceKind::Ground };
        self.each_feature(p, &mut |ft| self.eval_feature(ft, p, &mut best));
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
    w: usize,
    h: usize,
    cells: Vec<Vec<Feature>>,
    pub(super) doors: Vec<Option<Door>>,
}

impl SurfaceGrid {
    pub(super) fn build(map: &MapData, cell_m: f32, w: usize, h: usize) -> SurfaceGrid {
        let mut cells = vec![Vec::new(); w * h];
        let clamp = |v: f32, n: usize| ((v / cell_m).floor().max(0.0) as usize).min(n - 1);
        map.all_features(&mut |(lo, hi), ft| {
            for cy in clamp(lo.y, h)..=clamp(hi.y, h) {
                for cx in clamp(lo.x, w)..=clamp(hi.x, w) {
                    cells[cy * w + cx].push(ft);
                }
            }
        });
        let doors = map.buildings.iter().map(|b| door_of(b, &map.roads)).collect();
        SurfaceGrid { w, h, cells, doors }
    }

    fn cell(&self, p: Vec2) -> &[Feature] {
        let cell = super::GRID_CELL_M;
        let cx = ((p.x / cell).floor().max(0.0) as usize).min(self.w - 1);
        let cy = ((p.y / cell).floor().max(0.0) as usize).min(self.h - 1);
        &self.cells[cy * self.w + cx]
    }
}
