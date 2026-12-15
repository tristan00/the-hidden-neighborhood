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
    pub cell: f64,
    pub near: f64,
    pub mid: f64,
    pub fade: f64,
    pub keep: f64,
    pub builds_per_frame: usize,
    pub bins: [f64; 4],
    pub tones: Vec<f64>,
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
    pub live: BTreeMap<(i64, i64), Vec<Entity>>,
    pub far: BTreeMap<(i64, i64), Vec<Entity>>,
    pub season: Season,
}

pub fn cell_of(p: [f64; 2], size: f64) -> (i64, i64) {
    ((p[0] / size).floor() as i64, (p[1] / size).floor() as i64)
}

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

pub fn start(world: &mut bevy::ecs::world::World, map: &Map, season: Season) -> anyhow::Result<()> {
    let defs = world.resource::<Defs>().clone();
    let fd = defs.flora.clone();
    let insts = instances(map, &fd);
    let td = render_plants::TreeDef::load()?;
    let mut cells: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (n, i) in insts.iter().enumerate() {
        cells.entry(i.cell).or_default().push(n);
    }
    let cell_list: Vec<((i64, i64), Vec<usize>)> = cells.iter().map(|(&c, v)| (c, v.clone())).collect();
    use rayon::prelude::*;
    let built_cells: Vec<((i64, i64), [f64; 3], Vec<(String, Mesh)>)> = cell_list
        .into_par_iter()
        .map(|(cell, indices)| {
            let cx = (cell.0 as f64 + 0.5) * fd.cell;
            let cy = (cell.1 as f64 + 0.5) * fd.cell;
            let mut by_row: BTreeMap<String, (render_kit::Mesh, Vec<f32>)> = BTreeMap::new();
            for n in indices {
                let inst = &insts[n];
                let tree = &map.trees[inst.tree];
                let pieces = render_plants::tree_pieces(&td, &models::model_tree(tree, &inst.key, &fd), season, Detail::Far);
                let tone = fd.tones.get(inst.key.tone).copied().unwrap_or(1.0);
                let yaw = models::place_hash([tree.p[1], tree.p[0]], fd.hash_salt) * std::f64::consts::TAU;
                let (cyaw, syaw) = (yaw.cos() as f32, yaw.sin() as f32);
                let ox = (tree.p[0] - cx) as f32;
                let oy = (tree.p[1] - cy) as f32;
                let oz = inst.place.translation.y;
                let inv_h = (1.0 / tree.height.max(0.5)) as f32;
                for p in pieces {
                    let Ok((row, _)) = defs.materials.row(&p.material) else { continue };
                    let (dst, sky) = by_row.entry(row.to_string()).or_default();
                    let nv = p.mesh.positions.len();
                    dst.positions.reserve(nv);
                    dst.normals.reserve(nv);
                    dst.uvs.extend_from_slice(&p.mesh.uvs);
                    dst.wear.extend_from_slice(&p.mesh.wear);
                    dst.colours.reserve(nv);
                    sky.reserve(nv);
                    for (pos, nrm) in p.mesh.positions.iter().zip(&p.mesh.normals) {
                        let rx = pos[0] * cyaw - pos[1] * syaw;
                        let ry = pos[0] * syaw + pos[1] * cyaw;
                        dst.positions.push([rx + ox, ry + oy, pos[2] + oz]);
                        let nx = nrm[0] * cyaw - nrm[1] * syaw;
                        let ny = nrm[0] * syaw + nrm[1] * cyaw;
                        dst.normals.push([nx, ny, nrm[2]]);
                        let u = (pos[2] * inv_h).clamp(0.0, 1.0);
                        sky.push(0.52 + 0.48 * u);
                    }
                    for c in &p.mesh.colours {
                        dst.colours.push(c.map(|v| (v as f64 * tone).clamp(0.0, u8::MAX as f64) as u8));
                    }
                }
            }
            let meshes = by_row
                .into_iter()
                .filter(|(_, (m, _))| !m.is_empty())
                .map(|(row, (m, sky))| (row, crate::stream::mesh(m, Some(&sky))))
                .collect();
            (cell, [cx, cy, 0.0], meshes)
        })
        .collect();
    let mut far_parts: Vec<((i64, i64), [f64; 3], Parts)> = Vec::with_capacity(built_cells.len());
    world.resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
        world.resource_scope(|world, mut table: Mut<Table>| {
            world.resource_scope(|world, mut images: Mut<Assets<Image>>| {
                world.resource_scope(|_world, mut materials: Mut<Assets<World>>| {
                    for (cell, centre, cell_meshes) in built_cells {
                        table.ensure(cell_meshes.iter().map(|(r, _)| r.as_str()), &defs.materials, &defs.weather, &mut images, &mut materials);
                        let parts = cell_meshes
                            .into_iter()
                            .filter_map(|(row, mesh)| table.handles.get(&row).map(|h| (meshes.add(mesh), h.clone())))
                            .collect();
                        far_parts.push((cell, centre, parts));
                    }
                });
            });
        });
    });
    let mut far: BTreeMap<(i64, i64), Vec<Entity>> = BTreeMap::new();
    let mut commands = world.commands();
    for (cell, centre, parts) in far_parts {
        far.insert(cell, place(&mut commands, &parts, Transform::from_translation(to_bevy(centre)), None));
    }
    world.flush();
    world.insert_resource(Flora { insts, cells, models: BTreeMap::new(), waiting: VecDeque::new(), asked: BTreeSet::new(), builders: vec![], live: BTreeMap::new(), far, season });
    Ok(())
}

#[derive(Resource, Clone, Copy)]
pub struct Planted(pub Season);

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
