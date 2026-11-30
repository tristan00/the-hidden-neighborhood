
use bevy::prelude::*;

use crate::models::Locomotion;

pub use super::gait::{Surface, Vault};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LocoState {
    Idle,
    Walk,
    Run,
    Sneak,
    Climb,
    Airborne,
    Recovering,
    Squeeze,
    Anticipate,
    Balance,
    Swim,
}

impl LocoState {
    pub fn ground(gait: sim::Gait, speed: f32) -> LocoState {
        if speed < 0.05 {
            return LocoState::Idle;
        }
        match gait {
            sim::Gait::Run => LocoState::Run,
            sim::Gait::Sneak => LocoState::Sneak,
            _ => LocoState::Walk,
        }
    }
}

#[derive(Component, Clone, Copy, Debug)]
pub struct LocoIntent {
    pub state: LocoState,
    pub speed: f32,
    pub vel: Vec3,
    pub look: f32,
    pub surface: Surface,
    pub progress: f32,
    pub water: Option<f32>,
    pub vault: Option<Vault>,
}

impl Default for LocoIntent {
    fn default() -> Self {
        LocoIntent { state: LocoState::Idle, speed: 0.0, vel: Vec3::ZERO, look: 0.0, surface: Surface::Ground, progress: 0.0, water: None, vault: None }
    }
}

const STRIDE: f32 = 3.0;

fn target_pose(state: LocoState, speed: f32) -> (f32, f32, bool) {
    let moving = (speed / 2.5).clamp(0.0, 2.0);
    match state {
        LocoState::Idle => (0.0, 0.0, false),
        LocoState::Walk | LocoState::Run => (moving, 0.0, false),
        LocoState::Sneak => (moving, 1.0, false),
        LocoState::Climb => ((speed / 1.5).clamp(0.3, 1.0), 0.2, false),
        LocoState::Airborne => (0.3 + 0.2 * speed.min(1.0), 0.0, true),
        LocoState::Recovering => (0.0, 0.7, false),
        LocoState::Squeeze => (0.4, 1.0, false),
        LocoState::Anticipate => (0.0, 0.8, false),
        LocoState::Balance => (moving, 0.5, false),
        LocoState::Swim => (moving, 0.0, false),
    }
}

pub fn drive_animation(time: Res<Time>, mut q: Query<(&LocoIntent, &mut Locomotion)>) {
    let dt = time.delta_secs().max(1e-4);
    let k = |rate: f32| 1.0 - (-rate * dt).exp();
    for (li, mut pose) in &mut q {
        let (pace, sneak, flying) = target_pose(li.state, li.speed);
        pose.pace += (pace - pose.pace) * k(10.0);
        pose.sneak += (sneak - pose.sneak) * k(8.0);
        pose.flying = flying;
        pose.phase += li.speed * STRIDE * dt;
    }
}
