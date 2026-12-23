use super::Def;
use crate::geom::{self, Pt};
use crate::mind::traits::Traits;
use map::game::GameLayer;
use map::schema::{Map, Prop};

const EPS: f64 = 1e-3;
const INDOOR_PAD: f64 = 1.0;
const INDOOR_INDEX_THRESHOLD: usize = 64;
const UNDERGROUND_MARGIN_M: f64 = 0.20;
const FLOAT_DEPTH_SHARE: f64 = 0.22;

#[derive(Clone, Debug)]
pub enum Form {
    Ring { ring: Vec<Pt>, inner: f64 },
    Line { a: Pt, b: Pt, half: f64 },
    Disc { c: Pt, r: f64 },
    Rect { c: Pt, u: Pt, half: Pt },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Building(usize),
    Barrier(usize),
    Gate(usize),
    Tree(usize),
    Prop(usize),
    Element(usize),
    Thing(usize),
    Vehicle(usize),
    Furniture(usize, usize),
    Parked(usize),
    Wire(usize),
    InnerWall(usize, usize),
    Stair(usize, usize),
    FloorSlab(usize, usize),
    Drain(usize),
    Underpass(usize),
    Bridge(usize),
    Tunnel(usize),
    Steps(usize),
    Porch(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    OpenDoor,
    DoorGap,
    CatFlap,
    OpenWindow,
    AjarWindow,
    WallVent,
    AirBrick,
    PipeHole,
    CrawlVent,
    BasementWindow,
    GarageDoorGap,
    RoofVent,
    SoffitVent,
}

#[derive(Clone, Debug)]
pub struct BuildingEntry {
    pub kind: EntryKind,
    pub p: Pt,
    pub dir: Pt,
    pub z: f64,
    pub width: f64,
    pub height: f64,
    pub is_shop: bool,
    pub open: bool,
}

#[derive(Clone, Debug)]
pub struct WallCavity {
    pub a: Pt,
    pub b: Pt,
    pub width: f64,
    pub from_z: f64,
    pub to_z: f64,
}

#[derive(Clone, Debug)]
pub struct DrainNode {
    pub kind: String,
    pub p: Pt,
    pub facing: Pt,
    pub surface_z: f64,
    pub invert_z: f64,
    pub radius: f64,
    pub aperture_w: f64,
    pub aperture_h: f64,
    pub sump: f64,
    pub barred: bool,
}

impl DrainNode {
    pub fn is_entry(&self) -> bool {
        !matches!(self.kind.as_str(), "junction" | "manhole")
    }

    pub fn is_open_portal(&self) -> bool {
        self.is_entry() && !self.barred
    }

    pub fn is_vertical_inlet(&self) -> bool {
        matches!(self.kind.as_str(), "curb_inlet" | "grate_inlet" | "inlet")
    }

    pub fn floor_z(&self) -> f64 {
        self.invert_z - self.sump.max(0.0)
    }

    pub fn chamber_pos(&self) -> Pt {
        if self.kind == "curb_inlet" {
            geom::sub(self.p, geom::mul(self.facing, 0.12 + self.radius))
        } else {
            self.p
        }
    }

    pub fn exit_pos(&self) -> Pt {
        match self.kind.as_str() {
            "curb_inlet" | "inlet" => geom::add(self.p, geom::mul(self.facing, 0.35)),
            "grate_inlet" => geom::add(self.p, geom::mul(self.facing, 0.42)),
            _ => geom::add(self.p, geom::mul(self.facing, 0.85)),
        }
    }

    pub fn chamber_top_z(&self) -> f64 {
        match self.kind.as_str() {
            "culvert_portal" | "outfall" => self.invert_z + 2.0 * self.radius,
            "curb_inlet" | "inlet" => (self.surface_z - 0.04 + self.aperture_h).max(self.invert_z + 0.65),
            _ => (self.surface_z - 0.04).max(self.invert_z + 0.65),
        }
    }

    pub fn fits(&self, squeeze: f64) -> bool {
        self.is_open_portal() && squeeze <= self.aperture_w.min(self.aperture_h) + EPS
    }

    pub fn chute_local(&self, p: Pt) -> Option<(f64, f64, f64, f64)> {
        if self.barred || matches!(self.kind.as_str(), "junction" | "manhole" | "grate_inlet") {
            return None;
        }
        let (outer, inner, hw, outer_z, inner_z) = if matches!(self.kind.as_str(), "culvert_portal" | "outfall") {
            let apron = ((self.surface_z - self.invert_z).abs() / 0.52).clamp(0.85, 2.2);
            (geom::add(self.p, geom::mul(self.facing, apron)), self.p, self.radius.max(0.32), self.surface_z, self.invert_z)
        } else {
            (
                geom::sub(self.p, geom::mul(self.facing, 0.08)),
                self.chamber_pos(),
                (self.aperture_w * 0.5).max(0.28),
                self.surface_z - 0.04,
                self.floor_z(),
            )
        };
        let d = geom::sub(inner, outer);
        let len = geom::len(d).max(1e-4);
        let u = geom::mul(d, 1.0 / len);
        let rel = geom::sub(p, outer);
        let s = geom::dot(rel, u);
        let lat = geom::cross(u, rel);
        if s < -EPS || s > len + EPS || lat.abs() > hw + EPS {
            return None;
        }
        let t = (s / len).clamp(0.0, 1.0);
        let floor_z = if matches!(self.kind.as_str(), "curb_inlet" | "inlet") {
            if t <= 0.30 { outer_z } else { inner_z }
        } else {
            outer_z + (inner_z - outer_z) * t
        };
        let ceil_z = if matches!(self.kind.as_str(), "curb_inlet" | "inlet") {
            self.chamber_top_z().max(floor_z + self.aperture_h)
        } else {
            floor_z + (2.0 * self.radius).max(0.8)
        };
        Some((t, lat, floor_z, ceil_z))
    }

    pub fn contains_at(&self, p: Pt, z: f64) -> bool {
        (geom::dist(p, self.chamber_pos()) <= self.radius + EPS && z >= self.floor_z() - 0.45 && z <= self.chamber_top_z() + 0.25)
            || self.chute_local(p).is_some_and(|(_, _, f, c)| z >= f - 0.45 && z <= c + 0.25)
    }
}

#[derive(Clone, Debug)]
pub struct DenBurrow {
    pub den: usize,
    pub mouth: Pt,
    pub chamber: Pt,
    pub facing: Pt,
    pub mouth_z: f64,
    pub floor_z: f64,
    pub ceil_z: f64,
    pub width: f64,
    pub depth: f64,
    pub entrance_w: f64,
    pub is_box: bool,
    pub holes: Vec<(Pt, f64)>,
    pub lined: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BedHeap {
    pub c: Pt,
    pub rx: f64,
    pub ry: f64,
    pub h: f64,
    pub yaw: f64,
    pub seed: usize,
}

impl BedHeap {
    pub fn height_at(&self, p: Pt) -> f64 {
        let d = geom::sub(p, self.c);
        let (cy, sy) = (self.yaw.cos(), self.yaw.sin());
        let (lx, ly) = (d[0] * cy + d[1] * sy, -d[0] * sy + d[1] * cy);
        let q = (lx / self.rx).powi(2) + (ly / self.ry).powi(2);
        if q >= 1.0 {
            return 0.0;
        }
        self.h * 0.5 * ((1.0 - q).sqrt() + (1.0 - q))
    }
}

pub fn hash01(a: usize, b: usize, c: usize) -> f64 {
    let mut h = (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (c as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 11) as f64 / (1u64 << 53) as f64
}

pub fn den_geom(kind: &str) -> Option<&'static crate::body::DenGeom> {
    crate::body::def().den.get(kind)
}

pub fn open_holes(layer: &map::game::GameLayer, di: usize) -> &[Pt] {
    let lived_in = layer.animals.iter().any(|a| a.core == di || a.dens.contains(&di));
    match layer.dens.get(di) {
        Some(d) if lived_in => &d.holes,
        _ => &[],
    }
}

pub fn shown_dens(layer: &map::game::GameLayer) -> Vec<map::game::Den> {
    layer.dens.iter().enumerate().map(|(i, d)| map::game::Den { holes: open_holes(layer, i).to_vec(), ..d.clone() }).collect()
}

pub fn den_size(den: &map::game::Den) -> Option<[f64; 3]> {
    let g = den_geom(&den.kind)?;
    let body = crate::mind::traits::kind_for(&den.species).and_then(|k| crate::mind::traits::table().kind.get(&k).cloned());
    Some(match (g.chamber, body) {
        (Some(m), Some(k)) => [k.length_m * m[0], k.length_m * m[1], k.hip_m * m[2]],
        _ => g.size,
    })
}

impl DenBurrow {
    pub fn from_den(layer: &map::game::GameLayer, di: usize, g: impl Fn(Pt) -> f64, lined: u8, built: &[Pt]) -> Option<Self> {
        let den = layer.dens.get(di)?;
        let geom_def = den_geom(&den.kind)?;
        let is_box = match geom_def.shape.as_str() {
            "box" => true,
            "tunnel" => false,
            _ => return None,
        };
        let bd = &crate::body::def().den_build;
        let grow = bd.line_grow.iter().take(lined as usize).product::<f64>();
        let sunk = bd.line_drop_m * lined.min(bd.line_stages) as f64;
        let base = den_size(den)?;
        let size = [base[0] * grow, base[1] * grow, base[2]];
        let fl = den.facing[0].hypot(den.facing[1]);
        let f = if fl > 1e-4 { [den.facing[0] / fl, den.facing[1] / fl] } else { [1.0, 0.0] };
        let mouth_z = g(den.p);
        let chamber = [den.p[0] - f[0] * geom_def.inward, den.p[1] - f[1] * geom_def.inward];
        let (floor_z, ceil_z) = if is_box {
            let fz = den.z - geom_def.drop;
            (fz, fz + size[2].max(0.45))
        } else {
            let fz = mouth_z - geom_def.drop - size[2] * 0.5;
            (fz - sunk, fz + size[2].max(DEN_MIN_H_M) - sunk * 0.5)
        };
        let entrance_w = den.entrance[0].max(size[2] * 0.6).max(0.28);
        let holes = open_holes(layer, di).iter().chain(built).map(|&h| (h, g(h))).collect();
        Some(DenBurrow { den: di, mouth: den.p, chamber, facing: f, mouth_z, floor_z, ceil_z, width: size[0], depth: size[1], entrance_w, is_box, holes, lined })
    }

    pub fn bed(&self) -> Vec<BedHeap> {
        if self.lined == 0 || self.is_box {
            return Vec::new();
        }
        let (c, f, u, w, dd, di, lined) = (self.chamber, self.facing, self.side(), self.width, self.depth, self.den, self.lined);
        let room_h = self.ceil_z - self.floor_z;
        let cap = |h: f64| h.min(room_h * BED_ROOM_SHARE);
        let n = 6 + lined as usize;
        let mut out: Vec<BedHeap> = (0..n)
            .map(|k| {
                let a = std::f64::consts::TAU * (k as f64 + hash01(di, k, 21) * 0.6) / n as f64;
                let r = (0.18 + 0.2 * hash01(di, k, 23)) * if lined >= 2 { 0.8 } else { 1.0 };
                let q = [c[0] + (u[0] * a.cos() * w + f[0] * a.sin() * dd) * r, c[1] + (u[1] * a.cos() * w + f[1] * a.sin() * dd) * r];
                let (rx, ry) = ((0.14 + 0.08 * hash01(di, k, 25)) * w.max(0.6), (0.11 + 0.07 * hash01(di, k, 27)) * dd.max(0.6));
                BedHeap { c: q, rx, ry, h: cap(0.12 + 0.08 * hash01(di, k, 29)), yaw: a, seed: di * 41 + k }
            })
            .collect();
        out.push(BedHeap { c, rx: w * 0.3, ry: dd * 0.28, h: cap(0.16), yaw: f[1].atan2(f[0]), seed: di * 43 });
        if lined >= 2 {
            let back = [c[0] - f[0] * dd * 0.28, c[1] - f[1] * dd * 0.28];
            out.push(BedHeap { c: back, rx: w * 0.42, ry: dd * 0.2, h: cap(0.24), yaw: f[1].atan2(f[0]) + std::f64::consts::FRAC_PI_2, seed: di * 47 });
        }
        out
    }

    pub fn bed_at(&self, p: Pt) -> f64 {
        self.bed().iter().map(|hp| hp.height_at(p)).fold(0.0, f64::max)
    }

    pub fn side(&self) -> Pt {
        [self.facing[1], -self.facing[0]]
    }

    pub fn tunnel_r(&self) -> f64 {
        ((self.ceil_z - self.floor_z) * 0.42).clamp(0.12, 0.48)
    }

    pub fn stash_spot(&self) -> Pt {
        let u = self.side();
        let (a, b) = (self.width * 0.3, self.depth * 0.2);
        [self.chamber[0] + u[0] * a + self.facing[0] * b, self.chamber[1] + u[1] * a + self.facing[1] * b]
    }

    fn tunnel_span(&self, from: Pt, from_z: f64, p: Pt) -> Option<(f64, f64)> {
        let d = geom::sub(self.chamber, from);
        let len = geom::len(d).max(1e-4);
        let dir = geom::mul(d, 1.0 / len);
        let rel = geom::sub(p, from);
        let s = geom::dot(rel, dir);
        let lat = geom::cross(dir, rel).abs();
        let hw = if self.is_box || s < DEN_MOUTH_FUNNEL_M {
            (self.entrance_w * 0.85).max(0.45)
        } else {
            self.tunnel_r() + DEN_TUNNEL_SLACK_M
        };
        let min_s = if self.is_box { -0.25 } else { -0.45 };
        if s < min_s - EPS || s > len + EPS || lat > hw + EPS {
            return None;
        }
        let t = if self.is_box {
            ((s + 0.25) / (len * 0.65).max(0.45)).clamp(0.0, 1.0)
        } else {
            (s / (len - self.depth * 0.5).clamp(0.3, DEN_TUNNEL_RAMP_M)).clamp(0.0, 1.0)
        };
        let fz = from_z + (self.floor_z - from_z) * t;
        let cz = (fz + (self.ceil_z - self.floor_z).max(0.45)).max(from_z + 0.35);
        Some((fz, cz))
    }

    fn chamber_holds(&self, p: Pt) -> bool {
        let dc = geom::sub(p, self.chamber);
        let fwd_c = geom::dot(dc, self.facing);
        let lat_c = geom::dot(dc, self.side());
        if self.is_box {
            fwd_c <= self.depth * 0.35 + EPS && fwd_c >= -self.depth * 0.55 - EPS && lat_c.abs() <= self.width * 0.55 + EPS
        } else {
            let reach = |x: f64| (x * 0.5 - DEN_WALL_CLEAR_M).max(x * 0.25);
            fwd_c.abs() <= reach(self.depth) + EPS && lat_c.abs() <= reach(self.width) + EPS
        }
    }

    pub fn in_chamber(&self, p: Pt, z: f64) -> bool {
        self.chamber_holds(p) && z >= self.floor_z - 0.35 && z <= self.ceil_z + 0.25
    }

    pub fn opening_at(&self, p: Pt) -> bool {
        std::iter::once(self.mouth).chain(self.holes.iter().map(|h| h.0)).any(|from| {
            let d = geom::sub(self.chamber, from);
            let dir = geom::mul(d, 1.0 / geom::len(d).max(1e-4));
            let rel = geom::sub(p, from);
            let s = geom::dot(rel, dir);
            let min_s = if self.is_box { -0.25 } else { -0.45 };
            s >= min_s - EPS && s <= DEN_MOUTH_FUNNEL_M + EPS && geom::cross(dir, rel).abs() <= (self.entrance_w * 0.85).max(0.45) + EPS
        })
    }

    pub fn span_at(&self, p: Pt) -> Option<(f64, f64)> {
        if self.chamber_holds(p) {
            return Some((self.floor_z + self.bed_at(p), self.ceil_z));
        }
        std::iter::once((self.mouth, self.mouth_z)).chain(self.holes.iter().copied()).find_map(|(from, from_z)| self.tunnel_span(from, from_z, p))
    }

    pub fn contains_at(&self, p: Pt, z: f64) -> bool {
        self.span_at(p).is_some_and(|(f, c)| z >= f - 0.35 && z <= c + 0.25)
    }
}

const DEN_MIN_H_M: f64 = 0.32;
const BED_ROOM_SHARE: f64 = 0.38;
const DEN_WALL_CLEAR_M: f64 = 0.1;
const DEN_MOUTH_FUNNEL_M: f64 = 0.4;
const DEN_TUNNEL_SLACK_M: f64 = 0.06;
const DEN_TUNNEL_RAMP_M: f64 = 2.0;

#[derive(Clone, Debug)]
pub struct DrainPipe {
    pub a: usize,
    pub b: usize,
    pub radius: f64,
    pub from_z: f64,
    pub to_z: f64,
    pub kind: String,
}

impl DrainPipe {
    pub fn walk_half_width(&self) -> f64 {
        (self.radius * 0.78).max(0.10).min(self.radius * 0.94)
    }

    pub fn invert_rise(&self, lat: f64) -> f64 {
        let flat = self.radius * 0.42;
        let a = lat.abs();
        if a <= flat {
            return 0.0;
        }
        let r = self.radius;
        let y_flat = r - (r * r - flat * flat).max(0.0).sqrt();
        let y_lat = r - (r * r - a.min(r * 0.96).powi(2)).max(0.0).sqrt();
        (y_lat - y_flat).max(0.0)
    }

    pub fn local(&self, nodes: &[DrainNode], p: Pt) -> Option<(f64, f64, f64, f64)> {
        let a = nodes[self.a].chamber_pos();
        let b = nodes[self.b].chamber_pos();
        let d = geom::sub(b, a);
        let len = geom::len(d);
        if len < 1e-4 {
            return None;
        }
        let u = geom::mul(d, 1.0 / len);
        let rel = geom::sub(p, a);
        let s = geom::dot(rel, u);
        let lat = geom::cross(u, rel);
        let hw = self.walk_half_width();
        if s < -EPS || s > len + EPS || lat.abs() > hw + EPS {
            return None;
        }
        let t = (s / len).clamp(0.0, 1.0);
        let base_z = self.from_z + (self.to_z - self.from_z) * t;
        let floor_z = base_z + self.invert_rise(lat);
        let arch = (self.radius * self.radius - lat * lat).max(0.0).sqrt();
        let ceil_z = base_z + self.radius + arch;
        Some((t, lat, floor_z, ceil_z))
    }

    pub fn contains_at(&self, nodes: &[DrainNode], p: Pt, z: f64) -> bool {
        self.local(nodes, p).is_some_and(|(_, _, f, c)| z >= f - 0.45 && z <= c + 0.25)
    }
}

#[derive(Clone, Debug)]
pub struct UnderpassZone {
    pub a: Pt,
    pub b: Pt,
    pub dir: Pt,
    pub len: f64,
    pub half_width: f64,
    pub floor_a_z: f64,
    pub floor_b_z: f64,
    pub clear_h: f64,
}

impl UnderpassZone {
    pub fn local(&self, p: Pt) -> Option<(f64, f64, f64)> {
        let rel = geom::sub(p, self.a);
        let s = geom::dot(rel, self.dir);
        let lat = geom::cross(self.dir, rel);
        if s < -EPS || s > self.len + EPS || lat.abs() > self.half_width + EPS {
            return None;
        }
        let t = (s / self.len.max(1e-4)).clamp(0.0, 1.0);
        let f = self.floor_a_z + (self.floor_b_z - self.floor_a_z) * t;
        Some((t, f, f + self.clear_h))
    }
}

#[derive(Clone, Debug)]
pub struct PassageZone {
    pub a: Pt,
    pub b: Pt,
    pub dir: Pt,
    pub len: f64,
    pub half_width: f64,
    pub height: f64,
    pub building: Option<usize>,
}

impl PassageZone {
    pub fn contains_2d(&self, p: Pt, pad: f64) -> bool {
        let rel = geom::sub(p, self.a);
        let s = geom::dot(rel, self.dir);
        let lat = geom::cross(self.dir, rel);
        s >= -pad && s <= self.len + pad && lat.abs() <= self.half_width + pad
    }
}

#[derive(Clone, Debug)]
pub struct StairwellCut {
    pub level_z: f64,
    pub from: Pt,
    pub to: Pt,
    pub half_w: f64,
}

#[derive(Clone, Debug)]
pub enum RoofShape {
    Planes {
        planes: Vec<[f64; 3]>,
        eave: f64,
        rise: f64,
        top: f64,
    },
    Faces {
        faces: Vec<(Vec<Pt>, [f64; 3])>,
    },
}

impl RoofShape {
    fn eval_planes(planes: &[[f64; 3]], p: Pt) -> (f64, [f64; 2]) {
        let mut best_v = f64::INFINITY;
        let mut best_s = [0.0, 0.0];
        for c in planes {
            let v = c[0] + c[1] * p[0] + c[2] * p[1];
            if v < best_v {
                best_v = v;
                best_s = [c[1], c[2]];
            }
        }
        (best_v, best_s)
    }

    pub fn height_at(&self, p: Pt, fallback: f64) -> f64 {
        match self {
            RoofShape::Planes { planes, eave, rise, top } => {
                if planes.is_empty() || *top <= 1e-9 {
                    return fallback;
                }
                let share = Self::eval_planes(planes, p).0.clamp(0.0, *top);
                eave + rise * (share / top)
            }
            RoofShape::Faces { faces } => {
                let mut best: Option<f64> = None;
                for (ring, pl) in faces {
                    if geom::inside(p, ring) {
                        let z = pl[0] + pl[1] * p[0] + pl[2] * p[1];
                        if best.is_none_or(|b| z > b) {
                            best = Some(z);
                        }
                    }
                }
                best.unwrap_or(fallback)
            }
        }
    }

    pub fn downhill(&self, p: Pt) -> Option<Pt> {
        let s = match self {
            RoofShape::Planes { planes, .. } if !planes.is_empty() => Self::eval_planes(planes, p).1,
            RoofShape::Faces { faces } => faces
                .iter()
                .filter(|(ring, _)| geom::inside(p, ring))
                .map(|(_, pl)| (pl[0] + pl[1] * p[0] + pl[2] * p[1], [pl[1], pl[2]]))
                .max_by(|a, b| a.0.total_cmp(&b.0))?
                .1,
            _ => return None,
        };
        let l = (s[0] * s[0] + s[1] * s[1]).sqrt();
        (l > 1e-5).then_some([-s[0] / l, -s[1] / l])
    }
}

fn build_roof_shape(b: &map::schema::Building, z: f64, ring: &[Pt]) -> Option<RoofShape> {
    if !b.roof_faces.is_empty() {
        let mut faces = Vec::new();
        for rf in &b.roof_faces {
            if rf.ring.len() < 3 {
                continue;
            }
            let r2: Vec<Pt> = rf.ring.iter().map(|p| [p[0], p[1]]).collect();
            let a = rf.ring[0];
            let mut best_n: Option<[f64; 3]> = None;
            let mut best_area = 0.0;
            for i in 1..rf.ring.len() - 1 {
                let c = rf.ring[i];
                let d = rf.ring[i + 1];
                let ux = c[0] - a[0];
                let uy = c[1] - a[1];
                let uz = c[2] - a[2];
                let vx = d[0] - a[0];
                let vy = d[1] - a[1];
                let vz = d[2] - a[2];
                let nx = uy * vz - uz * vy;
                let ny = uz * vx - ux * vz;
                let nz = ux * vy - uy * vx;
                let area = (nx * nx + ny * ny + nz * nz).sqrt();
                if area > best_area && nz.abs() > 1e-6 {
                    best_area = area;
                    let sgn = if nz < 0.0 { -1.0 } else { 1.0 };
                    best_n = Some([nx * sgn, ny * sgn, nz * sgn]);
                }
            }
            if let Some(n) = best_n {
                let ax = -n[0] / n[2];
                let ay = -n[1] / n[2];
                let c0 = z + a[2] - ax * a[0] - ay * a[1];
                faces.push((r2, [c0, ax, ay]));
            }
        }
        if !faces.is_empty() {
            return Some(RoofShape::Faces { faces });
        }
    }
    let rise = b.ridge - b.eave;
    if rise <= 0.01 || ring.len() < 3 {
        return None;
    }
    let (ridge_share, hip_from, apex, is_shed, profile): (f64, f64, bool, bool, &[[f64; 2]]) = match b.roof.as_str() {
        "gabled" => (0.5, 1.0, false, false, &[[0.0, 0.0], [1.0, 1.0]]),
        "hipped" | "sloped" => (0.5, 0.0, false, false, &[[0.0, 0.0], [1.0, 1.0]]),
        "half-hipped" => (0.5, 0.5, false, false, &[[0.0, 0.0], [1.0, 1.0]]),
        "pyramidal" => (0.5, 0.0, true, false, &[[0.0, 0.0], [1.0, 1.0]]),
        "gambrel" => (0.5, 1.0, false, false, &[[0.0, 0.0], [0.3, 0.6], [1.0, 1.0]]),
        "mansard" => (0.5, 0.0, false, false, &[[0.0, 0.0], [0.2, 0.75], [1.0, 1.0]]),
        "saltbox" => (0.35, 1.0, false, false, &[[0.0, 0.0], [1.0, 1.0]]),
        "double_saltbox" => (0.35, 0.5, false, false, &[[0.0, 0.0], [1.0, 1.0]]),
        "quadruple_saltbox" => (0.35, 0.0, false, false, &[[0.0, 0.0], [1.0, 1.0]]),
        "skillion" => (0.5, 1.0, false, true, &[[0.0, 0.0], [1.0, 1.0]]),
        "flat" | "" | "dome" | "onion" | "cone" | "round" => return None,
        _ => (0.5, 0.0, false, false, &[[0.0, 0.0], [1.0, 1.0]]),
    };
    let dl = (b.roof_dir[0] * b.roof_dir[0] + b.roof_dir[1] * b.roof_dir[1]).sqrt();
    let d = if dl > 1e-6 { [b.roof_dir[0] / dl, b.roof_dir[1] / dl] } else { [1.0, 0.0] };
    let n = [-d[1], d[0]];
    let span = |u: Pt| {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for p in ring {
            let v = p[0] * u[0] + p[1] * u[1];
            lo = lo.min(v);
            hi = hi.max(v);
        }
        ((lo + hi) * 0.5, ((hi - lo) * 0.5).max(1e-6))
    };
    let (tr, w) = span(n);
    let (sr, hl) = span(d);
    let lines: Vec<[f64; 2]> = profile
        .windows(2)
        .map(|seg| {
            let ([q0, h0], [q1, h1]) = (seg[0], seg[1]);
            let k = (h1 - h0) / (q1 - q0);
            [h0 - k * q0, k]
        })
        .collect();
    let mut planes = Vec::new();
    let mut add = |c: f64, al: f64, be: f64, up: f64| {
        for &[a, k] in &lines {
            let (cc, aal, bbe) = (a + up + k * c, k * al, k * be);
            planes.push([cc - aal * tr - bbe * sr, aal * n[0] + bbe * d[0], aal * n[1] + bbe * d[1]]);
        }
    };
    if is_shed {
        add(0.5, 0.0, -1.0 / (2.0 * hl), 0.0);
    } else {
        add(1.0 / (2.0 * ridge_share), 1.0 / (2.0 * w * ridge_share), 0.0, 0.0);
        add(1.0 / (2.0 * (1.0 - ridge_share)), -1.0 / (2.0 * w * (1.0 - ridge_share)), 0.0, 0.0);
        if hip_from < 1.0 {
            let e = if apex { hl } else { w.min(hl) };
            add(hl / e, 0.0, -1.0 / e, hip_from);
            add(hl / e, 0.0, 1.0 / e, hip_from);
        }
    }
    let mut max_share = 0.0f64;
    for p in ring {
        max_share = max_share.max(RoofShape::eval_planes(&planes, *p).0);
    }
    let step = (hl.min(w) * 0.1).clamp(0.15, 0.5);
    let mut sample_y = -w;
    while sample_y <= w + 1e-6 {
        let mut sample_x = -hl;
        while sample_x <= hl + 1e-6 {
            let p = [tr * n[0] + sr * d[0] + sample_y * n[0] + sample_x * d[0], tr * n[1] + sr * d[1] + sample_y * n[1] + sample_x * d[1]];
            if geom::inside(p, ring) {
                max_share = max_share.max(RoofShape::eval_planes(&planes, p).0);
            }
            sample_x += step;
        }
        sample_y += step;
    }
    let top = if max_share > 1e-6 { max_share } else { 1.0 };
    Some(RoofShape::Planes { planes, eave: z + b.eave, rise, top })
}

#[derive(Clone, Debug)]
pub struct Solid {
    pub form: Form,
    pub bb: [f64; 4],
    pub base: f64,
    pub top: f64,
    pub ridge: f64,
    pub roof_shape: Option<RoofShape>,
    pub grip: &'static str,
    pub gap: f64,
    pub width: f64,
    pub perch: f64,
    pub doors: Vec<(Pt, f64)>,
    pub owner: Owner,
    pub see_through: f64,
    pub building: Option<usize>,
    pub slope: Option<(Pt, Pt, f64, f64)>,
    pub smooth_pipe: bool,
    pub load_kg: f64,
    pub roof_pitch_deg: f64,
    pub grounded: bool,
}

impl Solid {
    pub fn new(form: Form, base: f64, top: f64, grip: &'static str, owner: Owner) -> Solid {
        let bb = form_bb(&form);
        Solid {
            form,
            bb,
            base,
            top,
            ridge: top,
            roof_shape: None,
            grip,
            gap: 0.0,
            width: 0.0,
            perch: 0.0,
            doors: vec![],
            owner,
            see_through: 0.0,
            building: None,
            slope: None,
            smooth_pipe: false,
            load_kg: 0.0,
            roof_pitch_deg: 0.0,
            grounded: false,
        }
    }

    pub fn top_at(&self, p: Pt) -> f64 {
        if let Some((a, b, za, zb)) = self.slope {
            let ab = geom::sub(b, a);
            let l2 = geom::dot(ab, ab);
            let t = if l2 > 1e-8 { (geom::dot(geom::sub(p, a), ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
            return za + (zb - za) * t;
        }
        if let Some(rs) = &self.roof_shape {
            return rs.height_at(p, self.top);
        }
        match &self.form {
            Form::Ring { ring, inner } if self.ridge > self.top && *inner > 0.0 => {
                self.top + (self.ridge - self.top) * (geom::ring_closest(p, ring).1 / inner).min(1.0)
            }
            _ => self.top,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub solid: usize,
    pub normal: Pt,
    pub top: f64,
    pub pen: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Probe {
    pub r: f64,
    pub z0: f64,
    pub z1: f64,
    pub squeeze: f64,
    pub opens: bool,
    pub enter: bool,
    pub indoor: Option<usize>,
}

struct LiftRing {
    vertices: Vec<Pt>,
    bb: [f64; 4],
    rows: Vec<Vec<u32>>,
    scale: f64,
}

impl LiftRing {
    fn new(mut vertices: Vec<Pt>) -> Self {
        vertices.truncate(geom::open_ring_slice(&vertices).len());
        let (lo, hi) = geom::bbox(vertices.iter());
        let count = if vertices.len() >= 64 { (vertices.len() / 4).min(1024) } else { 0 };
        let scale = count as f64 / (hi[1] - lo[1]).max(1.0);
        let mut ring = Self { vertices, bb: [lo[0], lo[1], hi[0], hi[1]], rows: vec![Vec::new(); count], scale };
        if count > 0 {
            let n = ring.vertices.len();
            let mut budget = n * 12;
            for i in 0..n {
                let a = ring.row(ring.vertices[i][1]);
                let b = ring.row(ring.vertices[(i + 1) % n][1]);
                let len = a.abs_diff(b) + 1;
                if len > budget {
                    ring.rows = Vec::new();
                    break;
                }
                budget -= len;
                for row in &mut ring.rows[a.min(b)..=a.max(b)] {
                    row.push(i as u32);
                }
            }
        }
        ring
    }

    fn row(&self, y: f64) -> usize {
        (((y - self.bb[1]) * self.scale) as usize).min(self.rows.len() - 1)
    }

    fn contains(&self, p: Pt) -> bool {
        let [x0, y0, x1, y1] = self.bb;
        if p[0] < x0 || p[0] > x1 || p[1] < y0 || p[1] > y1 {
            return false;
        }
        if self.rows.is_empty() {
            return geom::inside(p, &self.vertices);
        }
        let mut inside = false;
        for &i in &self.rows[self.row(p[1])] {
            let i = i as usize;
            let next = if i + 1 == self.vertices.len() { 0 } else { i + 1 };
            inside ^= geom::crosses_ray(p, self.vertices[i], self.vertices[next]);
        }
        inside
    }
}

struct LiftSurface {
    ring: LiftRing,
    holes: Vec<LiftRing>,
    lift: f64,
}

struct LiftGrid {
    surfaces: Vec<LiftSurface>,
    origin: Pt,
    inv_cell: f64,
    n: [usize; 2],
    offsets: Vec<u32>,
    items: Vec<u32>,
}

impl LiftGrid {
    fn new(map: &Map, d: &Def) -> LiftGrid {
        let mut surfaces = Vec::new();
        let mut lo = [-map.meta.half_size, -map.meta.half_size];
        let mut hi = [map.meta.half_size, map.meta.half_size];
        for s in &map.surfaces {
            if d.water_kinds.iter().any(|k| *k == s.kind) {
                continue;
            }
            let lift = map::ground::physical_lift(&s.kind, s.lift);
            if lift <= 0.0 {
                continue;
            }
            for poly in map::gx::poly_of(&s.rings).0 {
                let ring: Vec<Pt> = poly.exterior().0.iter().map(|p| [p.x, p.y]).collect();
                let ring = LiftRing::new(ring);
                if ring.vertices.len() < 3 {
                    continue;
                }
                let holes = poly.interiors().iter().map(|h| LiftRing::new(h.0.iter().map(|p| [p.x, p.y]).collect())).collect();
                lo[0] = lo[0].min(ring.bb[0]);
                lo[1] = lo[1].min(ring.bb[1]);
                hi[0] = hi[0].max(ring.bb[2]);
                hi[1] = hi[1].max(ring.bb[3]);
                surfaces.push(LiftSurface { ring, holes, lift });
            }
        }
        let cell = d.cell_m.max(1.0);
        let inv_cell = 1.0 / cell;
        let n = [((hi[0] - lo[0]) * inv_cell).ceil().max(1.0) as usize + 1, ((hi[1] - lo[1]) * inv_cell).ceil().max(1.0) as usize + 1];
        let cell_of = |p: Pt| -> (usize, usize) {
            let i = (((p[0] - lo[0]) * inv_cell).floor().max(0.0) as usize).min(n[0] - 1);
            let j = (((p[1] - lo[1]) * inv_cell).floor().max(0.0) as usize).min(n[1] - 1);
            (i, j)
        };
        let (offsets, items) = build_csr_grid(
            n[0] * n[1],
            n[0],
            &cell_of,
            surfaces.iter().enumerate().map(|(idx, sf)| (idx as u32, sf.ring.bb)),
        );
        LiftGrid { surfaces, origin: lo, inv_cell, n, offsets, items }
    }

    #[inline]
    fn at(&self, p: Pt) -> f64 {
        if self.offsets.is_empty() {
            return 0.0;
        }
        let ix = (p[0] - self.origin[0]) * self.inv_cell;
        let iy = (p[1] - self.origin[1]) * self.inv_cell;
        if ix < 0.0 || iy < 0.0 {
            return 0.0;
        }
        let i = ix as usize;
        let j = iy as usize;
        if i >= self.n[0] || j >= self.n[1] {
            return 0.0;
        }
        let c = j * self.n[0] + i;
        let mut best = 0.0f64;
        for &idx in &self.items[self.offsets[c] as usize..self.offsets[c + 1] as usize] {
            let sf = &self.surfaces[idx as usize];
            if sf.lift > best && sf.ring.contains(p) && !sf.holes.iter().any(|h| h.contains(p)) {
                best = sf.lift;
            }
        }
        best
    }
}

pub struct Solids {
    pub list: Vec<Solid>,
    pub dynamic: Vec<Solid>,
    pub water: Vec<Vec<Pt>>,
    water_bb: Vec<[f64; 4]>,
    water_offsets: Vec<u32>,
    water_items: Vec<u32>,
    lifts: LiftGrid,
    terrain: Option<map::ground::Ground>,
    cell: f64,
    inv_cell: f64,
    origin: Pt,
    n: [usize; 2],
    cell_offsets: Vec<u32>,
    cell_items: Vec<u32>,
    high_offsets: Vec<u32>,
    high_items: Vec<u32>,
    sight_offsets: Vec<u32>,
    sight_items: Vec<u32>,
    building_solid: Vec<Option<usize>>,
    building_solids: Vec<Vec<u32>>,
    indoor_offsets: Vec<u32>,
    indoor_items: Vec<u32>,
    building_cell_offsets: Vec<u32>,
    building_cell_items: Vec<u32>,
    pub building_entries: Vec<Vec<BuildingEntry>>,
    pub store_open: Vec<bool>,
    pub cavities: Vec<Vec<WallCavity>>,
    pub stairwells: Vec<Vec<StairwellCut>>,
    pub drain_nodes: Vec<DrainNode>,
    pub drain_pipes: Vec<DrainPipe>,
    drain_node_offsets: Vec<u32>,
    drain_node_items: Vec<u32>,
    drain_pipe_offsets: Vec<u32>,
    drain_pipe_items: Vec<u32>,
    pub den_burrows: Vec<DenBurrow>,
    burrow_offsets: Vec<u32>,
    burrow_items: Vec<u32>,
    pub underpasses: Vec<UnderpassZone>,
    underpass_offsets: Vec<u32>,
    underpass_items: Vec<u32>,
    pub passages: Vec<PassageZone>,
    passage_offsets: Vec<u32>,
    passage_items: Vec<u32>,
    pub wire_verts: Vec<(Pt, f64, usize)>,
    wire_vert_offsets: Vec<u32>,
    wire_vert_items: Vec<u32>,
}

pub fn passage_fits(t: &Traits, e: &BuildingEntry, store_open: bool, want_enter: bool) -> bool {
    match e.kind {
        EntryKind::OpenDoor => {
            if t.person {
                want_enter || e.open || (e.is_shop && store_open)
            } else {
                (e.open || (e.is_shop && store_open)) && t.squeeze <= e.width + EPS && t.height <= e.height + EPS
            }
        }
        EntryKind::DoorGap | EntryKind::GarageDoorGap => {
            !t.person && t.squeeze <= e.height.min(e.width) + EPS
        }
        EntryKind::CatFlap
        | EntryKind::OpenWindow
        | EntryKind::AjarWindow
        | EntryKind::WallVent
        | EntryKind::AirBrick
        | EntryKind::PipeHole
        | EntryKind::CrawlVent
        | EntryKind::BasementWindow
        | EntryKind::RoofVent
        | EntryKind::SoffitVent => {
            !t.person && t.squeeze <= e.width.min(e.height) + EPS
        }
    }
}

pub fn passage_fits_probe(p: &Probe, e: &BuildingEntry, store_open: bool) -> bool {
    let h = (p.z1 - p.z0).max(0.05);
    match e.kind {
        EntryKind::OpenDoor => {
            if p.opens {
                p.enter || e.open || (e.is_shop && store_open)
            } else {
                (e.open || (e.is_shop && store_open)) && p.squeeze <= e.width + EPS && h <= e.height + EPS
            }
        }
        EntryKind::OpenWindow => {
            !p.opens && p.squeeze <= e.width.min(e.height) + EPS
        }
        EntryKind::DoorGap | EntryKind::GarageDoorGap => {
            !p.opens && (p.enter || p.indoor.is_some()) && p.squeeze <= e.height.min(e.width) + EPS
        }
        EntryKind::CatFlap
        | EntryKind::AjarWindow
        | EntryKind::WallVent
        | EntryKind::AirBrick
        | EntryKind::PipeHole
        | EntryKind::CrawlVent
        | EntryKind::BasementWindow
        | EntryKind::RoofVent
        | EntryKind::SoffitVent => {
            !p.opens && (p.enter || p.indoor.is_some()) && p.squeeze <= e.width.min(e.height) + EPS
        }
    }
}

fn bounds(f: &Form) -> (Pt, Pt) {
    match f {
        Form::Ring { ring, .. } => geom::bbox(ring.iter()),
        Form::Line { a, b, half } => {
            let (lo, hi) = geom::bbox([*a, *b].iter());
            ([lo[0] - half, lo[1] - half], [hi[0] + half, hi[1] + half])
        }
        Form::Disc { c, r } => ([c[0] - r, c[1] - r], [c[0] + r, c[1] + r]),
        Form::Rect { c, u, half } => {
            let ex = u[0].abs() * half[0] + u[1].abs() * half[1];
            let ey = u[1].abs() * half[0] + u[0].abs() * half[1];
            ([c[0] - ex, c[1] - ey], [c[0] + ex, c[1] + ey])
        }
    }
}

fn inner_reach(ring: &[Pt], step: f64) -> f64 {
    let (lo, hi) = geom::bbox(ring.iter());
    let mut best: f64 = 0.0;
    let mut y = lo[1] + step * 0.5;
    while y < hi[1] {
        let mut x = lo[0] + step * 0.5;
        while x < hi[0] {
            if geom::inside([x, y], ring) {
                best = best.max(geom::ring_closest([x, y], ring).1);
            }
            x += step;
        }
        y += step;
    }
    best.max(step * 0.5)
}

fn table<'a>(t: &'a std::collections::BTreeMap<String, String>, k: &str) -> &'a str {
    t.get(k).or_else(|| t.get("unknown")).map(String::as_str).unwrap_or("none")
}

pub(crate) fn form_bb(f: &Form) -> [f64; 4] {
    let (lo, hi) = bounds(f);
    [lo[0], lo[1], hi[0], hi[1]]
}

fn is_groundcover_prop(kind: &str) -> bool {
    matches!(
        kind,
        "daisy" | "clover" | "kerb_weed" | "leaf_litter" | "puddle" | "flower_clump" | "fern" | "bramble"
    )
}

fn barrier_see_through(br: &map::schema::Barrier, gap: f64) -> f64 {
    if matches!(br.form.as_str(), "panel" | "solid" | "wall" | "hedge") || br.kind == "hedge" || (br.kind == "wall" && br.form.is_empty()) {
        0.0
    } else if matches!(br.form.as_str(), "chain_link" | "mesh" | "railing" | "picket" | "wire" | "rail" | "guard_rail" | "chain") {
        br.see_through.unwrap_or(gap.max(0.6).min(1.0))
    } else {
        br.see_through.unwrap_or(gap.min(1.0))
    }
}

fn burrow_boxes(den_burrows: &[DenBurrow]) -> impl Iterator<Item = (u32, [f64; 4])> + Clone + '_ {
    den_burrows.iter().enumerate().map(|(idx, db)| {
        let pad = db.width.max(db.depth) + 1.2;
        let (lo, hi) = geom::bbox([db.mouth, db.chamber].iter().chain(db.holes.iter().map(|(h, _)| h)));
        (idx as u32, [lo[0] - pad, lo[1] - pad, hi[0] + pad, hi[1] + pad])
    })
}

fn build_csr_grid(
    num_cells: usize,
    nx: usize,
    cell_of: &impl Fn(Pt) -> (usize, usize),
    items: impl Iterator<Item = (u32, [f64; 4])> + Clone,
) -> (Vec<u32>, Vec<u32>) {
    let mut counts = vec![0u32; num_cells];
    let mut any = false;
    for (_, bb) in items.clone() {
        any = true;
        let (i0, j0) = cell_of([bb[0], bb[1]]);
        let (i1, j1) = cell_of([bb[2], bb[3]]);
        for j in j0..=j1 {
            let row = j * nx;
            for k in i0..=i1 {
                counts[row + k] += 1;
            }
        }
    }
    if !any {
        return (Vec::new(), Vec::new());
    }
    let mut offsets = Vec::with_capacity(num_cells + 1);
    let mut acc = 0u32;
    offsets.push(0);
    for c in 0..num_cells {
        acc += counts[c];
        offsets.push(acc);
    }
    let mut flat = vec![0u32; acc as usize];
    let mut cursor = offsets[..num_cells].to_vec();
    for (idx, bb) in items {
        let (i0, j0) = cell_of([bb[0], bb[1]]);
        let (i1, j1) = cell_of([bb[2], bb[3]]);
        for j in j0..=j1 {
            let row = j * nx;
            for k in i0..=i1 {
                let c = row + k;
                let pos = cursor[c] as usize;
                flat[pos] = idx;
                cursor[c] = (pos + 1) as u32;
            }
        }
    }
    (offsets, flat)
}

fn parse_attr_f64(p: &Prop, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| p.attrs.get(*k).and_then(|v| v.parse::<f64>().ok())).filter(|v| v.is_finite() && *v > 0.0)
}

fn furniture_dims(p: &Prop) -> (f64, f64, f64, f64) {
    let (dw, dd, dh): (f64, f64, f64) = match p.kind.as_str() {
        "sofa" | "couch" => (2.0, 0.9, 0.85),
        "armchair" => (0.9, 0.85, 0.85),
        "bed" => (2.0, 1.5, 0.60),
        "table" | "dining_table" => (1.5, 0.9, 0.75),
        "desk" | "school_desk" => (1.3, 0.7, 0.75),
        "chair" => (0.48, 0.48, 0.45),
        "coffee_table" => (1.1, 0.6, 0.42),
        "workbench" => (1.6, 0.7, 0.90),
        "counter" | "kitchen_counter" | "worktop" | "service_counter" | "shop_counter" => (1.8, 0.65, 0.90),
        "fridge" | "refrigerator" => (0.7, 0.7, 1.80),
        "stove" | "oven" => (0.7, 0.65, 0.90),
        "pantry" | "larder" | "cupboard" | "wardrobe" => (0.9, 0.6, 2.00),
        "bookcase" | "shelving" => (1.0, 0.38, 1.85),
        "shop_shelf" => (2.0, 0.55, 1.60),
        "dresser" => (1.0, 0.5, 0.85),
        "tv_unit" | "nightstand" => (0.8, 0.45, 0.52),
        "toilet" => (0.45, 0.65, 0.42),
        "bath" | "bathtub" => (1.7, 0.75, 0.55),
        "sink" | "basin" => (0.65, 0.55, 0.88),
        "shower" => (0.9, 0.9, 2.00),
        "washer" => (0.65, 0.65, 0.85),
        "furnace" | "water_heater" => (0.7, 0.7, 1.50),
        "boxes" => (0.8, 0.7, 0.85),
        "kitchen_bin" => (0.36, 0.36, 0.62),
        _ => (0.75, 0.65, 0.75),
    };
    let open_under = crate::body::def().indoor.open_under.get(&p.kind).copied().unwrap_or(0.0);
    let w = parse_attr_f64(p, &["w", "width", "length"]).unwrap_or(dw);
    let d = parse_attr_f64(p, &["d", "depth"]).unwrap_or(dd);
    let h = if p.height > 0.0 { p.height } else { dh };
    (w, d, h, open_under.min((h - 0.08).max(0.0)))
}

fn push_prop_solids(i: usize, p: &Prop, z: f64, d: &'static Def, out: &mut Vec<Solid>) {
    let h = if p.height > 0.0 { p.height } else { 0.8 };
    let u = [p.yaw.cos(), -p.yaw.sin()];
    let perp = geom::perp(u);
    let at = |s: f64, t: f64| [p.p[0] + u[0] * s + perp[0] * t, p.p[1] + u[1] * s + perp[1] * t];
    let grip = d.prop_grip.get(&p.kind).map(String::as_str).unwrap_or("none");
    let add_rect = |out: &mut Vec<Solid>, c: Pt, hw: f64, hd: f64, lo: f64, hi: f64, gr: &'static str, st: f64| {
        let mut s = Solid::new(Form::Rect { c, u, half: [hw, hd] }, z + lo, z + hi, gr, Owner::Prop(i));
        s.width = (hw.min(hd)) * 2.0;
        s.see_through = st;
        out.push(s);
    };
    let add_disc = |out: &mut Vec<Solid>, c: Pt, r: f64, lo: f64, hi: f64, gr: &'static str, st: f64| {
        let mut s = Solid::new(Form::Disc { c, r }, z + lo, z + hi, gr, Owner::Prop(i));
        s.width = r * 2.0;
        s.see_through = st;
        out.push(s);
    };
    let aw = parse_attr_f64(p, &["w", "width", "length"]);
    let ad = parse_attr_f64(p, &["d", "depth"]);
    match p.kind.as_str() {
        "bench" | "park_bench" => {
            let w = aw.unwrap_or(1.7);
            let dp = ad.unwrap_or(0.5);
            add_rect(out, p.p, w * 0.5, dp * 0.5, 0.38, 0.48, "rails", 1.0);
            add_rect(out, at(0.0, -dp * 0.42), w * 0.5, 0.05, 0.48, h.max(0.82), "rails", 1.0);
        }
        "picnic_table" => {
            let w = aw.unwrap_or(1.8);
            let dp = ad.unwrap_or(0.76);
            add_rect(out, p.p, w * 0.5, dp * 0.5, 0.66, h.max(0.75), "rails", 1.0);
            for side in [-1.0, 1.0] {
                add_rect(out, at(0.0, side * (dp * 0.5 + 0.34)), w * 0.5, 0.14, 0.38, 0.46, "rails", 1.0);
            }
        }
        "garden_table" => {
            let w = aw.unwrap_or(1.20);
            let dp = ad.unwrap_or(0.80);
            let top_h = h.max(0.74);
            add_rect(out, p.p, w * 0.5, dp * 0.5, 0.65, top_h, "rails", 1.0);
            for sx in [-w * 0.44, w * 0.44] {
                for sy in [-dp * 0.42, dp * 0.42] {
                    add_disc(out, at(sx, sy), 0.04, 0.0, top_h, "rails", 1.0);
                }
            }
        }
        "woodpile" => {
            let w = aw.unwrap_or(2.14);
            let dp = ad.unwrap_or(0.80);
            add_rect(out, p.p, w * 0.5, dp * 0.5, 0.0, h.max(1.28), "rough", 0.0);
        }
        "dumpster" | "waste_disposal" => {
            let w = aw.unwrap_or(2.2);
            let dp = ad.unwrap_or(1.35);
            add_rect(out, p.p, w * 0.5, dp * 0.5, 0.0, h.max(1.3), "none", 0.0);
        }
        "transformer" => {
            let w = aw.unwrap_or(2.2);
            let dp = ad.unwrap_or(1.8);
            add_rect(out, p.p, w * 0.5, dp * 0.5, 0.0, h.max(1.95), "rough", 0.0);
        }
        "cabinet" | "street_cabinet" | "electrical_box" => {
            let w = aw.unwrap_or(1.0);
            let dp = ad.unwrap_or(0.45);
            add_rect(out, p.p, w * 0.5, dp * 0.5, 0.0, h.max(1.25), "none", 0.0);
        }
        "bus_stop" if !p.bus_shelter() => {
            add_disc(out, p.p, 0.06, 0.0, 2.72, "rails", 1.0);
            add_rect(out, at(0.0, -0.075), 0.15, 0.04, 1.02, 1.66, "none", 0.0);
            add_rect(out, p.p, 0.035, 0.27, 2.17, 2.69, "none", 0.0);
        }
        "bus_stop" | "shelter" | "bus_shelter" => {
            let w = aw.unwrap_or(if p.bus_shelter() { 4.0 } else { 3.6 });
            let dp = ad.unwrap_or(if p.bus_shelter() { 1.6 } else { 1.4 });
            let rh = if p.bus_shelter() && h <= 1.0 { 2.54 } else { h.max(2.35) };
            add_rect(out, p.p, w * 0.5 + 0.1, dp * 0.5 + 0.15, rh - 0.12, rh, "none", 1.0);
            add_rect(out, at(0.0, -dp * 0.48), w * 0.5, 0.05, 0.0, rh - 0.12, "none", 0.7);
            for side in [-1.0, 1.0] {
                add_rect(out, at(side * (w * 0.5 - 0.05), 0.0), 0.05, dp * 0.45, 0.0, rh - 0.12, "none", 0.7);
            }
            add_rect(out, at(0.0, -dp * 0.25), w * 0.35, 0.18, 0.42, 0.50, "rails", 1.0);
        }
        "swing" => {
            let w = aw.unwrap_or(3.2);
            let rh = h.max(2.35);
            for sx in [-w * 0.5, w * 0.5] {
                for sz in [-0.75, 0.75] {
                    add_disc(out, at(sx, sz), 0.06, 0.0, rh, "rails", 1.0);
                }
            }
            add_rect(out, p.p, w * 0.5, 0.06, rh - 0.10, rh, "rails", 1.0);
        }
        "slide" => {
            let rh = h.max(1.5);
            add_rect(out, at(0.0, -0.75), 0.35, 0.35, rh - 0.08, rh, "rails", 1.0);
            for sx in [-0.32, 0.32] {
                add_disc(out, at(sx, -1.1), 0.04, 0.0, rh + 0.4, "rails", 1.0);
                add_disc(out, at(sx, -0.45), 0.04, 0.0, rh + 0.4, "rails", 1.0);
            }
            let mut chute = Solid::new(Form::Rect { c: at(0.0, 0.9), u: perp, half: [1.3, 0.28] }, z, z + rh, "rails", Owner::Prop(i));
            chute.slope = Some((at(0.0, -0.4), at(0.0, 2.2), z + rh, z + 0.18));
            chute.width = 0.56;
            chute.see_through = 1.0;
            out.push(chute);
        }
        "climbing_frame" | "play_structure" | "play_set" => {
            let w = aw.unwrap_or(2.2);
            let dp = ad.unwrap_or(1.6);
            let rh = h.max(2.2);
            for sx in [-w * 0.45, w * 0.45] {
                for sz in [-dp * 0.45, dp * 0.45] {
                    add_disc(out, at(sx, sz), 0.07, 0.0, rh, "rails", 1.0);
                }
            }
            add_rect(out, p.p, w * 0.45, dp * 0.45, 1.22, 1.32, "rails", 1.0);
            add_rect(out, p.p, w * 0.48, dp * 0.48, rh - 0.12, rh, "rails", 1.0);
        }
        "trampoline" => {
            let r = aw.map(|v| v * 0.5).unwrap_or(1.7);
            add_disc(out, p.p, r, 0.82, 0.92, "rails", 1.0);
        }
        "utility_pole" | "power_pole" | "pole" | "street_lamp" | "flagpole" | "traffic_signal" => {
            let r = d.prop_radius.get(&p.kind).copied().unwrap_or(0.14);
            let gr = d.prop_grip.get(&p.kind).map(String::as_str).unwrap_or("pipe");
            add_disc(out, p.p, r, 0.0, h.max(4.0), gr, 1.0);
        }
        "power_tower" | "pylon" => {
            let half = aw.map(|v| v * 0.5).unwrap_or(1.4);
            let th = h.max(14.0);
            for sx in [-half, half] {
                for sz in [-half, half] {
                    add_disc(out, at(sx, sz), 0.16, 0.0, th, "rails", 1.0);
                }
            }
        }
        "telecom_mast" | "mast" => {
            add_disc(out, p.p, 0.28, 0.0, h.max(12.0), "pipe", 1.0);
            add_rect(out, at(1.0, 0.0), 0.45, 0.35, 0.0, 1.6, "none", 0.0);
        }
        "bicycle_parking" => {
            let w = aw.unwrap_or(2.2);
            let dp = ad.unwrap_or(0.8);
            add_rect(out, p.p, w * 0.5, dp * 0.5, 0.0, h.max(0.85), "rails", 1.0);
        }
        "billboard" => {
            let w = aw.unwrap_or(3.0);
            add_rect(out, p.p, w * 0.5, 0.14, 0.0, h.max(2.6), "none", 0.0);
        }
        "compost" => {
            let w = aw.unwrap_or(0.95);
            add_rect(out, p.p, w * 0.5, w * 0.5, 0.0, h.max(0.85), "rails", 0.0);
        }
        "grease_trap" => {
            add_rect(out, p.p, 0.45, 0.35, 0.0, h.max(1.05), "none", 0.0);
        }
        "coop" | "chicken_coop" => {
            add_rect(out, p.p, 0.85, 0.55, 0.30, h.max(1.15), "rails", 0.0);
        }
        "bbq" | "grill" | "barbecue" => {
            add_rect(out, p.p, 0.55, 0.35, 0.0, h.max(0.95), "none", 1.0);
        }
        "raised_bed" => {
            let [hw, hd, bh] = d.raised_bed;
            add_rect(out, p.p, hw, hd, 0.0, bh, "rough", 1.0);
        }
        "garden_bed" | "planter" | "planter_box" => {
            let w = aw.unwrap_or(1.8);
            let dp = ad.unwrap_or(0.95);
            let bh = if p.height > 0.05 { p.height.clamp(0.25, 0.55) } else { 0.36 };
            add_rect(out, p.p, w * 0.5, dp * 0.5, 0.0, bh, "rough", 1.0);
        }
        _ => {
            if let (Some(w), Some(dp)) = (aw, ad) {
                add_rect(out, p.p, w * 0.5, dp * 0.5, 0.0, h, grip, 1.0);
            } else {
                let r = d.prop_radius.get(&p.kind).copied().unwrap_or(d.prop_radius["default"]);
                add_disc(out, p.p, r, 0.0, h, grip, 1.0);
            }
        }
    }
}

fn rect_closest(c: Pt, u: Pt, half: Pt, p: Pt) -> (Pt, f64) {
    let v = geom::perp(u);
    let rel = geom::sub(p, c);
    let lx = geom::dot(rel, u);
    let ly = geom::dot(rel, v);
    let cx = lx.clamp(-half[0], half[0]);
    let cy = ly.clamp(-half[1], half[1]);
    let q = geom::add(c, geom::add(geom::mul(u, cx), geom::mul(v, cy)));
    if lx.abs() <= half[0] && ly.abs() <= half[1] {
        let dx = half[0] - lx.abs();
        let dy = half[1] - ly.abs();
        let edge_q = if dx < dy {
            geom::add(c, geom::add(geom::mul(u, if lx >= 0.0 { half[0] } else { -half[0] }), geom::mul(v, ly)))
        } else {
            geom::add(c, geom::add(geom::mul(u, lx), geom::mul(v, if ly >= 0.0 { half[1] } else { -half[1] })))
        };
        (edge_q, -dx.min(dy))
    } else {
        (q, geom::dist(p, q))
    }
}

fn rect_covers(c: Pt, u: Pt, half: Pt, p: Pt) -> bool {
    let v = geom::perp(u);
    let rel = geom::sub(p, c);
    geom::dot(rel, u).abs() <= half[0] + EPS && geom::dot(rel, v).abs() <= half[1] + EPS
}

fn rect_seg_cross(c: Pt, u: Pt, half: Pt, a: Pt, b: Pt) -> Option<f64> {
    let v = geom::perp(u);
    let corners = [
        geom::add(c, geom::add(geom::mul(u, -half[0]), geom::mul(v, -half[1]))),
        geom::add(c, geom::add(geom::mul(u, half[0]), geom::mul(v, -half[1]))),
        geom::add(c, geom::add(geom::mul(u, half[0]), geom::mul(v, half[1]))),
        geom::add(c, geom::add(geom::mul(u, -half[0]), geom::mul(v, half[1]))),
    ];
    let mut best: Option<f64> = None;
    for k in 0..4 {
        if let Some((t, _)) = geom::seg_cross(a, b, corners[k], corners[(k + 1) % 4]) {
            best = Some(best.map_or(t, |bt| bt.min(t)));
        }
    }
    best
}

fn opening_kind(kind: &str, attrs: &std::collections::BTreeMap<String, String>) -> Option<EntryKind> {
    match kind {
        "cat_flap" => Some(EntryKind::CatFlap),
        "open_window" => Some(EntryKind::OpenWindow),
        "ajar_window" => Some(EntryKind::AjarWindow),
        "window" => match attrs.get("state").map(String::as_str) {
            Some("open") => Some(EntryKind::OpenWindow),
            Some("ajar") => Some(EntryKind::AjarWindow),
            _ => None,
        },
        "wall_vent" | "vent" => Some(EntryKind::WallVent),
        "air_brick" => Some(EntryKind::AirBrick),
        "pipe_hole" => Some(EntryKind::PipeHole),
        "crawl_vent" => Some(EntryKind::CrawlVent),
        "basement_window" => Some(EntryKind::BasementWindow),
        "roof_vent" => Some(EntryKind::RoofVent),
        "soffit_vent" | "soffit_gap" => Some(EntryKind::SoffitVent),
        "door" if attrs.get("state").is_some_and(|s| s == "open") => Some(EntryKind::OpenDoor),
        _ => None,
    }
}

impl Solids {
    pub fn in_water(&self, p: Pt) -> bool {
        if self.water_offsets.is_empty() {
            return false;
        }
        let c = self.cell_idx(p);
        for &idx in Self::csr_slice(&self.water_offsets, &self.water_items, c) {
            let k = idx as usize;
            let bb = self.water_bb[k];
            if p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3] && geom::inside(p, &self.water[k]) {
                return true;
            }
        }
        false
    }

    pub fn in_water_at(&self, p: Pt, z: f64) -> bool {
        if self.in_underpass(p, z).is_some() {
            return false;
        }
        if self.in_drain(p, z) {
            return false;
        }
        self.in_water(p)
    }

    pub fn surface_lift_at(&self, p: Pt) -> f64 {
        self.lifts.at(p)
    }

    pub fn ground(&self, p: Pt) -> f64 {
        self.terrain.as_ref().map_or(0.0, |t| t.at(p)) + self.lifts.at(p)
    }

    pub fn set_store_open(&mut self, building: usize, open: bool) {
        if let Some(slot) = self.store_open.get_mut(building) {
            *slot = open;
        }
    }

    pub fn is_store_open(&self, building: usize) -> bool {
        self.store_open.get(building).copied().unwrap_or(false)
    }

    pub fn from_map(map: &Map, layer: &GameLayer, things: &[(Pt, f64, f64)], d: &'static Def) -> Solids {
        let terrain = map::ground::Ground::new(map);
        let lifts = LiftGrid::new(map, d);
        let g = |p: Pt| terrain.as_ref().map_or(0.0, |t| t.at(p)) + lifts.at(p);
        let mut list = Vec::with_capacity(map.buildings.len() * 2 + map.trees.len() + map.props.len() * 2 + layer.cars.len() + things.len() + 128);
        let mut building_solid = vec![None; map.buildings.len()];
        let mut building_entries: Vec<Vec<BuildingEntry>> = vec![vec![]; map.buildings.len()];
        let store_open = vec![false; map.buildings.len()];
        let mut cavities: Vec<Vec<WallCavity>> = vec![vec![]; map.buildings.len()];
        let mut stairwells: Vec<Vec<StairwellCut>> = vec![vec![]; map.buildings.len()];
        let mut wire_verts: Vec<(Pt, f64, usize)> = Vec::new();

        for (i, b) in map.buildings.iter().enumerate() {
            let Some(outer) = b.rings.first() else { continue };
            let ring = geom::open_ring(outer);
            if ring.len() < 3 {
                continue;
            }
            let z = g(ring[0]) + b.base;
            let flat = d.flat_roofs.iter().any(|f| *f == b.roof) || b.ridge <= b.eave;
            let inner = if flat { 0.0 } else { inner_reach(&ring, d.roof_step_m) };
            let pitch_deg = if flat || inner <= 0.0 { 0.0 } else { ((b.ridge - b.eave) / inner).atan().to_degrees() };
            let mut s = Solid::new(Form::Ring { ring: ring.clone(), inner }, z, z + b.eave, table(&d.grip.wall_material, &b.wall_material), Owner::Building(i));
            s.ridge = if flat { s.top } else { z + b.ridge.max(b.eave) };
            s.roof_shape = if flat { None } else { build_roof_shape(b, z, &ring) };
            s.doors = b.doors.iter().map(|dr| (dr.p, dr.width)).collect();
            s.roof_pitch_deg = pitch_deg;
            s.grounded = b.base <= 0.25;
            building_solid[i] = Some(list.len());
            list.push(s);

            for dr in &b.doors {
                let is_shop = dr.kind == "shop" || b.shop;
                let dz = g(dr.p) + b.base;
                building_entries[i].push(BuildingEntry {
                    kind: EntryKind::OpenDoor,
                    p: dr.p,
                    dir: dr.dir,
                    z: dz,
                    width: dr.width.max(0.8),
                    height: dr.height.max(2.0),
                    is_shop,
                    open: b.open,
                });
                if dr.kind == "garage" {
                    building_entries[i].push(BuildingEntry {
                        kind: EntryKind::GarageDoorGap,
                        p: dr.p,
                        dir: dr.dir,
                        z: dz,
                        width: dr.width.max(2.0),
                        height: 0.04,
                        is_shop: false,
                        open: true,
                    });
                } else {
                    building_entries[i].push(BuildingEntry {
                        kind: EntryKind::DoorGap,
                        p: dr.p,
                        dir: dr.dir,
                        z: dz,
                        width: dr.width.max(0.8),
                        height: 0.022,
                        is_shop: false,
                        open: true,
                    });
                }
            }

            let area = geom::ring_area(&ring);
            for o in &b.openings {
                let Some(ek) = opening_kind(&o.kind, &o.attrs) else { continue };
                if o.edge >= ring.len() {
                    continue;
                }
                let a = ring[o.edge];
                let c = ring[(o.edge + 1) % ring.len()];
                let edge_v = geom::sub(c, a);
                let elen = geom::len(edge_v).max(1e-4);
                let eu = geom::mul(edge_v, 1.0 / elen);
                let n0 = geom::perp(eu);
                let out_dir = if area > 0.0 { geom::mul(n0, -1.0) } else { n0 };
                let op = geom::add(a, geom::mul(eu, o.along.clamp(0.0, elen)));
                let (w, h) = match ek {
                    EntryKind::CatFlap => (o.width.max(0.16), o.height.max(0.16)),
                    EntryKind::AjarWindow => (
                        o.width.max(0.35),
                        o.attrs.get("gap").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.12).min(o.height.max(0.12)),
                    ),
                    EntryKind::WallVent | EntryKind::CrawlVent => (o.width.clamp(0.06, 0.08), o.height.clamp(0.06, 0.08)),
                    EntryKind::AirBrick | EntryKind::PipeHole => (o.width.clamp(0.04, 0.05), o.height.clamp(0.04, 0.05)),
                    EntryKind::SoffitVent | EntryKind::RoofVent => (o.width.clamp(0.06, 0.08), o.height.clamp(0.06, 0.08)),
                    _ => (o.width.max(0.5), o.height.max(0.5)),
                };
                building_entries[i].push(BuildingEntry {
                    kind: ek,
                    p: op,
                    dir: out_dir,
                    z: z + o.sill,
                    width: w,
                    height: h,
                    is_shop: false,
                    open: true,
                });
            }

            if !flat && b.ridge > b.eave {
                for k in 0..ring.len() {
                    let a = ring[k];
                    let c = ring[(k + 1) % ring.len()];
                    if geom::dist(a, c) > 0.6 {
                        let mut gut = Solid::new(Form::Line { a, b: c, half: 0.10 }, z + b.eave, z + b.eave + 0.06, "rails", Owner::Element(i));
                        gut.width = 0.20;
                        gut.see_through = 1.0;
                        list.push(gut);
                    }
                }
            }

            for e in &b.elements {
                let ez = g(e.p) + e.z;
                let eu = if geom::len(e.dir) > 1e-4 { geom::norm(e.dir) } else { [1.0, 0.0] };
                let ep = geom::perp(eu);
                let (sx, sy, sz) = (e.size[0].max(0.08), e.size[1].max(0.08), e.size[2].max(0.08));
                if d.climb_elements.iter().any(|k| *k == e.kind) {
                    let mat = e.attrs.get("material").map(String::as_str).unwrap_or("cast_iron");
                    let is_pvc = mat == "pvc";
                    let pipe_c = geom::add(e.p, geom::mul(eu, 0.05));
                    let pipe_r = 0.045;
                    let top_z = z + (b.eave - 0.10).max(0.5);
                    let mut s = Solid::new(Form::Disc { c: pipe_c, r: pipe_r }, g(pipe_c), top_z, "pipe", Owner::Element(i));
                    s.width = pipe_r * 2.0;
                    s.smooth_pipe = is_pvc;
                    s.load_kg = if is_pvc { 8.0 } else { 40.0 };
                    s.see_through = 1.0;
                    list.push(s);
                } else {
                    match e.kind.as_str() {
                        "porch" | "deck" | "veranda" => {
                            let deck_h = if e.z > 0.15 { e.z } else { sz.max(0.46) };
                            let gz = g(e.p);
                            if deck_h >= 0.44 {
                                let void_h = (deck_h - 0.14).max(0.30);
                                let mut slab = Solid::new(Form::Rect { c: e.p, u: ep, half: [sx * 0.5, sy * 0.5] }, gz + void_h, gz + deck_h, "rails", Owner::Porch(i));
                                slab.width = sx.min(sy);
                                slab.see_through = 1.0;
                                list.push(slab);
                                for cx in [-0.44, 0.44] {
                                    for cy in [-0.42, 0.42] {
                                        let pc = [e.p[0] + ep[0] * (cx * sx) + eu[0] * (cy * sy), e.p[1] + ep[1] * (cx * sx) + eu[1] * (cy * sy)];
                                        let mut pier = Solid::new(Form::Rect { c: pc, u: ep, half: [0.10, 0.10] }, gz, gz + void_h, "rough", Owner::Porch(i));
                                        pier.width = 0.20;
                                        pier.see_through = 1.0;
                                        list.push(pier);
                                    }
                                }
                            } else {
                                let mut slab = Solid::new(Form::Rect { c: e.p, u: ep, half: [sx * 0.5, sy * 0.5] }, gz, gz + deck_h, "rails", Owner::Porch(i));
                                slab.width = sx.min(sy);
                                list.push(slab);
                            }
                        }
                        "balcony" => {
                            let mut slab = Solid::new(Form::Rect { c: e.p, u: ep, half: [sx * 0.5, sy * 0.5] }, ez - 0.16, ez, "rails", Owner::Element(i));
                            slab.width = sx.min(sy);
                            slab.see_through = 1.0;
                            list.push(slab);
                        }
                        "fire_escape" => {
                            let levels = ((b.eave - 2.4) / 2.8).ceil().max(1.0) as usize;
                            for lv in 1..=levels {
                                let fy = g(e.p) + (lv as f64 * 2.8).min(b.eave);
                                let mut land = Solid::new(Form::Rect { c: e.p, u: ep, half: [sx * 0.5, sy * 0.5] }, fy - 0.08, fy, "rails", Owner::Element(i));
                                land.width = sx.min(sy);
                                land.see_through = 1.0;
                                list.push(land);
                            }
                            let mut ladder = Solid::new(Form::Rect { c: e.p, u: ep, half: [0.22, 0.12] }, g(e.p), g(e.p) + b.eave, "rails", Owner::Element(i));
                            ladder.width = 0.44;
                            ladder.see_through = 1.0;
                            list.push(ladder);
                        }
                        "steps" | "stoop" | "exterior_stairs" => {
                            let gz = g(e.p);
                            let top_z = (gz + e.z + sz).max(gz + 0.3);
                            let a = geom::add(e.p, geom::mul(eu, sy * 0.5));
                            let bpt = geom::sub(e.p, geom::mul(eu, sy * 0.5));
                            let mut st = Solid::new(Form::Rect { c: e.p, u: eu, half: [sy * 0.5, sx * 0.5] }, gz, top_z, "rails", Owner::Steps(i));
                            st.slope = Some((a, bpt, gz, top_z));
                            st.width = sx;
                            list.push(st);
                        }
                        "loading_dock" => {
                            let gz = g(e.p);
                            let top_z = gz + e.z.max(0.0) + sz.max(1.0);
                            let mut dock = Solid::new(Form::Rect { c: e.p, u: ep, half: [sx * 0.5, sy * 0.5] }, gz, top_z, "rough", Owner::Element(i));
                            dock.width = sx.min(sy);
                            list.push(dock);
                        }
                        "bay_window" => {
                            let gz = g(e.p);
                            let mut bay = Solid::new(Form::Rect { c: e.p, u: ep, half: [sx * 0.5, sy * 0.5] }, gz + e.z.max(0.0), gz + e.z.max(0.0) + sz.max(2.2), "none", Owner::Element(i));
                            bay.width = sx.min(sy);
                            list.push(bay);
                        }
                        "condenser" => {
                            if e.z <= 0.6 {
                                let gz = g(e.p);
                                let z0 = gz + e.z.max(0.0);
                                let mut ac = Solid::new(Form::Rect { c: e.p, u: ep, half: [(sx * 0.5).max(0.32), (sy * 0.5).max(0.28)] }, z0, z0 + sz.max(0.72), "rough", Owner::Element(i));
                                ac.width = sx.min(sy).max(0.56);
                                list.push(ac);
                            }
                        }
                        "meter_box" | "hose_reel" => {
                            if e.z <= 1.2 {
                                let gz = g(e.p);
                                let z0 = gz + e.z.max(0.0);
                                let mut el = Solid::new(Form::Rect { c: e.p, u: ep, half: [(sx * 0.5).max(0.16), (sy * 0.5).max(0.14)] }, z0, z0 + sz.max(0.42), "rough", Owner::Element(i));
                                el.width = sx.min(sy).max(0.28);
                                list.push(el);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        for (i, br) in map.barriers.iter().enumerate() {
            if br.height <= 0.0 || br.line.len() < 2 {
                continue;
            }
            let form = if br.form.is_empty() { "unknown" } else { br.form.as_str() };
            let thick = br.thickness.unwrap_or_else(|| *d.thickness.get(form).unwrap_or(&d.thickness["default"]));
            let gap = *d.gap.get(form).unwrap_or(&0.0);
            let mut grip = table(&d.grip.barrier_form, form);
            if grip == "none" && matches!(form, "panel" | "solid" | "unknown") && matches!(br.material.as_str(), "wood" | "timber") {
                grip = table(&d.grip.wall_material, &br.material);
            }
            let total = geom::line_length(&br.line);
            #[derive(Clone, Copy)]
            enum CutKind {
                Solid,
                Gate,
                Hole { bottom: f64, top: f64, width: f64 },
            }
            let mut spans: Vec<(f64, f64, CutKind)> = Vec::new();
            for gt in &br.gates {
                spans.push((gt.from.min(gt.to).clamp(0.0, total), gt.from.max(gt.to).clamp(0.0, total), CutKind::Gate));
            }
            for hl in &br.holes {
                let hw = (hl.width * 0.5).max(0.06);
                let s0 = (hl.at - hw).clamp(0.0, total);
                let s1 = (hl.at + hw).clamp(0.0, total);
                let top = if hl.top > hl.bottom { hl.top } else if hl.kind == "hedgehog" { 0.13 } else { br.height };
                spans.push((s0, s1, CutKind::Hole { bottom: hl.bottom.max(0.0), top: top.min(br.height), width: hl.width.max(0.13) }));
            }
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut cuts: Vec<(f64, f64, CutKind)> = Vec::new();
            let mut at = 0.0;
            for (f, t, kind) in spans {
                if f > at + 1e-4 {
                    cuts.push((at, f, CutKind::Solid));
                }
                if t > f + 1e-4 {
                    cuts.push((f.max(at), t, kind));
                    at = at.max(t);
                }
            }
            if at < total - 1e-4 {
                cuts.push((at, total, CutKind::Solid));
            }
            for (f, t, kind) in cuts {
                let mut walked = 0.0;
                for w in br.line.windows(2) {
                    let l = geom::dist(w[0], w[1]);
                    let (a, b) = ((f - walked).clamp(0.0, l), (t - walked).clamp(0.0, l));
                    let (cut_before, cut_after) = (f > 1e-4 && f - walked >= 0.0, t < total - 1e-4 && t - walked <= l);
                    walked += l;
                    if b - a <= 1e-4 || l <= 0.0 {
                        continue;
                    }
                    let inset = if matches!(kind, CutKind::Solid) { (thick * 0.5).min((b - a) * 0.5 - 1e-3).max(0.0) } else { 0.0 };
                    let (a, b) = (if cut_before { a + inset } else { a }, if cut_after { b - inset } else { b });
                    let (pa, pb) = (geom::lerp(w[0], w[1], a / l), geom::lerp(w[0], w[1], b / l));
                    let mid = geom::lerp(pa, pb, 0.5);
                    let gz = g(mid);
                    match kind {
                        CutKind::Solid => {
                            let mut s = Solid::new(Form::Line { a: pa, b: pb, half: thick * 0.5 }, gz, gz + br.height, grip, Owner::Barrier(i));
                            s.gap = gap;
                            s.width = thick;
                            s.see_through = barrier_see_through(br, gap);
                            list.push(s);
                        }
                        CutKind::Gate => {
                            let mut s = Solid::new(Form::Line { a: pa, b: pb, half: thick * 0.5 }, gz, gz + br.height, grip, Owner::Gate(i));
                            s.gap = gap;
                            s.width = thick;
                            s.see_through = barrier_see_through(br, gap);
                            list.push(s);
                        }
                        CutKind::Hole { bottom, top, width } => {
                            let clear = width.min((top - bottom).max(0.0));
                            if bottom > 0.01 {
                                let mut lo = Solid::new(Form::Line { a: pa, b: pb, half: thick * 0.5 }, gz, gz + bottom, grip, Owner::Barrier(i));
                                lo.gap = gap;
                                lo.width = thick;
                                lo.see_through = 1.0;
                                list.push(lo);
                            }
                            if top < br.height - 0.01 {
                                let mut hi = Solid::new(Form::Line { a: pa, b: pb, half: thick * 0.5 }, gz + top, gz + br.height, grip, Owner::Barrier(i));
                                hi.gap = gap.max(clear);
                                hi.width = thick;
                                hi.see_through = 1.0;
                                list.push(hi);
                            }
                        }
                    }
                }
            }
        }

        for (i, t) in map.trees.iter().enumerate() {
            let dbh = if t.trunk > 0.0 { t.trunk } else { (t.height / d.tree.buckling_coeff).powf(d.tree.buckling_exp) };
            let z = g(t.p);
            let mut s = Solid::new(Form::Disc { c: t.p, r: dbh * 0.5 }, z, z + t.crown_base.max(t.height * 0.5).min(t.height), "trunk", Owner::Tree(i));
            s.perch = (t.crown * 0.25).min(0.95);
            s.see_through = 1.0;
            list.push(s);
        }

        let prop_start = list.len();
        for (i, p) in map.props.iter().enumerate() {
            if is_groundcover_prop(&p.kind) {
                continue;
            }
            if p.height <= 0.0 && !matches!(p.kind.as_str(), "bench" | "park_bench" | "picnic_table" | "garden_table" | "woodpile" | "compost" | "coop" | "chicken_coop" | "bbq" | "grill" | "barbecue" | "dumpster" | "transformer" | "cabinet" | "bus_stop" | "shelter" | "swing" | "slide" | "climbing_frame" | "play_structure" | "trampoline" | "utility_pole" | "power_pole" | "power_tower" | "telecom_mast" | "mast" | "raised_bed" | "garden_bed" | "planter" | "planter_box") {
                continue;
            }
            push_prop_solids(i, p, g(p.p), d, &mut list);
        }
        let prop_end = list.len();
        for (yi, yo) in map.yard_objects.iter().enumerate() {
            if is_groundcover_prop(&yo.kind) || matches!(yo.kind.as_str(), "pool" | "swimming_pool" | "garden_pond" | "pond" | "lawn" | "patio" | "deck" | "flower_bed") {
                continue;
            }
            let is_bed = matches!(yo.kind.as_str(), "raised_bed" | "garden_bed" | "planter" | "planter_box");
            let h = if is_bed {
                if yo.height > 0.05 { yo.height.clamp(0.25, 0.55) } else { 0.36 }
            } else if yo.height > 0.08 {
                yo.height
            } else {
                continue;
            };
            let Some(outer) = yo.rings.first() else { continue };
            let ring = geom::open_ring(outer);
            if ring.len() < 3 {
                continue;
            }
            let mut best_len = 0.0;
            let mut u = [1.0, 0.0];
            for k in 0..ring.len() {
                let dv = geom::sub(ring[(k + 1) % ring.len()], ring[k]);
                let l = geom::len(dv);
                if l > best_len {
                    best_len = l;
                    u = [dv[0] / l, dv[1] / l];
                }
            }
            if best_len < 0.1 {
                continue;
            }
            let v = geom::perp(u);
            let (mut u0, mut u1) = (f64::INFINITY, f64::NEG_INFINITY);
            let (mut v0, mut v1) = (f64::INFINITY, f64::NEG_INFINITY);
            for &pt in &ring {
                let pu = geom::dot(pt, u);
                let pv = geom::dot(pt, v);
                u0 = u0.min(pu);
                u1 = u1.max(pu);
                v0 = v0.min(pv);
                v1 = v1.max(pv);
            }
            let hw = ((u1 - u0) * 0.5).max(0.15);
            let hd = ((v1 - v0) * 0.5).max(0.15);
            let cu = (u0 + u1) * 0.5;
            let cv = (v0 + v1) * 0.5;
            let c_obb = [u[0] * cu + v[0] * cv, u[1] * cu + v[1] * cv];
            let dup = list[prop_start..prop_end].iter().any(|s| {
                let sc = [(s.bb[0] + s.bb[2]) * 0.5, (s.bb[1] + s.bb[3]) * 0.5];
                geom::dist(sc, c_obb) < 0.5
            });
            if dup {
                continue;
            }
            let gz = g(c_obb);
            let grip = if is_bed { "rough" } else { d.prop_grip.get(&yo.kind).map(String::as_str).unwrap_or("none") };
            let mut s = Solid::new(Form::Rect { c: c_obb, u, half: [hw, hd] }, gz, gz + h, grip, Owner::Prop(map.props.len() + yi));
            s.width = hw.min(hd) * 2.0;
            s.see_through = if h < 0.35 { 1.0 } else { 0.0 };
            list.push(s);
        }

        for (i, c) in layer.cars.iter().enumerate() {
            if c.spot == "garage" {
                continue;
            }
            let half = [c.dir[0] * c.length * 0.5, c.dir[1] * c.length * 0.5];
            let (back, front) = ([c.p[0] - half[0], c.p[1] - half[1]], [c.p[0] + half[0], c.p[1] + half[1]]);
            let h = if c.spot == "stand" { d.bicycle_height } else { crate::traffic::def().kind["car"].size[2] };
            let z = g(c.p);
            let mut s = Solid::new(Form::Line { a: back, b: front, half: c.width * 0.5 }, z, z + h, "none", Owner::Parked(i));
            s.width = c.width;
            list.push(s);
        }

        let wire_def = map::wire::load_def().unwrap_or_default();
        for (i, wr) in map.wires.iter().enumerate() {
            let (kind_key, radius, sag_base, _, strands_vec) = map::wire::span_params(&wire_def, &wr.kind);
            let is_drop = kind_key == "service_drop";
            let (end_min, mid_min) = map::wire::clearance_limits(kind_key);
            let stand_w: f64 = if is_drop { 0.04 } else { 0.045 };
            let half = (stand_w * 0.5).max(d.wire_half).max(radius);
            for si in 0..wr.line.len().saturating_sub(1) {
                let a = wr.line[si];
                let b = wr.line[si + 1];
                let len = geom::dist(a, b);
                if len < 0.1 {
                    continue;
                }
                let u = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
                let perp = [-u[1], u[0]];
                let (ha, hb) = map::wire::span_heights(wr, si, is_drop);
                let ga = g(a);
                let gb = g(b);
                let k = (len / 1.5).ceil().clamp(2.0, 16.0) as usize;
                for &[lat, dz, _r_mul, sag_mul] in &strands_vec {
                    let (a0, a1, za, zb) = map::wire::strand_endpoints(a, b, perp, lat, dz, ha, hb, ga, gb, end_min);
                    let pt_at = |t: f64| {
                        let q = map::wire::strand_point(a0, a1, za, zb, len, sag_base, sag_mul, mid_min, t, g);
                        ([q[0], q[1]], q[2])
                    };
                    let first_idx = list.len();
                    for step in 0..k {
                        let (p0, z0) = pt_at(step as f64 / k as f64);
                        let (p1, z1) = pt_at((step + 1) as f64 / k as f64);
                        let mut s = Solid::new(Form::Line { a: p0, b: p1, half }, z0.min(z1) - half, z0.max(z1) + half, &d.wire_grip, Owner::Wire(i));
                        s.slope = Some((p0, p1, z0, z1));
                        s.width = stand_w;
                        s.see_through = 1.0;
                        list.push(s);
                    }
                    wire_verts.push((a0, za, first_idx));
                    wire_verts.push((a1, zb, list.len() - 1));
                }
            }
        }

        for (ii, it) in map.interiors.iter().enumerate() {
            let bi = it.building;
            let b_base = map.buildings.get(bi).and_then(|b| b.rings.first().and_then(|r| r.first()).map(|&p| g(p) + b.base)).unwrap_or(0.0);
            for (li, lv) in it.levels.iter().enumerate() {
                let fz = b_base + lv.z;
                let ceil_z = fz + lv.height.max(1.8);
                if let Some(outer) = lv.outline.first() {
                    let ring = geom::open_ring(outer);
                    if ring.len() >= 3 {
                        let mut slab = Solid::new(Form::Ring { ring, inner: 0.0 }, fz - 0.18, fz, "none", Owner::FloorSlab(bi, li));
                        slab.building = Some(bi);
                        slab.see_through = 1.0;
                        list.push(slab);
                    }
                }
                for w in &lv.walls {
                    let thick = w.thickness.max(0.10);
                    for seg in w.line.windows(2) {
                        let (a, b) = (seg[0], seg[1]);
                        let len = geom::dist(a, b);
                        if len < 0.05 {
                            continue;
                        }
                        let u = geom::mul(geom::sub(b, a), 1.0 / len);
                        let mut cuts: Vec<(f64, f64, f64)> = Vec::new();
                        for dr in &lv.doors {
                            let (q, t) = geom::seg_closest(dr.p, a, b);
                            if geom::dist(q, dr.p) <= thick + 0.35 && t > 0.0 && t < 1.0 {
                                let s = t * len;
                                let hw = (dr.width * 0.5).max(0.35);
                                let dh = if dr.height > 0.0 { dr.height } else { 2.0 };
                                cuts.push(((s - hw).max(0.0), (s + hw).min(len), dh));
                            }
                        }
                        cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
                        let mut cur = 0.0;
                        for (c0, c1, _dh) in cuts {
                            if c0 > cur + 0.04 {
                                let pa = geom::add(a, geom::mul(u, cur));
                                let pb = geom::add(a, geom::mul(u, c0));
                                let mut ws = Solid::new(Form::Line { a: pa, b: pb, half: thick * 0.5 }, fz, ceil_z, "none", Owner::InnerWall(bi, li));
                                ws.building = Some(bi);
                                ws.width = thick;
                                list.push(ws);
                            }
                            cur = cur.max(c1);
                        }
                        if cur < len - 0.04 {
                            let pa = geom::add(a, geom::mul(u, cur));
                            let mut ws = Solid::new(Form::Line { a: pa, b, half: thick * 0.5 }, fz, ceil_z, "none", Owner::InnerWall(bi, li));
                            ws.building = Some(bi);
                            ws.width = thick;
                            list.push(ws);
                        }
                    }
                }
                for st in &lv.stairs {
                    let z_to = it.levels.get(st.to_level).map(|tl| b_base + tl.z).unwrap_or(fz + if st.rise != 0.0 { st.rise } else { lv.height.max(2.6) });
                    let run_v = geom::sub(st.to, st.from);
                    let run_l = geom::len(run_v).max(0.2);
                    let su = geom::mul(run_v, 1.0 / run_l);
                    let mid = geom::lerp(st.from, st.to, 0.5);
                    let hw = (st.width * 0.5).max(0.45);
                    let mut ramp = Solid::new(Form::Rect { c: mid, u: su, half: [run_l * 0.5, hw] }, fz.min(z_to) - 0.15, fz.max(z_to), "rails", Owner::Stair(bi, li));
                    ramp.slope = Some((st.from, st.to, fz, z_to));
                    ramp.width = hw * 2.0;
                    ramp.building = Some(bi);
                    ramp.see_through = 1.0;
                    list.push(ramp);
                    if bi < stairwells.len() {
                        stairwells[bi].push(StairwellCut { level_z: z_to, from: st.from, to: st.to, half_w: hw + 0.05 });
                    }
                }
                for cv in &lv.cavities {
                    let to_z = cv.to_level.and_then(|tl| it.levels.get(tl)).map(|tl| b_base + tl.z).unwrap_or(ceil_z);
                    for seg in cv.line.windows(2) {
                        if bi < cavities.len() {
                            cavities[bi].push(WallCavity { a: seg[0], b: seg[1], width: cv.width.max(0.04), from_z: fz.min(to_z), to_z: fz.max(to_z) });
                        }
                    }
                }
                for (k, p) in lv.furniture.iter().enumerate() {
                    let (w, dp, h, open_under) = furniture_dims(p);
                    if h <= 0.0 {
                        continue;
                    }
                    let u = [p.yaw.cos(), p.yaw.sin()];
                    let mut s = Solid::new(Form::Rect { c: p.p, u, half: [w * 0.5, dp * 0.5] }, fz + open_under, fz + h, "none", Owner::Furniture(ii, k));
                    s.width = w.min(dp);
                    s.building = Some(bi);
                    s.see_through = if open_under > 0.0 { 1.0 } else { 0.0 };
                    list.push(s);
                }
            }
        }

        let mut drain_nodes: Vec<DrainNode> = Vec::new();
        let mut drain_pipes: Vec<DrainPipe> = Vec::new();
        for net in &map.networks {
            if !matches!(net.kind.as_str(), "storm_drain" | "culvert" | "drainage") {
                continue;
            }
            let base_node = drain_nodes.len();
            for n in &net.nodes {
                let sz = g(n.p);
                let f = if geom::len(n.facing) > 1e-4 { geom::norm(n.facing) } else { [1.0, 0.0] };
                let rad = if n.radius > 0.0 { n.radius } else { 0.45 };
                let (aw, ah) = match n.kind.as_str() {
                    "grate_inlet" => (if n.aperture_w > 0.0 { n.aperture_w } else { 0.08 }, if n.aperture_h > 0.0 { n.aperture_h } else { 0.08 }),
                    "culvert_portal" | "outfall" => (if n.aperture_w > 0.0 { n.aperture_w } else { rad * 2.0 }, if n.aperture_h > 0.0 { n.aperture_h } else { rad * 2.0 }),
                    _ => (if n.aperture_w > 0.0 { n.aperture_w } else { 0.45 }, if n.aperture_h > 0.0 { n.aperture_h } else { 0.18 }),
                };
                let inv_z = if n.z < 0.0 { sz + n.z } else { sz - 1.2 };
                drain_nodes.push(DrainNode {
                    kind: n.kind.clone(),
                    p: n.p,
                    facing: f,
                    surface_z: sz,
                    invert_z: inv_z,
                    radius: rad,
                    aperture_w: aw,
                    aperture_h: ah,
                    sump: n.sump.max(0.0),
                    barred: n.barred,
                });
            }
            for l in &net.links {
                if l.a >= net.nodes.len() || l.b >= net.nodes.len() {
                    continue;
                }
                let na = base_node + l.a;
                let nb = base_node + l.b;
                let rad = if l.size > 0.0 { l.size * 0.5 } else { 0.25 };
                let fz = if l.from_z != 0.0 { l.from_z } else { drain_nodes[na].invert_z };
                let tz = if l.to_z != 0.0 { l.to_z } else { drain_nodes[nb].invert_z };
                drain_pipes.push(DrainPipe { a: na, b: nb, radius: rad, from_z: fz, to_z: tz, kind: l.kind.clone() });
            }
        }

        let mut underpasses: Vec<UnderpassZone> = Vec::new();
        for (ui, u) in map.underpasses.iter().enumerate() {
            let dv = geom::sub(u.b, u.a);
            let len = geom::len(dv);
            if len < 0.2 {
                continue;
            }
            let dir = geom::mul(dv, 1.0 / len);
            let perp = geom::perp(dir);
            let mid = geom::lerp(u.a, u.b, 0.5);
            underpasses.push(UnderpassZone {
                a: u.a,
                b: u.b,
                dir,
                len,
                half_width: u.half_width.max(0.8),
                floor_a_z: u.floor_a_z,
                floor_b_z: u.floor_b_z,
                clear_h: u.clear_h.max(1.8),
            });
            let wall_lo = u.floor_a_z.min(u.floor_b_z) - 0.5;
            let wall_hi = u.floor_a_z.max(u.floor_b_z) + u.clear_h.max(1.8) + 0.3;
            for side in [-1.0, 1.0] {
                let c = geom::add(mid, geom::mul(perp, side * (u.half_width + 0.30)));
                let mut w = Solid::new(Form::Rect { c, u: dir, half: [len * 0.5, 0.30] }, wall_lo, wall_hi, "rough", Owner::Underpass(ui));
                w.width = 0.60;
                list.push(w);
            }
            let roof_a = u.floor_a_z + u.clear_h.max(1.8);
            let roof_b = u.floor_b_z + u.clear_h.max(1.8);
            let mut deck = Solid::new(Form::Rect { c: mid, u: dir, half: [len * 0.5, u.half_width + 0.60] }, roof_a.min(roof_b), roof_a.max(roof_b) + 0.35, "none", Owner::Underpass(ui));
            deck.slope = Some((u.a, u.b, roof_a + 0.35, roof_b + 0.35));
            deck.width = (u.half_width + 0.60) * 2.0;
            list.push(deck);
        }

        for (bi, br) in map.bridges.iter().enumerate() {
            if br.line.len() >= 2 {
                let half = 2.0;
                for si in 0..br.line.len() - 1 {
                    let a = br.line[si];
                    let b = br.line[si + 1];
                    let len = geom::dist(a, b);
                    if len < 0.2 {
                        continue;
                    }
                    let u = geom::mul(geom::sub(b, a), 1.0 / len);
                    let p = geom::perp(u);
                    let za = br.deck.get(si).copied().unwrap_or_else(|| g(a) + 0.5);
                    let zb = br.deck.get(si + 1).copied().unwrap_or_else(|| g(b) + 0.5);
                    let mid = geom::lerp(a, b, 0.5);
                    let mut deck = Solid::new(Form::Rect { c: mid, u, half: [len * 0.5, half] }, za.min(zb) - 0.25, za.max(zb), "none", Owner::Bridge(bi));
                    deck.slope = Some((a, b, za, zb));
                    deck.width = half * 2.0;
                    list.push(deck);
                    let ph = if br.parapet_height > 0.0 { br.parapet_height } else { 1.05 };
                    for side in [-1.0, 1.0] {
                        let pa = geom::add(a, geom::mul(p, side * half));
                        let pb = geom::add(b, geom::mul(p, side * half));
                        let mut rail = Solid::new(Form::Line { a: pa, b: pb, half: 0.08 }, za.min(zb), za.max(zb) + ph, "rails", Owner::Bridge(bi));
                        rail.width = 0.16;
                        rail.see_through = 1.0;
                        list.push(rail);
                    }
                }
            } else if let Some(outer) = br.rings.first() {
                let ring = geom::open_ring(outer);
                if ring.len() >= 3 {
                    let gz = br.deck.first().copied().unwrap_or_else(|| g(ring[0]) + 0.5);
                    let mut deck = Solid::new(Form::Ring { ring, inner: 0.0 }, gz - 0.25, gz, "none", Owner::Bridge(bi));
                    deck.width = 2.0;
                    list.push(deck);
                }
            }
        }

        for (ti, tn) in map.tunnels.iter().enumerate() {
            let hw = (tn.width * 0.5).max(1.0);
            let h = tn.height.max(2.2);
            for seg in tn.line.windows(2) {
                let (a, b) = (seg[0], seg[1]);
                let len = geom::dist(a, b);
                if len < 0.2 {
                    continue;
                }
                let u = geom::mul(geom::sub(b, a), 1.0 / len);
                let p = geom::perp(u);
                let mid = geom::lerp(a, b, 0.5);
                let za = g(a);
                let zb = g(b);
                for side in [-1.0, 1.0] {
                    let c = geom::add(mid, geom::mul(p, side * (hw + 0.25)));
                    let mut w = Solid::new(Form::Rect { c, u, half: [len * 0.5, 0.25] }, za.min(zb) - 0.5, za.max(zb) + h + 0.3, "rough", Owner::Tunnel(ti));
                    w.width = 0.5;
                    list.push(w);
                }
                let mut ceil = Solid::new(Form::Rect { c: mid, u, half: [len * 0.5, hw + 0.5] }, za.min(zb) + h, za.max(zb) + h + 0.4, "none", Owner::Tunnel(ti));
                ceil.width = (hw + 0.5) * 2.0;
                list.push(ceil);
            }
        }

        for (si, st) in map.steps.iter().enumerate() {
            let hw = (st.width * 0.5).max(0.6);
            let total_l = geom::line_length(&st.line).max(0.2);
            let total_rise = if st.count > 0 && st.riser > 0.0 { st.count as f64 * st.riser } else { 0.0 };
            let mut acc = 0.0;
            for seg in st.line.windows(2) {
                let (a, b) = (seg[0], seg[1]);
                let len = geom::dist(a, b);
                if len < 0.1 {
                    continue;
                }
                let u = geom::mul(geom::sub(b, a), 1.0 / len);
                let mid = geom::lerp(a, b, 0.5);
                let ga = g(a);
                let gb = g(b);
                let (za, zb) = if (gb - ga).abs() >= 0.05 || total_rise <= 0.0 {
                    (ga, gb)
                } else {
                    (ga + total_rise * (acc / total_l), ga + total_rise * ((acc + len) / total_l))
                };
                acc += len;
                let mut ramp = Solid::new(Form::Rect { c: mid, u, half: [len * 0.5, hw] }, za.min(zb) - 0.15, za.max(zb), "rails", Owner::Steps(si));
                ramp.slope = Some((a, b, za, zb));
                ramp.width = hw * 2.0;
                ramp.see_through = 1.0;
                list.push(ramp);
            }
        }

        let mut passages: Vec<PassageZone> = Vec::new();
        for ps in &map.passages {
            let dv = geom::sub(ps.b, ps.a);
            let len = geom::len(dv);
            if len < 0.1 {
                continue;
            }
            passages.push(PassageZone {
                a: ps.a,
                b: ps.b,
                dir: geom::mul(dv, 1.0 / len),
                len,
                half_width: (ps.width * 0.5).max(0.5),
                height: ps.height.max(2.2),
                building: ps.building,
            });
        }

        for (i, &(p, r, h)) in things.iter().enumerate() {
            if h <= 0.0 || r <= 0.0 {
                continue;
            }
            if let Some(t) = layer.things.get(i) {
                if matches!(t.kind.as_str(), "door" | "garage_door" | "gate" | "inner_door" | "water_edge" | "drain_inlet" | "shrub_forage" | "fruit_tree" | "tree_mast" | "puddle" | "garden_pond" | "swimming_pool" | "garden_bed" | "raised_bed") {
                    continue;
                }
            }
            let z = layer.things.get(i).map_or_else(|| g(p), |t| t.z);
            let mut s = Solid::new(Form::Disc { c: p, r }, z, z + h, "none", Owner::Thing(i));
            s.width = r * 2.0;
            list.push(s);
        }

        let (lo, hi) = list.iter().fold(([-map.meta.half_size; 2], [map.meta.half_size; 2]), |(lo, hi), s| {
            ([lo[0].min(s.bb[0]), lo[1].min(s.bb[1])], [hi[0].max(s.bb[2]), hi[1].max(s.bb[3])])
        });
        let cell = d.cell_m;
        let n = [((hi[0] - lo[0]) / cell).ceil() as usize + 1, ((hi[1] - lo[1]) / cell).ceil() as usize + 1];
        let water: Vec<Vec<Pt>> = map.surfaces.iter().filter(|s| d.water_kinds.iter().any(|k| *k == s.kind)).filter_map(|s| s.rings.first().map(|r| geom::open_ring(r))).collect();
        let water_bb: Vec<[f64; 4]> = water
            .iter()
            .map(|r| {
                let (wlo, whi) = geom::bbox(r.iter());
                [wlo[0], wlo[1], whi[0], whi[1]]
            })
            .collect();
        let inv_cell = 1.0 / cell;
        let num_cells = n[0] * n[1];
        let cell_of = |p: Pt| -> (usize, usize) {
            let i = (((p[0] - lo[0]) * inv_cell).floor().max(0.0) as usize).min(n[0] - 1);
            let j = (((p[1] - lo[1]) * inv_cell).floor().max(0.0) as usize).min(n[1] - 1);
            (i, j)
        };
        let mut building_solids: Vec<Vec<u32>> = vec![vec![]; map.buildings.len()];
        let mut is_high = vec![false; list.len()];
        let mut counts = vec![0u32; num_cells];
        let mut high_counts = vec![0u32; num_cells];
        let mut sight_counts = vec![0u32; num_cells];
        for (i, s) in list.iter().enumerate() {
            if let Some(bi) = s.building {
                if bi < building_solids.len() {
                    building_solids[bi].push(i as u32);
                }
                continue;
            }
            let mid = [(s.bb[0] + s.bb[2]) * 0.5, (s.bb[1] + s.bb[3]) * 0.5];
            let high = !s.grounded && s.base > g(mid) + 2.8;
            is_high[i] = high;
            let (i0, j0) = cell_of([s.bb[0], s.bb[1]]);
            let (i1, j1) = cell_of([s.bb[2], s.bb[3]]);
            let blocks_sight = s.see_through < 1.0;
            for j in j0..=j1 {
                let row = j * n[0];
                for k in i0..=i1 {
                    if high {
                        high_counts[row + k] += 1;
                    } else {
                        counts[row + k] += 1;
                    }
                    if blocks_sight {
                        sight_counts[row + k] += 1;
                    }
                }
            }
        }
        let (indoor_offsets, indoor_items) = build_csr_grid(
            num_cells, n[0], &cell_of,
            list.iter().enumerate().filter_map(|(i, s)| {
                let building = s.building?;
                if building_solids.get(building)?.len() < INDOOR_INDEX_THRESHOLD {
                    return None;
                }
                let [x0, y0, x1, y1] = s.bb;
                let pad = INDOOR_PAD;
                Some((i as u32, [x0 - pad, y0 - pad, x1 + pad, y1 + pad]))
            }),
        );
        let mut cell_offsets = Vec::with_capacity(num_cells + 1);
        let mut high_offsets = Vec::with_capacity(num_cells + 1);
        let mut sight_offsets = Vec::with_capacity(num_cells + 1);
        let (mut acc, mut hacc, mut sacc) = (0u32, 0u32, 0u32);
        cell_offsets.push(0);
        high_offsets.push(0);
        sight_offsets.push(0);
        for c in 0..num_cells {
            acc += counts[c];
            hacc += high_counts[c];
            sacc += sight_counts[c];
            cell_offsets.push(acc);
            high_offsets.push(hacc);
            sight_offsets.push(sacc);
        }
        let mut cell_items = vec![0u32; acc as usize];
        let mut high_items = vec![0u32; hacc as usize];
        let mut sight_items = vec![0u32; sacc as usize];
        let mut cursor = cell_offsets[..num_cells].to_vec();
        let mut hcursor = high_offsets[..num_cells].to_vec();
        let mut scursor = sight_offsets[..num_cells].to_vec();
        for (i, s) in list.iter().enumerate() {
            if s.building.is_some() {
                continue;
            }
            let high = is_high[i];
            let (i0, j0) = cell_of([s.bb[0], s.bb[1]]);
            let (i1, j1) = cell_of([s.bb[2], s.bb[3]]);
            let blocks_sight = s.see_through < 1.0;
            for j in j0..=j1 {
                let row = j * n[0];
                for k in i0..=i1 {
                    let c = row + k;
                    if high {
                        let hpos = hcursor[c] as usize;
                        high_items[hpos] = i as u32;
                        hcursor[c] = (hpos + 1) as u32;
                    } else {
                        let pos = cursor[c] as usize;
                        cell_items[pos] = i as u32;
                        cursor[c] = (pos + 1) as u32;
                    }
                    if blocks_sight {
                        let spos = scursor[c] as usize;
                        sight_items[spos] = i as u32;
                        scursor[c] = (spos + 1) as u32;
                    }
                }
            }
        }
        if hacc == 0 {
            high_offsets.clear();
        }
        let (building_cell_offsets, building_cell_items) = build_csr_grid(
            num_cells,
            n[0],
            &cell_of,
            building_solid.iter().filter_map(|opt| opt.map(|idx| (idx as u32, list[idx].bb))),
        );
        let den_burrows: Vec<DenBurrow> = (0..layer.dens.len()).filter_map(|di| DenBurrow::from_den(layer, di, g, 0, &[])).collect();
        let (burrow_offsets, burrow_items) = build_csr_grid(num_cells, n[0], &cell_of, burrow_boxes(&den_burrows));
        let (drain_node_offsets, drain_node_items) = build_csr_grid(
            num_cells,
            n[0],
            &cell_of,
            drain_nodes.iter().enumerate().map(|(idx, dn)| {
                let reach = 2.4 + dn.radius * 2.0 + dn.aperture_w * 0.5;
                (idx as u32, [dn.p[0] - reach, dn.p[1] - reach, dn.p[0] + reach, dn.p[1] + reach])
            }),
        );
        let (drain_pipe_offsets, drain_pipe_items) = build_csr_grid(
            num_cells,
            n[0],
            &cell_of,
            drain_pipes.iter().enumerate().map(|(idx, dp)| {
                let pa = drain_nodes[dp.a].chamber_pos();
                let pb = drain_nodes[dp.b].chamber_pos();
                let pad = dp.radius + 0.15;
                (idx as u32, [pa[0].min(pb[0]) - pad, pa[1].min(pb[1]) - pad, pa[0].max(pb[0]) + pad, pa[1].max(pb[1]) + pad])
            }),
        );
        let (underpass_offsets, underpass_items) = build_csr_grid(
            num_cells,
            n[0],
            &cell_of,
            underpasses.iter().enumerate().map(|(idx, u)| {
                let pad = u.half_width + 0.15;
                (idx as u32, [u.a[0].min(u.b[0]) - pad, u.a[1].min(u.b[1]) - pad, u.a[0].max(u.b[0]) + pad, u.a[1].max(u.b[1]) + pad])
            }),
        );
        let (passage_offsets, passage_items) = build_csr_grid(
            num_cells,
            n[0],
            &cell_of,
            passages.iter().enumerate().map(|(idx, ps)| {
                let pad = ps.half_width + 0.45;
                (idx as u32, [ps.a[0].min(ps.b[0]) - pad, ps.a[1].min(ps.b[1]) - pad, ps.a[0].max(ps.b[0]) + pad, ps.a[1].max(ps.b[1]) + pad])
            }),
        );
        let (water_offsets, water_items) = build_csr_grid(
            num_cells,
            n[0],
            &cell_of,
            water_bb.iter().enumerate().map(|(idx, &bb)| (idx as u32, bb)),
        );
        let (wire_vert_offsets, wire_vert_items) = build_csr_grid(
            num_cells,
            n[0],
            &cell_of,
            wire_verts.iter().enumerate().map(|(idx, &(wp, _, _))| {
                (idx as u32, [wp[0], wp[1], wp[0], wp[1]])
            }),
        );
        Solids {
            list,
            dynamic: vec![],
            water,
            water_bb,
            water_offsets,
            water_items,
            lifts,
            terrain,
            cell,
            inv_cell,
            origin: lo,
            n,
            cell_offsets,
            cell_items,
            high_offsets,
            high_items,
            sight_offsets,
            sight_items,
            building_solid,
            building_solids,
            indoor_offsets,
            indoor_items,
            building_cell_offsets,
            building_cell_items,
            building_entries,
            store_open,
            cavities,
            stairwells,
            drain_nodes,
            drain_pipes,
            drain_node_offsets,
            drain_node_items,
            drain_pipe_offsets,
            drain_pipe_items,
            den_burrows,
            burrow_offsets,
            burrow_items,
            underpasses,
            underpass_offsets,
            underpass_items,
            passages,
            passage_offsets,
            passage_items,
            wire_verts,
            wire_vert_offsets,
            wire_vert_items,
        }
    }

    #[inline]
    fn cell_of(&self, p: Pt) -> (usize, usize) {
        let i = (((p[0] - self.origin[0]) * self.inv_cell).floor().max(0.0) as usize).min(self.n[0] - 1);
        let j = (((p[1] - self.origin[1]) * self.inv_cell).floor().max(0.0) as usize).min(self.n[1] - 1);
        (i, j)
    }

    #[inline]
    fn cell_slice(&self, c: usize) -> &[u32] {
        &self.cell_items[self.cell_offsets[c] as usize..self.cell_offsets[c + 1] as usize]
    }

    #[inline]
    fn sight_slice(&self, c: usize) -> &[u32] {
        &self.sight_items[self.sight_offsets[c] as usize..self.sight_offsets[c + 1] as usize]
    }

    pub fn building(&self, b: usize) -> Option<usize> {
        self.building_solid.get(b).copied().flatten()
    }

    #[inline]
    fn cell_idx(&self, p: Pt) -> usize {
        let (i, j) = self.cell_of(p);
        j * self.n[0] + i
    }

    #[inline]
    fn csr_slice<'a>(offsets: &'a [u32], items: &'a [u32], c: usize) -> &'a [u32] {
        if offsets.is_empty() {
            &[]
        } else {
            &items[offsets[c] as usize..offsets[c + 1] as usize]
        }
    }

    pub fn sweep_clear(&self, a: Pt, b: Pt, r: f64, z0: f64, z1: f64) -> bool {
        let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        let half_d = geom::dist(a, b) * 0.5;
        let reach = half_d + r;
        let reach2 = reach * reach;
        let x0 = a[0].min(b[0]) - r;
        let x1 = a[0].max(b[0]) + r;
        let y0 = a[1].min(b[1]) - r;
        let y1 = a[1].max(b[1]) + r;
        let (i0, j0) = self.cell_of([x0, y0]);
        let (i1, j1) = self.cell_of([x1, y1]);
        if !self.water_offsets.is_empty() {
            for j in j0..=j1 {
                let row = j * self.n[0];
                for i in i0..=i1 {
                    for &widx in Self::csr_slice(&self.water_offsets, &self.water_items, row + i) {
                        let k = widx as usize;
                        let bb = self.water_bb[k];
                        if x1 >= bb[0] && x0 <= bb[2] && y1 >= bb[1] && y0 <= bb[3] {
                            let ring = &self.water[k];
                            if geom::inside(mid, ring) || geom::ring_closest(mid, ring).1 <= reach {
                                return false;
                            }
                        }
                    }
                }
            }
        }
        for s in &self.dynamic {
            if s.base < z1 && s.top.max(s.ridge) > z0 && x1 >= s.bb[0] && x0 <= s.bb[2] && y1 >= s.bb[1] && y0 <= s.bb[3] {
                return false;
            }
        }
        let has_drain_nodes = !self.drain_node_offsets.is_empty();
        let has_drain_pipes = !self.drain_pipe_offsets.is_empty();
        let has_under = !self.underpass_offsets.is_empty();
        let include_high = !self.high_offsets.is_empty() && z1 > self.ground(mid) + 2.0;
        let solid_hits = |idx: u32| -> bool {
            let s = &self.list[idx as usize];
            if (!s.grounded && s.base >= z1) || s.top.max(s.ridge) <= z0 {
                return false;
            }
            if x1 < s.bb[0] || x0 > s.bb[2] || y1 < s.bb[1] || y0 > s.bb[3] {
                return false;
            }
            match &s.form {
                Form::Disc { c: dc, r: dr } => {
                    let lim = reach + dr;
                    let dx = mid[0] - dc[0];
                    let dy = mid[1] - dc[1];
                    dx * dx + dy * dy <= lim * lim
                }
                Form::Line { a: la, b: lb, half } => {
                    let lim = reach + half;
                    let (q, _) = geom::seg_closest(mid, *la, *lb);
                    let dx = mid[0] - q[0];
                    let dy = mid[1] - q[1];
                    dx * dx + dy * dy <= lim * lim
                }
                Form::Rect { c: rc, u, half } => rect_closest(*rc, *u, *half, mid).1 <= reach,
                Form::Ring { ring, .. } => {
                    let _ = reach2;
                    geom::inside(mid, ring) || geom::ring_closest(mid, ring).1 <= reach
                }
            }
        };
        for j in j0..=j1 {
            let row = j * self.n[0];
            for i in i0..=i1 {
                let c = row + i;
                if has_drain_nodes {
                    for &idx in Self::csr_slice(&self.drain_node_offsets, &self.drain_node_items, c) {
                        let dn = &self.drain_nodes[idx as usize];
                        if dn.is_open_portal() {
                            let dr = reach + 2.5 + dn.radius;
                            let dx = mid[0] - dn.p[0];
                            let dy = mid[1] - dn.p[1];
                            if dx * dx + dy * dy <= dr * dr {
                                return false;
                            }
                        }
                    }
                }
                if has_drain_pipes {
                    for &idx in Self::csr_slice(&self.drain_pipe_offsets, &self.drain_pipe_items, c) {
                        let dp = &self.drain_pipes[idx as usize];
                        if dp.kind == "culvert" {
                            return false;
                        }
                    }
                }
                if has_under && !Self::csr_slice(&self.underpass_offsets, &self.underpass_items, c).is_empty() {
                    return false;
                }
                for &idx in self.cell_slice(c) {
                    if solid_hits(idx) {
                        return false;
                    }
                }
                if include_high {
                    for &idx in self.high_slice(c) {
                        if solid_hits(idx) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    #[inline]
    pub fn for_each_building_near(&self, p: Pt, r: f64, mut f: impl FnMut(usize)) {
        if self.building_cell_offsets.is_empty() {
            return;
        }
        let (i0, j0) = self.cell_of([p[0] - r, p[1] - r]);
        let (i1, j1) = self.cell_of([p[0] + r, p[1] + r]);
        if i0 == i1 && j0 == j1 {
            for &idx in Self::csr_slice(&self.building_cell_offsets, &self.building_cell_items, j0 * self.n[0] + i0) {
                f(idx as usize);
            }
            return;
        }
        let mut seen = [0u32; 32];
        let mut seen_n = 0usize;
        let mut overflow: Vec<u32> = Vec::new();
        for j in j0..=j1 {
            let row = j * self.n[0];
            for i in i0..=i1 {
                for &idx in Self::csr_slice(&self.building_cell_offsets, &self.building_cell_items, row + i) {
                    if seen[..seen_n].contains(&idx) || (!overflow.is_empty() && overflow.contains(&idx)) {
                        continue;
                    }
                    if seen_n < seen.len() {
                        seen[seen_n] = idx;
                        seen_n += 1;
                    } else {
                        overflow.push(idx);
                    }
                    f(idx as usize);
                }
            }
        }
    }

    #[inline]
    pub fn for_each_near_in(&self, p: Pt, r: f64, indoor: Option<usize>, mut f: impl FnMut(usize)) {
        if let Some(b) = indoor {
            if let Some(list) = self.building_solids.get(b) {
                for &idx in list {
                    f(idx as usize);
                }
            }
        } else {
            self.for_each_near(p, r, f);
        }
    }

    #[inline]
    fn high_slice(&self, c: usize) -> &[u32] {
        Self::csr_slice(&self.high_offsets, &self.high_items, c)
    }

    #[inline]
    fn for_each_near_inner(&self, p: Pt, r: f64, include_high: bool, mut f: impl FnMut(usize)) {
        let (i0, j0) = self.cell_of([p[0] - r, p[1] - r]);
        let (i1, j1) = self.cell_of([p[0] + r, p[1] + r]);
        if i0 == i1 && j0 == j1 {
            let c = j0 * self.n[0] + i0;
            for &idx in self.cell_slice(c) {
                f(idx as usize);
            }
            if include_high {
                for &idx in self.high_slice(c) {
                    f(idx as usize);
                }
            }
        } else {
            let mut seen = [0u32; 64];
            let mut seen_n = 0usize;
            let mut overflow: Vec<u32> = Vec::new();
            let mut visit = |idx: u32| {
                if seen[..seen_n].contains(&idx) || (!overflow.is_empty() && overflow.contains(&idx)) {
                    return;
                }
                if seen_n < seen.len() {
                    seen[seen_n] = idx;
                    seen_n += 1;
                } else {
                    overflow.push(idx);
                }
                f(idx as usize);
            };
            for j in j0..=j1 {
                let row = j * self.n[0];
                for i in i0..=i1 {
                    let c = row + i;
                    for &idx in self.cell_slice(c) {
                        visit(idx);
                    }
                    if include_high {
                        for &idx in self.high_slice(c) {
                            visit(idx);
                        }
                    }
                }
            }
        }
        let base = self.list.len();
        for k in 0..self.dynamic.len() {
            f(base + k);
        }
    }

    #[inline]
    pub fn for_each_near_z(&self, p: Pt, r: f64, z_hi: f64, f: impl FnMut(usize)) {
        let include_high = !self.high_offsets.is_empty() && z_hi > self.ground(p) + 2.0;
        self.for_each_near_inner(p, r, include_high, f);
    }

    #[inline]
    pub fn for_each_near(&self, p: Pt, r: f64, f: impl FnMut(usize)) {
        self.for_each_near_inner(p, r, !self.high_offsets.is_empty(), f);
    }

    pub fn get(&self, i: usize) -> &Solid {
        if i < self.list.len() {
            &self.list[i]
        } else {
            &self.dynamic[i - self.list.len()]
        }
    }

    pub fn roof_z(s: &Solid, p: Pt) -> f64 {
        s.top_at(p)
    }

    pub fn roof_downhill(&self, solid_idx: usize, p: Pt) -> Pt {
        let s = self.get(solid_idx);
        if let Some(rs) = &s.roof_shape {
            if let Some(dh) = rs.downhill(p) {
                return dh;
            }
        }
        if let Form::Ring { ring, .. } = &s.form {
            let (q, d, _) = geom::ring_closest(p, ring);
            if d > 1e-4 {
                return geom::norm(geom::sub(q, p));
            }
        }
        [0.0, 0.0]
    }

    pub fn in_underpass(&self, p: Pt, z: f64) -> Option<(f64, f64)> {
        if self.underpass_offsets.is_empty() {
            return None;
        }
        let c = self.cell_idx(p);
        for &idx in Self::csr_slice(&self.underpass_offsets, &self.underpass_items, c) {
            let u = &self.underpasses[idx as usize];
            if let Some((_, f, top)) = u.local(p) {
                if z >= f - 0.5 && z < top - 0.02 {
                    return Some((f, top));
                }
            }
        }
        None
    }

    pub fn in_passage(&self, p: Pt, z0: f64, z1: f64, squeeze: f64, building: Option<usize>) -> bool {
        if self.passage_offsets.is_empty() {
            return false;
        }
        let c = self.cell_idx(p);
        let slice = Self::csr_slice(&self.passage_offsets, &self.passage_items, c);
        if slice.is_empty() {
            return false;
        }
        let gz = self.ground(p);
        slice.iter().any(|&idx| {
            let ps = &self.passages[idx as usize];
            (building.is_none() || ps.building == building)
                && ps.contains_2d(p, 0.05)
                && squeeze <= ps.half_width * 2.0 + EPS
                && z0 >= gz - 0.2
                && z1 <= gz + ps.height + EPS
        })
    }

    pub fn in_burrow(&self, p: Pt, z: f64) -> bool {
        if self.burrow_offsets.is_empty() || z >= self.ground(p) - UNDERGROUND_MARGIN_M {
            return false;
        }
        let c = self.cell_idx(p);
        Self::csr_slice(&self.burrow_offsets, &self.burrow_items, c)
            .iter()
            .any(|&idx| self.den_burrows[idx as usize].contains_at(p, z))
    }

    pub fn rebuild_den(&mut self, layer: &map::game::GameLayer, di: usize, lined: u8, built: &[Pt]) -> bool {
        let Some(idx) = self.den_burrows.iter().position(|db| db.den == di) else { return false };
        let Some(db) = DenBurrow::from_den(layer, di, |p| self.ground(p), lined, built) else { return false };
        self.den_burrows[idx] = db;
        let (inv_cell, origin, n) = (self.inv_cell, self.origin, self.n);
        let cell_of = |p: Pt| -> (usize, usize) {
            let i = (((p[0] - origin[0]) * inv_cell).floor().max(0.0) as usize).min(n[0] - 1);
            let j = (((p[1] - origin[1]) * inv_cell).floor().max(0.0) as usize).min(n[1] - 1);
            (i, j)
        };
        let (offsets, items) = build_csr_grid(n[0] * n[1], n[0], &cell_of, burrow_boxes(&self.den_burrows));
        self.burrow_offsets = offsets;
        self.burrow_items = items;
        true
    }

    pub fn den_burrow(&self, di: usize) -> Option<&DenBurrow> {
        self.den_burrows.iter().find(|db| db.den == di)
    }

    pub fn burrow_den_at(&self, p: Pt, z: f64) -> Option<usize> {
        if self.burrow_offsets.is_empty() {
            return None;
        }
        let c = self.cell_idx(p);
        Self::csr_slice(&self.burrow_offsets, &self.burrow_items, c).iter().map(|&idx| &self.den_burrows[idx as usize]).find(|db| db.in_chamber(p, z)).map(|db| db.den)
    }

    pub fn burrow_span(&self, squeeze: f64, p: Pt, z: f64, reach: f64, want_enter: bool) -> Option<(f64, f64)> {
        if self.burrow_offsets.is_empty() {
            return None;
        }
        let c = self.cell_idx(p);
        let items = Self::csr_slice(&self.burrow_offsets, &self.burrow_items, c);
        if items.is_empty() {
            return None;
        }
        let surf = self.ground(p);
        let underground = z < surf - UNDERGROUND_MARGIN_M;
        let mut best: Option<(f64, f64, f64)> = None;
        for &idx in items {
            let db = &self.den_burrows[idx as usize];
            if squeeze > db.entrance_w + 0.12 {
                continue;
            }
            if let Some((f, ceil)) = db.span_at(p) {
                let ok = if underground {
                    z >= f - reach - 0.35 && z <= ceil + 0.35
                } else {
                    want_enter && z <= surf + 0.25 && db.opening_at(p)
                };
                if ok && f <= z + reach + 0.25 {
                    let dz = (f - z).abs();
                    if best.is_none_or(|(bdz, _, _)| dz < bdz) {
                        best = Some((dz, f, ceil));
                    }
                }
            }
        }
        best.map(|(_, f, ceil)| (f, ceil))
    }

    pub fn in_drain(&self, p: Pt, z: f64) -> bool {
        if (self.drain_node_offsets.is_empty() && self.drain_pipe_offsets.is_empty()) || z >= self.ground(p) - UNDERGROUND_MARGIN_M {
            return false;
        }
        let c = self.cell_idx(p);
        Self::csr_slice(&self.drain_node_offsets, &self.drain_node_items, c)
            .iter()
            .any(|&idx| self.drain_nodes[idx as usize].contains_at(p, z))
            || Self::csr_slice(&self.drain_pipe_offsets, &self.drain_pipe_items, c)
                .iter()
                .any(|&idx| self.drain_pipes[idx as usize].contains_at(&self.drain_nodes, p, z))
    }

    pub fn drain_span(&self, squeeze: f64, length: f64, swim: bool, p: Pt, z: f64, reach: f64, want_drop: bool) -> Option<(f64, f64, bool)> {
        if self.drain_node_offsets.is_empty() && self.drain_pipe_offsets.is_empty() {
            return None;
        }
        let c = self.cell_idx(p);
        let nodes = Self::csr_slice(&self.drain_node_offsets, &self.drain_node_items, c);
        let pipes = Self::csr_slice(&self.drain_pipe_offsets, &self.drain_pipe_items, c);
        if nodes.is_empty() && pipes.is_empty() {
            return None;
        }
        let surf = self.ground(p);
        let underground = z < surf - UNDERGROUND_MARGIN_M;
        let mut best: Option<(f64, f64, f64, bool)> = None;
        let mut offer = |dz: f64, f: f64, c: f64, wet_sump: bool| {
            if f > z + reach + 0.05 {
                return;
            }
            if best.is_none_or(|(bdz, _, _, _)| dz < bdz) {
                best = Some((dz, f, c, wet_sump));
            }
        };
        for &idx in nodes {
            let n = &self.drain_nodes[idx as usize];
            let base_f = n.floor_z();
            let sump_water = n.sump > 0.15;
            let sump_f = if sump_water && swim {
                let wl = base_f + (n.sump - 0.04).max(0.08);
                base_f.max(wl - FLOAT_DEPTH_SHARE * length.max(0.15))
            } else {
                base_f
            };
            if n.fits(squeeze) {
                if let Some((t, _lat, f, c)) = n.chute_local(p) {
                    let is_vert = n.is_vertical_inlet();
                    let f = if is_vert && t > 0.30 { sump_f } else { f };
                    let ok = if underground {
                        z >= f - reach - 0.25 && z <= c + 0.35
                    } else if is_vert {
                        want_drop && z <= n.surface_z + 0.15
                    } else {
                        z <= n.surface_z + 0.15 && (want_drop || (f - surf).abs() <= 0.25)
                    };
                    if ok {
                        offer((f - z).abs(), f, c, sump_water && t > 0.30);
                    }
                } else if n.kind == "grate_inlet" && !underground && want_drop && geom::dist(p, n.p) <= 0.35 && z <= n.surface_z + 0.15 {
                    offer((sump_f - z).abs(), sump_f, n.chamber_top_z(), sump_water);
                }
            }
            if geom::dist(p, n.chamber_pos()) <= n.radius + EPS {
                let diam = n.radius * 2.0;
                let fits = squeeze <= diam + EPS;
                let top = n.chamber_top_z();
                let grade_portal = !n.barred
                    && ((matches!(n.kind.as_str(), "culvert_portal" | "outfall") && z <= top + 0.15 && (want_drop || (sump_f - surf).abs() <= 0.25))
                        || (n.is_vertical_inlet() && want_drop && n.fits(squeeze) && z <= n.surface_z + 0.15));
                if fits && (underground || grade_portal) && z >= sump_f - reach - 0.25 && z <= top + 0.25 {
                    offer((sump_f - z).abs(), sump_f, top, sump_water);
                }
            }
        }
        for &idx in pipes {
            let dp = &self.drain_pipes[idx as usize];
            if squeeze > dp.radius * 2.0 + EPS {
                continue;
            }
            if let Some((_, _lat, f, c)) = dp.local(&self.drain_nodes, p) {
                let daylight = dp.kind == "culvert" && (f - surf).abs() <= 0.25;
                if (underground || daylight) && z >= f - reach - 0.25 && z <= c + 0.25 {
                    offer((f - z).abs(), f, c, false);
                }
            }
        }
        best.map(|(_, f, c, w)| (f, c, w))
    }

    pub fn drain_exit_shaft(&self, squeeze: f64, p: Pt, z: f64) -> Option<(Pt, f64)> {
        if self.drain_node_offsets.is_empty() {
            return None;
        }
        let c = self.cell_idx(p);
        for &idx in Self::csr_slice(&self.drain_node_offsets, &self.drain_node_items, c) {
            let n = &self.drain_nodes[idx as usize];
            if !n.is_vertical_inlet() || !n.fits(squeeze) || z >= n.surface_z - 0.08 {
                continue;
            }
            if geom::dist(p, n.chamber_pos()) <= n.radius + 0.35 {
                let exit = n.exit_pos();
                return Some((exit, self.ground(exit)));
            }
        }
        None
    }

    pub fn wire_attach_near(&self, p: Pt, z: f64, max_d: f64) -> Option<(Pt, f64, usize)> {
        if self.wire_vert_offsets.is_empty() {
            return None;
        }
        let max_d2 = max_d * max_d;
        let (i0, j0) = self.cell_of([p[0] - max_d, p[1] - max_d]);
        let (i1, j1) = self.cell_of([p[0] + max_d, p[1] + max_d]);
        let mut best: Option<(f64, (Pt, f64, usize))> = None;
        for j in j0..=j1 {
            let row = j * self.n[0];
            for i in i0..=i1 {
                for &idx in Self::csr_slice(&self.wire_vert_offsets, &self.wire_vert_items, row + i) {
                    let v = self.wire_verts[idx as usize];
                    if (v.1 - z).abs() > 0.45 {
                        continue;
                    }
                    let dx = v.0[0] - p[0];
                    let dy = v.0[1] - p[1];
                    let d2 = dx * dx + dy * dy;
                    if d2 <= max_d2 && best.is_none_or(|(bd2, _)| d2 < bd2) {
                        best = Some((d2, v));
                    }
                }
            }
        }
        best.map(|(_, v)| v)
    }

    pub fn cavity_climb(&self, building: usize, p: Pt, z: f64, squeeze: f64) -> Option<(f64, f64)> {
        let list = self.cavities.get(building)?;
        for cv in list {
            if squeeze > cv.width + EPS {
                continue;
            }
            let (q, _) = geom::seg_closest(p, cv.a, cv.b);
            if geom::dist(p, q) <= cv.width + 0.25 && z >= cv.from_z - 0.2 && z <= cv.to_z + 0.2 {
                return Some((cv.from_z, cv.to_z));
            }
        }
        None
    }

    fn in_stairwell(&self, building: usize, level_z: f64, p: Pt) -> bool {
        self.stairwells.get(building).is_some_and(|cuts| {
            cuts.iter().any(|c| {
                (c.level_z - level_z).abs() < 0.25 && {
                    let (q, t) = geom::seg_closest(p, c.from, c.to);
                    t < 0.88 && geom::dist(p, q) <= c.half_w
                }
            })
        })
    }

    pub fn entry_allows(&self, building: usize, p: Pt, b: &Probe) -> bool {
        let Some(entries) = self.building_entries.get(building) else { return false };
        let open = self.is_store_open(building);
        entries.iter().any(|e| {
            let reach = (e.width * 0.5).max(0.35) + b.r;
            let dx = p[0] - e.p[0];
            let dy = p[1] - e.p[1];
            if dx * dx + dy * dy > reach * reach {
                return false;
            }
            let z_ok = b.z0 >= e.z - 0.45 && b.z0 <= e.z + e.height + 0.45;
            z_ok && passage_fits_probe(b, e, open)
        })
    }

    pub fn closest_surface(&self, solid_idx: usize, p: Pt) -> (Pt, f64, Pt) {
        Self::closest_normal(self.get(solid_idx), p)
    }

    fn closest_normal(s: &Solid, p: Pt) -> (Pt, f64, Pt) {
        match &s.form {
            Form::Ring { ring, .. } => {
                let (q, d, edge) = geom::ring_closest(p, ring);
                let inside = geom::inside(p, ring);
                let n = if d > 1e-9 {
                    if inside {
                        [(q[0] - p[0]) / d, (q[1] - p[1]) / d]
                    } else {
                        [(p[0] - q[0]) / d, (p[1] - q[1]) / d]
                    }
                } else if ring.len() >= 2 {
                    let a = ring[edge % ring.len()];
                    let b = ring[(edge + 1) % ring.len()];
                    let ev = geom::sub(b, a);
                    let el = geom::len(ev).max(1e-8);
                    let perp = geom::perp([ev[0] / el, ev[1] / el]);
                    if geom::ring_area(ring) > 0.0 { geom::mul(perp, -1.0) } else { perp }
                } else {
                    [1.0, 0.0]
                };
                (q, if inside { -d } else { d }, n)
            }
            Form::Line { a, b, half } => {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let l = dx.hypot(dy);
                let along = if l > 1e-8 { [dx / l, dy / l] } else { [1.0, 0.0] };
                let across = geom::perp(along);
                let rel = geom::sub(p, *a);
                let (u, v) = (geom::dot(rel, along), geom::dot(rel, across));
                let inside = (0.0..=l).contains(&u) && v.abs() <= *half;
                if inside {
                    let dv = half - v.abs();
                    let du_a = u;
                    let du_b = l - u;
                    if dv <= du_a && dv <= du_b {
                        let side = if v >= 0.0 { 1.0 } else { -1.0 };
                        let n = geom::mul(across, side);
                        let q = geom::add(*a, geom::add(geom::mul(along, u), geom::mul(across, side * *half)));
                        (q, -dv, n)
                    } else if du_a <= du_b {
                        let n = geom::mul(along, -1.0);
                        let q = geom::add(*a, geom::mul(across, v));
                        (q, -du_a, n)
                    } else {
                        let q = geom::add(*b, geom::mul(across, v));
                        (q, -du_b, along)
                    }
                } else {
                    let (cu, cv) = (u.clamp(0.0, l), v.clamp(-*half, *half));
                    let q = geom::add(*a, geom::add(geom::mul(along, cu), geom::mul(across, cv)));
                    let diff = geom::sub(p, q);
                    let d = geom::len(diff);
                    let n = if d > 1e-9 {
                        [diff[0] / d, diff[1] / d]
                    } else {
                        geom::mul(across, if v >= 0.0 { 1.0 } else { -1.0 })
                    };
                    (q, d, n)
                }
            }
            Form::Disc { c, r } => {
                let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                let d = dx.hypot(dy);
                let n = if d > 1e-9 { [dx / d, dy / d] } else { [1.0, 0.0] };
                let q = [c[0] + n[0] * r, c[1] + n[1] * r];
                (q, d - r, n)
            }
            Form::Rect { c, u, half } => {
                let v = geom::perp(*u);
                let rel = geom::sub(p, *c);
                let lx = geom::dot(rel, *u);
                let ly = geom::dot(rel, v);
                if lx.abs() <= half[0] && ly.abs() <= half[1] {
                    let dx = half[0] - lx.abs();
                    let dy = half[1] - ly.abs();
                    if dx < dy {
                        let sx = if lx >= 0.0 { 1.0 } else { -1.0 };
                        let n = geom::mul(*u, sx);
                        let q = geom::add(*c, geom::add(geom::mul(*u, sx * half[0]), geom::mul(v, ly)));
                        (q, -dx, n)
                    } else {
                        let sy = if ly >= 0.0 { 1.0 } else { -1.0 };
                        let n = geom::mul(v, sy);
                        let q = geom::add(*c, geom::add(geom::mul(*u, lx), geom::mul(v, sy * half[1])));
                        (q, -dy, n)
                    }
                } else {
                    let cx = lx.clamp(-half[0], half[0]);
                    let cy = ly.clamp(-half[1], half[1]);
                    let q = geom::add(*c, geom::add(geom::mul(*u, cx), geom::mul(v, cy)));
                    let diff = geom::sub(p, q);
                    let d = geom::len(diff);
                    let n = if d > 1e-9 {
                        [diff[0] / d, diff[1] / d]
                    } else if (lx.abs() - half[0]) >= (ly.abs() - half[1]) {
                        geom::mul(*u, if lx >= 0.0 { 1.0 } else { -1.0 })
                    } else {
                        geom::mul(v, if ly >= 0.0 { 1.0 } else { -1.0 })
                    };
                    (q, d, n)
                }
            }
        }
    }

    fn indoor_candidates(&self, b: usize, p: Pt, radius: f64) -> &[u32] {
        let Some(all) = self.building_solids.get(b) else { return &[] };
        if all.len() < INDOOR_INDEX_THRESHOLD || radius > INDOOR_PAD {
            return all;
        }
        Self::csr_slice(&self.indoor_offsets, &self.indoor_items, self.cell_idx(p))
    }

    pub fn hit(&self, p: Pt, b: &Probe) -> Option<Hit> {
        self.hits_top2(p, b).0
    }

    pub fn hits_top2(&self, p: Pt, b: &Probe) -> (Option<Hit>, Option<Hit>) {
        let mut best: Option<(f64, Hit)> = None;
        let mut second: Option<(f64, Hit)> = None;
        let mut test = |i: usize| {
            let s = self.get(i);
            if matches!(s.owner, Owner::FloorSlab(..) | Owner::Stair(..)) {
                return;
            }
            if (!s.grounded && s.base >= b.z1) || (s.gap > 0.0 && b.squeeze <= s.gap) {
                return;
            }
            if matches!(s.owner, Owner::Gate(_)) && b.opens {
                return;
            }
            let bb = s.bb;
            if p[0] + b.r < bb[0] || p[0] - b.r > bb[2] || p[1] + b.r < bb[1] || p[1] - b.r > bb[3] {
                return;
            }
            let is_home = matches!(s.owner, Owner::Building(k) if b.indoor == Some(k));
            if s.top.max(s.ridge) <= b.z0 && !is_home {
                return;
            }
            if let Form::Disc { c, r } = s.form {
                let lim = r + b.r;
                let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                if dx * dx + dy * dy >= lim * lim {
                    return;
                }
            }
            let (_q, d, out_n) = Self::closest_normal(s, p);
            let (pen, normal) = if is_home {
                (b.r + d, geom::mul(out_n, -1.0))
            } else {
                (b.r - d, out_n)
            };
            if pen <= 0.0 {
                return;
            }
            let top = s.top_at(p);
            if top <= b.z0 && !is_home {
                return;
            }
            if let Owner::Building(bk) = s.owner {
                if self.entry_allows(bk, p, b) || self.in_passage(p, b.z0, b.z1, b.squeeze, Some(bk)) {
                    return;
                }
            }
            let h = Hit { solid: i, normal, top, pen };
            if best.as_ref().is_none_or(|(bp, _)| pen > *bp) {
                if let Some(prev) = best.take() {
                    if prev.1.solid != h.solid {
                        second = Some(prev);
                    }
                }
                best = Some((pen, h));
            } else if best.as_ref().is_some_and(|(_, bh)| bh.solid != i)
                && second.as_ref().is_none_or(|(sp, _)| pen > *sp)
            {
                second = Some((pen, h));
            }
        };
        if let Some(bk) = b.indoor {
            if let Some(bs) = self.building(bk) {
                test(bs);
            }
            for &idx in self.indoor_candidates(bk, p, b.r) {
                if self.list[idx as usize].building == Some(bk) {
                    test(idx as usize);
                }
            }
        } else {
            self.for_each_near_z(p, b.r, b.z1, test);
        }
        (best.map(|(_, h)| h), second.map(|(_, h)| h))
    }

    pub fn floor(&self, p: Pt, r: f64, limit: f64, indoor: Option<usize>) -> (f64, Option<usize>) {
        self.floor_for(p, r, limit, indoor, None)
    }

    pub fn floor_for(&self, p: Pt, r: f64, limit: f64, indoor: Option<usize>, on_solid: Option<usize>) -> (f64, Option<usize>) {
        self.floor_for_body(p, r, limit, indoor, on_solid, false)
    }

    pub fn floor_for_body(&self, p: Pt, r: f64, limit: f64, indoor: Option<usize>, on_solid: Option<usize>, person: bool) -> (f64, Option<usize>) {
        if let Some(b) = indoor {
            let mut best = (
                self.building(b).map_or_else(|| self.ground(p), |idx| self.list[idx].base),
                self.building(b),
            );
            let mut found_slab = false;
            for &idx in self.indoor_candidates(b, p, EPS) {
                let i = idx as usize;
                let s = &self.list[i];
                if s.building != Some(b) {
                    continue;
                }
                let bb = s.bb;
                if p[0] < bb[0] - EPS || p[0] > bb[2] + EPS || p[1] < bb[1] - EPS || p[1] > bb[3] + EPS {
                    continue;
                }
                match s.owner {
                    Owner::FloorSlab(_, _) => {
                        if let Form::Ring { ring, .. } = &s.form {
                            if geom::inside(p, ring) && s.top <= limit + EPS && !self.in_stairwell(b, s.top, p) {
                                if !found_slab || s.top > best.0 {
                                    best = (s.top, Some(i));
                                    found_slab = true;
                                }
                            }
                        }
                    }
                    Owner::Stair(_, _) => {
                        if let Form::Rect { c, u, half } = s.form {
                            if rect_covers(c, u, half, p) {
                                let z = s.top_at(p);
                                if z <= limit + 0.35 && (!found_slab || z > best.0) {
                                    best = (z, Some(i));
                                    found_slab = true;
                                }
                            }
                        }
                    }
                    Owner::Furniture(_, _) => {
                        if let Form::Rect { c, u, half } = s.form {
                            if rect_covers(c, u, half, p) && s.top <= limit + EPS && s.top > best.0 {
                                best = (s.top, Some(i));
                                found_slab = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
            return best;
        }
        let mut best = (self.ground(p), None);
        if let Some((uf, _)) = self.in_underpass(p, limit - 0.15) {
            best = (uf, None);
        }
        self.for_each_near_z(p, r, limit + EPS, |i| {
            let s = self.get(i);
            if person && matches!(s.owner, Owner::Parked(_) | Owner::Vehicle(_) | Owner::Barrier(_)) {
                return;
            }
            let is_tree = matches!(s.owner, Owner::Tree(_));
            let tree_perch = is_tree && on_solid == Some(i) && s.perch > 0.0;
            let pad = if is_tree {
                if tree_perch { s.perch } else { 0.0 }
            } else if matches!(s.owner, Owner::Wire(_)) {
                0.12
            } else {
                s.perch
            };
            let bb = s.bb;
            if p[0] + pad < bb[0] || p[0] - pad > bb[2] || p[1] + pad < bb[1] || p[1] - pad > bb[3] {
                return;
            }
            if s.base > limit + EPS || s.top.max(s.ridge) <= best.0 || (s.slope.is_none() && s.top > limit + EPS) {
                return;
            }
            let z = match &s.form {
                Form::Ring { ring, .. } if geom::inside(p, ring) => Self::roof_z(s, p),
                Form::Disc { c, r: dr } => {
                    let lim = if is_tree {
                        if tree_perch { s.perch.max(*dr) } else { *dr }
                    } else if s.perch > 0.0 {
                        s.perch.max(*dr)
                    } else {
                        *dr
                    };
                    let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                    if dx * dx + dy * dy <= lim * lim {
                        s.top
                    } else {
                        return;
                    }
                }
                Form::Line { a, b, .. } if s.width > 0.0 => {
                    let lim = if matches!(s.owner, Owner::Wire(_)) { (s.width * 0.5).max(0.12) } else { s.width * 0.5 };
                    if geom::dist(p, geom::seg_closest(p, *a, *b).0) <= lim {
                        s.top_at(p)
                    } else {
                        return;
                    }
                }
                Form::Rect { c, u, half } if rect_covers(*c, *u, *half, p) => s.top_at(p),
                _ => return,
            };
            if z <= limit + EPS && z > best.0 {
                best = (z, Some(i));
            }
        });
        best
    }

    pub fn clear(&self, a: Pt, za: f64, b: Pt, zb: f64, ignore: Option<usize>) -> f64 {
        self.clear_pair_inner(a, za, b, zb, zb, ignore, 0).0
    }

    pub fn walls_clear(&self, a: Pt, za: f64, b: Pt, zb: f64) -> bool {
        self.clear_pair_inner(a, za, b, zb, zb, None, 1).0 > 0.0
    }

    pub fn opaque_clear(&self, a: Pt, za: f64, b: Pt, zb: f64) -> bool {
        self.clear_pair_inner(a, za, b, zb, zb, None, 2).0 > 0.0
    }

    pub fn opening_allows_line(
        &self,
        building: usize,
        out_p: Pt,
        out_z: f64,
        in_p: Pt,
        in_z: f64,
        t: &Traits,
        require_access: bool,
    ) -> Option<Pt> {
        let entries = self.building_entries.get(building)?;
        let store_open = self.is_store_open(building);
        let b_solid = self.building(building);
        for e in entries {
            let open_ok = match e.kind {
                EntryKind::OpenDoor => e.open || store_open,
                EntryKind::DoorGap | EntryKind::GarageDoorGap => false,
                _ => e.open && (!require_access || passage_fits(t, e, store_open, true)),
            };
            if !open_ok {
                continue;
            }
            let (closest, u) = geom::seg_closest(e.p, out_p, in_p);
            let horiz_reach = (e.width * 0.5).max(0.35) + 0.25;
            if geom::dist(e.p, closest) > horiz_reach {
                continue;
            }
            let z_at = out_z + (in_z - out_z) * u;
            if z_at < e.z - 0.35 || z_at > e.z + e.height + 0.35 {
                continue;
            }
            let ez = e.z + e.height * 0.5;
            if self.clear_pair_inner(out_p, out_z, e.p, ez, ez, b_solid, 1).0 > 0.0 {
                return Some(e.p);
            }
        }
        None
    }

    pub fn clear_pair(&self, a: Pt, za: f64, b: Pt, zb1: f64, zb2: f64, ignore: Option<usize>) -> (f64, f64) {
        self.clear_pair_inner(a, za, b, zb1, zb2, ignore, 0)
    }

    fn clear_pair_inner(&self, a: Pt, za: f64, b: Pt, zb1: f64, zb2: f64, ignore: Option<usize>, mode: u8) -> (f64, f64) {
        let two = zb1 != zb2;
        let mut left1 = 1.0;
        let mut left2 = if two { 1.0 } else { 0.0 };
        let mut seen1: Vec<usize> = Vec::new();
        let mut seen2: Vec<usize> = Vec::new();
        let (ax0, ax1) = (a[0].min(b[0]), a[0].max(b[0]));
        let (ay0, ay1) = (a[1].min(b[1]), a[1].max(b[1]));
        let (z_lo, z_hi) = (za.min(zb1).min(zb2), za.max(zb1).max(zb2));
        let test = |i: usize, left1: &mut f64, left2: &mut f64, seen1: &mut Vec<usize>, seen2: &mut Vec<usize>| -> bool {
            let s = self.get(i);
            if Some(i) == ignore || s.see_through >= 1.0 {
                return false;
            }
            if mode == 1 && (!matches!(s.owner, Owner::Building(_) | Owner::Barrier(_)) || s.see_through > 0.0) {
                return false;
            }
            if mode == 2
                && (!matches!(
                    s.owner,
                    Owner::Building(_) | Owner::Barrier(_) | Owner::Element(_) | Owner::Porch(_) | Owner::Prop(_) | Owner::Parked(_)
                ) || s.see_through >= 0.5)
            {
                return false;
            }
            let top = if matches!(s.owner, Owner::Building(_)) { s.ridge } else { s.top };
            if z_lo >= top || z_hi <= s.base {
                return false;
            }
            let bb = s.bb;
            if bb[2] < ax0 || bb[0] > ax1 || bb[3] < ay0 || bb[1] > ay1 {
                return false;
            }
            let cross = match &s.form {
                Form::Ring { ring, .. } => {
                    let n = ring.len();
                    (0..n).find_map(|k| geom::seg_cross(a, b, ring[k], ring[(k + 1) % n]).map(|x| x.0))
                }
                Form::Line { a: p, b: q, .. } => geom::seg_cross(a, b, *p, *q).map(|x| x.0),
                Form::Disc { c, r } => {
                    let (q, t) = geom::seg_closest(*c, a, b);
                    let dx = q[0] - c[0];
                    let dy = q[1] - c[1];
                    (dx * dx + dy * dy < r * r && t > 0.0 && t < 1.0).then_some(t)
                }
                Form::Rect { c, u, half } => rect_seg_cross(*c, *u, *half, a, b),
            };
            if let Some(t) = cross {
                if *left1 > 0.0 {
                    let z1 = za + (zb1 - za) * t;
                    if z1 < top && z1 > s.base {
                        if s.see_through <= 0.0 || (mode == 2 && s.see_through < 0.5) {
                            *left1 = 0.0;
                        } else if !seen1.contains(&i) {
                            seen1.push(i);
                            *left1 *= s.see_through;
                        }
                    }
                }
                if two && *left2 > 0.0 {
                    let z2 = za + (zb2 - za) * t;
                    if z2 < top && z2 > s.base {
                        if s.see_through <= 0.0 || (mode == 2 && s.see_through < 0.5) {
                            *left2 = 0.0;
                        } else if !seen2.contains(&i) {
                            seen2.push(i);
                            *left2 *= s.see_through;
                        }
                    }
                }
                return *left1 == 0.0 && *left2 == 0.0;
            }
            false
        };
        let base = self.list.len();
        for k in 0..self.dynamic.len() {
            if test(base + k, &mut left1, &mut left2, &mut seen1, &mut seen2) {
                return (0.0, 0.0);
            }
        }
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (sx, sy) = self.cell_of(a);
        let (ex, ey) = self.cell_of(b);
        let (mut gx, mut gy) = (sx as i64, sy as i64);
        let (tex, tey) = (ex as i64, ey as i64);
        let step_x: i64 = if dx > 0.0 { 1 } else if dx < 0.0 { -1 } else { 0 };
        let step_y: i64 = if dy > 0.0 { 1 } else if dy < 0.0 { -1 } else { 0 };
        let mut t_max_x = if step_x > 0 {
            ((self.origin[0] + (gx + 1) as f64 * self.cell) - a[0]) / dx
        } else if step_x < 0 {
            ((self.origin[0] + gx as f64 * self.cell) - a[0]) / dx
        } else {
            f64::INFINITY
        };
        let mut t_max_y = if step_y > 0 {
            ((self.origin[1] + (gy + 1) as f64 * self.cell) - a[1]) / dy
        } else if step_y < 0 {
            ((self.origin[1] + gy as f64 * self.cell) - a[1]) / dy
        } else {
            f64::INFINITY
        };
        let t_delta_x = if step_x != 0 { (self.cell / dx).abs() } else { f64::INFINITY };
        let t_delta_y = if step_y != 0 { (self.cell / dy).abs() } else { f64::INFINITY };
        let max_steps = ((tex - gx).abs() + (tey - gy).abs()) as usize + 2;
        for _ in 0..max_steps {
            if gx >= 0 && gy >= 0 && (gx as usize) < self.n[0] && (gy as usize) < self.n[1] {
                for &idx in self.sight_slice(gy as usize * self.n[0] + gx as usize) {
                    if test(idx as usize, &mut left1, &mut left2, &mut seen1, &mut seen2) {
                        return (0.0, 0.0);
                    }
                }
            }
            if gx == tex && gy == tey {
                break;
            }
            if t_max_x < t_max_y {
                t_max_x += t_delta_x;
                gx += step_x;
            } else if t_max_y < t_max_x {
                t_max_y += t_delta_y;
                gy += step_y;
            } else {
                for &(cx, cy) in &[(gx + step_x, gy), (gx, gy + step_y)] {
                    if cx >= 0 && cy >= 0 && (cx as usize) < self.n[0] && (cy as usize) < self.n[1] {
                        for &idx in self.sight_slice(cy as usize * self.n[0] + cx as usize) {
                            if test(idx as usize, &mut left1, &mut left2, &mut seen1, &mut seen2) {
                                return (0.0, 0.0);
                            }
                        }
                    }
                }
                t_max_x += t_delta_x;
                t_max_y += t_delta_y;
                gx += step_x;
                gy += step_y;
            }
        }
        (left1, if two { left2 } else { left1 })
    }
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    #[test]
    fn indoor_index_keeps_every_overlap_in_original_order() {
        use map::layers::{Interior, Level};
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = Map::default();
        map.meta.half_size = 50.0;
        let outline = vec![vec![[0., 0.], [40., 0.], [40., 20.], [0., 20.], [0., 0.]]];
        map.buildings.push(map::schema::Building { rings: outline.clone(), eave: 4.0, ridge: 4.0, ..Default::default() });
        let furniture = (0..100).map(|i| Prop {
            kind: "bed".into(), p: [1. + (i % 20) as f64 * 2., 1. + (i / 20) as f64 * 4.],
            yaw: 0.5, height: 0.6, text: String::new(), source: String::new(), inferred: false,
            attrs: Default::default(), filled_by: String::new(),
        }).collect();
        map.interiors.push(Interior {
            building: 0,
            levels: vec![Level { outline, furniture, height: 3., ..Default::default() }],
            ..Default::default()
        });
        let solids = Solids::from_map(&map, &GameLayer::default(), &[], crate::body::def());
        let all = &solids.building_solids[0];
        assert!(solids.indoor_candidates(0, [5., 5.], EPS).len() < all.len());
        for x in 0..80 {
            let p = [x as f64 * 0.5, (x % 19) as f64];
            for r in [EPS, 0.2, INDOOR_PAD, INDOOR_PAD + 0.1] {
                let overlaps = |&&i: &&u32| {
                    let [x0, y0, x1, y1] = solids.list[i as usize].bb;
                    p[0] + r >= x0 && p[0] - r <= x1 && p[1] + r >= y0 && p[1] - r <= y1
                };
                assert!(solids.indoor_candidates(0, p, r).iter().filter(overlaps).eq(all.iter().filter(overlaps)));
            }
        }
    }

    #[test]
    fn indexed_lift_matches_ray_crossings_at_edges_and_between_rows() {
        let mut points: Vec<_> = (0..320).map(|i| {
            let angle = i as f64 * std::f64::consts::TAU / 320.0;
            let r = 40.0 + 6.0 * (angle * 7.0).sin();
            [r * angle.cos(), r * angle.sin()]
        }).collect();
        points.push(points[0]);
        let ring = LiftRing::new(points.clone());
        assert!(!ring.rows.is_empty());
        for &p in &points {
            assert_eq!(ring.contains(p), geom::inside(p, &points));
        }
        for row in 0..=ring.rows.len() {
            let y = ring.bb[1] + row as f64 / ring.scale;
            for x in -50..=50 {
                let p = [x as f64, y];
                assert_eq!(ring.contains(p), geom::inside(p, &points));
            }
        }
        let zigzag = LiftRing::new((0..256).map(|i| [i as f64, (i % 2) as f64]).collect());
        assert!(zigzag.rows.is_empty());
        assert_eq!(zigzag.contains([1.25, 0.5]), geom::inside([1.25, 0.5], &zigzag.vertices));
    }

    #[test]
    fn stop_sign_does_not_block_the_walkway_as_a_shelter() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut stop = Prop {
            kind: "bus_stop".into(), p: [0.0; 2], yaw: 0.8, height: 1.0, text: String::new(),
            source: "osm".into(), inferred: true, filled_by: String::new(), attrs: Default::default(),
        };
        for shelter in ["", "no", "yes"] {
            if !shelter.is_empty() {
                stop.attrs.insert("shelter".into(), shelter.into());
            }
            let mut solids = Vec::new();
            push_prop_solids(0, &stop, 0.0, crate::body::def(), &mut solids);
            if shelter == "yes" {
                assert!(solids.iter().any(|s| s.base > 2.0 && s.top > 2.5 && s.width > 1.5));
            } else {
                assert!(matches!(solids[0].form, Form::Disc { r, .. } if r < 0.1));
                assert!(solids.iter().all(|s| s.width < 0.2));
            }
        }
    }

    #[test]
    fn raised_walk_has_separate_sections_and_a_hole() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut m = Map::default();
        m.meta.half_size = 25.0;
        let square = |x: f64, y: f64, w: f64| vec![[x,y],[x+w,y],[x+w,y+w],[x,y+w],[x,y]];
        m.surfaces.push(map::schema::Surface {
            kind: "walk".into(), lift: 0.15,
            rings: vec![square(0.0,0.0,5.0),square(1.0,1.0,2.0),square(12.0,0.0,5.0)],
            ..Default::default()
        });
        let grid = LiftGrid::new(&m, crate::body::def());
        assert_eq!(grid.at([4.0,2.0]), 0.15);
        assert_eq!(grid.at([2.0,2.0]), 0.0);
        assert_eq!(grid.at([13.0,2.0]), 0.15);
        assert_eq!(grid.at([10.0,2.0]), 0.0);
    }

    #[test]
    fn persons_do_not_stand_on_parked_vehicles() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        let mut layer = GameLayer::default();
        layer.cars.push(map::game::Car {
            home: None,
            p: [0.0, 0.0],
            dir: [1.0, 0.0],
            spot: "driveway".into(),
            length: 4.4,
            width: 1.8,
            leave: vec![],
            out: vec![],
            out_speed: 0.0,
        });
        let s = Solids::from_map(&m, &layer, &[], crate::body::def());
        let (animal_z, animal_on) = s.floor_for_body([0.0, 0.0], 0.25, 2.0, None, None, false);
        assert!(animal_z > 1.0 && animal_on.is_some());
        let (person_z, person_on) = s.floor_for_body([0.0, 0.0], 0.25, 2.0, None, None, true);
        assert_eq!(person_z, 0.0);
        assert!(person_on.is_none());
    }

    #[test]
    fn skunk_enters_and_exits_subterranean_den_chamber() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        let mut layer = GameLayer::default();
        layer.dens.push(map::game::Den {
            species: "striped_skunk".into(),
            kind: "under".into(),
            p: [0.0, 0.0],
            z: 0.0,
            facing: [1.0, 0.0],
            entrance: [0.35, 0.35],
            holes: vec![],
            sleeps: 1,
            nursery: false,
            latrine: None,
            from: String::new(),
        });
        let s = Solids::from_map(&m, &layer, &[], crate::body::def());
        assert_eq!(s.den_burrows.len(), 1);
        let traits = crate::body::Traits::of("striped_skunk", 2.0, 1.0).unwrap();
        let mut b = crate::body::Body::new(traits, [0.4, 0.0], 0.0);
        let in_intent = crate::body::Intent { dir: [-1.0, 0.0], gait: Some(crate::body::Gait::Walk), jump: false, drop: true, enter: true };
        for _ in 0..45 {
            crate::body::motion::step(&mut b, &in_intent, &s, 0.05);
        }
        assert!(b.z < -0.25, "expected skunk inside chamber below -0.25 m, got z={:.3} p={:?}", b.z, b.p);
        assert!(s.in_burrow(b.p, b.z));
        let out_intent = crate::body::Intent { dir: [1.0, 0.0], gait: Some(crate::body::Gait::Walk), jump: false, drop: false, enter: false };
        for _ in 0..60 {
            crate::body::motion::step(&mut b, &out_intent, &s, 0.05);
        }
        assert!(b.z >= -0.05, "expected skunk back on surface ground, got z={:.3} p={:?}", b.z, b.p);
    }

    #[test]
    fn earth_den_walk_in_follows_the_tunnel_down_and_back_out() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        let mut layer = GameLayer::default();
        layer.dens.push(map::game::Den {
            species: "fox".into(),
            kind: "earth".into(),
            p: [0.0, 0.0],
            z: 0.0,
            facing: [0.0, 1.0],
            entrance: [0.2, 0.26],
            holes: vec![],
            sleeps: 1,
            nursery: false,
            latrine: None,
            from: String::new(),
        });
        let s = Solids::from_map(&m, &layer, &[], crate::body::def());
        let traits = crate::body::Traits::of("striped_skunk", 2.0, 1.0).unwrap();
        let mut b = crate::body::Body::new(traits, [0.0, 1.1], 0.0);
        let walk = |dir: [f64; 2]| crate::body::Intent { dir, gait: Some(crate::body::Gait::Walk), jump: false, drop: false, enter: true };
        let mut prev = b.z;
        let mut max_z = b.z;
        for _ in 0..50 {
            crate::body::motion::step(&mut b, &walk([0.0, -1.0]), &s, 0.05);
            assert!(prev - b.z <= 0.12, "tunnel floor dropped {:.2} m in one step at {:?}", prev - b.z, b.p);
            max_z = max_z.max(b.z);
            prev = b.z;
        }
        assert!(max_z <= 0.01, "skunk climbed above the mouth to {max_z:.2}");
        assert!(s.in_burrow(b.p, b.z) && b.z < -1.0, "expected chamber floor, got z={:.2} p={:?}", b.z, b.p);
        for _ in 0..60 {
            crate::body::motion::step(&mut b, &walk([0.0, 1.0]), &s, 0.05);
            assert!(b.z - prev <= 0.12, "tunnel rose {:.2} m in one step at {:?}", b.z - prev, b.p);
            prev = b.z;
        }
        assert!(!s.in_burrow(b.p, b.z) && b.z.abs() < 0.05 && b.p[1] > 0.5, "expected skunk back out on the lawn, got z={:.2} p={:?}", b.z, b.p);
        for _ in 0..50 {
            crate::body::motion::step(&mut b, &walk([0.0, -1.0]), &s, 0.05);
        }
        b.p = s.den_burrows[0].stash_spot();
        assert!(s.in_burrow(b.p, b.z), "expected the skunk at the stash corner, got z={:.2} p={:?}", b.z, b.p);
        for _ in 0..120 {
            let to_mouth = crate::geom::norm(crate::geom::sub([0.0, 0.3], b.p));
            crate::body::motion::step(&mut b, &walk(to_mouth), &s, 0.05);
        }
        assert!(!s.in_burrow(b.p, b.z) && b.z.abs() < 0.05, "heading for the mouth from the stash corner must slide out, got z={:.2} p={:?}", b.z, b.p);
    }

    fn earth(species: &str, holes: Vec<Pt>) -> map::game::Den {
        map::game::Den {
            species: species.into(),
            kind: "earth".into(),
            p: [0.0, 0.0],
            z: 0.0,
            facing: [0.0, 1.0],
            entrance: [0.2, 0.26],
            holes,
            sleeps: 1,
            nursery: false,
            latrine: None,
            from: String::new(),
        }
    }

    fn walks_in_from(s: &Solids, hole: Pt, kind: &str) -> bool {
        let traits = crate::body::Traits::of(kind, 3.0, 1.0).unwrap();
        let chamber = s.den_burrows[0].chamber;
        let dir = crate::geom::norm(crate::geom::sub(chamber, hole));
        let from = crate::geom::sub(hole, crate::geom::mul(dir, 0.6));
        let mut b = crate::body::Body::new(traits, from, 0.0);
        let intent = crate::body::Intent { dir, gait: Some(crate::body::Gait::Walk), jump: false, drop: true, enter: true };
        for _ in 0..200 {
            if crate::geom::dist(b.p, from) >= 1.6 {
                break;
            }
            crate::body::motion::step(&mut b, &intent, s, 0.05);
        }
        s.in_burrow(b.p, b.z) && b.z < -0.4
    }

    const MOUND_CLEAR_OF_MOUTH_M: f64 = 0.9;

    #[test]
    fn walking_over_the_mound_never_drops_a_badger_into_the_chamber() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        let mut layer = GameLayer::default();
        layer.dens.push(earth("badger", vec![]));
        let s = Solids::from_map(&m, &layer, &[], crate::body::def());
        let db = s.den_burrows[0].clone();
        let side = db.side();
        for off in [-0.6, -0.3, 0.0, 0.3, 0.6] {
            for along in [-0.4, 0.0, 0.4] {
                let over = crate::geom::add(crate::geom::add(db.chamber, crate::geom::mul(side, off)), crate::geom::mul(db.facing, along));
                for dir in [side, crate::geom::mul(side, -1.0), db.facing] {
                    let from = crate::geom::sub(over, crate::geom::mul(dir, 2.5));
                    let traits = crate::body::Traits::of("eurasian_badger", 3.0, 1.0).unwrap();
                    let mut b = crate::body::Body::new(traits, from, s.ground(from));
                    let intent = crate::body::Intent { dir, gait: Some(crate::body::Gait::Walk), jump: false, drop: true, enter: true };
                    for _ in 0..120 {
                        if crate::geom::dist(b.p, db.mouth) < MOUND_CLEAR_OF_MOUTH_M {
                            break;
                        }
                        crate::body::motion::step(&mut b, &intent, &s, 0.05);
                        assert!(!s.in_burrow(b.p, b.z), "badger crossing the mound at {over:?} heading {dir:?} fell into the den at {:?} z={:.2}", b.p, b.z);
                    }
                }
            }
        }
        assert!(walks_in_from(&s, db.mouth, "eurasian_badger"), "the mouth must still lead in");
    }

    #[test]
    fn a_vacant_earth_has_one_walkable_opening_and_a_lived_in_ones_holes_all_lead_in() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        let side_hole = [1.7, -2.6];
        let mut vacant = GameLayer::default();
        vacant.dens.push(earth("badger", vec![side_hole]));
        let s = Solids::from_map(&m, &vacant, &[], crate::body::def());
        assert!(open_holes(&vacant, 0).is_empty());
        assert!(s.den_burrows[0].holes.is_empty());
        assert!(shown_dens(&vacant)[0].holes.is_empty());
        assert!(walks_in_from(&s, [0.0, 0.0], "eurasian_badger"), "the main mouth must lead into the chamber");
        assert!(!walks_in_from(&s, side_hole, "eurasian_badger"), "a vacant earth's side hole must not lead in");
        let mut lived = vacant.clone();
        lived.animals.push(map::game::Animal { species: "badger".into(), sex: "f".into(), core: 0, dens: vec![0], kingdom: None });
        let s = Solids::from_map(&m, &lived, &[], crate::body::def());
        assert_eq!(s.den_burrows[0].holes.len(), 1);
        assert_eq!(shown_dens(&lived)[0].holes, vec![side_hole]);
        assert!(walks_in_from(&s, side_hole, "eurasian_badger"), "a lived-in earth's side hole must lead in");
    }

    #[test]
    fn a_badger_walks_on_its_heaped_bedding_instead_of_sinking_into_it() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        let mut layer = GameLayer::default();
        layer.dens.push(earth("badger", vec![]));
        let mut s = Solids::from_map(&m, &layer, &[], crate::body::def());
        assert!(s.den_burrows[0].bed().is_empty(), "an unlined chamber has a bare floor");
        assert!(s.rebuild_den(&layer, 0, 2, &[]));
        let db = s.den_burrows[0].clone();
        let bed = db.bed();
        assert!(bed.len() >= 9 && bed.iter().all(|hp| hp.h <= (db.ceil_z - db.floor_z) * 0.4), "a two-load lining heaps a bed that leaves headroom");
        assert!(db.bed_at(db.chamber) > 0.1, "the bed rises off the chamber floor");
        assert!((db.span_at(db.chamber).unwrap().0 - db.floor_z - db.bed_at(db.chamber)).abs() < 1e-9);
        let traits = crate::body::Traits::of("eurasian_badger", 3.0, 1.0).unwrap();
        let u = db.side();
        let from = crate::geom::add(db.chamber, crate::geom::mul(u, -db.width * 0.3));
        let to = crate::geom::add(db.chamber, crate::geom::mul(u, db.width * 0.3));
        let mut b = crate::body::Body::new(traits, from, db.floor_z + db.bed_at(from));
        let mut lowest: f64 = f64::INFINITY;
        for k in 0..200 {
            let intent = crate::body::Intent { dir: crate::geom::norm(crate::geom::sub(to, b.p)), gait: Some(crate::body::Gait::Walk), jump: false, drop: false, enter: true };
            crate::body::motion::step(&mut b, &intent, &s, 0.05);
            if k > 10 {
                lowest = lowest.min(b.z - (db.floor_z + db.bed_at(b.p)));
            }
            if crate::geom::dist(b.p, to) < 0.1 {
                break;
            }
        }
        assert!(lowest > -0.04, "the badger's feet stay on top of the bedding, sank {lowest:.3} m");
    }

    #[test]
    fn lining_deepens_and_widens_the_chamber_and_a_built_bolt_hole_is_walkable_both_ways() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        let mut layer = GameLayer::default();
        layer.dens.push(earth("badger", vec![]));
        let mut s = Solids::from_map(&m, &layer, &[], crate::body::def());
        let bare = s.den_burrows[0].clone();
        assert!(s.rebuild_den(&layer, 0, 1, &[]));
        let lined = s.den_burrows[0].clone();
        assert!(lined.width > bare.width * 1.2 && lined.depth > bare.depth * 1.2, "lining must widen the chamber");
        assert!(lined.floor_z < bare.floor_z - 0.1, "lining must dig the floor deeper");
        let hole = crate::geom::add(lined.chamber, [0.4, -5.0]);
        assert!(s.rebuild_den(&layer, 0, 1, &[hole]));
        assert_eq!(s.den_burrows[0].holes.len(), 1);
        let db = s.den_burrows[0].clone();
        let traits = crate::body::Traits::of("eurasian_badger", 3.0, 1.0).unwrap();
        let inward = crate::geom::norm(crate::geom::sub(db.chamber, hole));
        let mut b = crate::body::Body::new(traits.clone(), crate::geom::sub(hole, crate::geom::mul(inward, 0.6)), 0.0);
        for _ in 0..240 {
            let dir = crate::geom::norm(crate::geom::sub(db.chamber, b.p));
            let intent = crate::body::Intent { dir, gait: Some(crate::body::Gait::Walk), jump: false, drop: true, enter: true };
            crate::body::motion::step(&mut b, &intent, &s, 0.05);
            if crate::geom::dist(b.p, db.chamber) < 0.3 {
                break;
            }
        }
        assert!(s.burrow_den_at(b.p, b.z) == Some(0) && b.z < db.floor_z + 0.2, "the bolt-hole must lead into the chamber, got p={:?} z={:.2}", b.p, b.z);
        let mut b = crate::body::Body::new(traits, db.chamber, db.floor_z + db.bed_at(db.chamber));
        assert!(s.in_burrow(b.p, b.z));
        let mut prev = b.z;
        for _ in 0..240 {
            let dir = crate::geom::norm(crate::geom::sub(crate::geom::add(hole, [0.0, -1.0]), b.p));
            let intent = crate::body::Intent { dir, gait: Some(crate::body::Gait::Walk), jump: false, drop: true, enter: true };
            crate::body::motion::step(&mut b, &intent, &s, 0.05);
            assert!(b.z - prev <= 0.15, "tunnel rose {:.2} m in one step at {:?}", b.z - prev, b.p);
            prev = b.z;
            if crate::geom::dist(b.p, db.chamber) > crate::geom::dist(hole, db.chamber) + 0.6 {
                break;
            }
        }
        assert!(!s.in_burrow(b.p, b.z) && crate::geom::dist(b.p, hole) < 1.2 && (b.z - s.ground(b.p)).abs() < 0.1, "the badger must come up out of the bolt-hole, got p={:?} z={:.2}", b.p, b.z);
    }

    #[test]
    fn a_badger_earth_chamber_is_sized_to_the_badger_and_lets_it_turn_round() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut m = Map::default();
        m.meta.half_size = 20.0;
        let mut layer = GameLayer::default();
        layer.dens.push(earth("badger", vec![]));
        let s = Solids::from_map(&m, &layer, &[], crate::body::def());
        let db = &s.den_burrows[0];
        let k = crate::mind::traits::table().kind.get("eurasian_badger").unwrap().clone();
        assert!((db.width - k.length_m * 1.2).abs() < 1e-9 && (db.depth - k.length_m * 1.4).abs() < 1e-9 && (db.ceil_z - db.floor_z - k.hip_m * 2.0).abs() < 1e-9);
        assert!(db.width <= 1.2 && db.depth <= 1.2, "chamber {:.2} x {:.2} m is a room, not a scrape", db.width, db.depth);
        let traits = crate::body::Traits::of("eurasian_badger", 3.0, 1.0).unwrap();
        let half = traits.length * 0.5;
        for deg in (0..360).step_by(15) {
            let a = (deg as f64).to_radians();
            let lat = (a.cos() * half).abs();
            let fwd = (a.sin() * half).abs();
            assert!(lat <= db.width * 0.5 && fwd <= db.depth * 0.5, "nose or tail hits the wall at yaw {deg}");
        }
        let mut b = crate::body::Body::new(traits, [0.0, 1.0], 0.0);
        let walk = |dir: Pt| crate::body::Intent { dir, gait: Some(crate::body::Gait::Walk), jump: false, drop: true, enter: true };
        for _ in 0..120 {
            let dir = crate::geom::norm(crate::geom::sub(db.chamber, b.p));
            crate::body::motion::step(&mut b, &walk(dir), &s, 0.05);
        }
        assert!(s.in_burrow(b.p, b.z));
        let facing_in = b.yaw;
        for _ in 0..3 {
            crate::body::motion::step(&mut b, &walk([0.0, 1.0]), &s, 0.05);
        }
        let turned = (b.yaw - facing_in + std::f64::consts::PI * 3.0).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
        assert!(turned.abs().to_degrees() > 150.0, "the badger must turn round in its chamber, turned {:.0} deg", turned.to_degrees());
        assert!(s.in_burrow(b.p, b.z) && crate::geom::dist(b.p, db.chamber) < 0.45, "turning round must keep the badger in its chamber, at {:?}", b.p);
    }
}
