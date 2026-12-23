use crate::play::held::{HandProp, Held};
use crate::assets::{LoadedSkinnedModel, ModelLibrary};
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::light::{self, Conditions};
use crate::material::{Table, World};
use crate::play::figures::{choose_clip_and_rate, figure_model_key, figure_scale, social_clip, spawn_skinned_figure, HumanMotion};
use crate::TheMap;
use anyhow::{anyhow, Result};
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::prelude::*;
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub kind: String,
    #[serde(default)]
    pub seed: u64,
    pub age_years: f64,
    pub height_m: f64,
    #[serde(default)]
    pub mass_kg: f64,
    pub position: [f64; 3],
    pub yaw: f64,
    #[serde(default)]
    pub speed: f64,
    pub gait: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub pose: String,
    #[serde(default)]
    pub prop: String,
    #[serde(default)]
    pub time: f64,
}

#[derive(Resource)]
pub struct StudioFigures(pub Vec<Entry>);

pub fn load(list: &Path) -> Result<StudioFigures> {
    let text = std::fs::read_to_string(list).map_err(|e| anyhow!("reading {}: {e}", list.display()))?;
    let entries: Vec<Entry> = serde_json::from_str(&text).map_err(|e| anyhow!("parsing {}: {e}", list.display()))?;
    Ok(StudioFigures(entries))
}

#[allow(clippy::too_many_arguments)]
pub fn spawn(
    mut commands: Commands,
    studio: Option<Res<StudioFigures>>,
    map: Res<TheMap>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    table: Res<Table>,
    mut lib: ResMut<ModelLibrary>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<World>>,
    mut bindposes: ResMut<Assets<SkinnedMeshInverseBindposes>>,
) {
    let Some(studio) = studio else { return };
    let lighting = light::lighting(&conditions, &map.0.meta, &defs.light);
    let place = light::place(&map.0, &lighting, &defs.light);
    let mut pose_buf = Vec::new();
    let mut actors = Vec::new();
    let surfaces = crate::stream::SurfaceIndex::build(&map.0);
    let terrain = map::ground::Ground::new(&map.0);
    for e in &studio.0 {
        if crate::stream::is_vehicle_prop(&e.kind) {
            let key = crate::stream::vehicle_glb_key(&e.kind, 0.0, "");
            let Some(model) = lib.get_or_load(key, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials) else {
                continue;
            };
            let chassis = crate::stream::vehicle::Chassis::fit(&model, 0.0, 0.0, e.height_m);
            let pose = chassis.place([e.position[0], e.position[1]], e.yaw.to_radians(), |p| {
                terrain.as_ref().map_or(0.0, |t| t.at(p)) + surfaces.at(p) + e.position[2]
            });
            let colour = crate::stream::CAR_PALETTE[e.seed as usize % crate::stream::CAR_PALETTE.len()];
            let range = bevy::camera::visibility::VisibilityRange { start_margin: 0.0..0.0, end_margin: 230.0..260.0, use_aabb: false };
            crate::stream::vehicle::spawn_rig(&mut commands, &mut lib, &mut materials, key, &model, pose, colour, e.time * e.speed, range);
            continue;
        }
        let model_key = figure_model_key(&e.kind);
        let Some(model) = lib.get_or_load_skinned(
            &model_key,
            &table,
            &defs,
            &conditions.weather,
            place,
            &mut images,
            &mut meshes,
            &mut materials,
            &mut bindposes,
        ) else {
            continue;
        };
        let yaw = (map::units::DEG_HALF_TURN / 2.0 - e.yaw).to_radians();
        let gz = terrain.as_ref().map_or(0.0, |t| t.at([e.position[0], e.position[1]]))
            + surfaces.at([e.position[0], e.position[1]]);
        let pos = [e.position[0], e.position[1], e.position[2].max(gz)];
        let scale = figure_scale(&e.kind, e.height_m, e.mass_kg, &model);
        let traits = sim::mind::traits::Traits::of(&e.kind, e.age_years.max(0.5), 1.0);
        let (walk_s, run_s) = traits.as_ref().map_or((1.2, 4.0), |tr| (tr.walk, tr.run));
        let (clip_name, playback) = choose_clip_and_rate(&e.mode, &e.gait, e.speed, &e.pose, walk_s, run_s);
        let clip_name = social_clip(clip_name, &e.pose, e.kind == sim::mind::traits::PERSON);
        let clip_name = crate::play::figures::animal_action(&model, clip_name, &e.pose);
        let clip_idx = model.clip(clip_name).or_else(|| model.clip("idle")).unwrap_or(0);
        model.sample_pose(clip_idx, e.time as f32, &mut pose_buf);
        let human_motion = HumanMotion::new(&model, e.seed);
        if let Some(motion) = &human_motion {
            motion.apply(&mut pose_buf, e.time, HumanMotion::amount(clip_name));
        }
        let mut slope_span = None;
        let mut root_xform = Transform::from_translation(to_bevy(pos))
            .with_rotation(Quat::from_rotation_y(yaw as f32))
            .with_scale(Vec3::splat(scale));
        if e.mode.is_empty() || e.mode == "ground" {
            let ground = |p| terrain.as_ref().map_or(0.0, |t| t.at(p)) + surfaces.at(p);
            if let Some(t) = traits.as_ref().ok().filter(|t| !t.person && !t.can_fly && (pos[2] - gz).abs() < 0.25) {
                let hl = (t.length * 0.42).clamp(0.08, 0.75);
                let hw = (t.radius * 0.85).clamp(0.05, 0.35);
                slope_span = Some((yaw, hl, hw));
                let sample = |f: f64, r: f64| ground([pos[0] + f * yaw.cos() + r * yaw.sin(), pos[1] + f * yaw.sin() - r * yaw.cos()]);
                let (pitch, roll) = crate::play::figures::ground_slope_angles(sample(hl, 0.0), sample(-hl, 0.0), sample(0.0, hw), sample(0.0, -hw), hl, hw);
                root_xform.rotation *= Quat::from_rotation_z(pitch) * Quat::from_rotation_x(-roll);
            }
            crate::play::footing::Footing::new(&model).fit(&model, &mut pose_buf, root_xform, clip_name, ground);
        }
        let item = HandProp::select(clip_name, &e.pose, &e.prop, e.kind == sim::mind::traits::PERSON);
        let mut carry = crate::play::carry::Carry::new(&model, crate::play::figures::authored_stride_unit_speed(&model, "walk").unwrap_or(walk_s));
        if let Some(c) = &mut carry {
            c.fit(&model, &mut pose_buf, root_xform, item, clip_idx, e.time as f32, |p| terrain.as_ref().map_or(0.0, |t| t.at(p)) + surfaces.at(p));
        }
        let (root, joints, _) = spawn_skinned_figure(
            &mut commands,
            &mut lib,
            &mut materials,
            &model_key,
            &e.kind,
            e.seed,
            e.age_years,
            &model,
            root_xform,
            &pose_buf,
            None,
        );
        let held = item.and_then(|item| {
            let obj = lib.get_or_load(item.key(), &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials)?;
            item.attach(&mut commands, &model, &joints, &obj)
        });
        if clip_name == "fly" || (pos[2] - gz).abs() < 0.05 {
            let (speed, rate) = if matches!(clip_name, "walk" | "run" | "crouch") {
                let unit = crate::play::figures::authored_stride_unit_speed(&model, clip_name).unwrap_or(1.0);
                (e.speed, e.speed / (unit * scale as f64))
            } else if clip_name == "fly" {
                (e.speed, playback as f64)
            } else {
                (0.0, 1.0)
            };
            actors.push(Actor {
                root, joints, held, carry, initial: root_xform, slope_span, heading: Vec3::new(yaw.cos() as f32, 0.0, -yaw.sin() as f32),
                start: e.time, speed, rate, clip: clip_idx, name: clip_name, human_motion,
                footing: crate::play::footing::Footing::new(&model), model,
            });
        }
    }
    commands.insert_resource(Motion { actors, surfaces, terrain, last: None });
}

struct Actor {
    held: Option<Held>,
    carry: Option<crate::play::carry::Carry>,
    root: Entity,
    joints: Vec<Entity>,
    initial: Transform,
    heading: Vec3,
    slope_span: Option<(f64, f64, f64)>,
    start: f64,
    speed: f64,
    rate: f64,
    clip: usize,
    name: &'static str,
    human_motion: Option<HumanMotion>,
    footing: crate::play::footing::Footing,
    model: LoadedSkinnedModel,
}

#[derive(Resource)]
pub(crate) struct Motion {
    actors: Vec<Actor>,
    surfaces: crate::stream::SurfaceIndex,
    terrain: Option<map::ground::Ground>,
    last: Option<f64>,
}

pub(crate) fn advance(
    shots: Res<super::Shots>,
    mut motion: ResMut<Motion>,
    roots: Res<crate::flora::grass::RootHeights>,
    mut transforms: Query<&mut Transform>,
    mut pose: Local<Vec<Transform>>,
) {
    let Some(shot) = shots.list.get(shots.next) else { return };
    let Motion { actors, surfaces, terrain, last } = &mut *motion;
    if shot.motion_s == *last && !roots.is_changed() {
        return;
    }
    let t = shot.motion_s.unwrap_or_default();
    for actor in actors {
        let animal = actor.slope_span.is_some();
        let ground = |p| {
            let base = terrain.as_ref().map_or(0.0, |grid| grid.at(p)) + surfaces.at(p);
            if animal { roots.at(p, base) } else { base }
        };
        if last.is_none_or(|prev| t < prev || t - prev > 0.2) {
            actor.footing.release();
            if let Some(carry) = &mut actor.carry { carry.release(); }
        }
        let mut root = actor.initial;
        root.translation += actor.heading * (actor.speed * t) as f32;
        if actor.name != "fly" {
            root.translation.y = ground([root.translation.x as f64, -root.translation.z as f64]) as f32;
        }
        if let Some((yaw, hl, hw)) = actor.slope_span {
            let (s, c) = yaw.sin_cos();
            let sample = |f: f64, r: f64| ground([
                root.translation.x as f64 + f * c + r * s, -root.translation.z as f64 + f * s - r * c,
            ]);
            let (pitch, roll) = crate::play::figures::ground_slope_angles(sample(hl, 0.0), sample(-hl, 0.0), sample(0.0, hw), sample(0.0, -hw), hl, hw);
            root.rotation = Quat::from_rotation_y(yaw as f32) * Quat::from_rotation_z(pitch) * Quat::from_rotation_x(-roll);
        }
        let clip_t = (actor.start + actor.rate * t) as f32;
        actor.model.sample_pose(actor.clip, clip_t, &mut pose);
        if let Some(held) = &actor.held {
            held.advance(clip_t, &mut transforms);
        }
        if let Some(motion) = &actor.human_motion {
            motion.apply(&mut pose, actor.start + t, HumanMotion::amount(actor.name));
        }
        if actor.name != "fly" {
            actor.footing.fit(&actor.model, &mut pose, root, actor.name, ground);
        }
        if let Some(carry) = &mut actor.carry {
            carry.fit(&actor.model, &mut pose, root, actor.held.as_ref().map(|h| h.item), actor.clip, clip_t, ground);
        }
        if let Ok(mut transform) = transforms.get_mut(actor.root) {
            *transform = root;
        }
        for (&entity, &local) in actor.joints.iter().zip(pose.iter()) {
            if let Ok(mut transform) = transforms.get_mut(entity) {
                *transform = local;
            }
        }
    }
    *last = shot.motion_s;
}
