//! The player animal: the species' own model (see `models.rs`) at its real size, following the
//! sim body interpolated between 20 Hz ticks, with a walk cycle that follows its actual speed.

use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;
use sim::Gait;

use crate::geom::to_bevy;
use crate::models::{self, Locomotion, ModelKind};
use crate::session::Session;
use crate::Settings;

#[derive(Component)]
pub struct PlayerAnimal {
    last: Vec3,
    /// Walk-cycle radians per metre travelled: short legs take quick little steps.
    stride: f32,
}

pub struct AnimalPlugin;

impl Plugin for AnimalPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_player)
            .add_systems(Update, (sync_player, models::animate_creatures).chain());
    }
}

fn spawn_player(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    session: Res<Session>,
    settings: Res<Settings>,
) {
    let id = settings.species.data_id();
    let size = models::species_length_m(id);
    let h = session.heading;
    let at = Transform::from_translation(to_bevy(session.cur, 0.0)).with_rotation(Quat::from_rotation_y((-h.x).atan2(h.y)));
    let Some(root) = models::spawn_model(&mut commands, &mut meshes, &mut mats, ModelKind::Species(id), size, at, "player animal")
    else {
        panic!("no model for species '{id}'");
    };
    commands.entity(root).insert(PlayerAnimal { last: at.translation, stride: 3.0 / size.max(0.15) });
}

/// Place the animal at the interpolated sim position and turn it toward its heading.
fn sync_player(
    session: Res<Session>,
    fixed: Res<Time<Fixed>>,
    time: Res<Time>,
    mut q: Query<(&mut Transform, &mut PlayerAnimal, &mut Locomotion)>,
) {
    let Ok((mut t, mut a, mut loco)) = q.single_mut() else { return };
    let alpha = fixed.overstep_fraction();
    let p = MapVec2::new(
        session.prev.x + (session.cur.x - session.prev.x) * alpha,
        session.prev.y + (session.cur.y - session.prev.y) * alpha,
    );
    let pos = to_bevy(p, 0.0);
    let dt = time.delta_secs().max(1e-4);
    let speed = pos.distance(a.last) / dt;
    a.last = pos;
    t.translation = pos;

    let h = session.heading;
    let want = Quat::from_rotation_y((-h.x).atan2(h.y));
    let k = 1.0 - (-16.0 * dt).exp();
    t.rotation = t.rotation.slerp(want, k);

    let moving = (speed / 2.5).clamp(0.0, 2.0);
    loco.pace += (moving - loco.pace) * (1.0 - (-10.0 * dt).exp());
    let sneak_target = if session.gait == Some(Gait::Sneak) { 1.0 } else { 0.0 };
    loco.sneak += (sneak_target - loco.sneak) * (1.0 - (-8.0 * dt).exp());
    loco.phase += speed * a.stride * dt;
}
