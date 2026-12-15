//! A chunk's mesh packed for the GPU (VIS-188): vertices shared by the triangles that meet at them
//! (a flat-shaded quad's two triangles share two corners) behind an index list, 16-bit where it
//! fits; normals and tangents in two 16-bit numbers each (octahedral), the colour and sky in half
//! floats. Positions stay full floats: meshes of different materials meet along shared edges, and
//! each compressing its own box would open hairline cracks between them.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{AttributeQuantization, Indices, MeshAttributeCompressionFlags, MeshCompressionArgs, PrimitiveTopology};
use bevy::prelude::*;

/// a triangle list's vertices, three a triangle
pub struct Vertices {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub colours: Vec<[f32; 4]>,
    pub wear: Vec<[f32; 2]>,
}

#[inline]
fn mix(h: u64, a: f32, b: f32) -> u64 {
    let w = (a.to_bits() as u64) | ((b.to_bits() as u64) << 32);
    (h.rotate_left(5) ^ w).wrapping_mul(0x517cc1b727220a95)
}

#[inline]
fn vertex_hash(v: &Vertices, k: usize) -> u64 {
    let p = v.positions[k];
    let nm = v.normals[k];
    let uv = v.uvs[k];
    let tg = v.tangents[k];
    let co = v.colours[k];
    let wr = v.wear[k];
    let mut h = 0u64;
    h = mix(h, p[0], p[1]);
    h = mix(h, p[2], nm[0]);
    h = mix(h, nm[1], nm[2]);
    h = mix(h, uv[0], uv[1]);
    h = mix(h, tg[0], tg[1]);
    h = mix(h, tg[2], tg[3]);
    h = mix(h, co[0], co[1]);
    h = mix(h, co[2], co[3]);
    h = mix(h, wr[0], wr[1]);
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51afd7ed558ccd);
    h ^ (h >> 33)
}

#[inline]
fn same_vertex(v: &Vertices, a: usize, out: &Vertices, b: usize) -> bool {
    let (pa, pb) = (v.positions[a], out.positions[b]);
    if pa[0].to_bits() != pb[0].to_bits() || pa[1].to_bits() != pb[1].to_bits() || pa[2].to_bits() != pb[2].to_bits() {
        return false;
    }
    let (na, nb) = (v.normals[a], out.normals[b]);
    if na[0].to_bits() != nb[0].to_bits() || na[1].to_bits() != nb[1].to_bits() || na[2].to_bits() != nb[2].to_bits() {
        return false;
    }
    let (ua, ub) = (v.uvs[a], out.uvs[b]);
    if ua[0].to_bits() != ub[0].to_bits() || ua[1].to_bits() != ub[1].to_bits() {
        return false;
    }
    let (ta, tb) = (v.tangents[a], out.tangents[b]);
    if ta[0].to_bits() != tb[0].to_bits() || ta[1].to_bits() != tb[1].to_bits() || ta[2].to_bits() != tb[2].to_bits() || ta[3].to_bits() != tb[3].to_bits() {
        return false;
    }
    let (ca, cb) = (v.colours[a], out.colours[b]);
    if ca[0].to_bits() != cb[0].to_bits() || ca[1].to_bits() != cb[1].to_bits() || ca[2].to_bits() != cb[2].to_bits() || ca[3].to_bits() != cb[3].to_bits() {
        return false;
    }
    let (wa, wb) = (v.wear[a], out.wear[b]);
    wa[0].to_bits() == wb[0].to_bits() && wa[1].to_bits() == wb[1].to_bits()
}

#[inline]
fn dedup_into(
    v: &Vertices,
    keys: impl ExactSizeIterator<Item = usize>,
    hashes: Option<&[u64]>,
    out: &mut Vertices,
    local_idx: &mut Vec<u32>,
) {
    const EMPTY: u64 = u64::MAX;
    let n = keys.len();
    let cap = (n * 2) / 3 + 1;
    // compact open-addressing table: each slot holds `(tag32 << 32) | out_idx` (8 B vs ~80 B for
    // storing 72-byte vertex keys inline in a HashMap)
    let mut table_len = (cap.max(8) * 2).next_power_of_two();
    let mut table = vec![EMPTY; table_len];
    let mut mask = table_len - 1;
    let mut grow_at = (table_len * 7) / 10;
    local_idx.reserve(n);
    for k in keys {
        if out.positions.len() >= grow_at {
            table_len *= 2;
            mask = table_len - 1;
            grow_at = (table_len * 7) / 10;
            let mut next = vec![EMPTY; table_len];
            for idx in 0..out.positions.len() {
                let h = vertex_hash(out, idx);
                let tag = h & 0xffff_ffff_0000_0000;
                let mut slot = (h as usize) & mask;
                while next[slot] != EMPTY {
                    slot = (slot + 1) & mask;
                }
                next[slot] = tag | (idx as u64);
            }
            table = next;
        }
        let h = match hashes {
            Some(hs) => hs[k],
            None => vertex_hash(v, k),
        };
        let tag = h & 0xffff_ffff_0000_0000;
        let mut slot = (h as usize) & mask;
        let i = loop {
            let entry = table[slot];
            if entry == EMPTY {
                let idx = out.positions.len() as u32;
                out.positions.push(v.positions[k]);
                out.normals.push(v.normals[k]);
                out.uvs.push(v.uvs[k]);
                out.tangents.push(v.tangents[k]);
                out.colours.push(v.colours[k]);
                out.wear.push(v.wear[k]);
                table[slot] = tag | (idx as u64);
                break idx;
            }
            if (entry & 0xffff_ffff_0000_0000) == tag {
                let idx = entry as u32;
                if same_vertex(v, k, out, idx as usize) {
                    break idx;
                }
            }
            slot = (slot + 1) & mask;
        };
        local_idx.push(i);
    }
}

fn empty_vertices(cap: usize) -> Vertices {
    Vertices {
        positions: Vec::with_capacity(cap),
        normals: Vec::with_capacity(cap),
        uvs: Vec::with_capacity(cap),
        tangents: Vec::with_capacity(cap),
        colours: Vec::with_capacity(cap),
        wear: Vec::with_capacity(cap),
    }
}

/// the mesh with each distinct vertex once and the triangles as indices; large meshes partition
/// by top hash bits into L2-friendly shards deduplicated in parallel across all cores
pub fn indexed(v: &Vertices) -> Packed {
    let n = v.positions.len();
    if n < 131_072 {
        let cap = (n * 2) / 3 + 1;
        let mut out = empty_vertices(cap);
        let mut indices = Vec::with_capacity(n);
        dedup_into(v, 0..n, None, &mut out, &mut indices);
        return Packed { v: out, indices };
    }
    use rayon::prelude::*;
    const SHARD_BITS: u32 = 6;
    const SHARDS: usize = 1 << SHARD_BITS;
    let shift = 64 - SHARD_BITS;
    let hashes: Vec<u64> = (0..n).into_par_iter().map(|k| vertex_hash(v, k)).collect();
    let mut counts = [0usize; SHARDS];
    for &h in &hashes {
        counts[(h >> shift) as usize] += 1;
    }
    let mut buckets: Vec<Vec<u32>> = counts.iter().map(|&c| Vec::with_capacity(c)).collect();
    for (k, &h) in hashes.iter().enumerate() {
        buckets[(h >> shift) as usize].push(k as u32);
    }
    let shards: Vec<(Vertices, Vec<u32>, Vec<u32>)> = buckets
        .into_par_iter()
        .map(|keys| {
            let cap = (keys.len() * 2) / 3 + 1;
            let mut out = empty_vertices(cap);
            let mut local = Vec::with_capacity(keys.len());
            dedup_into(v, keys.iter().map(|&k| k as usize), Some(&hashes), &mut out, &mut local);
            (out, keys, local)
        })
        .collect();
    drop(hashes);
    let total_verts: usize = shards.iter().map(|(sv, _, _)| sv.positions.len()).sum();
    let mut out = empty_vertices(total_verts);
    let mut indices = vec![0u32; n];
    let mut base = 0u32;
    for (sv, keys, local) in shards {
        let count = sv.positions.len() as u32;
        out.positions.extend_from_slice(&sv.positions);
        out.normals.extend_from_slice(&sv.normals);
        out.uvs.extend_from_slice(&sv.uvs);
        out.tangents.extend_from_slice(&sv.tangents);
        out.colours.extend_from_slice(&sv.colours);
        out.wear.extend_from_slice(&sv.wear);
        for (&orig_k, &li) in keys.iter().zip(&local) {
            indices[orig_k as usize] = base + li;
        }
        base += count;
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
