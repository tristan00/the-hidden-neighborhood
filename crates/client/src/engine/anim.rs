
use bevy::prelude::*;

use crate::models::Locomotion;

pub use super::gait::Surface;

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
    Drop,
    Anticipate,
    Balance,
}

impl LocoState {
    pub const ALL: [LocoState; 11] = [
        LocoState::Idle,
        LocoState::Walk,
        LocoState::Run,
        LocoState::Sneak,
        LocoState::Climb,
        LocoState::Airborne,
        LocoState::Recovering,
        LocoState::Squeeze,
        LocoState::Drop,
        LocoState::Anticipate,
        LocoState::Balance,
    ];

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
    pub stride: f32,
    pub vz: f32,
    pub vh: f32,
    pub surface: Surface,
    pub progress: f32,
}

impl LocoIntent {
    pub fn new(state: LocoState, speed: f32, stride: f32) -> LocoIntent {
        LocoIntent { state, speed, stride, ..Default::default() }
    }
}

impl Default for LocoIntent {
    fn default() -> Self {
        LocoIntent { state: LocoState::Idle, speed: 0.0, stride: 3.0, vz: 0.0, vh: 0.0, surface: Surface::Ground, progress: 0.0 }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AnimInput {
    pub state: LocoState,
    pub speed: f32,
    pub stride: f32,
    pub dt: f32,
}

pub trait Animator: Send + Sync + 'static {
    fn name(&self) -> &str;
    fn apply(&mut self, input: &AnimInput, pose: &mut Locomotion);
}

#[derive(Component)]
pub struct Animation(pub Box<dyn Animator>);

pub fn target_pose(state: LocoState, speed: f32) -> (f32, f32, bool) {
    let moving = (speed / 2.5).clamp(0.0, 2.0);
    match state {
        LocoState::Idle => (0.0, 0.0, false),
        LocoState::Walk | LocoState::Run => (moving, 0.0, false),
        LocoState::Sneak => (moving, 1.0, false),
        LocoState::Climb => ((speed / 1.5).clamp(0.3, 1.0), 0.2, false),
        LocoState::Airborne => (0.5, 0.0, true),
        LocoState::Recovering => (0.0, 0.7, false),
        LocoState::Squeeze => (0.4, 1.0, false),
        LocoState::Drop => (0.3, 0.3, true),
        LocoState::Anticipate => (0.0, 0.8, false),
        LocoState::Balance => (moving, 0.5, false),
    }
}

#[derive(Default)]
pub struct GaitAnimator;

impl Animator for GaitAnimator {
    fn name(&self) -> &str {
        "gait"
    }
    fn apply(&mut self, i: &AnimInput, pose: &mut Locomotion) {
        let (pace, sneak, flying) = target_pose(i.state, i.speed);
        let k = |rate: f32| 1.0 - (-rate * i.dt).exp();
        pose.pace += (pace - pose.pace) * k(10.0);
        pose.sneak += (sneak - pose.sneak) * k(8.0);
        pose.flying = flying;
        pose.phase += i.speed * i.stride * i.dt;
    }
}

pub fn drive_animation(
    time: Res<Time>,
    mut q: Query<(&LocoIntent, &mut Locomotion, Option<&mut Animation>)>,
    mut default_animator: Local<GaitAnimator>,
) {
    let dt = time.delta_secs().max(1e-4);
    for (intent, mut pose, custom) in &mut q {
        let input = AnimInput { state: intent.state, speed: intent.speed, stride: intent.stride, dt };
        match custom {
            Some(mut a) => a.0.apply(&input, &mut pose),
            None => default_animator.apply(&input, &mut pose),
        }
    }
}

pub fn intent_of_body(d: &sim::motion::Driver) -> LocoIntent {
    use sim::motion::Mode;
    let mut li = LocoIntent::default();
    let (state, speed) = match d.body.mode {
        Mode::Climbing { speed, .. } => {
            li.surface = crate::engine::gait::Surface::Wall { dist: 0.2 };
            (LocoState::Climb, speed)
        }
        Mode::Airborne { vel, .. } => {
            li.vz = vel.z;
            li.vh = vel.x.hypot(vel.y);
            (LocoState::Airborne, d.speed)
        }
        Mode::Recovering { left_s } => {
            li.progress = (left_s / 0.8).clamp(0.0, 1.0);
            (LocoState::Recovering, 0.0)
        }
        Mode::Ground if d.squeezing => (LocoState::Squeeze, d.speed),
        Mode::Ground => match d.windup {
            Some((el, len)) => {
                li.progress = (el / len.max(1e-3)).clamp(0.0, 1.0);
                (LocoState::Anticipate, d.speed)
            }
            None => (LocoState::ground(d.gait, d.speed), d.speed),
        },
    };
    li.state = state;
    li.speed = speed;
    li
}
