
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;

use crate::animal::PlayerAnimal;
use crate::session::Session;
use crate::ui::overhead::Overhead;
use crate::Settings;

#[derive(Resource)]
pub struct CameraRig {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub eye: f32,
}

impl Default for CameraRig {
    fn default() -> Self {
        CameraRig { yaw: 0.0, pitch: 0.22, distance: 3.3, eye: 0.38 }
    }
}

#[derive(Resource, Default)]
pub struct CameraOverride(pub Option<Transform>);

#[derive(Component)]
pub struct FollowCamera;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        let settings = app.world().resource::<Settings>();
        let size = crate::models::species_length_m(settings.species.data_id());
        let distance = settings.cam_distance.unwrap_or((size * 5.5).clamp(1.4, 4.5)).clamp(MIN_DISTANCE, 40.0);
        app.insert_resource(CameraRig { distance, eye: (size * 0.65).clamp(0.2, 0.6), ..default() })
            .init_resource::<CameraOverride>()
            .add_systems(Startup, spawn_camera)
            .add_systems(Update, (control_camera, follow_player).chain());
    }
}

const MIN_DISTANCE: f32 = 1.0;

pub fn fixed_pose(settings: &Settings, map: &sim::map::MapData) -> Option<Transform> {
    let (x, y, eye) = settings.fixed_camera?;
    let (heading, pitch) = (settings.heading.to_radians(), settings.cam_pitch.unwrap_or(0.0).to_radians());
    let position = crate::geom::to_bevy(sim::map::Vec2::new(x, y), map.ground_height(sim::map::Vec2::new(x, y)) + eye);
    let forward = Vec3::new(heading.sin() * pitch.cos(), -pitch.sin(), -heading.cos() * pitch.cos());
    let up = Vec3::new(heading.sin() * pitch.sin(), pitch.cos(), -heading.cos() * pitch.sin());
    Some(Transform::from_translation(position).looking_to(forward, up))
}

pub(crate) fn spawn_camera(mut commands: Commands, settings: Res<Settings>) {
    commands.spawn((
        Camera3d {
            depth_texture_usages: (bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT | bevy::render::render_resource::TextureUsages::TEXTURE_BINDING).into(),
            ..default()
        },
        Projection::Perspective(PerspectiveProjection { fov: settings.cam_fov.map_or(1.0, f32::to_radians), near: 0.05, ..default() }),
        Transform::from_xyz(100.0, 1.0, -50.0),
        DistanceFog {
            color: Color::srgb(0.03, 0.04, 0.095),
            falloff: FogFalloff::from_visibility_squared(260.0),
            ..default()
        },
        Bloom { intensity: 0.12, ..Bloom::NATURAL },
        bevy::render::view::ColorGrading::default(),
        FollowCamera,
    ));
}

fn control_camera(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    overhead: Res<Overhead>,
    mut rig: ResMut<CameraRig>,
) {
    if overhead.on {
        return;
    }
    let dt = time.delta_secs();
    let turn = keys.pressed(KeyCode::KeyE) as i32 - keys.pressed(KeyCode::KeyQ) as i32;
    rig.yaw += turn as f32 * 1.8 * dt;
    if mouse.pressed(MouseButton::Right) {
        rig.yaw -= motion.delta.x * 0.005;
        rig.pitch = (rig.pitch + motion.delta.y * 0.004).clamp(0.02, 1.35);
    }
    rig.distance = (rig.distance - scroll.delta.y * 0.5).clamp(MIN_DISTANCE, 40.0);
}

fn clear_fraction(session: &Session, target: Vec3, offset: Vec3) -> f32 {
    let map = session.sim().map();
    const STEPS: u32 = 16;
    for i in 1..=STEPS {
        let f = i as f32 / STEPS as f32;
        let p = target + offset * f;
        let q = sim::map::Vec2::new(p.x, -p.z);
        let hit = p.y < map.ground_height(q) + 0.2 || map.buildings.iter().any(|b| sim::map::roof_height(b, q) > p.y - 0.3 && inside(q, &b.footprint));
        if hit {
            return ((i - 1) as f32 / STEPS as f32).max(0.2);
        }
    }
    1.0
}

fn inside(p: sim::map::Vec2, poly: &[sim::map::Vec2]) -> bool {
    let mut in_ = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            in_ = !in_;
        }
        j = i;
    }
    in_
}

pub(crate) fn follow_player(
    session: Res<Session>,
    rig: Res<CameraRig>,
    forced: Res<CameraOverride>,
    time: Res<Time>,
    player: Query<&Transform, (With<PlayerAnimal>, Without<FollowCamera>)>,
    mut cam: Query<&mut Transform, With<FollowCamera>>,
) {
    let (Ok(p), Ok(mut t)) = (player.single(), cam.single_mut()) else { return };
    if let Some(pose) = forced.0 {
        *t = pose;
        return;
    }
    let target = p.translation + Vec3::Y * rig.eye;
    let offset = Vec3::new(
        rig.yaw.sin() * rig.pitch.cos(),
        rig.pitch.sin(),
        rig.yaw.cos() * rig.pitch.cos(),
    ) * rig.distance;
    let mut desired = target + offset * clear_fraction(&session, target, offset);
    desired.y = desired.y.max(0.15);
    let k = 1.0 - (-14.0 * time.delta_secs()).exp();
    t.translation = t.translation.lerp(desired, k);
    t.look_at(target, Vec3::Y);
}

#[cfg(test)]
mod fixed_camera_tests {
    use super::*;

    #[test]
    fn geographic_camera_keeps_ground_relative_pose_despite_obstructions() {
        let settings = crate::parse_args(["--sandbox", "--fixed-camera", "2,3,1.7", "--heading", "90", "--cam-pitch", "0", "--cam-fov", "33.4"].into_iter().map(str::to_owned)).unwrap();
        assert_eq!(settings.cam_fov, Some(33.4));
        let mut map = sim::map::test_map();
        map.terrain = Some(area::Terrain { origin: area::Vec2::new(0.0, 0.0), spacing_m: 10.0, width: 2, height: 2, elevations_m: vec![Some(12.0); 4], reference_m: 10.0 });
        map.buildings.push(sim::map::Building::new(sim::map::BuildingKind::House, vec![sim::map::Vec2::new(0.0, 0.0), sim::map::Vec2::new(8.0, 0.0), sim::map::Vec2::new(8.0, 8.0), sim::map::Vec2::new(0.0, 8.0)], 20.0));
        let pose = fixed_pose(&settings, &map).unwrap();
        assert!(pose.translation.distance(Vec3::new(2.0, 3.7, -3.0)) < 0.0001);
        assert!(pose.forward().dot(Vec3::X) > 0.999);
        let mut overhead = settings.clone();
        overhead.cam_pitch = Some(90.0);
        assert!(fixed_pose(&overhead, &map).unwrap().forward().dot(Vec3::NEG_Y) > 0.999);
    }
}
