//! Follow camera: orbits the player. Q/E or right-mouse drag turns it, mouse wheel zooms.
//! Movement input is relative to the camera yaw (see `input.rs`).

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;

use crate::animal::PlayerAnimal;
use crate::session::Session;
use crate::Settings;

#[derive(Resource)]
pub struct CameraRig {
    /// Rotation about the vertical axis; 0 = camera south of the animal looking north.
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
}

impl Default for CameraRig {
    fn default() -> Self {
        CameraRig { yaw: 0.0, pitch: 0.62, distance: 8.0 }
    }
}

#[derive(Component)]
pub struct FollowCamera;

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        let distance = app.world().resource::<Settings>().cam_distance.clamp(3.0, 40.0);
        app.insert_resource(CameraRig { distance, ..default() })
            .add_systems(Startup, spawn_camera)
            .add_systems(Update, (control_camera, follow_player).chain());
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(100.0, 6.0, -50.0),
        FollowCamera,
    ));
}

fn control_camera(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    mut rig: ResMut<CameraRig>,
) {
    let dt = time.delta_secs();
    let turn = keys.pressed(KeyCode::KeyE) as i32 - keys.pressed(KeyCode::KeyQ) as i32;
    rig.yaw += turn as f32 * 1.8 * dt;
    if mouse.pressed(MouseButton::Right) {
        rig.yaw -= motion.delta.x * 0.005;
        rig.pitch = (rig.pitch + motion.delta.y * 0.004).clamp(0.2, 1.35);
    }
    rig.distance = (rig.distance - scroll.delta.y * 0.8).clamp(3.0, 40.0);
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

fn follow_player(
    session: Res<Session>,
    rig: Res<CameraRig>,
    time: Res<Time>,
    player: Query<&Transform, (With<PlayerAnimal>, Without<FollowCamera>)>,
    mut cam: Query<&mut Transform, With<FollowCamera>>,
) {
    let (Ok(p), Ok(mut t)) = (player.single(), cam.single_mut()) else { return };
    let target = p.translation + Vec3::Y * 0.4;
    let offset = Vec3::new(
        rig.yaw.sin() * rig.pitch.cos(),
        rig.pitch.sin(),
        rig.yaw.cos() * rig.pitch.cos(),
    ) * rig.distance;
    let desired = target + offset * clear_fraction(&session, target, offset);
    // Ease toward the desired spot so small stutters do not shake the view.
    let k = 1.0 - (-14.0 * time.delta_secs()).exp();
    t.translation = t.translation.lerp(desired, k);
    t.look_at(target, Vec3::Y);
}
