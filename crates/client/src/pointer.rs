use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use sim::map::Vec2 as MapVec2;

use crate::drive::Driver;
use crate::geom::to_bevy;
use crate::Settings;

const ARRIVED_M: f32 = 0.4;
const STUCK_S: f32 = 2.0;

#[derive(Resource, Default)]
pub struct Pointer {
    pub captured: bool,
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
            .add_systems(Update, (grab, show_goal).chain().before(crate::controls::read));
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
    dev: Option<Res<crate::devlevel::DevWorld>>,
    mut pointer: ResMut<Pointer>,
    mut window: Query<(&Window, &mut CursorOptions), With<PrimaryWindow>>,
) {
    let Ok((w, mut cursor)) = window.single_mut() else { return };
    if keys.just_pressed(KeyCode::Escape) && !dev.is_some_and(|d| d.playing) {
        pointer.captured = !pointer.captured;
    }
    if !w.focused && pointer.captured {
        pointer.captured = false;
        pointer.resume = true;
    } else if w.focused && pointer.resume {
        pointer.captured = true;
        pointer.resume = false;
    }
    let grab_mode = if pointer.captured { CursorGrabMode::Locked } else { CursorGrabMode::None };
    if cursor.grab_mode != grab_mode {
        cursor.grab_mode = grab_mode;
        cursor.visible = !pointer.captured;
    }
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
