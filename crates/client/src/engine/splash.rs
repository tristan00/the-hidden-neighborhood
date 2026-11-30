use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::prelude::*;

use super::anim::LocoIntent;
use super::gait::{Gait, IndividualTraits};

const FADES: usize = 5;
const RIPPLE_EVERY_S: f32 = 0.32;
const RIPPLE_S: f32 = 1.3;
const DROP_S: f32 = 0.55;

#[derive(Component)]
pub struct Wet {
    in_water: bool,
    next: f32,
}

#[derive(Component)]
pub struct Bead {
    age: f32,
    life: f32,
    from: f32,
    grow: f32,
    vel: Vec3,
}

#[derive(Resource)]
pub struct Looks {
    ring: Handle<Mesh>,
    bead: Handle<Mesh>,
    fades: Vec<Handle<StandardMaterial>>,
}

impl FromWorld for Looks {
    fn from_world(world: &mut World) -> Looks {
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        let ring = meshes.add(Annulus::new(0.96, 1.0).mesh().build().rotated_by(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)));
        let bead = meshes.add(Sphere::new(1.0).mesh().ico(1).expect("a bead"));
        let mut mats = world.resource_mut::<Assets<StandardMaterial>>();
        let fade = |k: usize| StandardMaterial { base_color: Color::srgba(0.85, 0.92, 0.96, 0.32 * (1.0 - k as f32 / FADES as f32)), alpha_mode: AlphaMode::Blend, perceptual_roughness: 0.2, cull_mode: None, ..default() };
        let fades = (0..FADES).map(|k| mats.add(fade(k))).collect();
        Looks { ring, bead, fades }
    }
}

#[allow(clippy::type_complexity)]
pub fn splash(
    time: Res<Time>,
    looks: Res<Looks>,
    mut commands: Commands,
    mut animals: Query<(Entity, &LocoIntent, &IndividualTraits, &Gait, &Transform, Option<&mut Wet>), Without<Bead>>,
    mut beads: Query<(Entity, &mut Bead, &mut Transform, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    let (t, dt) = (time.elapsed_secs(), time.delta_secs());
    let cast = |commands: &mut Commands, mesh: &Handle<Mesh>, at: Vec3, b: Bead| {
        let look = (Mesh3d(mesh.clone()), MeshMaterial3d(looks.fades[0].clone()), NotShadowCaster, NotShadowReceiver);
        commands.spawn((look, Transform::from_translation(at).with_scale(Vec3::splat(b.from)), b));
    };
    for (e, li, traits, gait, tr, wet) in &mut animals {
        let size = traits.0.length_m();
        let Some(mut wet) = wet else {
            commands.entity(e).insert(Wet { in_water: false, next: 0.0 });
            continue;
        };
        let burst = |commands: &mut Commands, at: Vec3, n: u32, up: f32, out: f32| {
            for k in 0..n {
                let a = t * 37.0 + k as f32 * 2.4;
                let vel = Vec3::new(a.cos() * out, up * (0.7 + 0.3 * (a * 3.1).sin()), a.sin() * out) + li.vel * 0.4;
                cast(commands, &looks.bead, at, Bead { age: 0.0, life: DROP_S, from: 0.014 * size, grow: 0.0, vel });
            }
        };
        if gait.motion.shedding() > 0.3 && t >= wet.next {
            burst(&mut commands, tr.translation + Vec3::Y * 0.4 * size, 5, 1.4, 1.1);
            wet.next = t + 0.06;
        }
        let was = std::mem::replace(&mut wet.in_water, li.water.is_some());
        let Some(level) = li.water else { continue };
        let at = tr.translation.with_y(level + 0.012);
        if !was {
            burst(&mut commands, at, 14, 0.9 + 0.5 * li.speed, 0.5 + 0.35 * li.speed);
        }
        if t >= wet.next {
            cast(&mut commands, &looks.ring, at, Bead { age: 0.0, life: RIPPLE_S, from: 0.35 * size, grow: 0.35 + 0.3 * li.speed, vel: Vec3::ZERO });
            wet.next = t + RIPPLE_EVERY_S / (0.5 + li.speed);
        }
    }
    for (e, mut b, mut tr, mut mat) in &mut beads {
        b.age += dt;
        if b.age >= b.life {
            commands.entity(e).despawn();
            continue;
        }
        if b.vel != Vec3::ZERO {
            b.vel.y -= super::gait::G * dt;
            tr.translation += b.vel * dt;
        }
        tr.scale = Vec3::splat(b.from + b.grow * b.age);
        mat.0 = looks.fades[((b.age / b.life) * FADES as f32) as usize].clone();
    }
}
