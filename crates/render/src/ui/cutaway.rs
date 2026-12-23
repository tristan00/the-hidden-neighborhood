use crate::assets::ModelLibrary;
use crate::camera::controls::View;
use crate::camera::{to_bevy, Mode};
use crate::defs::Defs;
use crate::material::{self, Table, World};
use crate::play::{self, Play};
use bevy::prelude::*;

#[derive(Resource, Default)]
pub struct Cutaway {
    pub on: bool,
    cutting: bool,
    fading: bool,
    indoor_active: bool,
}

pub fn radius(on: bool, mode: Mode, top: bool, r: f64) -> f32 {
    if on && mode == Mode::Third && !top {
        r as f32
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
pub fn follow(
    defs: Res<Defs>,
    view: Res<View>,
    play: Option<Res<Play>>,
    models: Option<Res<ModelLibrary>>,
    mut table: ResMut<Table>,
    mut cut: ResMut<Cutaway>,
    mut materials: ResMut<Assets<World>>,
    mut frame: ResMut<material::frame::Frame>,
    cams: Query<&Transform, (With<Camera3d>, Without<super::minimap::PlanCamera>)>,
) {
    let walkers = play.as_deref().map(|p| p.tramplers(16.0, 5)).unwrap_or_default();
    frame.grass(&walkers, &defs.flora.grass);
    let extra = models.as_deref().map_or(&[][..], ModelLibrary::all_materials);

    let indoor_box = (cut.on || view.cam.top.is_some()).then(|| play.as_deref().and_then(play::below::indoor_cut_box)).flatten();
    if indoor_box.is_some() || cut.indoor_active {
        material::set_indoor_cut(&mut table, extra, &mut materials, indoor_box);
        cut.indoor_active = indoor_box.is_some();
    }

    let top = view.cam.top.is_some();
    frame.contact = if view.mode == Mode::Third && !top && view.body.is_some() { view.body_contact } else { Vec4::ZERO };
    let r = radius(cut.on, view.mode, top, defs.ui.cutaway_radius);
    let fade = defs.camera.foliage_fade_m as f32;
    let foliage_r = radius(true, view.mode, top, defs.camera.foliage_fade_m);
    if r == 0.0 && foliage_r == 0.0 && !cut.cutting && !cut.fading {
        return;
    }
    let walker = to_bevy(view.body.filter(|_| view.mode == Mode::Third && !top).unwrap_or_else(|| view.cam.eye(defs.camera.top_height)));
    let camera = cams.iter().map(|t| t.translation).next().unwrap_or(walker);
    let solid = (r > 0.0 || cut.cutting).then_some(r);
    let foliage = (foliage_r > 0.0 || cut.fading).then_some((foliage_r, fade));
    material::cut(&table, extra, &mut materials, &mut frame, walker, camera, solid, foliage);
    cut.cutting = r > 0.0;
    cut.fading = foliage_r > 0.0;
}
