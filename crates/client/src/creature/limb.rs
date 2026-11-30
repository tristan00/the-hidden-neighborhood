use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use super::sdf::*;
use super::Joint;

pub const LEG: u16 = 14;
pub const LEG_BONES: u16 = 7;

pub const HIP: u16 = 0;
pub const UPPER: u16 = 1;
pub const KNEE: u16 = 2;
pub const LOWER: u16 = 3;
pub const HOCK: u16 = 4;
pub const FOOT: u16 = 5;
pub const TOES: u16 = 6;

pub fn leg_bone(leg: usize, part: u16) -> u16 {
    LEG + leg as u16 * LEG_BONES + part
}

#[derive(Clone, Copy)]
pub struct Toe {
    pub at: [f32; 2],
    pub yaw: f32,
    pub len: f32,
    pub r: f32,
    pub claw: f32,
}

#[derive(Clone)]
pub struct Paw {
    pub r: f32,
    pub width: f32,
    pub toes: Vec<Toe>,
    pub heel: f32,
    pub web: f32,
    pub claw_col: u32,
    pub pad: u32,
    pub skin: Option<u32>,
}

pub fn digits(n: usize, spread: f32, splay: f32, len: f32, r: f32, claw: f32) -> Vec<Toe> {
    (0..n)
        .map(|i| {
            let u = i as f32 / (n - 1) as f32 * 2.0 - 1.0;
            Toe { at: [u * spread, -u * u * r * 1.2], yaw: u * splay, len: len * (1.0 - 0.28 * u * u), r, claw }
        })
        .collect()
}

#[derive(Clone)]
pub struct Limb {
    pub hip: [f32; 3],
    pub stand: [f32; 2],
    pub l: [f32; 3],
    pub slope: f32,
    pub root: [f32; 3],
    pub r: [[f32; 2]; 10],
    pub mass: [f32; 6],
    pub point: f32,
    pub paw: Paw,
}

#[derive(Clone, Copy, Debug)]
pub struct Reach {
    pub hip: Vec3,
    pub l1: f32,
    pub l2: f32,
    pub meta: Vec3,
    pub ball: Vec3,
    pub front: bool,
    rest: [Quat; 2],
    thigh: [f32; 2],
    flex: [f32; 2],
}

#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub bones: [Quat; LEG_BONES as usize],
    pub tilt: f32,
    pub knee: Vec3,
    pub ankle: Vec3,
    pub paw: Vec3,
    pub stretch: f32,
    pub strain: f32,
}

fn pitch(d: Vec3) -> f32 {
    (-d.z).atan2(-d.y)
}

fn swing(q: Quat) -> f32 {
    pitch(q * Vec3::NEG_Y)
}

fn beyond(v: f32, [lo, hi]: [f32; 2]) -> f32 {
    (lo - v).max(v - hi).max(0.0)
}

fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

impl Reach {
    pub fn scaled(mut self, k: f32) -> Reach {
        for v in [&mut self.hip, &mut self.meta, &mut self.ball] {
            *v *= k;
        }
        (self.l1, self.l2) = (self.l1 * k, self.l2 * k);
        self
    }

    pub fn full(&self) -> f32 {
        self.l1 + self.l2
    }

    pub fn heel(&self, raise: f32) -> Vec3 {
        Quat::from_rotation_x(-raise) * self.meta + Vec3::Y * self.ball.y
    }

    fn bend(&self, ball: Vec3, foot: Quat) -> (Quat, Quat, f32) {
        let v = ball + foot * self.meta - self.hip;
        let d = v.length().clamp((self.l1 - self.l2).abs() + 1e-3, self.full() * 0.9995);
        let q0 = Quat::from_rotation_arc(Vec3::NEG_Y, v.normalize_or(Vec3::NEG_Y));
        let a = ((self.l1 * self.l1 + d * d - self.l2 * self.l2) / (2.0 * self.l1 * d)).clamp(-1.0, 1.0).acos();
        let a2 = (self.l1 * a.sin()).atan2(d - self.l1 * a.cos());
        let s = if self.front { -1.0 } else { 1.0 };
        (q0 * Quat::from_rotation_x(s * a), Quat::from_rotation_x(-s * (a + a2)), v.length())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn solve(&self, root: Vec3, paw: Vec3, foot: Quat, load: f32, near: f32, span: f32, swivel: f32) -> Held {
        let leg = Reach { hip: self.hip + root, ..*self };
        let ball = paw + foot * Vec3::Y * self.ball.y;
        let full = self.full();
        let rest = [swing(self.rest[0]), swing(self.rest[0] * self.rest[1])];
        let sole = swing(foot);
        let free = if self.front { 0.0 } else { 1.0 - load };
        let weigh = |tilt: f32| {
            let f = foot * Quat::from_rotation_x(tilt);
            let (hip, knee, d) = leg.bend(ball, f);
            let (a, b) = (swing(hip) - rest[0], swing(hip * knee) - rest[1]);
            let want = if self.front { b - 0.5 * (1.0 - load) } else { a * 0.85 + 0.15 * (1.0 - load) };
            let stretch = (d / full - 0.985).max(0.0) * 60.0 + (0.5 - d / full).max(0.0) * 14.0;
            let flat = load * ((-tilt).max(0.0) * if self.front { 0.6 } else { 3.0 } + tilt.max(0.0) * 0.12);
            let shin = hip * knee * Vec3::NEG_Y;
            let back = free * (sole + tilt - 0.5).max(0.0) * 4.0;
            let fold = (-0.65 - (hip * Vec3::NEG_Y).dot(shin)).max(0.0) * 2.0;
            let heel = (0.8 * self.heel(0.0).y - self.ball.y - (foot * Vec3::Y).dot(f * self.meta)).max(0.0) * 4.0 / self.meta.length();
            let odd = beyond(swing(hip), self.thigh) + beyond(wrap(pitch(f * -self.meta) - swing(hip * knee)), self.flex) + fold + heel;
            (odd, (sole + tilt - want).powi(2) * (1.0 - 0.85 * free) + back * back + stretch * stretch + flat * flat + 400.0 * odd * odd + 20.0 * odd)
        };
        let cost = |tilt: f32| weigh(tilt).1;
        let (mut best, mut least, mut span) = (near, cost(near), span);
        for _ in 0..3 {
            let mid = best;
            for i in [-3, -2, -1, 1, 2, 3] {
                let t = (mid + span * i as f32 / 3.0).clamp(-1.4, 1.5);
                let c = cost(t);
                if c < least {
                    (best, least) = (t, c);
                }
            }
            span /= 4.0;
        }
        let f = foot * Quat::from_rotation_x(best);
        let (hip, knee, d) = leg.bend(ball, f);
        let want = ball + f * self.meta;
        let dir = (want - leg.hip).normalize_or(Vec3::NEG_Y);
        let held = leg.hip + dir * d.min(full * 0.9995);
        let hip = Quat::from_axis_angle(dir, swivel) * hip;
        let ankle = (hip * knee).inverse() * f;
        let half = |q: Quat, rest: Quat| rest.slerp(q, 0.5);
        let curl = (-best * if best > 0.0 { 1.0 } else { 0.5 + 0.5 * load }).clamp(-1.3, 0.7);
        Held {
            bones: [half(hip, self.rest[0]), hip, half(knee, self.rest[1]), knee, half(ankle, (self.rest[0] * self.rest[1]).inverse()), ankle, Quat::from_rotation_x(curl)],
            tilt: best,
            knee: leg.hip + hip * Vec3::NEG_Y * self.l1,
            ankle: held,
            paw: paw + held - want,
            stretch: d / full,
            strain: weigh(best).0,
        }
    }
}

impl Limb {
    pub fn reach(&self, sx: f32, front: bool) -> Reach {
        let mut r = Reach {
            hip: Vec3::new(self.hip[0] * sx, self.hip[1], self.hip[2]),
            l1: self.l[0],
            l2: self.l[1],
            meta: Vec3::new(0.0, self.slope.cos(), self.slope.sin()) * self.l[2],
            ball: Vec3::new(self.stand[0] * sx, self.paw.r, self.stand[1]),
            front,
            rest: [Quat::IDENTITY; 2],
            thigh: [0.0; 2],
            flex: [0.0; 2],
        };
        let (h, k, _) = r.bend(r.ball, Quat::IDENTITY);
        r.rest = [h, k];
        let a = swing(h);
        let flex = wrap(pitch(-r.meta) - swing(h * k));
        r.thigh = if front { [-1.4, 0.55] } else if self.slope > 1.0 { [-0.6, (a + 0.2).max(1.15)] } else { [-0.85, (a + 0.2).max(0.92)] };
        r.flex = if front { [flex - 1.22, flex + 0.8] } else { [0.12, (flex + 0.04).max(2.2)] };
        r
    }

    pub fn joints(&self, leg: usize, sx: f32, spread: bool) -> Vec<Joint> {
        let r = self.reach(sx, leg < 2);
        let [hq, kq] = if spread {
            let (a, b) = (swing(r.rest[0]), swing(r.rest[0] * r.rest[1]));
            let (ease, lower) = if leg < 2 { (0.62, 0.0) } else { (0.2, 0.62) };
            [Quat::from_rotation_z(sx * 0.12) * Quat::from_rotation_x(a * ease), Quat::from_rotation_x(b * lower - a * ease)]
        } else {
            r.rest
        };
        let knee = r.hip + hq * Vec3::NEG_Y * r.l1;
        let ankle = knee + hq * kq * Vec3::NEG_Y * r.l2;
        let at = |parent: Option<u16>, at: Vec3, rot: Quat| Joint { parent: parent.map_or(-1, |p| leg_bone(leg, p) as i16), at, rot };
        vec![
            at(None, r.hip, hq),
            at(None, r.hip, hq),
            at(Some(UPPER), knee, hq * kq),
            at(Some(UPPER), knee, hq * kq),
            at(Some(LOWER), ankle, Quat::IDENTITY),
            at(Some(LOWER), ankle, Quat::IDENTITY),
            at(Some(FOOT), ankle - r.meta, Quat::IDENTITY),
        ]
    }

    pub fn build(&self, f: &mut Field, leg: usize, sx: f32, body: u16, joints: &[Joint], blend: f32, fur: [f32; 2], base: Chain) {
        let b = |p: u16| leg_bone(leg, p);
        let at = |p: u16| joints[b(p) as usize].at;
        let (hip, knee, ankle, ball) = (at(HIP), at(KNEE), at(HOCK), at(TOES));
        let front = leg < 2;
        let root = hip + Vec3::new(self.root[0] * sx, self.root[1], self.root[2]);
        let calf = if front { Vec3::NEG_Z * 0.004 } else { Vec3::Z * self.r[5][1] * 0.35 };
        let pts = [root, hip, hip.lerp(knee, 0.45), hip.lerp(knee, 0.8), knee, knee.lerp(ankle, 0.28) + calf, knee.lerp(ankle, 0.7) + calf * 0.4, ankle, ankle.lerp(ball, 0.55), ball];
        let knots: Vec<Knot> = pts.iter().zip(self.r).map(|(p, r)| Knot(*p, r[0], r[1])).collect();
        let chain = [if front { b(HIP) } else { body }, b(HIP), b(UPPER), b(UPPER), b(KNEE), b(LOWER), b(LOWER), b(HOCK), b(FOOT), b(FOOT)];
        let bind = |fa: f32, fb: f32| {
            let k = ((fa + fb) * 0.5 * 9.0) as usize;
            ([chain[k], chain[(k + 1).min(9)]], [fa * 9.0 - k as f32, fb * 9.0 - k as f32])
        };
        f.limb(&knots, Chain { part: Part::Leg, k: blend, fur: (fur[0], fur[1]), up: Vec3::Z, per: 2, ..base }, &bind);
        let [w, h, d, along, dz, dx] = self.mass;
        let c = hip.lerp(knee, along) + Vec3::new(dx * sx, 0.0, dz);
        let tilt = Quat::from_rotation_arc(Vec3::NEG_Y, (knee - hip).normalize());
        f.blob(c, Vec3::new(w, h, d), tilt, b(UPPER), Chain { part: Part::Leg, s: (0.15, 0.15), k: blend * 1.2, fur: (fur[0], fur[0]), up: (knee - hip).normalize(), ..base });
        let heel = if front { knee + Vec3::new(0.0, 0.012, self.point * 1.2) } else { ankle + Vec3::new(0.0, self.point * 0.7, self.point * 0.95) };
        let heel_bone = if front { b(LOWER) } else { b(FOOT) };
        let s = if front { 0.4 } else { 0.75 };
        f.blob(heel, Vec3::new(self.point * 0.75, self.point * 1.5, self.point), Quat::IDENTITY, heel_bone, Chain { part: Part::Leg, s: (s, s), k: self.point * 1.2, fur: (fur[1], fur[1]), up: Vec3::NEG_Y, ..base });
        let paw = &self.paw;
        let floor = ball.y - paw.r;
        let foot = Chain { part: Part::Foot, k: paw.r * 0.8, fur: (fur[1], fur[1] * 0.7), lift: 0.12, up: Vec3::Y, per: 2, ..base };
        let sole = Vec3::new(ball.x, floor + paw.r * 0.8, ball.z + paw.r * 0.5);
        f.blob(sole, Vec3::new(paw.width, paw.r * 0.85, paw.r * 1.5), Quat::IDENTITY, b(FOOT), Chain { up: Vec3::NEG_Z, s: (0.1, 0.1), ..foot });
        if paw.heel > 0.0 {
            f.blob(Vec3::new(ankle.x, floor + paw.r * 0.95, ankle.z + paw.heel * 0.4), Vec3::new(paw.width * 0.75, paw.r, paw.heel), Quat::IDENTITY, b(FOOT), Chain { up: Vec3::NEG_Z, s: (0.0, 0.0), ..foot });
        }
        if paw.web > 0.0 {
            let long = paw.toes.iter().map(|t| t.len).fold(0.0, f32::max) * paw.web * 0.5;
            f.blob(Vec3::new(ball.x, floor + paw.r * 0.85, ball.z - long), Vec3::new(paw.width * 0.92, paw.r * 0.86, long + paw.r * 0.6), Quat::IDENTITY, b(TOES), Chain { up: Vec3::NEG_Z, s: (0.3, 0.3), ..foot });
        }
        for t in &paw.toes {
            let (base_at, dir) = toe_frame(t, ball, sx);
            let knots = [
                Knot(base_at, t.r * 0.95, t.r * 0.95),
                Knot(base_at + dir * (t.len * 0.5) + Vec3::Y * (t.r * 0.95 - paw.r * 0.12), t.r, t.r * 0.95),
                Knot(base_at + dir * t.len + Vec3::Y * (floor + t.r * 0.82 - base_at.y), t.r * 0.86, t.r * 0.8),
            ];
            f.chain(&knots, Chain { bone: &|v| if v < 0.3 { b(FOOT) } else { b(TOES) }, s: (0.2, 1.0), k: t.r * 0.25, ..foot });
        }
    }

    pub fn claws(&self, sheet: &mut super::pelt::Sheet, leg: usize, sx: f32, joints: &[Joint]) {
        let ball = joints[leg_bone(leg, TOES) as usize].at;
        for t in self.paw.toes.iter().filter(|t| t.claw > 0.0) {
            let (base_at, dir) = toe_frame(t, ball, sx);
            let tip = base_at + dir * (t.len + t.r * 0.3);
            let root = Vec3::new(tip.x, t.r * 1.15, tip.z);
            sheet.claw(root, (dir + Vec3::Y * 0.1).normalize(), Vec3::NEG_Y, t.claw, t.r * 0.42, super::pelt::hex(self.paw.claw_col));
        }
        sheet.rigid(leg_bone(leg, TOES));
    }
}

fn toe_frame(t: &Toe, ball: Vec3, sx: f32) -> (Vec3, Vec3) {
    (ball + Vec3::new(t.at[0] * sx, 0.0, -t.at[1]), Vec3::new((t.yaw * sx).sin(), 0.0, -(t.yaw * sx).cos()))
}
