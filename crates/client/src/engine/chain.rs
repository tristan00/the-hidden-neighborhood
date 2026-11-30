use std::f32::consts::{PI, TAU};

use bevy::prelude::*;

pub const TAIL: usize = 6;
const WHIP: f32 = 26.0;
const DAMP: f32 = 0.42;
const STEP: f32 = 1.0 / 300.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    pub fn to(&mut self, target: f32, omega: f32, dt: f32) -> f32 {
        let (d, e) = (self.x - target, (-omega * dt).exp());
        let c = self.v + omega * d;
        self.x = target + (d + c * dt) * e;
        self.v = (self.v - omega * c * dt) * e;
        self.x
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Lag {
    pub x: f32,
    v: f32,
}

impl Lag {
    pub fn to(&mut self, target: f32, omega: f32, damp: f32, dt: f32) -> f32 {
        let n = (dt / STEP).ceil().max(1.0);
        let h = dt / n;
        for _ in 0..n as u32 {
            self.v += ((target - self.x) * omega * omega - 2.0 * damp * omega * self.v) * h;
            self.x += self.v * h;
        }
        self.x
    }
}

#[derive(Clone, Debug)]
pub struct Chain {
    pub droop: f32,
    yaw: [Lag; TAIL],
    lift: [Lag; TAIL],
    base: f32,
}

impl Chain {
    pub fn new(joints: &[Vec3; TAIL + 1]) -> Chain {
        let up = |d: Vec3| d.y.atan2(d.z.max(1e-4));
        Chain {
            droop: up(joints[TAIL] - joints[0]),
            yaw: [Lag::default(); TAIL],
            lift: [Lag::default(); TAIL],
            base: 0.0,
        }
    }

    pub fn settle(&mut self, yaw: f32) {
        self.base = yaw;
        for l in &mut self.yaw {
            *l = Lag { x: yaw, v: 0.0 };
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update(&mut self, yaw: f32, high: f32, aside: f32, pelvis: f32, wave: impl Fn(usize) -> f32, dt: f32) -> [Vec2; TAIL] {
        self.base += (yaw - self.base + PI).rem_euclid(TAU) - PI;
        let shift = high - self.droop;
        let mut out = [Vec2::ZERO; TAIL];
        let (mut side, mut up) = (self.base, -pelvis);
        let (mut lead_side, mut lead_up) = (self.base + aside, shift);
        for (k, bend) in out.iter_mut().enumerate() {
            let free = WHIP * (1.0 - 0.05 * k as f32);
            let s = self.yaw[k].to(lead_side, free, DAMP, dt).clamp(side - 0.7, side + 0.7);
            let l = self.lift[k].to(lead_up, free, DAMP, dt).clamp(up.max(-1.3) - 0.8, up.min(1.3) + 0.8);
            (self.yaw[k].x, self.lift[k].x) = (s, l);
            *bend = Vec2::new(s - side + wave(k), l - up + 0.4 * wave(k));
            (side, up, lead_side, lead_up) = (s, l, s, l);
        }
        out
    }
}
