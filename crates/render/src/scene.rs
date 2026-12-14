//! The map in the engine: the pieces the area crates return, each a mesh drawn with its material
//! from the material table (defs/render/materials.toml), the colour per vertex.

use crate::cam::to_bevy;
use crate::defs::Defs;
use anyhow::{bail, Result};
use bevy::asset::RenderAssetUsages;
use bevy::mesh::PrimitiveTopology;
use bevy::prelude::*;
use map::schema::Map;
use render_kit::{Grid, Piece};

/// the pieces of the map, built once before the engine starts
#[derive(Resource)]
pub struct Pieces(pub Vec<Piece>);

/// everything the area crates draw for a map
pub fn pieces(map: &Map, defs: &Defs) -> Result<Vec<Piece>> {
    let ground = map.terrain.as_ref().map(|t| Grid { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, z: t.z.clone() });
    let g = ground.as_ref();
    let mut all = render_ground::pieces(map, g)?;
    all.extend(render_buildings::pieces(map, g)?);
    all.extend(render_plants::pieces(map, g)?);
    all.extend(render_things::pieces(map, g)?);
    for p in &all {
        if !defs.materials.material.contains_key(&p.material) {
            bail!("material {} is not in defs/render/materials.toml", p.material);
        }
    }
    Ok(all)
}

/// a piece as an engine mesh (a triangle list in the engine's coordinates, linear vertex colours)
fn mesh(p: &Piece) -> Mesh {
    let m = &p.mesh;
    let at = |v: &[f32; 3]| to_bevy([v[0] as f64, v[1] as f64, v[2] as f64]).to_array();
    let colours: Vec<[f32; 4]> = m.colours.iter().map(|c| LinearRgba::from(Color::srgb_u8(c[0], c[1], c[2])).to_f32_array()).collect();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, m.positions.iter().map(at).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, m.normals.iter().map(at).collect::<Vec<_>>())
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, m.uvs.clone())
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colours)
}

/// the half diagonal of the box holding every piece: the farthest anything can be seen
pub fn reach(pieces: &[Piece]) -> f64 {
    let (lo, hi) = pieces.iter().filter_map(|p| p.mesh.bounds()).fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), (a, b)| ([lo[0].min(a[0]), lo[1].min(a[1]), lo[2].min(a[2])], [hi[0].max(b[0]), hi[1].max(b[1]), hi[2].max(b[2])]));
    ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt() as f64
}

pub fn spawn(mut commands: Commands, pieces: Res<Pieces>, defs: Res<Defs>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mut table = std::collections::BTreeMap::new();
    for (name, m) in &defs.materials.material {
        let h = materials.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: m.roughness, metallic: m.metallic, reflectance: m.reflectance, double_sided: true, cull_mode: None, ..default() });
        table.insert(name.clone(), h);
    }
    for p in &pieces.0 {
        commands.spawn((Mesh3d(meshes.add(mesh(p))), MeshMaterial3d(table[&p.material].clone()), Transform::default()));
    }
}
