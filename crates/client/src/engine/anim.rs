//! Animation interface. The owner of a creature (the sandbox controller now, the traverse crate's `Body` later)
//! says what the creature is doing with a [`LocoIntent`]; an [`Animator`] turns that into pose parameters
//! ([`Locomotion`]); `models::animate_creatures` turns those into limb rotations.
//!
//! The states mirror the traversal design (`crates/traverse/README.md`): `Mode::{Ground, Climbing,
//! Airborne, Recovering}`, plus the link kinds that need their own pose (`Squeeze`, `Drop`). A new animation
//! (a climb cycle, a glTF clip player) is one `Animator` impl attached with [`Animation`]; nothing else changes.

use bevy::prelude::*;

use crate::models::Locomotion;

pub use super::gait::Surface;

/// What a creature is doing, in the vocabulary the traversal design produces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LocoState {
    Idle,
    Walk,
    Run,
    Sneak,
    /// `Mode::Climbing` (wall, pipe, trunk, fence side).
    Climb,
    /// `Mode::Airborne`: a jump or a fall.
    Airborne,
    /// `Mode::Recovering`: after a hard landing.
    Recovering,
    /// Through a narrow opening (`LinkKind::Squeeze`).
    Squeeze,
    /// A controlled drop (`LinkKind::Drop`), the moment of stepping off.
    Drop,
    /// The crouch before a jump: the key is down, the legs are loading.
    Anticipate,
    /// Walking on a fence top or other narrow beam.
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

    /// The ground state for a gait and the speed actually achieved (a creature pushing at a wall is idle).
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

/// Set by the creature's owner every frame. `speed` is metres per second along the surface; `stride` is
/// walk-cycle radians per metre.
#[derive(Component, Clone, Copy, Debug)]
pub struct LocoIntent {
    pub state: LocoState,
    pub speed: f32,
    pub stride: f32,
    /// Vertical and horizontal speed in the air, m/s.
    pub vz: f32,
    pub vh: f32,
    /// What the paws are on (matters for climbing and fence-top balance).
    pub surface: Surface,
    /// Windup progress 0..1 (`Anticipate`) or effort left 0..1 (`Recovering`).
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

/// One frame's input to an animator.
#[derive(Clone, Copy, Debug)]
pub struct AnimInput {
    pub state: LocoState,
    pub speed: f32,
    pub stride: f32,
    pub dt: f32,
}

/// Turns a locomotion state into pose parameters. Called once per frame per animated creature.
pub trait Animator: Send + Sync + 'static {
    fn name(&self) -> &str;
    fn apply(&mut self, input: &AnimInput, pose: &mut Locomotion);
}

/// Attach to override a creature's animator; without it [`GaitAnimator`] is used.
#[derive(Component)]
pub struct Animation(pub Box<dyn Animator>);

/// Target pose parameters for a state: (pace 0..1.3, sneak 0..1, wings out). Pace also drives how far limbs
/// swing; it is the one number the old walk cycle already understood.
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

/// The built-in animator: the procedural walk cycle, with a pose for every state.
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

/// What a sim body is doing, as the animation interface takes it: the same rule for every animal the sim moves (the
/// crew, the squad; the player's animal adds its own extras in `sandbox::animate_player`).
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
