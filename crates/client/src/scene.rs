
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::map::MapData;

use crate::engine::{MatRole, Style, StyleLedger, StyleRole};
use crate::session::Session;
use crate::world_mesh;

#[derive(Resource)]
pub struct SceneMats {
    pub lit: Handle<StandardMaterial>,
    pub glow: Handle<StandardMaterial>,
    pub pools: Handle<StandardMaterial>,
}

#[derive(Resource)]
pub struct Lamps(pub Vec<Vec3>);

/// The one material every static surface of the world is drawn with (`surface::SurfaceMaterial`).
#[derive(Resource, Clone)]
pub struct WorldMat(pub Handle<crate::surface::SurfaceMaterial>);

#[derive(Resource, Clone, Copy, Debug)]
pub struct SceneStats {
    pub draw_calls: usize,
    pub triangles: usize,
}

pub struct ScenePlugin;

impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, build_scene).add_systems(Update, (report_budget, crate::furnishings::sync));
    }
}

#[derive(Component)]
pub struct StaticMap;

fn build_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut surf: ResMut<Assets<crate::surface::SurfaceMaterial>>,
    mut images: ResMut<Assets<Image>>,
    session: Res<Session>,
    style: Res<crate::engine::ActiveStyle>,
    mut ledger: ResMut<StyleLedger>,
) {
    spawn_map(&mut commands, &mut meshes, &mut mats, &mut surf, &mut images, &mut ledger, &style.0, session.sim().map());
    crate::furnishings::spawn(&mut commands, &mut meshes, &mut mats, session.sim());
}

pub fn spawn_map(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    surf: &mut Assets<crate::surface::SurfaceMaterial>,
    images: &mut Assets<Image>,
    ledger: &mut StyleLedger,
    style: &Style,
    map: &MapData,
) {
    crate::season::set_place(map);
    let world = world_mesh::build(map);
    let surface = surf.add(crate::surface::world_material(0.88));
    let mut haze = crate::surface::world_material(0.95);
    haze.base.alpha_mode = AlphaMode::Blend;
    let haze = surf.add(haze);
    let stats = SceneStats { draw_calls: world.mesh_count(), triangles: world.triangles() };

    let lit = ledger.make(mats, style, MatRole::Lit);
    let glow = ledger.make(mats, style, MatRole::Glow);
    let water = ledger.make(mats, style, MatRole::Water);
    let pools = ledger.make(mats, style, MatRole::Pools);
    let glass = mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.16, alpha_mode: AlphaMode::Blend, cull_mode: None, double_sided: true, ..default() });
    if !world.pools.is_empty() {
        commands.spawn((StaticMap, StyleRole(MatRole::Pools), NotShadowCaster, Mesh3d(meshes.add(world.pools.into_mesh())), MeshMaterial3d(pools.clone())));
    }
    commands.spawn((StaticMap, NotShadowCaster, Mesh3d(meshes.add(world.ground.into_mesh())), MeshMaterial3d(surface.clone())));
    for layers in world.chunks.into_values() {
        if !layers.haze.is_empty() {
            commands.spawn((StaticMap, NotShadowCaster, Mesh3d(meshes.add(layers.haze.into_mesh())), MeshMaterial3d(haze.clone())));
        }
        if !layers.glass.is_empty() {
            commands.spawn((StaticMap, NotShadowCaster, Mesh3d(meshes.add(layers.glass.into_mesh())), MeshMaterial3d(glass.clone())));
        }
        for (geo, casts) in [(layers.solid, true), (layers.flat, false)] {
            if !geo.is_empty() {
                let mut e = commands.spawn((StaticMap, Mesh3d(meshes.add(geo.into_mesh())), MeshMaterial3d(surface.clone())));
                if !casts {
                    e.insert(NotShadowCaster);
                }
            }
        }
        for (geo, mat, role) in [(layers.lit, &lit, MatRole::Lit), (layers.glow, &glow, MatRole::Glow), (layers.water, &water, MatRole::Water)] {
            if !geo.is_empty() {
                commands.spawn((StaticMap, NotShadowCaster, StyleRole(role), Mesh3d(meshes.add(geo.into_mesh())), MeshMaterial3d(mat.clone())));
            }
        }
    }
    commands.insert_resource(WorldMat(surface));
    crate::signs::spawn(commands, meshes, mats, images, &world.signs);
    commands.insert_resource(SceneMats { lit, glow, pools });
    commands.insert_resource(Lamps(world.lamps));
    println!("scene: {} draw calls (static meshes), {} triangles", stats.draw_calls, stats.triangles);
    commands.insert_resource(stats);
}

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

pub const DRAW_CALL_BUDGET: usize = 500;
