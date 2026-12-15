//! Trees and grass in the window (VIS-191, VIS-192, VEG50, VEG51, VEG83, GAM298). Each tree is an
//! instance of a shared model (models.rs) at three levels of detail: near (cards and limbs), mid
//! (main limbs, the crown's heart and fewer, larger cards) and far (the trunk and the crown's
//! envelope). The far level of every tree is built and placed at load and never taken away, so no
//! tree is ever missing; the near and mid levels are streamed by plot cells round the camera
//! (stream.rs), built on worker threads and placed a few a frame, and only once a cell's near and
//! mid levels stand does its far level give way to them by distance, crossfaded by the engine's
//! dithered visibility ranges. Shrubs and hedges stay in the map's chunks (batched per chunk and
//! material). Grass blades (grass.rs) grow in rings round the camera. Offline frames draw every
//! tree at full detail in the chunks instead. Values in defs/render/flora.toml.

pub mod grass;
pub mod models;
mod stream;

use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::material::{Table, World};
use bevy::camera::visibility::VisibilityRange;
use bevy::prelude::*;
use map::schema::Map;
use models::Key;
use render_plants::{Detail, Season};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct FloraDef {
    /// plot cells (m); near and mid levels within these distances (m); the crossfade (m); a cell's
    /// near and mid levels are kept until it is this share beyond the mid distance
    pub cell: f64,
    pub near: f64,
    pub mid: f64,
    pub fade: f64,
    pub keep: f64,
    /// models placed in the engine a frame at most
    pub builds_per_frame: usize,
    /// bins of the measures a model is keyed by (m): height, crown, crown base, trunk
    pub bins: [f64; 4],
    /// the colour scales a model is toned by, one drawn per place
    pub tones: Vec<f64>,
    /// a multiplier spreading place hashes
    pub hash_salt: f64,
    pub grass: grass::GrassDef,
}

pub struct Inst {
    pub key: Key,
    pub tree: usize,
    pub place: Transform,
    pub cell: (i64, i64),
}

type Parts = Vec<(Handle<Mesh>, Handle<World>)>;

#[derive(Resource)]
pub struct Flora {
    pub insts: Vec<Inst>,
    pub cells: BTreeMap<(i64, i64), Vec<usize>>,
    pub models: BTreeMap<(Key, Detail), Parts>,
    pub waiting: VecDeque<models::Model>,
    pub asked: BTreeSet<(Key, Detail)>,
    pub builders: Vec<models::Builder>,
    /// the near and mid entities of the cells shown in full
    pub live: BTreeMap<(i64, i64), Vec<Entity>>,
    /// each instance's far entities (one a material row)
    pub far: Vec<Vec<Entity>>,
    pub season: Season,
}

pub fn cell_of(p: [f64; 2], size: f64) -> (i64, i64) {
    ((p[0] / size).floor() as i64, (p[1] / size).floor() as i64)
}

/// the instances of the map's trees: model key, place on the ground and a turn drawn by place
pub fn instances(map: &Map, d: &FloraDef) -> Vec<Inst> {
    map.trees
        .iter()
        .enumerate()
        .filter(|(_, t)| t.height > 0.0)
        .map(|(i, t)| {
            let z = map.terrain.as_ref().map_or(0.0, |g| g.at(t.p));
            let yaw = models::place_hash([t.p[1], t.p[0]], d.hash_salt) * std::f64::consts::TAU;
            let place = Transform::from_translation(to_bevy([t.p[0], t.p[1], z])).with_rotation(Quat::from_rotation_y(yaw as f32));
            Inst { key: models::key(t, d), tree: i, place, cell: cell_of(t.p, d.cell) }
        })
        .collect()
}

/// the meshes of a model put in the engine (lazily baking any material rows not yet loaded)
fn upload(
    m: models::Model,
    defs: &Defs,
    table: &mut Table,
    images: &mut Assets<Image>,
    materials: &mut Assets<World>,
    meshes: &mut Assets<Mesh>,
) -> ((Key, Detail), Parts) {
    table.ensure(m.meshes.iter().map(|(r, _)| r.as_str()), &defs.materials, &defs.weather, images, materials);
    let parts = m.meshes.into_iter().filter_map(|(row, mesh)| table.handles.get(&row).map(|h| (meshes.add(mesh), h.clone()))).collect();
    ((m.key, m.detail), parts)
}

/// a level of a model placed for an instance
fn place(commands: &mut Commands, parts: &Parts, at: Transform, range: Option<VisibilityRange>) -> Vec<Entity> {
    parts
        .iter()
        .map(|(mesh, mat)| {
            let mut e = commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(mat.clone()), at));
            if let Some(r) = &range {
                e.insert(r.clone());
            }
            e.id()
        })
        .collect()
}

/// at load: every tree's far level, its models built in parallel, placed with no distance limit
pub fn start(world: &mut bevy::ecs::world::World, map: &Map, season: Season) -> anyhow::Result<()> {
    let defs = world.resource::<Defs>().clone();
    let fd = defs.flora.clone();
    let insts = instances(map, &fd);
    let td = render_plants::TreeDef::load()?;
    let mut firsts: BTreeMap<Key, usize> = BTreeMap::new();
    for i in &insts {
        firsts.entry(i.key.clone()).or_insert(i.tree);
    }
    use rayon::prelude::*;
    let built: Vec<models::Model> = firsts.par_iter().map(|(k, t)| models::build(&defs, &td, &fd, &map.trees[*t], k, season, Detail::Far)).collect();
    let mut models = BTreeMap::new();
    world.resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
        world.resource_scope(|world, mut table: Mut<Table>| {
            world.resource_scope(|world, mut images: Mut<Assets<Image>>| {
                world.resource_scope(|_world, mut materials: Mut<Assets<World>>| {
                    for m in built {
                        let (k, parts) = upload(m, &defs, &mut table, &mut images, &mut materials, &mut meshes);
                        models.insert(k, parts);
                    }
                });
            });
        });
    });
    let mut far = vec![];
    let mut cells: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    let mut commands = world.commands();
    for (n, i) in insts.iter().enumerate() {
        cells.entry(i.cell).or_default().push(n);
        let parts = models.get(&(i.key.clone(), Detail::Far)).cloned().unwrap_or_default();
        far.push(place(&mut commands, &parts, i.place, None));
    }
    world.flush();
    world.insert_resource(Flora { insts, cells, models, waiting: VecDeque::new(), asked: BTreeSet::new(), builders: vec![], live: BTreeMap::new(), far, season });
    Ok(())
}

/// the season the trees are drawn in (the render date's)
#[derive(Resource, Clone, Copy)]
pub struct Planted(pub Season);

/// the far levels placed once the material table stands
pub fn start_system(world: &mut bevy::ecs::world::World) {
    let season = world.resource::<Planted>().0;
    world.resource_scope(|world, map: Mut<crate::TheMap>| {
        if let Err(e) = start(world, &map.0, season) {
            warn!("trees not placed: {e:#}");
        }
    });
}

pub fn plugin(app: &mut App, season: Season) {
    app.insert_resource(Planted(season)).add_systems(Update, (stream::stream, grass::grow));
}
