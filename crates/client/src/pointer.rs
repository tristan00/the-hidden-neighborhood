use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use sim::map::{MapData, Vec2 as MapVec2};

use crate::camera::FollowCamera;
use crate::drive::Driver;
use crate::geom::to_bevy;
use crate::sandbox::SandboxMap;
use crate::Settings;

const ARRIVED_M: f32 = 0.4;
const STUCK_S: f32 = 2.0;
const PICK_RANGE_M: f32 = 400.0;

#[derive(Resource, Default)]
pub struct Pointer {
    pub captured: bool,
    pub look: Vec2,
    pub goal: Option<Goal>,
    pub mark: Option<MapVec2>,
    resume: bool,
}

impl Pointer {
    pub fn shown(&self) -> Option<MapVec2> {
        self.goal.map(|g| g.at).or(self.mark)
    }
}

#[derive(Clone, Copy)]
pub struct Goal {
    pub at: MapVec2,
    run: bool,
    best: f32,
    since: f32,
}

impl Pointer {
    pub fn go(&mut self, at: MapVec2, run: bool) {
        self.goal = Some(Goal { at, run, best: f32::MAX, since: 0.0 });
    }

    pub fn steer(&mut self, pos: MapVec2, dt: f32) -> Option<(MapVec2, bool)> {
        let g = self.goal.as_mut()?;
        let (dx, dy) = (g.at.x - pos.x, g.at.y - pos.y);
        let d = dx.hypot(dy);
        g.since += dt;
        if d < g.best - 0.05 {
            g.best = d;
            g.since = 0.0;
        }
        if d < ARRIVED_M || g.since > STUCK_S {
            self.goal = None;
            return None;
        }
        Some((MapVec2::new(dx / d, dy / d), g.run))
    }
}

#[derive(Component)]
struct GoalMarker;

pub struct PointerPlugin;

impl Plugin for PointerPlugin {
    fn build(&self, app: &mut App) {
        let captured = !app.world().resource::<Settings>().scripted();
        app.insert_resource(Pointer { captured, ..default() })
            .add_systems(Startup, spawn_marker)
            .add_systems(Update, (grab, pick, show_goal).chain().before(crate::sandbox::drive_player));
    }
}

fn spawn_marker(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    commands.spawn((
        Mesh3d(meshes.add(Annulus::new(0.22, 0.32).mesh().resolution(32))),
        MeshMaterial3d(mats.add(StandardMaterial { base_color: Color::srgba(1.0, 0.85, 0.3, 0.9), emissive: LinearRgba::rgb(2.0, 1.5, 0.4), unlit: true, alpha_mode: AlphaMode::Blend, ..default() })),
        Transform::from_rotation(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
        Visibility::Hidden,
        GoalMarker,
    ));
}

fn grab(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    mut pointer: ResMut<Pointer>,
    mut window: Query<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
) {
    let Ok((w, mut cursor)) = window.single_mut() else { return };
    if keys.just_pressed(KeyCode::Escape) {
        pointer.captured = !pointer.captured;
    }
    if !w.focused && pointer.captured {
        pointer.captured = false;
        pointer.resume = true;
    } else if w.focused && pointer.resume {
        pointer.captured = true;
        pointer.resume = false;
    }
    pointer.look = if pointer.captured || mouse.pressed(MouseButton::Right) { motion.delta } else { Vec2::ZERO };
    let grab_mode = if pointer.captured { CursorGrabMode::Locked } else { CursorGrabMode::None };
    if cursor.grab_mode != grab_mode {
        cursor.grab_mode = grab_mode;
        cursor.visible = !pointer.captured;
    }
}

fn pick(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    map: Res<SandboxMap>,
    frame: Query<&bevy::ui::RelativeCursorPosition, With<crate::minimap::Frame>>,
    window: Query<&Window, With<PrimaryWindow>>,
    cam: Query<(&Camera, &GlobalTransform), With<FollowCamera>>,
    mut pointer: ResMut<Pointer>,
) {
    if pointer.captured || !mouse.just_pressed(MouseButton::Left) || frame.iter().any(|f| f.cursor_over) {
        return;
    }
    let (Ok(w), Ok((camera, at))) = (window.single(), cam.single()) else { return };
    let Some(ray) = w.cursor_position().and_then(|c| camera.viewport_to_world(at, c).ok()) else { return };
    if let Some(hit) = ground_hit(&map.0, ray.origin, *ray.direction) {
        pointer.go(hit, keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    }
}

fn ground_hit(map: &MapData, from: Vec3, dir: Vec3) -> Option<MapVec2> {
    let mut t = 0.0;
    while t < PICK_RANGE_M {
        let p = from + dir * t;
        let xy = MapVec2::new(p.x, -p.z);
        if xy.x < 0.0 || xy.y < 0.0 || xy.x > map.width || xy.y > map.height {
            if dir.y >= 0.0 || p.y < -50.0 {
                return None;
            }
        } else if p.y <= map.surface_height(xy) {
            return Some(xy);
        }
        t += 0.1 + t * 0.004;
    }
    None
}

fn show_goal(time: Res<Time>, pointer: Res<Pointer>, driver: Res<Driver>, mut q: Query<(&mut Transform, &mut Visibility), With<GoalMarker>>) {
    let Ok((mut t, mut vis)) = q.single_mut() else { return };
    let Some(at) = pointer.shown() else {
        *vis = Visibility::Hidden;
        return;
    };
    *vis = Visibility::Inherited;
    t.translation = to_bevy(at, driver.world.map().surface_height(at) + 0.03);
    t.scale = Vec3::splat(1.0 + 0.12 * (time.elapsed_secs() * 5.0).sin());
}
