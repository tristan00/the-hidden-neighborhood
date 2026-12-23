use super::Play;
use crate::assets::ModelLibrary;
use crate::camera::controls::View;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::light::{self, Conditions};
use crate::material::{Table, World};
use bevy::prelude::*;
use sim::kingdom::Dropped;

#[derive(Default)]
pub struct Shown {
    ents: Vec<(u64, Entity)>,
}

const DROP_VIEW_M: f64 = 45.0;
const FOOD_M: f32 = 0.075;
const BUNDLE_M: f32 = 0.7;

fn key_of(dr: &Dropped) -> u64 {
    dr.at.to_bits() ^ dr.p[0].to_bits().rotate_left(17) ^ dr.p[1].to_bits().rotate_left(41) ^ (dr.item.len() as u64).rotate_left(7)
}

fn model_of(dr: &Dropped) -> Option<(&str, f32)> {
    if dr.is_food() {
        Some(("props/apple", FOOD_M))
    } else {
        sim::act::material(&dr.item).map(|m| (m.model.as_str(), BUNDLE_M))
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut commands: Commands,
    play: Res<Play>,
    view: Res<View>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    table: Res<Table>,
    mut lib: ResMut<ModelLibrary>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<World>>,
    mut shown: Local<Shown>,
) {
    let sim = &play.rec.sim;
    let cam = [view.cam.x, view.cam.y];
    let want: Vec<(u64, &Dropped)> = sim
        .drops
        .iter()
        .filter(|dr| (dr.p[0] - cam[0]).hypot(dr.p[1] - cam[1]) <= DROP_VIEW_M)
        .map(|dr| (key_of(dr), dr))
        .collect();
    shown.ents.retain(|(k, e)| {
        let keep = want.iter().any(|(w, _)| w == k);
        if !keep {
            commands.entity(*e).despawn();
        }
        keep
    });
    let missing: Vec<&(u64, &Dropped)> = want.iter().filter(|(k, _)| !shown.ents.iter().any(|(s, _)| s == k)).collect();
    if missing.is_empty() {
        return;
    }
    let lighting = light::lighting(&conditions, &sim.map.meta, &defs.light);
    let place = light::place(&sim.map, &lighting, &defs.light);
    for &&(k, dr) in &missing {
        let Some((key, size_m)) = model_of(dr) else { continue };
        let Some(model) = lib.get_or_load(key, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials) else { continue };
        let span = (model.bounds_max - model.bounds_min).max_element().max(1e-4);
        let scale = size_m / span;
        let g = sim.solids.ground(dr.p).max(dr.z);
        let lift = -model.bounds_min.y * scale;
        let spin = ((k >> 11) % 6283) as f32 * 0.001;
        let xform = Transform::from_translation(to_bevy([dr.p[0], dr.p[1], g]) + Vec3::Y * lift).with_rotation(Quat::from_rotation_y(spin)).with_scale(Vec3::splat(scale));
        let root = commands.spawn((xform, Visibility::Visible, DespawnOnExit(crate::AppState::Playing))).id();
        for part in &model.parts {
            commands.spawn((ChildOf(root), Mesh3d(part.mesh.clone()), MeshMaterial3d(part.mat.clone()), Transform::IDENTITY));
        }
        shown.ents.push((k, root));
    }
}
