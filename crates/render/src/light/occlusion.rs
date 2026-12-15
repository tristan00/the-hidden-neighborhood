//! Sky occlusion baked per vertex at load: how much of the sky a vertex sees past the solid pieces
//! around it (walls and ground in courts and narrow streets, under eaves), from rays cast against a
//! raster of the solids' heights. It darkens only the light from the sky (the shader multiplies the
//! ambient term by it), the same for every view.

use rayon::prelude::*;
use render_kit::Mesh;
use serde::Deserialize;
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::atomic::{AtomicU32, Ordering};

/// fast non-cryptographic hasher for integer spatial keys
#[derive(Default)]
struct FxHasher(u64);

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x517cc1b727220a95);
        }
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.write_u32(i as u32);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct OcclusionDef {
    pub ssao_thickness: f64,
    pub cell: f64,
    pub reach: f64,
    pub rings: usize,
    pub bearings: usize,
}

/// the highest solid surface over each cell (map coordinates)
pub struct Raster {
    x0: f64,
    y0: f64,
    cell: f64,
    nx: usize,
    ny: usize,
    z: Vec<f32>,
    top: f64,
}

impl Raster {
    fn at(&self, x: f64, y: f64) -> f32 {
        let (i, j) = (((x - self.x0) / self.cell).floor(), ((y - self.y0) / self.cell).floor());
        if i < 0.0 || j < 0.0 || i >= self.nx as f64 || j >= self.ny as f64 {
            return f32::MIN;
        }
        self.z[j as usize * self.nx + i as usize]
    }
}

fn raster_tri(t: &[[f32; 3]], x0: f64, y0: f64, inv_cell: f64, step: f64, nx: usize, ny: usize, mut put: impl FnMut(usize, f32)) {
    let [a, b, c] = [t[0], t[1], t[2]].map(|p| p.map(|v| v as f64));
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let bc = [c[0] - b[0], c[1] - b[1], c[2] - b[2]];
    let max_len2 = (ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2])
        .max(ac[0] * ac[0] + ac[1] * ac[1] + ac[2] * ac[2])
        .max(bc[0] * bc[0] + bc[1] * bc[1] + bc[2] * bc[2]);
    let n = (max_len2.sqrt() / step).ceil().max(1.0) as usize;
    let inv_n = 1.0 / n as f64;
    let dab = [ab[0] * inv_n, ab[1] * inv_n, ab[2] * inv_n];
    let dac = [ac[0] * inv_n, ac[1] * inv_n, ac[2] * inv_n];
    for i in 0..=n {
        let bx = a[0] + i as f64 * dab[0];
        let by = a[1] + i as f64 * dab[1];
        let bz = a[2] + i as f64 * dab[2];
        for j in 0..=n - i {
            let px = bx + j as f64 * dac[0];
            let py = by + j as f64 * dac[1];
            let ci = (((px - x0) * inv_cell) as usize).min(nx - 1);
            let cj = (((py - y0) * inv_cell) as usize).min(ny - 1);
            put(cj * nx + ci, (bz + j as f64 * dac[2]) as f32);
        }
    }
}

/// the raster of the solid meshes, sampled every half cell over each triangle;
/// when `bound` is `Some(limit)`, clamps the raster to `[-limit, +limit]` so distant backdrop
/// geometry does not bloat the 1 m height grid
fn raster(solids: &[&Mesh], cell: f64, bound: Option<f64>, parallel: bool) -> Option<Raster> {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    let mut top = f64::MIN;
    for m in solids {
        let Some((a, b)) = m.bounds() else { continue };
        lo = [lo[0].min(a[0] as f64), lo[1].min(a[1] as f64)];
        hi = [hi[0].max(b[0] as f64), hi[1].max(b[1] as f64)];
        top = top.max(b[2] as f64);
    }
    if let Some(lim) = bound {
        lo = [lo[0].max(-lim), lo[1].max(-lim)];
        hi = [hi[0].min(lim), hi[1].min(lim)];
    }
    if lo[0] > hi[0] || lo[1] > hi[1] {
        return None;
    }
    let (nx, ny) = (((hi[0] - lo[0]) / cell).ceil() as usize + 1, ((hi[1] - lo[1]) / cell).ceil() as usize + 1);
    let step = cell * 0.5;
    let inv_cell = 1.0 / cell;
    let (x0, y0) = (lo[0], lo[1]);
    let (x1, y1) = (hi[0], hi[1]);
    let in_bounds = |t: &[[f32; 3]]| -> bool {
        let tx0 = t[0][0].min(t[1][0]).min(t[2][0]) as f64;
        let tx1 = t[0][0].max(t[1][0]).max(t[2][0]) as f64;
        let ty0 = t[0][1].min(t[1][1]).min(t[2][1]) as f64;
        let ty1 = t[0][1].max(t[1][1]).max(t[2][1]) as f64;
        tx1 >= x0 && tx0 <= x1 && ty1 >= y0 && ty0 <= y1
    };
    let z: Vec<f32> = if parallel {
        // order-preserving f32 <-> u32 encoding for lock-free atomic max into one shared raster
        let to_ord = |v: f32| -> u32 {
            let b = v.to_bits();
            if b & 0x8000_0000 != 0 { !b } else { b ^ 0x8000_0000 }
        };
        let from_ord = |u: u32| -> f32 {
            let b = if u & 0x8000_0000 != 0 { u ^ 0x8000_0000 } else { !u };
            f32::from_bits(b)
        };
        let min_ord = to_ord(f32::MIN);
        let atomic_z: Vec<AtomicU32> = (0..nx * ny).map(|_| AtomicU32::new(min_ord)).collect();
        solids.par_iter().for_each(|m| {
            m.positions.par_chunks(3 * 4096).for_each(|chunk| {
                for t in chunk.chunks_exact(3) {
                    if bound.is_some() && !in_bounds(t) {
                        continue;
                    }
                    raster_tri(t, x0, y0, inv_cell, step, nx, ny, |idx, vz| {
                        let ord = to_ord(vz);
                        let slot = &atomic_z[idx];
                        if ord > slot.load(Ordering::Relaxed) {
                            slot.fetch_max(ord, Ordering::Relaxed);
                        }
                    });
                }
            });
        });
        atomic_z.into_iter().map(|a| from_ord(a.into_inner())).collect()
    } else {
        let mut z = vec![f32::MIN; nx * ny];
        for m in solids {
            for t in m.positions.chunks_exact(3) {
                if bound.is_some() && !in_bounds(t) {
                    continue;
                }
                raster_tri(t, x0, y0, inv_cell, step, nx, ny, |idx, vz| {
                    if vz > z[idx] {
                        z[idx] = vz;
                    }
                });
            }
        }
        z
    };
    Some(Raster { x0, y0, cell, nx, ny, z, top })
}

/// precomputed cosine-weighted hemisphere directions in local (t, b, n) basis
fn hemisphere_rays(d: &OcclusionDef) -> Vec<[f64; 3]> {
    let mut rays = Vec::with_capacity(d.rings * d.bearings);
    for ring in 0..d.rings {
        let sin_off = ((ring as f64 + 0.5) / d.rings as f64).sqrt();
        let cos_off = (1.0 - sin_off * sin_off).sqrt();
        for k in 0..d.bearings {
            let a = TAU * (k as f64 + 0.5) / d.bearings as f64;
            rays.push([sin_off * a.cos(), sin_off * a.sin(), cos_off]);
        }
    }
    rays
}

/// the share of the sky seen from `p` (facing `n`): cosine-weighted rays over the hemisphere around
/// the normal; a ray below the horizon sees the ground the sky light already leaves out
fn sky_seen(r: &Raster, p: [f64; 3], n: [f64; 3], d: &OcclusionDef, rays: &[[f64; 3]]) -> f64 {
    if rays.is_empty() {
        return 1.0;
    }
    let t = if n[2].abs() < 1.0 - f64::EPSILON { normalize(cross(n, [0.0, 0.0, 1.0])) } else { [1.0, 0.0, 0.0] };
    let b = cross(n, t);
    let start = [p[0] + n[0] * d.cell, p[1] + n[1] * d.cell, p[2] + n[2] * d.cell];
    let mut open = 0usize;
    for &[ca, sa, cos_off] in rays {
        let dir = [t[0] * ca + b[0] * sa + n[0] * cos_off, t[1] * ca + b[1] * sa + n[1] * cos_off, t[2] * ca + b[2] * sa + n[2] * cos_off];
        if dir[2] <= 0.0 || !blocked(r, start, dir, d) {
            open += 1;
        }
    }
    open as f64 / rays.len() as f64
}

fn blocked(r: &Raster, s: [f64; 3], dir: [f64; 3], d: &OcclusionDef) -> bool {
    let mut t = d.cell;
    while t <= d.reach {
        let q = [s[0] + dir[0] * t, s[1] + dir[1] * t, s[2] + dir[2] * t];
        if q[2] > r.top {
            return false;
        }
        if r.at(q[0], q[1]) as f64 > q[2] {
            return true;
        }
        t += d.cell;
    }
    false
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(f64::EPSILON);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// compact 16-byte key: cell coordinates (i32 x 3) and quantized normal (26 directions packed into 1 u32)
type Key = [i32; 4];

#[inline]
fn cell_key(inv_cell: f64, p: &[f32; 3], n: &[f32; 3]) -> Key {
    let c = |v: f32| (v as f64 * inv_cell).floor() as i32;
    let q = |v: f32| ((v as f64 * 2.0).round().clamp(-1.0, 1.0) as i32) + 1;
    let nq = q(n[0]) | (q(n[1]) << 2) | (q(n[2]) << 4);
    [c(p[0]), c(p[1]), c(p[2]), nq]
}

/// baked sky visibility keyed by `(cell, quantized normal)`, queried inline during chunk assembly
/// without allocating a full per-vertex intermediate buffer
pub struct SkyMap {
    inv_cell: f64,
    seen: FastMap<Key, f32>,
}

impl SkyMap {
    #[inline]
    pub fn at(&self, p: &[f32; 3], n: &[f32; 3]) -> f32 {
        if self.seen.is_empty() {
            return 1.0;
        }
        self.seen.get(&cell_key(self.inv_cell, p, n)).copied().unwrap_or(1.0)
    }
}

/// bake the sky seen at every unique `(cell, quantized normal)` of `meshes`; runs serially for
/// small meshes (such as per-tree background jobs already inside a rayon worker) to avoid nested
/// parallelism overhead. When `half_bound` is `Some(half)`, skips sky baking for distant backdrop
/// vertices beyond the map square (they default to `1.0`).
pub fn bake_map(meshes: &[&Mesh], solid: &[bool], d: &OcclusionDef, half_bound: Option<f64>) -> SkyMap {
    let inv_cell = 1.0 / d.cell;
    let total_verts: usize = meshes.iter().map(|m| m.positions.len()).sum();
    let parallel = total_verts >= 65_536;
    let solids: Vec<&Mesh> = meshes.iter().zip(solid).filter(|(_, s)| **s).map(|(m, _)| *m).collect();
    let raster_lim = half_bound.map(|h| h + d.reach);
    let Some(r) = raster(&solids, d.cell, raster_lim, parallel) else {
        return SkyMap { inv_cell, seen: FastMap::default() };
    };
    let rays = hemisphere_rays(d);
    let vert_lim = half_bound.map(|h| (h + d.cell) as f32);
    if !parallel {
        let mut seen: FastMap<Key, f32> = FastMap::default();
        for m in meshes {
            for (p, n) in m.positions.iter().zip(&m.normals) {
                if let Some(lim) = vert_lim {
                    if p[0].abs() > lim || p[1].abs() > lim {
                        continue;
                    }
                }
                let k = cell_key(inv_cell, p, n);
                seen.entry(k).or_insert_with(|| sky_seen(&r, p.map(|v| v as f64), n.map(|v| v as f64), d, &rays) as f32);
            }
        }
        return SkyMap { inv_cell, seen };
    }
    // gather unique (cell, normal) keys in parallel across meshes and large mesh slices
    let locals: Vec<FastMap<Key, ([f64; 3], [f64; 3])>> = meshes
        .par_iter()
        .flat_map_iter(|m| m.positions.chunks(65_536).zip(m.normals.chunks(65_536)))
        .collect::<Vec<_>>()
        .into_par_iter()
        .map(|(ps, ns)| {
            let mut local: FastMap<Key, ([f64; 3], [f64; 3])> = FastMap::default();
            for (p, n) in ps.iter().zip(ns) {
                if let Some(lim) = vert_lim {
                    if p[0].abs() > lim || p[1].abs() > lim {
                        continue;
                    }
                }
                local.entry(cell_key(inv_cell, p, n)).or_insert_with(|| (p.map(|v| v as f64), n.map(|v| v as f64)));
            }
            local
        })
        .collect();
    let mut keys: FastMap<Key, ([f64; 3], [f64; 3])> = FastMap::with_capacity_and_hasher(locals.iter().map(|m| m.len()).sum::<usize>().min(500_000), Default::default());
    for local in locals {
        for (k, v) in local {
            keys.entry(k).or_insert(v);
        }
    }
    let list: Vec<(Key, ([f64; 3], [f64; 3]))> = keys.into_iter().collect();
    let results: Vec<(Key, f32)> = list.par_iter().map(|(k, (p, n))| (*k, sky_seen(&r, *p, *n, d, &rays) as f32)).collect();
    let mut seen: FastMap<Key, f32> = FastMap::with_capacity_and_hasher(results.len(), Default::default());
    for (k, v) in results {
        seen.insert(k, v);
    }
    SkyMap { inv_cell, seen }
}
