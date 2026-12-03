use std::f32::consts::{FRAC_PI_2, PI};

use bevy::prelude::*;
use serde::Deserialize;

use super::eye::Sockets;
use super::fur::{fleece, Fleece};
use super::limb::{leg_bone, Limb, FOOT, HIP, HOCK, KNEE, LEG, LOWER, TOES, UPPER};
use super::orb::Orb;
use super::pelt::*;
use super::sdf::*;
use super::{Joint, Model};
use crate::engine::gait::Skeleton;
use crate::models::Build;

pub const PELVIS: u16 = 0;
pub const SPINE: u16 = 1;
pub const CHEST: u16 = 2;
pub const NECK: u16 = 3;
pub const HEAD: u16 = 4;
pub const JAW: u16 = 5;
pub const EAR: u16 = 6;
pub const TAIL: u16 = 8;
pub const TAILS: u16 = 6;

fn one() -> f32 {
    1.0
}

fn default_lift() -> f32 {
    0.2
}

fn default_wag() -> f32 {
    0.6
}

fn default_quad_coat() -> fn(&Look) -> Pelt {
    |_| Pelt::plain(Vec3::ZERO)
}

#[derive(Clone, Deserialize)]
pub struct Blob {
    pub p: [f32; 3],
    pub r: [f32; 3],
    pub k: f32,
    pub part: Part,
    pub bone: u16,
    #[serde(default)]
    pub fur: f32,
    #[serde(default = "default_lift")]
    pub lift: f32,
}

#[derive(Clone, Deserialize)]
pub struct Ear {
    pub base: [f32; 3],
    pub path: Vec<[f32; 3]>,
    pub wide: Vec<f32>,
    pub thick: f32,
    pub face: [f32; 3],
    #[serde(default)]
    pub hollow: f32,
    pub outer: [u32; 2],
    #[serde(default)]
    pub inner: u32,
    #[serde(default)]
    pub rim: u32,
    #[serde(default)]
    pub hair: Option<u32>,
    #[serde(default)]
    pub fur: [f32; 2],
    pub k: f32,
}

#[derive(Clone, Deserialize)]
pub struct Nose {
    pub at: [f32; 2],
    pub r: [f32; 3],
    pub col: u32,
    pub nostril: f32,
}

#[derive(Clone, Deserialize)]
pub struct Mouth {
    pub front: [f32; 2],
    pub corner: [f32; 3],
    #[serde(default)]
    pub dip: f32,
    pub w: f32,
    pub col: u32,
}

#[derive(Clone, Deserialize)]
pub struct Whiskers {
    pub at: [f32; 3],
    pub span: [f32; 2],
    pub len: f32,
    pub col: u32,
}

#[derive(Clone, Copy, Deserialize)]
pub struct FurMap {
    pub nose: f32,
    pub head: f32,
    pub neck: f32,
    pub body: f32,
    pub thigh: f32,
    pub foot: f32,
    pub tail: [f32; 2],
    pub lift: f32,
    pub tail_lift: f32,
}

#[derive(Clone, Deserialize)]
pub struct Quad {
    pub head: [f32; 2],
    #[serde(default)]
    pub tilt: f32,
    pub neck: Vec<[f32; 4]>,
    pub torso: Vec<[f32; 4]>,
    pub skull: Vec<[f32; 4]>,
    pub jaw: Vec<[f32; 4]>,
    #[serde(default)]
    pub blobs: Vec<Blob>,
    pub eye: Orb,
    pub nose: Nose,
    pub mouth: Mouth,
    pub ear: Ear,
    pub whiskers: Whiskers,
    pub fore: Limb,
    pub hind: Limb,
    pub tail: Vec<[f32; 4]>,
    #[serde(default = "one")]
    pub tail_flat: f32,
    #[serde(default = "default_wag")]
    pub wag: f32,
    pub fur: FurMap,
    pub blend: f32,
    pub fleece: Fleece,
    #[serde(skip, default = "default_quad_coat")]
    pub coat: fn(&Look) -> Pelt,
    #[serde(default)]
    pub spines: Option<[u32; 2]>,
    #[serde(default = "one")]
    pub head_scale: f32,
    #[serde(default = "one")]
    pub unit: f32,
    #[serde(default)]
    pub drop: f32,
}

pub struct Look<'a> {
    pub s: &'a Site,
    pub h: Vec3,
    pub p: Vec3,
    pub up: f32,
}

impl Look<'_> {
    pub fn is(&self, p: Part) -> f32 {
        self.s.is(p)
    }
    pub fn at(&self, p: Part) -> f32 {
        self.s.at(p)
    }
    pub fn face(&self) -> f32 {
        step(0.35, 0.65, self.is(Part::Head) + self.is(Part::Nose) + self.is(Part::Mouth))
    }
    pub fn rough(&self, freq: f32, amp: f32) -> f32 {
        amp * (noise(self.p * freq) + 0.5 * noise(self.p * freq * 2.3))
    }
    pub fn leg(&self, from: f32, to: f32) -> f32 {
        step(from, to, self.at(Part::Leg) + self.rough(30.0, 0.04)) * self.is(Part::Leg)
    }
}

const LIPS: usize = 12;

fn mid(list: &[[f32; 4]], f: f32) -> Vec3 {
    let x = f * (list.len() - 1) as f32;
    let i = (x as usize).min(list.len() - 2);
    let (a, b, t) = (list[i], list[i + 1], x - i as f32);
    Vec3::new(0.0, (a[1] + a[2] + (b[1] + b[2] - a[1] - a[2]) * t) * 0.5, a[0] + (b[0] - a[0]) * t)
}

fn v3(a: [f32; 3]) -> Vec3 {
    Vec3::from(a)
}

fn flank(list: &[[f32; 4]], o: Vec3, tilt: Quat) -> Vec<Knot> {
    list.iter().map(|s| Knot(o + tilt * Vec3::new(0.0, (s[1] + s[2]) * 0.5, s[0]), s[3], (s[1] - s[2]) * 0.5)).collect()
}

fn seam(line: &[Vec3], p: Vec3) -> f32 {
    let off = line.chunks(LIPS + 1).flat_map(|c| c.windows(2)).map(|w| {
        let d = w[1] - w[0];
        (p - w[0] - d * ((p - w[0]).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0)).length()
    });
    off.fold(1.0, f32::min)
}

#[derive(Clone, Copy)]
pub struct Link {
    pub seat: Vec3,
    pub reach: Vec3,
    pub clear: f32,
    pub swing: f32,
}

impl Quad {
    pub fn skeleton(&self) -> Skeleton {
        let head = Vec3::new(0.0, self.head[0], self.head[1]);
        let n = self.torso.len() - 1;
        Skeleton {
            legs: [self.fore.reach(-1.0, true), self.fore.reach(1.0, true), self.hind.reach(-1.0, false), self.hind.reach(1.0, false)],
            body_len: self.hind.hip[2] - self.fore.hip[2],
            trunk: std::array::from_fn(|i| {
                let [z, top, low, wide] = self.torso[(i * n).div_ceil(5)];
                [z, 0.5 * (top + low), wide, 0.5 * (top - low)]
            }),
            neck: mid(&self.neck, 0.75),
            head,
            nose: head + self.pitch() * Vec3::new(0.0, self.nose.at[0], self.nose.at[1]),
            tail: std::array::from_fn(|i| self.tail_joint(i)),
        }
    }

    fn tail_joint(&self, i: usize) -> Vec3 {
        let x = i as f32 / TAILS as f32 * (self.tail.len() - 1) as f32;
        let k = (x as usize).min(self.tail.len() - 2);
        let p = |j: usize| Vec3::new(self.tail[j][0], self.tail[j][1], self.tail[j][2]);
        p(k).lerp(p(k + 1), x - k as f32)
    }

    pub fn links(&self) -> Vec<Link> {
        let joints = self.joints();
        let end = self.tail.last().unwrap();
        let mut at: Vec<Vec3> = joints[TAIL as usize..(TAIL + TAILS) as usize].iter().map(|j| j.at).collect();
        at.push(v3([end[0], end[1], end[2]]));
        let mut last = Vec3::ZERO;
        at.windows(2)
            .enumerate()
            .map(|(i, w)| {
                let r = self.tail[((i + 1) * (self.tail.len() - 1)).div_ceil(TAILS as usize)][3] + 0.6 * self.fur.tail[1];
                let seat = w[0] - std::mem::replace(&mut last, w[0]);
                Link { seat, reach: w[1] - w[0], clear: r.min(w[1].y), swing: self.wag }
            })
            .collect()
    }

    pub fn built(mut self, b: Build) -> Quad {
        let rise = (self.fore.hip[1] + self.hind.hip[1]) * 0.5 * (b.leg - 1.0);
        for l in [&mut self.fore, &mut self.hind] {
            let wide = 1.0 + 0.35 * (b.girth - 1.0);
            l.l = l.l.map(|v| v * b.leg);
            l.hip = [l.hip[0] * wide, l.hip[1] * b.leg, l.hip[2] * b.torso];
            l.stand = [l.stand[0] * wide, l.stand[1] * b.torso];
        }
        for (list, k) in [(&mut self.neck, 0.0), (&mut self.torso, 0.5)] {
            let n = list.len() as f32 - 1.0;
            for (i, s) in list.iter_mut().enumerate() {
                let g = (0.25 + k * (i as f32 / n * PI).sin()) * (b.girth - 1.0);
                let half = (s[1] - s[2]) * 0.5;
                *s = [s[0] * b.torso, s[1] + rise + half * g * 0.3, s[2] + rise - half * g * 1.1, s[3] * (1.0 + g)];
            }
        }
        for t in &mut self.tail {
            t[1] += rise;
            t[2] += self.hind.hip[2] * (1.0 - 1.0 / b.torso);
        }
        self.head = [self.head[0] + rise, self.head[1] * b.torso];
        let k = b.head;
        self.head_scale = k;
        let scale3 = |p: &mut [f32; 3]| *p = p.map(|v| v * k);
        for s in self.skull.iter_mut().chain(&mut self.jaw) {
            *s = s.map(|v| v * k);
        }
        for l in &mut self.blobs {
            if [HEAD, JAW].contains(&l.bone) {
                scale3(&mut l.p);
                scale3(&mut l.r);
            } else {
                l.p = [l.p[0] * b.girth, l.p[1] + rise, l.p[2] * b.torso];
            }
        }
        scale3(&mut self.eye.at);
        self.eye.r *= k;
        self.nose.at = self.nose.at.map(|v| v * k);
        scale3(&mut self.nose.r);
        self.mouth.front = self.mouth.front.map(|v| v * k);
        scale3(&mut self.mouth.corner);
        scale3(&mut self.ear.base);
        self.ear.path.iter_mut().for_each(scale3);
        self.ear.wide.iter_mut().for_each(|w| *w *= k);
        self.ear.thick *= k;
        scale3(&mut self.whiskers.at);
        self
    }

    pub fn scaled(mut self, k: f32) -> Quad {
        let by = |v: &mut f32| *v *= k;
        let each = |v: &mut [f32]| v.iter_mut().for_each(|v| *v *= k);
        each(&mut self.head);
        for s in self.neck.iter_mut().chain(&mut self.torso).chain(&mut self.skull).chain(&mut self.jaw).chain(&mut self.tail) {
            each(s);
        }
        for b in &mut self.blobs {
            each(&mut b.p);
            each(&mut b.r);
            by(&mut b.k);
            by(&mut b.fur);
        }
        each(&mut self.eye.at);
        by(&mut self.eye.r);
        each(&mut self.nose.at);
        each(&mut self.nose.r);
        let m = &mut self.mouth;
        each(&mut m.front);
        each(&mut m.corner);
        by(&mut m.dip);
        by(&mut m.w);
        let e = &mut self.ear;
        each(&mut e.base);
        e.path.iter_mut().for_each(|p| each(p));
        each(&mut e.wide);
        each(&mut e.fur);
        by(&mut e.thick);
        by(&mut e.k);
        let w = &mut self.whiskers;
        each(&mut w.at);
        each(&mut w.span);
        by(&mut w.len);
        for l in [&mut self.fore, &mut self.hind] {
            each(&mut l.hip);
            each(&mut l.stand);
            each(&mut l.l);
            each(&mut l.root);
            l.r.iter_mut().for_each(|r| each(r));
            let along = l.mass[3];
            each(&mut l.mass);
            l.mass[3] = along;
            by(&mut l.point);
            let p = &mut l.paw;
            by(&mut p.r);
            by(&mut p.width);
            by(&mut p.heel);
            for t in &mut p.toes {
                each(&mut t.at);
                by(&mut t.len);
                by(&mut t.r);
                by(&mut t.claw);
            }
        }
        each(&mut self.fur.tail);
        let f = &mut self.fur;
        for v in [&mut f.nose, &mut f.head, &mut f.neck, &mut f.body, &mut f.thigh, &mut f.foot, &mut self.blend, &mut self.fleece.width] {
            by(v);
        }
        self.unit = k;
        self
    }

    fn look<'a>(&self, s: &'a Site, head: Vec3) -> Look<'a> {
        let spine = || self.neck.iter().chain(&self.torso[1..]);
        let last = self.neck.len() + self.torso.len() - 2;
        let k = spine().position(|t| t[0] > s.p.z).unwrap_or(last).clamp(1, last);
        let (a, b) = (spine().nth(k - 1).unwrap(), spine().nth(k).unwrap());
        let t = ((s.p.z - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0);
        let (top, low) = (a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t);
        let high = ((s.p.y * 2.0 - top - low) / (top - low)).clamp(-1.0, 1.0);
        let leg = s.is(Part::Leg) + s.is(Part::Foot);
        let trunk = (leg + s.is(Part::Torso) + s.is(Part::Neck)).min(1.0);
        let high = high + (high.max(-0.1) - high) * (leg * 2.0).min(1.0);
        let high = high * (1.0 - leg * step(0.3, 0.55, s.at(Part::Leg) + s.is(Part::Foot)));
        Look { s, h: self.pitch().inverse() * (s.p - head) / (self.head_scale * self.unit), p: s.p / self.unit + Vec3::Y * self.drop, up: s.n.y + (high - s.n.y) * trunk }
    }

    fn pitch(&self) -> Quat {
        Quat::from_rotation_x(self.tilt)
    }

    fn limbs(&self) -> [(usize, f32, &Limb); 4] {
        [(0, -1.0, &self.fore), (1, 1.0, &self.fore), (2, -1.0, &self.hind), (3, 1.0, &self.hind)]
    }

    pub fn joints(&self) -> Vec<Joint> {
        self.posed(false)
    }

    fn posed(&self, spread: bool) -> Vec<Joint> {
        let head = Vec3::new(0.0, self.head[0], self.head[1]);
        let at = |parent: i16, p: Vec3| Joint { parent, at: p, rot: Quat::IDENTITY };
        let hip = Vec3::new(0.0, self.hind.hip[1], self.hind.hip[2]);
        let mut out = vec![at(-1, hip), at(0, mid(&self.torso, 0.55)), at(1, mid(&self.torso, 0.15)), at(2, mid(&self.neck, 0.75)), at(3, head)];
        let jaw = self.jaw.last().unwrap();
        out.push(at(HEAD as i16, head + self.pitch() * Vec3::new(0.0, jaw[1], jaw[0])));
        for sx in [-1.0, 1.0] {
            out.push(at(HEAD as i16, head + self.pitch() * (v3(self.ear.base) * Vec3::new(sx, 1.0, 1.0))));
        }
        for i in 0..TAILS {
            out.push(at(if i == 0 { 0 } else { (TAIL + i - 1) as i16 }, self.tail_joint(i as usize)));
        }
        for (i, sx, limb) in self.limbs() {
            out.extend(limb.joints(i, sx, spread));
        }
        out
    }

    fn field(&self, joints: &[Joint]) -> Field {
        let mut f = Field::default();
        let (head, pitch, fur) = (joints[HEAD as usize].at, self.pitch(), self.fur);
        let base = Chain { bone: &|_| HEAD, part: Part::Torso, s: (0.0, 1.0), k: 0.03, fur: (fur.body, fur.body), lift: fur.lift, up: Vec3::Y, per: 3 };
        let pair = |f: f32, at: &[(f32, u16)]| {
            let k = at.windows(2).position(|w| f < w[1].0).unwrap_or(at.len() - 2);
            ([at[k].1, at[k + 1].1], ((f - at[k].0) / (at[k + 1].0 - at[k].0)).clamp(0.0, 1.0))
        };
        let along = |at: &'static [(f32, u16)]| {
            move |a: f32, b: f32| {
                let (bones, _) = pair((a + b) * 0.5, at);
                let t = |f: f32| {
                    let i = at.iter().position(|x| x.1 == bones[0]).unwrap();
                    ((f - at[i].0) / (at[i + 1].0 - at[i].0)).clamp(0.0, 1.0)
                };
                (bones, [t(a), t(b)])
            }
        };
        f.limb(&flank(&self.torso, Vec3::ZERO, Quat::IDENTITY), base, &along(&[(0.12, CHEST), (0.52, SPINE), (0.85, PELVIS)]));
        f.limb(&flank(&self.neck, Vec3::ZERO, Quat::IDENTITY), Chain { part: Part::Neck, fur: (fur.neck, fur.body), ..base }, &along(&[(0.1, HEAD), (0.55, NECK), (1.0, CHEST)]));
        let skull = Chain { part: Part::Head, fur: (fur.nose, fur.head), k: 0.02, ..base };
        f.chain(&flank(&self.skull, head, pitch), skull);
        f.chain(&flank(&self.jaw, head, pitch), Chain { bone: &|t| if t < 0.8 { JAW } else { HEAD }, part: Part::Mouth, k: 0.006, ..skull });
        for (i, sx, limb) in self.limbs() {
            let body = if i < 2 { CHEST } else { PELVIS };
            limb.build(&mut f, i, sx, body, joints, self.blend, [fur.thigh, fur.foot], base);
        }
        let tail: Vec<Knot> = self.tail.iter().map(|t| Knot(Vec3::new(t[0], t[1], t[2]), t[3] * self.tail_flat, t[3])).collect();
        let bind = |a: f32, b: f32| {
            let n = TAILS as f32;
            let k = (((a + b) * 0.5 * n) as u16).min(TAILS - 1);
            let spread = |x: f32| x * n - k as f32;
            match (k, (a + b) * 0.5 * n) {
                (0, x) if x < 0.5 => ([PELVIS, TAIL], [spread(a) * 1.4 + 0.3, spread(b) * 1.4 + 0.3]),
                _ => ([TAIL + k, TAIL + (k + 1).min(TAILS - 1)], [spread(a), spread(b)]),
            }
        };
        f.limb(&tail, Chain { part: Part::Tail, fur: (fur.tail[0], fur.tail[1]), lift: fur.tail_lift, ..base }, &bind);
        for l in &self.blobs {
            let facial = [HEAD, JAW].contains(&l.bone);
            for &sx in if l.p[0] == 0.0 { &[1.0_f32][..] } else { &[-1.0, 1.0] } {
                let p = Vec3::new(l.p[0] * sx, l.p[1], l.p[2]);
                let (at, rot) = if facial { (head + pitch * p, pitch) } else { (p, Quat::IDENTITY) };
                f.blob(at, v3(l.r), rot, l.bone, Chain { part: l.part, k: l.k, fur: (l.fur, l.fur), lift: l.lift, up: pitch * Vec3::Z, ..base });
            }
        }
        for (i, sx) in [-1.0, 1.0].into_iter().enumerate() {
            let (path, face) = self.ear_path(head, sx);
            let e = &self.ear;
            let bone = move |_: f32| EAR + i as u16;
            let ear = Chain { bone: &bone, part: Part::Ear, fur: (e.fur[0], e.fur[1]), lift: 0.2, k: e.k, up: face, per: 4, ..base };
            f.chain(&path, ear);
            if e.hollow > 0.0 {
                let start = f.prims.len();
                let hole: Vec<Knot> = path.iter().enumerate().skip(1).map(|(j, k)| {
                    let end = if j + 1 == path.len() { 0.55 } else { 1.0 };
                    Knot(k.0 + face * (k.2 * 1.0), k.1 * e.hollow * end, k.2 * (0.55 + 0.55 * e.hollow))
                }).collect();
                f.chain(&hole, Chain { k: e.thick * 0.25, ..ear });
                f.prims[start..].iter_mut().for_each(|p| p.cut = true);
            }
        }
        f
    }

    fn ear_path(&self, head: Vec3, sx: f32) -> (Vec<Knot>, Vec3) {
        let e = &self.ear;
        let m = Vec3::new(sx, 1.0, 1.0);
        let n = e.path.len() as f32 - 1.0;
        let knots = e.path.iter().zip(&e.wide).enumerate().map(|(i, (p, w))| {
            let u = i as f32 / n;
            Knot(head + self.pitch() * ((v3(e.base) + v3(*p)) * m), *w, e.thick * (1.0 - 0.4 * u))
        });
        (knots.collect(), self.pitch() * (v3(e.face) * m).normalize())
    }

    fn lips(&self, f: &mut Field, head: Vec3) -> Vec<Vec3> {
        let (m, pitch) = (&self.mouth, self.pitch());
        let mut line = Vec::new();
        for sx in [-1.0, 1.0] {
            for i in 0..=LIPS {
                let t = i as f32 / LIPS as f32;
                let y = m.front[0] + (m.corner[1] - m.front[0]) * t - m.dip * (t * PI).sin();
                let z = m.front[1] + (m.corner[2] - m.front[1]) * t;
                let side = Vec3::new(sx * (t * FRAC_PI_2).sin(), 0.0, -(t * FRAC_PI_2).cos());
                let from = head + pitch * Vec3::new(0.0, y, z + (m.corner[2] - m.front[1]).abs() * 0.4 * (1.0 - t));
                line.push(f.hit(from + pitch * side * 0.15, pitch * -side));
            }
        }
        for (j, w) in line.chunks(LIPS + 1).flat_map(|c| c.windows(2)).enumerate() {
            let r = m.w * if j % LIPS + 2 > LIPS { 0.6 } else { 1.0 };
            f.carve(w[0].lerp(w[1], 0.5), Vec3::new(r, r, w[0].distance(w[1]) * 0.6), Quat::from_rotation_arc(Vec3::Z, (w[1] - w[0]).normalize_or(Vec3::Z)), m.w * 0.6);
        }
        line
    }

    fn muzzle(&self, f: &mut Field, head: Vec3) -> Vec3 {
        let (n, pitch) = (&self.nose, self.pitch());
        let tip = f.hit(head + pitch * Vec3::new(0.0, n.at[0], n.at[1] - 0.2), pitch * Vec3::Z);
        let nose = tip + pitch * Vec3::Z * (n.r[2] * 0.4);
        let soft = Chain { bone: &|_| HEAD, part: Part::Nose, s: (0.0, 0.0), k: n.r[0] * 0.22, fur: (0.0, 0.0), lift: 0.0, up: Vec3::Z, per: 1 };
        f.blob(nose, v3(n.r), pitch, HEAD, soft);
        let [x, y, z] = n.r;
        for sx in [-1.0, 1.0] {
            f.carve(nose + pitch * Vec3::new(x * 0.5 * sx, -y * 0.22, -z * 0.82), Vec3::new(x * 0.22, y * 0.3, z * 0.5) * n.nostril, pitch * Quat::from_rotation_z(0.75 * sx), x * 0.08);
            f.carve(nose + pitch * Vec3::new(x * 0.86 * sx, -y * 0.42, -z * 0.5), Vec3::new(x * 0.3, y * 0.14, z * 0.4) * n.nostril, pitch * Quat::from_rotation_z(0.2 * sx), x * 0.08);
        }
        let low = head + pitch * Vec3::new(0.0, self.mouth.front[0], self.mouth.front[1]);
        let cleft = nose + pitch * Vec3::new(0.0, -y * 0.6, -z * 0.9);
        f.carve(cleft.lerp(low, 0.5), Vec3::new(self.mouth.w * 0.7, cleft.distance(low) * 0.6, self.mouth.w * 2.2), pitch, self.mouth.w * 0.5);
        nose
    }

    fn shape(&self, joints: &[Joint]) -> (Field, Sockets, Vec<Vec3>, Vec3) {
        let head = joints[HEAD as usize].at;
        let mut f = self.field(joints);
        let eyes = self.eye.sockets(&mut f, head, self.pitch(), HEAD);
        let line = self.lips(&mut f, head);
        let nose = self.muzzle(&mut f, head);
        (f, eyes, line, nose)
    }

    fn plump(&self) -> Quad {
        let mut q = self.clone();
        let last = q.tail.len() as f32 - 1.0;
        for (i, t) in q.tail.iter_mut().enumerate() {
            let fur = self.fur.tail[0] + (self.fur.tail[1] - self.fur.tail[0]) * i as f32 / last;
            t[3] = (t[3] + fur * self.fur.tail_lift * 0.5).max(0.022);
        }
        q.tail_flat = 1.0 + (q.tail_flat - 1.0) * 0.4;
        q
    }

    fn ease(&self, sites: &mut [Site], faces: &[[u32; 3]], rounds: usize) {
        const N: usize = LEG as usize + 28;
        let loose = |s: &Site| s.is(Part::Foot) < 0.2 && s.at(Part::Leg) < 0.5 && s.is(Part::Head) + s.is(Part::Mouth) + s.is(Part::Ear) + s.is(Part::Nose) < 0.4 && s.is(Part::Tail) < 0.9;
        let mut all: Vec<[f32; N]> = sites
            .iter()
            .map(|s| {
                let mut w = [0.0; N];
                s.joints.iter().zip(s.weights).filter(|v| v.1 > 0.0).for_each(|(j, v)| w[*j as usize] += v);
                w
            })
            .collect();
        let free: Vec<bool> = sites.iter().map(loose).collect();
        let mut next: Vec<Vec<u32>> = vec![Vec::new(); sites.len()];
        for f in faces {
            for k in 0..3 {
                if free[f[k] as usize] {
                    next[f[k] as usize].push(f[(k + 1) % 3]);
                }
            }
        }
        for _ in 0..rounds {
            all = (0..all.len())
                .map(|i| {
                    let mut w = all[i];
                    let share = 0.6 / next[i].len().max(1) as f32;
                    if !next[i].is_empty() {
                        w.iter_mut().for_each(|v| *v *= 0.4);
                        for &n in &next[i] {
                            w.iter_mut().zip(&all[n as usize]).for_each(|(v, o)| *v += o * share);
                        }
                    }
                    w
                })
                .collect();
        }
        for (s, mut w) in sites.iter_mut().zip(all).zip(&free).filter(|v| *v.1).map(|v| v.0) {
            for k in 0..4 {
                let (i, v) = w.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                (s.joints[k], s.weights[k]) = (i as u16, v);
                w[i] = 0.0;
            }
            let sum: f32 = s.weights.iter().sum();
            s.weights = s.weights.map(|v| v / sum);
        }
    }

    fn settle(&self, surface: &mut Surface, spread: &[Joint], joints: &[Joint]) {
        let mut turn: Vec<Quat> = spread.iter().zip(joints).map(|(a, b)| b.rot * a.rot.inverse()).collect();
        for leg in 0..4 {
            for (helper, above, below) in [(HIP, None, UPPER), (KNEE, Some(UPPER), LOWER), (HOCK, Some(LOWER), FOOT)] {
                let top = above.map_or(Quat::IDENTITY, |b| turn[leg_bone(leg, b) as usize]);
                turn[leg_bone(leg, helper) as usize] = top.slerp(turn[leg_bone(leg, below) as usize], 0.5);
            }
        }
        for (sites, faces) in surface.iter_mut() {
            let mut normal = vec![Vec3::ZERO; sites.len()];
            for s in sites.iter_mut() {
                self.pose_site(s, &turn, spread, joints);
            }
            for f in faces.iter() {
                let [a, b, c] = f.map(|i| sites[i as usize].p);
                f.iter().for_each(|&i| normal[i as usize] += (b - a).cross(c - a));
            }
            for (s, n) in sites.iter_mut().zip(normal) {
                let worn = step(0.35, 0.8, s.is(Part::Torso) + s.is(Part::Leg) + s.is(Part::Neck) + s.is(Part::Tail)) * step(0.02, 0.2, s.give);
                s.n = s.n.lerp(n.normalize_or(s.n), worn).normalize_or(s.n);
                self.comb(s);
            }
        }
    }

    fn pose_site(&self, s: &mut Site, turn: &[Quat], spread: &[Joint], joints: &[Joint]) {
        let (mut p, mut n, mut flow) = (Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        let (mut leg, mut tail) = (0.0, 0.0);
        for (j, w) in s.joints.iter().zip(s.weights).filter(|v| v.1 > 0.0) {
            leg += if *j >= LEG { w } else { 0.0 };
            tail += if (TAIL..LEG).contains(j) { w } else { 0.0 };
            let j = *j as usize;
            p += (joints[j].at + turn[j] * (s.p - spread[j].at)) * w;
            n += turn[j] * s.n * w;
            flow += turn[j] * s.flow * w;
        }
        (s.p, s.n, s.flow) = (p, n.normalize_or(s.n), flow);
        s.give = 4.0 * (leg * (1.0 - leg)).max(tail * (1.0 - tail));
        s.ao += (1.0 - s.ao) * s.give * 0.6;
    }

    fn comb(&self, s: &mut Site) {
        let rump = self.torso.last().unwrap()[0];
        let rear = step(rump - 0.16 * self.unit, rump + 0.02 * self.unit, s.p.z);
        let end = (if self.spines.is_some() { 0.0 } else { step(0.3, 0.75, -s.n.z) }).max(rear * 0.8);
        let trunk = Vec3::new(0.0, -0.22, 1.0).lerp(Vec3::new(0.0, -1.0, 0.12), end).normalize();
        let haunch = trunk.lerp(Vec3::new(0.0, -1.0, 0.15), step(0.12, 0.42, s.at(Part::Leg)));
        let leg = haunch.lerp(s.flow, step(0.42, 0.62, s.at(Part::Leg)));
        let (t, l) = (s.is(Part::Torso), s.is(Part::Leg));
        let neck = s.is(Part::Neck) * end;
        let flow = trunk * (t + neck) + leg * l + s.flow * (1.0 - t - l - neck).max(0.0);
        s.fur *= 1.0 - 0.45 * rear * t;
        s.lift *= 1.0 - 0.5 * (rear * t).max(s.give);
        s.flow = (flow - s.n * flow.dot(s.n)).normalize_or(s.n.any_orthonormal_vector());
    }

    pub fn model(&self) -> Model {
        let joints = self.joints();
        let spread = self.posed(true);
        let (head, pitch) = (joints[HEAD as usize].at, self.pitch());
        let (f, eyes, line, nose) = self.shape(&spread);
        let coat: Coat = &|s: &Site| self.paint(s, head, nose, &eyes, &line);
        let (lo, hi) = f.bounds();
        let pad = Vec3::splat(0.02);
        let mut zones = vec![Zone { min: lo - pad, max: hi + pad, h: 0.0115 }];
        for (i, _, limb) in self.limbs() {
            let (p, ankle, ball) = (&limb.paw, spread[leg_bone(i, HOCK) as usize].at, spread[leg_bone(i, TOES) as usize].at);
            let floor = ball.y - p.r;
            let far = p.toes.iter().map(|t| t.at[1] + t.len + t.claw + t.r).fold(0.0, f32::max);
            let wide = p.toes.iter().map(|t| t.at[0].abs() + t.r + t.len * t.yaw.abs().min(FRAC_PI_2).sin()).fold(p.width, f32::max) + 0.006;
            let r = p.toes.iter().map(|t| t.r).fold(p.r, f32::min);
            zones.push(Zone { min: Vec3::new(ball.x - wide, floor - 0.012, ball.z - far), max: Vec3::new(ball.x + wide, (floor + p.r * 3.2).min(ankle.y + 0.01), ball.z + p.r * 3.0), h: (r * 0.3).max(0.0024) });
        }
        let span = |list: &[[f32; 4]]| list.iter().map(|s| s[3].max(s[1]).max(-s[2])).fold(0.0, f32::max);
        let wide = span(&self.skull) + 0.02;
        let reach = (nose - head).length() + self.nose.r[2];
        let back = self.skull.last().unwrap()[0];
        let mid = head + pitch * Vec3::new(0.0, 0.0, (back - reach) * 0.5);
        zones.push(Zone::around(mid, Vec3::new(wide, wide * 1.25, (back + reach) * 0.5 + 0.02), 0.0055));
        for sx in [-1.0, 1.0] {
            let (path, _) = self.ear_path(head, sx);
            let grow = |k: &Knot| k.1.max(k.2) * 1.3;
            let lo = path.iter().map(|k| k.0 - grow(k)).reduce(Vec3::min).unwrap();
            let hi = path.iter().map(|k| k.0 + grow(k)).reduce(Vec3::max).unwrap();
            zones.push(Zone { min: lo, max: hi, h: (self.ear.thick * 0.2).max(0.0026) });
        }
        let corner = head + pitch * v3(self.mouth.corner);
        let half = (corner.z - nose.z).abs() * 0.5 + self.nose.r[2];
        let c = Vec3::new(0.0, nose.y.min(corner.y), (corner.z + nose.z) * 0.5);
        let tall = self.skull[1][1] - self.skull[1][2];
        zones.push(Zone::around(c, Vec3::new(self.mouth.corner[0] + 0.02, tall * 0.9, half + 0.015), 0.0031));
        zones.extend(self.eye.zones(&eyes));
        let thin = self.tail.iter().filter(|t| t[3] < 0.02 * self.unit).map(|t| Vec3::new(t[0], t[1], t[2]));
        if let (Some(lo), Some(hi)) = (thin.clone().reduce(Vec3::min), thin.reduce(Vec3::max)) {
            zones.push(Zone { min: lo - 0.03, max: hi + 0.03, h: 0.0042 });
        }
        let mut surface = f.surface(&zones);
        let mut coarse = self.plump().shape(&spread).0.surface(&[zones[0], zones[5]].map(|z| Zone { h: z.h * 2.3, ..z }));
        for (sheet, rounds) in [(&mut surface, 14), (&mut coarse, 3)] {
            let (sites, faces) = &mut sheet[0];
            self.ease(sites, faces, rounds);
            self.settle(sheet, &spread, &joints);
        }
        self.eye.groom(&mut surface, &eyes);
        for s in surface.iter_mut().flat_map(|(sites, _)| sites) {
            let l = pitch.inverse() * (s.p - nose) / v3(self.nose.r);
            s.fur *= step(1.25, 2.1, l.length()) * (0.3 + 0.7 * step(self.mouth.w * 2.0, self.mouth.w * 14.0, seam(&line, s.p)));
            let ledge = step(0.15, 0.5, s.is(Part::Mouth)) * step(-0.35, 0.15, s.n.y);
            s.fur *= 1.0 - 0.6 * ledge;
            s.lift *= 1.0 - 0.8 * ledge;
        }
        for s in surface.iter_mut().chain(&mut coarse).flat_map(|(sites, _)| sites) {
            s.fur *= 1.0 - 0.75 * s.is(Part::Tail) * step(0.7, 1.0, s.at(Part::Tail));
        }
        for s in coarse.iter_mut().flat_map(|(sites, _)| sites) {
            s.ao = 0.5 + 0.5 * s.ao;
            s.fur *= if s.fur < 0.012 * self.unit { 0.0 } else { 1.4 - 0.6 * s.is(Part::Tail) };
        }
        let (mut near, mut far, mut hair) = (Sheet::default(), Sheet::default(), Sheet::default());
        near.skin(&mut surface, coat);
        let blur: Coat = &|s: &Site| {
            let d = 0.006 * self.unit;
            let c = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z].into_iter().enumerate().fold(coat(s), |c, (i, o)| c.mix(coat(&Site { p: s.p + o * d, ..*s }), 1.0 / (i as f32 + 2.0)));
            Pelt { bare: c.bare, ..Pelt::plain(c.base.lerp(c.tip, 0.6)) }
        };
        far.skin(&mut coarse, blur);
        self.vibrissae(&mut near, &f, head);
        for (i, sx, limb) in self.limbs() {
            limb.claws(&mut near, i, sx, &joints);
        }
        for (c, _) in eyes {
            far.ball(c, Vec3::splat(self.eye.r * 1.1), Quat::IDENTITY, 4, 6, &|_| hex(0x100c0a));
        }
        far.rigid(HEAD);
        let rough = Fleece { cover: self.fleece.cover * 0.2, width: self.fleece.width * 5.0, shade: self.fleece.shade * 0.4, guard: None, ..self.fleece };
        std::thread::scope(|scope| {
            for (sheet, mut surface, fur, coat) in [(&mut hair, surface, self.fleece, coat), (&mut far, coarse, rough, blur)] {
                scope.spawn(move || {
                    if let Some(cols) = self.spines {
                        self.spikes(sheet, &mut surface, head, cols, if fur.guard.is_none() && fur.cover < self.fleece.cover { 3.4 } else { 1.0 });
                    }
                    fleece(sheet, &surface, &fur, coat);
                });
            }
        });
        let mut wet = Sheet::default();
        self.eye.balls(&mut wet, &eyes);
        wet.rigid(HEAD);
        Model { near, air: None, coat: hair, far, wet, joints }
    }

    fn paint(&self, s: &Site, head: Vec3, nose: Vec3, eyes: &Sockets, line: &[Vec3]) -> Pelt {
        let unpitch = self.pitch().inverse();
        let mut c = (self.coat)(&self.look(s, head));
        let grain = 1.0 + 0.05 * noise(s.p * 37.0) + 0.05 * noise(s.p * Vec3::new(150.0, 150.0, 60.0));
        c = Pelt { base: c.base * grain, tip: c.tip * grain, ..c };
        let ear = s.is(Part::Ear);
        if ear > 0.3 {
            c = c.mix(self.ear_pelt(s), step(0.4, 0.75, ear));
        }
        let face = s.is(Part::Head) + s.is(Part::Mouth) + s.is(Part::Nose);
        if face > 0.3 {
            c = self.eye.line(c, s.p, eyes);
            let w = self.mouth.w;
            let lip = seam(line, s.p);
            let ledge = 1.0 - 0.5 * step(0.15, 0.5, s.is(Part::Mouth)) * step(-0.1, 0.4, s.n.y) * step(0.9, 0.4, (s.p.z - nose.z) / (head.z + self.mouth.corner[2] - nose.z));
            c = Pelt { base: c.base * ledge, tip: c.tip * ledge, ..c };
            c = c.mix(Pelt { bare: 1.0, ..c }, 1.0 - step(w * 1.5, w * 3.5, lip));
            c = c.to(hex(self.mouth.col), (1.0 - step(w * 0.9, w * 1.7, lip)) * 0.9);
            let l = unpitch * (s.p - nose) / v3(self.nose.r);
            let on = step(1.2, 1.06, l.length()) * step(0.72, 0.5, l.z);
            let wet = hex(self.nose.col) * (1.0 + 0.25 * noise(s.p * 420.0)) * (0.8 + 0.45 * l.y.max(0.0));
            c = c.mix(Pelt::skin(wet), on);
            let hole = oval(Vec2::new(l.x.abs(), l.y), Vec2::new(0.52, -0.24), Vec2::new(0.26, 0.26), 0.4).max(oval(Vec2::new(l.x.abs(), l.y), Vec2::new(0.84, -0.42), Vec2::new(0.22, 0.15), 0.4));
            c = c.mix(Pelt::skin(hex(0x070505)), hole * step(0.1, -0.3, l.z) * step(0.92, 0.75, s.ao));
        }
        let foot = s.is(Part::Foot);
        if foot > 0.4 {
            let paw = if s.p.z < (self.fore.stand[1] + self.hind.stand[1]) * 0.5 { &self.fore.paw } else { &self.hind.paw };
            if let Some(skin) = paw.skin {
                let crease = 0.92 + 0.08 * noise(s.p * 160.0);
                let naked = step(0.13, 0.24, s.at(Part::Foot)).max(step(0.1, 0.5, -s.n.y));
                c = c.mix(Pelt::skin(hex(skin) * crease), step(0.45, 0.8, foot) * naked);
            }
            let limb = if s.p.z < (self.fore.stand[1] + self.hind.stand[1]) * 0.5 { &self.fore } else { &self.hind };
            let sx = s.p.x.signum();
            let off = Vec2::new((s.p.x - limb.stand[0] * sx) * sx, limb.stand[1] - s.p.z);
            let pads = paw.toes.iter().map(|t| oval(off, Vec2::new(t.at[0] + t.yaw.sin() * t.len * 0.75, t.at[1] + t.yaw.cos() * t.len * 0.75), Vec2::splat(t.r * 0.85), 0.35)).fold(oval(off, Vec2::new(0.0, -paw.r * 0.2), Vec2::new(paw.width * 0.75, paw.r * 1.1), 0.35), f32::max);
            let under = if paw.skin.is_some() { 1.0 } else { pads };
            c = c.mix(Pelt::skin(hex(paw.pad) * (0.9 + 0.2 * noise(s.p * 300.0))), step(0.45, 0.8, -s.n.y) * step(paw.r * 1.1, paw.r * 0.6, s.p.y) * under);
        }
        c
    }

    fn ear_pelt(&self, s: &Site) -> Pelt {
        let e = &self.ear;
        let face = self.pitch() * (v3(e.face) * Vec3::new(s.p.x.signum(), 1.0, 1.0)).normalize();
        let u = s.at(Part::Ear);
        let out = Pelt::plain(hex(e.outer[0]).lerp(hex(e.outer[1]), step(0.5, 0.97, u)));
        if e.hollow == 0.0 {
            return out;
        }
        let open = s.n.dot(face);
        let deep = step(0.95, 0.55, s.ao);
        let skin = Pelt::skin(hex(e.inner).lerp(hex(e.inner) * 0.35, deep * (1.0 - 0.6 * u)));
        let lining = e.hair.map_or(skin, |h| {
            let tuft = step(0.75, 0.4, u + 0.2 * noise(s.p * 90.0)).max(step(0.5, 0.15, open));
            skin.mix(Pelt { base: hex(h) * 0.8, tip: hex(h), bare: 0.0 }, tuft * (1.0 - 0.75 * deep))
        });
        let edge = band(-0.05, 0.42, 0.12, open) * step(0.08, 0.25, u);
        out.mix(lining, step(0.15, 0.4, open)).mix(Pelt::plain(hex(e.rim)), edge)
    }

    fn vibrissae(&self, sheet: &mut Sheet, f: &Field, head: Vec3) {
        let (w, pitch) = (&self.whiskers, self.pitch());
        for sx in [-1.0_f32, 1.0] {
            for k in 0..16 {
                let (row, col) = ((k / 4) as f32 / 3.0, (k % 4) as f32 / 3.0);
                let p = Vec3::new(w.at[0] * sx, w.at[1] - (row - 0.5) * w.span[0], w.at[2] + (col - 0.5) * w.span[1] + row * 0.002);
                let root = f.hit(head + pitch * (p + Vec3::X * sx * 0.1), pitch * Vec3::NEG_X * sx);
                let dir = pitch * Vec3::new(sx, 0.18 - 0.5 * row, -0.35 + 0.8 * col).normalize();
                let len = w.len * (0.55 + 0.45 * col) * (1.0 - 0.25 * (row - 0.4).abs());
                let sag = pitch * Vec3::new(0.0, -0.22, 0.3);
                let pts: Vec<_> = (0..=5)
                    .map(|i| {
                        let t = i as f32 / 5.0;
                        let r = 0.00042 * (1.0 - 0.75 * t);
                        (root + (dir * t + sag * t * t) * len, r, r)
                    })
                    .collect();
                sheet.tube(&pts, 3, Vec3::Y, &|_, _| hex(w.col));
            }
        }
        sheet.rigid(HEAD);
    }

    fn spikes(&self, sheet: &mut Sheet, surface: &mut Surface, head: Vec3, cols: [u32; 2], coarse: f32) {
        let mut rng = Rng(5);
        let mut due = 0.0;
        for (sites, faces) in surface {
            for f in faces {
                let v = f.map(|i| &sites[i as usize]);
                if v.iter().any(|s| super::mammals::spiny(&self.look(s, head)) < 0.5) {
                    continue;
                }
                due += (v[1].p - v[0].p).cross(v[2].p - v[0].p).length() * 0.5 * 14500.0 / (coarse * coarse);
                while due > 0.0 {
                    due -= 1.0;
                    let s = Site::blend(v, rng.unit() * 0.5, rng.unit() * 0.5);
                    let dir = (s.n * (0.75 + 0.35 * rng.unit()) + s.flow * 0.8 + Vec3::new(rng.signed(), rng.signed(), rng.signed()) * 0.34).normalize();
                    let len = 0.062 * (0.8 + 0.4 * rng.unit());
                    let (dark, pale) = (hex(cols[0]) * (0.8 + 0.4 * rng.unit()), hex(cols[1]) * (0.85 + 0.25 * rng.unit()));
                    let pts = [0.0, 0.45, 0.68, 0.86, 1.0].map(|t: f32| {
                        let r = 0.0024 * coarse * if t < 0.9 { 1.0 } else { 0.1 };
                        (s.p - s.n * 0.004 + dir * (len * t), r, r)
                    });
                    sheet.tube(&pts, 4, dir.any_orthonormal_vector(), &|u, _| pale.lerp(dark, band(0.4, 0.78, 0.1, u)) * (0.5 + 0.5 * step(0.0, 0.3, u)));
                    sheet.bind(s.joints, s.weights);
                }
            }
            for s in sites.iter_mut() {
                s.fur *= 1.0 - super::mammals::spiny(&self.look(s, head));
            }
        }
    }
}
