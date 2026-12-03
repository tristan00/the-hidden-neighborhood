use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;

use crate::drive::{line_length, Driver, TICK};
use crate::engine::ModelRegistry;
use crate::geom::to_bevy;
use crate::people::{Act, Doing};
use crate::Settings;

use super::{SandboxMap, SandboxTown};

pub(super) fn when(day_of_year: u16, hour: f32) -> String {
    let mut day = day_of_year.clamp(1, 365) as u32;
    let mut month = 1;
    for len in [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if day <= len {
            break;
        }
        day -= len;
        month += 1;
    }
    let minutes = (hour * 60.0).round() as u32 % (24 * 60);
    format!("2023-{month:02}-{day:02}T{:02}:{:02}", minutes / 60, minutes % 60)
}

#[derive(Component)]
pub(super) struct Stroll {
    path: Vec<MapVec2>,
    at: f32,
    pace: f32,
    side: f32,
}

#[derive(Component)]
pub(super) struct Standing(sim::motion::Other);

pub(super) fn crowd_around(
    time: Res<Time>,
    mut acc: Local<f32>,
    mut driver: ResMut<Driver>,
    walkers: Query<(), With<Stroll>>,
    people: Query<(&Standing, &Transform)>,
) {
    if walkers.is_empty() {
        return;
    }
    *acc += time.delta_secs();
    if *acc < TICK {
        return;
    }
    *acc = 0.0;
    let others = people
        .iter()
        .map(|(s, tf)| {
            let to = tf.rotation * Vec3::NEG_Z;
            sim::motion::Other { at: sim::motion::Vec3::at(MapVec2::new(tf.translation.x, -tf.translation.z), tf.translation.y), heading: (-to.z).atan2(to.x), ..s.0.clone() }
        })
        .collect();
    driver.around = std::sync::Arc::new(driver.around.with(others));
}

pub(super) fn stroll(time: Res<Time>, map: Res<SandboxMap>, mut q: Query<(&mut Stroll, &mut Transform)>) {
    let dt = time.delta_secs();
    for (mut s, mut tf) in &mut q {
        let whole = line_length(&s.path);
        s.at = (s.at + s.pace * dt).rem_euclid(whole * 2.0);
        let back = s.at > whole;
        let mut left = if back { 2.0 * whole - s.at } else { s.at };
        let Some(w) = s.path.windows(2).find(|w| {
            let l = line_length(w);
            let here = left <= l;
            if !here {
                left -= l;
            }
            here
        }) else { continue };
        let l = line_length(w).max(1e-4);
        let (dx, dy) = ((w[1].x - w[0].x) / l, (w[1].y - w[0].y) / l);
        let p = MapVec2::new(w[0].x + dx * left - dy * s.side, w[0].y + dy * left + dx * s.side);
        let (dx, dy) = if back { (-dx, -dy) } else { (dx, dy) };
        let k = 1.0 - (-6.0 * dt).exp();
        let to = to_bevy(p, map.0.walking_height(p));
        tf.translation = if tf.translation.distance(to) > 3.0 { to } else { tf.translation.lerp(to, k) };
        tf.rotation = tf.rotation.slerp(Quat::from_rotation_y((-dx).atan2(dy)), k);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_town(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    registry: Res<ModelRegistry>,
    town: Option<Res<SandboxTown>>,
    map: Res<SandboxMap>,
    settings: Res<Settings>,
    mut fleet: ResMut<crate::car::Fleet>,
    world: Res<crate::scene::IndoorMat>,
) {
    let Some(town) = town else { return };
    let away = |p: MapVec2, r: f32| settings.fixed_camera.is_none_or(|(x, y, _)| (p.x - x).hypot(p.y - y) > r);
    for (_, c) in crate::drive::town_cars(&map.0, &town.0).filter(|(_, c)| away(c.parking.pos(), c.length_m * 0.5 + 6.0)) {
        let parked = crate::car::Parked::new(&map.0, c.parking.pos(), c.parking.heading(), c.length_m, c.width_m, c.look);
        fleet.spawn(&mut commands, &mut meshes, &parked);
    }
    let mut outside = 0;
    let people = crate::drive::town_people(&map.0, &town.0).into_iter().filter(|(_, r)| away(r.start_pos, 6.0)).map(|(i, r)| (i, r, None));
    for (i, r, path) in people.chain(crate::drive::town_walkers(&town.0).map(|(i, r, path)| (i, r, Some(path.clone())))) {
        let at = Transform::from_translation(to_bevy(r.start_pos, map.0.walking_height(r.start_pos))).with_rotation(Quat::from_rotation_y((-r.start_facing.x).atan2(r.start_facing.y)));
        if let sim::humans::StartPosture::Sitting { seat } = r.start_posture {
            let chair = &town.0.things[seat as usize];
            commands.spawn((Mesh3d(meshes.add(crate::furnishings::mesh(chair, 0, 0.0, false).0.into_mesh())), MeshMaterial3d(world.world.clone()), crate::furnishings::transform(chair, &map.0, false)));
        }
        let Some(e) = registry.spawn(&mut commands, &crate::people::model_id(r.look, r.age, r.height_m), r.height_m, at, &r.name) else { continue };
        outside += 1;
        commands.entity(e).insert(Standing(crate::drive::standing(&map.0, i, r)));
        match path {
            Some(path) => commands.entity(e).insert(Stroll { at: line_length(&path) * ((r.look * 37 % 100) as f32 / 100.0), pace: r.walk_mps * (0.9 + (r.look % 20) as f32 * 0.01), side: ((r.look % 9) as f32 - 4.0) * 0.05, path }),
            None => commands.entity(e).insert(Doing { act: r.plan.get(r.start_act).map_or(Act::Stand, |a| crate::people::act_for(a, r.age)), gaze: 0.0 }),
        };
    }
    println!("sandbox: phase 2: {} residents ({outside} outdoors), {} cars", town.0.residents.len(), town.0.cars.len());
}
