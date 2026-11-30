use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use super::body::*;
use super::look::{Beard, Look, Style};
use super::shape::*;

pub const SKIN: f32 = 0.0;
pub const KNIT: f32 = 3.0;
pub const RUBBER: f32 = 6.0;
pub const HAIR: f32 = 7.0;
pub const EYE: f32 = 8.0;

pub struct Head<'a> {
    b: &'a Body,
    l: &'a Look,
    o: Vec3,
    u: f32,
    f: Field,
    eye: Vec3,
    eye_r: f32,
    mouth: f32,
    nose: f32,
    fine: f32,
}

fn v_of(j: usize, nv: usize) -> f32 {
    j.min(nv) as f32 / nv as f32
}

fn arc(points: &[(f32, f32)], x: f32) -> f32 {
    let i = points.iter().rposition(|p| p.0 <= x).unwrap_or(0).min(points.len() - 2);
    let (a, b) = (points[i], points[i + 1]);
    mix(a.1, b.1, ramp(a.0, b.0, x))
}

impl<'a> Head<'a> {
    pub fn new(b: &'a Body, l: &'a Look, fine: f32) -> Head<'a> {
        let u = b.hh;
        let o = Vec3::new(0.0, b.h - 0.5 * u, -0.006 * b.h);
        let (c, w, v) = (b.child, b.female, l.face);
        let man = 1.0 - w.max(c);
        let round = (b.fat.max(0.0) * 0.8 + c * 0.6).min(1.0);
        let eye = Vec3::new(0.134 + 0.006 * v[0], mix(0.0, -0.06, c), mix(0.3, 0.29, c));
        let eye_r = mix(0.055, 0.066, c) * (1.0 + 0.05 * w);
        let (mouth, nose) = (mix(-0.305, -0.33, c) + 0.008 * v[1], mix(-0.185, -0.205, c) - 0.012 * v[2]);
        let keys: Vec<(f32, [f32; 6])> = [
            (-0.475, 0.1, 0.13, 0.15, 0.2, 2.1),
            (-0.44, 0.145, 0.175, 0.19, 0.172, 2.2),
            (-0.38, 0.19, 0.245, 0.24, 0.118, 2.3),
            (-0.30, 0.224, 0.315, 0.28, 0.06, 2.3),
            (-0.20, 0.25, 0.352, 0.33, 0.03, 2.3),
            (-0.10, 0.275, 0.376, 0.385, 0.005, 2.3),
            (0.0, 0.295, 0.392, 0.43, 0.0, 2.3),
            (0.08, 0.308, 0.402, 0.455, 0.0, 2.3),
            (0.18, 0.32, 0.398, 0.47, -0.005, 2.2),
            (0.28, 0.316, 0.366, 0.465, -0.02, 2.2),
            (0.36, 0.286, 0.302, 0.425, -0.04, 2.1),
            (0.43, 0.232, 0.225, 0.345, -0.06, 2.0),
            (0.473, 0.168, 0.16, 0.25, -0.065, 2.0),
            (0.497, 0.09, 0.085, 0.13, -0.07, 2.0),
        ]
        .map(|(y, side, front, back, z, n): (f32, f32, f32, f32, f32, f32)| {
            let low = ramp(-0.12, -0.36, y);
            let jaw = 1.0 + low * (0.07 * man * (0.5 + v[3]) - 0.14 * w * (1.0 - round) - 0.1 * c + 0.14 * round);
            (y, [side * jaw * (1.0 + 0.04 * v[4] + 0.05 * c), front * (1.0 - 0.03 * c * low), back, 0.0, z - 0.02 * c * low, n])
        })
        .to_vec();
        let mut f = Field::default();
        f.tubes.push(Tube::new(o, o + Vec3::Y * u, FRONT, 0.06 * u, u, &keys));
        f.tubes.push(Tube { k: 0.07 * u, ..b.f.tubes[THROAT].clone() });
        let at = |x: f32, y: f32, z: f32| o + Vec3::new(x, y, -z) * u;
        let mut put = |x: f32, y: f32, z: f32, r: [f32; 3], k: f32, q: Quat, cut: bool| f.blobs.push(Blob { c: at(x, y, z), r: Vec3::from(r) * u, q, k: k * u, cut });
        let id = Quat::IDENTITY;
        for s in [-1.0f32, 1.0] {
            put(s * 0.12, eye.y + 0.082, 0.352, [0.115, 0.03, 0.045 + 0.014 * man * (0.6 + v[5])], 0.05, Quat::from_rotation_z(-0.12 * s), false);
            put(s * eye.x, eye.y + 0.004, 0.41, [0.092, 0.052, 0.075], 0.07, id, true);
            put(s * 0.2, eye.y - 0.11, 0.25, [0.075, 0.05, 0.08 + 0.02 * v[6].abs()], 0.08, Quat::from_rotation_y(0.5 * s), false);
            put(s * 0.145, -0.23, 0.25, [0.07, 0.08, 0.058 + 0.055 * round], 0.1, id, false);
            put(s * 0.185, -0.3, 0.05, [0.04, 0.06, 0.08], 0.08, id, false);
            put(s * (0.043 + 0.012 * l.nose), nose + 0.02, 0.395, [0.026 + 0.008 * l.nose, 0.032, 0.046], 0.025, id, false);
            put(s * 0.34, eye.y + 0.08, 0.2, [0.06, 0.12, 0.12], 0.1, id, true);
        }
        let worn = ramp(38.0, 78.0, l.age);
        if worn > 0.02 {
            for s in [-1.0f32, 1.0] {
                put(s * 0.108, (nose + mouth) * 0.5 + 0.01, 0.385, [0.012, 0.075, 0.02 * worn], 0.022, Quat::from_rotation_z(0.42 * s), true);
                put(s * (eye.x + 0.004), eye.y - 0.066, 0.325, [0.06, 0.018, 0.018 * worn], 0.03, Quat::from_rotation_z(0.12 * s), false);
                put(s * 0.15, -0.37, 0.24, [0.045, 0.05, 0.045 * worn], 0.06, id, false);
            }
        }
        let tip = 0.452 + 0.012 * v[2] - 0.048 * c - 0.012 * w - 0.008 * l.nose;
        put(0.0, nose + 0.035, tip, [0.039 + 0.009 * l.nose, 0.037, 0.05], 0.035, id, false);
        put(0.0, (nose + eye.y) * 0.5 + 0.02, (tip + 0.365) * 0.5 - 0.02, [0.034, 0.1, 0.05], 0.045, Quat::from_rotation_x((tip - 0.37) * 1.7), false);
        put(0.0, mouth + 0.01, 0.308, [0.135, 0.08, 0.06], 0.08, id, false);
        put(0.0, mouth + 0.02, 0.373 + 0.006 * l.lips, [0.085, 0.02, 0.024 + 0.006 * l.lips], 0.025, id, false);
        put(0.0, mouth - 0.024, 0.37 + 0.006 * l.lips, [0.075, 0.024, 0.026 + 0.006 * l.lips], 0.025, id, false);
        put(0.0, mouth - 0.075, 0.41, [0.09, 0.02, 0.028], 0.04, id, true);
        put(0.0, -0.435, 0.31 + 0.012 * man, [0.06 + 0.025 * man, 0.05, 0.045 + 0.02 * man * (0.5 + v[7]) - 0.012 * c], 0.07, id, false);
        Head { b, l, o, u, f, eye, eye_r, mouth, nose, fine }
    }

    fn at(&self, x: f32, y: f32, z: f32) -> Vec3 {
        self.o + Vec3::new(x, y, -z) * self.u
    }

    fn unit(&self, p: Vec3) -> Vec3 {
        let q = (p - self.o) / self.u;
        Vec3::new(q.x, q.y, -q.z)
    }

    fn face_z(&self, x: f32, y: f32) -> f32 {
        let mut z = 0.62;
        for _ in 0..16 {
            z -= self.f.at(self.at(x, y, z)) / self.u * 0.9;
        }
        z
    }

    fn n(&self, full: usize, least: usize) -> usize {
        ((full as f32 * self.fine) as usize).max(least)
    }

    fn ray(&self, a: f32, row: f32) -> (Vec3, Vec3) {
        let (y, tilt) = if row < 0.2 {
            (-0.30, mix(-1.25, 0.0, row / 0.2))
        } else if row < 0.74 {
            (mix(-0.30, 0.12, (row - 0.2) / 0.54), 0.0)
        } else {
            (0.12, mix(0.0, PI * 0.5, (row - 0.74) / 0.26))
        };
        let out = Vec3::new(a.sin(), 0.0, -a.cos());
        (self.at(0.0, y, mix(0.04, -0.03, ramp(-0.3, 0.1, y))), out * tilt.cos() + Vec3::Y * tilt.sin())
    }

    fn column(i: usize, nu: usize) -> f32 {
        let s = i as f32 / nu as f32 * 2.0 - 1.0;
        PI * (0.42 * s + 0.58 * s * s * s)
    }

    fn skin(&self, p: Vec3, n: Vec3, col: Vec3, shine: f32) -> Skin {
        let q = self.unit(p);
        Skin { col: col * mix(1.0, self.f.shade(p, n), 0.7), uv: [q.x.atan2(q.z) * 0.1, p.y], tag: [SKIN, shine.min(0.95) + (ramp(40.0, 74.0, self.l.age) * 3.4).floor()], bond: self.bond(p) }
    }

    fn bond(&self, p: Vec3) -> Bond {
        let k = ramp(-0.62, -0.42, (p.y - self.o.y) / self.u + 0.25 * ((p.z - self.o.z) / self.u).min(0.0));
        share(NECK, HEAD, k)
    }

    fn cover(&self, q: Vec3) -> f32 {
        let a = q.x.atan2(q.z).abs();
        let (front, temple) = match self.l.style {
            Style::Bald => (0.9, 0.9),
            Style::Receding => (0.43, 0.3),
            _ => (0.3 + 0.015 * self.l.face[5] + 0.03 * self.b.female, 0.2),
        };
        let side = if self.l.style == Style::Bald { [0.06, 0.12, 0.14, 0.17] } else { [-0.06, 0.1, -0.1, -0.2] };
        let line = arc(&[(0.0, front), (0.35, front), (0.72, mix(front, temple, 0.7)), (1.0, temple.min(0.2)), (1.22, mix(temple.min(0.2), side[0], 0.6)), (1.4, side[0] - 0.02), (1.6, mix(side[0], side[1], 0.7)), (1.8, side[1]), (2.1, side[2]), (2.6, side[3]), (PI, side[3] - 0.1)], a);
        let back = if self.l.style == Style::Bald { ramp(0.24, 0.16, q.y) * ramp(0.9, 1.25, a) } else { 1.0 };
        ramp(-0.03, 0.035, q.y - line + 0.016 * noise(q * 26.0)) * back
    }

    pub fn build(&self, s: &mut Sheet) {
        self.face(s);
        if self.fine > 0.4 {
            for side in [-1.0, 1.0] {
                self.eye(s, side);
                self.ear(s, side);
                self.brow(s, side);
            }
            self.lips(s);
            self.nostrils(s);
            if self.l.glasses {
                self.glasses(s);
            }
        }
        self.hair(s);
        self.beard(s);
        self.hat(s);
    }

    fn face(&self, s: &mut Sheet) {
        let (nu, nv) = (self.n(48, 16), self.n(38, 14));
        let at = |i: usize, j: usize| {
            let row = j as f32 / nv as f32;
            let (o, d) = self.ray(Self::column(i, nu), row);
            o + d * (self.f.march(o, d, 0.4 * self.u, 0.56 * self.u) - 0.07 * self.u * ramp(0.1, 0.0, row))
        };
        let l = self.l;
        s.grid(nu, nv, true, true, &at, &|p, n, _, _| {
            let q = self.unit(p);
            let lid = Vec2::new((q.x.abs() - self.eye.x) / 0.066, (q.y - self.eye.y) / 0.034).length();
            if self.fine > 0.4 && q.z > 0.1 && lid < 0.8 {
                return None;
            }
            if l.style.covers() && q.y > 0.16 && self.cover(q - Vec3::Y * 0.1) > 0.98 {
                return None;
            }
            let c = self.complexion(p, n);
            Some(self.skin(p, n, c, ramp(0.1, 0.0, q.x.abs()) * 0.6))
        });
    }

    fn complexion(&self, p: Vec3, n: Vec3) -> Vec3 {
        let (l, q) = (self.l, self.unit(p));
        let lid = Vec2::new((q.x.abs() - self.eye.x) / 0.066, (q.y - self.eye.y) / 0.034).length();
        let mut c = l.skin * (1.0 - 0.1 * ramp(45.0, 80.0, l.age) * noise(q * 14.0).max(0.0));
        let warm = bump(0.0, 0.1, (q.x.abs() - 0.18).hypot(q.y - self.eye.y + 0.15)) * (1.0 + 0.4 * l.made_up * self.b.female + 0.1 * self.b.child) + 0.9 * bump(0.0, 0.06, q.x.hypot(q.y - self.nose - 0.02)) * ramp(0.3, 0.4, q.z);
        c *= Vec3::new(1.0, 1.0 - 0.14 * warm, 1.0 - 0.13 * warm);
        c *= 1.0 - 0.16 * bump(0.9, 0.5, lid) * ramp(0.2, 0.3, q.z);
        let jaw = ramp(-0.15, -0.27, q.y) * ramp(-0.05, 0.12, q.z) * ramp(-0.62, -0.45, q.y);
        let shadow = match l.beard {
            Beard::None => 0.12 * (1.0 - self.b.female.max(self.b.child)),
            Beard::Stubble => 0.45,
            _ => 0.6,
        };
        c = c.lerp(l.hair * 0.9 + c * 0.1, shadow * jaw * (1.0 - bump(self.mouth, 0.04, q.y) * ramp(0.14, 0.08, q.x.abs())));
        let wing = (q.x.abs() - 0.05).hypot(q.y - self.nose - 0.012);
        c *= 1.0 - 0.3 * bump(0.0, 0.016, wing) * ramp(0.3, 0.36, q.z) - 0.25 * ramp(-0.4, -0.9, n.y) * bump(self.nose, 0.05, q.y);
        c.lerp(l.hair * 0.5, self.cover(q) * if l.style == Style::Bald { 0.4 } else { 0.85 })
    }

    fn lid_z(&self, x: f32, y: f32) -> f32 {
        let r = self.eye_r * 1.5;
        self.eye.z + self.eye_r - r + 0.006 + (r * r - x * x - y * y).max(1e-5).sqrt()
    }

    fn eye(&self, s: &mut Sheet, side: f32) {
        let nu = 18;
        let open = 1.0 - 0.22 * ramp(45.0, 85.0, self.l.age) + 0.16 * self.b.child + 0.1 * self.b.female;
        let rim = |a: f32, k: f32| {
            let (c, v) = (a.cos(), a.sin());
            let lift = if v > 0.0 { 0.024 * open } else { 0.016 };
            Vec2::new(c * 0.058 * k.powf(0.5), v.signum() * v.abs().powf(0.8) * lift * k + 0.004 * c)
        };
        let rings: [(f32, f32); 6] = [(0.97, -0.012), (1.0, 0.0), (1.12, 0.004), (1.6, 0.0), (2.2, -1.0), (3.4, -2.0)];
        let at = |i: usize, j: usize| {
            let a = i as f32 / nu as f32 * TAU;
            let (k, dz) = rings[j];
            let w = rim(a, k);
            let (x, y) = (side * (self.eye.x + w.x), self.eye.y + w.y);
            let z = match dz {
                -2.0 => self.face_z(x, y) - 0.004,
                -1.0 => self.face_z(x, y).max(self.lid_z(w.x, w.y) - 0.004),
                _ => self.lid_z(w.x, w.y) + dz,
            };
            self.at(x, y, z)
        };
        s.grid(nu, 5, true, side < 0.0, &at, &|p, n, i, j| {
            let upper = (i as f32 / nu as f32 * TAU).sin();
            let lash = if j <= 1 { if upper > 0.1 { 0.82 } else { 0.3 } } else if j == 2 && upper > 0.1 { 0.3 } else { 0.0 };
            let c = self.complexion(p, n).lerp(Vec3::splat(0.008), lash) * if j == 3 && upper > 0.0 { 0.8 } else { 1.0 };
            Some(self.skin(p, n, c, 0.2))
        });
        let at = |i: usize, j: usize| {
            let w = rim(mix(2.95, 0.12, i as f32 / 10.0), 1.0 + 0.06 * j as f32);
            let (x, y) = (side * (self.eye.x + w.x * (1.0 + 0.16 * j as f32)), self.eye.y + w.y + 0.009 * j as f32);
            self.at(x, y, self.lid_z(w.x, w.y) + 0.004 + 0.016 * j as f32)
        };
        s.grid(10, 1, false, side < 0.0, &at, &|p, _, i, j| Some(Skin { col: Vec3::splat(0.01), uv: [i as f32 * 0.004, 0.0], tag: [HAIR, (0.6 - 0.5 * j as f32) * (0.35 + 0.65 * self.b.female)], bond: self.bond(p) }));
        let e = self.at(side * self.eye.x, self.eye.y, self.eye.z);
        let r = self.eye_r * self.u;
        let gaze = Quat::from_rotation_y(side * 0.03);
        let at = |i: usize, j: usize| {
            let (a, b) = (i as f32 / 14.0 * TAU, j as f32 / 8.0 * 1.35);
            e + gaze * Vec3::new(b.sin() * a.cos(), b.sin() * a.sin(), -b.cos()) * r
        };
        let white = Vec3::new(0.5, 0.46, 0.44);
        s.grid(14, 8, true, false, &at, &|p, _, i, j| {
            let a = i as f32 / 14.0 * TAU;
            Some(Skin { col: white * mix(1.0, 0.55, ramp(0.35, 1.0, j as f32 / 8.0)) * ramp(-1.2, 0.0, -a.sin()).max(0.55), uv: [j as f32 / 8.0 * 1.35 * a.cos(), j as f32 / 8.0 * 1.35 * a.sin()], tag: [EYE, self.l.eyes], bond: self.bond(p) })
        });
    }

    fn brow(&self, s: &mut Sheet, side: f32) {
        let thick = mix(0.026, 0.014, self.b.female.max(self.b.child));
        let lift = 0.012 * self.l.face[7] + 0.008 * self.b.female;
        let at = |i: usize, j: usize| {
            let t = i as f32 / 10.0;
            let x = mix(0.045, 0.235, t);
            let y = self.eye.y + arc(&[(0.0, 0.083), (0.55, 0.1 + lift), (1.0, 0.07)], t);
            let v = j as f32 / 2.0 - 0.5;
            let w = thick * ramp(1.15, 0.3, t) * ramp(-0.25, 0.15, t);
            let (px, py) = (side * x, y + v * 2.0 * w);
            self.at(px, py, self.face_z(px, py) + if j == 1 { 0.008 } else { 0.004 })
        };
        s.grid(10, 2, false, side > 0.0, &at, &|p, _, i, j| Some(Skin { col: self.l.hair * 0.7, uv: [i as f32 * 0.006 + j as f32 * 0.004, j as f32 * 0.01], tag: [HAIR, if j == 1 { 0.85 } else { 0.25 } * ramp(11.0, 7.0, i as f32).max(0.3)], bond: self.bond(p) }));
    }

    fn lips(&self, s: &mut Sheet) {
        let half = mix(0.106, 0.09, self.b.child) * (1.0 + 0.06 * self.l.face[4]);
        let full = 0.95 + 0.35 * self.l.lips + 0.15 * self.b.female;
        let rows = [(0.034f32, -0.004f32), (0.02, 0.008), (0.006, 0.006), (0.0, -0.002), (-0.008, 0.008), (-0.024, 0.012), (-0.042, -0.005)];
        let at = |i: usize, j: usize| {
            let x = i as f32 / 8.0 - 1.0;
            let (y, dz) = rows[j];
            let shape = (1.0 - x * x).max(0.0).powf(0.55);
            let bow = if y > 0.0 { 1.0 - 0.22 * bump(0.0, 0.2, x) } else { 1.0 };
            let (px, py) = (x * half, self.mouth + y * shape * bow * full + 0.024 * x * x * (0.35 + self.l.face[1]));
            self.at(px, py, self.face_z(px, py) + dz * shape + 0.001 - 0.006 * x.abs().powi(6))
        };
        let tint = self.l.skin.lerp(Vec3::new(0.42, 0.1, 0.1), 0.3 + 0.12 * self.b.female + 0.2 * self.b.female * self.l.made_up) * 0.84;
        s.grid(16, 6, false, false, &at, &|p, n, _, j| {
            let edge = matches!(j, 0 | 6);
            let c = if j == 3 { tint * 0.22 } else if edge { self.l.skin.lerp(tint, 0.45) } else { tint };
            Some(self.skin(p, n, c, 0.55))
        });
    }

    fn nostrils(&self, s: &mut Sheet) {
        for side in [-1.0f32, 1.0] {
            let c = self.at(side * 0.031, self.nose + 0.002, 0.412);
            let r = Vec3::new(0.014, 0.012, 0.02) * self.u;
            let at = |i: usize, j: usize| {
                let (a, v) = (i as f32 / 8.0 * TAU, (j as f32 / 4.0 - 0.5) * PI);
                c + Vec3::new(a.cos() * v.cos(), v.sin(), a.sin() * v.cos()) * r
            };
            s.grid(8, 4, true, true, &at, &|p, n, _, _| Some(self.skin(p, n, self.l.skin * Vec3::new(0.16, 0.1, 0.09), 0.0)));
        }
    }

    fn ear(&self, s: &mut Sheet, side: f32) {
        let size = mix(0.118, 0.125, self.b.child);
        let centre = Vec3::new(0.284, self.eye.y - 0.06, -0.035);
        let rings: [(f32, f32); 6] = [(0.86, -0.02), (1.0, 0.032), (0.93, 0.05), (0.76, 0.038), (0.42, 0.018), (0.0, 0.004)];
        let nu = 16;
        let at = |i: usize, j: usize| {
            let a = i as f32 / nu as f32 * TAU;
            let (k, out) = rings[j];
            let (c, v) = (a.cos(), a.sin());
            let wide = mix(0.36, 0.6, ramp(-1.0, 0.3, v));
            let back = 0.5 - 0.5 * c;
            let (z, y) = (c * wide * size * k - v * 0.02, v * size * k);
            let lift = if j == 0 { out } else { out * (0.25 + 0.75 * back) };
            self.at(side * (centre.x + lift - 0.012 * (1.0 - back)), centre.y + y, centre.z + z)
        };
        s.grid(nu, 5, true, side < 0.0, &at, &|p, n, _, j| {
            let c = self.l.skin * Vec3::new(1.0, 0.86, 0.84) * [0.8, 1.0, 1.0, 0.72, 0.55, 0.3][j];
            Some(self.skin(p, n, c, 0.2))
        });
    }

    fn glasses(&self, s: &mut Sheet) {
        let dark = Vec3::splat(0.012);
        let skin = |p: Vec3| Skin { col: dark, uv: [0.0; 2], tag: [RUBBER, 0.25], bond: self.bond(p) };
        let z = self.face_z(0.0, self.eye.y + 0.03) + 0.02;
        let r = 0.009 * self.u;
        for side in [-1.0f32, 1.0] {
            let ring: Vec<(Vec3, f32, f32)> = (0..=14)
                .map(|i| {
                    let a = i as f32 / 14.0 * TAU;
                    let (c, v) = (a.cos(), a.sin());
                    (self.at(side * (0.14 + 0.098 * c.signum() * c.abs().powf(0.75)), self.eye.y - 0.005 + 0.072 * v.signum() * v.abs().powf(0.8), z - 0.03 * (c * 0.5 + 0.5)), r, r)
                })
                .collect();
            s.loft(&ring, 4, Vec3::Z, &|_, _, p| skin(p));
            s.loft(&[(0.238, z - 0.03), (0.3, z - 0.1), (0.315, 0.1), (0.31, -0.06)].map(|(x, zz)| (self.at(side * x, self.eye.y + 0.02, zz), r, r)), 4, Vec3::Y, &|_, _, p| skin(p));
        }
        s.loft(&[-0.045, 0.0, 0.045].map(|x: f32| (self.at(x, self.eye.y + 0.018 - x.abs() * 0.1, z), r, r)), 4, Vec3::Y, &|_, _, p| skin(p));
    }

    fn strand(&self, p: Vec3, k: f32, uv: [f32; 2], full: f32) -> Skin {
        let y = (p.y - self.o.y) / self.u;
        let root = ramp(-0.01, 0.03, self.f.at(p) / self.u);
        Skin { col: self.l.hair * k * mix(0.6, 1.0, root), uv, tag: [HAIR, full.min(0.99)], bond: share(HEAD, CHEST, ramp(-0.5, -0.85, y)) }
    }

    fn bulk(&self, q: Vec3) -> f32 {
        let a = q.x.atan2(q.z).abs() / PI;
        let top = ramp(0.1, 0.42, q.y);
        let front = ramp(0.45, 0.15, a) * top;
        let back = ramp(0.55, 0.9, a);
        let nape = ramp(0.05, -0.25, q.y);
        let [t, sd, f, b] = match self.l.style {
            Style::Buzz | Style::Bald => [0.014, 0.01, 0.0, 0.0],
            Style::Receding => [0.03, 0.03, 0.0, 0.01],
            Style::Short => [0.062, 0.026, 0.03, 0.02],
            Style::Quiff => [0.085, 0.022, 0.07, 0.015],
            Style::Tousled => [0.1, 0.05, 0.03, 0.04],
            Style::Bob => [0.075, 0.085, 0.01, 0.08],
            Style::Long | Style::Ponytail | Style::Bun => [0.055, 0.04, 0.01, 0.05],
            Style::Curly => [0.14, 0.12, 0.04, 0.1],
            Style::Afro => [0.22, 0.19, 0.04, 0.2],
        };
        let base = mix(sd, t, top) + f * front + b * back * ramp(-0.15, 0.1, q.y);
        base * if matches!(self.l.style, Style::Bob | Style::Curly | Style::Afro | Style::Long) { 1.0 } else { 1.0 - 0.75 * nape }
    }

    fn lumps(&self, q: Vec3) -> f32 {
        let a = q.x.atan2(q.z);
        match self.l.style {
            Style::Curly | Style::Afro => 0.2 * noise(q * 13.0) + 0.14 * noise(q * 29.0),
            Style::Buzz | Style::Bald => 0.0,
            _ => 0.3 * noise(Vec3::new(a * 7.0, q.y * 3.0, self.l.face[0] * 9.0)) + 0.18 * noise(Vec3::new(a * 19.0, q.y * 5.0, 3.0)),
        }
    }

    fn hair(&self, s: &mut Sheet) {
        let l = self.l;
        let (nu, nv) = (self.n(50, 14), self.n(22, 9));
        let shell = |q: Vec3| if l.hat.is_some() { (self.bulk(q) * 0.35).min(0.022) } else { self.bulk(q) * (1.0 + self.lumps(q) * ramp(0.0, 0.2, q.x.hypot(q.z + 0.07))) };
        let at = |i: usize, j: usize| {
            let v = j as f32 / nv as f32;
            let (o, d) = self.ray(Self::column(i, nu), if v < 0.45 { mix(0.22, 0.72, v / 0.45) } else { mix(0.72, 1.0, (v - 0.45) / 0.55) });
            let p = o + d * self.f.march(o, d, 0.42 * self.u, 0.56 * self.u);
            let q = self.unit(p);
            p + d * self.u * mix(0.003, shell(q), self.cover(q))
        };
        s.grid(nu, nv, true, true, &at, &|p, _, i, j| {
            let a = Self::column(i, nu);
            let q = self.unit(p);
            if self.cover(q + Vec3::Y * 0.12) <= 0.0 && self.cover(q) <= 0.0 {
                return None;
            }
            let full = self.cover(q - Vec3::Y * 0.02 * ramp(0.1, 0.3, q.z));
            let grain = 0.9 + 0.16 * noise(Vec3::new(a * 14.0, q.y * 2.0, 1.0)) + 0.08 * noise(Vec3::new(a * 40.0, q.y * 4.0, 7.0));
            Some(self.strand(p, grain, [a * 0.09, (1.0 - j as f32 / nv as f32) * 0.25], if l.style == Style::Buzz || l.style == Style::Bald { full * 0.85 } else { full }))
        });
        let long = matches!(l.style, Style::Long | Style::Bob);
        if long {
            self.curtain(s);
        }
        if self.fine > 0.7 {
            self.locks(s);
        }
        let tail = |pts: &[(f32, f32, f32, f32)], s: &mut Sheet| {
            let rings: Vec<(Vec3, f32, f32)> = pts.iter().map(|(y, z, r, w)| (self.at(0.0, *y, -*z), r * self.u * w, r * self.u)).collect();
            s.loft(&rings, self.n(14, 6), Vec3::Z, &|a, t, p| self.strand(p, 0.85 + 0.25 * noise(Vec3::new(a * 12.0, t * 2.0, 5.0)), [a * 0.12, t * 0.3], if l.style == Style::Bun { 1.0 } else { ramp(1.05, 0.5, t) }));
        };
        match l.style {
            Style::Ponytail => tail(&[(0.2, 0.42, 0.02, 1.0), (0.21, 0.5, 0.06, 1.0), (0.17, 0.56, 0.085, 1.1), (0.0, 0.62, 0.095, 1.15), (-0.25, 0.6, 0.09, 1.1), (-0.5, 0.55, 0.07, 1.0), (-0.72, 0.53, 0.035, 1.0), (-0.8, 0.52, 0.0, 1.0)], s),
            Style::Bun => tail(&[(0.4, 0.3, 0.0, 1.0), (0.43, 0.36, 0.09, 1.1), (0.4, 0.45, 0.125, 1.15), (0.33, 0.52, 0.11, 1.1), (0.28, 0.55, 0.0, 1.0)], s),
            _ => {}
        }
    }

    fn around(&self) -> Field {
        let mut f = self.f.clone();
        f.tubes[1].k = 0.05 * self.u;
        f.tubes.push(self.b.f.tubes[TORSO].eased(|_, c| c.grown(0.012)));
        f.blobs.extend(self.b.f.blobs.iter().filter(|b| b.c.y > 0.6 * self.b.h).map(|b| Blob { r: b.r + 0.012, ..*b }));
        for side in 0..2 {
            f.tubes.push(Tube { apart: true, ..self.b.f.tubes[ARMS + side].eased(|_, c| c.grown(0.012)) });
        }
        f
    }

    fn curtain(&self, s: &mut Sheet) {
        let f = self.around();
        let long = self.l.style == Style::Long;
        let (edge, end, nu, nv) = if long { (1.36, -0.95, self.n(46, 14), self.n(15, 6)) } else { (1.05, -0.44, self.n(46, 14), self.n(10, 5)) };
        let (top, under) = if self.l.hat.is_some() { (0.1, 0.15) } else { (0.2, 1.0) };
        let skull = &self.f.tubes[0];
        let at = |i: usize, j: usize| {
            let edge = edge - 0.16 * (v_of(j, nv) * PI).sin();
            let a = mix(edge, TAU - edge, (i.clamp(1, nu - 1) - 1) as f32 / (nu - 2) as f32);
            let v = v_of(j, nv);
            let tip = end + 0.07 * noise(Vec3::new(a * 5.0, 1.0, 2.0)) + if long { -0.12 * ramp(1.6, 3.1, a.min(TAU - a)) } else { 0.1 * ramp(1.8, 3.1, a.min(TAU - a)) };
            let y = mix(top, tip, v) + 0.05 * v * noise(Vec3::new(a * 21.0, 4.0, 1.0));
            let swell = (0.055 + 0.03 * ramp(0.0, 0.3, v)) * mix(under, 1.0, ramp(0.1, 0.6, v)) + if long { -0.05 * v } else { 0.03 * (v * PI).sin() - 0.05 * v * v };
            let wave = 0.022 * noise(Vec3::new(a * 4.0, v * 2.0, 3.0)) + 0.02 * noise(Vec3::new(a * 10.0, v * 1.2, 8.0)) + 0.013 * noise(Vec3::new(a * 25.0, v * 1.5, 5.0));
            let mut r = (skull.reach(y.max(0.02), a) / self.u * mix(1.0, if long { 0.93 } else { 1.0 }, v) + swell + wave) * self.u;
            if i == 0 || i == nu {
                r -= 0.03 * self.u;
            }
            let c = self.at(0.0, y, skull.cut(y.max(0.02)).z / self.u);
            f.push(c + skull.out(a) * r, 0.014 * self.b.h / 1.7)
        };
        s.grid(nu, nv, false, false, &at, &|p, _, i, j| {
            let grain = 0.86 + 0.2 * noise(Vec3::new(i as f32 * 0.45, j as f32 * 0.12, 1.0)) + 0.08 * noise(Vec3::new(i as f32 * 1.3, j as f32 * 0.2, 7.0));
            let side = (i.min(nu - i) as f32 / 4.0).min(1.0);
            Some(self.strand(p, grain, [i as f32 * 0.016, j as f32 * 0.025], ramp(1.12, 0.72, j as f32 / nv as f32) * mix(0.35, 1.0, side)))
        });
    }

    fn locks(&self, s: &mut Sheet) {
        let l = self.l;
        let (count, long, wide, lift, steps, low) = match l.style {
            Style::Short => (64, 0.22, 0.12, 0.02, 3, 0.16),
            Style::Quiff => (64, 0.26, 0.12, 0.2, 4, 0.2),
            Style::Tousled => (84, 0.24, 0.12, 0.14, 4, 0.05),
            Style::Curly => (110, 0.15, 0.12, 0.8, 4, 0.0),
            Style::Receding => (50, 0.18, 0.12, 0.05, 3, 0.2),
            Style::Bob => (64, 0.5, 0.16, 0.0, 5, 0.1),
            Style::Long => (60, 0.95, 0.17, 0.0, 7, 0.1),
            Style::Ponytail | Style::Bun => (60, 0.34, 0.14, 0.0, 4, 0.1),
            _ => return,
        };
        if l.hat.is_some() {
            return;
        }
        let f = self.around();
        let part = if l.face[2] > 0.0 { 0.1f32 } else { -0.1 };
        for i in 0..count {
            let rnd = |k: u32| ((i as u32 * 7 + k).wrapping_mul(0x9E37_79B1).wrapping_add(l.seed) >> 12 & 0xFFF) as f32 / 4095.0;
            let h = (i as f32 + 0.5) / count as f32;
            let (a, row) = (i as f32 * 2.399_963 % TAU - PI, mix(0.99, 0.42, h.powf(0.85)));
            let (o, d) = self.ray(a, row);
            let p = o + d * f.march(o, d, 0.42 * self.u, 0.56 * self.u);
            let q = self.unit(p);
            let drape = matches!(l.style, Style::Long | Style::Bob);
            if self.cover(q) < 0.6 || q.y < low || drape && q.z > 0.12 {
                continue;
            }
            let n = f.gradient(p);
            let mut dir = match l.style {
                Style::Quiff if q.z > 0.0 && q.y > 0.25 => Vec3::new(0.25 * part.signum(), 0.5, -0.3),
                Style::Quiff | Style::Short if q.y > 0.2 => Vec3::new((q.x - part).signum() * 0.8, -0.3, -0.5 + 0.7 * ramp(0.1, -0.3, q.z)),
                Style::Tousled => Vec3::new(rnd(1) - 0.5 + q.x, 0.1 - rnd(2) * 0.6, -q.z - 0.2 + rnd(3) * 0.6),
                Style::Curly => Vec3::new(rnd(1) - 0.5, rnd(2) - 0.5, rnd(3) - 0.5) * 2.0,
                Style::Ponytail | Style::Bun => self.at(0.0, 0.25, -0.5) - p,
                _ => Vec3::new((q.x - part) * 2.2, -0.35, 0.12 + 0.3 * (q.x - part).abs()),
            };
            dir = (dir - n * dir.dot(n)).normalize_or(Vec3::NEG_Y);
            dir = (dir + n * lift * (0.5 + rnd(4))).normalize();
            let len = long * self.u * (0.7 + 0.5 * rnd(5));
            let step = len / steps as f32;
            let clear = self.bulk(q) * mix(0.95, 1.2, rnd(6)) * self.u + 0.004 * self.u;
            let curl = l.style == Style::Curly;
            let mut at = f.push(p, clear * if drape { 0.95 } else { 0.7 });
            let mut spine = vec![(at, n)];
            for k in 1..=steps {
                if curl {
                    dir = (dir + n.cross(dir) * 1.3 - n * 0.2).normalize();
                } else {
                    dir = (dir + Vec3::NEG_Y * if drape { 0.9 } else { 0.18 } + Vec3::new(rnd(7) - 0.5, 0.0, rnd(8) - 0.5) * 0.2).normalize();
                }
                let held = if drape && self.unit(at).y < 0.1 { 0.02 * self.b.h / 1.7 } else { clear };
                at = f.push(at + dir * step, held);
                spine.push((at, if curl { n } else { f.gradient(at) }));
                dir = (at - spine[k - 1].0).normalize_or(dir);
            }
            let broad = wide * self.u * (0.35 + 0.3 * rnd(9));
            let shade = 0.82 + 0.32 * rnd(10);
            let across = |j: usize| {
                let along = (spine[(j + 1).min(steps)].0 - spine[j.saturating_sub(1)].0).normalize_or(Vec3::NEG_Y);
                along.cross(spine[j].1).normalize_or(Vec3::X)
            };
            let place = |i: usize, j: usize| {
                let t = j as f32 / steps as f32;
                let x = i as f32 - 1.0;
                spine[j].0 + across(j) * (x * broad * (1.0 - 0.55 * t)) - spine[j].1 * (x * x * broad * 0.25)
            };
            let tuck = rnd(11) * 0.4;
            s.grid(2, steps, false, true, &place, &|p, _, i, j| {
                let t = j as f32 / steps as f32;
                let edge = if i == 1 { 1.0 } else { 0.3 };
                Some(self.strand(p, shade * mix(0.9, 1.08, t), [i as f32 * broad * 0.5 + rnd(12), t * len], edge * ramp(1.15, 0.35, t) * ramp(-0.3, 0.12, t) * if j == 0 { 0.4 + tuck } else { 1.0 }))
            });
        }
    }

    fn beard(&self, s: &mut Sheet) {
        let (thick, low) = match self.l.beard {
            Beard::Short => (0.022, -0.52),
            Beard::Full => (0.06, -0.6),
            Beard::Moustache => (0.03, -0.2),
            _ => return,
        };
        let (nu, nv) = (self.n(34, 14), self.n(15, 7));
        let mask = |q: Vec3| {
            let a = q.x.atan2(q.z + 0.02).abs();
            let lip = Vec2::new(q.x / 0.12, (q.y - self.mouth + 0.004) / 0.04).length();
            let tash = bump(self.mouth + 0.055, 0.03, q.y) * ramp(0.15, 0.1, q.x.abs());
            if self.l.beard == Beard::Moustache {
                return tash * ramp(0.25, 0.3, q.z);
            }
            let top = arc(&[(0.0, self.nose - 0.03), (0.32, self.nose - 0.035), (0.6, self.mouth + 0.02), (0.95, self.mouth + 0.06), (1.35, -0.05), (1.6, 0.0)], a);
            ramp(top + 0.03, top - 0.04, q.y) * ramp(low, low + 0.08, q.y) * ramp(1.62, 1.4, a) * ramp(0.75, 1.15, lip)
        };
        let at = |i: usize, j: usize| {
            let a = (i as f32 / nu as f32 * 2.0 - 1.0) * 1.75;
            let (o, d) = self.ray(a, mix(0.02, 0.56, j as f32 / nv as f32));
            let p = o + d * self.f.march(o, d, 0.36 * self.u, 0.56 * self.u);
            let q = self.unit(p);
            let m = mask(q);
            p + d * self.u * mix(0.003, thick * (0.6 + 0.6 * ramp(-0.2, -0.45, q.y) + 0.3 * noise(q * 22.0)), m)
        };
        s.grid(nu, nv, false, true, &at, &|p, _, i, j| {
            let q = self.unit(p);
            (mask(q) > 0.002).then(|| self.strand(p, 0.85 + 0.2 * noise(q * 30.0), [i as f32 * 0.006, j as f32 * 0.012], mask(q) * if self.l.beard == Beard::Short { 0.85 } else { 1.0 }))
        });
    }

    fn hat(&self, s: &mut Sheet) {
        let Some((hat, colour)) = self.l.hat else { return };
        use super::look::Hat;
        let kind = if hat == Hat::Beanie { KNIT } else { 10.0 };
        let (nu, nv) = (self.n(if hat == Hat::Beanie { 56 } else { 36 }, 14), self.n(14, 6));
        let (from, roll) = match hat {
            Hat::Beanie => (0.1, 0.03),
            _ => (0.17, 0.0),
        };
        let puff = |y: f32| match hat {
            Hat::Beanie => 0.035 + 0.05 * ramp(0.2, 0.5, y),
            Hat::Cap | Hat::Sun | Hat::Hard => 0.035 + 0.03 * ramp(0.2, 0.4, y),
        };
        let put = |uv: [f32; 2], k: f32| Skin { col: colour * k, uv, tag: [if hat == Hat::Hard { RUBBER } else { kind }, 0.3], bond: only(HEAD) };
        let at = |i: usize, j: usize| {
            let a = i as f32 / nu as f32 * TAU - PI;
            let t = j.saturating_sub(2) as f32 / (nv - 2) as f32;
            let tilt = mix(0.0, PI * 0.5, t);
            let base = self.at(0.0, from + 0.03 * a.cos(), -0.03);
            let d = Vec3::new(a.sin(), 0.0, -a.cos()) * tilt.cos() + Vec3::Y * tilt.sin();
            let r = self.f.march(base, d, 0.42 * self.u, 0.56 * self.u) + self.u * (puff(from + t * 0.3) + if j < 2 { [-0.03, roll][j] } else if t < 0.2 { roll } else { 0.0 });
            base + d * r * (1.0 + 0.012 * noise(d * 5.0)) - Vec3::Y * if j == 0 { -0.012 } else { 0.0 } * self.u
        };
        s.grid(nu, nv, true, true, &at, &|_, _, i, j| {
            let seam = if hat == Hat::Cap && (i % (nu / 6).max(1)) == 0 || hat == Hat::Beanie && i % 2 == 0 && i < nu { 0.8 } else { 1.0 };
            Some(put([i as f32 / nu as f32 * 0.6, j as f32 / nv as f32 * 0.2], if j == 0 { 0.4 } else { seam }))
        });
        let (reach, span) = match hat {
            Hat::Cap => (0.34, 1.1),
            Hat::Sun => (0.36, PI),
            Hat::Hard => (0.1, PI),
            Hat::Beanie => return,
        };
        let n = self.n(26, 10);
        let rows = [(0.0f32, 0.0f32), (0.5, 0.0), (1.0, 0.0), (1.0, -0.014), (0.5, -0.014), (0.0, -0.014)];
        let at = |i: usize, j: usize| {
            let s = i as f32 / n as f32 * 2.0 - 1.0;
            let a = s * span;
            let (k, dy) = rows[j];
            let d = Vec3::new(a.sin(), 0.0, -a.cos());
            let base = self.at(0.0, from + 0.03 * a.cos(), -0.03);
            let r = self.f.march(base, d, 0.42 * self.u, 0.56 * self.u) + self.u * 0.03;
            let out = reach * if hat == Hat::Cap { (1.0 - s * s).max(0.0).sqrt() + 0.02 } else { 1.0 };
            base + d * (r + self.u * out * k) + Vec3::Y * self.u * (dy - 0.12 * k * k * if hat == Hat::Cap { 0.5 + a * a * 0.6 } else { 0.7 + 0.15 * (a * 2.0 + 1.0).sin() } + 0.015)
        };
        s.grid(n, 5, hat != Hat::Cap, false, &at, &|_, _, i, j| Some(put([i as f32 * 0.02, j as f32 * 0.05], if j > 2 { 0.5 } else { 1.0 })));
    }
}
