
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::prelude::*;

use super::anim::LocoState;

pub const G: f32 = 9.81;

pub const LF: usize = 0;
pub const RF: usize = 1;
pub const LH: usize = 2;
pub const RH: usize = 3;

#[derive(Clone, Copy, Debug)]
pub struct LegGeom {
    pub hip: Vec3,
    pub l1: f32,
    pub l2: f32,
    pub l3: f32,
    pub front: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Skeleton {
    pub legs: [LegGeom; 4],
    pub body_len: f32,
}

impl Skeleton {
    pub fn leg_len(&self) -> f32 {
        let l = self.legs[0];
        l.l1 + l.l2 + l.l3
    }
    pub fn hip_h(&self) -> f32 {
        self.legs[0].hip.y
    }
    pub fn scaled(&self, k: f32) -> Skeleton {
        let mut s = *self;
        for l in &mut s.legs {
            l.hip *= k;
            l.l1 *= k;
            l.l2 *= k;
            l.l3 *= k;
        }
        s.body_len *= k;
        s
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Surface {
    Ground,
    Plank { half_width: f32 },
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
            _ => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GaitParams {
    pub leg: f32,
    pub gleg: f32,
    pub reach: f32,
    pub length: f32,
    pub walk_ms: f32,
    pub run_ms: f32,
    pub heavy: f32,
    pub power: f32,
    pub take_off_ms: f32,
    pub f_max: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycle {
    pub stride: f32,
    pub freq: f32,
    pub duty: f32,
    pub trot: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ground,
    Sneak,
    Balance,
    Climb,
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl GaitParams {
    pub fn from_traits(t: &sim::motion::Traits, sk: &Skeleton) -> GaitParams {
        let leg = sk.leg_len();
        let power = t.lean.max(0.01).sqrt() * t.vigor;
        let gleg = 0.28 * t.length_m();
        GaitParams {
            leg,
            gleg,
            reach: sk.legs[0].l1 + sk.legs[0].l2,
            length: t.length_m(),
            walk_ms: t.walk_ms,
            run_ms: t.run_ms,
            heavy: (t.girth_mult - 1.0).max(0.0),
            power,
            take_off_ms: t.take_off_ms,
            f_max: 3.6 * (G / gleg).sqrt() / TAU * power.sqrt(),
        }
    }

    pub fn cycle(&self, speed: f32, kind: Kind) -> Cycle {
        let sp = speed.max(0.02);
        let fr = sp * sp / (G * self.gleg);
        let (rel, duty, trot) = match kind {
            Kind::Ground => (2.3 * fr.powf(0.3), (0.72 - 0.27 * fr.sqrt()).clamp(0.40, 0.78), smooth(0.25, 0.9, fr)),
            Kind::Sneak | Kind::Balance => (1.0 + 0.9 * fr.powf(0.3), 0.84, 0.0),
            Kind::Climb => (1.1, 0.74, 0.0),
        };
        let stiff = 1.0 - 0.9 * self.heavy;
        let duty = (duty + 0.6 * self.heavy).min(0.88);
        let mut stride = self.gleg * rel.clamp(0.8, 7.0) * stiff;
        let f_cap = if kind == Kind::Climb { 1.4 * self.f_max } else { self.f_max };
        if sp / stride > f_cap {
            stride = sp / f_cap;
        }
        let h_max = if kind == Kind::Climb { 0.8 } else { 0.7 } * self.reach;
        let mut duty = duty;
        if duty > 2.0 * h_max / stride {
            let fit = 2.0 * h_max / duty;
            if sp / fit <= 1.6 * f_cap {
                stride = fit;
            } else {
                duty = (2.0 * h_max / stride).max(0.12);
            }
        }
        let h = (0.5 * stride * duty).min(h_max);
        Cycle { stride, freq: sp / stride, duty, trot, h }
    }

    pub fn jump_crouch(&self) -> f32 {
        let accel = 5.0 * G * self.power.max(0.3);
        let push = self.take_off_ms * self.take_off_ms / (2.0 * accel);
        let room = self.gleg + 0.5 * self.length;
        (self.gleg * ((0.18 + 0.9 * push / room).clamp(0.18, 0.55) + 0.5 * self.heavy)).min(0.5 * self.leg)
    }

    pub fn jump_windup_s(&self) -> f32 {
        0.07 + 0.25 * self.heavy + 0.5 * self.jump_crouch() / self.take_off_ms.max(0.5)
    }

    pub fn landing(&self, vi: f32) -> (f32, f32, f32) {
        let freq = 4.5 * self.power.sqrt() / (1.0 + 1.5 * self.heavy);
        let zeta = (0.55 - 0.9 * self.heavy).clamp(0.25, 0.55);
        let peak = (vi.max(0.0) * 0.35 / (TAU * freq) * (1.0 + 2.0 * self.heavy)).min(0.45 * self.leg);
        (peak, freq, zeta)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LegPose {
    pub hip: Quat,
    pub knee: Quat,
    pub ankle: Quat,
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
    pub head_pitch: f32,
    pub tail_yaw: f32,
    pub tail_lift: f32,
    pub hip_height: f32,
}

impl Pose {
    pub fn body_in_root(&self) -> (Vec3, Quat) {
        let f = Quat::from_rotation_x(self.frame_pitch);
        (self.frame_origin + f * self.body_pos, f * self.body_rot)
    }

    pub fn paws_root(&self, sk: &Skeleton) -> [Vec3; 4] {
        let (bp, br) = self.body_in_root();
        let mut out = [Vec3::ZERO; 4];
        for (i, l) in sk.legs.iter().enumerate() {
            out[i] = bp + br * fk(l, &self.legs[i]);
        }
        out
    }
}

pub fn fk(l: &LegGeom, p: &LegPose) -> Vec3 {
    let knee = l.hip + p.hip * Vec3::new(0.0, -l.l1, 0.0);
    let ankle = knee + p.hip * p.knee * Vec3::new(0.0, -l.l2, 0.0);
    ankle + p.hip * p.knee * p.ankle * Vec3::new(0.0, -l.l3, 0.0)
}

pub fn solve_leg(l: &LegGeom, ankle: Vec3) -> (Quat, Quat) {
    let v = ankle - l.hip;
    let d = v.length().clamp((l.l1 - l.l2).abs() + 1e-3, (l.l1 + l.l2) * 0.9995);
    let dir = if v.length() > 1e-6 { v / v.length() } else { Vec3::NEG_Y };
    let q0 = Quat::from_rotation_arc(Vec3::NEG_Y, dir);
    let cos_a = ((l.l1 * l.l1 + d * d - l.l2 * l.l2) / (2.0 * l.l1 * d)).clamp(-1.0, 1.0);
    let a = cos_a.acos();
    let a2 = (l.l1 * a.sin()).atan2(d - l.l1 * a.cos());
    let s = if l.front { -1.0 } else { 1.0 };
    (q0 * Quat::from_rotation_x(s * a), Quat::from_rotation_x(-s * (a + a2)))
}

#[derive(Clone, Copy, Debug)]
struct LegState {
    planted: bool,
    sf: f32,
    lat: f32,
    from: f32,
    to: f32,
    lat_from: f32,
    lat_to: f32,
    swing_t: f32,
    swing_dur: f32,
    lift: f32,
    air_y: f32,
    last_p: f32,
    paw: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct Input {
    pub state: LocoState,
    pub speed: f32,
    pub vz: f32,
    pub vh: f32,
    pub surface: Surface,
    pub progress: f32,
    pub dt: f32,
    pub t: f32,
}

impl Default for Input {
    fn default() -> Self {
        Input { state: LocoState::Idle, speed: 0.0, vz: 0.0, vh: 0.0, surface: Surface::Ground, progress: 0.0, dt: 1.0 / 60.0, t: 0.0 }
    }
}

#[derive(Clone, Debug)]
pub struct Motion {
    pub sk: Skeleton,
    pub gp: GaitParams,
    seed: f32,
    phase: f32,
    legs: [LegState; 4],
    prev_state: LocoState,
    state_t: f32,
    speed_s: f32,
    frame_o: Vec3,
    frame_p: f32,
    sq: f32,
    sqv: f32,
    last_vz: f32,
    air_u: f32,
    air_from: [Vec3; 4],
    roll: f32,
    pitch: f32,
    head: f32,
    hb: f32,
    pub last: Option<Pose>,
}

impl Motion {
    pub fn new(sk: Skeleton, gp: GaitParams, seed: u32) -> Motion {
        let st = LegState {
            planted: true,
            sf: 0.0,
            lat: 0.0,
            from: 0.0,
            to: 0.0,
            lat_from: 0.0,
            lat_to: 0.0,
            swing_t: 0.0,
            swing_dur: 0.2,
            lift: 0.0,
            air_y: 0.0,
            last_p: 0.0,
            paw: Vec3::ZERO,
        };
        let mut legs = [st; 4];
        for (i, l) in legs.iter_mut().enumerate() {
            l.lat = sk.legs[i].hip.x;
        }
        let hb = Self::rest_hb(&sk);
        Motion {
            sk,
            gp,
            seed: seed as f32 * 0.37,
            phase: 0.0,
            legs,
            prev_state: LocoState::Idle,
            state_t: 0.0,
            speed_s: 0.0,
            frame_o: Vec3::ZERO,
            frame_p: 0.0,
            sq: 0.0,
            sqv: 0.0,
            last_vz: 0.0,
            air_u: 0.0,
            air_from: [Vec3::ZERO; 4],
            roll: 0.0,
            pitch: 0.0,
            head: 0.0,
            hb,
            last: None,
        }
    }

    fn rest_hb(sk: &Skeleton) -> f32 {
        let l = sk.legs[0];
        0.97 * (l.l1 + l.l2) + l.l3
    }

    fn min_hb(&self) -> f32 {
        let l = self.sk.legs[0];
        l.l3 + 0.38 * (l.l1 + l.l2)
    }

    fn stance_hb(&self, h: f32, dx: f32, amp: f32) -> f32 {
        let l = self.sk.legs[0];
        let reach = 0.94 * (l.l1 + l.l2);
        let vert = (reach * reach - h * h - dx * dx).max(0.0).sqrt() - amp;
        (vert + l.l3).min(Self::rest_hb(&self.sk))
    }

    fn offsets(trot: f32) -> [f32; 4] {
        [0.25 * (1.0 - trot), 0.75 - 0.25 * trot, 0.5 * trot, 0.5 * (1.0 - trot)]
    }

    pub fn reset_stance(&mut self) {
        for l in &mut self.legs {
            l.planted = true;
            l.sf = 0.0;
            l.swing_t = 0.0;
        }
    }

    pub fn update(&mut self, i: &Input) -> Pose {
        let dt = i.dt.clamp(1e-4, 0.1);
        let state = i.state;
        if state != self.prev_state {
            self.on_change(self.prev_state, state);
            self.prev_state = state;
            self.state_t = 0.0;
        }
        self.state_t += dt;
        let k = |rate: f32| 1.0 - (-rate * dt).exp();
        self.speed_s += (i.speed - self.speed_s) * k(12.0);
        let (fo, fp) = match (state, i.surface) {
            (LocoState::Climb, s @ (Surface::Wall { .. } | Surface::Pipe { .. })) => {
                (Vec3::new(0.0, self.climb_origin_y(), -s.dist()), FRAC_PI_2)
            }
            (LocoState::Climb, _) => (Vec3::new(0.0, self.climb_origin_y(), -0.2), FRAC_PI_2),
            _ => (Vec3::ZERO, 0.0),
        };
        let kf = k(14.0);
        self.frame_o += (fo - self.frame_o) * kf;
        self.frame_p += (fp - self.frame_p) * kf;
        if (fo - self.frame_o).length() < 1e-4 && (fp - self.frame_p).abs() < 1e-4 {
            self.frame_o = fo;
            self.frame_p = fp;
        }
        let airborne = matches!(state, LocoState::Airborne | LocoState::Drop);
        let (_, f_sq, zeta) = self.gp.landing(0.0);
        let w = TAU * f_sq;
        self.sqv += (-w * w * self.sq - 2.0 * zeta * w * self.sqv) * dt;
        self.sq += self.sqv * dt;
        let pose = if airborne { self.air_pose(i) } else { self.ground_pose(i) };
        if airborne {
            self.last_vz = i.vz;
        }
        self.last = Some(pose);
        pose
    }

    fn climb_origin_y(&self) -> f32 {
        self.sk.legs[LH].hip.z + 0.5 * self.gp.cycle(0.4 * self.gp.run_ms, Kind::Climb).stride * 0.74 + 0.02
    }

    fn on_change(&mut self, from: LocoState, to: LocoState) {
        let was_air = matches!(from, LocoState::Airborne | LocoState::Drop);
        let is_air = matches!(to, LocoState::Airborne | LocoState::Drop);
        if is_air && !was_air {
            if let Some(p) = self.last {
                for (a, l) in self.air_from.iter_mut().zip(p.legs.iter()) {
                    *a = l.paw;
                }
            }
            self.air_u = 0.0;
        }
        if was_air && !is_air {
            let vi = (-self.last_vz).max(0.0);
            let (peak, f, zeta) = self.gp.landing(vi);
            let w = TAU * f;
            let wd = w * (1.0 - zeta * zeta).sqrt();
            let t_p = (wd.atan2(zeta * w)) / wd.max(1e-3);
            let denom = (wd.max(1e-3)).recip() * (-zeta * w * t_p).exp() * (wd * t_p).sin();
            self.pitch *= 0.25;
            self.sq = 0.0;
            self.sqv = if denom > 1e-4 { peak / denom } else { 0.0 };
            if let Some(p) = self.last {
                let fwd0 = |i: usize| -(p.legs[i].paw.z - self.sk.legs[i].hip.z);
                for i in 0..4 {
                    let l = &mut self.legs[i];
                    l.planted = true;
                    l.sf = fwd0(i);
                    l.swing_t = 0.0;
                    l.lat = p.legs[i].paw.x;
                    l.paw = p.legs[i].paw;
                    l.air_y = p.legs[i].paw.y.clamp(0.0, 0.008);
                }
            }
        }
        if to == LocoState::Climb || from == LocoState::Climb {
            for l in &mut self.legs {
                l.planted = true;
                l.sf = l.sf.clamp(-0.5 * self.sk.leg_len(), 0.5 * self.sk.leg_len());
                l.swing_t = 0.0;
            }
        }
    }

    fn ground_pose(&mut self, i: &Input) -> Pose {
        let dt = i.dt.clamp(1e-4, 0.1);
        let (sk, gp) = (self.sk, self.gp);
        let state = i.state;
        let climbing = state == LocoState::Climb;
        let on_plank = matches!(i.surface, Surface::Plank { .. });
        let kind = match state {
            LocoState::Climb => Kind::Climb,
            LocoState::Sneak | LocoState::Squeeze => Kind::Sneak,
            LocoState::Balance => Kind::Balance,
            _ if on_plank => Kind::Balance,
            _ => Kind::Ground,
        };
        let speed = if matches!(state, LocoState::Idle | LocoState::Anticipate | LocoState::Recovering) && i.speed < 0.05 { 0.0 } else { i.speed };
        let moving = speed > 0.05;
        let dist = if moving { speed * dt } else { 0.0 };
        let cy = gp.cycle(self.speed_s.max(0.05), kind);
        let duty = cy.duty;
        let h = cy.h;
        let surface = if climbing { i.surface } else { Surface::Ground };
        let lat_for = |idx: usize| -> f32 {
            let hx = sk.legs[idx].hip.x;
            match i.surface {
                Surface::Plank { half_width } => hx.signum() * hx.abs().min(0.3 * half_width),
                Surface::Pipe { radius, .. } if climbing => hx.signum() * hx.abs().min(0.8 * radius),
                _ => hx,
            }
        };
        let sneak_scale = match state {
            LocoState::Sneak => 0.72,
            LocoState::Squeeze => 0.5,
            LocoState::Balance => 0.82,
            LocoState::Climb => 0.7,
            _ if on_plank => 0.82,
            _ => 1.0,
        };
        let k_bounce = ((0.5 - duty) * 2.0).clamp(-0.3, 1.0);
        let amp = if kind == Kind::Ground && moving { 0.9 * gp.leg * gp.power.min(1.2) * k_bounce.abs().min(0.6) } else { 0.0 };
        let crouch_in = match state {
            LocoState::Anticipate => gp.jump_crouch() * smooth(0.0, 1.0, i.progress),
            LocoState::Recovering => 0.5 * gp.leg * i.progress.clamp(0.0, 1.0),
            _ => 0.0,
        };
        let lat_max = (0..4).map(|k| (sk.legs[k].hip.x - lat_for(k)).abs()).fold(0.0, f32::max);
        let hb_target = (self.stance_hb(if moving { h } else { 0.0 }, lat_max, amp) * sneak_scale).max(self.min_hb());
        self.hb += (hb_target - self.hb) * (1.0 - (-10.0 * dt).exp());

        let off = Self::offsets(cy.trot);
        if moving {
            self.phase = (self.phase + dist / cy.stride).rem_euclid(1.0);
        }
        let lift_h = match kind {
            Kind::Ground => (0.14 + 0.1 * cy.trot) * gp.leg * (1.0 - 2.0 * gp.heavy).max(0.4),
            Kind::Sneak => 0.2 * gp.leg,
            Kind::Balance => 0.17 * gp.leg,
            Kind::Climb => 0.22 * gp.leg,
        };
        let any_swing = self.legs.iter().any(|l| !l.planted);
        let mut started = false;
        for idx in 0..4 {
            let lat_t = lat_for(idx);
            let p = (self.phase + off[idx]).rem_euclid(1.0);
            let l = &mut self.legs[idx];
            if l.planted {
                l.sf -= dist;
                let crossed = moving && l.last_p < duty && p >= duty && (p - l.last_p).abs() < 0.5;
                let over = moving && l.sf < -h.max(0.005) - 1e-4;
                if crossed || over {
                    l.planted = false;
                    l.from = l.sf;
                    l.to = if moving { h } else { 0.0 };
                    l.lat_from = l.lat;
                    l.lat_to = lat_t;
                    l.swing_t = 0.0;
                    l.swing_dur = ((1.0 - duty) * cy.stride / self.speed_s.max(0.05)).clamp(0.035, 0.45);
                    l.lift = lift_h;
                } else if !moving && !any_swing && !started && (l.sf.abs() > 0.004 || (l.lat - lat_t).abs() > 0.002) {
                    l.planted = false;
                    l.from = l.sf;
                    l.to = 0.0;
                    l.lat_from = l.lat;
                    l.lat_to = lat_t;
                    l.swing_t = 0.0;
                    l.swing_dur = 0.17;
                    l.lift = 0.5 * lift_h;
                    started = true;
                }
            } else {
                l.swing_t += dt;
                if l.swing_t >= l.swing_dur {
                    l.planted = true;
                    l.sf = l.to;
                    l.lat = l.lat_to;
                } else {
                    let q = l.swing_t / l.swing_dur;
                    let e = smooth(0.0, 1.0, q);
                    l.sf = l.from + (l.to - l.from) * e;
                    l.lat = l.lat_from + (l.lat_to - l.lat_from) * e;
                }
            }
            l.last_p = p;
        }

        let stride_ph = self.phase * TAU;
        let bounce_ph = ((self.phase - 0.5 * duty) * 2.0 * TAU).cos();
        let bounce = if moving && kind == Kind::Ground { amp * (0.5 - 0.5 * bounce_ph) * k_bounce.signum() } else { 0.0 };
        let waddle = if moving { (stride_ph).sin() * (0.015 + 0.2 * gp.heavy) * (speed / gp.walk_ms.max(0.1)).min(1.5) } else { 0.0 };
        let balance_sway = if on_plank || state == LocoState::Balance { (i.t * 2.3 + self.seed).sin() * 0.05 } else { 0.0 };
        let breath = (i.t * 2.0 + self.seed).sin() * 0.0025 * gp.leg;
        let reach = 0.94 * gp.reach;
        let fit = self
            .legs
            .iter()
            .enumerate()
            .map(|(k, l)| {
                let dh2 = (l.lat - sk.legs[k].hip.x).powi(2) + l.sf * l.sf;
                let lift = if l.planted { l.air_y } else { l.lift * ((l.swing_t / l.swing_dur).clamp(0.0, 1.0) * PI).sin().powf(0.8) };
                ((reach * reach - dh2).max(0.0).sqrt() + sk.legs[k].l3 + lift).max(0.0)
            })
            .fold(f32::MAX, f32::min);
        self.hb = self.hb.min(fit - bounce.max(0.0) - 0.15 * gp.leg * self.pitch.abs()).max(self.min_hb());
        let hb = self.hb;
        let bounce = bounce.max(self.min_hb() + 0.003 - hb);
        let crouch = (crouch_in + self.sq.clamp(0.0, 0.6 * gp.leg)).min((hb + bounce - self.min_hb() - 0.5 * sk.body_len * self.pitch.abs()).max(0.0));
        let pitch_t = match state {
            LocoState::Anticipate => 0.12 * smooth(0.0, 1.0, i.progress),
            LocoState::Sneak | LocoState::Squeeze => -0.07,
            LocoState::Recovering => -0.12 * i.progress,
            _ if moving && kind == Kind::Ground => -0.035 * cy.trot + 0.06 * (stride_ph * 2.0 + PI).sin() * k_bounce.max(0.0),
            _ => 0.0,
        } - 0.5 * (self.sq / gp.leg.max(1e-3)).clamp(-0.5, 0.5);
        self.pitch += (pitch_t - self.pitch) * (1.0 - (-12.0 * dt).exp());
        let roll_t = waddle + balance_sway;
        self.roll += (roll_t - self.roll) * (1.0 - (-14.0 * dt).exp());
        let by = hb - sk.hip_h() + bounce + breath - crouch;
        let body_pos = Vec3::new(0.0, by, 0.0);
        let body_rot = Quat::from_rotation_x(self.pitch) * Quat::from_rotation_z(self.roll);
        let inv = body_rot.inverse();
        let mut legs = [LegPose { hip: Quat::IDENTITY, knee: Quat::IDENTITY, ankle: Quat::IDENTITY, paw: Vec3::ZERO, planted: true }; 4];
        for idx in 0..4 {
            let g = sk.legs[idx];
            let l = &mut self.legs[idx];
            let x = l.lat;
            let swing_q = if l.planted { 0.0 } else { (l.swing_t / l.swing_dur).clamp(0.0, 1.0) };
            let lift = if l.planted { 0.0 } else { l.lift * (swing_q * PI).sin().powf(0.8) };
            if l.planted {
                l.air_y *= (-25.0 * dt).exp();
                if l.air_y < 1e-4 {
                    l.air_y = 0.0;
                }
            }
            let y = surface.height_at(x) + lift + if l.planted { l.air_y } else { 0.0 };
            let z = g.hip.z - l.sf;
            let paw = Vec3::new(x, y, z);
            let roll_n = surface.roll_at(x);
            let toe = if l.planted { 0.0 } else { -0.35 * (swing_q * PI).sin() };
            let foot_t = Quat::from_rotation_z(roll_n) * Quat::from_rotation_x(toe);
            let ankle_t = paw + foot_t * Vec3::new(0.0, g.l3, 0.0);
            let ankle_b = inv * (ankle_t - body_pos);
            let (hq, kq) = solve_leg(&g, ankle_b);
            let aq = (hq * kq).inverse() * inv * foot_t;
            legs[idx] = LegPose { hip: hq, knee: kq, ankle: aq, paw, planted: l.planted };
            l.paw = paw;
        }
        let sniff = (i.t * 0.9 + self.seed).sin() * 0.05 + (i.t * 3.1 + self.seed * 2.0).sin() * 0.025;
        let head_t = match state {
            LocoState::Idle => sniff,
            LocoState::Anticipate => 0.25 * smooth(0.0, 1.0, i.progress),
            LocoState::Recovering => -0.25 * i.progress + sniff * 0.5,
            LocoState::Sneak | LocoState::Squeeze => -0.18,
            LocoState::Climb => 0.3,
            _ if moving => -0.9 * (stride_ph * 2.0).sin() * 0.06 * cy.trot.max(0.3) - 0.05,
            _ => 0.0,
        };
        self.head += (head_t - self.head) * (1.0 - (-10.0 * dt).exp());
        let tail_yaw = if on_plank || state == LocoState::Balance { -self.roll * 4.0 + (i.t * 2.3 + self.seed).sin() * 0.25 } else { 0.0 };
        let tail_lift = match state {
            LocoState::Run => 0.35,
            LocoState::Sneak | LocoState::Squeeze => -0.3,
            LocoState::Anticipate => -0.15 * smooth(0.0, 1.0, i.progress),
            LocoState::Climb => -0.2,
            _ => 0.0,
        } - 4.0 * self.sq.max(0.0);
        Pose {
            frame_origin: self.frame_o,
            frame_pitch: self.frame_p,
            body_pos,
            body_rot,
            legs,
            head_pitch: self.head,
            tail_yaw,
            tail_lift,
            hip_height: hb,
        }
    }

    fn air_pose(&mut self, i: &Input) -> Pose {
        let dt = i.dt.clamp(1e-4, 0.1);
        let (sk, gp) = (self.sk, self.gp);
        let v0 = gp.take_off_ms.max(0.5);
        let u = (0.5 - i.vz / (2.0 * v0)).clamp(0.0, 1.25);
        self.air_u = u;
        let l_total = sk.leg_len();
        let on_in = smooth(0.0, 0.09, self.state_t);
        let key = |front: bool| -> [(f32, f32); 3] {
            if front {
                [(0.5, 0.28), (0.18, 0.5), (0.55, 0.02)]
            } else {
                [(-0.6, 0.08), (-0.05, 0.45), (0.2, 0.02)]
            }
        };
        let eval = |front: bool| -> (f32, f32) {
            let k = key(front);
            let (a, b, t) = if u < 0.5 { (k[0], k[1], smooth(0.0, 0.5, u)) } else { (k[1], k[2], smooth(0.5, 1.0, u.min(1.0))) };
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        let vh = i.vh.max(0.0);
        let pitch_t = (i.vz.atan2(vh.max(0.6))).clamp(-1.0, 1.0) * 0.75 * (1.0 - smooth(0.6, 1.0, u));
        self.pitch += (pitch_t - self.pitch) * (1.0 - (-14.0 * dt).exp());
        let hb = Self::rest_hb(&sk);
        let body_pos = Vec3::new(0.0, hb - sk.hip_h(), 0.0);
        let body_rot = Quat::from_rotation_x(self.pitch);
        let inv = body_rot.inverse();
        let mut legs = [LegPose { hip: Quat::IDENTITY, knee: Quat::IDENTITY, ankle: Quat::IDENTITY, paw: Vec3::ZERO, planted: false }; 4];
        for idx in 0..4 {
            let g = sk.legs[idx];
            let (fwd, h) = eval(g.front);
            let tuck_side = g.hip.x.signum() * 0.1 * (0.5 - (u - 0.5).abs());
            let target = Vec3::new(g.hip.x + tuck_side, (h * l_total).max(0.0), g.hip.z - fwd * l_total);
            let paw = self.air_from[idx] + (target - self.air_from[idx]) * on_in;
            let toe = -0.5;
            let foot_t = Quat::from_rotation_x(toe);
            let ankle_t = paw + foot_t * Vec3::new(0.0, g.l3, 0.0);
            let ankle_b = inv * (ankle_t - body_pos);
            let (hq, kq) = solve_leg(&g, ankle_b);
            let aq = (hq * kq).inverse() * inv * foot_t;
            legs[idx] = LegPose { hip: hq, knee: kq, ankle: aq, paw, planted: false };
            self.legs[idx].paw = paw;
            self.legs[idx].planted = false;
            self.legs[idx].last_p = 0.0;
        }
        let head_t = -0.5 * pitch_t.max(0.0) + 0.3 * (-pitch_t).max(0.0) + 0.1;
        self.head += (head_t - self.head) * (1.0 - (-10.0 * dt).exp());
        Pose {
            frame_origin: self.frame_o,
            frame_pitch: self.frame_p,
            body_pos,
            body_rot,
            legs,
            head_pitch: self.head,
            tail_yaw: 0.0,
            tail_lift: 0.5 * smooth(0.0, 0.25, u) - 0.5 * smooth(0.6, 1.0, u),
            hip_height: hb,
        }
    }
}

pub fn individual_gait(who: &sim::motion::Individual, t: &sim::motion::Traits) -> (Skeleton, GaitParams) {
    let id = super::source::individual_model_id(who);
    let (species, build) = super::source::parse_individual_id(&id).expect("an individual's model id parses");
    let sk = crate::models::quad_skeleton(species, build, t.length_m()).expect("a quadruped");
    let gp = GaitParams::from_traits(t, &sk);
    (sk, gp)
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
        let sk = sk.scaled(scale);
        let gp = GaitParams::from_traits(&t.0, &sk);
        commands.entity(e).insert(Gait { motion: Motion::new(sk, gp, e.index_u32()), pose: None, scale });
    }
}

pub fn drive_gait(time: Res<Time>, mut q: Query<(&super::anim::LocoIntent, &mut Gait)>) {
    let dt = time.delta_secs().max(1e-4);
    let t = time.elapsed_secs();
    for (intent, mut g) in &mut q {
        let input = Input {
            state: intent.state,
            speed: intent.speed,
            vz: intent.vz,
            vh: intent.vh,
            surface: intent.surface,
            progress: intent.progress,
            dt,
            t,
        };
        let pose = g.motion.update(&input);
        g.pose = Some(pose);
    }
}
