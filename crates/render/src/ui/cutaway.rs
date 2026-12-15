//! The cutaway of the game view: with the cutaway key on and the camera in third person, solid
//! surfaces near the line from the camera to the walker's eye are cut (the shader discards them in
//! the prepass and the main pass), so the walker stays in sight behind walls and indoors. It is a
//! window-only aid: offline frames never add this system, so no verification render hides
//! anything for the camera.

use super::settings::Settings;
use crate::camera::controls::View;
use crate::camera::{to_bevy, Mode};
use crate::defs::Defs;
use crate::material::{self, Table, World};
use bevy::prelude::*;

#[derive(Resource, Default)]
pub struct Cutaway {
    pub on: bool,
    /// whether the materials currently cut anything
    cutting: bool,
}

/// the radius to cut with: the def's in third person with the cutaway on, else none
pub fn radius(on: bool, mode: Mode, top: bool, r: f64) -> f32 {
    if on && mode == Mode::Third && !top {
        r as f32
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
pub fn follow(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    help: Option<Res<super::hud::Help>>,
    defs: Res<Defs>,
    view: Res<View>,
    table: Res<Table>,
    mut cut: ResMut<Cutaway>,
    mut materials: ResMut<Assets<World>>,
    cams: Query<&Transform, (With<Camera3d>, Without<super::minimap::PlanCamera>)>,
    mut sound: MessageWriter<crate::audio::Play>,
) {
    if !super::modal_open(&settings, help.as_deref()) && settings.keys.get("cutaway").is_some_and(|k| keys.just_pressed(*k)) {
        cut.on = !cut.on;
        sound.write(crate::audio::Play::ui(if cut.on { "ui_open" } else { "ui_close" }));
    }
    let r = radius(cut.on, view.mode, view.cam.top.is_some(), defs.ui.cutaway_radius);
    if r == 0.0 && !cut.cutting {
        return;
    }
    let walker = to_bevy(view.cam.eye(defs.camera.top_height));
    let camera = cams.iter().map(|t| t.translation).next().unwrap_or(walker);
    material::cut(&table, &mut materials, walker, camera, r);
    cut.cutting = r > 0.0;
}
