//! What the camera cannot pass through: the triangles of the solid pieces (the material table's
//! `solid` rows), binned on a grid over the map. A body is pushed out of them as a sphere, and a
//! ray finds the first one it meets (the third-person camera pulls in in front of it). The camera
//! is moved; nothing is hidden.

use render_kit::Mesh;

type V = [f64; 3];
type V32 = [f32; 3];

pub struct Solids {
    inv_cell: f64,
    x0: f64,
    y0: f64,
    nx: usize,
    ny: usize,
    /// flat CSR bin table (`offsets[cell]..offsets[cell+1]` slices `indices`), eliminating per-bin
    /// `Vec` heap headers and capacity over-allocation in permanent play-time RAM
    offsets: Vec<u32>,
    indices: Vec<u32>,
    /// stored in f32 (36 bytes/tri vs 72 bytes/tri) to halve permanent play-time RAM
    tris: Vec<[V32; 3]>,
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V, k: f64) -> V {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// the point of triangle abc nearest p (Ericson, Real-Time Collision Detection, 5.1.5)
fn closest(p: V, [a, b, c]: [V; 3]) -> V {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return add(a, mul(ab, d1 / (d1 - d3)));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return add(a, mul(ac, d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return add(b, mul(sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6))));
    }
    let denom = 1.0 / (va + vb + vc);
    add(a, add(mul(ab, vb * denom), mul(ac, vc * denom)))
}

/// where along the ray from o by d (0..1) it meets triangle abc (Moller & Trumbore 1997)
fn hit(o: V, d: V, [a, b, c]: [V; 3]) -> Option<f64> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < f64::EPSILON {
        return None;
    }
    let s = sub(o, a);
    let u = dot(s, p) / det;
    let q = cross(s, e1);
    let v = dot(d, q) / det;
    let t = dot(e2, q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.0..=1.0).contains(&t)).then_some(t)
}

impl Solids {
    pub fn new(meshes: &[&Mesh], cell: f64, bound: Option<f64>) -> Solids {
        use rayon::prelude::*;
        // skip micro-detail triangles (< 0.12 m in all 3 axes: window mullions, door knobs, trim,
        // weeds, brackets) that cannot block a 0.25 m camera sphere or third-person ray, and skip
        // distant backdrop geometry outside `bound` so the 8 m collision grid stays compact in RAM
        const MIN_EXTENT: f32 = 0.12;
        let lim = bound.map(|b| b as f32);
        let chunks: Vec<Vec<[V32; 3]>> = meshes
            .par_iter()
            .map(|m| {
                let mut local = Vec::new();
                for t in m.positions.chunks_exact(3) {
                    let (a, b, c) = (t[0], t[1], t[2]);
                    let min_x = a[0].min(b[0]).min(c[0]);
                    let max_x = a[0].max(b[0]).max(c[0]);
                    let min_y = a[1].min(b[1]).min(c[1]);
                    let max_y = a[1].max(b[1]).max(c[1]);
                    if let Some(l) = lim {
                        if max_x < -l || min_x > l || max_y < -l || min_y > l {
                            continue;
                        }
                    }
                    let ez = a[2].max(b[2]).max(c[2]) - a[2].min(b[2]).min(c[2]);
                    if max_x - min_x < MIN_EXTENT && max_y - min_y < MIN_EXTENT && ez < MIN_EXTENT {
                        continue;
                    }
                    local.push([a, b, c]);
                }
                local
            })
            .collect();
        let total_tris: usize = chunks.iter().map(Vec::len).sum();
        let mut tris: Vec<[V32; 3]> = Vec::with_capacity(total_tris);
        for c in chunks {
            tris.extend(c);
        }
        let inv_cell = 1.0 / cell;
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for t in &tris {
            for p in t {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
        }
        if tris.is_empty() {
            return Solids { inv_cell, x0: 0.0, y0: 0.0, nx: 1, ny: 1, offsets: vec![0, 0], indices: vec![], tris };
        }
        let (x0, y0) = (lo[0] as f64, lo[1] as f64);
        let (nx, ny) = (((hi[0] as f64 - x0) * inv_cell).floor() as usize + 1, ((hi[1] as f64 - y0) * inv_cell).floor() as usize + 1);
        let n_bins = nx * ny;
        let mut counts = vec![0u32; n_bins];
        let idx_of = |v: f32, o: f64, max: usize| ((((v as f64 - o) * inv_cell).floor().max(0.0)) as usize).min(max);
        for t in &tris {
            let (i0, j0) = (idx_of(t[0][0].min(t[1][0]).min(t[2][0]), x0, nx - 1), idx_of(t[0][1].min(t[1][1]).min(t[2][1]), y0, ny - 1));
            let (i1, j1) = (idx_of(t[0][0].max(t[1][0]).max(t[2][0]), x0, nx - 1), idx_of(t[0][1].max(t[1][1]).max(t[2][1]), y0, ny - 1));
            for j in j0..=j1 {
                let row = j * nx;
                for i in i0..=i1 {
                    counts[row + i] += 1;
                }
            }
        }
        let mut offsets = Vec::with_capacity(n_bins + 1);
        let mut total = 0u32;
        for c in &counts {
            offsets.push(total);
            total += *c;
        }
        offsets.push(total);
        let mut cursor = offsets[..n_bins].to_vec();
        let mut indices = vec![0u32; total as usize];
        for (k, t) in tris.iter().enumerate() {
            let (i0, j0) = (idx_of(t[0][0].min(t[1][0]).min(t[2][0]), x0, nx - 1), idx_of(t[0][1].min(t[1][1]).min(t[2][1]), y0, ny - 1));
            let (i1, j1) = (idx_of(t[0][0].max(t[1][0]).max(t[2][0]), x0, nx - 1), idx_of(t[0][1].max(t[1][1]).max(t[2][1]), y0, ny - 1));
            for j in j0..=j1 {
                let row = j * nx;
                for i in i0..=i1 {
                    let pos = &mut cursor[row + i];
                    indices[*pos as usize] = k as u32;
                    *pos += 1;
                }
            }
        }
        Solids { inv_cell, x0, y0, nx, ny, offsets, indices, tris }
    }

    #[inline]
    fn index(&self, v: f64, origin: f64) -> usize {
        ((v - origin) * self.inv_cell).floor().max(0.0) as usize
    }

    #[inline]
    fn tri64(t: [V32; 3]) -> [V; 3] {
        [
            [t[0][0] as f64, t[0][1] as f64, t[0][2] as f64],
            [t[1][0] as f64, t[1][1] as f64, t[1][2] as f64],
            [t[2][0] as f64, t[2][1] as f64, t[2][2] as f64],
        ]
    }

    /// visit every triangle in bins touching `[lo, hi]` without allocating or sorting
    #[inline]
    fn for_each_near(&self, lo: [f64; 2], hi: [f64; 2], mut f: impl FnMut([V32; 3])) {
        if hi[0] < self.x0 || hi[1] < self.y0 {
            return;
        }
        let (i0, j0) = (self.index(lo[0], self.x0), self.index(lo[1], self.y0));
        let (i1, j1) = (self.index(hi[0], self.x0).min(self.nx - 1), self.index(hi[1], self.y0).min(self.ny - 1));
        for j in j0..=j1 {
            let row = j * self.nx;
            for i in i0..=i1 {
                let bin = row + i;
                let a = self.offsets[bin] as usize;
                let b = self.offsets[bin + 1] as usize;
                for &k in &self.indices[a..b] {
                    f(self.tris[k as usize]);
                }
            }
        }
    }

    /// a sphere at p of radius r moved out of every solid it overlaps; `level` keeps the push
    /// horizontal (a walker slides along walls, never up them)
    pub fn push_out(&self, mut p: V, r: f64, level: bool) -> V {
        let rf = r as f32;
        self.for_each_near([p[0] - r, p[1] - r], [p[0] + r, p[1] + r], |t| {
            let (px, py, pz) = (p[0] as f32, p[1] as f32, p[2] as f32);
            if px + rf < t[0][0].min(t[1][0]).min(t[2][0])
                || px - rf > t[0][0].max(t[1][0]).max(t[2][0])
                || py + rf < t[0][1].min(t[1][1]).min(t[2][1])
                || py - rf > t[0][1].max(t[1][1]).max(t[2][1])
                || pz + rf < t[0][2].min(t[1][2]).min(t[2][2])
                || pz - rf > t[0][2].max(t[1][2]).max(t[2][2])
            {
                return;
            }
            let q = closest(p, Self::tri64(t));
            let d = sub(p, q);
            let dist3_sq = dot(d, d);
            if dist3_sq >= r * r || dist3_sq <= f64::EPSILON * f64::EPSILON {
                return;
            }
            if level {
                let horiz_sq = d[0] * d[0] + d[1] * d[1];
                let horiz = horiz_sq.sqrt();
                // skip predominantly overhead/underfoot hits (ceilings, floors, overhangs) so walkers
                // never get ejected sideways by flat horizontal surfaces
                if horiz <= 1e-6 || d[2].abs() > horiz * 2.0 {
                    return;
                }
                let r_horiz = (r * r - d[2] * d[2]).max(0.0).sqrt();
                if horiz < r_horiz {
                    let k = (r_horiz - horiz) / horiz;
                    p[0] += d[0] * k;
                    p[1] += d[1] * k;
                }
            } else {
                let l = dist3_sq.sqrt();
                p = add(p, mul(d, (r - l) / l));
            }
        });
        p
    }

    /// the share (0..1) of the way from `from` to `to` at which the segment first meets a solid
    pub fn ray(&self, from: V, to: V) -> Option<f64> {
        let d = sub(to, from);
        let lo = [from[0].min(to[0]), from[1].min(to[1])];
        let hi = [from[0].max(to[0]), from[1].max(to[1])];
        let z0 = from[2].min(to[2]) as f32;
        let z1 = from[2].max(to[2]) as f32;
        let (x0, y0, x1, y1) = (lo[0] as f32, lo[1] as f32, hi[0] as f32, hi[1] as f32);
        let mut best: Option<f64> = None;
        self.for_each_near(lo, hi, |t| {
            if x1 < t[0][0].min(t[1][0]).min(t[2][0])
                || x0 > t[0][0].max(t[1][0]).max(t[2][0])
                || y1 < t[0][1].min(t[1][1]).min(t[2][1])
                || y0 > t[0][1].max(t[1][1]).max(t[2][1])
                || z1 < t[0][2].min(t[1][2]).min(t[2][2])
                || z0 > t[0][2].max(t[1][2]).max(t[2][2])
            {
                return;
            }
            if let Some(u) = hit(from, d, Self::tri64(t)) {
                if best.is_none_or(|b| u < b) {
                    best = Some(u);
                }
            }
        });
        best
    }
}
