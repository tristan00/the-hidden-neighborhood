
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::map::MapData;
use sim::progress::Phase;

use crate::engine::style::make_material;
use crate::engine::{MatRole, StyleRole};
use crate::world_mesh;

#[derive(Resource)]
pub struct SceneMats {
    pub lit: Handle<StandardMaterial>,
    pub glow: Handle<StandardMaterial>,
    pub pools: Handle<StandardMaterial>,
}

#[derive(Resource)]
pub struct Lamps(pub Vec<Vec3>);

#[derive(Resource)]
pub struct IndoorMat {
    pub indoor: Handle<crate::surface::SurfaceMaterial>,
    pub world: Handle<crate::surface::SurfaceMaterial>,
    pub ground: Handle<crate::surface::SurfaceMaterial>,
    pub drain: Handle<crate::surface::SurfaceMaterial>,
    pub glass: Handle<StandardMaterial>,
    pub glazed: std::collections::BTreeSet<(usize, usize)>,
}

#[derive(Resource, Clone, Copy, Debug)]
pub struct SceneStats {
    pub draw_calls: usize,
    pub triangles: usize,
}

#[derive(Component)]
pub struct StaticMap;

pub struct Prepared {
    world: world_mesh::StaticWorld,
    planted: crate::flora::Planted,
    sown: Option<crate::flora::grass::Sown>,
    cars: crate::car::Built,
}

pub fn prepare(map: &MapData) -> Prepared {
    sim::progress::at(Phase::World, 0.0);
    crate::season::set_place(map);
    let world = world_mesh::build(map);
    sim::progress::at(Phase::World, 0.6);
    let (planted, sown, cars) = std::thread::scope(|s| {
        let (planted, sown) = (s.spawn(|| crate::flora::plant(&world.stands)), s.spawn(|| crate::flora::grass::sow(map, &world)));
        let cars = crate::car::ready(&world.cars);
        (planted.join().expect("flora"), sown.join().expect("grass"), cars)
    });
    sim::progress::at(Phase::Window, 0.0);
    Prepared { planted, sown, cars, world }
}

#[derive(Resource)]
pub struct Ahead(pub Option<Prepared>);

pub fn spawn_map(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: &mut Assets<StandardMaterial>,
    surf: &mut Assets<crate::surface::SurfaceMaterial>,
    images: &mut Assets<Image>,
    (textures, leaf): (&crate::tex::Textures, &crate::flora::leaves::LeafMat),
    Prepared { world, planted, sown, cars }: Prepared,
    (grass, waters): (&mut Assets<crate::flora::grass::GrassMaterial>, &mut Assets<crate::surface::WaterMaterial>),
) {
    if let Some(sown) = sown {
        crate::flora::grass::spawn(commands, meshes, images, grass, sown);
    }
    let surface = surf.add(crate::surface::world_material(textures));
    let ground_surface = surf.add(crate::surface::world_material(textures));
    let stats = SceneStats { draw_calls: world.mesh_count(), triangles: world.triangles() };

    let lit = mats.add(make_material(MatRole::Lit));
    let glow = mats.add(make_material(MatRole::Glow));
    let water = waters.add(crate::surface::WaterMaterial { base: StandardMaterial::default(), extension: default() });
    let pools = mats.add(make_material(MatRole::Pools));
    let glass = mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.12, reflectance: 0.2, alpha_mode: AlphaMode::Blend, cull_mode: None, ..default() });
    if !world.pools.is_empty() {
        commands.spawn((StaticMap, StyleRole(MatRole::Pools), NotShadowCaster, Mesh3d(meshes.add(world.pools.into_mesh())), MeshMaterial3d(pools.clone())));
    }
    commands.spawn((StaticMap, NotShadowCaster, Mesh3d(meshes.add(world.ground.into_mesh())), MeshMaterial3d(ground_surface.clone())));
    for layers in world.chunks.into_values() {
        if !layers.leaf.is_empty() {
            commands.spawn((StaticMap, Mesh3d(meshes.add(layers.leaf.into_mesh())), MeshMaterial3d(leaf.0.clone())));
        }
        if !layers.glass.is_empty() {
            commands.spawn((StaticMap, NotShadowCaster, Mesh3d(meshes.add(layers.glass.into_mesh())), MeshMaterial3d(glass.clone())));
        }
        for (geo, casts, mat_h) in [(layers.solid, true, &surface), (layers.flat, false, &ground_surface)] {
            if !geo.is_empty() {
                let mut e = commands.spawn((StaticMap, Mesh3d(meshes.add(geo.into_mesh())), MeshMaterial3d(mat_h.clone())));
                if !casts {
                    e.insert(NotShadowCaster);
                }
            }
        }
        if !layers.water.is_empty() {
            commands.spawn((StaticMap, NotShadowCaster, Mesh3d(meshes.add(layers.water.into_mesh())), MeshMaterial3d(water.clone())));
        }
        for (geo, mat, role) in [(layers.lit, &lit, MatRole::Lit), (layers.glow, &glow, MatRole::Glow)] {
            if !geo.is_empty() {
                commands.spawn((StaticMap, NotShadowCaster, StyleRole(role), Mesh3d(meshes.add(geo.into_mesh())), MeshMaterial3d(mat.clone())));
            }
        }
    }
    let mut fleet = crate::car::Fleet::new(cars, meshes, mats, surf, textures);
    for p in &world.cars {
        fleet.spawn(commands, meshes, p);
    }
    commands.insert_resource(fleet);
    crate::flora::spawn(commands, meshes, &leaf.0, planted);
    commands.insert_resource(IndoorMat { indoor: surf.add(crate::surface::indoor_material(textures)), world: surface, ground: ground_surface, drain: surf.add(crate::surface::world_material(textures)), glass, glazed: world.glazed });
    crate::signs::spawn(commands, meshes, mats, images, &world.signs);
    commands.insert_resource(SceneMats { lit, glow, pools });
    commands.insert_resource(Lamps(world.lamps));
    println!("scene: {} draw calls (static meshes), {} triangles", stats.draw_calls, stats.triangles);
    commands.insert_resource(stats);
}

#[derive(Resource, Default)]
pub(crate) struct BudgetReported(pub bool);

pub(crate) fn report_budget(
    time: Res<Time>,
    stats: Option<Res<SceneStats>>,
    all: Query<(Has<StaticMap>, &ViewVisibility), With<Mesh3d>>,
    mut done: ResMut<BudgetReported>,
) {
    if done.0 || time.elapsed_secs() < 4.0 {
        return;
    }
    let Some(stats) = stats else { return };
    done.0 = true;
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
