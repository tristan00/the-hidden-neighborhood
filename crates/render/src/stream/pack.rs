use bevy::asset::RenderAssetUsages;
use bevy::mesh::{AttributeQuantization, Indices, MeshAttributeCompressionFlags, MeshCompressionArgs, PrimitiveTopology};
use bevy::prelude::*;

pub struct Vertices {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub colours: Vec<[f32; 4]>,
    pub wear: Vec<[f32; 2]>,
}

#[inline]
fn clean_f32(v: f32) -> f32 {
    if v == 0.0 { 0.0 } else { v }
}

#[inline]
fn mix(h: u64, a: f32, b: f32) -> u64 {
    let w = (clean_f32(a).to_bits() as u64) | ((clean_f32(b).to_bits() as u64) << 32);
    (h.rotate_left(5) ^ w).wrapping_mul(0x517cc1b727220a95)
}

#[inline]
fn vertex_hash(v: &Vertices, k: usize) -> u64 {
    let p = v.positions[k];
    let nm = v.normals[k];
    let uv = v.uvs[k];
    let co = v.colours[k];
    let wr = v.wear[k];
    let mut h = 0u64;
    h = mix(h, p[0], p[1]);
    h = mix(h, p[2], nm[0]);
    h = mix(h, nm[1], nm[2]);
    h = mix(h, uv[0], uv[1]);
    h = mix(h, co[0], co[1]);
    h = mix(h, co[2], co[3]);
    h = mix(h, wr[0], wr[1]);
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51afd7ed558ccd);
    h ^ (h >> 33)
}

#[inline]
fn eq_f(a: f32, b: f32) -> bool {
    clean_f32(a).to_bits() == clean_f32(b).to_bits()
}

#[inline]
fn same_vertex(v: &Vertices, a: usize, out: &Vertices, b: usize) -> bool {
    let (pa, pb) = (v.positions[a], out.positions[b]);
    if !eq_f(pa[0], pb[0]) || !eq_f(pa[1], pb[1]) || !eq_f(pa[2], pb[2]) {
        return false;
    }
    let (na, nb) = (v.normals[a], out.normals[b]);
    if !eq_f(na[0], nb[0]) || !eq_f(na[1], nb[1]) || !eq_f(na[2], nb[2]) {
        return false;
    }
    let (ua, ub) = (v.uvs[a], out.uvs[b]);
    if !eq_f(ua[0], ub[0]) || !eq_f(ua[1], ub[1]) {
        return false;
    }
    let (ca, cb) = (v.colours[a], out.colours[b]);
    if !eq_f(ca[0], cb[0]) || !eq_f(ca[1], cb[1]) || !eq_f(ca[2], cb[2]) || !eq_f(ca[3], cb[3]) {
        return false;
    }
    let (wa, wb) = (v.wear[a], out.wear[b]);
    eq_f(wa[0], wb[0]) && eq_f(wa[1], wb[1])
}

#[inline]
fn dedup_into(v: &Vertices, out: &mut Vertices, local_idx: &mut Vec<u32>) {
    const EMPTY: u64 = u64::MAX;
    let n = v.positions.len();
    let cap = (n / 2).max(16);
    let mut table_len = (cap * 2).next_power_of_two();
    let mut table = vec![EMPTY; table_len];
    let mut mask = table_len - 1;
    let mut grow_at = (table_len * 7) / 10;
    local_idx.reserve(n);
    for k in 0..n {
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
        let h = vertex_hash(v, k);
        let tag = h & 0xffff_ffff_0000_0000;
        let mut slot = (h as usize) & mask;
        let i = loop {
            let entry = table[slot];
            if entry == EMPTY {
                let idx = out.positions.len() as u32;
                out.positions.push(v.positions[k]);
                out.normals.push(v.normals[k]);
                out.uvs.push(v.uvs[k]);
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

fn compute_tangents(positions: &[[f32; 3]], normals: &[[f32; 3]], uvs: &[[f32; 2]], indices: &[u32]) -> Vec<[f32; 4]> {
    let n = positions.len();
    let mut tan1 = vec![Vec3::ZERO; n];
    let mut tan2 = vec![Vec3::ZERO; n];
    for tri in indices.chunks_exact(3) {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= n || i1 >= n || i2 >= n {
            continue;
        }
        let (p0, p1, p2) = (Vec3::from(positions[i0]), Vec3::from(positions[i1]), Vec3::from(positions[i2]));
        let (w0, w1, w2) = (Vec2::from(uvs[i0]), Vec2::from(uvs[i1]), Vec2::from(uvs[i2]));
        let e1 = p1 - p0;
        let e2 = p2 - p0;
        let d1 = w1 - w0;
        let d2 = w2 - w0;
        let det = d1.x * d2.y - d2.x * d1.y;
        if det.abs() > 1e-8 {
            let r = 1.0 / det;
            let sdir = (e1 * d2.y - e2 * d1.y) * r;
            let tdir = (e2 * d1.x - e1 * d2.x) * r;
            tan1[i0] += sdir;
            tan1[i1] += sdir;
            tan1[i2] += sdir;
            tan2[i0] += tdir;
            tan2[i1] += tdir;
            tan2[i2] += tdir;
        }
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let nm = Vec3::from(normals[i]).normalize_or(Vec3::Y);
        let t = tan1[i];
        let ortho = (t - nm * nm.dot(t)).normalize_or(nm.any_orthonormal_vector());
        let w = if nm.cross(ortho).dot(tan2[i]) < 0.0 { -1.0 } else { 1.0 };
        out.push([ortho.x, ortho.y, ortho.z, w]);
    }
    out
}

fn empty_vertices(cap: usize) -> Vertices {
    Vertices {
        positions: Vec::with_capacity(cap),
        normals: Vec::with_capacity(cap),
        uvs: Vec::with_capacity(cap),
        tangents: Vec::new(),
        colours: Vec::with_capacity(cap),
        wear: Vec::with_capacity(cap),
    }
}

pub fn indexed(v: &Vertices) -> Packed {
    let n = v.positions.len();
    let cap = (n / 2).max(16);
    let mut out = empty_vertices(cap);
    let mut indices = Vec::with_capacity(n);
    dedup_into(v, &mut out, &mut indices);
    out.tangents = compute_tangents(&out.positions, &out.normals, &out.uvs, &indices);
    Packed { v: out, indices }
}

pub fn dynamic(mut v: Vertices) -> Mesh {
    if v.tangents.is_empty() && !v.positions.is_empty() {
        let indices: Vec<u32> = (0..v.positions.len() as u32).collect();
        v.tangents = compute_tangents(&v.positions, &v.normals, &v.uvs, &indices);
    }
    let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, v.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, v.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, v.uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, v.tangents)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, v.colours);
    if v.wear.iter().any(|w| w[0] > 0.0 || w[1] > 0.0) {
        m.insert_attribute(Mesh::ATTRIBUTE_UV_1, v.wear);
    }
    m
}

pub fn compress_mesh(m: Mesh) -> Mesh {
    let mut flags = MeshAttributeCompressionFlags::COMPRESS_NORMAL | MeshAttributeCompressionFlags::COMPRESS_TANGENT;
    if let Some(bevy::mesh::VertexAttributeValues::Float32x2(uvs)) = m.attribute(Mesh::ATTRIBUTE_UV_0) {
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for u in uvs {
            for k in 0..2 {
                lo[k] = lo[k].min(u[k]);
                hi[k] = hi[k].max(u[k]);
            }
        }
        let uv_span = (hi[0] - lo[0]).max(hi[1] - lo[1]);
        if uv_span.is_finite() && uv_span <= 32.0 {
            flags |= MeshAttributeCompressionFlags::COMPRESS_UV0;
        }
    }
    let args = MeshCompressionArgs {
        compress_indices: true,
        quantize_attributes: vec![
            (Mesh::ATTRIBUTE_COLOR.id, AttributeQuantization::Unorm8),
            (Mesh::ATTRIBUTE_UV_1.id, AttributeQuantization::Float16),
        ]
        .into(),
        compress_attributes: flags,
    };
    match m.compressed_mesh(&args) {
        Ok(m) => m,
        Err((m, _)) => m,
    }
}

pub fn pack_static(
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    tangents: Vec<[f32; 4]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
) -> Mesh {
    let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    m.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    m.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    m.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    m.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    m.insert_indices(Indices::U32(indices));
    compress_mesh(m)
}

pub struct Packed {
    pub v: Vertices,
    pub indices: Vec<u32>,
}

impl Packed {
    pub fn compressed(self) -> Mesh {
        let Packed { v, indices } = self;
        let has_wear = v.wear.iter().any(|w| w[0] > 0.0 || w[1] > 0.0);
        let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, v.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, v.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, v.uvs)
            .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, v.tangents)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, v.colours)
            .with_inserted_indices(Indices::U32(indices));
        if has_wear {
            m.insert_attribute(Mesh::ATTRIBUTE_UV_1, v.wear);
        }
        compress_mesh(m)
    }
}
