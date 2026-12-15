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
    let n = v.positions.len();
    let mut seen: HashMap<[u32; 18], u32> = HashMap::with_capacity(n);
    let cap = n / 2;
    let mut out = Vertices {
        positions: Vec::with_capacity(cap),
        normals: Vec::with_capacity(cap),
        uvs: Vec::with_capacity(cap),
        tangents: Vec::with_capacity(cap),
        colours: Vec::with_capacity(cap),
        wear: Vec::with_capacity(cap),
    };
    let mut indices = Vec::with_capacity(n);
    for k in 0..n {
        let p = v.positions[k];
        let nm = v.normals[k];
        let uv = v.uvs[k];
        let tg = v.tangents[k];
        let co = v.colours[k];
        let wr = v.wear[k];
        let key: [u32; 18] = [
            p[0].to_bits(), p[1].to_bits(), p[2].to_bits(),
            nm[0].to_bits(), nm[1].to_bits(), nm[2].to_bits(),
            uv[0].to_bits(), uv[1].to_bits(),
            tg[0].to_bits(), tg[1].to_bits(), tg[2].to_bits(), tg[3].to_bits(),
            co[0].to_bits(), co[1].to_bits(), co[2].to_bits(), co[3].to_bits(),
            wr[0].to_bits(), wr[1].to_bits(),
        ];
        let i = *seen.entry(key).or_insert_with(|| {
            out.positions.push(p);
            out.normals.push(nm);
            out.uvs.push(uv);
            out.tangents.push(tg);
            out.colours.push(co);
            out.wear.push(wr);
            out.positions.len() as u32 - 1
        });
        indices.push(i);
    }
    Packed { v: out, indices }
}

/// build a fast unindexed GPU mesh without vertex-dedup hashing or compression (for dynamic
/// per-frame / frequently-rebuilt geometry such as animated figures, traffic, and grass patches)
pub fn dynamic(v: Vertices) -> Mesh {
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, v.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, v.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, v.uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, v.wear)
        .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, v.tangents)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, v.colours)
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
