
use bevy::prelude::*;
use sim::Gait;

use crate::camera::CameraRig;
use crate::session::PlayerIntent;
use crate::ui::calls::CallChoice;
use crate::ui::overhead::Overhead;
use crate::Settings;

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, read_input);
    }
}

fn read_input(
    keys: Res<ButtonInput<KeyCode>>,
    rig: Res<CameraRig>,
    settings: Res<Settings>,
    time: Res<Time>,
    overhead: Res<Overhead>,
    plan: Res<crate::ui::schemes::SchemePlan>,
    mut intent: ResMut<PlayerIntent>,
) {
    if overhead.on {
        intent.movement = None;
        intent.skip = false;
        return;
    }
    if settings.demo {
        intent.movement = crate::demo::script(time.elapsed_secs());
        return;
    }
    let axis = |pos: [KeyCode; 2], neg: [KeyCode; 2]| {
        keys.any_pressed(pos) as i32 - keys.any_pressed(neg) as i32
    };
    let fwd = axis([KeyCode::KeyW, KeyCode::ArrowUp], [KeyCode::KeyS, KeyCode::ArrowDown]);
    let right = axis([KeyCode::KeyD, KeyCode::ArrowRight], [KeyCode::KeyA, KeyCode::ArrowLeft]);
    if fwd != 0 || right != 0 {
        let (s, c) = rig.yaw.sin_cos();
        let (f, r) = (Vec2::new(-s, -c), Vec2::new(c, -s));
        let d = (f * fwd as f32 + r * right as f32).normalize_or_zero();
        let gait = if keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight, KeyCode::KeyC]) {
            Gait::Sneak
        } else if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
            Gait::Run
        } else {
            Gait::Walk
        };
        intent.movement = Some(((d.x * 1000.0).round() as i16, (-d.y * 1000.0).round() as i16, gait));
    } else {
        intent.movement = None;
    }
    if keys.just_pressed(KeyCode::Enter) {
        intent.skip = true;
    }
    if keys.just_pressed(KeyCode::KeyF) {
        intent.interact = true;
    }
    if keys.just_pressed(KeyCode::KeyG) {
        intent.share = true;
    }
    if keys.just_pressed(KeyCode::KeyP) {
        intent.promise = true;
    }
    if plan.open {
        return;
    }
    for (key, choice) in [
        (KeyCode::Digit1, CallChoice::Warning),
        (KeyCode::Digit2, CallChoice::Come),
        (KeyCode::Digit3, CallChoice::EscapeRoute),
        (KeyCode::Digit4, CallChoice::SendScout),
        (KeyCode::Digit5, CallChoice::SendForage),
        (KeyCode::Digit6, CallChoice::RelayScout),
    ] {
        if keys.just_pressed(key) {
            intent.call = Some(choice);
        }
    }
}
