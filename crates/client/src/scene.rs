
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::map::MapData;
use sim::progress::Phase;

use crate::camera::FollowCamera;
use crate::engine::style::make_material;
use crate::engine::{MatRole, StyleRole};
use crate::world_mesh::{self, Layers};

const RINGS_M: [f32; 9] = [40.0, 60.0, 90.0, 135.0, 200.0, 300.0, 450.0, 675.0, 1000.0];
const PIXEL: f32 = 0.0008;
const LEAD_M: f32 = 30.0;
const KEEP_M: f32 = 10.0;
const FRAME_BUDGET: std::time::Duration = std::time::Duration::from_millis(4);

#[derive(Resource)]
pub struct SceneMats {
    pub lit: Handle<StandardMaterial>,
    pub glow: Handle<StandardMaterial>,
    pub pools: Handle<StandardMaterial>,
    water: Handle<crate::surface::WaterMaterial>,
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

pub struct Block {
    lo: Vec3,
    hi: Vec3,
    pub full: Layers,
    shown: Option<(usize, Entity)>,
}

#[derive(Resource)]
pub struct Blocks {
    pub blocks: Vec<Block>,
    at: Vec3,
    pub settled: bool,
}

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
    Prepared { mut world, planted, sown, cars }: Prepared,
    (grass, waters): (&mut Assets<crate::flora::grass::GrassMaterial>, &mut Assets<crate::surface::WaterMaterial>),
) {
    if let Some(sown) = sown {
        crate::flora::grass::spawn(commands, meshes, images, grass, sown);
    }
    let surface = surf.add(crate::surface::world_material(textures));
    let ground_surface = surf.add(crate::surface::world_material(textures));
    let mut chunks = std::mem::take(&mut world.chunks);
    let (lo, hi) = chunks.keys().fold(((i32::MAX, i32::MAX), (i32::MIN, i32::MIN)), |(lo, hi), k| ((lo.0.min(k.0), lo.1.min(k.1)), (hi.0.max(k.0), hi.1.max(k.1))));
    let key = |p: Vec3| Some(world_mesh::chunk_of(p)).filter(|k| (lo.0..=hi.0).contains(&k.0) && (lo.1..=hi.1).contains(&k.1)).unwrap_or((i32::MIN, i32::MIN));
    for (k, g) in world.ground.split(key) {
        chunks.entry(k).or_default().flat.append(&g);
    }
    for (k, g) in world.pools.split(key) {
        chunks.entry(k).or_default().pools.append(&g);
    }
    let blocks: Vec<Block> = chunks.into_values().map(|full| {
        let (lo, hi) = full.bounds();
        Block { lo, hi, full, shown: None }
    }).collect();
    let stats = SceneStats { draw_calls: blocks.iter().map(|b| b.full.meshes()).sum(), triangles: blocks.iter().map(|b| b.full.triangles()).sum() };

    let lit = mats.add(make_material(MatRole::Lit));
    let glow = mats.add(make_material(MatRole::Glow));
    let water = waters.add(crate::surface::WaterMaterial { base: StandardMaterial::default(), extension: default() });
    let pools = mats.add(make_material(MatRole::Pools));
    let glass = mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.12, reflectance: 0.2, alpha_mode: AlphaMode::Blend, cull_mode: None, ..default() });
    commands.insert_resource(Blocks { blocks, at: Vec3::MAX, settled: false });
    let mut fleet = crate::car::Fleet::new(cars, meshes, mats, surf, textures);
    for p in &world.cars {
        fleet.spawn(commands, meshes, p);
    }
    commands.insert_resource(fleet);
    crate::flora::spawn(commands, meshes, &leaf.0, planted);
    commands.insert_resource(IndoorMat { indoor: surf.add(crate::surface::indoor_material(textures)), world: surface, ground: ground_surface, drain: surf.add(crate::surface::world_material(textures)), glass, glazed: world.glazed });
    crate::signs::spawn(commands, meshes, mats, images, &world.signs);
    commands.insert_resource(SceneMats { lit, glow, pools, water });
    commands.insert_resource(Lamps(world.lamps));
    println!("scene: {} draw calls (static meshes), {} triangles", stats.draw_calls, stats.triangles);
    commands.insert_resource(stats);
}

fn show(commands: &mut Commands, meshes: &mut Assets<Mesh>, l: Layers, (scene, indoor, leaf): (&SceneMats, &IndoorMat, &crate::flora::leaves::LeafMat)) -> Entity {
    let mut add = |m: Mesh| Mesh3d(meshes.add(m));
    commands.spawn((Transform::default(), Visibility::default())).with_children(|c| {
        if !l.leaf.is_empty() {
            c.spawn((StaticMap, add(l.leaf.into_mesh()), MeshMaterial3d(leaf.0.clone())));
        }
        if !l.solid.is_empty() {
            c.spawn((StaticMap, add(l.solid.into_packed_mesh()), MeshMaterial3d(indoor.world.clone())));
        }
        if !l.flat.is_empty() {
            c.spawn((StaticMap, NotShadowCaster, add(l.flat.into_packed_mesh()), MeshMaterial3d(indoor.ground.clone())));
        }
        if !l.glass.is_empty() {
            c.spawn((StaticMap, NotShadowCaster, add(l.glass.into_packed_mesh()), MeshMaterial3d(indoor.glass.clone())));
        }
        if !l.water.is_empty() {
            c.spawn((StaticMap, NotShadowCaster, add(l.water.into_packed_mesh()), MeshMaterial3d(scene.water.clone())));
        }
        if !l.pools.is_empty() {
            c.spawn((StaticMap, NotShadowCaster, StyleRole(MatRole::Pools), add(l.pools.into_packed_mesh()), MeshMaterial3d(scene.pools.clone())));
        }
        for (geo, mat, role) in [(l.lit, &scene.lit, MatRole::Lit), (l.glow, &scene.glow, MatRole::Glow)] {
            if !geo.is_empty() {
                c.spawn((StaticMap, NotShadowCaster, StyleRole(role), add(geo.into_packed_mesh()), MeshMaterial3d(mat.clone())));
            }
        }
    }).id()
}

pub(crate) fn stream(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut blocks: ResMut<Blocks>,
    mats: (Res<SceneMats>, Res<IndoorMat>, Res<crate::flora::leaves::LeafMat>),
    cam: Query<&Transform, With<FollowCamera>>,
) {
    let Ok(cam) = cam.single() else { return };
    let p = cam.translation;
    if blocks.settled && blocks.at.distance(p) < 1.0 {
        return;
    }
    let Blocks { blocks, at, settled } = &mut *blocks;
    (*at, *settled) = (p, true);
    let mut order: Vec<(f32, &mut Block)> = blocks.iter_mut().map(|b| (p.distance(p.clamp(b.lo, b.hi)), b)).collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let began = std::time::Instant::now();
    for (d, b) in order {
        let Some(want) = tier(d, b.shown.map(|s| s.0)) else { continue };
        if b.shown.is_some() && began.elapsed() > FRAME_BUDGET {
            *settled = false;
            continue;
        }
        if let Some((_, e)) = b.shown.take() {
            commands.entity(e).despawn();
        }
        b.shown = Some((want, show(&mut commands, &mut meshes, b.full.coarse(detail(want)), (&mats.0, &mats.1, &mats.2))));
    }
}

pub fn tier(d: f32, now: Option<usize>) -> Option<usize> {
    let ring = |m: f32| RINGS_M.iter().filter(|r| d > **r + LEAD_M + m).count();
    match now {
        Some(t) if (ring(KEEP_M)..=ring(-KEEP_M)).contains(&t) => None,
        _ => Some(ring(0.0)),
    }
}

pub fn detail(tier: usize) -> f32 {
    tier.checked_sub(1).map_or(0.0, |k| RINGS_M[k] * PIXEL)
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
