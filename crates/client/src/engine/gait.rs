use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::prelude::*;

use super::anim::LocoState;
use super::chain::{Chain, Lag, Spring, TAIL};
use crate::creature::limb::{Reach, LEG_BONES};

pub const G: f32 = 9.81;

pub const LF: usize = 0;
pub const RF: usize = 1;
pub const LH: usize = 2;
pub const RH: usize = 3;

const FLAT: Vec3 = Vec3::new(1.0, 0.0, 1.0);
const HEEL_MAX: f32 = 1.15;
const REACH: f32 = 0.965;
const BELLY_SHARE: f32 = 0.45;
const SWEEP: f32 = 0.35;
const TILT_RATE: f32 = 22.0;
const EASY: f32 = 0.02;
const AHEAD: [f32; 2] = [0.5, 0.41];

fn behind(l: &Reach, high: f32, wide: f32) -> f32 {
    (0..=8)
        .map(|k| {
            let h = l.heel(HEEL_MAX * k as f32 / 8.0);
            ((REACH * l.full()).powi(2) - (high - h.y).powi(2) - wide * wide).max(0.0).sqrt() - h.z
        })
        .fold(f32::MIN, f32::max)
}

fn ahead(l: &Reach, high: f32, wide: f32) -> f32 {
    let h = l.heel(0.0);
    ((REACH * l.full()).powi(2) - (high - h.y).powi(2) - wide * wide).max(0.0).sqrt() + h.z
}

fn spare(l: &Reach) -> f32 {
    let off = l.ball * FLAT + l.heel(0.0) - l.hip;
    ((0.97 * l.full()).powi(2) - off.xz().length_squared()).max(0.0).sqrt() + off.y
}

#[derive(Clone, Copy, Debug)]
pub struct Skeleton {
    pub legs: [Reach; 4],
    pub body_len: f32,
    pub trunk: [[f32; 4]; 6],
    pub neck: Vec3,
    pub head: Vec3,
    pub nose: Vec3,
    pub tail: [Vec3; TAIL + 1],
}

impl Skeleton {
    pub fn hip_h(&self) -> f32 {
        0.5 * (self.legs[LF].hip.y + self.legs[LH].hip.y)
    }

    pub fn scaled(&self, k: f32) -> Skeleton {
        let mut s = *self;
        s.legs = s.legs.map(|l| l.scaled(k));
        s.body_len *= k;
        s.trunk = s.trunk.map(|t| t.map(|v| v * k));
        for v in [&mut s.neck, &mut s.head, &mut s.nose] {
            *v *= k;
        }
        s.tail = s.tail.map(|t| t * k);
        s
    }

    pub fn trunk_at(&self, z: f32) -> Option<[f32; 3]> {
        let i = self.trunk.windows(2).position(|w| (w[0][0]..=w[1][0]).contains(&z))?;
        let (a, b) = (self.trunk[i], self.trunk[i + 1]);
        let t = (z - a[0]) / (b[0] - a[0]).max(1e-4);
        Some([1, 2, 3].map(|k| a[k] + (b[k] - a[k]) * t))
    }

    pub fn depth(&self, p: Vec3) -> f32 {
        self.trunk_at(p.z).map_or(9.0, |[y, rx, ry]| (p.x / rx).powi(2) + ((p.y - y) / ry).powi(2))
    }

    pub fn belly(&self) -> f32 {
        self.trunk.iter().map(|t| t[1] - t[3]).fold(f32::MAX, f32::min)
    }

    fn widest(&self, front: bool) -> f32 {
        let n = self.trunk.len() / 2;
        let half = if front { &self.trunk[..n] } else { &self.trunk[n..] };
        half.iter().map(|t| t[2]).fold(0.0, f32::max)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    Ground,
    Plank { half_width: f32, across: Vec3 },
    Wall { dist: f32 },
    Pipe { dist: f32, radius: f32 },
}

impl Surface {
    fn height_at(self, x: f32) -> f32 {
        match self {
            Surface::Pipe { radius, .. } => {
                let x = x.abs().min(radius * 0.999);
                -(radius - (radius * radius - x * x).sqrt())
            }
            _ => 0.0,
        }
    }
    fn roll_at(self, x: f32) -> f32 {
        match self {
            Surface::Pipe { radius, .. } => -(x / radius).clamp(-0.95, 0.95).asin(),
            _ => 0.0,
        }
    }
    fn dist(self) -> f32 {
        match self {
            Surface::Wall { dist } | Surface::Pipe { dist, .. } => dist,
            _ => 0.2,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GaitParams {
    pub length: f32,
    pub walk_ms: f32,
    pub run_ms: f32,
    pub heavy: f32,
    pub power: f32,
    pub take_off_ms: f32,
    pub beat: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycle {
    pub freq: f32,
    pub duty: f32,
    pub drop: f32,
    pub reach: f32,
    pub share: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Walk,
    Trot,
    Gallop,
    Sneak,
    Balance,
    Climb,
    Swim,
}

pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl GaitParams {
    pub fn from_traits(t: &sim::motion::Traits) -> GaitParams {
        GaitParams {
            length: t.length_m(),
            walk_ms: t.walk_ms,
            run_ms: t.run_ms,
            heavy: (t.girth_mult - 1.0).max(0.0),
            power: t.lean.max(0.01).sqrt() * t.vigor,
            take_off_ms: t.take_off_ms,
            beat: 4.44 * t.mass_kg.max(0.05).powf(-0.16),
        }
    }

    fn girdle(kind: Kind) -> [f32; 2] {
        match kind {
            Kind::Gallop => [0.2, 0.18],
            _ => [0.15, 0.1],
        }
    }

    fn room(&self, sk: &Skeleton, end: usize, kind: Kind, drop: f32, steep: f32) -> [f32; 2] {
        let l = &sk.legs[2 * end];
        let g = Self::girdle(kind)[end] * sk.hip_h();
        let wide = self.stance(sk, 2 * end).abs() - l.hip.x.abs();
        let high = l.hip.y - drop + 0.2 * steep * l.hip.y;
        [ahead(l, high, wide) + g, behind(l, high, wide) + g]
    }

    fn travel(&self, sk: &Skeleton, end: usize, kind: Kind, drop: f32, steep: f32) -> f32 {
        self.room(sk, end, kind, drop, steep).iter().sum()
    }

    fn stance(&self, sk: &Skeleton, idx: usize) -> f32 {
        let own = sk.legs[idx].ball.x;
        let wide = (0.8 * sk.widest(idx < 2)).clamp(own.abs(), own.abs() + 0.3 * sk.hip_h());
        own.signum() * mix(own.abs(), wide, (self.heavy / 0.2).clamp(0.0, 1.0))
    }

    fn deepest(sk: &Skeleton) -> f32 {
        let hip = sk.hip_h();
        let spare = sk.legs.iter().map(spare).fold(f32::MAX, f32::min);
        (sk.belly() - BELLY_SHARE * hip).clamp(-0.8 * spare, 0.14 * hip)
    }

    pub fn cycle(&self, sk: &Skeleton, speed: f32, kind: Kind, steep: f32) -> Cycle {
        let v = speed.max(0.02);
        let (stride, duty, room, quickest) = match kind {
            Kind::Walk => (self.length * (0.42 + 0.44 * (v / self.walk_ms).min(1.25)), 0.66 - 0.05 * (v / self.walk_ms).min(1.2), 1.0, 1.1 * self.beat),
            Kind::Trot => (self.length * (0.86 + 0.2 * (v / self.walk_ms - 1.2).clamp(0.0, 1.2)), 0.5 - 0.04 * (v / self.walk_ms - 1.2).clamp(0.0, 1.2), 1.0, 1.25 * self.beat),
            Kind::Gallop => (v / (self.beat * mix(0.95, 1.07, smooth(0.5, 1.0, v / self.run_ms))), mix(0.34, 0.29, smooth(0.5, 1.0, v / self.run_ms)), 1.0, 1.7 * self.beat),
            Kind::Sneak => (self.length * 0.64, 0.8, 1.0, 3.0 * self.beat),
            Kind::Balance => (self.length * (0.45 + 0.2 * (v / self.walk_ms).min(1.0)), 0.76, 0.7, 2.0 * self.beat),
            Kind::Climb => (self.length * 0.5, 0.75, 1.0, 2.0 * self.beat),
            Kind::Swim => (0.6 * self.length, 0.5, 0.0, 2.2),
        };
        let mut freq = (v / stride).clamp(0.5, quickest.max(1.0));
        if kind == Kind::Swim {
            return Cycle { freq: freq.max(1.5), duty, drop: 0.0, reach: 0.25 * sk.hip_h(), share: AHEAD };
        }
        let deepest = Self::deepest(sk) * room;
        let both = |drop: f32| (0..2).map(|e| self.travel(sk, e, kind, drop, steep)).fold(f32::MAX, f32::min);
        let most = both(deepest);
        let mut duty = duty;
        if duty * v / freq > most {
            freq = (duty * v / most).min(quickest);
            duty = duty.min(most * freq / v);
        }
        let need = duty * v / freq;
        let drop = (0..=8).map(|k| deepest * if deepest < 0.0 { 1.0 } else { k as f32 / 8.0 }).find(|d| both(*d) >= need).unwrap_or(deepest);
        let share = [0, 1].map(|e| {
            let [ahead, behind] = self.room(sk, e, kind, drop, steep);
            let l = &sk.legs[2 * e];
            let stand = l.ball.z - l.hip.z;
            let land = match (kind, e) {
                (Kind::Gallop, 1) => (0.97 * behind - need).min(-0.08 * l.hip.y).max(-ahead),
                _ => (stand - AHEAD[e] * need).clamp(-ahead, (behind - need).max(-ahead)),
            };
            (stand - land) / need.max(1e-3)
        });
        Cycle { freq, duty, drop, reach: need, share }
    }

    fn most(&self, sk: &Skeleton, kind: Kind, duty: f32, freq: f32) -> f32 {
        (0..2).map(|e| self.travel(sk, e, kind, Self::deepest(sk), 0.0)).fold(f32::MAX, f32::min) * freq / duty
    }

    fn bands(&self, sk: &Skeleton) -> (f32, f32) {
        let walk = (1.21 * self.walk_ms).min(self.most(sk, Kind::Walk, 0.58, 1.1 * self.beat));
        let trot = (2.15 * self.walk_ms).min(0.82 * self.run_ms).max(1.6 * self.walk_ms);
        (walk, trot.min(self.most(sk, Kind::Trot, 0.4, 1.25 * self.beat)).max(walk))
    }

    pub fn jump_crouch(&self, sk: &Skeleton) -> f32 {
        Self::deepest(sk).max(0.06 * sk.hip_h())
    }

    pub fn landing(&self, sk: &Skeleton, fall: f32) -> (f32, f32, f32) {
        let freq = 3.6 * self.power.max(0.4).sqrt() / (1.0 + self.heavy);
        let peak = (fall.max(0.0) * 0.25 / (TAU * freq)).min(Self::deepest(sk).max(0.05 * sk.hip_h()) * 1.1);
        (peak, freq, 0.7)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LegPose {
    pub root: Vec3,
    pub bones: [Quat; LEG_BONES as usize],
    pub paw: Vec3,
    pub planted: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub frame_origin: Vec3,
    pub frame_pitch: f32,
    pub body_pos: Vec3,
    pub body_rot: Quat,
    pub legs: [LegPose; 4],
    pub spine: Vec3,
    pub breath: f32,
    pub head: Vec3,
    pub ears: [f32; 2],
    pub tail: [Vec2; TAIL],
    pub kind: Kind,
    pub cycle: Cycle,
    pub beats: [f32; 4],
}

impl Pose {
    pub fn body_in_root(&self) -> (Vec3, Quat) {
        let f = Quat::from_rotation_x(self.frame_pitch);
        (self.frame_origin + f * self.body_pos, f * self.body_rot)
    }
}

#[derive(Clone, Copy, Debug)]
struct Foot {
    planted: bool,
    pos: Vec3,
    n: Vec3,
    yaw: f32,
    from: Vec3,
    to: Vec3,
    to_n: Vec3,
    t: f32,
    span: f32,
    hurry: f32,
    beat: f32,
    lift: f32,
    load: f32,
    tilt: f32,
    swivel: f32,
}

struct Frame {
    o: Vec3,
    q: Quat,
}

impl Frame {
    fn out(&self, p: Vec3) -> Vec3 {
        self.o + self.q * p
    }
    fn local(&self, p: Vec3) -> Vec3 {
        self.q.inverse() * (p - self.o)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vault {
    pub from: Vec3,
    pub to: Vec3,
    pub t: f32,
    pub wall: bool,
}

pub struct Input<'a> {
    pub state: LocoState,
    pub at: Vec3,
    pub yaw: f32,
    pub vel: Vec3,
    pub look: f32,
    pub surface: Surface,
    pub progress: f32,
    pub water: Option<f32>,
    pub vault: Option<Vault>,
    pub dt: f32,
    pub t: f32,
    pub ground: &'a dyn Fn(Vec3) -> f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Stand,
    Sniff,
    Sit,
    Scratch,
    Shake,
    Paw,
}

#[derive(Clone, Copy, Debug)]
struct Plan {
    pos: Vec3,
    rot: Quat,
    feet: [(Vec3, Quat, bool); 4],
}

#[derive(Clone, Copy, Debug)]
pub struct Audit {
    pub belly: f32,
    pub inside: u32,
    pub reach: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct Motion {
    pub sk: Skeleton,
    pub gp: GaitParams,
    seed: f32,
    phase: f32,
    feet: [Foot; 4],
    started: bool,
    kind: Kind,
    moving: bool,
    state: LocoState,
    state_t: f32,
    at: Vec3,
    yaw: f32,
    vel: Vec3,
    speed: f32,
    rise: f32,
    turned: Spring,
    push: Spring,
    beat: Spring,
    duty: Spring,
    go: Spring,
    trot: Spring,
    gallop: Spring,
    drop: Spring,
    crouch: Spring,
    amp: Spring,
    ends: [Spring; 2],
    press: [Spring; 2],
    lack: [Spring; 3],
    incline: Spring,
    tilt: Spring,
    lean: Spring,
    pitch: Spring,
    sway: Spring,
    frame: [Spring; 4],
    frame_o: Vec3,
    frame_p: f32,
    sq: f32,
    sqv: f32,
    fall: f32,
    wet: f32,
    air_from: [Vec3; 4],
    hips: [Vec3; 4],
    bare: [[f32; 2]; 4],
    off_pos: Vec3,
    off_rot: Quat,
    spine: [Spring; 3],
    beatwise: Vec3,
    head: [Spring; 3],
    glance: Vec2,
    sniff: Spring,
    slink: Spring,
    act: Act,
    act_t: f32,
    act_until: f32,
    acts: u32,
    sit: Spring,
    chain: Chain,
    ear: [Lag; 2],
    pub last: Option<Pose>,
    pub audit: Audit,
}

fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

fn noise(n: f32, salt: f32) -> f32 {
    ((n.floor() * 12.9898 + salt * 78.233).sin() * 43758.547).rem_euclid(1.0)
}

fn bump(t: f32, a: f32, b: f32) -> f32 {
    smooth(0.0, a, t) * (1.0 - smooth(b, 1.0, t))
}

impl Motion {
    pub fn new(sk: Skeleton, gp: GaitParams, seed: u32) -> Motion {
        let foot = Foot { planted: true, pos: Vec3::ZERO, n: Vec3::Y, yaw: 0.0, from: Vec3::ZERO, to: Vec3::ZERO, to_n: Vec3::Y, t: 0.0, span: 1.0, hurry: 0.0, beat: 0.0, lift: 0.0, load: 1.0, tilt: 0.0, swivel: 0.0 };
        let s = Spring::default();
        Motion {
            sk,
            gp,
            seed: seed as f32 * 0.37,
            phase: 0.0,
            feet: [foot; 4],
            started: false,
            kind: Kind::Walk,
            moving: false,
            state: LocoState::Idle,
            state_t: 0.0,
            at: Vec3::ZERO,
            yaw: 0.0,
            vel: Vec3::ZERO,
            speed: 0.0,
            rise: 0.0,
            turned: s,
            push: s,
            beat: Spring { x: 2.0, v: 0.0 },
            duty: Spring { x: 0.62, v: 0.0 },
            go: s,
            trot: s,
            gallop: s,
            drop: s,
            crouch: s,
            amp: s,
            ends: [s; 2],
            press: [s; 2],
            lack: [s; 3],
            incline: s,
            tilt: s,
            lean: s,
            pitch: s,
            sway: s,
            frame: [s; 4],
            frame_o: Vec3::ZERO,
            frame_p: 0.0,
            sq: 0.0,
            sqv: 0.0,
            fall: 0.0,
            wet: 0.0,
            air_from: [Vec3::ZERO; 4],
            hips: sk.legs.map(|l| l.hip),
            bare: sk.legs.map(|l| {
                let bind = l.solve(Vec3::ZERO, l.ball * FLAT, Quat::IDENTITY, 1.0, 0.0, 0.0, 0.0);
                [bind.knee, bind.ankle].map(|p| (sk.depth(p) - 0.05).min(1.0))
            }),
            off_pos: Vec3::ZERO,
            off_rot: Quat::IDENTITY,
            spine: [s; 3],
            beatwise: Vec3::ZERO,
            head: [s; 3],
            glance: Vec2::ZERO,
            sniff: s,
            slink: s,
            act: Act::Stand,
            act_t: 0.0,
            act_until: 1.0 + 1.5 * noise(1.0, seed as f32),
            acts: 0,
            sit: s,
            chain: Chain::new(&sk.tail),
            ear: [Lag::default(); 2],
            last: None,
            audit: Audit { belly: 0.0, inside: 0, reach: [0.0; 4] },
        }
    }

    fn offsets(trot: f32, gallop: f32) -> [f32; 4] {
        let t = trot.max(gallop);
        [mix(0.75, 0.5, t), mix(0.25, 0.0, t) + 0.37 * gallop, 0.0, 0.5 + 0.37 * gallop]
    }

    fn home_x(&self, idx: usize, i: &Input) -> f32 {
        let hip = self.sk.legs[idx].ball.x;
        match i.surface {
            Surface::Plank { half_width, .. } => hip.signum() * hip.abs().min(0.35 * half_width),
            Surface::Wall { .. } if i.state == LocoState::Climb => hip + 0.35 * hip.signum() * self.sk.hip_h(),
            Surface::Pipe { radius, .. } if i.state == LocoState::Climb => hip.signum() * hip.abs().min(0.8 * radius),
            _ => self.gp.stance(&self.sk, idx) * mix(1.0, 0.92, self.gallop.x.clamp(0.0, 1.0)),
        }
    }

    pub fn update(&mut self, i: &Input) -> Pose {
        let dt = i.dt.clamp(1e-4, 0.1);
        let k = |rate: f32| 1.0 - (-rate * dt).exp();
        let moved = i.at - self.at;
        let aloft = i.state == LocoState::Airborne;
        let climbing = i.state == LocoState::Climb;
        if !self.started || moved.length() > 1.5 {
            self.started = true;
            self.settle(i);
        } else {
            self.rise += ((moved.y / dt).clamp(-2.5, 2.5) - self.rise) * k(10.0);
            for e in self.ends.iter_mut().filter(|_| !aloft && !climbing) {
                e.x -= moved.y - self.rise * dt;
            }
        }
        let turned = self.turned.to(wrap(i.yaw - self.yaw) / dt, 70.0, dt);
        let turn = Quat::from_rotation_y(i.yaw);
        let ahead = turn * Vec3::NEG_Z;
        let gain = if aloft || climbing { 0.0 } else { ((i.vel - self.vel) / dt * FLAT).dot(ahead) };
        self.push.to((gain / G).clamp(-2.0, 2.0), 22.0, dt);
        (self.at, self.yaw, self.vel) = (i.at, i.yaw, i.vel);
        let was = self.state == LocoState::Airborne;
        if i.state != self.state {
            self.state_t = 0.0;
            self.state = i.state;
        }
        self.state_t += dt;
        let hung = climbing || i.vault.is_some_and(|v| v.wall);
        let (fo, fp) = match (hung, i.vault) {
            (true, Some(v)) => {
                let rest = |a: f32, b: f32| 1.0 - smooth(a, b, v.t);
                (Vec3::new(0.0, self.climb_origin() * rest(0.0, 0.62), -i.surface.dist() * rest(0.2, 1.0)), FRAC_PI_2 * rest(0.3, 0.95))
            }
            (true, None) => (Vec3::new(0.0, self.climb_origin(), -i.surface.dist()), FRAC_PI_2),
            _ => (Vec3::ZERO, 0.0),
        };
        let ease = if i.vault.is_some() { 45.0 } else { 9.0 };
        let [x, y, z, p] = &mut self.frame;
        self.frame_o = Vec3::new(x.to(fo.x, ease, dt), y.to(fo.y, ease, dt), z.to(fo.z, ease, dt));
        self.frame_p = p.to(fp, ease, dt);
        if (fo - self.frame_o).length() < 1e-4 && (fp - self.frame_p).abs() < 1e-4 {
            (self.frame_o, self.frame_p) = (fo, fp);
        }
        let f = Frame { o: i.at + turn * self.frame_o, q: turn * Quat::from_rotation_x(self.frame_p) };
        if aloft && !was {
            self.air_from = self.feet.map(|l| f.local(l.pos));
        }
        if was && !aloft {
            self.land(&f, i);
        }
        let (_, freq, zeta) = self.gp.landing(&self.sk, 0.0);
        let w = TAU * freq;
        self.sqv += (-w * w * self.sq - 2.0 * zeta * w * self.sqv) * dt;
        self.sq += self.sqv * dt;
        self.perform(i, dt);
        let plan = match () {
            _ if aloft => self.air(i, &f, dt),
            _ if i.state == LocoState::Swim => self.swim(i, &f, turned, dt),
            _ => self.ground(i, &f, turned, dt),
        };
        if let Some(last) = self.last.filter(|_| was != aloft) {
            self.off_pos = last.body_pos - plan.pos;
            self.off_rot = last.body_rot * plan.rot.inverse();
        }
        self.off_pos *= 1.0 - k(11.0);
        self.off_rot = self.off_rot.slerp(Quat::IDENTITY, k(11.0));
        let pose = self.pose(i, &f, &plan, turned, dt);
        self.last = Some(pose);
        pose
    }

    fn settle(&mut self, i: &Input) {
        (self.at, self.yaw, self.vel) = (i.at, i.yaw, i.vel);
        let f = Frame { o: i.at, q: Quat::from_rotation_y(i.yaw) };
        self.ends = [Spring::default(); 2];
        self.chain.settle(i.yaw);
        for k in 0..4 {
            let g = self.sk.legs[k];
            let (pos, n) = project(i, &f, Vec3::new(self.home_x(k, i), 0.0, g.ball.z), 0.0);
            self.feet[k] = Foot { planted: true, pos, n, yaw: i.yaw, load: 1.0, ..self.feet[k] };
            self.ends[k / 2].x += 0.5 * f.local(pos).y;
        }
    }

    fn climb_origin(&self) -> f32 {
        0.5 * self.gp.length
    }

    fn land(&mut self, f: &Frame, i: &Input) {
        let (peak, freq, zeta) = self.gp.landing(&self.sk, self.fall);
        let w = TAU * freq;
        let wd = (w * (1.0 - zeta * zeta).sqrt()).max(1e-3);
        let t_p = wd.atan2(zeta * w) / wd;
        let denom = (-zeta * w * t_p).exp() * (wd * t_p).sin() / wd;
        self.sq = 0.0;
        self.sqv = if denom > 1e-4 { peak / denom } else { 0.0 };
        self.ends = [Spring::default(); 2];
        for k in 0..4 {
            let g = self.sk.legs[k];
            let (to, _) = project(i, f, g.ball * FLAT, self.frame_p);
            self.ends[k / 2].x += 0.5 * f.local(to).y;
            let foot = &mut self.feet[k];
            *foot = Foot { planted: false, from: foot.pos, t: 0.0, span: 1.0, hurry: if k < 2 { 40.0 } else { 11.0 }, lift: 0.0, ..*foot };
        }
        self.phase = -Self::offsets(0.0, 1.0)[LF];
    }

    fn band(&self, speed: f32) -> Kind {
        let (walk, run) = self.gp.bands(&self.sk);
        match speed {
            s if s < walk * if self.kind == Kind::Walk { 1.06 } else { 0.94 } => Kind::Walk,
            s if s < run * if self.kind == Kind::Gallop { 0.9 } else { 1.0 } => Kind::Trot,
            _ => Kind::Gallop,
        }
    }

    fn ground(&mut self, i: &Input, f: &Frame, turned: f32, dt: f32) -> Plan {
        let (sk, gp) = (self.sk, self.gp);
        let hung = self.frame_p > 0.6;
        let vel = (f.q.inverse() * i.vel) * FLAT;
        let turned = if hung { 0.0 } else { turned };
        let pace = vel.length();
        let spin = 0.5 * turned.abs() * sk.body_len;
        let busy = pace.max(spin);
        self.moving = i.vault.is_none() && busy > if self.moving { 0.05 } else { 0.1 };
        let moving = self.moving;
        self.speed += (busy - self.speed) * (1.0 - (-28.0 * dt).exp());
        self.kind = match i.state {
            LocoState::Climb => Kind::Climb,
            LocoState::Sneak | LocoState::Squeeze => Kind::Sneak,
            LocoState::Balance => Kind::Balance,
            _ if matches!(i.surface, Surface::Plank { .. }) => Kind::Balance,
            _ => self.band(self.speed),
        };
        let kind = self.kind;
        let grade = if hung { 0.0 } else { (self.ends[0].x - self.ends[1].x) / sk.body_len };
        let cy = gp.cycle(&sk, self.speed.max(0.12), kind, grade.abs().min(0.5));
        if !moving {
            (self.beat.x, self.duty.x, self.beat.v, self.duty.v) = (cy.freq, cy.duty, 0.0, 0.0);
        }
        self.beat.x = self.beat.x.max(0.85 * cy.freq);
        let (freq, duty) = (self.beat.to(cy.freq, 14.0, dt).max(0.4), self.duty.to(cy.duty, 14.0, dt).clamp(0.2, 0.9));
        let on = |k: &[Kind]| k.contains(&kind) as u8 as f32;
        let trot = self.trot.to(on(&[Kind::Trot, Kind::Gallop]), 8.0, dt);
        let gallop = self.gallop.to(on(&[Kind::Gallop]), 8.0, dt);
        let go = self.go.to(moving as u8 as f32, if moving { 12.0 } else { 7.0 }, dt).clamp(0.0, 1.0);
        let off = Self::offsets(trot, gallop);
        if moving {
            if go < 0.08 && self.feet.iter().all(|l| l.planted) {
                self.phase = duty - off[LH] + 0.001;
            }
            self.phase = (self.phase + freq * dt).rem_euclid(1.0);
        }
        let turn = Quat::from_rotation_y(i.yaw);
        let hip = sk.hip_h();
        let lift = hip
            * match kind {
                Kind::Walk => 0.15,
                Kind::Trot => 0.2,
                Kind::Gallop => 0.17,
                Kind::Sneak => 0.2,
                Kind::Balance => 0.14,
                _ => 0.16,
            };
        let girdle = GaitParams::girdle(kind).map(|g| g * hip * go);
        let across = self.tilt.x.clamp(-0.5, 0.5);
        let steep = ((grade.abs() + across.abs() - 0.02) / 0.12).clamp(0.0, 1.0);
        let mut swinging = self.feet.iter().filter(|l| !l.planted).count();
        let mut feet = [(Vec3::ZERO, Quat::IDENTITY, true); 4];
        let mut level = [0.0; 4];
        let mut beats = [0.0; 4];
        let mut load = [0.0; 4];
        let crouched = i.state == LocoState::Anticipate;
        for idx in 0..4 {
            let g = sk.legs[idx];
            let x = self.home_x(idx, i);
            let p = (self.phase + off[idx]).rem_euclid(1.0);
            beats[idx] = (p - 0.5 * duty) * TAU;
            let rest = Vec3::new(x + 0.6 * across * g.hip.y, 0.0, g.ball.z - 0.6 * grade * g.hip.y);
            let v = vel + Vec3::new(turned * rest.z, 0.0, -turned * rest.x);
            let lead = v * (cy.share[idx / 2] * duty / freq * go);
            let high = self.hips[idx].y - self.ends[idx / 2].x * !hung as u8 as f32;
            let wide = (x - g.hip.x).abs();
            let far = [ahead(&g, high, wide), behind(&g, high, wide)].map(|r| r + girdle[idx / 2]);
            let from = rest.z - g.hip.z;
            let kept = lead.with_z(lead.z.clamp((-far[0] - from).min(0.0), (far[1] - from).max(0.0)));
            let kept = kept.with_x(kept.x.clamp(-0.35 * hip, 0.35 * hip));
            let lead = if hung { lead } else { kept.lerp(lead, steep) };
            let foot = &mut self.feet[idx];
            let turnover = moving && foot.beat > 0.5 && p < 0.5;
            let left = match moving {
                true if turnover => -p / freq,
                true => (1.0 - p) / freq,
                false => 0.0,
            };
            foot.beat = p;
            let here = f.local(foot.pos);
            let slack = |k: i32| (self.hips[idx] - Vec3::Y * (0.03 + 0.04 * steep) * hip - here - g.heel(HEEL_MAX * k as f32 / 4.0)).length() <= (1.01 + 0.025 * steep) * g.full();
            let strain = foot.planted && !(0..=4).any(slack);
            let span = if g.front { (0.02, 0.34) } else { (0.4, 0.86) };
            let vaulting = i.vault.filter(|v| foot.hurry < 0.0 && v.t < span.1 || v.t >= span.0 && v.t < span.1 || strain && !g.front);
            if let Some(v) = vaulting {
                if foot.hurry >= 0.0 {
                    *foot = Foot { planted: false, from: foot.pos, t: 0.0, hurry: -1.0, lift: 0.3 * hip, ..*foot };
                }
                foot.t = foot.t.max(((v.t - span.0) / (span.1 - span.0)).clamp(0.0, 1.0));
                foot.to = v.to + turn * Vec3::new(x, 0.0, if v.wall { 0.25 * g.ball.z } else { g.ball.z });
                foot.to_n = Vec3::Y;
            } else if foot.hurry < 0.0 {
                *foot = Foot { planted: true, pos: foot.to, n: Vec3::Y, yaw: i.yaw, hurry: 0.0, ..*foot };
            }
            let act = self.act == Act::Paw && idx == RF || self.act == Act::Scratch && idx == RH;
            if foot.planted {
                let away = ((here - rest) * FLAT).length();
                let due = moving && p >= duty && p < 0.93 && !crouched && (i.state != LocoState::Climb || swinging < 2);
                let wander = !moving && away > 0.2 * hip && swinging == 0 && self.act == Act::Stand;
                let twisted = wrap(foot.yaw - i.yaw).abs() > 0.5 && swinging < 2;
                if i.vault.is_none() && (due || strain && (i.state != LocoState::Climb || swinging < 2) || wander || twisted) {
                    let span = if moving { (1.0 - p).max(0.04) } else { 1.0 };
                    *foot = Foot { planted: false, from: foot.pos, t: 0.0, span, hurry: if strain && i.state == LocoState::Climb { 7.0 } else { 0.0 }, lift: if moving { lift } else { 0.5 * lift }, ..*foot };
                    swinging += 1;
                    let aim = project(i, f, rest + lead + v * left, self.frame_p).0;
                    if !hung {
                        let edge = |s: f32| (i.ground)(foot.from.lerp(aim, s)) - (foot.from.y + (aim.y - foot.from.y) * s);
                        foot.lift += [0.15, 0.35, 0.6, 0.85].map(edge).into_iter().fold(0.0, f32::max).min(0.7 * hip);
                    }
                }
            }
            if !foot.planted && foot.hurry >= 0.0 {
                let paced = if moving && foot.hurry == 0.0 { 1.0 - (1.0 - p) / foot.span } else { foot.t + dt * if foot.hurry > 0.0 { foot.hurry } else { 4.6 } };
                foot.t = foot.t.max(paced);
                let ahead = if foot.hurry > 0.0 { v * ((1.0 - foot.t).max(0.0) / foot.hurry) } else { v * left };
                (foot.to, foot.to_n) = project(i, f, rest + lead + ahead, self.frame_p);
                if let Surface::Plank { half_width, across } = i.surface {
                    let off = (foot.to - i.at).dot(across);
                    foot.to -= across * (off - off.clamp(-0.7 * half_width, 0.7 * half_width));
                }
                if foot.t >= 1.0 || turnover && foot.hurry == 0.0 {
                    let (over, heel) = (f.out(self.hips[idx]), g.heel(0.0));
                    let off = (foot.to - over) * FLAT;
                    let far = ((0.99 * g.full()).powi(2) - (over.y - foot.to.y - heel.y).powi(2)).max(0.0).sqrt() + 0.7 * heel.z.abs();
                    if !hung && off.length() > far {
                        let near = over + off * (far / off.length());
                        foot.to = near.with_y((i.ground)(near));
                    }
                    *foot = Foot { planted: true, pos: foot.to, n: foot.to_n, yaw: i.yaw + turned * 0.5 * duty / freq, hurry: 0.0, ..*foot };
                    swinging -= 1;
                }
            }
            let t = foot.t.clamp(0.0, 1.0);
            let (a, b) = (f.local(foot.from), f.local(foot.to));
            if foot.planted {
                load[idx] = (PI * (p / duty).clamp(0.0, 1.0)).sin();
            } else {
                let arc = (t * PI).sin();
                let whole = if foot.hurry > 0.0 { 1.0 / foot.hurry } else if moving { foot.span / freq } else { 0.0 };
                let mut at = swing(a + v * (t * whole), b - v * ((1.0 - t) * whole), v * (-SWEEP * whole), t);
                at.y += foot.lift * arc.powf(0.8);
                at.x += x.signum() * hip * arc * (0.06 * (gp.heavy / 0.2).clamp(0.0, 1.0) + if g.front { 0.04 } else { 0.2 } * gallop);
                foot.pos = f.out(at);
                if !hung {
                    foot.pos.y = foot.pos.y.max((i.ground)(foot.pos));
                }
                foot.n = foot.n.lerp(foot.to_n, 1.0 - (-18.0 * dt).exp()).normalize_or(Vec3::Y);
                foot.yaw += wrap(i.yaw - foot.yaw) * (1.0 - (-20.0 * dt).exp());
            }
            foot.load += (foot.planted as u8 as f32 - foot.load) * (1.0 - (-45.0 * dt).exp());
            let mut here = f.local(foot.pos);
            level[idx] = if foot.planted { here.y } else { mix(a.y, b.y, smooth(0.0, 1.0, t)) };
            level[idx] = (level[idx] - grade * (g.hip.z - here.z)).clamp(-0.6 * sk.body_len, 0.7 * sk.body_len);
            let mut planted = foot.planted;
            if act && !moving {
                let k = bump(self.act_t / self.act_until.max(0.1), 0.25, 0.75);
                let reach = match self.act {
                    Act::Paw => Vec3::new(0.3 * g.hip.x, 0.42 * hip, g.hip.z - 0.45 * hip),
                    _ => Vec3::new(1.9 * x, 0.62 * hip + 0.05 * hip * (i.t * 42.0).sin(), g.hip.z - 0.9 * hip),
                };
                here = here.lerp(reach, k);
                planted &= k < 0.02;
            }
            let n = f.q.inverse() * foot.n;
            let sole = Quat::from_rotation_arc(Vec3::Y, n) * Quat::from_rotation_y(wrap(foot.yaw - i.yaw).clamp(-0.9, 0.9));
            feet[idx] = (here, sole, planted);
        }

        let squat = match i.state {
            LocoState::Squeeze => 0.3 * hip,
            LocoState::Sneak => (sk.belly() - 0.36 * hip - cy.drop).clamp(0.0, 0.1 * hip),
            LocoState::Climb => 0.15 * hip,
            LocoState::Anticipate => gp.jump_crouch(&sk) * smooth(0.0, 0.8, i.progress),
            LocoState::Recovering => 0.5 * GaitParams::deepest(&sk) * i.progress.clamp(0.0, 1.0),
            _ if kind == Kind::Balance => 0.06 * hip,
            _ => 0.0,
        };
        let deepest = (sk.belly() - 0.4 * hip).max(0.03 * hip);
        let deep = if i.state == LocoState::Squeeze { hip } else { GaitParams::deepest(&sk) };
        let drop = self.drop.to(cy.drop * go + GaitParams::deepest(&sk).min(0.0) * (1.0 - go), 18.0, dt);
        let crouch = self.crouch.to(squat, if crouched { 30.0 } else { 12.0 }, dt);
        let sunk = (drop + crouch + self.sq.max(-0.04 * hip)).min(deep.max(crouch));
        let amp = self.amp.to(
            hip * go
                * match kind {
                    Kind::Walk => -0.09,
                    Kind::Trot => 0.08,
                    Kind::Gallop => 0.06,
                    _ => -0.015,
                },
            8.0,
            dt,
        );
        self.sniff.to((self.act == Act::Sniff) as u8 as f32, 7.0, dt);
        let sit = self.sit.to((self.act == Act::Sit || self.act == Act::Scratch) as u8 as f32, 5.0, dt);
        let breath = (i.t * 2.2 + self.seed).sin();
        let idle = 1.0 - go;
        let shift = self.sway.to(idle * 0.055 * hip * ((i.t * 0.5 + self.seed).sin() + 0.6 * (i.t * 0.83 + self.seed * 2.0).sin()) * (1.0 - sit), 4.0, dt);
        let vaulted = i.vault.filter(|_| self.frame_p < 0.6).map(|v| {
            let rise = |t: f32| mix(v.from.y, v.to.y, t) - f.o.y;
            [rise(smooth(0.0, 0.5, v.t)), rise(smooth(0.42, 1.0, v.t))]
        });
        let stride = (self.phase + off[LH]) * TAU;
        let walkish = go * (1.0 - trot.max(gallop)).clamp(0.0, 1.0);
        let slink = self.slink.to(on(&[Kind::Sneak]), 8.0, dt);
        for idx in 0..4 {
            let mid = sk.legs[idx].ball.z + (0.5 - cy.share[idx / 2]) * cy.reach;
            let rel = (f.local(self.feet[idx].pos).z - mid) / (0.5 * cy.reach).max(0.05);
            let stalk = (0.18 * hip * load[idx] * load[idx]).min(spare(&sk.legs[idx]).max(0.0) + sunk);
            let rise = mix(0.03 * hip * load[idx], stalk, slink) * go;
            self.hips[idx] = Vec3::new(0.0, rise, girdle[idx / 2] * rel.clamp(-1.0, 1.0));
        }
        let mut tops = [0.0; 2];
        for (end, top) in tops.iter_mut().enumerate() {
            let (a, b) = (2 * end, 2 * end + 1);
            let stand = sk.legs[a].hip.y - sunk + if end == 1 { -0.85 * sk.belly() * sit } else { 0.06 * hip * sit - 0.34 * hip * self.sniff.x };
            let pair = 0.5 * (beats[a].cos() + beats[b].cos());
            let twice = 0.5 * ((2.0 * beats[a]).cos() + (2.0 * beats[b]).cos());
            let bounce = -amp * mix(0.5 * twice, pair + 0.3 * twice, gallop) - walkish * 0.02 * hip * (2.0 * stride).cos();
            let natural = vaulted.map_or(0.5 * (level[a] + level[b]), |v| v[end]);
            let mut most = f32::MAX;
            for k in [a, b] {
                let (paw, _, planted) = feet[k];
                if planted && vaulted.is_none() {
                    most = most.min(self.tallest(k, paw, shift) - stand);
                }
            }
            let held = natural.min(most - bounce).max(natural - (0.06 + 0.08 * steep) * hip);
            let held = self.ends[end].x + (held - self.ends[end].x).clamp(-0.22 * hip, 0.22 * hip);
            let eased = self.ends[end].to(held, if held < self.ends[end].x { 26.0 } else { 18.0 }, dt);
            let floor = if sit.max(self.sniff.x) > 0.05 { f32::MIN } else { natural + sk.legs[a].hip.y - deepest.max(squat) };
            let free = (eased + stand + bounce + 0.004 * hip * breath).max(floor);
            let press = (most + stand - free).clamp(-(0.06 + 0.08 * steep) * hip, 0.0);
            *top = free + self.press[end].to(press, 45.0, dt);
        }
        if !hung {
            for (k, (z, end)) in [(sk.trunk[1][0], 0), (0.5 * (sk.trunk[2][0] + sk.trunk[3][0]), 2), (sk.trunk[4][0], 1)].into_iter().enumerate() {
                let [y, _, ry] = sk.trunk_at(z).unwrap_or([hip, 0.0, 0.5 * hip]);
                let t = ((z - sk.legs[LF].hip.z) / sk.body_len).clamp(0.0, 1.0);
                let low = mix(tops[0] - sk.legs[LF].hip.y, tops[1] - sk.legs[LH].hip.y, t) + y - ry;
                let high = [0.0, 0.08].map(|s| (i.ground)(f.out(Vec3::new(0.0, 0.0, z) + vel * s)) - self.rise * s).into_iter().fold(f32::MIN, f32::max);
                let lack = (high - f.o.y + 0.14 * hip - low).clamp(0.0, 0.5 * hip) * (1.0 - sit);
                let lack = self.lack[k].to(lack, 35.0, dt);
                if end != 1 {
                    tops[0] += lack;
                }
                if end != 0 {
                    tops[1] += lack;
                }
            }
        }
        let (front, hind) = (sk.legs[LF].hip, sk.legs[LH].hip);
        let incline = self.incline.to((((tops[0] - front.y) - (tops[1] - hind.y)) / sk.body_len).clamp(-0.75, 0.75).asin(), 36.0, dt);
        let push = self.push.x;
        let launch = if push > 0.0 { 0.085 * push } else { 0.105 * push };
        let extra = self.pitch.to(
            match i.state {
                LocoState::Anticipate => 0.16 * smooth(0.0, 1.0, i.progress),
                LocoState::Recovering => -0.06 * i.progress,
                _ => launch.clamp(-0.14, 0.14),
            } - 0.3 * (self.sq / hip).clamp(-0.4, 0.4),
            20.0,
            dt,
        );
        let width = (feet[RF].0.x - feet[LF].0.x).abs().max(0.4 * hip);
        let bank = if hung { 0.0 } else { ((level[RF] + level[RH] - level[LF] - level[LH]) * 0.5 / width).clamp(-0.6, 0.6) };
        let tilt = self.tilt.to(0.85 * bank.atan(), 16.0, dt);
        let lean = self.lean.to((0.62 * (-vel.z * turned / G).atan()).clamp(-0.38, 0.38), 60.0, dt);
        let waddle = walkish * 0.05 * stride.sin();
        let side = walkish * 0.055 * hip * (stride - 0.6).sin();
        let wobble = if kind == Kind::Balance { 0.05 * (i.t * 2.3 + self.seed).sin() + 0.12 * (turned * 0.2).clamp(-1.0, 1.0) } else { 0.0 };
        let roll = tilt + lean + waddle * 0.5 + wobble + shift / hip * 0.5;
        let idling = idle * 0.03 * (i.t * 0.37 + self.seed).sin();
        let rot = Quat::from_euler(EulerRot::YXZ, idling, incline + extra, roll);
        let mid = 0.5 * (front + hind) * Vec3::new(0.0, 1.0, 1.0);
        let base = Vec3::new(shift + side - 0.3 * mid.y * lean.sin(), 0.5 * (tops[0] + tops[1]), mid.z);
        let pos = base - rot * mid;

        let middle = if hung { 0.0 } else { (i.ground)(f.out(mid * Vec3::Z)) - f.o.y - 0.5 * (self.ends[0].x + self.ends[1].x) };
        self.spine[0].to((0.13 * turned + 0.2 * i.look).clamp(-0.55, 0.55), 14.0, dt);
        self.spine[1].to((1.6 * middle / sk.body_len).clamp(-0.25, 0.25) - 0.12 * push.clamp(-1.0, 1.0) + 0.25 * sit + vaulted.map_or(0.0, |_| 0.2), 20.0, dt);
        self.spine[2].to(0.4 * (shift / hip), 20.0, dt);
        self.beatwise = Vec3::new(walkish * 0.06 * stride.cos(), gallop * go * 0.36 * (beats[LH] + 0.25 * TAU).cos() + walkish * 0.04 * (2.0 * stride).cos(), walkish * 0.085 * stride.sin());
        Plan { pos, rot, feet }
    }

    pub fn shedding(&self) -> f32 {
        if self.act == Act::Shake { self.wet * bump(self.act_t / self.act_until.max(0.1), 0.2, 0.7) } else { 0.0 }
    }

    pub fn resting(&self) -> bool {
        self.act == Act::Stand && self.sit.x < 0.02
    }

    fn tallest(&self, idx: usize, paw: Vec3, shift: f32) -> f32 {
        let g = &self.sk.legs[idx];
        let root = g.hip + self.hips[idx];
        (0..=6)
            .map(|k| {
                let h = g.heel(HEEL_MAX * k as f32 / 6.0);
                let away2 = (paw.x - root.x - shift).powi(2) + (paw.z + h.z - root.z).powi(2);
                paw.y + h.y - self.hips[idx].y + ((g.full() * 0.985).powi(2) - away2).max(0.0).sqrt()
            })
            .fold(f32::MIN, f32::max)
    }

    fn air(&mut self, i: &Input, f: &Frame, dt: f32) -> Plan {
        let (sk, gp) = (self.sk, self.gp);
        self.fall = (-i.vel.y).max(0.0);
        self.kind = Kind::Gallop;
        let up0 = gp.take_off_ms.max(0.5) * 0.9;
        let u = (0.5 - i.vel.y / (2.0 * up0)).clamp(0.0, 1.15);
        let steep = (0.8 * i.vel.y.atan2(i.vel.xz().length().max(2.2))).clamp(-0.2, 0.5);
        let pitch = self.pitch.to(steep, 22.0, dt);
        let rot = Quat::from_rotation_x(pitch);
        let mid = 0.5 * (sk.legs[LF].hip + sk.legs[LH].hip) * Vec3::new(0.0, 1.0, 1.0);
        let pos = mid - rot * mid;
        let near = i.at.y - (i.ground)(i.at);
        let on = smooth(0.0, 0.11, self.state_t);
        let mut feet = [(Vec3::ZERO, Quat::IDENTITY, false); 4];
        for idx in 0..4 {
            let g = sk.legs[idx];
            let long = g.full();
            let key: [(f32, f32); 3] = if g.front { [(0.42, 0.72), (0.2, 0.66), (0.4, 0.84)] } else { [(-0.62, 0.74), (-0.2, 0.68), (0.2, 0.74)] };
            let (a, b, t) = if u < 0.5 { (key[0], key[1], smooth(0.05, 0.5, u)) } else { (key[1], key[2], smooth(0.5, 1.0, u)) };
            let (fwd, down) = (mix(a.0, b.0, t), mix(a.1, b.1, t));
            let ankle = pos + rot * (g.hip + Vec3::new(0.12 * g.hip.x, -down * long, -fwd * long));
            let raise = if g.front { 0.35 } else { mix(0.9, 0.35, smooth(0.0, 0.6, u)) } * (1.0 - smooth(0.75, 1.0, u));
            let sole = rot * Quat::IDENTITY;
            let mut to = ankle - sole * g.heel(raise);
            if i.vel.y < 0.0 {
                to.y = to.y.max(-near);
            }
            let paw = self.air_from[idx].lerp(to, on);
            let foot = &mut self.feet[idx];
            *foot = Foot { planted: false, pos: f.out(paw), n: Vec3::Y, yaw: i.yaw, load: 0.0, beat: 0.0, ..*foot };
            feet[idx] = (paw, sole, false);
        }
        self.lean.to(0.0, 8.0, dt);
        self.tilt.to(0.0, 8.0, dt);
        self.spine[0].to(0.2 * i.look, 12.0, dt);
        self.spine[1].to(mix(-0.3, 0.2, smooth(0.0, 0.5, u)), 16.0, dt);
        self.spine[2].to(0.0, 12.0, dt);
        self.beatwise = Vec3::ZERO;
        self.hips = [Vec3::ZERO; 4];
        for e in &mut self.ends {
            *e = Spring::default();
        }
        Plan { pos, rot, feet }
    }

    fn swim(&mut self, i: &Input, f: &Frame, turned: f32, dt: f32) -> Plan {
        let sk = self.sk;
        let vel = (f.q.inverse() * i.vel) * FLAT;
        let pace = vel.length();
        self.kind = Kind::Swim;
        self.moving = true;
        self.speed += (pace - self.speed) * (1.0 - (-8.0 * dt).exp());
        self.beat.to(1.3 + 0.7 * smooth(0.0, 1.0, self.speed), 8.0, dt);
        self.phase = (self.phase + self.beat.x * dt).rem_euclid(1.0);
        let hip = sk.hip_h();
        let level = i.water.unwrap_or(i.at.y) - f.o.y;
        let [y, _, ry] = sk.trunk_at(0.0).unwrap_or([hip, 0.0, 0.4 * hip]);
        let bob = 0.02 * hip * (i.t * 3.1 + self.seed).sin();
        let height = level - (y + 0.25 * ry) + bob;
        let pitch = self.pitch.to(0.14 + 0.02 * (self.phase * 2.0 * TAU).sin(), 6.0, dt);
        let lean = self.lean.to((0.25 * turned).clamp(-0.3, 0.3), 8.0, dt);
        let rot = Quat::from_euler(EulerRot::YXZ, 0.04 * (self.phase * TAU).sin(), pitch, lean + 0.05 * (self.phase * TAU).sin());
        let mid = 0.5 * (sk.legs[LF].hip + sk.legs[LH].hip) * Vec3::new(0.0, 1.0, 1.0);
        let pos = mid + Vec3::Y * height - rot * mid;
        let mut feet = [(Vec3::ZERO, Quat::IDENTITY, false); 4];
        for idx in 0..4 {
            let g = sk.legs[idx];
            let a = (self.phase + [0.0, 0.5, 0.5, 0.0][idx]) * TAU;
            let long = g.full();
            let strength = 0.6 + 0.4 * smooth(0.05, 0.6, self.speed);
            let ankle = g.hip + Vec3::new(0.15 * g.hip.x, -(0.74 + 0.16 * a.cos()) * long, (0.34 * a.sin() * strength - 0.08) * long);
            let raise = 0.5 + 0.5 * a.cos();
            let sole = rot * Quat::IDENTITY;
            let paw = pos + rot * ankle - sole * g.heel(raise);
            let foot = &mut self.feet[idx];
            *foot = Foot { planted: false, pos: f.out(paw), from: f.out(paw), n: Vec3::Y, yaw: i.yaw, load: 0.0, t: 0.0, span: 1.0, hurry: 7.0, beat: 0.0, ..*foot };
            feet[idx] = (paw, sole, false);
        }
        self.wet = 1.0;
        self.ends = [Spring { x: height, v: 0.0 }; 2];
        self.beatwise = Vec3::ZERO;
        self.hips = [Vec3::ZERO; 4];
        self.spine[0].to((0.2 * turned).clamp(-0.4, 0.4) + 0.08 * (self.phase * TAU).sin(), 8.0, dt);
        self.spine[1].to(-0.05, 8.0, dt);
        self.spine[2].to(0.04 * (self.phase * TAU).sin(), 8.0, dt);
        self.push.to(0.0, 10.0, dt);
        Plan { pos, rot, feet }
    }

    fn perform(&mut self, i: &Input, dt: f32) {
        let calm = matches!(i.state, LocoState::Idle) && i.vel.length() < 0.06 && self.speed < 0.1;
        if !calm {
            (self.act, self.act_t, self.act_until, self.acts) = (Act::Stand, 0.0, 2.2, self.acts & !7);
            return;
        }
        self.act_t += dt;
        if self.wet > 0.5 && self.act != Act::Shake && self.act_t > 0.4 {
            (self.act, self.act_t, self.act_until) = (Act::Shake, 0.0, 1.3);
        }
        if self.act_t < self.act_until {
            return;
        }
        if self.act == Act::Shake {
            self.wet = 0.0;
        }
        self.acts += 1;
        let r = noise(self.acts as f32, self.seed + 3.0);
        let (act, long) = match (self.act, r) {
            (Act::Stand, r) if r < 0.3 => (Act::Sniff, 2.4),
            (Act::Stand, r) if r < 0.48 => (Act::Paw, 1.8),
            (Act::Stand, r) if r < 0.66 => (Act::Shake, 1.2),
            (Act::Stand, r) if r < 0.8 || self.acts & 7 < 4 => (Act::Scratch, 2.4),
            (Act::Stand, _) => (Act::Sit, 3.5),
            _ => (Act::Stand, 0.8 + 1.4 * r),
        };
        (self.act, self.act_t, self.act_until) = (act, 0.0, long);
        let look = noise(self.acts as f32, self.seed + 5.0);
        self.glance = if act == Act::Stand { Vec2::new((look - 0.5) * 1.3, (noise(self.acts as f32, self.seed + 6.0) - 0.4) * 0.3) } else { Vec2::ZERO };
    }

    fn pose(&mut self, i: &Input, f: &Frame, plan: &Plan, turned: f32, dt: f32) -> Pose {
        let (sk, gp) = (self.sk, self.gp);
        let hip = sk.hip_h();
        let shaking = self.act == Act::Shake;
        let quake = if shaking { bump(self.act_t / self.act_until.max(0.1), 0.2, 0.7) * (i.t * 38.0).sin() } else { 0.0 };
        let (body_pos, body_rot) = (plan.pos + self.off_pos, self.off_rot * plan.rot * Quat::from_rotation_z(0.05 * quake));
        let inv = body_rot.inverse();
        let mut inside = 0;
        let legs = std::array::from_fn(|idx| {
            let g = sk.legs[idx];
            let root = self.hips[idx];
            let (paw, sole, planted) = plan.feet[idx];
            let foot = &mut self.feet[idx];
            let sole = inv * sole;
            let mut at = inv * (paw - body_pos);
            let solve = |at: Vec3, near: f32, swivel: f32| g.solve(root, at, sole, foot.load, near, (TILT_RATE * dt).min(1.5), swivel);
            let out = if g.front { -g.hip.x.signum() } else { g.hip.x.signum() };
            let deep = |p: Vec3, least: f32| sk.depth(p) < least;
            let least = self.bare[idx];
            let mut held = solve(at, foot.tilt, out * foot.swivel);
            let mut swivel = foot.swivel;
            for n in 0..10 {
                let knee = deep(held.knee, least[0]);
                if !knee && !deep(held.ankle, least[1]) {
                    break;
                }
                if knee && swivel < 1.0 {
                    swivel += 0.12;
                } else if !planted && n > 2 {
                    at = at.lerp(g.hip + root + Vec3::new(0.1 * g.hip.x.signum() * hip, -0.8 * g.full(), 0.0), 0.1);
                }
                held = solve(at, foot.tilt, out * swivel);
            }
            if !planted && held.strain > EASY {
                let ball = g.hip + root + 0.86 * (g.ball - g.hip);
                let sunk = (paw.y.min(0.0) + g.ball.y - (body_pos + body_rot * ball).y).max(0.0);
                let safe = ball + inv * Vec3::Y * sunk - sole * Vec3::Y * g.ball.y;
                let (mut near, mut far) = (0.0, 1.0);
                for _ in 0..4 {
                    let t = 0.5 * (near + far);
                    if solve(at.lerp(safe, t), foot.tilt, out * swivel).strain < EASY { far = t } else { near = t }
                }
                held = solve(at.lerp(safe, far), foot.tilt, out * swivel);
            }
            foot.swivel = (swivel - 1.5 * dt).max(0.0);
            foot.tilt = held.tilt;
            inside += deep(held.knee, least[0] - 0.04) as u32 + deep(held.ankle, least[1] - 0.04) as u32 + deep(at, 1.0) as u32;
            self.audit.reach[idx] = held.stretch;
            LegPose { root, bones: held.bones, paw: held.paw, planted: planted && held.stretch < 1.012 }
        });
        for (idx, h) in self.hips.iter_mut().enumerate() {
            let root = *h;
            *h = body_pos + body_rot * (sk.legs[idx].hip + root);
        }
        self.audit.inside = inside;
        self.audit.belly = [1, 2, 3, 4]
            .map(|k| {
                let [z, y, _, ry] = sk.trunk[k];
                let p = f.out(body_pos + body_rot * Vec3::new(0.0, y - ry, z));
                p.y - (i.ground)(p)
            })
            .into_iter()
            .fold(f32::MAX, f32::min);

        let still = i.vel.length() < 0.06 && i.state == LocoState::Idle;
        let (body_yaw, body_pitch, body_roll) = body_rot.to_euler(EulerRot::YXZ);
        let hung = self.frame_p > 0.6;
        let act = bump(self.act_t / self.act_until.max(0.1), 0.25, 0.75);
        let sniff = self.sniff.x;
        let aim = match i.state {
            LocoState::Anticipate => 0.18 * smooth(0.0, 1.0, i.progress),
            LocoState::Recovering => -0.2 * i.progress,
            LocoState::Sneak | LocoState::Squeeze => -0.1,
            LocoState::Climb => -0.05,
            LocoState::Swim => 0.22,
            LocoState::Balance => -0.06,
            _ => 0.1 + ((sk.trunk[1][1] - sk.nose.y) / (sk.nose - sk.neck).length()).clamp(0.0, 0.6),
        };
        let sitting = self.sit.x;
        let steady = if hung { 0.0 } else { (0.95 * body_pitch).clamp(-0.6, 0.6) };
        let look = if still { self.glance.x * 0.7 } else { (0.75 * i.look + 0.04 * turned).clamp(-0.6, 0.6) };
        let rock = (self.spine[1].x + self.beatwise.y) * 0.3;
        let yaw = self.head[0].to(look - body_yaw - 0.4 * self.spine[0].x + 0.35 * quake, if shaking { 60.0 } else { 11.0 }, dt);
        let pitch = self.head[1].to(aim - 0.95 * sniff + if still { self.glance.y } else { 0.0 } + 0.1 * sitting, 20.0, dt) - steady - rock + sniff * 0.07 * (i.t * 13.0).sin();
        let roll = self.head[2].to(-0.8 * body_roll + if self.act == Act::Scratch { 0.35 * act } else { 0.0 } + 0.5 * quake, if shaking { 60.0 } else { 16.0 }, dt);
        if still {
            self.spine[0].x += (0.3 * self.glance.x - self.spine[0].x) * (1.0 - (-3.0 * dt).exp());
        }

        let flick = |side: f32| {
            let slot = i.t * 0.7 + self.seed + 10.0 * side;
            if noise(slot, self.seed + side) > 0.7 { -0.5 * ((slot.fract() * 8.0).min(1.0) * PI).sin() } else { 0.0 }
        };
        let back = -0.3 * self.gallop.x * self.go.x - if i.state == LocoState::Airborne { 0.3 } else { 0.0 };
        let ears = [0, 1].map(|s| self.ear[s].to(flick(s as f32) + back + 0.4 * quake, 30.0, 0.5, dt));

        let high = match i.state {
            LocoState::Sneak | LocoState::Squeeze => -0.3,
            LocoState::Climb => -0.5,
            LocoState::Swim => 0.05,
            LocoState::Balance => 0.1,
            LocoState::Airborne => 0.1 - 0.5 * (i.vel.y / gp.take_off_ms.max(0.5)).clamp(-0.6, 0.6),
            _ => mix(self.chain.droop, mix(-0.08, 0.12, self.gallop.x.clamp(0.0, 1.0)), self.go.x.clamp(0.0, 1.0)),
        } - 0.5 * self.push.x.clamp(-1.0, 0.6) * (1.0 - hung as u8 as f32) - 0.3 * sitting + 0.4 * self.sqv.clamp(-0.5, 0.5);
        let counter = if self.kind == Kind::Balance { -3.2 * body_roll } else { -0.8 * self.lean.x };
        let pelvis = body_pitch + self.frame_p + 0.7 * (self.spine[1].x + self.beatwise.y);
        let wave = |k: usize| {
            let lag = 0.8 * k as f32;
            let calm = (1.0 - self.go.x.clamp(0.0, 1.0)) * 0.12 * (i.t * 1.7 + self.seed - lag).sin() * (0.5 + 0.5 * (i.t * 0.23 + self.seed).sin());
            calm + self.go.x * 0.06 * (self.phase * TAU - lag).sin() + 0.5 * quake * ((i.t * 38.0 - lag).sin())
        };
        let bob = self.go.x * 0.05 * (2.0 * self.phase * TAU).sin();
        let tail = self.chain.update(i.yaw + body_yaw, high + bob, counter, pelvis, wave, dt);
        Pose {
            frame_origin: self.frame_o,
            frame_pitch: self.frame_p,
            body_pos,
            body_rot,
            legs,
            spine: Vec3::new(self.spine[0].x, self.spine[1].x, self.spine[2].x + 0.3 * quake) + self.beatwise,
            breath: 0.03 * (i.t * 2.2 + self.seed).sin() * mix(1.0, 1.6, self.go.x.clamp(0.0, 1.0)),
            head: Vec3::new(yaw, pitch, roll),
            ears,
            tail,
            kind: self.kind,
            cycle: Cycle { freq: self.beat.x, duty: self.duty.x, drop: self.drop.x, reach: 0.0, share: AHEAD },
            beats: self.feet.map(|l| l.beat),
        }
    }
}

fn swing(a: Vec3, b: Vec3, m: Vec3, t: f32) -> Vec3 {
    let (t2, t3) = (t * t, t * t * t);
    a * (2.0 * t3 - 3.0 * t2 + 1.0) + b * (3.0 * t2 - 2.0 * t3) + m * (2.0 * t3 - 3.0 * t2 + t)
}

fn project(i: &Input, f: &Frame, p: Vec3, pitched: f32) -> (Vec3, Vec3) {
    if pitched > 0.6 {
        let lift = i.surface.height_at(p.x);
        return (f.out(Vec3::new(p.x, lift, p.z)), f.q * Quat::from_rotation_z(i.surface.roll_at(p.x)) * Vec3::Y);
    }
    let at = f.out(p);
    let y = |dx: f32, dz: f32| (i.ground)(at + Vec3::new(dx, 0.0, dz));
    const E: f32 = 0.025;
    let here = y(0.0, 0.0);
    let grade = |a: f32, b: f32| {
        let (u, d) = ((a - here) / E, (here - b) / E);
        if (u - d).abs() > 0.9 { if u.abs() < d.abs() { u } else { d } } else { 0.5 * (u + d) }
    };
    let n = Vec3::new(-grade(y(E, 0.0), y(-E, 0.0)).clamp(-1.2, 1.2), 1.0, -grade(y(0.0, E), y(0.0, -E)).clamp(-1.2, 1.2)).normalize();
    (Vec3::new(at.x, here, at.z), n)
}

#[derive(Component)]
pub struct Gait {
    pub motion: Motion,
    pub pose: Option<Pose>,
    pub scale: f32,
}

#[derive(Component, Clone)]
pub struct IndividualTraits(pub sim::motion::Traits);

pub fn attach_gait(
    mut commands: Commands,
    q: Query<(Entity, &crate::models::Rig, &IndividualTraits, &Transform), Without<Gait>>,
) {
    for (e, rig, t, tr) in &q {
        let Some(sk) = rig.skeleton() else { continue };
        let scale = tr.scale.x;
        commands.entity(e).insert(Gait { motion: Motion::new(sk.scaled(scale), GaitParams::from_traits(&t.0), e.index_u32()), pose: None, scale });
    }
}

const FULL_ANIMALS: usize = 8;
const FULL_M: f32 = 30.0;
const SEEN_M: f32 = 120.0;
const WALL_STEP_M: f32 = 0.1;

pub fn drive_gait(
    time: Res<Time>,
    driver: Option<Res<crate::drive::Driver>>,
    cam: Query<&Transform, With<crate::camera::FollowCamera>>,
    mut q: Query<(Entity, &super::anim::LocoIntent, &IndividualTraits, &Transform, &Visibility, &mut Gait)>,
) {
    let (Some(driver), Ok(eye)) = (driver, cam.single()) else { return };
    let dt = time.delta_secs().max(1e-4);
    let world = &driver.world;
    let mut near: Vec<(f32, Entity)> = q.iter().filter(|a| *a.4 != Visibility::Hidden).map(|a| (a.3.translation.distance(eye.translation), a.0)).filter(|a| a.0 < FULL_M).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(FULL_ANIMALS);
    for (e, li, traits, tr, vis, mut g) in &mut q {
        let at = tr.translation;
        let away = at.distance(eye.translation);
        if (away > SEEN_M || *vis == Visibility::Hidden) && g.pose.is_some() {
            continue;
        }
        let t = &traits.0;
        let (drop, rise) = (0.8 * t.length_m(), t.step_up_m() + 0.02);
        let xy = |p: Vec3| sim::map::Vec2::new(p.x, -p.z);
        let stand = |p: Vec3| {
            let h = world.stand_height(t, xy(p), at.y);
            if (at.y - drop..=at.y + rise).contains(&h) { h } else { at.y }
        };
        let full = near.iter().any(|n| n.1 == e);
        let (yaw, ..) = tr.rotation.to_euler(EulerRot::YXZ);
        let plane = (!full).then(|| {
            let r = 0.4 * t.length_m();
            let (here, east, south) = (stand(at), stand(at + Vec3::X * r), stand(at + Vec3::Z * r));
            let slope = |a: f32| ((a - here) / r).clamp(-0.6, 0.6);
            (here, slope(east), slope(south))
        });
        let from = xy(at);
        let ground = |p: Vec3| {
            if let Some((here, sx, sz)) = plane {
                return here + sx * (p.x - at.x) + sz * (p.z - at.z);
            }
            let to = xy(p);
            let h = world.stand_height(t, to, at.y);
            let between = |k: u32| sim::map::Vec2::new(from.x + (to.x - from.x) * k as f32 / 6.0, from.y + (to.y - from.y) * k as f32 / 6.0);
            let past_wall = || (1..=6).any(|k| world.inside_wall(sim::motion::Vec3::at(between(k), at.y + rise)));
            let reachable = (at.y - drop..=at.y + rise).contains(&h) && ((h - at.y).abs() < WALL_STEP_M || !past_wall());
            if reachable { h } else { at.y }
        };
        let input = Input { state: li.state, at, yaw, vel: li.vel, look: li.look, surface: li.surface, progress: li.progress, water: li.water, vault: li.vault, dt, t: time.elapsed_secs(), ground: &ground };
        let pose = g.motion.update(&input);
        g.pose = Some(pose);
    }
}
