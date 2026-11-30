use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

use super::body::*;
use super::look::Habit;
use super::shape::{bump, mix, ramp};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Act {
    #[default]
    Stand,
    Chat,
    Phone,
    Watch,
    Water,
    Weed,
    Rake,
    Mow,
    Play,
    Shoo,
    Sit,
    Lie,
}

pub const PROPS: usize = 6;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct Doing {
    pub act: Act,
    pub gaze: f32,
}

#[derive(Clone)]
pub struct Frame {
    pub h: f32,
    pub at: [Vec3; JOINTS],
    pub side: f32,
    pub waist: f32,
    pub leg: f32,
    pub elder: f32,
    pub heavy: f32,
    pub child: f32,
    pub female: f32,
    pub habit: Habit,
    pub seed: u32,
    pub laden: bool,
}

#[derive(Clone, Copy, Default)]
struct Foot {
    at: Vec3,
    yaw: f32,
    from: Vec3,
    from_yaw: f32,
    swing: Option<f32>,
}

#[derive(Clone, Copy)]
struct Reach {
    hand: Vec3,
    pole: Vec3,
    fingers: Vec3,
    palm: Vec3,
    curl: f32,
}

#[derive(Component)]
pub struct Motion {
    pub frame: Frame,
    last: Option<Vec3>,
    vel: Vec3,
    yaw: f32,
    turn: f32,
    phase: f32,
    going: bool,
    amp: f32,
    feet: [Foot; 2],
    t: f32,
    lean: f32,
    lean_to: f32,
    lean_till: f32,
    gaze: Vec2,
    gaze_to: Vec2,
    gaze_till: f32,
    habit_till: f32,
    at_ease: bool,
    sit: f32,
    squat: f32,
    busy: [f32; 2],
    held: [Reach; 2],
    drop: f32,
    count: u32,
    pub pose: [(Vec3, Quat); JOINTS],
}

fn basis(main: Vec3, side: Vec3) -> Quat {
    let m = main.normalize_or(Vec3::NEG_Y);
    let s = (side - m * side.dot(m)).normalize_or(m.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(m, s, m.cross(s)))
}

fn turned(bind: (Vec3, Vec3), now: (Vec3, Vec3)) -> Quat {
    basis(now.0, now.1) * basis(bind.0, bind.1).inverse()
}

fn two_bone(root: Vec3, to: Vec3, l1: f32, l2: f32, pole: Vec3) -> (Vec3, Vec3) {
    let d = to - root;
    let len = d.length().clamp((l1 - l2).abs() + 0.02 * l1, (l1 + l2) * 0.9995);
    let dir = d.normalize_or(Vec3::NEG_Y);
    let a = ((l1 * l1 + len * len - l2 * l2) / (2.0 * l1 * len)).clamp(-1.0, 1.0);
    let side = (pole - dir * pole.dot(dir)).normalize_or(dir.any_orthonormal_vector());
    (root + dir * (l1 * a) + side * (l1 * (1.0 - a * a).max(0.0).sqrt()), root + dir * len)
}

fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

fn ease(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt).exp()
}

impl Motion {
    pub fn new(frame: Frame) -> Motion {
        let rest = Reach { hand: Vec3::ZERO, pole: Vec3::Z, fingers: Vec3::NEG_Y, palm: Vec3::X, curl: 0.4 };
        let pose = std::array::from_fn(|j| (frame.at[j], Quat::IDENTITY));
        let t = (frame.seed % 977) as f32 * 0.37;
        Motion { frame, last: None, vel: Vec3::ZERO, yaw: 0.0, turn: 0.0, phase: 0.0, going: false, amp: 0.0, feet: default(), t, lean: 0.0, lean_to: 1.0, lean_till: t, gaze: Vec2::ZERO, gaze_to: Vec2::ZERO, gaze_till: t, habit_till: t, at_ease: false, sit: 0.0, squat: 0.0, busy: [0.0; 2], held: [rest; 2], drop: 0.0, count: 0, pose }
    }

    fn dice(&mut self) -> f32 {
        self.count = self.count.wrapping_add(1);
        let mut x = self.frame.seed ^ self.count.wrapping_mul(0x9E37_79B9);
        x = (x ^ (x >> 15)).wrapping_mul(0x2C1B_3C6D);
        ((x ^ (x >> 12)) & 0xFFFF) as f32 / 65536.0
    }

    fn trait_of(&self, k: u32) -> f32 {
        let mut x = self.frame.seed ^ k.wrapping_mul(0x85EB_CA6B);
        x = (x ^ (x >> 15)).wrapping_mul(0x2C1B_3C6D);
        ((x ^ (x >> 12)) & 0xFFFF) as f32 / 65536.0
    }

    fn home(&self, i: usize) -> (Vec3, f32) {
        let f = &self.frame;
        let sg = sign(i);
        let wide = f.at[joint(i, FOOT)].x.abs() * (0.95 + 0.5 * self.trait_of(3) + 0.35 * f.heavy);
        let lead = (self.trait_of(4) - 0.5) * 0.07 * f.h * sg;
        let out = 0.1 + 0.2 * self.trait_of(5 + i as u32);
        (Vec3::new(sg * wide, 0.0, f.at[joint(i, FOOT)].z + lead), -sg * out)
    }

    pub fn update(&mut self, place: &Transform, doing: &Doing, dt: f32, ground: &dyn Fn(Vec3) -> f32) {
        let f = self.frame.clone();
        let h = f.h;
        let pos = place.translation;
        let yaw = place.rotation.to_euler(EulerRot::YXZ).0;
        let fresh = self.last.is_none_or(|l| l.distance(pos) > 1.2);
        self.t += dt;
        if fresh {
            (self.vel, self.yaw, self.turn, self.going, self.amp) = (Vec3::ZERO, yaw, 0.0, false, 0.0);
            let spin = Quat::from_rotation_y(yaw);
            for i in 0..2 {
                let (home, out) = self.home(i);
                let at = pos + spin * home;
                self.feet[i] = Foot { at: at.with_y(ground(at)), yaw: yaw + out, ..default() };
            }
        } else if dt > 1e-5 {
            let v = (pos - self.last.unwrap()).with_y(0.0) / dt;
            self.vel += (v - self.vel) * ease(9.0, dt);
        }
        self.last = Some(pos);
        let rate = wrap(yaw - self.yaw) / dt.max(1e-4);
        self.turn += (rate.clamp(-3.0, 3.0) - self.turn) * ease(5.0, dt);
        self.yaw = yaw;
        let speed = self.vel.length();
        let still = matches!(doing.act, Act::Sit | Act::Lie | Act::Weed);
        self.going = !still && speed > if self.going { 0.1 } else { 0.2 };
        let leg = f.leg;
        let hip_h = f.at[joint(0, THIGH)].y;
        let froude = speed / (9.8 * leg).sqrt();
        let run = ramp(0.62, 0.8, froude);
        let stride = (leg * 2.0 * 0.8 * (froude / 0.45).max(0.12).powf(mix(0.55, 0.8, run)) * mix(1.0, 0.82, f.elder) * mix(1.0, 1.08, run)).max(0.1);
        let duty = mix(0.62 + 0.04 * f.elder, 0.37, run);
        let target = if self.going { (speed / (0.33 * (9.8 * leg).sqrt())).clamp(0.25, 1.0) } else { 0.0 };
        self.amp += (target - self.amp) * ease(7.0, dt);
        let amp = self.amp;
        self.tread(pos, yaw, dt, ground, stride, duty, speed);
        let back = Quat::from_rotation_y(-yaw);
        let tau = TAU * self.phase;
        let sit = {
            let want = if doing.act == Act::Sit { 1.0 } else { 0.0 };
            self.sit = if fresh { want } else { self.sit + (want - self.sit) * ease(4.0, dt) };
            self.sit
        };
        let low = match doing.act {
            Act::Weed => 1.0,
            Act::Play => ramp(0.2, 0.5, (self.t * 0.21).sin()),
            _ => 0.0,
        };
        self.squat = if fresh { low } else { self.squat + (low - self.squat) * ease(2.5, dt) };
        let squat = self.squat;
        self.idle(doing, dt);
        let calm = (1.0 - amp) * (1.0 - sit) * (1.0 - squat);
        let sway = if f.female > 0.5 { 1.35 } else { 1.0 } + 0.3 * f.heavy;
        let hop = if doing.act == Act::Play && !self.going { ramp(0.1, 0.4, -(self.t * 0.21).sin()) * (self.t * 8.0).sin().abs() } else { 0.0 };
        let shift = self.lean * calm;
        let list = -0.07 * sway * amp * (TAU * (self.phase - 0.24)).cos() + 0.12 * shift;
        let pelvis_yaw = -mix(0.1, 0.14, run) * amp * tau.cos() - 0.13 * shift;
        let bob = -h * amp * mix(0.011, 0.02, run) * (2.0 * TAU * (self.phase - mix(0.06, 0.02 + duty * 0.5, run))).cos();
        let mut hips = Vec3::new(-0.014 * h * sway * amp * (1.0 - 0.5 * run) * (TAU * (self.phase - 0.3)).cos() + 0.034 * h * shift, f.at[HIPS].y, f.at[HIPS].z);
        hips.y += bob - amp * h * mix(0.006, -0.004, run) - h * (0.004 + 0.007 * f.elder) - 0.005 * h * shift.abs() + hop * 0.07 * h;
        let seat = (0.47f32).min(hip_h * 0.98).max(0.3) + 0.045 * h;
        hips = hips.lerp(Vec3::new(0.0, seat, 0.07 * h), sit);
        hips = hips.lerp(Vec3::new(0.0, mix(0.2, 0.17, f.child) * h, 0.06 * h), squat);
        let lie = doing.act == Act::Lie;
        let run_lean = mix(0.03 * amp, 0.24, run) + 0.02 * (self.turn.abs());
        let stoop = 0.2 * f.elder;
        let q_hips = Quat::from_euler(EulerRot::YXZ, pelvis_yaw, -0.4 * run_lean + 0.12 * sit - 0.25 * squat, list);
        let breath = (self.t * mix(1.6, 3.6, run)).sin();
        let roll = -list * mix(0.95, 1.25, calm) - 0.1 * self.turn.clamp(-1.0, 1.0) * amp;
        let chest_yaw = mix(0.12, 0.2, run) * amp * tau.cos() + 0.1 * shift + 0.16 * self.gaze.x * (1.0 - amp);
        let bend = -run_lean - stoop - 0.1 * sit - 0.45 * squat - match doing.act { Act::Water | Act::Mow => 0.12, Act::Rake => 0.26, _ => 0.0 };
        let q_spine = Quat::from_euler(EulerRot::YXZ, mix(pelvis_yaw, chest_yaw, 0.4), bend * 0.5 + 0.03 * calm, list + roll * 0.6);
        let q_chest = Quat::from_euler(EulerRot::YXZ, chest_yaw, bend + 0.012 * breath + 0.05 * calm * (1.0 - f.elder) - 0.02, list * 0.2 + roll * 0.25);
        let nod = self.gaze.y;
        let q_head = Quat::from_euler(EulerRot::YXZ, self.gaze.x + 0.2 * self.turn.clamp(-1.0, 1.0) * amp, nod - 0.06 * f.elder + 0.016 * amp * (2.0 * tau).cos(), -0.06 * self.gaze.x - 0.07 * shift);
        let q_neck = q_chest.slerp(q_head, 0.45);
        self.put(HIPS, hips, q_hips);
        self.hang(SPINE, q_spine);
        self.hang(CHEST, q_chest);
        self.hang(NECK, q_neck * Quat::from_rotation_x(-0.12 * f.elder));
        self.hang(HEAD, q_head);
        let mut most: f32 = 0.0;
        let mut plan = [(Vec3::ZERO, Quat::IDENTITY, 0.0f32); 2];
        for i in 0..2 {
            plan[i] = self.sole(i, pos, back, yaw, duty, run, hop);
            let hip = hips + q_hips * (f.at[joint(i, THIGH)] - f.at[HIPS]);
            let chair = Vec3::new(sign(i) * (0.06 + 0.025 * self.trait_of(9)) * h, f.at[joint(i, FOOT)].y.max(hip.y - leg * 0.52), hip.z - (0.25 + 0.05 * sign(i) * self.trait_of(8)) * h);
            let (a, q, toe) = plan[i];
            plan[i] = (a.lerp(chair, sit), q.slerp(Quat::from_rotation_y(-sign(i) * 0.15), sit), toe * (1.0 - sit));
            if squat > 0.01 {
                let z = -0.01 - 0.05 * sign(i);
                let at = Vec3::new(sign(i) * 0.075 * h, f.at[joint(i, FOOT)].y + 0.03 * h * squat, z * h);
                plan[i] = (plan[i].0.lerp(at, squat), plan[i].1.slerp(Quat::from_rotation_y(-sign(i) * 0.3) * Quat::from_rotation_x(-0.35), squat), mix(plan[i].2, 0.35, squat));
            }
            if self.feet[i].swing.is_none() {
                let (l1, l2) = self.bones(i, THIGH, SHIN, FOOT);
                let d = plan[i].0 - hip;
                let flat = d.xz().length_squared();
                let reach = (l1 + l2) * 0.997;
                most = most.max(-d.y - (reach * reach - flat).max(0.0).sqrt());
            }
        }
        self.drop += (most.max(0.0) - self.drop) * if most > self.drop { ease(30.0, dt) } else { ease(mix(14.0, 18.0, run), dt) };
        if fresh {
            self.drop = most.max(0.0);
        }
        if !lie {
            for j in [HIPS, SPINE, CHEST, NECK, HEAD] {
                self.pose[j].0.y -= self.drop;
            }
        }
        for (i, (ankle, q, toe)) in plan.into_iter().enumerate() {
            let hip = self.spot(HIPS, joint(i, THIGH));
            let (l1, l2) = self.bones(i, THIGH, SHIN, FOOT);
            let (ankle, q, toe) = if lie { (hip + Vec3::new(sign(i) * 0.02 * h, -leg, 0.0), Quat::from_rotation_x(-0.5) * Quat::from_rotation_y(-sign(i) * 0.4), 0.0) } else { (ankle, q, toe) };
            let aim = q * FRONT;
            let pole = (aim.with_y(0.0).normalize_or(FRONT) * 0.6 + q_hips * FRONT * 0.6 + Vec3::X * sign(i) * (0.08 + 0.1 * f.heavy + 0.5 * squat + 0.25 * sit)).normalize();
            let (knee, ankle) = two_bone(hip, ankle, l1, l2, pole);
            let bind = |a: usize, b: usize| f.at[joint(i, b)] - f.at[joint(i, a)];
            let fwd = |d: Vec3| pole - d.normalize() * pole.dot(d.normalize());
            self.put(joint(i, THIGH), hip, turned((bind(THIGH, SHIN), FRONT), (knee - hip, fwd(knee - hip))));
            self.put(joint(i, SHIN), knee, turned((bind(SHIN, FOOT), FRONT), (ankle - knee, fwd(ankle - knee))));
            self.put(joint(i, FOOT), ankle, q);
            self.hang(joint(i, TOES), q * Quat::from_rotation_x(toe));
        }
        self.arms(doing, dt, fresh, q_chest, breath, run, amp);
    }

    fn bones(&self, i: usize, a: usize, b: usize, c: usize) -> (f32, f32) {
        let at = |p: usize| self.frame.at[joint(i, p)];
        (at(a).distance(at(b)), at(b).distance(at(c)))
    }

    fn put(&mut self, j: usize, p: Vec3, q: Quat) {
        self.pose[j] = (p, q);
    }

    fn spot(&self, from: usize, j: usize) -> Vec3 {
        let (p, q) = self.pose[from];
        p + q * (self.frame.at[j] - self.frame.at[from])
    }

    fn hang(&mut self, j: usize, q: Quat) {
        let p = self.spot(parent(j).unwrap(), j);
        self.pose[j] = (p, q);
    }

    fn tread(&mut self, pos: Vec3, yaw: f32, dt: f32, ground: &dyn Fn(Vec3) -> f32, stride: f32, duty: f32, speed: f32) {
        let f = &self.frame;
        let spin = Quat::from_rotation_y(yaw);
        let (way, leg) = (self.vel.normalize_or(spin * FRONT), f.leg);
        let lead = mix(0.5, 0.36, ramp(0.62, 0.8, speed / (9.8 * f.leg).sqrt()));
        if self.going {
            if self.amp < 0.05 && self.feet.iter().all(|f| f.swing.is_none()) {
                let ahead = [0, 1].map(|i: usize| (self.feet[i].at - pos).dot(way));
                self.phase = if ahead[0] < ahead[1] { duty } else { (duty + 0.5).fract() };
            }
            self.phase = (self.phase + speed * dt / stride).fract();
            for i in 0..2 {
                let ph = (self.phase + 0.5 * i as f32).fract();
                let (home, out) = self.home(i);
                let side = spin * Vec3::X * (home.x * mix(0.92, 0.45, ramp(0.5, 1.0, speed / 3.0)));
                if ph < duty {
                    if self.feet[i].swing.take().is_some() || self.feet[i].at.distance(pos) > stride.max(1.2 * leg) {
                        let at = pos + side + way * (stride * (duty - ph) - duty * stride * (1.0 - lead)) + spin * Vec3::Z * home.z * 0.3;
                        self.feet[i].at = at.with_y(ground(at));
                        self.feet[i].yaw = yaw + out * 0.45;
                    }
                } else {
                    let s = (ph - duty) / (1.0 - duty);
                    let foot = &mut self.feet[i];
                    if foot.swing.is_none() {
                        (foot.from, foot.from_yaw) = (foot.at, foot.yaw);
                    }
                    foot.swing = Some(s);
                    let to = pos + side + way * (stride * (1.0 - ph) + duty * stride * lead) + spin * Vec3::Z * home.z * 0.3;
                    let k = s * s * (3.0 - 2.0 * s);
                    let mut at = foot.from.lerp(to, k);
                    at.y = mix(foot.from.y, ground(to), ramp(0.0, 0.7, s));
                    foot.at = at;
                    foot.yaw = foot.from_yaw + wrap(yaw + out * 0.45 - foot.from_yaw) * k;
                }
            }
            return;
        }
        let mut errors = [0.0f32; 2];
        for i in 0..2 {
            let (home, out) = self.home(i);
            let to = pos + spin * home;
            let to = to.with_y(ground(to));
            let aim = yaw + out;
            let foot = &mut self.feet[i];
            if let Some(s) = foot.swing {
                let s = s + dt / 0.34;
                let k = s.min(1.0);
                let k = k * k * (3.0 - 2.0 * k);
                foot.at = foot.from.lerp(to, k);
                foot.yaw = foot.from_yaw + wrap(aim - foot.from_yaw) * k;
                foot.swing = (s < 1.0).then_some(s);
            }
            errors[i] = foot.at.with_y(0.0).distance(to.with_y(0.0)) / (0.12 * f.h) + wrap(aim - foot.yaw).abs() / 0.6;
        }
        let worst = if errors[0] > errors[1] { 0 } else { 1 };
        if errors[worst] > 1.0 && self.feet.iter().all(|f| f.swing.is_none()) {
            let foot = &mut self.feet[worst];
            (foot.from, foot.from_yaw, foot.swing) = (foot.at, foot.yaw, Some(0.0));
        }
    }

    fn sole(&self, i: usize, pos: Vec3, back: Quat, yaw: f32, duty: f32, run: f32, hop: f32) -> (Vec3, Quat, f32) {
        let f = &self.frame;
        let h = f.h;
        let foot = &self.feet[i];
        let ph = (self.phase + 0.5 * i as f32).fract();
        let (pitch, lift, toe) = match foot.swing {
            None if self.going => {
                let p = (ph / duty).clamp(0.0, 1.0);
                let up = 0.36 * self.amp * (1.0 - run) * ramp(0.16, 0.0, p);
                let off = -mix(0.62, 0.8, run) * (0.35 + 0.65 * self.amp) * ramp(0.5, 1.0, p).powf(1.3) * mix(1.0, 0.7, f.elder);
                (up + off, 0.0, -off)
            }
            None => {
                let free = (-self.lean * sign(i)).clamp(0.0, 1.0) * ramp(0.35, 0.7, self.trait_of(27)) * (1.0 - self.sit) * (1.0 - self.squat);
                (-0.3 * free, 0.0, 0.3 * free)
            }
            Some(s) => {
                let g = if self.going { 1.0 } else { 0.3 };
                let off = -mix(0.62, 0.8, run) * (0.35 + 0.65 * self.amp) * mix(1.0, 0.7, f.elder);
                let pitch = if s < 0.45 { mix(off * 1.15, 0.05, ramp(0.0, 0.45, s)) } else { mix(0.05, 0.36 * (1.0 - run), ramp(0.45, 0.95, s)) * self.amp.max(0.2) };
                (pitch * g, h * g * (mix(0.028, 0.19, run) * (1.0 - 0.4 * f.elder) + 0.012 * f.child) * bump(mix(0.42, 0.27, run), mix(0.3, 0.26, run), s) * ramp(1.0, 0.85, s) * ramp(0.0, 0.08, s), 0.35 * ramp(0.4, 0.0, s) * self.amp)
            }
        };
        let mut g = back * (foot.at - pos);
        g.y += hop * 0.07 * h;
        let q = Quat::from_rotation_y(wrap(foot.yaw - yaw));
        let tall = f.at[joint(i, FOOT)].y;
        let pivot = if pitch > 0.0 { 0.04 * h } else { -0.082 * h };
        let arm = Vec3::new(0.0, tall, -pivot);
        let ankle = g + q * (Vec3::Z * pivot + Quat::from_rotation_x(pitch) * arm) + Vec3::Y * lift;
        (ankle, q * Quat::from_rotation_x(pitch), toe + hop * -0.5)
    }

    fn idle(&mut self, doing: &Doing, dt: f32) {
        if self.t > self.lean_till {
            self.lean_to = if self.dice() < 0.14 { 0.0 } else { -self.lean_to.signum() * (0.6 + 0.4 * self.trait_of(2)) };
            self.lean_till = self.t + 4.0 + 9.0 * self.dice();
        }
        self.lean += (self.lean_to - self.lean) * ease(2.2, dt);
        let phone = self.holding_phone(doing);
        if self.t > self.gaze_till {
            let (a, b, c) = (self.dice(), self.dice(), self.dice());
            let wide = match doing.act {
                Act::Stand | Act::Play => 0.75,
                Act::Chat => 0.3,
                _ => 0.15,
            };
            self.gaze_to = Vec2::new((a * 2.0 - 1.0) * wide * if self.going { 0.5 } else { 1.0 }, (b - 0.55) * 0.16);
            if c < 0.35 {
                self.gaze_to = Vec2::new(0.0, -0.04);
            }
            self.gaze_till = self.t + 1.2 + 3.5 * self.dice();
        }
        let mut to = self.gaze_to + Vec2::new(doing.gaze, 0.0);
        match doing.act {
            Act::Weed => to = Vec2::new(to.x * 0.4, -0.75),
            Act::Water | Act::Rake => to = Vec2::new(to.x * 0.4, -0.5),
            Act::Mow => to = Vec2::new(to.x * 0.4, -0.3),
            Act::Watch | Act::Shoo => to = Vec2::new(doing.gaze, -0.22),
            Act::Chat => to.y += 0.05 * (self.t * 2.1).sin() * ramp(0.3, 0.9, (self.t * 0.6).sin()),
            _ => {}
        }
        if phone && !self.at_ease {
            to = Vec2::new(to.x * 0.12, -0.48);
        }
        self.gaze += (to - self.gaze) * ease(4.5, dt);
        if self.t > self.habit_till {
            self.at_ease = !self.at_ease && self.dice() < 0.5;
            self.habit_till = self.t + 10.0 + 25.0 * self.dice();
        }
    }

    fn carries(&self, doing: &Doing) -> bool {
        self.frame.laden && matches!(doing.act, Act::Stand | Act::Chat | Act::Phone | Act::Watch)
    }

    fn holding_phone(&self, doing: &Doing) -> bool {
        doing.act == Act::Phone || doing.act == Act::Stand && self.frame.habit == Habit::Phone && (!self.going || self.trait_of(11) < 0.4)
    }

    pub fn props(&self, doing: &Doing) -> [bool; PROPS] {
        [self.holding_phone(doing) && self.busy[1] > 0.5 && !self.at_ease, doing.act == Act::Water, self.frame.habit == Habit::Cane && !matches!(doing.act, Act::Sit | Act::Lie | Act::Weed | Act::Rake | Act::Mow), doing.act == Act::Rake, doing.act == Act::Mow, self.carries(doing)]
    }

    fn task(&self, i: usize, doing: &Doing) -> Option<Reach> {
        let f = &self.frame;
        let h = f.h;
        let sg = sign(i);
        let right = i == 1;
        let chest = self.pose[CHEST];
        let hips = self.pose[HIPS];
        let c = |x: f32, y: f32, z: f32| chest.0 + chest.1 * (Vec3::new(sg * x, y, z) * h);
        let b = |x: f32, y: f32, z: f32| hips.0 + hips.1 * (Vec3::new(sg * x, y, z) * h);
        let v = |x: f32, y: f32, z: f32| Vec3::new(sg * x, y, z);
        let t = self.t;
        let reach = |hand: Vec3, pole: Vec3, fingers: Vec3, palm: Vec3, curl: f32| Some(Reach { hand, pole, fingers, palm, curl });
        let wave = |rate: f32, k: f32| (t * rate + k + sg).sin();
        let (side, waist) = (f.side, f.waist);
        match doing.act {
            Act::Water if right => reach(c(0.06, -0.13, -0.19), v(0.6, -0.6, 0.6), v(0.0, -0.5, -0.8), v(-1.0, 0.0, 0.0), 1.15),
            Act::Weed => reach(c(0.05, -0.2, -0.25 + 0.02 * wave(3.0, 0.0)) + Vec3::Y * 0.015 * h * wave(2.2, 0.0), v(0.7, 0.2, 0.5), v(-0.2, -0.9, -0.4), v(-0.5, 0.0, 0.8), 0.8),
            Act::Rake => {
                let pull = 0.03 * wave(1.5, -sg);
                let top = chest.0 + chest.1 * (Vec3::new(0.02, 0.0, -0.13 - pull) * h);
                let pole = Quat::from_rotation_x(0.72) * Quat::from_rotation_z(-0.1) * Vec3::NEG_Y;
                if right { reach(top, v(0.8, -0.5, 0.4), v(-0.5, 0.2, -0.85), v(-0.3, -0.9, -0.1), 1.25) } else { reach(top + pole * 0.27 * h + Vec3::new(-0.045, 0.0, 0.02) * h, v(0.7, -0.3, 0.6), v(-0.75, -0.1, -0.6), v(0.1, 0.6, -0.7), 1.25) }
            }
            Act::Mow => reach(b(0.1, 0.02 + 0.004 * wave(9.0, 0.0), -0.2), v(0.7, -0.1, 0.7), v(-0.15, -0.45, -0.9), v(-0.1, -0.9, 0.4), 1.2),
            Act::Shoo => reach(c(0.15, 0.1 + 0.04 * wave(7.0, 0.0), -0.19), v(0.75, -0.8, 0.2), v(0.1, 0.9, -0.35 + 0.4 * wave(7.0, 1.2)), v(0.0, -0.2, -1.0), 0.15),
            Act::Chat => {
                let live = ramp(-0.1, 0.5, (t * 0.45 + sg).sin());
                (live > 0.02).then(|| reach(c(0.1 + 0.025 * wave(1.9, 0.5), -0.06 + 0.035 * wave(2.6, 0.0), -0.13 - 0.03 * wave(1.4, 2.0)), v(0.7, -0.8, 0.5), v(-0.4, 0.35 + 0.2 * wave(2.6, 0.7), -0.9), v(-0.6, 0.6, 0.3), 0.3).unwrap())
            }
            Act::Sit => reach(hips.0 + Vec3::new(sg * 0.062 * h, 0.06 * h, -0.17 * h), v(0.7, 0.0, 0.6), v(-0.15, -0.1, -1.0), v(-0.1, -1.0, 0.0), 0.35),
            Act::Lie => None,
            Act::Play if self.squat > 0.3 => reach(c(0.06, -0.16, -0.22 + 0.03 * wave(2.0, 0.0)), v(0.7, 0.0, 0.5), v(-0.2, -0.7, -0.6), v(-0.6, -0.2, 0.6), 0.6),
            Act::Watch if right => reach(b(waist + 0.012, 0.075, 0.0), v(0.8, 0.0, 0.5), v(-0.5, -0.35, -0.8), v(-0.9, 0.0, 0.3), 0.5),
            _ => {
                if self.holding_phone(doing) && !self.at_ease {
                    if right {
                        return reach(c(0.035, -0.035, -0.17), v(0.45, -0.95, 0.35), v(-0.45, 0.75, -0.35), v(-0.1, 0.5, 0.85), 0.85);
                    }
                    if self.trait_of(12) < 0.4 {
                        return reach(c(-0.005, -0.06, -0.16), v(0.45, -0.95, 0.35), v(-0.6, 0.5, -0.35), v(-0.1, 0.6, 0.75), 0.6);
                    }
                }
                let hands_in = f.habit == Habit::Pockets || f.habit == Habit::Phone && self.trait_of(13) < 0.5;
                let one = self.trait_of(14) < 0.45 && right;
                if self.at_ease && f.habit != Habit::Cane || right && self.carries(doing) {
                    return None;
                }
                match f.habit {
                    _ if hands_in && !one && (!self.going || self.trait_of(15) < 0.35) => reach(b(side - 0.034, 0.006, -0.006), v(0.75, 0.1, 0.8), v(-0.1, -0.99, -0.12), v(-1.0, 0.0, 0.2), 0.3),
                    Habit::Cane if right => {
                        let swing = if self.going { (TAU * self.phase).cos() * 0.1 * self.amp } else { 0.0 };
                        reach(hips.0 + Vec3::new((side + 0.05) * h, (-0.03 - 0.4 * swing.abs()) * h, (-0.07 - swing) * h), v(0.5, 0.0, 0.9), v(-0.1, -0.55, -0.8), v(-0.15, -0.8, 0.55), 1.3)
                    }
                    _ if self.going => None,
                    Habit::Crossed => {
                        let out = 0.095 + 0.02 * f.heavy;
                        if right { reach(c(-0.07, -0.012, -out - 0.018), v(0.7, -0.8, -0.1), v(-0.95, 0.2, 0.25), v(0.1, -0.2, 1.0), 0.8) } else { reach(c(-0.055, -0.03, -out - 0.042), v(0.7, -0.8, -0.1), v(-0.95, -0.12, 0.2), v(0.1, 0.2, 1.0), 0.9) }
                    }
                    Habit::Akimbo => reach(b(waist + 0.012, 0.075, 0.0), v(0.8, 0.0, 0.5), v(-0.45, -0.35, -0.85), v(-0.9, 0.0, 0.3), 0.5),
                    Habit::Clasped => reach(b(0.022, 0.005 + if right { 0.014 } else { 0.0 }, -0.095 - 0.03 * f.heavy - if right { 0.016 } else { 0.0 }), v(0.8, -0.2, 0.6), v(-0.6, -0.78, 0.0), v(-0.1, 0.1, 1.0), 0.8),
                    Habit::Elbow if right => reach(b(-0.07, 0.125, -0.108 - 0.03 * f.heavy), v(0.7, -0.5, 0.6), v(-1.0, 0.05, 0.15), v(-0.1, 0.0, 1.0), 0.9),
                    Habit::Behind => reach(b(-0.008, 0.035, 0.1 + 0.02 * f.heavy), v(0.8, 0.0, 0.5), v(-0.95, -0.25, 0.1), v(0.0, -0.3, 1.0), 0.6),
                    _ => None,
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn arms(&mut self, doing: &Doing, dt: f32, fresh: bool, q_chest: Quat, breath: f32, run: f32, amp: f32) {
        let f = self.frame.clone();
        let h = f.h;
        let tau = TAU * self.phase;
        for i in 0..2 {
            let sg = sign(i);
            let spread = ARM_SPREAD;
            let d = Vec3::new(sg * spread.sin(), -spread.cos(), 0.0);
            let raise = (0.02 * breath + 0.12 * run * amp + 0.5 * self.busy[i] * ramp(-0.06 * h, 0.1 * h, self.held[i].hand.y - self.pose[CHEST].0.y - 0.1 * h)) * sg;
            self.hang(joint(i, CLAV), q_chest * Quat::from_rotation_z(raise * 0.6));
            let shoulder = self.spot(joint(i, CLAV), joint(i, UPPER));
            let (l1, l2) = self.bones(i, UPPER, FORE, HAND);
            let laden = i == 1 && self.carries(doing);
            let beat = if i == 1 { tau.cos() } else { -tau.cos() };
            let zest = mix(0.75, 1.25, self.trait_of(21)) * mix(1.0, 0.6, f.elder) * if laden { 0.12 } else { 1.0 };
            let swing = mix(0.36, 0.75, run) * amp * zest * beat + 0.05 - 0.25 * run * amp - 0.03 * sg * (self.trait_of(22) - 0.5);
            let flex = 0.16 + 0.1 * self.trait_of(23 + i as u32) + (0.12 + 0.22 * beat.max(0.0)) * amp + 1.35 * run * amp + 0.03 * (self.t * 0.6 + sg).sin() + 0.1 * f.child;
            let clear = ((f.side * h + 0.034 * h - shoulder.x.abs().min(0.2 * h)) / (0.29 * h)).clamp(0.06, 0.42) + if laden { 0.13 } else { 0.0 } + 0.07 * f.child * (0.4 + amp);
            let q_arm = Quat::from_rotation_y(self.pose[CHEST].1.to_euler(EulerRot::YXZ).0 * 0.4) * Quat::from_rotation_x(q_chest.to_euler(EulerRot::YXZ).1 * 0.45);
            let dir = q_arm * Quat::from_rotation_x(swing) * Vec3::new(sg * clear.sin(), -clear.cos(), 0.0);
            let elbow = shoulder + dir * l1;
            let low = q_arm * Quat::from_rotation_x(swing + flex) * Vec3::new(sg * (clear * 0.45 - 0.12 * run).sin(), -1.0, 0.0).normalize();
            let hand = elbow + low * l2;
            let hang = Reach { hand, pole: elbow - (shoulder + hand) * 0.5, fingers: if laden { Vec3::NEG_Y } else { low + q_arm * Vec3::new(0.0, -0.1, -0.12) }, palm: q_arm * Vec3::new(-sg * 0.65, 0.0, 0.75), curl: mix(0.85, 1.15, run).max(if laden { 1.3 } else { 0.0 }) };
            let task = self.task(i, doing).filter(|_| !laden);
            let want = if task.is_some() { 1.0 } else { 0.0 };
            if let Some(t) = task {
                let held = &mut self.held[i];
                let k = if fresh || self.busy[i] < 0.02 { 1.0 } else { ease(8.0, dt) };
                let lerp = |a: Vec3, b: Vec3| a.lerp(b, k);
                *held = Reach { hand: lerp(held.hand, t.hand), pole: lerp(held.pole, t.pole), fingers: lerp(held.fingers, t.fingers), palm: lerp(held.palm, t.palm), curl: mix(held.curl, t.curl, k) };
            }
            self.busy[i] = if fresh { want } else { self.busy[i] + (want - self.busy[i]).clamp(-2.6 * dt, 2.6 * dt) };
            let k = ramp(0.0, 1.0, self.busy[i]);
            let held = self.held[i];
            let hand = hang.hand.lerp(held.hand, k);
            let pole = hang.pole.normalize_or(Vec3::Z).lerp(held.pole.normalize_or(Vec3::Z), k);
            let (elbow, hand) = two_bone(shoulder, hand, l1, l2, pole);
            let (u, w) = (elbow - shoulder, hand - elbow);
            let bow = w - u.normalize() * w.dot(u.normalize());
            let flexing = if bow.length() > 0.02 * h { bow } else { -pole };
            self.put(joint(i, UPPER), shoulder, turned((d, FRONT), (u, flexing)));
            let wn = w.normalize();
            let along = u.normalize() - wn * u.normalize().dot(wn);
            let q_fore = turned((d, FRONT), (w, if along.length() > 0.02 { -along } else { flexing }));
            let palm0 = Vec3::new(-sg, 0.0, 0.0);
            let palm_bind = palm0 - d * palm0.dot(d);
            let fingers = hang.fingers.normalize().lerp(held.fingers.normalize(), k);
            let palm = hang.palm.normalize().lerp(held.palm.normalize(), k);
            let q_hand = turned((d, palm_bind), (fingers, palm));
            let rel = q_fore.inverse() * q_hand;
            let twist = Quat::from_xyzw(d.x * rel.xyz().dot(d), d.y * rel.xyz().dot(d), d.z * rel.xyz().dot(d), rel.w).normalize();
            self.put(joint(i, FORE), elbow, q_fore * Quat::IDENTITY.slerp(twist, 0.55));
            self.put(joint(i, HAND), hand, q_hand);
            let curl = mix(hang.curl, held.curl, k);
            let axis = d.cross(palm_bind).normalize();
            let q1 = q_hand * Quat::from_axis_angle(axis, curl * 0.8);
            self.hang(joint(i, FINGERS), q1);
            self.hang(joint(i, TIPS), q1 * Quat::from_axis_angle(axis, curl * 1.0));
        }
    }

    #[cfg(test)]
    pub fn planted(&self, i: usize) -> Option<Vec3> {
        self.feet[i].swing.is_none().then_some(self.feet[i].at)
    }

    pub fn local(&self, j: usize) -> Transform {
        let (p, q) = self.pose[j];
        match parent(j) {
            None => Transform::from_translation(p).with_rotation(q),
            Some(k) => {
                let (pp, pq) = self.pose[k];
                let back = pq.inverse();
                Transform::from_translation(back * (p - pp)).with_rotation(back * q)
            }
        }
    }
}

pub fn holds() -> [Quat; PROPS] {
    let d = Vec3::new(ARM_SPREAD.sin(), -ARM_SPREAD.cos(), 0.0);
    let palm = Vec3::new(d.y, -d.x, 0.0);
    let hand = |fingers: Vec3, palm_now: Vec3| turned((d, palm), (fingers, palm_now)).inverse();
    let face = Vec3::new(-0.1, 0.5, 0.85).normalize();
    let up = (Vec3::Y - face * face.y).normalize();
    [
        hand(Vec3::new(-0.45, 0.75, -0.35), face) * Quat::from_mat3(&Mat3::from_cols(up.cross(face), up, face)),
        hand(Vec3::new(0.0, -0.5, -0.8), Vec3::NEG_X),
        hand(Vec3::new(-0.1, -0.55, -0.8), Vec3::new(-0.15, -0.8, 0.55)),
        hand(Vec3::new(-0.5, 0.2, -0.85), Vec3::new(-0.3, -0.9, -0.1)) * Quat::from_rotation_x(0.72) * Quat::from_rotation_z(-0.1),
        Quat::IDENTITY,
        hand(Vec3::NEG_Y, Vec3::new(-0.65, 0.0, 0.75)),
    ]
}
