use render_kit::Mesh;

type V = [f64; 3];
type V32 = [f32; 3];

pub struct Solids {
    inv_cell: f64,
    x0: f64,
    y0: f64,
    nx: usize,
    ny: usize,
    offsets: Vec<u32>,
    indices: Vec<u32>,
    tris: Vec<[V32; 3]>,
    soft: SoftSet,
}

pub enum Outline {
    Slab { c: [f64; 2], u: [f64; 2], hx: f64, hy: f64 },
    Rings(Vec<Vec<[f64; 2]>>),
}

pub struct Soft {
    outline: Outline,
    lo: [f64; 2],
    hi: [f64; 2],
    z0: f64,
    z1: f64,
}

impl Soft {
    pub fn slab(c: [f64; 2], u: [f64; 2], hx: f64, hy: f64, z0: f64, z1: f64) -> Soft {
        let l = u[0].hypot(u[1]);
        let u = if l > 1e-6 { [u[0] / l, u[1] / l] } else { [1.0, 0.0] };
        let ex = (u[0] * hx).abs() + (u[1] * hy).abs();
        let ey = (u[1] * hx).abs() + (u[0] * hy).abs();
        Soft { outline: Outline::Slab { c, u, hx, hy }, lo: [c[0] - ex, c[1] - ey], hi: [c[0] + ex, c[1] + ey], z0, z1 }
    }

    pub fn rings(rings: Vec<Vec<[f64; 2]>>, z0: f64, z1: f64) -> Option<Soft> {
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for p in rings.iter().flatten() {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
        (lo[0] <= hi[0] && lo[1] <= hi[1]).then_some(Soft { outline: Outline::Rings(rings), lo, hi, z0, z1 })
    }

    fn holds(&self, p: V, pad: f64) -> bool {
        if p[2] < self.z0 || p[2] > self.z1 + pad || p[0] < self.lo[0] - pad || p[0] > self.hi[0] + pad || p[1] < self.lo[1] - pad || p[1] > self.hi[1] + pad {
            return false;
        }
        match &self.outline {
            Outline::Slab { c, u, hx, hy } => {
                let d = [p[0] - c[0], p[1] - c[1]];
                (d[0] * u[0] + d[1] * u[1]).abs() <= hx + pad && (d[1] * u[0] - d[0] * u[1]).abs() <= hy + pad
            }
            Outline::Rings(rings) => {
                let mut inside = false;
                let mut near = f64::MAX;
                for ring in rings.iter().filter(|r| r.len() >= 3) {
                    for k in 0..ring.len() {
                        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) {
                            inside = !inside;
                        }
                        if pad > 0.0 {
                            let ab = [b[0] - a[0], b[1] - a[1]];
                            let t = (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-12)).clamp(0.0, 1.0);
                            near = near.min((p[0] - a[0] - ab[0] * t).hypot(p[1] - a[1] - ab[1] * t));
                        }
                    }
                }
                inside || near <= pad
            }
        }
    }
}

#[derive(Default)]
struct SoftSet {
    inv_cell: f64,
    x0: f64,
    y0: f64,
    nx: usize,
    ny: usize,
    bins: Vec<Vec<u32>>,
    items: Vec<Soft>,
}

impl SoftSet {
    fn new(items: Vec<Soft>, cell: f64) -> SoftSet {
        if items.is_empty() {
            return SoftSet::default();
        }
        let inv_cell = 1.0 / cell;
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for s in &items {
            lo = [lo[0].min(s.lo[0]), lo[1].min(s.lo[1])];
            hi = [hi[0].max(s.hi[0]), hi[1].max(s.hi[1])];
        }
        let nx = ((hi[0] - lo[0]) * inv_cell).floor() as usize + 1;
        let ny = ((hi[1] - lo[1]) * inv_cell).floor() as usize + 1;
        let mut bins = vec![Vec::new(); nx * ny];
        let at = |v: f64, o: f64, n: usize| (((v - o) * inv_cell).floor().max(0.0) as usize).min(n - 1);
        for (k, s) in items.iter().enumerate() {
            for j in at(s.lo[1], lo[1], ny)..=at(s.hi[1], lo[1], ny) {
                for i in at(s.lo[0], lo[0], nx)..=at(s.hi[0], lo[0], nx) {
                    bins[j * nx + i].push(k as u32);
                }
            }
        }
        SoftSet { inv_cell, x0: lo[0], y0: lo[1], nx, ny, bins, items }
    }

    fn top(&self, p: V, pad: f64) -> Option<f64> {
        if self.items.is_empty() {
            return None;
        }
        let mut best: Option<f64> = None;
        let (fx, fy) = ((p[0] - self.x0) * self.inv_cell, (p[1] - self.y0) * self.inv_cell);
        let span = (pad * self.inv_cell).ceil() as isize;
        let (ci, cj) = (fx.floor() as isize, fy.floor() as isize);
        let mut seen: Vec<u32> = Vec::new();
        for j in (cj - span).max(0)..=(cj + span).min(self.ny as isize - 1) {
            for i in (ci - span).max(0)..=(ci + span).min(self.nx as isize - 1) {
                seen.extend_from_slice(&self.bins[j as usize * self.nx + i as usize]);
            }
        }
        seen.sort_unstable();
        seen.dedup();
        for k in seen {
            let s = &self.items[k as usize];
            if s.holds(p, pad) && best.is_none_or(|b| s.z1 > b) {
                best = Some(s.z1);
            }
        }
        best
    }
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
        const MIN_EXTENT: f32 = 0.05;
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
            return Solids { inv_cell, x0: 0.0, y0: 0.0, nx: 1, ny: 1, offsets: vec![0, 0], indices: vec![], tris, soft: SoftSet::default() };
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
        Solids { inv_cell, x0, y0, nx, ny, offsets, indices, tris, soft: SoftSet::default() }
    }

    pub fn with_soft(mut self, soft: Vec<Soft>, cell: f64) -> Solids {
        self.soft = SoftSet::new(soft, cell);
        self
    }

    pub fn soft_top(&self, p: V, pad: f64) -> Option<f64> {
        self.soft.top(p, pad)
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

    #[inline]
    fn for_each_near(&self, lo: [f64; 2], hi: [f64; 2], mut f: impl FnMut([V32; 3])) {
        if hi[0] < self.x0 || hi[1] < self.y0 {
            return;
        }
        let (i0, j0) = (self.index(lo[0], self.x0), self.index(lo[1], self.y0));
        let (i1, j1) = (self.index(hi[0], self.x0).min(self.nx - 1), self.index(hi[1], self.y0).min(self.ny - 1));
        if i0 == i1 && j0 == j1 {
            let bin = j0 * self.nx + i0;
            let a = self.offsets[bin] as usize;
            let b = self.offsets[bin + 1] as usize;
            for &k in &self.indices[a..b] {
                f(self.tris[k as usize]);
            }
            return;
        }
        let mut seen: Vec<u32> = Vec::new();
        for j in j0..=j1 {
            let row = j * self.nx;
            for i in i0..=i1 {
                let bin = row + i;
                let a = self.offsets[bin] as usize;
                let b = self.offsets[bin + 1] as usize;
                seen.extend_from_slice(&self.indices[a..b]);
            }
        }
        seen.sort_unstable();
        seen.dedup();
        for k in seen {
            f(self.tris[k as usize]);
        }
    }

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

    pub fn push_out_safe(&self, mut p: V, r: f64, anchor: V) -> V {
        if r <= 0.0 {
            return p;
        }
        if let Some(t) = self.ray(anchor, p) {
            let d = sub(p, anchor);
            p = add(anchor, mul(d, (t * 0.90).max(0.0)));
        }
        let mut tris: Vec<[V; 3]> = Vec::new();
        let lo = [p[0].min(anchor[0]) - r, p[1].min(anchor[1]) - r];
        let hi = [p[0].max(anchor[0]) + r, p[1].max(anchor[1]) + r];
        let z0 = (p[2].min(anchor[2]) - r) as f32;
        let z1 = (p[2].max(anchor[2]) + r) as f32;
        let (x0, y0, x1, y1) = (lo[0] as f32, lo[1] as f32, hi[0] as f32, hi[1] as f32);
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
            tris.push(Self::tri64(t));
        });
        for _ in 0..4 {
            for &tri in &tris {
                let q = closest(p, tri);
                let d = sub(p, q);
                let dist3_sq = dot(d, d);
                if dist3_sq >= r * r || dist3_sq <= 1e-16 {
                    continue;
                }
                let l = dist3_sq.sqrt();
                let da = sub(anchor, q);
                let push_dir = if dot(d, da) < 0.0 {
                    let la = dot(da, da).sqrt();
                    if la > 1e-8 { mul(da, 1.0 / la) } else { mul(d, 1.0 / l) }
                } else {
                    mul(d, 1.0 / l)
                };
                p = add(p, mul(push_dir, r - l));
            }
        }
        let t = self.sphere_sweep(anchor, p, r);
        if t < 1.0 {
            let d = sub(p, anchor);
            p = add(anchor, mul(d, t));
        }
        p
    }

    pub fn sphere_sweep(&self, from: V, to: V, r: f64) -> f64 {
        let d = sub(to, from);
        let len2 = dot(d, d);
        if len2 <= 1e-12 || r <= 0.0 {
            return 1.0;
        }
        let len = len2.sqrt();
        let max_t = self.ray(from, to).unwrap_or(1.0);
        if max_t <= 1e-6 {
            return 0.0;
        }
        let end = add(from, mul(d, max_t));
        let lo = [from[0].min(end[0]) - r, from[1].min(end[1]) - r];
        let hi = [from[0].max(end[0]) + r, from[1].max(end[1]) + r];
        let z0 = (from[2].min(end[2]) - r) as f32;
        let z1 = (from[2].max(end[2]) + r) as f32;
        let (x0, y0, x1, y1) = (lo[0] as f32, lo[1] as f32, hi[0] as f32, hi[1] as f32);
        let mut tris: Vec<([V; 3], f64)> = Vec::new();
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
            let tri = Self::tri64(t);
            let q0 = closest(from, tri);
            let d0 = sub(from, q0);
            tris.push((tri, dot(d0, d0)));
        });
        if tris.is_empty() {
            return max_t;
        }
        let r2 = r * r;
        let steps = ((len * max_t / (r * 0.30)).ceil() as usize).clamp(8, 48);
        let blocked_at = |t: f64| -> bool {
            let p = add(from, mul(d, t));
            for &(tri, d0_sq) in &tris {
                let q = closest(p, tri);
                let delta = sub(p, q);
                let d2 = dot(delta, delta);
                if d2 < r2 && !(d0_sq < r2 && d2 > d0_sq + 1e-5) {
                    return true;
                }
            }
            false
        };
        let mut prev_t = 0.0;
        for k in 1..=steps {
            let t = max_t * (k as f64 / steps as f64);
            if blocked_at(t) {
                let mut lo_t = prev_t;
                let mut hi_t = t;
                for _ in 0..8 {
                    let mid = 0.5 * (lo_t + hi_t);
                    if blocked_at(mid) {
                        hi_t = mid;
                    } else {
                        lo_t = mid;
                    }
                }
                return lo_t.clamp(0.0, 1.0);
            }
            prev_t = t;
        }
        max_t.clamp(0.0, 1.0)
    }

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
