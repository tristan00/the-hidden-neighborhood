//! Display smoothing: the shown place and heading follow the game's, closing half the gap every
//! half-life, so steps between game ticks, leaps and bumps read as motion; a jump farther than the
//! teleport distance is shown as a cut. Height is followed the same way, so a body going up a stair
//! rises along it.

use crate::defs::motion;
use crate::math::{add, len, mul, sub, V3};
use std::f64::consts::PI;

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub at: V3,
    pub yaw: f64,
    started: bool,
}

impl Track {
    /// follow the game's place and heading (radians) for `dt` seconds; returns what to show
    pub fn follow(&mut self, target: V3, yaw: f64, dt: f64) -> (V3, f64) {
        let d = &motion().track;
        if !self.started || len(sub(target, self.at)) > d.teleport {
            self.at = target;
            self.yaw = yaw;
            self.started = true;
            return (self.at, self.yaw);
        }
        let k = 1.0 - (0.5f64).powf(dt / d.half_life);
        self.at = add(self.at, mul(sub(target, self.at), k));
        let turn = (yaw - self.yaw + PI).rem_euclid(2.0 * PI) - PI;
        self.yaw += turn * (1.0 - (0.5f64).powf(dt / d.yaw_half_life));
        (self.at, self.yaw)
    }
}
