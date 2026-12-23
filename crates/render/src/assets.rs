use crate::defs::Defs;
use crate::light::weather::Weather;
use crate::material::{self, look, Table, World};
use anyhow::{anyhow, Result};
use bevy::asset::{AssetId, RenderAssetUsages};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::skinning::SkinnedMeshInverseBindposes;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, Face, TextureDimension, TextureFormat};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct PartGeom {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub colors: Option<Vec<[f32; 4]>>,
    pub indices: Vec<u32>,
    leaf_ranks: Vec<u16>,
}

fn components(count: usize, indices: &[u32]) -> Vec<usize> {
    let mut groups: Vec<_> = (0..count).collect();
    fn find(groups: &mut [usize], mut i: usize) -> usize {
        while i != groups[i] {
            groups[i] = groups[groups[i]];
            i = groups[i];
        }
        i
    }
    for face in indices.chunks_exact(3) {
        let root = find(&mut groups, face[0] as usize);
        for &corner in &face[1..] {
            let k = find(&mut groups, corner as usize);
            groups[k] = root;
        }
    }
    (0..count).map(|i| find(&mut groups, i)).collect()
}

fn leaf_ranks(count: usize, indices: &[u32]) -> Vec<u16> {
    let groups = components(count, indices);
    indices.chunks_exact(3).map(|face| {
        let group = groups[face[0] as usize] as u32;
        (group.wrapping_mul(0x9e3779b9) >> 16) as u16
    }).collect()
}

#[derive(Clone)]
pub struct ModelPart {
    pub mesh: Handle<Mesh>,
    pub geom: Option<Arc<PartGeom>>,
    pub mat: Handle<World>,
    pub mat_name: String,
    pub is_foliage: bool,
    pub is_paint: bool,
    pub is_emissive_lamp: bool,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

const MAX_BATCH_VERTS: usize = 150_000;

static BATCH_LOD_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

pub fn set_batch_lod(scale: f32) {
    BATCH_LOD_SCALE.store(scale.max(0.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

fn batch_lod() -> f32 {
    f32::from_bits(BATCH_LOD_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

struct BatchAccum {
    center: Vec3,
    mat: Handle<World>,
    bucket: u8,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    tangents: Vec<[f32; 4]>,
    colors: Vec<[f32; 4]>,
    indices: Vec<u32>,
}

pub struct MergedChunk {
    pub center: Vec3,
    pub mat: Handle<World>,
    pub bucket: u8,
    pub mesh: Mesh,
}

pub struct ChunkBatcher {
    source_chunk_size: f32,
    fixed_center: Option<Vec3>,
    active: HashMap<(i32, i32, AssetId<World>, u8), BatchAccum>,
    finished: Vec<BatchAccum>,
}

impl ChunkBatcher {
    pub fn new(chunk_size: f32) -> Self {
        Self {
            source_chunk_size: chunk_size.max(1.0),
            fixed_center: None,
            active: HashMap::new(),
            finished: Vec::new(),
        }
    }

    pub fn local(center: Vec3) -> Self {
        Self {
            source_chunk_size: 0.0,
            fixed_center: Some(center),
            active: HashMap::new(),
            finished: Vec::new(),
        }
    }

    pub fn push_part(&mut self, part: &ModelPart, xform: Transform, tint: Option<[u8; 3]>, bucket: u8) {
        self.push_shaped(part, xform, tint, bucket, None);
    }

    pub fn push_shaped(&mut self, part: &ModelPart, xform: Transform, tint: Option<[u8; 3]>, bucket: u8, shape: Option<&crate::flora::models::TreeFit>) {
        let Some(geom) = &part.geom else {
            return;
        };
        if geom.positions.is_empty() || geom.indices.len() < 3 {
            return;
        }
        let (cx, cz, center) = if let Some(c) = self.fixed_center {
            (0, 0, c)
        } else {
            let cell = self.source_chunk_size.max(32.0);
            let cx = (xform.translation.x / cell).floor() as i32;
            let cz = (xform.translation.z / cell).floor() as i32;
            let center = Vec3::new((cx as f32 + 0.5) * cell, 0.0, (cz as f32 + 0.5) * cell);
            (cx, cz, center)
        };
        let key = (cx, cz, part.mat.id(), bucket);
        if let Some(acc) = self.active.get(&key) {
            if !acc.positions.is_empty() && acc.positions.len() + geom.positions.len() > MAX_BATCH_VERTS {
                if let Some(full) = self.active.remove(&key) {
                    self.finished.push(full);
                }
            }
        }
        let acc = self.active.entry(key).or_insert_with(|| BatchAccum {
            center,
            mat: part.mat.clone(),
            bucket,
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            tangents: Vec::new(),
            colors: Vec::new(),
            indices: Vec::new(),
        });
        let base_v = acc.positions.len() as u32;
        let rot = xform.rotation;
        let scale = xform.scale;
        let inv_scale = Vec3::new(
            if scale.x.abs() > 1e-6 { 1.0 / scale.x } else { 1.0 },
            if scale.y.abs() > 1e-6 { 1.0 / scale.y } else { 1.0 },
            if scale.z.abs() > 1e-6 { 1.0 / scale.z } else { 1.0 },
        );
        let rel_t = xform.translation - center;
        let tint_lin = tint.map(|rgb| {
            let l = LinearRgba::from(Color::srgb_u8(rgb[0], rgb[1], rgb[2]));
            [l.red, l.green, l.blue]
        });
        let n_verts = geom.positions.len();
        acc.positions.reserve(n_verts);
        acc.normals.reserve(n_verts);
        acc.uvs.reserve(n_verts);
        acc.tangents.reserve(n_verts);
        acc.colors.reserve(n_verts);
        acc.indices.reserve(geom.indices.len());
        for i in 0..n_verts {
            let mut local = Vec3::from(geom.positions[i]);
            let mut normal = Vec3::from(geom.normals[i]);
            if let Some(fit) = shape {
                fit.deform(&mut local, &mut normal);
            }
            let p = rot * (local * scale) + rel_t;
            let n = (rot * (normal * inv_scale)).normalize_or(Vec3::Y);
            let tg = geom.tangents[i];
            let tv = (rot * (Vec3::new(tg[0], tg[1], tg[2]) * scale)).normalize_or(Vec3::X);
            let mut col = geom.colors.as_ref().map_or([1.0, 1.0, 1.0, 1.0], |c| c[i]);
            if let Some(tr) = tint_lin {
                col[0] *= tr[0];
                col[1] *= tr[1];
                col[2] *= tr[2];
            }
            acc.positions.push(p.to_array());
            acc.normals.push(n.to_array());
            acc.uvs.push(geom.uvs[i]);
            acc.tangents.push([tv.x, tv.y, tv.z, tg[3]]);
            acc.colors.push(col);
        }
        if let Some(fit) = shape.filter(|fit| fit.leaf_share < 1.0 && !geom.leaf_ranks.is_empty()) {
            let limit = (fit.leaf_share * 65536.0) as u32;
            for (face, rank) in geom.indices.chunks_exact(3).zip(&geom.leaf_ranks) {
                if u32::from(rank.wrapping_add(fit.seed)) < limit {
                    acc.indices.extend(face.iter().map(|i| base_v + i));
                }
            }
        } else {
            acc.indices.extend(geom.indices.iter().map(|i| base_v + i));
        }
    }

    pub fn build(self) -> Vec<MergedChunk> {
        use rayon::prelude::*;
        let mut all = self.finished;
        all.extend(self.active.into_values());
        let fixed = self.fixed_center.is_some();
        all.into_par_iter()
            .filter(|a| !a.positions.is_empty() && a.indices.len() >= 3)
            .filter_map(|mut a| {
                if !fixed {
                    let mut bmin = [f32::INFINITY; 3];
                    let mut bmax = [f32::NEG_INFINITY; 3];
                    for p in &a.positions {
                        for k in 0..3 {
                            bmin[k] = bmin[k].min(p[k]);
                            bmax[k] = bmax[k].max(p[k]);
                        }
                    }
                    let shift = Vec3::new((bmin[0] + bmax[0]) * 0.5, 0.0, (bmin[2] + bmax[2]) * 0.5);
                    if shift.length_squared() > 1e-4 {
                        for p in &mut a.positions {
                            p[0] -= shift.x;
                            p[2] -= shift.z;
                        }
                        a.center += shift;
                    }
                }
                let m = crate::stream::pack::pack_static(a.positions, a.normals, a.uvs, a.tangents, a.colors, a.indices);
                Some(MergedChunk {
                    center: a.center,
                    mat: a.mat,
                    bucket: a.bucket,
                    mesh: m,
                })
            })
            .collect()
    }
}

impl PartGeom {
    fn skyline(&self, leaves: bool, far: bool, scale: f32) -> Option<Self> {
        let mut out = Self {
            positions: Vec::new(), normals: Vec::new(), tangents: Vec::new(), uvs: Vec::new(),
            colors: self.colors.as_ref().map(|_| Vec::new()), indices: Vec::new(), leaf_ranks: Vec::new(),
        };
        let copy = |out: &mut Self, i: usize, position: [f32; 3]| {
            out.positions.push(position);
            out.normals.push(self.normals[i]);
            out.uvs.push(self.uvs[i]);
            out.tangents.push(self.tangents[i]);
            if let (Some(src), Some(dst)) = (&self.colors, &mut out.colors) {
                dst.push(src[i]);
            }
        };
        let groups = components(self.positions.len(), &self.indices);
        if leaves {
            let step = ((if far { 8.0 } else { 2.3 }) * scale).round().max(1.0) as usize;
            let spread = (step as f32).powf(0.36).min(2.25);
            if groups.len() % 9 != 0 || !groups.chunks_exact(9).all(|g| g.iter().all(|v| *v == g[0])) {
                return None;
            }
            for i in (0..groups.len()).step_by(9 * step) {
                let center = Vec3::from(self.positions[i + 4]);
                let start = out.positions.len() as u32;
                for corner in [0, 2, 8, 6] {
                    let p = Vec3::from(self.positions[i + corner]);
                    copy(&mut out, i + corner, (center + (p - center) * spread).to_array());
                }
                out.indices.extend([start, start+1, start+2, start, start+2, start+3]);
            }
            out.leaf_ranks = leaf_ranks(out.positions.len(), &out.indices);
        } else {
            let mut sizes = vec![0; groups.len()];
            for &group in &groups { sizes[group] += 1; }
            let largest = sizes.iter().copied().max()?;
            let threshold = if far { largest } else { largest.min(if scale > 1.2 { 36 } else { 32 }) };
            let mut remap = vec![0; groups.len()];
            for (i, &group) in groups.iter().enumerate() {
                if sizes[group] >= threshold {
                    remap[i] = out.positions.len() as u32;
                    copy(&mut out, i, self.positions[i]);
                }
            }
            for tri in self.indices.chunks_exact(3) {
                if sizes[groups[tri[0] as usize]] >= threshold {
                    out.indices.extend(tri.iter().map(|&i| remap[i as usize]));
                }
            }
        }
        (!out.indices.is_empty()).then_some(out)
    }
}

impl ModelPart {
    pub(crate) fn skyline(&self, far: bool) -> Self {
        let mut part = self.clone();
        if let Some(g) = self.geom.as_ref().and_then(|g| g.skyline(self.is_foliage, far, batch_lod())) {
            part.geom = Some(Arc::new(g));
        }
        part
    }
}

#[derive(Clone)]
pub struct LoadedModel {
    pub parts: Vec<ModelPart>,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

pub struct SkinnedPart {
    pub distant: Option<Handle<Mesh>>,
    pub mesh: Handle<Mesh>,
    pub alternatives: Vec<(String, Handle<Mesh>)>,
    pub mat: Handle<World>,
    pub mat_name: String,
}

pub struct JointInfo {
    pub name: String,
    pub parent: Option<usize>,
    pub rest: Transform,
    pub inverse_bind: Mat4,
}

pub struct AnimTrack<T> {
    pub times: Vec<f32>,
    pub values: Vec<T>,
}

pub struct AnimChannel {
    pub joint: usize,
    pub translations: Option<AnimTrack<Vec3>>,
    pub rotations: Option<AnimTrack<Quat>>,
    pub scales: Option<AnimTrack<Vec3>>,
}

pub struct SkinnedClip {
    pub duration: f32,
    pub channels: Vec<AnimChannel>,
}

pub struct SkinnedModelData {
    pub parts: Vec<SkinnedPart>,
    pub inverse_bindposes: Handle<SkinnedMeshInverseBindposes>,
    pub joints: Vec<JointInfo>,
    pub clips: Vec<SkinnedClip>,
    pub clip_index: HashMap<String, usize>,
    pub bounds_min: Vec3,
    pub bounds_max: Vec3,
}

pub type LoadedSkinnedModel = Arc<SkinnedModelData>;

fn sample_vec3(track: &AnimTrack<Vec3>, t: f32) -> Vec3 {
    let n = track.times.len().min(track.values.len());
    if n == 0 {
        return Vec3::ZERO;
    }
    if n == 1 || t <= track.times[0] {
        return track.values[0];
    }
    if t >= track.times[n - 1] {
        return track.values[n - 1];
    }
    let hi = track.times[..n].partition_point(|&x| x < t).clamp(1, n - 1);
    let lo = hi - 1;
    let span = (track.times[hi] - track.times[lo]).max(1e-6);
    let u = ((t - track.times[lo]) / span).clamp(0.0, 1.0);
    track.values[lo].lerp(track.values[hi], u)
}

fn sample_quat(track: &AnimTrack<Quat>, t: f32) -> Quat {
    let n = track.times.len().min(track.values.len());
    if n == 0 {
        return Quat::IDENTITY;
    }
    if n == 1 || t <= track.times[0] {
        return track.values[0];
    }
    if t >= track.times[n - 1] {
        return track.values[n - 1];
    }
    let hi = track.times[..n].partition_point(|&x| x < t).clamp(1, n - 1);
    let lo = hi - 1;
    let span = (track.times[hi] - track.times[lo]).max(1e-6);
    let u = ((t - track.times[lo]) / span).clamp(0.0, 1.0);
    let a = track.values[lo];
    let mut b = track.values[hi];
    if a.dot(b) < 0.0 {
        b = -b;
    }
    a.slerp(b, u)
}

impl SkinnedModelData {
    pub fn height(&self) -> f32 {
        (self.bounds_max.y - self.bounds_min.y).max(0.05)
    }

    pub fn clip(&self, name: &str) -> Option<usize> {
        if let Some(&i) = self.clip_index.get(name) {
            return Some(i);
        }
        let fallbacks: &[&str] = match name {
            "fly" => &["run", "walk", "idle"],
            "jump" => &["run", "walk", "idle"],
            "climb_down" => &["climb", "walk", "idle"],
            "climb" => &["run", "walk", "idle"],
            "swim" => &["walk", "run", "idle"],
            "attack" => &["run", "idle"],
            "spray" => &["warn", "idle"],
            "warn" | "hit" => &["idle"],
            "crouch" => &["walk", "idle"],
            "perch" => &["sit", "idle"],
            "curl" | "play_dead" => &["sleep", "idle"],
            "sit" | "eat" | "sleep" => &["idle"],
            "run" => &["walk", "idle"],
            "walk" => &["idle"],
            _ => &["idle"],
        };
        for fb in fallbacks {
            if let Some(&i) = self.clip_index.get(*fb) {
                return Some(i);
            }
        }
        (!self.clips.is_empty()).then_some(0)
    }

    pub fn sample_pose(&self, clip_idx: usize, time_s: f32, out: &mut Vec<Transform>) {
        out.clear();
        out.extend(self.joints.iter().map(|j| j.rest));
        let Some(clip) = self.clips.get(clip_idx) else { return };
        let t = if clip.duration > 1e-4 { time_s.rem_euclid(clip.duration) } else { 0.0 };
        for ch in &clip.channels {
            let Some(dst) = out.get_mut(ch.joint) else { continue };
            if let Some(tr) = &ch.translations {
                dst.translation = sample_vec3(tr, t);
            }
            if let Some(rot) = &ch.rotations {
                dst.rotation = sample_quat(rot, t);
            }
            if let Some(sc) = &ch.scales {
                dst.scale = sample_vec3(sc, t);
            }
        }
    }

    pub fn sample_blended(
        &self,
        from_clip: usize,
        from_t: f32,
        to_clip: usize,
        to_t: f32,
        blend: f32,
        tmp: &mut Vec<Transform>,
        out: &mut Vec<Transform>,
    ) {
        if blend >= 0.999 || from_clip == to_clip {
            self.sample_pose(to_clip, to_t, out);
            return;
        }
        if blend <= 0.001 {
            self.sample_pose(from_clip, from_t, out);
            return;
        }
        self.sample_pose(from_clip, from_t, tmp);
        self.sample_pose(to_clip, to_t, out);
        let u = blend.clamp(0.0, 1.0);
        for (a, b) in tmp.iter().zip(out.iter_mut()) {
            b.translation = a.translation.lerp(b.translation, u);
            let mut qb = b.rotation;
            if a.rotation.dot(qb) < 0.0 {
                qb = -qb;
            }
            b.rotation = a.rotation.slerp(qb, u);
            b.scale = a.scale.lerp(b.scale, u);
        }
    }
}

#[derive(Hash, PartialEq, Eq)]
struct MatCacheKey {
    base_color: [u32; 4],
    emissive: [u32; 4],
    metallic: u32,
    roughness: u32,
    reflectance: u32,
    clearcoat: u32,
    clearcoat_roughness: u32,
    diffuse_transmission: u32,
    alpha_tag: u8,
    alpha_cutoff: u32,
    double_sided: bool,
    base_tex: Option<AssetId<Image>>,
    norm_tex: Option<AssetId<Image>>,
    mr_tex: Option<AssetId<Image>>,
    occ_tex: Option<AssetId<Image>>,
    em_tex: Option<AssetId<Image>>,
    foliage: u32,
    kind: u32,
    macro_gain: u32,
    cuttable: u32,
    sheen: u32,
}

#[derive(Resource)]
pub struct ModelLibrary {
    root: PathBuf,
    models: HashMap<String, Option<LoadedModel>>,
    skinned_models: HashMap<String, Option<LoadedSkinnedModel>>,
    textures: HashMap<(u64, bool, bool, u8), Handle<Image>>,
    mat_cache: HashMap<MatCacheKey, Handle<World>>,
    tinted_mats: HashMap<(String, usize, u8, u8, u8), Handle<World>>,
    all_mats: Vec<Handle<World>>,
    max_texture_dim: u32,
    anisotropy: u16,
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn srgb_to_lin(u: u8) -> f32 {
    let x = u as f32 / 255.0;
    if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}

fn lin_to_srgb(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

fn preserve_mask_coverage(image: &mut Image, cutoff: u8, coverage: f32) {
    let mut w = image.width();
    let mut h = image.height();
    let Some(mut data) = image.data.as_deref_mut() else { return };
    while w * h >= 16 {
        let (level, rest) = data.split_at_mut((w * h * 4) as usize);
        let mut histogram = [0i32; 256];
        for pixel in level.chunks_exact(4) {
            histogram[pixel[3] as usize] += 1;
        }
        let target = (coverage * (w * h) as f32).round() as i32;
        let mut count = 0;
        let mut best = (i32::MAX, u8::MAX, cutoff);
        for alpha in (1..=255u8).rev() {
            count += histogram[alpha as usize];
            best = best.min(((count - target).abs(), alpha.abs_diff(cutoff), alpha));
        }
        if best.2 != cutoff {
            let gain = (cutoff as f32 / best.2 as f32).clamp(0.75, 1.65);
            for pixel in level.chunks_exact_mut(4) {
                pixel[3] = (pixel[3] as f32 * gain).round() as u8;
            }
        }
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        data = rest;
    }
}

fn downsample_2x2(cur: &[u8], cur_w: u32, cur_h: u32, srgb: bool, normal: bool) -> (u32, u32, Vec<u8>) {
    let nw = (cur_w / 2).max(1);
    let nh = (cur_h / 2).max(1);
    let mut next = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let y0 = (y * 2).min(cur_h - 1);
        let y1 = (y * 2 + 1).min(cur_h - 1);
        for x in 0..nw {
            let x0 = (x * 2).min(cur_w - 1);
            let x1 = (x * 2 + 1).min(cur_w - 1);
            let idx = [
                ((y0 * cur_w + x0) * 4) as usize,
                ((y0 * cur_w + x1) * 4) as usize,
                ((y1 * cur_w + x0) * 4) as usize,
                ((y1 * cur_w + x1) * 4) as usize,
            ];
            let dst = ((y * nw + x) * 4) as usize;
            if normal {
                let mut n = Vec3::ZERO;
                for i in idx {
                    n.x += cur[i] as f32 / 127.5 - 1.0;
                    n.y += cur[i + 1] as f32 / 127.5 - 1.0;
                    n.z += cur[i + 2] as f32 / 127.5 - 1.0;
                }
                let u = n.normalize_or(Vec3::Z);
                next[dst] = ((u.x * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                next[dst + 1] = ((u.y * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                next[dst + 2] = ((u.z * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                next[dst + 3] = 255;
            } else if srgb {
                let mut rgb = [0.0f32; 3];
                let mut a = 0u32;
                for i in idx {
                    rgb[0] += srgb_to_lin(cur[i]);
                    rgb[1] += srgb_to_lin(cur[i + 1]);
                    rgb[2] += srgb_to_lin(cur[i + 2]);
                    a += cur[i + 3] as u32;
                }
                next[dst] = lin_to_srgb(rgb[0] * 0.25);
                next[dst + 1] = lin_to_srgb(rgb[1] * 0.25);
                next[dst + 2] = lin_to_srgb(rgb[2] * 0.25);
                next[dst + 3] = ((a + 2) / 4) as u8;
            } else {
                for c in 0..4 {
                    let sum: u32 = idx.iter().map(|&i| cur[i + c] as u32).sum();
                    next[dst + c] = ((sum + 2) / 4) as u8;
                }
            }
        }
    }
    (nw, nh, next)
}

pub fn image_from_rgba(mut w: u32, mut h: u32, mut rgba: Vec<u8>, srgb: bool, normal: bool, repeat: bool, anisotropy: u16, max_dim: u32) -> Image {
    let cap = max_dim.max(64);
    while w > cap || h > cap {
        let (nw, nh, next) = downsample_2x2(&rgba, w, h, srgb, normal);
        w = nw;
        h = nh;
        rgba = next;
    }
    let mut mips = 1u32;
    rgba.reserve(rgba.len() / 3 + 64);
    let mut prev_start = 0usize;
    let mut cur_w = w;
    let mut cur_h = h;
    while cur_w > 1 || cur_h > 1 {
        let (nw, nh, next) = downsample_2x2(&rgba[prev_start..], cur_w, cur_h, srgb, normal);
        prev_start = rgba.len();
        rgba.extend_from_slice(&next);
        cur_w = nw;
        cur_h = nh;
        mips += 1;
    }
    let format = if srgb { TextureFormat::Rgba8UnormSrgb } else { TextureFormat::Rgba8Unorm };
    let mut img = Image::new_uninit(
        Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    img.data = Some(rgba);
    img.texture_descriptor.mip_level_count = mips;
    let mode = if repeat { ImageAddressMode::Repeat } else { ImageAddressMode::ClampToEdge };
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: mode,
        address_mode_v: mode,
        address_mode_w: mode,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: anisotropy.max(1),
        ..Default::default()
    });
    img
}

pub fn load_png_image(path: &Path, srgb: bool, normal: bool, repeat: bool, anisotropy: u16, max_dim: u32) -> Result<Image> {
    let bytes = std::fs::read(path).map_err(|e| anyhow!("reading {}: {e}", path.display()))?;
    let dyn_img = image::load_from_memory(&bytes).map_err(|e| anyhow!("decoding {}: {e}", path.display()))?.to_rgba8();
    let (w, h) = dyn_img.dimensions();
    Ok(image_from_rgba(w, h, dyn_img.into_raw(), srgb, normal, repeat, anisotropy, max_dim))
}

fn image_bytes_of<'a>(img: gltf::Image<'a>, blob: &'a [u8]) -> Option<&'a [u8]> {
    match img.source() {
        gltf::image::Source::View { view, .. } => {
            let start = view.offset();
            let end = start + view.length();
            blob.get(start..end)
        }
        gltf::image::Source::Uri { .. } => None,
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

fn collect_node_meshes<'a>(node: gltf::Node<'a>, parent: Mat4, out: &mut Vec<(gltf::Mesh<'a>, Mat4)>) {
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    let world = parent * local;
    if let Some(m) = node.mesh() {
        out.push((m, world));
    }
    for child in node.children() {
        collect_node_meshes(child, world, out);
    }
}

fn distant_skin(source: &Mesh, span: f32) -> Option<Mesh> {
    let VertexAttributeValues::Float32x3(positions) = source.attribute(Mesh::ATTRIBUTE_POSITION)? else { return None };
    let VertexAttributeValues::Uint16x4(joints) = source.attribute(Mesh::ATTRIBUTE_JOINT_INDEX)? else { return None };
    let VertexAttributeValues::Float32x4(weights) = source.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)? else { return None };
    let Indices::U32(indices) = source.indices()? else { return None };
    if indices.len() < 2400 || span <= 0.0 {
        return None;
    }
    let mut cells = HashMap::new();
    let mut keep = Vec::new();
    let remap: Vec<u32> = positions.iter().enumerate().map(|(i, p)| {
        let cell = (Vec3::from(*p) * (32.0 / span)).round().as_ivec3();
        let k = (0..4).max_by(|&a, &b| weights[i][a].total_cmp(&weights[i][b])).unwrap();
        *cells.entry((cell, joints[i][k])).or_insert_with(|| {
            keep.push(i);
            keep.len() as u32 - 1
        })
    }).collect();
    let mut faces = Vec::new();
    for tri in indices.chunks_exact(3) {
        let [a, b, c] = [0, 1, 2].map(|k| remap[tri[k] as usize]);
        if a != b && b != c && c != a {
            faces.extend([a, b, c]);
        }
    }
    if faces.len() < 12 || faces.len() * 2 > indices.len() {
        return None;
    }
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    for (attr, values) in source.attributes() {
        let packed = match values {
            VertexAttributeValues::Float32x2(v) => VertexAttributeValues::Float32x2(keep.iter().map(|&i| v[i]).collect()),
            VertexAttributeValues::Float32x3(v) => VertexAttributeValues::Float32x3(keep.iter().map(|&i| v[i]).collect()),
            VertexAttributeValues::Float32x4(v) => VertexAttributeValues::Float32x4(keep.iter().map(|&i| v[i]).collect()),
            VertexAttributeValues::Uint16x4(v) => VertexAttributeValues::Uint16x4(keep.iter().map(|&i| v[i]).collect()),
            _ => return None,
        };
        mesh.insert_attribute(*attr, packed);
    }
    mesh.insert_indices(Indices::U32(faces));
    Some(mesh)
}

fn skinned_mesh(prim: &gltf::Primitive<'_>, blob: &[u8], bounds_min: &mut Vec3, bounds_max: &mut Vec3) -> Option<Mesh> {
    let reader = prim.reader(|b| (b.index() == 0).then_some(blob));
    let pos_it = reader.read_positions()?;
    let positions: Vec<[f32; 3]> = pos_it.collect();
    if positions.is_empty() {
        return None;
    }
    for p in &positions {
        let v = Vec3::from(*p);
        *bounds_min = bounds_min.min(v);
        *bounds_max = bounds_max.max(v);
    }
    let indices: Vec<u32> = match reader.read_indices() {
        Some(idx) => idx.into_u32().collect(),
        None => (0..positions.len() as u32).collect(),
    };
    if indices.len() < 3 {
        return None;
    }
    let normals: Vec<[f32; 3]> = reader
        .read_normals()
        .map(|it| it.collect())
        .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; positions.len()]);
    let uvs: Vec<[f32; 2]> = reader
        .read_tex_coords(0)
        .map(|tc| tc.into_f32().collect())
        .unwrap_or_else(|| vec![[0.0, 0.0]; positions.len()]);
    let tangents: Vec<[f32; 4]> = reader
        .read_tangents()
        .map(|it| it.collect())
        .unwrap_or_else(|| compute_tangents(&positions, &normals, &uvs, &indices));

    let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
    if let Some(j_it) = reader.read_joints(0) {
        let jv: Vec<[u16; 4]> = j_it.into_u16().collect();
        if jv.len() == positions.len() {
            m.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(jv));
        }
    }
    if let Some(w_it) = reader.read_weights(0) {
        let wv: Vec<[f32; 4]> = w_it.into_f32().collect();
        if wv.len() == positions.len() {
            m.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, wv);
        }
    }
    if let Some(c_it) = reader.read_colors(0) {
        let cv: Vec<[f32; 4]> = c_it.into_rgba_f32().collect();
        if cv.len() == positions.len() {
            m.insert_attribute(Mesh::ATTRIBUTE_COLOR, cv);
        }
    }
    m.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    m.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    m.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    m.insert_indices(Indices::U32(indices));

    Some(m)
}

fn load_outfits(path: &Path, joints: &[JointInfo], parts: &mut [SkinnedPart], meshes: &mut Assets<Mesh>) -> Result<()> {
    let gltf = gltf::Gltf::open(path)?;
    let blob = gltf.blob.as_deref().ok_or_else(|| anyhow!("missing pedestrian mesh data"))?;
    let skin = gltf.skins().next().ok_or_else(|| anyhow!("missing pedestrian skin"))?;
    if !skin.joints().map(|n| n.name().unwrap_or_default()).eq(joints.iter().map(|j| j.name.as_str())) {
        return Err(anyhow!("pedestrian skeleton mismatch"));
    }
    let mut outfits = Vec::new();
    for group in gltf.meshes() {
        let name = group.name().ok_or_else(|| anyhow!("unnamed pedestrian mesh"))?;
        for prim in group.primitives() {
            let material = prim.material().name().unwrap_or_default();
            let slot = parts.iter().position(|part| part.mat_name == material)
                .ok_or_else(|| anyhow!("unknown pedestrian material {material}"))?;
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = Vec3::splat(f32::NEG_INFINITY);
            let mesh = skinned_mesh(&prim, blob, &mut lo, &mut hi).ok_or_else(|| anyhow!("invalid pedestrian mesh {name}"))?;
            outfits.push((slot, name.to_owned(), mesh));
        }
    }
    for (slot, name, mesh) in outfits {
        parts[slot].alternatives.push((name, meshes.add(mesh)));
    }
    Ok(())
}

impl ModelLibrary {
    pub fn new(root: PathBuf) -> ModelLibrary {
        ModelLibrary {
            root,
            models: HashMap::new(),
            skinned_models: HashMap::new(),
            textures: HashMap::new(),
            mat_cache: HashMap::new(),
            tinted_mats: HashMap::new(),
            all_mats: Vec::new(),
            max_texture_dim: 2048,
            anisotropy: 8,
        }
    }

    pub fn set_texture_limits(&mut self, max_dim: u32, anisotropy: u16) {
        self.max_texture_dim = max_dim.max(64);
        self.anisotropy = anisotropy.max(1);
    }

    pub fn forget(&mut self, prefix: &str) {
        self.models.retain(|k, _| !k.starts_with(prefix));
    }

    pub fn release_static_geom(&mut self) {
        for (key, loaded) in &mut self.models {
            if key.starts_with("furniture/") {
                continue;
            }
            if let Some(m) = loaded {
                for p in &mut m.parts {
                    p.geom = None;
                }
            }
        }
    }

    

    fn get_or_add_mat(
        &mut self,
        std_mat: StandardMaterial,
        u: material::SurfaceUniform,
        lit: Handle<Image>,
        is_foliage: bool,
        materials: &mut Assets<World>,
    ) -> Handle<World> {
        let bc = std_mat.base_color.to_linear();
        let (alpha_tag, alpha_cutoff) = match std_mat.alpha_mode {
            AlphaMode::Opaque => (0, 0),
            AlphaMode::Mask(c) => (1, c.to_bits()),
            AlphaMode::Blend => (2, 0),
            AlphaMode::Premultiplied => (3, 0),
            AlphaMode::AlphaToCoverage => (4, 0),
            AlphaMode::Add => (5, 0),
            AlphaMode::Multiply => (6, 0),
        };
        let untex = std_mat.base_color_texture.is_none()
            && std_mat.normal_map_texture.is_none()
            && std_mat.metallic_roughness_texture.is_none()
            && std_mat.occlusion_texture.is_none()
            && std_mat.emissive_texture.is_none();
        let qf = |v: f32, step: f32| ((v / step).round() * step).to_bits();
        let key = MatCacheKey {
            base_color: [bc.red.to_bits(), bc.green.to_bits(), bc.blue.to_bits(), bc.alpha.to_bits()],
            emissive: [
                std_mat.emissive.red.to_bits(),
                std_mat.emissive.green.to_bits(),
                std_mat.emissive.blue.to_bits(),
                std_mat.emissive.alpha.to_bits(),
            ],
            metallic: if untex { qf(std_mat.metallic, 0.1) } else { std_mat.metallic.to_bits() },
            roughness: if untex { qf(std_mat.perceptual_roughness, 0.1) } else { std_mat.perceptual_roughness.to_bits() },
            reflectance: if untex { qf(std_mat.reflectance, 0.15) } else { std_mat.reflectance.to_bits() },
            clearcoat: std_mat.clearcoat.to_bits(),
            clearcoat_roughness: std_mat.clearcoat_perceptual_roughness.to_bits(),
            diffuse_transmission: std_mat.diffuse_transmission.to_bits(),
            alpha_tag,
            alpha_cutoff,
            double_sided: std_mat.double_sided,
            base_tex: std_mat.base_color_texture.as_ref().map(Handle::id),
            norm_tex: std_mat.normal_map_texture.as_ref().map(Handle::id),
            mr_tex: std_mat.metallic_roughness_texture.as_ref().map(Handle::id),
            occ_tex: std_mat.occlusion_texture.as_ref().map(Handle::id),
            em_tex: std_mat.emissive_texture.as_ref().map(Handle::id),
            foliage: is_foliage as u32,
            kind: u.look.x.to_bits(),
            macro_gain: u.tex.z.to_bits(),
            cuttable: u.cut_from.w.to_bits(),
            sheen: u.wind.w.to_bits(),
        };
        if let Some(h) = self.mat_cache.get(&key) {
            return h.clone();
        }
        let alpha_mask = matches!(std_mat.alpha_mode, AlphaMode::Mask(_));
        let handle = materials.add(World {
            base: std_mat,
            extension: material::Surface { u, lit, pavement: None, frame: material::frame::IMAGE, alpha_mask },
        });
        self.mat_cache.insert(key, handle.clone());
        self.all_mats.push(handle.clone());
        handle
    }

    pub fn all_materials(&self) -> &[Handle<World>] {
        &self.all_mats
    }

    fn upload_embedded(
        &mut self,
        src: gltf::Image<'_>,
        blob: &[u8],
        srgb: bool,
        normal: bool,
        cutoff: u8,
        images: &mut Assets<Image>,
    ) -> Option<Handle<Image>> {
        let bytes = image_bytes_of(src, blob)?;
        let h = fnv1a(bytes);
        let key = (h, srgb, normal, cutoff);
        if let Some(existing) = self.textures.get(&key) {
            return Some(existing.clone());
        }
        let dyn_img = image::load_from_memory(bytes).ok()?.to_rgba8();
        let (w, h_px) = dyn_img.dimensions();
        let glb_dim = self.max_texture_dim.max(256);
        let coverage = (cutoff > 0).then(|| {
            dyn_img.pixels().filter(|p| p[3] >= cutoff).count() as f32 / (w * h_px) as f32
        });
        let mut image = image_from_rgba(w, h_px, dyn_img.into_raw(), srgb, normal, true, self.anisotropy, glb_dim);
        if let Some(fraction) = coverage {
            preserve_mask_coverage(&mut image, cutoff, fraction);
        }
        let handle = images.add(image);
        self.textures.insert(key, handle.clone());
        Some(handle)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_glb_material(
        &mut self,
        gmat: &gltf::Material<'_>,
        blob: &[u8],
        defs: &Defs,
        is_foliage: bool,
        is_paint: bool,
        images: &mut Assets<Image>,
    ) -> (StandardMaterial, f32) {
        let mat_raw = gmat.name().unwrap_or("").to_ascii_lowercase();
        let mat_lower = mat_raw
            .rsplit_once('.')
            .filter(|(_, tail)| tail.len() == 3 && tail.bytes().all(|b| b.is_ascii_digit()))
            .map_or(mat_raw.as_str(), |(head, _)| head);
        let pbr = gmat.pbr_metallic_roughness();
        let bc = pbr.base_color_factor();
        let base_color = LinearRgba::new(bc[0], bc[1], bc[2], bc[3]);
        let raw_alpha = match gmat.alpha_mode() {
            gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
            gltf::material::AlphaMode::Mask => AlphaMode::Mask(gmat.alpha_cutoff().unwrap_or(defs.materials.bake.alpha_cutoff)),
            gltf::material::AlphaMode::Blend => AlphaMode::Premultiplied,
        };
        let is_fur = mat_lower.ends_with("_fur");
        let is_plumage = mat_lower.ends_with("_plumage");
        let is_strands = mat_lower.ends_with("_card_fur") || mat_lower.ends_with("_card_plumage");
        let is_eye = mat_lower == "eye" || mat_lower.ends_with("_eye");
        let is_nose = mat_lower.ends_with("_nose");
        let is_glass = matches!(raw_alpha, AlphaMode::Premultiplied) || mat_lower == "glass" || mat_lower.starts_with("glass_");
        let is_fabric = mat_lower.starts_with("fabric") || mat_lower.starts_with("clothing");
        let em = gmat.emissive_factor();
        let em_strength = gmat.emissive_strength().unwrap_or(1.0);
        let emissive = LinearRgba::rgb(em[0] * em_strength * 6.0, em[1] * em_strength * 6.0, em[2] * em_strength * 6.0);
        let is_double = is_foliage || is_glass;

        let cutoff = match raw_alpha {
            AlphaMode::Mask(value) if is_foliage || is_strands => (255.0 * value).ceil() as u8,
            _ => 0,
        };
        let base_color_texture = pbr.base_color_texture().and_then(|t| self.upload_embedded(t.texture().source(), blob, true, false, cutoff, images));
        let normal_map_texture = gmat.normal_texture().and_then(|t| self.upload_embedded(t.texture().source(), blob, false, true, 0, images));
        let metallic_roughness_texture = pbr.metallic_roughness_texture().and_then(|t| self.upload_embedded(t.texture().source(), blob, false, false, 0, images));
        let occlusion_texture = if self.max_texture_dim <= 512 {
            None
        } else {
            gmat.occlusion_texture().and_then(|t| self.upload_embedded(t.texture().source(), blob, false, false, 0, images))
        };
        let emissive_texture = gmat.emissive_texture().and_then(|t| self.upload_embedded(t.texture().source(), blob, true, false, 0, images));

        let mut roughness = pbr.roughness_factor();
        let reflectance = if is_fur {
            roughness = roughness.max(0.80);
            0.10
        } else if is_plumage {
            roughness = roughness.max(0.68);
            0.13
        } else if mat_lower == "eye" {
            roughness = 0.24;
            0.40
        } else if is_eye {
            roughness = roughness.clamp(0.12, 0.23);
            0.32
        } else if is_nose {
            roughness = roughness.clamp(0.25, 0.46);
            0.29
        } else if is_glass {
            roughness = roughness.clamp(0.08, 0.14);
            0.86
        } else if is_foliage {
            0.24
        } else if is_fabric {
            0.22
        } else {
            0.48
        };

        let mut std_mat = StandardMaterial {
            base_color: Color::LinearRgba(base_color),
            base_color_texture,
            normal_map_texture,
            metallic_roughness_texture,
            occlusion_texture,
            emissive,
            emissive_texture,
            metallic: pbr.metallic_factor(),
            perceptual_roughness: roughness,
            reflectance,
            alpha_mode: raw_alpha,
            double_sided: is_double,
            cull_mode: if is_double || is_strands { None } else { Some(Face::Back) },
            ..default()
        };
        if is_paint {
            std_mat.clearcoat = 0.85;
            std_mat.clearcoat_perceptual_roughness = 0.14;
        }
        if is_foliage {
            std_mat.diffuse_transmission = defs.materials.look.foliage.diffuse_transmission;
        }
        let sheen = if is_fur { 1.0 } else if is_plumage { 0.85 } else { 0.0 };
        (std_mat, sheen)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn get_or_load(
        &mut self,
        key: &str,
        table: &Table,
        defs: &Defs,
        weather: &Weather,
        place: look::Place,
        images: &mut Assets<Image>,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<World>,
    ) -> Option<LoadedModel> {
        if let Some(cached) = self.models.get(key) {
            return cached.clone();
        }
        let path = self.root.join("assets").join("models").join(format!("{key}.glb"));
        let loaded = self.load_one(key, &path, table, defs, weather, place, images, meshes, materials).ok();
        self.models.insert(key.to_string(), loaded.clone());
        loaded
    }

    #[allow(clippy::too_many_arguments)]
    fn load_one(
        &mut self,
        key: &str,
        path: &Path,
        table: &Table,
        defs: &Defs,
        weather: &Weather,
        place: look::Place,
        images: &mut Assets<Image>,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<World>,
    ) -> Result<LoadedModel> {
        let bytes = std::fs::read(path).map_err(|e| anyhow!("reading {}: {e}", path.display()))?;
        let gltf = gltf::Gltf::from_slice(&bytes).map_err(|e| anyhow!("parsing {}: {e}", path.display()))?;
        let blob = gltf.blob.as_deref().unwrap_or(&[]);
        let mut node_meshes = Vec::new();
        if let Some(scene) = gltf.default_scene().or_else(|| gltf.scenes().next()) {
            for n in scene.nodes() {
                collect_node_meshes(n, Mat4::IDENTITY, &mut node_meshes);
            }
        }
        if node_meshes.is_empty() {
            for m in gltf.meshes() {
                node_meshes.push((m, Mat4::IDENTITY));
            }
        }
        let cuttable = key.starts_with("arch/") || key.starts_with("furniture/");
        let mut parts = Vec::new();
        let mut model_min = Vec3::splat(f32::INFINITY);
        let mut model_max = Vec3::splat(f32::NEG_INFINITY);
        for (gmesh, xform) in node_meshes {
            let norm_mat = Mat3::from_mat4(xform).inverse().transpose();
            for prim in gmesh.primitives() {
                let reader = prim.reader(|b| (b.index() == 0).then_some(blob));
                let Some(pos_it) = reader.read_positions() else { continue };
                let positions: Vec<[f32; 3]> = pos_it
                    .map(|p| {
                        let v = xform.transform_point3(Vec3::from(p));
                        [v.x, v.y, v.z]
                    })
                    .collect();
                if positions.is_empty() {
                    continue;
                }
                let indices: Vec<u32> = match reader.read_indices() {
                    Some(idx) => idx.into_u32().collect(),
                    None => (0..positions.len() as u32).collect(),
                };
                if indices.len() < 3 {
                    continue;
                }
                let normals: Vec<[f32; 3]> = match reader.read_normals() {
                    Some(nit) => nit
                        .map(|n| {
                            let v = (norm_mat * Vec3::from(n)).normalize_or(Vec3::Y);
                            [v.x, v.y, v.z]
                        })
                        .collect(),
                    None => {
                        let mut acc = vec![Vec3::ZERO; positions.len()];
                        for tri in indices.chunks_exact(3) {
                            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                            let n = (Vec3::from(positions[i1]) - Vec3::from(positions[i0]))
                                .cross(Vec3::from(positions[i2]) - Vec3::from(positions[i0]));
                            acc[i0] += n;
                            acc[i1] += n;
                            acc[i2] += n;
                        }
                        acc.into_iter().map(|v| v.normalize_or(Vec3::Y).to_array()).collect()
                    }
                };
                let uvs: Vec<[f32; 2]> = match reader.read_tex_coords(0) {
                    Some(tc) => tc.into_f32().collect(),
                    None => vec![[0.0, 0.0]; positions.len()],
                };
                let tangents: Vec<[f32; 4]> = match reader.read_tangents() {
                    Some(tit) => tit
                        .map(|t| {
                            let v = (norm_mat * Vec3::new(t[0], t[1], t[2])).normalize_or(Vec3::X);
                            [v.x, v.y, v.z, t[3]]
                        })
                        .collect(),
                    None => compute_tangents(&positions, &normals, &uvs, &indices),
                };
                let mut pmin = Vec3::splat(f32::INFINITY);
                let mut pmax = Vec3::splat(f32::NEG_INFINITY);
                for p in &positions {
                    let v = Vec3::from(*p);
                    pmin = pmin.min(v);
                    pmax = pmax.max(v);
                }
                model_min = model_min.min(pmin);
                model_max = model_max.max(pmax);

                let gmat = prim.material();
                let mat_name = gmat.name().unwrap_or("").to_string();
                let mat_lower = mat_name.to_ascii_lowercase();
                let pbr = gmat.pbr_metallic_roughness();
                let bc = pbr.base_color_factor();
                let is_foliage = matches!(gmat.alpha_mode(), gltf::material::AlphaMode::Mask)
                    || mat_lower.contains("foliage")
                    || mat_lower.contains("leaf")
                    || mat_lower.contains("leaves")
                    || mat_lower.contains("needle")
                    || mat_lower.contains("frond")
                    || mat_lower.contains("blossom")
                    || mat_lower.contains("petal");
                let is_paint = mat_lower == "body_paint" || mat_lower.starts_with("body_paint");
                let em = gmat.emissive_factor();
                let is_emissive_lamp = mat_lower.starts_with("emissive") || (em[0] + em[1] + em[2]) > 0.05;
                let (mut std_mat, sheen) = self.build_glb_material(&gmat, blob, defs, is_foliage, is_paint, images);
                let is_glass = matches!(std_mat.alpha_mode, AlphaMode::Premultiplied) || mat_lower == "glass" || mat_lower.starts_with("glass_");
                let vehicle = key.starts_with("vehicles/");
                if vehicle && mat_lower != "tyre" {
                    std_mat.normal_map_texture = None;
                }
                if vehicle && is_glass {
                    std_mat.reflectance = 0.48;
                    std_mat.double_sided = false;
                    std_mat.cull_mode = Some(Face::Back);
                }
                let fold_color = !is_emissive_lamp && !is_paint && !is_glass && matches!(std_mat.alpha_mode, AlphaMode::Opaque);
                let vc_tint = if fold_color && (bc[0] - 1.0).abs() + (bc[1] - 1.0).abs() + (bc[2] - 1.0).abs() > 1e-4 {
                    std_mat.base_color = Color::LinearRgba(LinearRgba::new(1.0, 1.0, 1.0, bc[3]));
                    Some([bc[0], bc[1], bc[2]])
                } else {
                    None
                };
                if is_paint {
                    std_mat.base_color = Color::WHITE;
                    std_mat.metallic = 0.28;
                    std_mat.reflectance = 0.32;
                    std_mat.perceptual_roughness = if std_mat.metallic_roughness_texture.is_some() { 1.0 } else { 0.28 };
                    std_mat.clearcoat = 0.32;
                    std_mat.clearcoat_perceptual_roughness = 0.14;
                }

                let mut colors: Option<Vec<[f32; 4]>> = if let Some(cols) = reader.read_colors(0) {
                    let vc: Vec<[f32; 4]> = cols.into_rgba_f32().collect();
                    (vc.len() == positions.len()).then_some(vc)
                } else if is_foliage {
                    let inv_h = 1.0 / (pmax.y - pmin.y).max(0.25);
                    Some(
                        positions
                            .iter()
                            .map(|p| {
                                let t = ((p[1] - pmin.y) * inv_h).clamp(0.0, 1.0);
                                let sky = 0.55 + 0.45 * t;
                                [1.0, 1.0, 1.0, sky]
                            })
                            .collect(),
                    )
                } else if !is_emissive_lamp && !key.starts_with("furniture/") {
                    let inv_h = 1.0 / (pmax.y - pmin.y).max(0.25);
                    Some(
                        positions
                            .iter()
                            .map(|p| {
                                let t = ((p[1] - pmin.y) * inv_h).clamp(0.0, 1.0);
                                let sky = 0.78 + 0.22 * t;
                                [1.0, 1.0, 1.0, sky]
                            })
                            .collect(),
                    )
                } else {
                    None
                };
                if let Some(tr) = vc_tint {
                    if let Some(vc) = &mut colors {
                        for c in vc.iter_mut() {
                            c[0] *= tr[0];
                            c[1] *= tr[1];
                            c[2] *= tr[2];
                        }
                    } else {
                        colors = Some(vec![[tr[0], tr[1], tr[2], 1.0]; positions.len()]);
                    }
                }

                let mut m = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
                if let Some(vc) = &colors {
                    m.insert_attribute(Mesh::ATTRIBUTE_COLOR, vc.clone());
                }
                m.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions.clone());
                m.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals.clone());
                m.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs.clone());
                m.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents.clone());
                m.insert_indices(Indices::U32(indices.clone()));

                let canopy = is_foliage && key.starts_with("flora/tree_");
                let geom = Some(Arc::new(PartGeom {
                    leaf_ranks: if canopy { leaf_ranks(positions.len(), &indices) } else { Vec::new() },
                    positions,
                    normals,
                    uvs,
                    tangents,
                    colors,
                    indices,
                }));

                let outdoor = !key.starts_with("furniture/");
                let macro_gain = if outdoor && !vehicle && !is_emissive_lamp && !is_foliage && !is_paint { 0.45 } else { 0.0 };
                let mut u = material::surface_for_glb(is_foliage, cuttable, outdoor, macro_gain, weather, &defs.weather, &defs.materials.look, place);
                let undergrowth = ["flora/shrub", "flora/hedge", "flora/bramble"].iter().any(|k| key.starts_with(k));
                if key.starts_with("flora/") && (is_foliage || undergrowth) {
                    u.cut_from.w = material::FOLIAGE_CUT;
                }
                if canopy {
                    u.look.x = if key == "flora/tree_weeping_0" {
                        material::look::Look::Willow.code()
                    } else {
                        material::look::Look::Canopy.code()
                    };
                } else if vehicle && is_glass {
                    u.look.x = material::look::Look::VehicleGlass.code();
                } else if vehicle && is_paint {
                    u.look.x = material::look::Look::VehiclePaint.code();
                }
                u.wind.w = sheen;
                let mat_handle = self.get_or_add_mat(std_mat, u, table.lit.clone(), is_foliage, materials);
                parts.push(ModelPart {
                    mesh: meshes.add(m),
                    geom,
                    mat: mat_handle,
                    mat_name,
                    is_foliage,
                    is_paint,
                    is_emissive_lamp,
                    bounds_min: pmin,
                    bounds_max: pmax,
                });
            }
        }
        if parts.is_empty() {
            return Err(anyhow!("no primitives in {}", path.display()));
        }
        Ok(LoadedModel { parts, bounds_min: model_min, bounds_max: model_max })
    }

    pub fn parked_lens(&mut self, part: &ModelPart, materials: &mut Assets<World>) -> Handle<World> {
        let Some(lens) = materials.get(&part.mat) else { return part.mat.clone() };
        let mut base = lens.base.clone();
        base.emissive = LinearRgba::BLACK;
        base.emissive_texture = None;
        base.perceptual_roughness = 0.19;
        base.reflectance = 0.64;
        self.get_or_add_mat(base, lens.extension.u, lens.extension.lit.clone(), false, materials)
    }

    pub fn tinted_material(
        &mut self,
        model_key: &str,
        part_idx: usize,
        rgb: [u8; 3],
        base_mat: &Handle<World>,
        materials: &mut Assets<World>,
    ) -> Handle<World> {
        let q = (rgb[0] & 0xf0, rgb[1] & 0xf0, rgb[2] & 0xf0);
        let cache_key = (model_key.to_string(), part_idx, q.0, q.1, q.2);
        if let Some(h) = self.tinted_mats.get(&cache_key) {
            return h.clone();
        }
        let Some(orig) = materials.get(base_mat).cloned() else {
            return base_mat.clone();
        };
        let mut cloned = orig;
        let lin = LinearRgba::from(Color::srgb_u8(q.0 | (q.0 >> 4), q.1 | (q.1 >> 4), q.2 | (q.2 >> 4)));
        let a = cloned.base.base_color.alpha();
        cloned.base.base_color = Color::LinearRgba(LinearRgba::new(lin.red, lin.green, lin.blue, a));
        let h = materials.add(cloned);
        self.tinted_mats.insert(cache_key, h.clone());
        self.all_mats.push(h.clone());
        h
    }

    #[allow(clippy::too_many_arguments)]
    pub fn get_or_load_skinned(
        &mut self,
        key: &str,
        table: &Table,
        defs: &Defs,
        weather: &Weather,
        place: look::Place,
        images: &mut Assets<Image>,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<World>,
        bindposes: &mut Assets<SkinnedMeshInverseBindposes>,
    ) -> Option<LoadedSkinnedModel> {
        if let Some(cached) = self.skinned_models.get(key) {
            return cached.clone();
        }
        let path = self.root.join("assets").join("models").join(format!("{key}.glb"));
        let loaded = self
            .load_skinned_one(&path, table, defs, weather, place, images, meshes, materials, bindposes)
            .ok()
            .map(Arc::new);
        self.skinned_models.insert(key.to_string(), loaded.clone());
        loaded
    }

    #[allow(clippy::too_many_arguments)]
    fn load_skinned_one(
        &mut self,
        path: &Path,
        table: &Table,
        defs: &Defs,
        weather: &Weather,
        place: look::Place,
        images: &mut Assets<Image>,
        meshes: &mut Assets<Mesh>,
        materials: &mut Assets<World>,
        bindposes: &mut Assets<SkinnedMeshInverseBindposes>,
    ) -> Result<SkinnedModelData> {
        let bytes = std::fs::read(path).map_err(|e| anyhow!("reading {}: {e}", path.display()))?;
        let gltf = gltf::Gltf::from_slice(&bytes).map_err(|e| anyhow!("parsing {}: {e}", path.display()))?;
        let blob = gltf.blob.as_deref().unwrap_or(&[]);

        let mut parent_of: HashMap<usize, usize> = HashMap::new();
        for node in gltf.nodes() {
            for ch in node.children() {
                parent_of.insert(ch.index(), node.index());
            }
        }

        let mut joints = Vec::new();
        let mut node_to_joint: HashMap<usize, usize> = HashMap::new();
        if let Some(skin) = gltf.skins().next() {
            let ibms: Vec<Mat4> = skin
                .reader(|b| (b.index() == 0).then_some(blob))
                .read_inverse_bind_matrices()
                .map(|it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                .unwrap_or_default();
            let skin_nodes: Vec<gltf::Node<'_>> = skin.joints().collect();
            for (ji, n) in skin_nodes.iter().enumerate() {
                node_to_joint.insert(n.index(), ji);
            }
            for (ji, n) in skin_nodes.iter().enumerate() {
                let (t, r, s) = n.transform().decomposed();
                let rest = Transform {
                    translation: Vec3::from(t),
                    rotation: Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize(),
                    scale: Vec3::from(s),
                };
                let parent = parent_of.get(&n.index()).and_then(|pi| node_to_joint.get(pi).copied());
                let inverse_bind = ibms.get(ji).copied().unwrap_or(Mat4::IDENTITY);
                joints.push(JointInfo { name: n.name().unwrap_or_default().to_owned(), parent, rest, inverse_bind });
            }
        }

        let mut clips = Vec::new();
        let mut clip_index = HashMap::new();
        for anim in gltf.animations() {
            let mut by_joint: HashMap<usize, AnimChannel> = HashMap::new();
            let mut duration = 0.0f32;
            for ch in anim.channels() {
                let Some(&joint) = node_to_joint.get(&ch.target().node().index()) else { continue };
                let reader = ch.reader(|b| (b.index() == 0).then_some(blob));
                let Some(times_it) = reader.read_inputs() else { continue };
                let times: Vec<f32> = times_it.collect();
                if let Some(&last) = times.last() {
                    duration = duration.max(last);
                }
                let Some(outs) = reader.read_outputs() else { continue };
                let entry = by_joint.entry(joint).or_insert_with(|| AnimChannel {
                    joint,
                    translations: None,
                    rotations: None,
                    scales: None,
                });
                match outs {
                    gltf::animation::util::ReadOutputs::Translations(it) => {
                        entry.translations = Some(AnimTrack { times, values: it.map(Vec3::from).collect() });
                    }
                    gltf::animation::util::ReadOutputs::Rotations(it) => {
                        entry.rotations = Some(AnimTrack {
                            times,
                            values: it.into_f32().map(|q| Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize()).collect(),
                        });
                    }
                    gltf::animation::util::ReadOutputs::Scales(it) => {
                        entry.scales = Some(AnimTrack { times, values: it.map(Vec3::from).collect() });
                    }
                    gltf::animation::util::ReadOutputs::MorphTargetWeights(_) => {}
                }
            }
            let mut channels: Vec<AnimChannel> = by_joint.into_values().collect();
            channels.sort_by_key(|c| c.joint);
            let name = anim.name().unwrap_or("").to_string();
            let idx = clips.len();
            if !name.is_empty() {
                clip_index.insert(name, idx);
            }
            clips.push(SkinnedClip { duration, channels });
        }

        let mut parts = Vec::new();
        let mut bounds_min = Vec3::splat(f32::INFINITY);
        let mut bounds_max = Vec3::splat(f32::NEG_INFINITY);
        for gmesh in gltf.meshes() {
            for prim in gmesh.primitives() {
                let Some(m) = skinned_mesh(&prim, blob, &mut bounds_min, &mut bounds_max) else { continue };
                let gmat = prim.material();
                let mat_name = gmat.name().unwrap_or("").to_string();
                let (std_mat, sheen) = self.build_glb_material(&gmat, blob, defs, false, false, images);

                let mut u = material::surface_for_glb(false, false, false, 0.0, weather, &defs.weather, &defs.materials.look, place);
                u.cut_from.w = 0.0;
                u.wind.w = sheen;
                let mat_handle = self.get_or_add_mat(std_mat, u, table.lit.clone(), false, materials);
                parts.push(SkinnedPart {
                    distant: None,
                    mesh: meshes.add(m),
                    alternatives: Vec::new(),
                    mat: mat_handle,
                    mat_name,
                });
            }
        }
        if parts.is_empty() {
            return Err(anyhow!("no primitives in {}", path.display()));
        }
        if path.ends_with("figures/person.glb") {
            let variants = self.root.join("assets/models/people/variants.glb");
            if let Err(e) = load_outfits(&variants, &joints, &mut parts, meshes) {
                warn!("Failed to load pedestrian meshes: {e}");
            }
        }
        if !path.ends_with("figures/person.glb") {
            let span = (bounds_max - bounds_min).max_element();
            for part in &mut parts {
                if !part.mat_name.contains("_card_") {
                    if let Some(m) = meshes.get(&part.mesh).and_then(|m| distant_skin(m, span)) {
                        part.distant = Some(meshes.add(m));
                    }
                }
            }
        }
        let ibms: Vec<Mat4> = joints.iter().map(|j| j.inverse_bind).collect();
        let inverse_bindposes = bindposes.add(SkinnedMeshInverseBindposes::from(ibms));
        Ok(SkinnedModelData {
            parts,
            inverse_bindposes,
            joints,
            clips,
            clip_index,
            bounds_min,
            bounds_max,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_part(mat: Handle<World>, alpha: f32) -> ModelPart {
        let geom = Some(Arc::new(PartGeom {
            leaf_ranks: Vec::new(),
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; 3],
            colors: Some(vec![[1.0, 1.0, 1.0, alpha]; 3]),
            indices: vec![0, 1, 2],
        }));
        ModelPart {
            mesh: Handle::default(),
            geom,
            mat,
            mat_name: String::new(),
            is_foliage: true,
            is_paint: false,
            is_emissive_lamp: false,
            bounds_min: Vec3::ZERO,
            bounds_max: Vec3::ONE,
        }
    }

    #[test]
    fn distant_skin_preserves_separate_joints_and_remaps_attributes() {
        let mut src = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
        let mut positions = Vec::new();
        let mut joints = Vec::new();
        let mut indices = Vec::new();
        for j in 0..2u16 {
            for i in 0..512 {
                let x = i as f32 / 512.0;
                let base = positions.len() as u32;
                positions.extend([[x, 0.0, 0.0], [x, 1.0, 0.0], [x + 1.0 / 512.0, 0.0, 0.0]]);
                joints.extend([[j, 0, 0, 0]; 3]);
                indices.extend([base, base + 1, base + 2]);
            }
        }
        src.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, vec![[1.0, 0.0, 0.0, 0.0]; positions.len()]);
        src.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        src.insert_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(joints));
        src.insert_indices(Indices::U32(indices));
        let mesh = distant_skin(&src, 1.0).unwrap();
        assert!(mesh.count_vertices() < 200);
        let VertexAttributeValues::Uint16x4(ids) = mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX).unwrap() else { panic!() };
        let Indices::U32(faces) = mesh.indices().unwrap() else { panic!() };
        assert_eq!(faces.len(), 2 * 32 * 3);
        for tri in faces.chunks_exact(3) {
            assert!(tri.iter().all(|&i| ids[i as usize] == ids[tri[0] as usize]));
        }
        assert_ne!(ids[faces[0] as usize], ids[*faces.last().unwrap() as usize]);
    }

    #[test]
    fn skyline_reduces_whole_sprays_and_keeps_the_trunk() {
        let mut geometry = PartGeom {
            positions: Vec::new(), normals: vec![[0.,0.,1.]; 36], uvs: Vec::new(),
            colors: None, tangents: vec![[1.,0.,0.,1.]; 36], indices: Vec::new(), leaf_ranks: Vec::new(),
        };
        for k in 0..4 {
            for i in 0..9 {
                let u = (i % 3) as f32 * 0.5;
                let v = (i / 3) as f32 * 0.5;
                geometry.positions.push([u + 4.0*k as f32, v, 0.0]);
                geometry.uvs.push([u, v]);
            }
            for q in [0,1,3,4] {
                geometry.indices.extend([0,1,4,0,4,3].map(|j| k*9+q+j));
            }
        }
        let reduced = geometry.skyline(true, false, 1.0).unwrap();
        assert_eq!(reduced.positions.len(), 8);
        assert_eq!(reduced.indices.len(), 12);
        assert_eq!(&reduced.uvs[..4], &[[0.,0.],[1.,0.],[1.,1.],[0.,1.]]);
        assert_eq!(reduced.leaf_ranks[0], reduced.leaf_ranks[1]);
        geometry.indices.extend([0,1,9]);
        let wood = geometry.skyline(false, true, 1.0).unwrap();
        assert_eq!(wood.positions.len(), 18);
        assert!(wood.indices.iter().all(|&i| i < 18));
    }

    #[test]
    fn distant_leaf_masks_retain_coverage_without_changing_rgb() {
        let pixels = (0..16).flat_map(|i| [30, 80, 20, if i < 5 { 95 } else { 12 }]).collect();
        let mut image = image_from_rgba(4, 4, pixels, true, false, true, 1, 256);
        preserve_mask_coverage(&mut image, 128, 5.0 / 16.0);
        let level = &image.data.unwrap()[..64];
        assert_eq!(level.chunks_exact(4).filter(|p| p[3] >= 128).count(), 5);
        assert!(level.chunks_exact(4).all(|p| p[..3] == [30, 80, 20]));
    }

    #[test]
    fn leaf_fall_keeps_connected_sprays_intact() {
        let ranks = leaf_ranks(8, &[0,1,2,4,5,6,2,3,0,5,6,7]);
        assert_eq!(ranks[0],ranks[2]);
        assert_eq!(ranks[1],ranks[3]);
        assert_ne!(ranks[0],ranks[1]);
    }

    #[test]
    fn chunk_batcher_merges_same_cell_and_bakes_vertex_tint() {
        let mut mats = Assets::<World>::default();
        let mat_a = mats.add(World {
            base: StandardMaterial::default(),
            extension: material::Surface { u: material::SurfaceUniform::default(), lit: Handle::default(), pavement: None, frame: material::frame::IMAGE, alpha_mask: false },
        });
        let part = dummy_part(mat_a.clone(), 0.75);
        let mut batcher = ChunkBatcher::new(64.0);
        batcher.push_part(&part, Transform::from_xyz(10.0, 0.0, 12.0), Some([255, 128, 64]), 0);
        batcher.push_part(&part, Transform::from_xyz(20.0, 0.0, 18.0), Some([128, 255, 64]), 0);
        batcher.push_part(&part, Transform::from_xyz(300.0, 0.0, 12.0), None, 0);
        let chunks = batcher.build();
        assert_eq!(chunks.len(), 2);
        let merged = chunks.iter().find(|c| c.mesh.count_vertices() == 6).expect("merged 2 instances");
        let cols: Vec<[f32; 4]> = match merged.mesh.attribute(Mesh::ATTRIBUTE_COLOR).expect("colors") {
            VertexAttributeValues::Float32x4(v) => v.clone(),
            VertexAttributeValues::Float16x4(v) => v.iter().map(|a| a.map(|x| x.to_f32())).collect(),
            VertexAttributeValues::Unorm8x4(v) => v.iter().map(|a| a.map(|x| x as f32 / 255.0)).collect(),
            other => panic!("unexpected color attribute: {other:?}"),
        };
        assert!((cols[0][3] - 0.75).abs() < 1e-2);
        assert!(cols[0][0] > cols[3][0]);
        assert!(cols[3][1] > cols[0][1]);
    }
}
