//! The player animal: a chunky low-poly model that follows the sim body (interpolated
//! between 20 Hz ticks), with a leg cycle, tail sway and a lower stance when sneaking.

use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;
use sim::species::Species;
use sim::Gait;

use crate::geom::to_bevy;
use crate::session::Session;
use crate::Settings;

#[derive(Component)]
pub struct PlayerAnimal {
    /// Walk-cycle phase in radians.
    phase: f32,
    /// Smoothed 0..1 "how fast am I moving" for animation blending.
    pace: f32,
    sneak: f32,
    last: Vec3,
}

#[derive(Component)]
struct Leg {
    /// Front/back and left/right set the phase offset.
    phase_offset: f32,
}

#[derive(Component)]
struct Tail;

#[derive(Component)]
struct BodyRoot;

pub struct AnimalPlugin;

impl Plugin for AnimalPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_player)
            .add_systems(Update, (sync_player, animate).chain());
    }
}

struct Look {
    fur: Color,
    belly: Color,
    mask: Color,
    tail: Color,
    tail_tip: Color,
    /// Overall scale (raccoon = 1).
    scale: f32,
    tail_len: f32,
    tail_thick: f32,
}

fn look(species: Species) -> Look {
    let c = |r: u8, g: u8, b: u8| Color::srgb_u8(r, g, b);
    match species {
        Species::Raccoon => Look {
            fur: c(122, 122, 128),
            belly: c(168, 166, 160),
            mask: c(38, 38, 44),
            tail: c(112, 108, 108),
            tail_tip: c(40, 40, 44),
            scale: 1.0,
            tail_len: 0.42,
            tail_thick: 0.13,
        },
        Species::Fox => Look {
            fur: c(206, 106, 40),
            belly: c(238, 226, 208),
            mask: c(58, 40, 34),
            tail: c(214, 112, 44),
            tail_tip: c(244, 240, 232),
            scale: 1.0,
            tail_len: 0.5,
            tail_thick: 0.14,
        },
        Species::Possum => Look {
            fur: c(150, 146, 138),
            belly: c(214, 208, 196),
            mask: c(96, 90, 86),
            tail: c(190, 150, 150),
            tail_tip: c(190, 150, 150),
            scale: 0.85,
            tail_len: 0.36,
            tail_thick: 0.05,
        },
        Species::Rat => Look {
            fur: c(112, 88, 70),
            belly: c(176, 150, 130),
            mask: c(96, 74, 60),
            tail: c(212, 164, 158),
            tail_tip: c(212, 164, 158),
            scale: 0.5,
            tail_len: 0.5,
            tail_thick: 0.04,
        },
        Species::Marten => Look {
            fur: c(104, 68, 44),
            belly: c(232, 200, 140),
            mask: c(80, 52, 36),
            tail: c(86, 56, 38),
            tail_tip: c(60, 40, 30),
            scale: 0.85,
            tail_len: 0.5,
            tail_thick: 0.09,
        },
    }
}

fn spawn_player(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    session: Res<Session>,
    settings: Res<Settings>,
) {
    let l = look(settings.species);
    let mut mat = |col: Color| mats.add(StandardMaterial { base_color: col, perceptual_roughness: 0.95, ..default() });
    let (fur, belly, mask, tail, tip) = (mat(l.fur), mat(l.belly), mat(l.mask), mat(l.tail), mat(l.tail_tip));
    let eye = mats.add(StandardMaterial {
        base_color: Color::WHITE,
        emissive: LinearRgba::rgb(2.5, 2.4, 1.8),
        ..default()
    });

    let spawn = session.cur;
    let h = session.heading;
    let yaw = (-h.x).atan2(h.y); // local -Z faces the heading (bevy z = -north)
    let root = commands
        .spawn((
            PlayerAnimal { phase: 0.0, pace: 0.0, sneak: 0.0, last: to_bevy(spawn, 0.0) },
            Transform::from_translation(to_bevy(spawn, 0.0))
                .with_rotation(Quat::from_rotation_y(yaw))
                .with_scale(Vec3::splat(l.scale)),
            Visibility::default(),
            Name::new("player animal"),
        ))
        .id();

    // Everything is modelled facing -Z, standing on y = 0, ~0.6 m long.
    let cube = |m: &mut Assets<Mesh>, x: f32, y: f32, z: f32| m.add(Cuboid::new(x, y, z));
    let body_root = commands.spawn((BodyRoot, Transform::from_xyz(0.0, 0.0, 0.0), Visibility::default())).id();
    commands.entity(root).add_child(body_root);

    let parts: Vec<(Handle<Mesh>, Handle<StandardMaterial>, Vec3)> = vec![
        (cube(&mut meshes, 0.30, 0.26, 0.56), fur.clone(), Vec3::new(0.0, 0.26, 0.0)), // torso
        (cube(&mut meshes, 0.24, 0.10, 0.40), belly.clone(), Vec3::new(0.0, 0.17, 0.0)), // belly
        (cube(&mut meshes, 0.26, 0.24, 0.24), fur.clone(), Vec3::new(0.0, 0.36, -0.36)), // head
        (cube(&mut meshes, 0.27, 0.09, 0.10), mask.clone(), Vec3::new(0.0, 0.38, -0.44)), // mask band
        (cube(&mut meshes, 0.10, 0.09, 0.12), belly.clone(), Vec3::new(0.0, 0.32, -0.52)), // snout
        (cube(&mut meshes, 0.04, 0.04, 0.04), mask.clone(), Vec3::new(0.0, 0.34, -0.585)), // nose
        (cube(&mut meshes, 0.07, 0.10, 0.04), fur.clone(), Vec3::new(-0.09, 0.51, -0.34)), // ears
        (cube(&mut meshes, 0.07, 0.10, 0.04), fur.clone(), Vec3::new(0.09, 0.51, -0.34)),
    ];
    for (m, mt, at) in parts {
        let e = commands.spawn((Mesh3d(m), MeshMaterial3d(mt), Transform::from_translation(at))).id();
        commands.entity(body_root).add_child(e);
    }
    for sx in [-1.0, 1.0] {
        let e = commands
            .spawn((
                Mesh3d(meshes.add(Sphere::new(0.022))),
                MeshMaterial3d(eye.clone()),
                Transform::from_xyz(0.07 * sx, 0.40, -0.485),
            ))
            .id();
        commands.entity(body_root).add_child(e);
    }
    // Legs pivot at the hip so rotating swings them.
    let leg_mesh = meshes.add(Cuboid::new(0.07, 0.17, 0.08));
    for (i, (sx, sz)) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].into_iter().enumerate() {
        let off = if (sx * sz) > 0.0 { 0.0 } else { std::f32::consts::PI };
        let pivot = commands
            .spawn((
                Leg { phase_offset: off + if i > 1 { 0.0 } else { 0.0 } },
                Transform::from_xyz(0.11 * sx, 0.17, 0.19 * sz),
                Visibility::default(),
            ))
            .id();
        let foot = commands
            .spawn((
                Mesh3d(leg_mesh.clone()),
                MeshMaterial3d(fur.clone()),
                Transform::from_xyz(0.0, -0.085, 0.0),
            ))
            .id();
        commands.entity(pivot).add_child(foot);
        commands.entity(body_root).add_child(pivot);
    }
    // Tail: pivot at the rump, a thick base and a coloured tip.
    let tail_pivot = commands
        .spawn((Tail, Transform::from_xyz(0.0, 0.32, 0.27), Visibility::default()))
        .id();
    let t_main = commands
        .spawn((
            Mesh3d(meshes.add(Cuboid::new(l.tail_thick, l.tail_thick, l.tail_len * 0.7))),
            MeshMaterial3d(tail),
            Transform::from_xyz(0.0, 0.0, l.tail_len * 0.35),
        ))
        .id();
    let t_tip = commands
        .spawn((
            Mesh3d(meshes.add(Cuboid::new(l.tail_thick * 0.9, l.tail_thick * 0.9, l.tail_len * 0.3))),
            MeshMaterial3d(tip),
            Transform::from_xyz(0.0, 0.0, l.tail_len * 0.85),
        ))
        .id();
    commands.entity(tail_pivot).add_children(&[t_main, t_tip]);
    commands.entity(body_root).add_child(tail_pivot);
}

/// Place the animal at the interpolated sim position and turn it toward its heading.
fn sync_player(
    session: Res<Session>,
    fixed: Res<Time<Fixed>>,
    time: Res<Time>,
    mut q: Query<(&mut Transform, &mut PlayerAnimal)>,
) {
    let Ok((mut t, mut a)) = q.single_mut() else { return };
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
    a.pace += (moving - a.pace) * (1.0 - (-10.0 * dt).exp());
    let sneak_target = if session.gait == Some(Gait::Sneak) { 1.0 } else { 0.0 };
    a.sneak += (sneak_target - a.sneak) * (1.0 - (-8.0 * dt).exp());
    a.phase += speed * 5.0 * dt;
}

fn animate(
    time: Res<Time>,
    player: Query<&PlayerAnimal>,
    mut legs: Query<(&mut Transform, &Leg), (Without<Tail>, Without<BodyRoot>)>,
    mut tail: Query<&mut Transform, (With<Tail>, Without<BodyRoot>)>,
    mut body: Query<&mut Transform, With<BodyRoot>>,
) {
    let Ok(a) = player.single() else { return };
    for (mut t, leg) in &mut legs {
        let swing = (a.phase + leg.phase_offset).sin() * 0.7 * a.pace.min(1.3);
        t.rotation = Quat::from_rotation_x(swing);
    }
    let sway = (time.elapsed_secs() * 2.0).sin() * 0.25;
    for mut t in &mut tail {
        // Tail trails behind (+Z), lifting slightly with pace; sneaking lowers it.
        let lift = -0.15 + 0.15 * a.pace.min(1.0) - 0.25 * a.sneak;
        t.rotation = Quat::from_rotation_y(sway * (1.0 - 0.5 * a.pace.min(1.0))) * Quat::from_rotation_x(lift);
    }
    for mut t in &mut body {
        let bob = (a.phase * 2.0).sin().abs() * 0.03 * a.pace.min(1.3);
        t.translation.y = bob - 0.08 * a.sneak;
    }
}
