//! Spawns the static neighbourhood: the merged meshes from `world_mesh` with four shared
//! materials. Lighting (sun, moon, sky, lamps) lives in `lighting.rs`.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::map::MapData;

use crate::session::Session;
use crate::world_mesh;

/// The two materials whose colour changes with the time of day.
#[derive(Resource)]
pub struct SceneMats {
    pub lit: Handle<StandardMaterial>,
    pub glow: Handle<StandardMaterial>,
}

/// Streetlamp bulb positions, for the lamp light pool.
#[derive(Resource)]
pub struct Lamps(pub Vec<Vec3>);

/// What the static scene cost: one mesh entity is one draw call.
#[derive(Resource, Clone, Copy, Debug)]
pub struct SceneStats {
    pub draw_calls: usize,
    pub triangles: usize,
}

pub struct ScenePlugin;

impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, build_scene);
    }
}

#[derive(Component)]
pub struct StaticMap;

fn build_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    session: Res<Session>,
) {
    let map: &MapData = session.sim().map();
    let world = world_mesh::build(map);
    let stats = SceneStats { draw_calls: world.mesh_count(), triangles: world.triangles() };

    let solid = mats.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.92,
        reflectance: 0.1,
        ..default()
    });
    let unlit = |mats: &mut Assets<StandardMaterial>| {
        mats.add(StandardMaterial { base_color: Color::WHITE, unlit: true, fog_enabled: true, ..default() })
    };
    let lit = unlit(&mut mats);
    let glow = unlit(&mut mats);
    let water = mats.add(StandardMaterial {
        base_color: Color::WHITE,
        perceptual_roughness: 0.12,
        reflectance: 0.6,
        ..default()
    });

    commands.spawn((StaticMap, NotShadowCaster, Mesh3d(meshes.add(world.ground.into_mesh())), MeshMaterial3d(solid.clone())));
    for layers in world.chunks.into_values() {
        // Flat ground, lit windows, bulbs and water cast no shadows: it saves shadow-pass work and
        // avoids self-shadow acne on surfaces that lie in the ground plane.
        for (geo, mat, casts) in [
            (layers.solid, &solid, true),
            (layers.flat, &solid, false),
            (layers.lit, &lit, false),
            (layers.glow, &glow, false),
            (layers.water, &water, false),
        ] {
            if geo.is_empty() {
                continue;
            }
            let mut e = commands.spawn((StaticMap, Mesh3d(meshes.add(geo.into_mesh())), MeshMaterial3d(mat.clone())));
            if !casts {
                e.insert(NotShadowCaster);
            }
        }
    }
    commands.insert_resource(SceneMats { lit, glow });
    commands.insert_resource(Lamps(world.lamps));
    println!("scene: {} draw calls (static meshes), {} triangles", stats.draw_calls, stats.triangles);
    commands.insert_resource(stats);
}
