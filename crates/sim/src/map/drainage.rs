use super::{MapData, Vec2};

const EPS: f32 = 1e-3;
pub const KERB_INSET_M: f32 = 0.12;
pub const THROAT_DROP_M: f32 = 0.038;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrainNodeKind {
    CurbInlet,
    GrateInlet,
    Junction,
    CulvertPortal,
    Outfall,
}

impl DrainNodeKind {
    pub fn is_entry(self) -> bool {
        !matches!(self, DrainNodeKind::Junction)
    }

    pub fn code(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrainNode {
    pub kind: DrainNodeKind,
    pub pos: Vec2,
    pub facing: Vec2,
    pub surface_z: f32,
    pub invert_z: f32,
    pub radius_m: f32,
    pub aperture_w_cm: f32,
    pub aperture_h_cm: f32,
    pub recorded: bool,
}

impl DrainNode {
    pub fn facing_unit(&self) -> Vec2 {
        let l = self.facing.len();
        if l > 1e-6 { self.facing / l } else { Vec2::new(1.0, 0.0) }
    }

    pub fn curb_back_m(&self) -> f32 {
        KERB_INSET_M + ((self.surface_z - self.invert_z).abs() / 0.72).clamp(0.76, 1.25)
    }

    pub fn chamber_pos(&self) -> Vec2 {
        let u = self.facing_unit();
        match self.kind {
            DrainNodeKind::CurbInlet => self.pos - u * self.curb_back_m(),
            DrainNodeKind::GrateInlet => self.pos - u * 0.55,
            DrainNodeKind::Junction | DrainNodeKind::CulvertPortal | DrainNodeKind::Outfall => self.pos,
        }
    }

    pub fn chamber_top_z(&self) -> f32 {
        match self.kind {
            DrainNodeKind::CulvertPortal | DrainNodeKind::Outfall => self.invert_z + 2.0 * self.radius_m,
            _ => (self.surface_z - 0.08).max(self.invert_z + 0.65),
        }
    }

    pub fn chute_span(&self, map: &MapData) -> Option<(Vec2, Vec2, f32, f32, f32)> {
        let u = self.facing_unit();
        match self.kind {
            DrainNodeKind::Junction => None,
            DrainNodeKind::CurbInlet => Some((
                self.pos - u * (KERB_INSET_M - 0.04),
                self.chamber_pos(),
                (self.aperture_w_cm / 200.0).max(0.28),
                self.surface_z - THROAT_DROP_M,
                self.invert_z,
            )),
            DrainNodeKind::GrateInlet => Some((self.pos + u * 0.35, self.chamber_pos(), (self.aperture_w_cm / 200.0).max(0.22), self.surface_z, self.invert_z)),
            DrainNodeKind::CulvertPortal | DrainNodeKind::Outfall => {
                let apron = ((self.surface_z - self.invert_z).abs() / 0.52).clamp(0.85, 2.2);
                let outer = self.pos + u * apron;
                Some((outer, self.pos, self.radius_m.max(0.32), map.ground_height(outer), self.invert_z))
            }
        }
    }

    pub fn excavation_box(&self, map: &MapData) -> Option<(Vec2, Vec2, f32, f32, f32)> {
        let u = self.facing_unit();
        match self.kind {
            DrainNodeKind::CulvertPortal | DrainNodeKind::Outfall => {
                let (outer, inner, hw, _, _) = self.chute_span(map)?;
                let p0 = inner - u * 0.12;
                let p1 = outer + u * 0.08;
                let c = p0.lerp(p1, 0.5);
                let hl = p0.dist(p1) * 0.5;
                Some((c, u, hl, hw + 0.24, self.invert_z - 0.25))
            }
            DrainNodeKind::CurbInlet => {
                let back = self.curb_back_m();
                let hw = (self.aperture_w_cm / 200.0).max(0.28);
                let s0 = -back + 0.04;
                let s1 = -KERB_INSET_M + 0.06;
                let c = self.pos + u * ((s0 + s1) * 0.5);
                Some((c, u, (s1 - s0) * 0.5, hw + 0.04, self.invert_z - 0.2))
            }
            DrainNodeKind::GrateInlet | DrainNodeKind::Junction => None,
        }
    }

    pub fn chute_local(&self, map: &MapData, p: Vec2) -> Option<(f32, f32, f32, f32)> {
        let (outer, inner, half_w, outer_z, inner_z) = self.chute_span(map)?;
        let d = inner - outer;
        let len = d.len().max(1e-4);
        let u = d / len;
        let rel = p - outer;
        let (s, lat) = (rel.dot(u), u.cross(rel));
        if s < -EPS || s > len + EPS || lat.abs() > half_w + EPS {
            return None;
        }
        let t = (s / len).clamp(0.0, 1.0);
        let ramp_t = match self.kind {
            DrainNodeKind::CurbInlet | DrainNodeKind::GrateInlet => (t / 0.84).min(1.0),
            _ => t,
        };
        let floor_z = outer_z + (inner_z - outer_z) * ramp_t;
        let ceil_z = match self.kind {
            DrainNodeKind::CurbInlet => {
                let throat = self.aperture_h_cm / 100.0;
                let lip_ceil = self.surface_z - THROAT_DROP_M + throat;
                if t <= 0.55 {
                    lip_ceil.max(floor_z + throat)
                } else {
                    (self.surface_z - 0.06).max(floor_z + throat)
                }
            }
            DrainNodeKind::GrateInlet => {
                if t < 0.25 {
                    floor_z + 0.55
                } else {
                    (self.surface_z - 0.06).max(floor_z + 0.35)
                }
            }
            DrainNodeKind::CulvertPortal | DrainNodeKind::Outfall => {
                if t < 0.70 {
                    floor_z + (2.0 * self.radius_m).max(0.8)
                } else {
                    floor_z + 2.0 * self.radius_m
                }
            }
            DrainNodeKind::Junction => floor_z,
        };
        Some((t, lat, floor_z, ceil_z))
    }

    pub fn chamber_contains(&self, p: Vec2) -> bool {
        p.dist(self.chamber_pos()) <= self.radius_m + EPS
    }

    pub fn contains_at(&self, map: &MapData, p: Vec2, z: f32) -> bool {
        (self.chamber_contains(p) && z >= self.invert_z - 0.45 && z <= self.chamber_top_z() + 0.25)
            || self.chute_local(map, p).is_some_and(|(_, _, f, c)| z >= f - 0.45 && z <= c + 0.25)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrainPipeKind {
    Lateral,
    Trunk,
    Culvert,
}

impl DrainPipeKind {
    pub fn code(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrainPipe {
    pub kind: DrainPipeKind,
    pub from: u32,
    pub to: u32,
    pub radius_m: f32,
    pub from_z: f32,
    pub to_z: f32,
}

impl DrainPipe {
    pub fn ends(&self, nodes: &[DrainNode]) -> (Vec2, Vec2) {
        (nodes[self.from as usize].chamber_pos(), nodes[self.to as usize].chamber_pos())
    }

    pub fn length(&self, nodes: &[DrainNode]) -> f32 {
        let (a, b) = self.ends(nodes);
        a.dist(b)
    }

    pub fn diameter_cm(&self) -> f32 {
        self.radius_m * 200.0
    }

    pub fn walk_half_width(&self) -> f32 {
        (self.radius_m * 0.74).max(0.18).min(self.radius_m * 0.92)
    }

    pub fn invert_rise(&self, lat: f32) -> f32 {
        let flat = self.radius_m * 0.42;
        let a = lat.abs();
        if a <= flat {
            return 0.0;
        }
        let r = self.radius_m;
        let y_flat = r - (r * r - flat * flat).max(0.0).sqrt();
        let y_lat = r - (r * r - a.min(r * 0.96).powi(2)).max(0.0).sqrt();
        (y_lat - y_flat).max(0.0)
    }

    pub fn local(&self, nodes: &[DrainNode], p: Vec2) -> Option<(f32, f32, f32, f32)> {
        let (a, b) = self.ends(nodes);
        let d = b - a;
        let len = d.len();
        if len < 1e-4 {
            return None;
        }
        let u = d / len;
        let rel = p - a;
        let (s, lat) = (rel.dot(u), u.cross(rel));
        let hw = self.walk_half_width();
        if s < -EPS || s > len + EPS || lat.abs() > hw + EPS {
            return None;
        }
        let t = (s / len).clamp(0.0, 1.0);
        let base_z = self.from_z + (self.to_z - self.from_z) * t;
        let floor_z = base_z + self.invert_rise(lat);
        let arch = (self.radius_m * self.radius_m - lat * lat).max(0.0).sqrt();
        let ceil_z = base_z + self.radius_m + arch;
        Some((t, lat, floor_z, ceil_z))
    }

    pub fn contains_at(&self, nodes: &[DrainNode], p: Vec2, z: f32) -> bool {
        self.local(nodes, p).is_some_and(|(_, _, f, c)| z >= f - 0.45 && z <= c + 0.25)
    }
}

impl MapData {
    pub fn in_drain_at(&self, p: Vec2, z: f32, surf_margin: f32) -> bool {
        if (self.drain_nodes.is_empty() && self.drain_pipes.is_empty()) || z >= self.ground_height(p) - surf_margin {
            return false;
        }
        self.drain_nodes.iter().any(|n| n.contains_at(self, p, z))
            || self.drain_pipes.iter().any(|dp| dp.contains_at(&self.drain_nodes, p, z))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Underpass {
    pub a: Vec2,
    pub b: Vec2,
    pub half_width_m: f32,
    pub floor_a_z: f32,
    pub floor_b_z: f32,
    pub clear_h_m: f32,
}

impl Underpass {
    pub fn frame(&self) -> (Vec2, f32) {
        let d = self.b - self.a;
        let len = d.len().max(1e-6);
        (d / len, len)
    }

    pub fn length(&self) -> f32 {
        self.frame().1
    }

    pub fn floor_at(&self, t: f32) -> f32 {
        self.floor_a_z + (self.floor_b_z - self.floor_a_z) * t
    }

    pub fn local(&self, p: Vec2) -> Option<(f32, f32, f32, f32)> {
        let (u, len) = self.frame();
        let rel = p - self.a;
        let (s, lat) = (rel.dot(u), u.cross(rel));
        if s < -EPS || s > len + EPS || lat.abs() > self.half_width_m + EPS {
            return None;
        }
        let t = (s / len).clamp(0.0, 1.0);
        let floor_z = self.floor_at(t);
        Some((t, lat, floor_z, floor_z + self.clear_h_m))
    }
}

impl MapData {
    pub fn in_underpass(&self, p: Vec2, z: f32) -> Option<(usize, f32, f32)> {
        self.underpasses.iter().enumerate().find_map(|(i, u)| {
            let (_, _, f, c) = u.local(p)?;
            (z >= f - 0.5 && z < c - 0.02).then_some((i, f, c))
        })
    }

    pub fn underpass_footprint(&self, p: Vec2) -> bool {
        self.underpasses.iter().any(|u| u.local(p).is_some())
    }
}
