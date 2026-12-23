use crate::game::{Den, GameLayer, Kingdom};
use crate::schema::{Map, Pt};

pub const SEAT_WEIGHT: f64 = 1.5;
pub const REGULAR_WEIGHT: f64 = 1.0;

const M2_PER_HA: f64 = 10_000.0;
const MIN_ANIMALS_FOR_REBALANCE: usize = 12;
const MIN_VIABLE_KINGDOM: usize = 3;
const MAX_DOMINANT_SHARE: f64 = 0.55;
const SEAT_EDGE_MARGIN_M: f64 = 12.0;

const FIELD_GRID_N: usize = 160;
const KNN_K: usize = 6;
const IDW_R0_M: f64 = 14.0;
const BLUR_SIGMA_CELLS: f64 = 2.2;
const SMOOTH_ITERS: usize = 6;
const SIMPLIFY_EPS_M: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OccupiedDen {
    pub p: Pt,
    pub kingdom: usize,
    pub weight: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TerritoryField {
    half_size: f64,
    n_kingdoms: usize,
    grid_n: usize,
    cells: Vec<u16>,
}

#[inline]
fn d2(a: Pt, b: Pt) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    dx * dx + dy * dy
}

#[inline]
fn signed_area(ring: &[Pt]) -> f64 {
    ring.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum::<f64>() * 0.5
}

fn point_in_ring(p: Pt, ring: &[Pt]) -> bool {
    let mut inside = false;
    for w in ring.windows(2) {
        let (a, b) = (w[0], w[1]);
        if ((a[1] > p[1]) != (b[1] > p[1]))
            && (p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0])
        {
            inside = !inside;
        }
    }
    inside
}

fn gaussian_kernel(sigma: f64) -> Vec<f32> {
    let rad = (3.0 * sigma).ceil().max(1.0) as usize;
    let mut k = Vec::with_capacity(2 * rad + 1);
    let inv = 1.0 / (2.0 * sigma * sigma);
    let mut sum = 0.0f64;
    for i in 0..=(2 * rad) {
        let x = i as f64 - rad as f64;
        let v = (-x * x * inv).exp();
        k.push(v);
        sum += v;
    }
    k.into_iter().map(|v| (v / sum) as f32).collect()
}

fn blur_separable(plane: &mut [f32], tmp: &mut [f32], n: usize, kernel: &[f32]) {
    let rad = (kernel.len() / 2) as isize;
    let max_i = (n as isize) - 1;
    for y in 0..n {
        let row = y * n;
        for x in 0..n {
            let mut acc = 0.0f32;
            for (ki, &w) in kernel.iter().enumerate() {
                let sx = (x as isize + ki as isize - rad).clamp(0, max_i) as usize;
                acc += plane[row + sx] * w;
            }
            tmp[row + x] = acc;
        }
    }
    for y in 0..n {
        let row = y * n;
        for x in 0..n {
            let mut acc = 0.0f32;
            for (ki, &w) in kernel.iter().enumerate() {
                let sy = (y as isize + ki as isize - rad).clamp(0, max_i) as usize;
                acc += tmp[sy * n + x] * w;
            }
            plane[row + x] = acc;
        }
    }
}

fn smooth_open_chain(pts: &mut Vec<Pt>, iters: usize) {
    if pts.len() < 3 {
        return;
    }
    let mut buf = pts.clone();
    let last = pts.len() - 1;
    for _ in 0..iters {
        buf[0] = pts[0];
        buf[last] = pts[last];
        for i in 1..last {
            buf[i] = [
                0.25 * pts[i - 1][0] + 0.5 * pts[i][0] + 0.25 * pts[i + 1][0],
                0.25 * pts[i - 1][1] + 0.5 * pts[i][1] + 0.25 * pts[i + 1][1],
            ];
        }
        std::mem::swap(pts, &mut buf);
    }
}

fn smooth_closed_loop(pts: &mut Vec<Pt>, iters: usize) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let mut buf = pts.clone();
    for _ in 0..iters {
        for i in 0..n {
            let prev = pts[(i + n - 1) % n];
            let cur = pts[i];
            let next = pts[(i + 1) % n];
            buf[i] = [
                0.25 * prev[0] + 0.5 * cur[0] + 0.25 * next[0],
                0.25 * prev[1] + 0.5 * cur[1] + 0.25 * next[1],
            ];
        }
        std::mem::swap(pts, &mut buf);
    }
}

fn seg_dist_sq(p: Pt, a: Pt, b: Pt) -> f64 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let l2 = dx * dx + dy * dy;
    if l2 <= f64::EPSILON {
        return d2(p, a);
    }
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0);
    let q = [a[0] + t * dx, a[1] + t * dy];
    d2(p, q)
}

fn rdp_mark(pts: &[Pt], start: usize, end: usize, eps2: f64, keep: &mut [bool]) {
    if end <= start + 1 {
        return;
    }
    let a = pts[start];
    let b = pts[end];
    let mut best_i = start;
    let mut best_d = -1.0f64;
    for (i, &p) in pts.iter().enumerate().take(end).skip(start + 1) {
        let dist = seg_dist_sq(p, a, b);
        if dist > best_d {
            best_d = dist;
            best_i = i;
        }
    }
    if best_d > eps2 {
        keep[best_i] = true;
        rdp_mark(pts, start, best_i, eps2, keep);
        rdp_mark(pts, best_i, end, eps2, keep);
    }
}

fn cmp_pt(a: Pt, b: Pt) -> std::cmp::Ordering {
    a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1]))
}

fn is_reversed_canonical(pts: &[Pt]) -> bool {
    let n = pts.len();
    for i in 0..(n / 2) {
        match cmp_pt(pts[i], pts[n - 1 - i]) {
            std::cmp::Ordering::Less => return false,
            std::cmp::Ordering::Greater => return true,
            std::cmp::Ordering::Equal => {}
        }
    }
    false
}

fn simplify_open_chain_symmetric(pts: &[Pt], eps: f64) -> Vec<Pt> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let flip = is_reversed_canonical(pts);
    let ordered: Vec<Pt> = if flip {
        pts.iter().rev().copied().collect()
    } else {
        pts.to_vec()
    };
    let mut keep = vec![false; ordered.len()];
    keep[0] = true;
    keep[ordered.len() - 1] = true;
    rdp_mark(&ordered, 0, ordered.len() - 1, eps * eps, &mut keep);
    let mut out: Vec<Pt> = ordered
        .into_iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(p))
        .collect();
    if flip {
        out.reverse();
    }
    out
}

fn simplify_closed_loop_symmetric(pts: &[Pt], eps: f64) -> Vec<Pt> {
    let n = pts.len();
    if n <= 4 {
        return pts.to_vec();
    }
    let start = (0..n)
        .min_by(|&a, &b| cmp_pt(pts[a], pts[b]).then(a.cmp(&b)))
        .unwrap_or(0);
    let sp = pts[start];
    let far = (0..n)
        .filter(|&i| i != start)
        .max_by(|&a, &b| d2(pts[a], sp).total_cmp(&d2(pts[b], sp)).then(cmp_pt(pts[a], pts[b])))
        .unwrap_or((start + n / 2) % n);
    let mut c1 = Vec::new();
    let mut i = start;
    loop {
        c1.push(pts[i]);
        if i == far {
            break;
        }
        i = (i + 1) % n;
    }
    let mut c2 = Vec::new();
    let mut j = far;
    loop {
        c2.push(pts[j]);
        if j == start {
            break;
        }
        j = (j + 1) % n;
    }
    let s1 = simplify_open_chain_symmetric(&c1, eps);
    let s2 = simplify_open_chain_symmetric(&c2, eps);
    let mut out = Vec::with_capacity(s1.len() + s2.len());
    out.extend_from_slice(&s1[..s1.len().saturating_sub(1)]);
    out.extend_from_slice(&s2[..s2.len().saturating_sub(1)]);
    if out.len() >= 3 {
        out
    } else {
        pts.to_vec()
    }
}

fn prune_collinear_open_ring(mut pts: Vec<Pt>) -> Vec<Pt> {
    pts.dedup_by(|a, b| d2(*a, *b) <= 1e-12);
    while pts.len() >= 2 && d2(pts[0], pts[pts.len() - 1]) <= 1e-12 {
        pts.pop();
    }
    if pts.len() < 3 {
        return pts;
    }
    let mut changed = true;
    while changed && pts.len() >= 3 {
        changed = false;
        let n = pts.len();
        let mut next = Vec::with_capacity(n);
        for i in 0..n {
            let a = pts[(i + n - 1) % n];
            let b = pts[i];
            let c = pts[(i + 1) % n];
            let ab = [b[0] - a[0], b[1] - a[1]];
            let bc = [c[0] - b[0], c[1] - b[1]];
            let cross = ab[0] * bc[1] - ab[1] * bc[0];
            let dot = ab[0] * bc[0] + ab[1] * bc[1];
            let la = ab[0].hypot(ab[1]);
            let lb = bc[0].hypot(bc[1]);
            if la > 1e-9 && lb > 1e-9 && cross.abs() <= 1e-7 * la * lb && dot > 0.0 {
                changed = true;
            } else {
                next.push(b);
            }
        }
        pts = next;
    }
    pts
}

impl TerritoryField {
    pub fn build(half_size: f64, n_kingdoms: usize, dens: &[OccupiedDen]) -> Self {
        let grid_n = FIELD_GRID_N;
        let total = grid_n * grid_n;
        let valid: Vec<OccupiedDen> = dens
            .iter()
            .copied()
            .filter(|d| {
                d.kingdom < n_kingdoms
                    && d.weight > 0.0
                    && d.p[0].is_finite()
                    && d.p[1].is_finite()
            })
            .collect();
        if n_kingdoms == 0 || half_size <= 0.0 || valid.is_empty() {
            return Self {
                half_size,
                n_kingdoms,
                grid_n,
                cells: vec![u16::MAX; total],
            };
        }
        if n_kingdoms == 1 {
            return Self {
                half_size,
                n_kingdoms,
                grid_n,
                cells: vec![0u16; total],
            };
        }

        let k_use = KNN_K.min(valid.len());
        let r0_sq = IDW_R0_M * IDW_R0_M;
        let step = (2.0 * half_size) / (grid_n as f64);
        let mut probs = vec![0.0f32; n_kingdoms * total];
        let mut k_scores = vec![0.0f64; n_kingdoms];

        for iy in 0..grid_n {
            let py = -half_size + (iy as f64 + 0.5) * step;
            let row = iy * grid_n;
            for ix in 0..grid_n {
                let px = -half_size + (ix as f64 + 0.5) * step;
                let p = [px, py];
                let mut best = [(f64::INFINITY, usize::MAX, 0usize, 0.0f64); KNN_K];
                for (di, den) in valid.iter().enumerate() {
                    let dist2 = d2(p, den.p);
                    if dist2 > best[k_use - 1].0 {
                        continue;
                    }
                    let mut pos = k_use;
                    while pos > 0 {
                        let prev = best[pos - 1];
                        let ord = dist2.total_cmp(&prev.0).then(di.cmp(&prev.1));
                        if ord.is_lt() {
                            pos -= 1;
                        } else {
                            break;
                        }
                    }
                    if pos < k_use {
                        for shift in (pos + 1..k_use).rev() {
                            best[shift] = best[shift - 1];
                        }
                        best[pos] = (dist2, di, den.kingdom, den.weight);
                    }
                }
                k_scores.fill(0.0);
                let mut sum = 0.0;
                for slot in &best[..k_use] {
                    let w = slot.3 / (slot.0 + r0_sq);
                    k_scores[slot.2] += w;
                    sum += w;
                }
                if sum > 0.0 {
                    let inv = 1.0 / sum;
                    let ci = row + ix;
                    for k in 0..n_kingdoms {
                        probs[k * total + ci] = (k_scores[k] * inv) as f32;
                    }
                }
            }
        }

        let kernel = gaussian_kernel(BLUR_SIGMA_CELLS);
        let mut tmp = vec![0.0f32; total];
        for k in 0..n_kingdoms {
            let plane = &mut probs[k * total..(k + 1) * total];
            blur_separable(plane, &mut tmp, grid_n, &kernel);
        }

        let mut cells = vec![u16::MAX; total];
        for ci in 0..total {
            let mut best_k = u16::MAX;
            let mut best_v = 0.0f32;
            for k in 0..n_kingdoms {
                let v = probs[k * total + ci];
                if v > best_v {
                    best_v = v;
                    best_k = k as u16;
                }
            }
            cells[ci] = best_k;
        }

        Self {
            half_size,
            n_kingdoms,
            grid_n,
            cells,
        }
    }

    pub fn owner_at(&self, p: Pt) -> Option<usize> {
        if self.n_kingdoms == 0 || self.cells.is_empty() || self.half_size <= 0.0 {
            return None;
        }
        let span = 2.0 * self.half_size;
        let u = (p[0] + self.half_size) / span;
        let v = (p[1] + self.half_size) / span;
        let max_i = (self.grid_n - 1) as f64;
        let ix = (u * self.grid_n as f64).floor().clamp(0.0, max_i) as usize;
        let iy = (v * self.grid_n as f64).floor().clamp(0.0, max_i) as usize;
        let val = self.cells[iy * self.grid_n + ix];
        if val == u16::MAX {
            None
        } else {
            Some(val as usize)
        }
    }

    pub fn cell_grid(&self) -> (usize, &[u16]) {
        (self.grid_n, &self.cells)
    }

    pub fn half_size(&self) -> f64 {
        self.half_size
    }

    pub fn n_kingdoms(&self) -> usize {
        self.n_kingdoms
    }

    pub fn border_loops(&self, k: usize) -> Vec<Vec<Pt>> {
        if k >= self.n_kingdoms || self.cells.is_empty() || self.half_size <= 0.0 {
            return vec![];
        }
        let n = self.grid_n;
        let stride = n + 1;
        let target = k as u16;
        let cell_at = |ix: usize, iy: usize| self.cells[iy * n + ix];

        let mut out = vec![0u8; stride * stride];
        let mut any = false;
        for iy in 0..n {
            for ix in 0..n {
                if cell_at(ix, iy) != target {
                    continue;
                }
                any = true;
                if iy == 0 || cell_at(ix, iy - 1) != target {
                    out[iy * stride + ix] |= 1 << 0;
                }
                if ix + 1 == n || cell_at(ix + 1, iy) != target {
                    out[iy * stride + (ix + 1)] |= 1 << 1;
                }
                if iy + 1 == n || cell_at(ix, iy + 1) != target {
                    out[(iy + 1) * stride + (ix + 1)] |= 1 << 2;
                }
                if ix == 0 || cell_at(ix - 1, iy) != target {
                    out[(iy + 1) * stride + ix] |= 1 << 3;
                }
            }
        }
        if !any {
            return vec![];
        }

        let is_pinned = |vx: usize, vy: usize| -> bool {
            if vx == 0 || vx == n || vy == 0 || vy == n {
                return true;
            }
            let c00 = cell_at(vx - 1, vy - 1);
            let c10 = cell_at(vx, vy - 1);
            let c11 = cell_at(vx, vy);
            let c01 = cell_at(vx - 1, vy);
            if c00 == c11 && c10 == c01 && c00 != c10 {
                return true;
            }
            let mut uniq = [c00, c10, c11, c01];
            uniq.sort_unstable();
            let distinct = 1 + uniq.windows(2).filter(|w| w[0] != w[1]).count();
            distinct >= 3
        };

        const DX: [isize; 4] = [1, 0, -1, 0];
        const DY: [isize; 4] = [0, 1, 0, -1];
        let step = (2.0 * self.half_size) / (n as f64);
        let to_pt = |(vx, vy): (usize, usize)| -> Pt {
            [
                (-self.half_size + (vx as f64) * step).clamp(-self.half_size, self.half_size),
                (-self.half_size + (vy as f64) * step).clamp(-self.half_size, self.half_size),
            ]
        };

        let mut exteriors: Vec<(f64, Vec<Pt>)> = Vec::new();
        let mut holes: Vec<Vec<Pt>> = Vec::new();

        for sy in 0..=n {
            for sx in 0..=n {
                for sd in 0..4usize {
                    let sv = sy * stride + sx;
                    if out[sv] & (1 << sd) == 0 {
                        continue;
                    }
                    let mut verts: Vec<(usize, usize)> = vec![(sx, sy)];
                    let mut vx = sx;
                    let mut vy = sy;
                    let mut d = sd;
                    loop {
                        out[vy * stride + vx] &= !(1 << d);
                        vx = (vx as isize + DX[d]) as usize;
                        vy = (vy as isize + DY[d]) as usize;
                        if vx == sx && vy == sy {
                            let mask = out[sv];
                            if mask == 0 || ((d + 1) & 3) == sd {
                                break;
                            }
                        }
                        verts.push((vx, vy));
                        let mask = out[vy * stride + vx];
                        if mask == 0 {
                            break;
                        }
                        d = if mask.count_ones() > 1 && (mask & (1 << ((d + 1) & 3))) != 0 {
                            (d + 1) & 3
                        } else if mask & (1 << d) != 0 {
                            d
                        } else {
                            mask.trailing_zeros() as usize
                        };
                    }
                    if verts.len() < 3 {
                        continue;
                    }

                    let pinned: Vec<usize> = verts
                        .iter()
                        .enumerate()
                        .filter(|&(_, &v)| is_pinned(v.0, v.1))
                        .map(|(i, _)| i)
                        .collect();

                    let open_ring: Vec<Pt> = if pinned.is_empty() {
                        let mut pts: Vec<Pt> = verts.iter().copied().map(to_pt).collect();
                        smooth_closed_loop(&mut pts, SMOOTH_ITERS);
                        simplify_closed_loop_symmetric(&pts, SIMPLIFY_EPS_M)
                    } else {
                        let m = verts.len();
                        let mut assembled: Vec<Pt> = Vec::new();
                        for pi in 0..pinned.len() {
                            let start = pinned[pi];
                            let end = pinned[(pi + 1) % pinned.len()];
                            let mut chain: Vec<(usize, usize)> = Vec::new();
                            if pinned.len() == 1 {
                                for off in 0..=m {
                                    chain.push(verts[(start + off) % m]);
                                }
                            } else {
                                let mut idx = start;
                                loop {
                                    chain.push(verts[idx]);
                                    if idx == end {
                                        break;
                                    }
                                    idx = (idx + 1) % m;
                                }
                            }
                            if chain.len() <= 2 {
                                assembled.push(to_pt(chain[0]));
                            } else {
                                let mut chain_pts: Vec<Pt> = chain.iter().copied().map(to_pt).collect();
                                smooth_open_chain(&mut chain_pts, SMOOTH_ITERS);
                                let simp = simplify_open_chain_symmetric(&chain_pts, SIMPLIFY_EPS_M);
                                assembled.extend_from_slice(&simp[..simp.len().saturating_sub(1)]);
                            }
                        }
                        assembled
                    };

                    let mut ring = prune_collinear_open_ring(open_ring);
                    if ring.len() < 3 {
                        continue;
                    }
                    ring.push(ring[0]);
                    let area = signed_area(&ring);
                    if area.abs() < 1e-3 {
                        continue;
                    }
                    if area > 0.0 {
                        exteriors.push((area, ring));
                    } else {
                        holes.push(ring);
                    }
                }
            }
        }

        exteriors.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut hole_groups: Vec<Vec<Vec<Pt>>> = vec![Vec::new(); exteriors.len()];
        for hole in holes {
            let probe = hole[0];
            let parent = exteriors
                .iter()
                .enumerate()
                .filter(|(_, (_, ext))| point_in_ring(probe, ext))
                .min_by(|(_, (a, _)), (_, (b, _))| a.total_cmp(b))
                .map(|(idx, _)| idx);
            if let Some(pidx) = parent {
                hole_groups[pidx].push(hole);
            }
        }

        let mut rings = Vec::new();
        for ((_, ext), hs) in exteriors.into_iter().zip(hole_groups) {
            rings.push(ext);
            rings.extend(hs);
        }
        rings
    }
}

pub fn den_owner_map(layer: &GameLayer) -> Vec<Option<usize>> {
    let mut owners: Vec<Option<usize>> = vec![None; layer.dens.len()];
    for a in &layer.animals {
        let Some(k) = a.kingdom else { continue };
        if a.core < owners.len() {
            owners[a.core] = Some(k);
        }
    }
    for a in &layer.animals {
        let Some(k) = a.kingdom else { continue };
        for &di in &a.dens {
            if di < owners.len() && owners[di].is_none() {
                owners[di] = Some(k);
            }
        }
    }
    owners
}

pub fn occupied_dens(layer: &GameLayer) -> Vec<OccupiedDen> {
    let owners = den_owner_map(layer);
    let seats: Vec<usize> = layer.kingdoms.iter().filter_map(|kg| kg.seat).collect();
    owners
        .into_iter()
        .enumerate()
        .filter_map(|(di, owner)| {
            let kingdom = owner?;
            let weight = if seats.contains(&di) {
                SEAT_WEIGHT
            } else {
                REGULAR_WEIGHT
            };
            Some(OccupiedDen {
                p: layer.dens[di].p,
                kingdom,
                weight,
            })
        })
        .collect()
}

pub fn needs_rebalance(layer: &GameLayer) -> bool {
    let n = layer.animals.len();
    if n < MIN_ANIMALS_FOR_REBALANCE || layer.dens.is_empty() {
        return false;
    }
    if layer.kingdoms.len() < 2 {
        return true;
    }
    let max_members = layer.kingdoms.iter().map(|k| k.members).max().unwrap_or(0);
    let dominant = (max_members as f64) / (n as f64) > MAX_DOMINANT_SHARE;
    let missing_seat = layer.kingdoms.iter().any(|k| k.members > 0 && k.seat.is_none());
    let empty_wards = layer.kingdoms.iter().filter(|k| k.members == 0).count();
    let tiny_wards = layer.kingdoms.len() > 2
        && layer
            .kingdoms
            .iter()
            .any(|k| k.members > 0 && k.members < MIN_VIABLE_KINGDOM);
    dominant || missing_seat || empty_wards > 0 || tiny_wards
}

fn seg_cross(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let orient = |p: Pt, q: Pt, r: Pt| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    (o1 * o2 < -1e-9) && (o3 * o4 < -1e-9)
}

fn habitat_dist(map: &Map, major_roads: &[(Pt, Pt)], a: Pt, b: Pt) -> f64 {
    let base = d2(a, b).sqrt();
    if base < 1.0 {
        return base;
    }
    let (ax0, ax1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (ay0, ay1) = (a[1].min(b[1]), a[1].max(b[1]));
    let mut crossings = 0usize;
    for &(ra, rb) in major_roads {
        if ra[0].max(rb[0]) < ax0 || ra[0].min(rb[0]) > ax1 || ra[1].max(rb[1]) < ay0 || ra[1].min(rb[1]) > ay1 {
            continue;
        }
        if seg_cross(a, b, ra, rb) {
            crossings += 1;
            if crossings >= 2 {
                break;
            }
        }
    }
    let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let water_pen = if map.water.iter().any(|w| w.rings.first().is_some_and(|r| point_in_ring(mid, r))) {
        55.0
    } else {
        0.0
    };
    base + (crossings as f64) * 40.0 + water_pen
}

fn organic_name(map: &Map, dens: &[&Den], seat_p: Pt, ki: usize, taken: &[String]) -> String {
    let has_water = map.water.iter().any(|w| {
        w.rings.first().is_some_and(|r| r.iter().any(|&q| d2(q, seat_p) <= 55.0 * 55.0))
    });
    let tree_count = map
        .trees
        .iter()
        .filter(|tr| dens.iter().any(|dn| d2(tr.p, dn.p) <= 32.0 * 32.0))
        .count();
    let shrub_count = map
        .shrubs
        .iter()
        .filter(|sh| sh.rings.first().and_then(|r| r.first()).is_some_and(|&q| dens.iter().any(|dn| d2(q, dn.p) <= 28.0 * 28.0)))
        .count();
    let mut hollow_or_drey = 0usize;
    let mut nest_or_bed = 0usize;
    let mut earth_or_under = 0usize;
    for dn in dens {
        match dn.kind.as_str() {
            "hollow" | "drey" => hollow_or_drey += 1,
            "nest" | "bed" => nest_or_bed += 1,
            _ => earth_or_under += 1,
        }
    }
    let (prefixes, suffixes): (&[&str], &[&str]) = if has_water {
        (
            &["Willow", "Reed", "Brook", "Alder", "Moss", "Creek", "Rush", "Sedge"],
            &["Bank", "Bend", "Reach", "Hollow", "Margin", "Fen", "Croft", "Run"],
        )
    } else if tree_count >= 5 || hollow_or_drey > earth_or_under + nest_or_bed {
        (
            &["Oak", "Cedar", "Birch", "Pine", "Elm", "Ash", "Fern", "Maple", "Bough"],
            &["Hollow", "Grove", "Canopy", "Crook", "Eaves", "Wood", "Reach", "Nook"],
        )
    } else if shrub_count >= 4 || nest_or_bed > earth_or_under {
        (
            &["Bramble", "Thorn", "Briar", "Clover", "Hazel", "Laurel", "Ivy", "Nettle"],
            &["Thicket", "Row", "Yard", "Covert", "Croft", "Brake", "Run", "Gate"],
        )
    } else {
        (
            &["Slate", "Brick", "Stone", "Timber", "Porch", "Culvert", "Gable", "Lintel"],
            &["Warren", "Hold", "Nook", "Court", "Eaves", "Sett", "Sill", "Passage"],
        )
    };
    let h0 = ((map.meta.lat.to_bits() ^ map.meta.lon.to_bits()).wrapping_add((ki as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))) as usize;
    let total = prefixes.len() * suffixes.len();
    for step in 0..total {
        let p = prefixes[(h0 + step * 3) % prefixes.len()];
        let s = suffixes[(h0 / prefixes.len() + step) % suffixes.len()];
        let cand = format!("{p} {s}");
        if !taken.iter().any(|t| t == &cand) {
            return cand;
        }
    }
    format!("Hidden Haven {}", ki + 1)
}

pub fn needs_upgrade(map: &Map, layer: &GameLayer) -> bool {
    if layer.animals.len() < MIN_ANIMALS_FOR_REBALANCE || layer.dens.is_empty() {
        return false;
    }
    if needs_rebalance(layer) {
        return true;
    }
    layer.kingdoms.iter().any(|kg| {
        let n = kg.name.as_str();
        n.is_empty()
            || n.starts_with("ward ")
            || map.streets.iter().any(|st| !st.name.is_empty() && st.name == n)
            || [" St", " Ave", " Rd", " Blvd", " Dr", " Ln", " Way", " Ct", " Pl", " Ter", " Pkwy", " Cir"]
                .iter()
                .any(|sfx| n.ends_with(sfx) || n.contains(&format!("{sfx} ")))
            || ["NE ", "NW ", "SE ", "SW "].iter().any(|pfx| n.starts_with(pfx))
    })
}

pub fn partition(map: &Map, layer: &mut GameLayer, ha_per_kingdom: f64, _rounds: usize) {
    if layer.animals.is_empty() || layer.dens.is_empty() {
        layer.kingdoms.clear();
        return;
    }
    let pts: Vec<(usize, Pt)> = layer
        .animals
        .iter()
        .enumerate()
        .filter_map(|(ai, a)| layer.dens.get(a.core).map(|d| (ai, d.p)))
        .collect();
    if pts.is_empty() {
        return;
    }
    let major_roads: Vec<(Pt, Pt)> = map
        .streets
        .iter()
        .filter(|st| {
            st.lanes >= 2
                || matches!(st.class.as_str(), "motorway" | "trunk" | "primary" | "secondary" | "tertiary")
        })
        .flat_map(|st| st.line.windows(2).map(|w| (w[0], w[1])))
        .collect();
    let ha = (2.0 * map.meta.half_size).powi(2) / M2_PER_HA;
    let mut max_k = (ha / ha_per_kingdom.max(1.0)).round().clamp(1.0, 7.0) as usize;
    if pts.len() >= MIN_ANIMALS_FOR_REBALANCE {
        max_k = max_k.min(pts.len() / MIN_VIABLE_KINGDOM).max(2);
    } else {
        max_k = max_k.min(pts.len()).max(1);
    }
    let mut uniq: Vec<Pt> = Vec::new();
    for &(_, p) in &pts {
        if !uniq.iter().any(|&q| d2(p, q) < 1e-6) {
            uniq.push(p);
        }
    }
    max_k = max_k.min(uniq.len()).max(1);
    let sigma2 = 42.0 * 42.0 * 2.0;
    let densities: Vec<f64> = uniq
        .iter()
        .map(|&p| {
            pts.iter()
                .map(|&(_, q)| {
                    let hd = habitat_dist(map, &major_roads, p, q);
                    (-hd * hd / sigma2).exp()
                })
                .sum::<f64>()
        })
        .collect();
    let first = (0..uniq.len())
        .max_by(|&a, &b| densities[a].total_cmp(&densities[b]).then(b.cmp(&a)))
        .map_or(pts[0].1, |idx| uniq[idx]);
    let mut active = vec![first];
    while active.len() < max_k {
        let pick_far = |min_gap: f64| -> Option<Pt> {
            uniq.iter()
                .enumerate()
                .filter_map(|(ui, &p)| {
                    let min_hd = active
                        .iter()
                        .map(|&s| habitat_dist(map, &major_roads, p, s))
                        .fold(f64::INFINITY, f64::min);
                    if min_hd < min_gap {
                        return None;
                    }
                    let sc = densities[ui] * (min_hd / 70.0).clamp(0.4, 1.8);
                    Some((sc, min_hd, p))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
                .map(|(_, _, p)| p)
        };
        let next = pick_far(58.0).or_else(|| if active.len() < 2 { pick_far(12.0) } else { None });
        let Some(p) = next else { break };
        active.push(p);
    }
    let assign = |centers: &[Pt], p: Pt| -> usize {
        centers
            .iter()
            .enumerate()
            .min_by(|(ia, &a), (ib, &b)| {
                habitat_dist(map, &major_roads, p, a)
                    .total_cmp(&habitat_dist(map, &major_roads, p, b))
                    .then(ia.cmp(ib))
            })
            .map_or(0, |(i, _)| i)
    };
    if pts.len() >= MIN_ANIMALS_FOR_REBALANCE {
        while active.len() > 2 {
            let mut counts = vec![0usize; active.len()];
            for &(_, p) in &pts {
                counts[assign(&active, p)] += 1;
            }
            let smallest = counts
                .iter()
                .enumerate()
                .filter(|&(_, &c)| c < MIN_VIABLE_KINGDOM)
                .min_by_key(|&(i, &c)| (c, i))
                .map(|(i, _)| i);
            let Some(drop_idx) = smallest else { break };
            active.remove(drop_idx);
        }
    }
    let band = (map.meta.half_size * 0.4).max(1.0);
    active.sort_by(|a, b| {
        let ba = (a[1] / band).round() as i64;
        let bb = (b[1] / band).round() as i64;
        ba.cmp(&bb).then(a[0].total_cmp(&b[0])).then(a[1].total_cmp(&b[1]))
    });
    let mut kingdoms = vec![Kingdom::default(); active.len()];
    for a in layer.animals.iter_mut() {
        let Some(den) = layer.dens.get(a.core) else {
            a.kingdom = None;
            continue;
        };
        let k = assign(&active, den.p);
        a.kingdom = Some(k);
        let core = a.core;
        a.dens.retain(|&di| di == core || layer.dens.get(di).is_some_and(|dn| assign(&active, dn.p) == k));
        kingdoms[k].members += 1;
        *kingdoms[k].makeup.entry(a.species.clone()).or_default() += 1;
    }
    let owners = den_owner_map(layer);
    let h = map.meta.half_size;
    let inner_lim = (h - SEAT_EDGE_MARGIN_M).max(0.0);
    for (ki, kg) in kingdoms.iter_mut().enumerate() {
        let c = active[ki];
        let mut cand_dens: Vec<usize> = owners
            .iter()
            .enumerate()
            .filter_map(|(di, owner)| (*owner == Some(ki)).then_some(di))
            .collect();
        cand_dens.sort_by(|&a, &b| {
            let da = &layer.dens[a];
            let db = &layer.dens[b];
            let rank = |dn: &Den| -> u8 {
                let edge_pen = if dn.p[0].abs() >= inner_lim || dn.p[1].abs() >= inner_lim { 5 } else { 0 };
                let ground_den = matches!(dn.kind.as_str(), "sett" | "earth" | "under" | "nest" | "burrow" | "bed");
                edge_pen
                    + if dn.kind == "sett" {
                        0
                    } else if ground_den && dn.nursery {
                        1
                    } else if ground_den {
                        2
                    } else if dn.nursery {
                        3
                    } else {
                        4
                    }
            };
            rank(da).cmp(&rank(db)).then(d2(da.p, c).total_cmp(&d2(db.p, c))).then(a.cmp(&b))
        });
        kg.seat = cand_dens.first().copied();
    }
    layer.kingdoms = kingdoms;
    let occ = occupied_dens(layer);
    let field = TerritoryField::build(h, layer.kingdoms.len(), &occ);
    let mut taken: Vec<String> = Vec::with_capacity(layer.kingdoms.len());
    for ki in 0..layer.kingdoms.len() {
        let k_dens: Vec<&Den> = owners
            .iter()
            .enumerate()
            .filter_map(|(di, owner)| (*owner == Some(ki)).then(|| &layer.dens[di]))
            .collect();
        let seat_p = layer.kingdoms[ki]
            .seat
            .and_then(|si| layer.dens.get(si))
            .map_or(active[ki], |d| d.p);
        let name = organic_name(map, &k_dens, seat_p, ki, &taken);
        taken.push(name.clone());
        layer.kingdoms[ki].name = name;
        layer.kingdoms[ki].rings = field.border_loops(ki);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Animal, Den};
    use crate::schema::{Meta, Street};

    fn segs_cross(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
        let orient = |p: Pt, q: Pt, r: Pt| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
        let o1 = orient(a, b, c);
        let o2 = orient(a, b, d);
        let o3 = orient(c, d, a);
        let o4 = orient(c, d, b);
        (o1 * o2 < -1e-9) && (o3 * o4 < -1e-9)
    }

    fn ring_self_intersects(ring: &[Pt]) -> bool {
        let n = ring.len().saturating_sub(1);
        for i in 0..n {
            for j in (i + 2)..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                if segs_cross(ring[i], ring[i + 1], ring[j], ring[j + 1]) {
                    return true;
                }
            }
        }
        false
    }

    #[test]
    fn partitions_lopsided_dens_into_balanced_non_overlapping_kingdoms() {
        let map = Map {
            meta: Meta { half_size: 200.0, ..Meta::default() },
            streets: vec![
                Street { name: "Oak Lane".into(), line: vec![[-120.0, -100.0], [-80.0, -100.0]], ..Street::default() },
                Street { name: "Elm Road".into(), line: vec![[80.0, 100.0], [120.0, 100.0]], ..Street::default() },
                Street { name: "Birch Way".into(), line: vec![[-120.0, 100.0], [-80.0, 100.0]], ..Street::default() },
            ],
            ..Map::default()
        };
        let mut layer = GameLayer::default();
        let clusters = [[-100.0, -100.0], [100.0, 100.0], [-100.0, 100.0]];
        for c in &clusters {
            for k in 0..6 {
                let p = [c[0] + (k as f64) * 3.0, c[1] + (k as f64) * 2.0];
                let di = layer.dens.len();
                layer.dens.push(Den { species: "fox".into(), kind: "earth".into(), p, sleeps: 1, ..Den::default() });
                layer.animals.push(Animal { species: "fox".into(), core: di, dens: vec![di], kingdom: Some(0), ..Animal::default() });
            }
        }
        layer.kingdoms.push(Kingdom { name: "Giant".into(), members: 18, ..Kingdom::default() });
        assert!(needs_rebalance(&layer));

        partition(&map, &mut layer, 5.0, 30);
        assert_eq!(layer.kingdoms.len(), 3);
        assert!(!needs_rebalance(&layer));
        for k in &layer.kingdoms {
            assert_eq!(k.members, 6);
            assert!(k.seat.is_some());
            assert!(!k.rings.is_empty());
            for r in &k.rings {
                assert!(r.len() >= 4);
                assert_eq!(r.first(), r.last());
                assert!(!ring_self_intersects(r));
            }
        }

        let di = layer.dens.len();
        layer.dens.push(Den { species: "hedgehog".into(), kind: "under".into(), p: [10.0, 0.0], sleeps: 1, ..Den::default() });
        layer.animals.push(Animal { species: "hedgehog".into(), core: di, dens: vec![di], kingdom: Some(3), ..Animal::default() });
        layer.kingdoms.push(Kingdom { name: "Tiny".into(), members: 1, seat: Some(di), ..Kingdom::default() });
        assert!(needs_rebalance(&layer));
        partition(&map, &mut layer, 5.0, 30);
        assert!(layer.kingdoms.iter().all(|k| k.members >= MIN_VIABLE_KINGDOM));
        assert!(!needs_rebalance(&layer));
    }

    #[test]
    fn every_occupied_den_falls_inside_own_kingdom_owner_at() {
        let mut dens = Vec::new();
        let centres = [[-120.0, -100.0], [110.0, -90.0], [10.0, 120.0]];
        for (ki, c) in centres.iter().enumerate() {
            for j in 0..8 {
                let angle = (j as f64) * std::f64::consts::TAU / 8.0;
                let rad = 20.0 + (j % 3) as f64 * 16.0;
                let p = [c[0] + angle.cos() * rad, c[1] + angle.sin() * rad];
                let weight = if j == 0 { SEAT_WEIGHT } else { REGULAR_WEIGHT };
                dens.push(OccupiedDen { p, kingdom: ki, weight });
            }
        }
        let field = TerritoryField::build(220.0, 3, &dens);
        let (gn, cells) = field.cell_grid();
        assert_eq!(cells.len(), gn * gn);
        for d in &dens {
            assert_eq!(field.owner_at(d.p), Some(d.kingdom));
        }
        for ki in 0..3 {
            let loops = field.border_loops(ki);
            assert!(!loops.is_empty());
            for r in &loops {
                assert!(r.len() >= 4);
                assert_eq!(r.first(), r.last());
                assert!(!ring_self_intersects(r));
            }
            for d in dens.iter().filter(|d| d.kingdom == ki) {
                let inside = loops.iter().fold(false, |acc, r| acc ^ point_in_ring(d.p, r));
                assert!(inside);
            }
        }
    }

    #[test]
    fn unoccupied_dens_have_zero_effect_on_territory_field() {
        let map = Map {
            meta: Meta { half_size: 200.0, ..Meta::default() },
            ..Map::default()
        };
        let mut layer = GameLayer::default();
        for (ki, base) in [[-100.0, 0.0], [100.0, 0.0]].iter().enumerate() {
            for i in 0..6 {
                let p = [base[0] + (i % 3) as f64 * 18.0 - 18.0, base[1] + (i / 3) as f64 * 28.0 - 14.0];
                let di = layer.dens.len();
                layer.dens.push(Den { species: "fox".into(), kind: "earth".into(), p, sleeps: 1, ..Den::default() });
                layer.animals.push(Animal { species: "fox".into(), core: di, dens: vec![di], kingdom: Some(ki), ..Animal::default() });
            }
        }
        partition(&map, &mut layer, 8.0, 20);
        let field_before = TerritoryField::build(map.meta.half_size, layer.kingdoms.len(), &occupied_dens(&layer));
        let rings_before: Vec<_> = layer.kingdoms.iter().map(|k| k.rings.clone()).collect();

        for i in 0..50 {
            let x = -180.0 + (i % 10) as f64 * 40.0;
            let y = -160.0 + (i / 10) as f64 * 80.0;
            layer.dens.push(Den { species: "fox".into(), kind: "earth".into(), p: [x, y], sleeps: 1, ..Den::default() });
        }
        let field_after = TerritoryField::build(map.meta.half_size, layer.kingdoms.len(), &occupied_dens(&layer));
        assert_eq!(field_before, field_after);

        partition(&map, &mut layer, 8.0, 20);
        let rings_after: Vec<_> = layer.kingdoms.iter().map(|k| k.rings.clone()).collect();
        assert_eq!(rings_before, rings_after);
    }

    #[test]
    fn flipping_frontier_dens_shifts_territory_organically() {
        let mut dens = Vec::new();
        for row in -2i32..=2 {
            for col in -3i32..=3 {
                if col == 0 {
                    continue;
                }
                let p = [col as f64 * 35.0, row as f64 * 35.0];
                let kingdom = if col < 0 { 0 } else { 1 };
                let weight = if row == 0 && col.abs() == 2 { SEAT_WEIGHT } else { REGULAR_WEIGHT };
                dens.push(OccupiedDen { p, kingdom, weight });
            }
        }
        let field_before = TerritoryField::build(160.0, 2, &dens);
        let flip_indices: Vec<usize> = dens
            .iter()
            .enumerate()
            .filter(|(_, d)| d.kingdom == 0 && (d.p[0] + 35.0).abs() < 1.0 && (d.p[1].abs() <= 36.0))
            .take(2)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(flip_indices.len(), 2);
        for &fi in &flip_indices {
            assert_eq!(field_before.owner_at(dens[fi].p), Some(0));
            dens[fi].kingdom = 1;
        }

        let field_after = TerritoryField::build(160.0, 2, &dens);
        for &fi in &flip_indices {
            assert_eq!(field_after.owner_at(dens[fi].p), Some(1));
        }
        assert_eq!(field_after.owner_at([-110.0, 0.0]), Some(0));
        assert_eq!(field_after.owner_at([110.0, 0.0]), Some(1));

        let (_, c0) = field_before.cell_grid();
        let (_, c1) = field_after.cell_grid();
        let shifted = c0.iter().zip(c1).filter(|(a, b)| a != b).count();
        assert!(shifted > 10 && shifted < c0.len() / 2);

        for ki in 0..2 {
            let loops = field_after.border_loops(ki);
            assert!(!loops.is_empty());
            for r in &loops {
                assert!(!ring_self_intersects(r));
            }
        }
    }

    #[test]
    fn empty_occupied_dens_yields_unowned_field() {
        let field = TerritoryField::build(200.0, 3, &[]);
        assert_eq!(field.owner_at([0.0, 0.0]), None);
        let (gn, cells) = field.cell_grid();
        assert_eq!(cells.len(), gn * gn);
        assert!(cells.iter().all(|&c| c == u16::MAX));
        assert!(field.border_loops(0).is_empty());
    }

    #[test]
    fn organic_kingdom_clustering_and_grounded_names() {
        let map = Map {
            meta: Meta { lat: 45.0, lon: -75.0, half_size: 95.0, label: "test".into(), ..Meta::default() },
            streets: vec![Street {
                name: "North Main St".into(),
                class: "secondary".into(),
                lanes: 2,
                surface: "asphalt".into(),
                line: vec![[0.0, -90.0], [0.0, 90.0]],
                ..Street::default()
            }],
            water: vec![crate::land::Water {
                rings: vec![vec![[35.0, -35.0], [55.0, -35.0], [55.0, 35.0], [35.0, 35.0], [35.0, -35.0]]],
                ..crate::land::Water::default()
            }],
            trees: (0..6)
                .map(|i| crate::schema::Tree {
                    p: [-44.0 + (i as f64) * 2.0, -15.0 + (i as f64) * 6.0],
                    height: 8.0,
                    crown: 4.0,
                    crown_base: 2.5,
                    leaf: "broadleaf".into(),
                    species: String::new(),
                    genus: String::new(),
                    leaf_cycle: String::new(),
                    trunk: 0.35,
                    form: String::new(),
                    form_from: String::new(),
                    profile: vec![],
                    source: String::new(),
                    inferred: false,
                    filled_by: String::new(),
                })
                .collect(),
            ..Map::default()
        };
        let mut layer = GameLayer::default();
        for i in 0..8 {
            let y = -28.0 + (i as f64) * 7.0;
            layer.dens.push(Den {
                species: if i % 2 == 0 { "raccoon" } else { "grey_squirrel" }.into(),
                kind: if i % 2 == 0 { "hollow" } else { "drey" }.into(),
                p: [-45.0 + (i as f64 % 3.0) * 4.0, y],
                sleeps: 2,
                nursery: i == 0,
                ..Den::default()
            });
            layer.animals.push(Animal {
                species: if i % 2 == 0 { "raccoon" } else { "grey_squirrel" }.into(),
                sex: if i % 2 == 0 { "female" } else { "male" }.into(),
                core: i,
                dens: vec![i],
                kingdom: None,
            });
        }
        for i in 0..8 {
            let idx = 8 + i;
            let y = -28.0 + (i as f64) * 7.0;
            layer.dens.push(Den {
                species: if i % 2 == 0 { "red_fox" } else { "striped_skunk" }.into(),
                kind: if i % 2 == 0 { "earth" } else { "burrow" }.into(),
                p: [45.0 - (i as f64 % 3.0) * 4.0, y],
                sleeps: 2,
                nursery: i == 0,
                ..Den::default()
            });
            layer.animals.push(Animal {
                species: if i % 2 == 0 { "red_fox" } else { "striped_skunk" }.into(),
                sex: if i % 2 == 0 { "female" } else { "male" }.into(),
                core: idx,
                dens: vec![idx],
                kingdom: None,
            });
        }
        partition(&map, &mut layer, 3.0, 10);
        assert!(layer.kingdoms.len() >= 2);
        let mut names = std::collections::BTreeSet::new();
        for kg in &layer.kingdoms {
            assert!(!kg.name.is_empty());
            assert!(!kg.name.contains("North Main"), "must not use raw street string: {}", kg.name);
            assert!(kg.members >= 1);
            assert!(names.insert(kg.name.clone()), "kingdom names must be unique: {}", kg.name);
        }
        assert_ne!(layer.animals[0].kingdom, layer.animals[8].kingdom, "major arterial street should separate habitat kingdoms");
    }
}
