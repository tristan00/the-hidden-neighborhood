//! A chunk's mesh packed for the GPU (VIS-188): vertices shared by the triangles that meet at them
//! (a flat-shaded quad's two triangles share two corners) behind an index list, 16-bit where it
//! fits; normals and tangents in two 16-bit numbers each (octahedral), the colour and sky in half
//! floats. Positions stay full floats: meshes of different materials meet along shared edges, and
//! each compressing its own box would open hairline cracks between them.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{AttributeQuantization, Indices, MeshAttributeCompressionFlags, MeshCompressionArgs, PrimitiveTopology};
use bevy::prelude::*;
use std::collections::HashMap;

/// a triangle list's vertices, three a triangle
pub struct Vertices {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub colours: Vec<[f32; 4]>,
    pub wear: Vec<[f32; 2]>,
}

/// the mesh with each distinct vertex once and the triangles as indices
pub fn indexed(v: &Vertices) -> Packed {
    let mut seen: HashMap<Vec<u32>, u32> = HashMap::new();
    let mut out = Vertices { positions: vec![], normals: vec![], uvs: vec![], tangents: vec![], colours: vec![], wear: vec![] };
    let mut indices = Vec::with_capacity(v.positions.len());
    for k in 0..v.positions.len() {
        let key: Vec<u32> = v.positions[k].iter().chain(&v.normals[k]).chain(&v.uvs[k]).chain(&v.tangents[k]).chain(&v.colours[k]).chain(&v.wear[k]).map(|x| x.to_bits()).collect();
        let i = *seen.entry(key).or_insert_with(|| {
            out.positions.push(v.positions[k]);
            out.normals.push(v.normals[k]);
            out.uvs.push(v.uvs[k]);
            out.tangents.push(v.tangents[k]);
            out.colours.push(v.colours[k]);
            out.wear.push(v.wear[k]);
            out.positions.len() as u32 - 1
        });
        indices.push(i);
    }
    Packed { v: out, indices }
}

pub struct Packed {
    pub v: Vertices,
    pub indices: Vec<u32>,
}

impl Packed {
    /// the engine mesh, normals, tangents and colours compressed (the engine's own vertex stage
    /// decodes them)
    pub fn compressed(self) -> Mesh {
        let Packed { v, indices } = self;
        let m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, v.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, v.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, v.uvs)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, v.wear)
            .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, v.tangents)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, v.colours)
            .with_inserted_indices(Indices::U32(indices));
        let args = MeshCompressionArgs {
            compress_indices: true,
            quantize_attributes: vec![(Mesh::ATTRIBUTE_COLOR.id, AttributeQuantization::Float16)].into(),
            compress_attributes: MeshAttributeCompressionFlags::COMPRESS_NORMAL | MeshAttributeCompressionFlags::COMPRESS_TANGENT,
        };
        match m.compressed_mesh(&args) {
            Ok(m) => m,
            // what failed to compress stays as it was: the mesh still draws
            Err((m, _)) => m,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quads_shared_corners_are_stored_once() {
        let q = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        let v = Vertices { positions: q.to_vec(), normals: vec![[0.0, 0.0, 1.0]; 6], uvs: q.iter().map(|p| [p[0], p[1]]).collect(), tangents: vec![[1.0, 0.0, 0.0, 1.0]; 6], colours: vec![[0.5; 4]; 6], wear: vec![[0.0; 2]; 6] };
        let p = indexed(&v);
        assert_eq!(p.v.positions.len(), 4);
        assert_eq!(p.indices, vec![0, 1, 2, 0, 2, 3]);
    }
}
