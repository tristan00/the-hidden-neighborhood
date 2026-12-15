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

/// the raster of the solid meshes, sampled every half cell over each triangle
pub fn raster(solids: &[&Mesh], cell: f64) -> Option<Raster> {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    let mut top = f64::MIN;
    for m in solids {
        let Some((a, b)) = m.bounds() else { continue };
        lo = [lo[0].min(a[0] as f64), lo[1].min(a[1] as f64)];
        hi = [hi[0].max(b[0] as f64), hi[1].max(b[1] as f64)];
        top = top.max(b[2] as f64);
    }
    if lo[0] > hi[0] {
        return None;
    }
    let (nx, ny) = (((hi[0] - lo[0]) / cell).ceil() as usize + 1, ((hi[1] - lo[1]) / cell).ceil() as usize + 1);
    let step = cell * 0.5;
    let inv_cell = 1.0 / cell;
    let (x0, y0) = (lo[0], lo[1]);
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
                        let ord = to_ord((bz + j as f64 * dac[2]) as f32);
                        let ci = (((px - x0) * inv_cell) as usize).min(nx - 1);
                        let cj = (((py - y0) * inv_cell) as usize).min(ny - 1);
                        let slot = &atomic_z[cj * nx + ci];
                        if ord > slot.load(Ordering::Relaxed) {
                            slot.fetch_max(ord, Ordering::Relaxed);
                        }
                    }
                }
            }
        });
    });
    let z: Vec<f32> = atomic_z.into_iter().map(|a| from_ord(a.into_inner())).collect();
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

/// the sky seen at every vertex of every mesh; vertices in the same cell facing the same way share
/// one answer (the cell is the raster's)
pub fn bake(meshes: &[&Mesh], solid: &[bool], d: &OcclusionDef) -> Vec<Vec<f32>> {
    let solids: Vec<&Mesh> = meshes.iter().zip(solid).filter(|(_, s)| **s).map(|(m, _)| *m).collect();
    let Some(r) = raster(&solids, d.cell) else {
        return meshes.iter().map(|m| vec![1.0; m.positions.len()]).collect();
    };
    // compact 16-byte key: cell coordinates (i32 x 3) and quantized normal (26 directions packed into 1 u32)
    type Key = [i32; 4];
    let inv_cell = 1.0 / d.cell;
    let key = |p: &[f32; 3], n: &[f32; 3]| -> Key {
        let c = |v: f32| (v as f64 * inv_cell).floor() as i32;
        let q = |v: f32| ((v as f64 * 2.0).round().clamp(-1.0, 1.0) as i32) + 1;
        let nq = q(n[0]) | (q(n[1]) << 2) | (q(n[2]) << 4);
        [c(p[0]), c(p[1]), c(p[2]), nq]
    };
    // gather unique (cell, normal) keys in parallel across meshes and large mesh slices
    let locals: Vec<FastMap<Key, ([f64; 3], [f64; 3])>> = meshes
        .par_iter()
        .flat_map_iter(|m| m.positions.chunks(65_536).zip(m.normals.chunks(65_536)))
        .collect::<Vec<_>>()
        .into_par_iter()
        .map(|(ps, ns)| {
            let mut local: FastMap<Key, ([f64; 3], [f64; 3])> = FastMap::default();
            for (p, n) in ps.iter().zip(ns) {
                local.entry(key(p, n)).or_insert_with(|| (p.map(|v| v as f64), n.map(|v| v as f64)));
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
    let rays = hemisphere_rays(d);
    let list: Vec<(Key, ([f64; 3], [f64; 3]))> = keys.into_iter().collect();
    let results: Vec<(Key, f32)> = list.par_iter().map(|(k, (p, n))| (*k, sky_seen(&r, *p, *n, d, &rays) as f32)).collect();
    let mut seen: FastMap<Key, f32> = FastMap::with_capacity_and_hasher(results.len(), Default::default());
    for (k, v) in results {
        seen.insert(k, v);
    }
    meshes
        .par_iter()
        .map(|m| {
            if m.positions.len() >= 65_536 {
                let mut out = vec![0.0f32; m.positions.len()];
                out.par_chunks_mut(65_536)
                    .zip(m.positions.par_chunks(65_536))
                    .zip(m.normals.par_chunks(65_536))
                    .for_each(|((dst, ps), ns)| {
                        for ((slot, p), n) in dst.iter_mut().zip(ps).zip(ns) {
                            *slot = seen[&key(p, n)];
                        }
                    });
                out
            } else {
                m.positions.iter().zip(&m.normals).map(|(p, n)| seen[&key(p, n)]).collect()
            }
        })
        .collect()
}
