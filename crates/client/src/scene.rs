//! Spawns the static neighbourhood: the merged meshes from `world_mesh` with four shared
//! materials. Lighting (sun, moon, sky, lamps) lives in `lighting.rs`.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::map::MapData;

use crate::engine::{MatRole, Style, StyleLedger, StyleRole};
use crate::session::Session;
use crate::world_mesh;

/// The two materials whose colour changes with the time of day.
#[derive(Resource)]
pub struct SceneMats {
    pub lit: Handle<StandardMaterial>,
    pub glow: Handle<StandardMaterial>,
    /// Additive light pools on the ground; their strength follows the dark.
    pub pools: Handle<StandardMaterial>,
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
        app.add_systems(Startup, build_scene).add_systems(Update, report_budget);
    }
}

#[derive(Component)]
pub struct StaticMap;

fn build_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    session: Res<Session>,
    style: Res<crate::engine::ActiveStyle>,
    mut ledger: ResMut<StyleLedger>,
) {
    spawn_map(&mut commands, &mut meshes, &mut mats, &mut ledger, &style.0, session.sim().map());
}

/// Spawn the static meshes of `map` and insert `SceneMats`, `Lamps` and `SceneStats`.
pub fn spawn_map(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    ledger: &mut StyleLedger,
    style: &Style,
    map: &MapData,
) {
    let world = world_mesh::build(map);
    let stats = SceneStats { draw_calls: world.mesh_count(), triangles: world.triangles() };

    // Every material is made by the active style (`engine::style::make_material`); nothing here sets a colour or a
    // roughness of its own.
    let solid = ledger.make(mats, style, MatRole::Map);
    let lit = ledger.make(mats, style, MatRole::Lit);
    let glow = ledger.make(mats, style, MatRole::Glow);
    let water = ledger.make(mats, style, MatRole::Water);
    let pools = ledger.make(mats, style, MatRole::Pools);
    if !world.pools.is_empty() {
        commands.spawn((StaticMap, StyleRole(MatRole::Pools), NotShadowCaster, Mesh3d(meshes.add(world.pools.into_mesh())), MeshMaterial3d(pools.clone())));
    }
    commands.spawn((
        StaticMap,
        StyleRole(MatRole::Map),
        NotShadowCaster,
        Mesh3d(meshes.add(world.ground.into_mesh())),
        MeshMaterial3d(solid.clone()),
    ));
    for layers in world.chunks.into_values() {
        // Flat ground, lit windows, bulbs and water cast no shadows: it saves shadow-pass work and
        // avoids self-shadow acne on surfaces that lie in the ground plane.
        for (geo, mat, casts, role) in [
            (layers.solid, &solid, true, Some(MatRole::Map)),
            (layers.flat, &solid, false, Some(MatRole::Map)),
            (layers.lit, &lit, false, Some(MatRole::Lit)),
            (layers.glow, &glow, false, Some(MatRole::Glow)),
            (layers.water, &water, false, Some(MatRole::Water)),
        ] {
            if geo.is_empty() {
                continue;
            }
            let mut e = commands.spawn((StaticMap, Mesh3d(meshes.add(geo.into_mesh())), MeshMaterial3d(mat.clone())));
            if !casts {
                e.insert(NotShadowCaster);
            }
            if let Some(r) = role {
                e.insert(StyleRole(r));
            }
        }
    }
    commands.insert_resource(SceneMats { lit, glow, pools });
    commands.insert_resource(Lamps(world.lamps));
    println!("scene: {} draw calls (static meshes), {} triangles", stats.draw_calls, stats.triangles);
    commands.insert_resource(stats);
}

/// One line, a few seconds in: how many mesh entities (one draw call each) are in view, static and
/// dynamic (player, crew, people, pets, tell markers), against the 500 budget; and how many exist in all.
pub(crate) fn report_budget(
    time: Res<Time>,
    stats: Option<Res<SceneStats>>,
    all: Query<(Has<StaticMap>, &ViewVisibility), With<Mesh3d>>,
    mut done: Local<bool>,
) {
    if *done || time.elapsed_secs() < 4.0 {
        return;
    }
    let Some(stats) = stats else { return };
    *done = true;
    let seen = |want_static: bool| all.iter().filter(|(s, v)| *s == want_static && v.get()).count();
    let dynamic_all = all.iter().filter(|(s, _)| !*s).count();
    let (vs, vd) = (seen(true), seen(false));
    println!(
        "draw calls in view: {vs} static + {vd} dynamic = {} (budget {DRAW_CALL_BUDGET}); {} static and {dynamic_all} dynamic meshes exist",
        vs + vd,
        stats.draw_calls
    );
}

/// The most mesh entities (one draw call each) a scene may use.
pub const DRAW_CALL_BUDGET: usize = 500;
