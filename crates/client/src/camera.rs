//! Follow camera: orbits the player at the animal's own eye level, so a hedge is a wall and a
//! streetlamp a tower. Q/E or right-mouse drag turns it, mouse wheel zooms. Movement input is
//! relative to the camera yaw (see `input.rs`).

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
    /// Rotation about the vertical axis; 0 = camera south of the animal looking north.
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    /// Height of the point the camera looks at: the animal's head, not the sky.
    pub eye: f32,
}

impl Default for CameraRig {
    fn default() -> Self {
        CameraRig { yaw: 0.0, pitch: 0.22, distance: 3.3, eye: 0.38 }
    }
}

/// Forces the camera to a fixed pose (screenshots, the gallery); `None` = follow the player.
#[derive(Resource, Default)]
pub struct CameraOverride(pub Option<Transform>);

#[derive(Component)]
pub struct FollowCamera;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        let settings = app.world().resource::<Settings>();
        let size = crate::models::species_length_m(settings.species.data_id());
        // Close behind a small animal, a little farther behind a big one.
        let distance = settings.cam_distance.unwrap_or((size * 5.5).clamp(1.4, 4.5)).clamp(MIN_DISTANCE, 40.0);
        app.insert_resource(CameraRig { distance, eye: (size * 0.65).clamp(0.2, 0.6), ..default() })
            .init_resource::<CameraOverride>()
            .add_systems(Startup, spawn_camera)
            .add_systems(Update, (control_camera, follow_player).chain());
    }
}

/// Closest the camera may come to the animal.
const MIN_DISTANCE: f32 = 1.0;

pub(crate) fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Camera3d {
            // The style post pass reads the depth buffer as a texture.
            depth_texture_usages: (bevy::render::render_resource::TextureUsages::RENDER_ATTACHMENT | bevy::render::render_resource::TextureUsages::TEXTURE_BINDING).into(),
            ..default()
        },
        Projection::Perspective(PerspectiveProjection { fov: 1.0, near: 0.05, ..default() }),
        Transform::from_xyz(100.0, 1.0, -50.0),
        // Distance haze gives the street depth; its colour follows the sky (see `lighting.rs`).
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
        return; // the wheel and drag belong to the blueprint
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

/// How far (0..1) along `target -> target + offset` the camera can go before the line of sight
/// passes through a building. Keeps walls and roofs from hiding the animal.
fn clear_fraction(session: &Session, target: Vec3, offset: Vec3) -> f32 {
    let map = session.sim().map();
    const STEPS: u32 = 16;
    for i in 1..=STEPS {
        let f = i as f32 / STEPS as f32;
        let p = target + offset * f;
        let q = sim::map::Vec2::new(p.x, -p.z);
        let hit = map.buildings.iter().any(|b| b.height > p.y - 0.3 && inside(q, &b.footprint));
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
    // Ease toward the desired spot so small stutters do not shake the view.
    let k = 1.0 - (-14.0 * time.delta_secs()).exp();
    t.translation = t.translation.lerp(desired, k);
    t.look_at(target, Vec3::Y);
}
