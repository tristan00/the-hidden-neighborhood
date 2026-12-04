use super::{class, Cloud, BUFFER_M, CELL};
use crate::scene::Vec2;
use area::geom::{bbox, centroid, dist_seg, point_in_polygon};
use rayon::prelude::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Grids {
    pub cell: f32,
    pub ox: f32,
    pub oy: f32,
    pub w: usize,
    pub h: usize,
    pub dtm: Vec<f32>,
    pub dsm: Vec<f32>,
    pub ndsm: Vec<f32>,
    pub ground_seen: Vec<bool>,
    pub returns: Vec<u32>,
    pub building: Vec<bool>,
    pub veg: Vec<bool>,
    pub hag: Vec<f32>,
    pub cell_start: Vec<u32>,
    pub cell_pts: Vec<u32>,
    pub classified: bool,
    pub density: f32,
    pub raster: bool,
    pub veg_classed: bool,
    pub band_n: Vec<u16>,
    pub band_veg: Vec<u16>,
    pub band_top: Vec<f32>,
}

impl Grids {
    pub fn cell_of(&self, x: f32, y: f32) -> Option<usize> {
        let i = ((x - self.ox) / self.cell).floor();
        let j = ((y - self.oy) / self.cell).floor();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.w && (j as usize) < self.h).then(|| j as usize * self.w + i as usize)
    }

    pub fn centre(&self, c: usize) -> Vec2 {
        Vec2::new(self.ox + ((c % self.w) as f32 + 0.5) * self.cell, self.oy + ((c / self.w) as f32 + 0.5) * self.cell)
    }

    pub fn ndsm_at(&self, x: f32, y: f32) -> Option<f32> {
        self.cell_of(x, y).map(|c| self.ndsm[c])
    }

    pub fn band_top_at(&self, x: f32, y: f32) -> Option<f32> {
        self.cell_of(x, y).filter(|&c| self.band_n[c] > 0).map(|c| self.band_top[c]).filter(|h| h.is_finite())
    }

    pub fn veg_share_along(&self, a: Vec2, b: Vec2, half: f32) -> Option<f32> {
        if !self.veg_classed {
            return None;
        }
        let (x0, x1) = (a.x.min(b.x) - half, a.x.max(b.x) + half);
        let (y0, y1) = (a.y.min(b.y) - half, a.y.max(b.y) + half);
        let (i0, i1) = (((x0 - self.ox) / self.cell).floor().max(0.0) as usize, (((x1 - self.ox) / self.cell).ceil().max(0.0) as usize).min(self.w));
        let (j0, j1) = (((y0 - self.oy) / self.cell).floor().max(0.0) as usize, (((y1 - self.oy) / self.cell).ceil().max(0.0) as usize).min(self.h));
        let (mut n, mut v) = (0u32, 0u32);
        for j in j0..j1 {
            for i in i0..i1 {
                let c = j * self.w + i;
                if self.band_n[c] > 0 && dist_seg(self.centre(c), a, b) <= half {
                    n += self.band_n[c] as u32;
                    v += self.band_veg[c] as u32;
                }
            }
        }
        (n >= 6).then(|| v as f32 / n as f32)
    }

    pub(super) fn pts_in(&self, c: usize) -> &[u32] {
        &self.cell_pts[self.cell_start[c] as usize..self.cell_start[c + 1] as usize]
    }

    pub fn new(cloud: &Cloud) -> Grids {
        let cell = CELL;
        let ox = -(BUFFER_M as f32);
        let w = ((cloud.size as f32 + 2.0 * BUFFER_M as f32) / cell).ceil() as usize;
        let h = w;
        let n = w * h;
        let mut g = Grids {
            cell,
            ox,
            oy: ox,
            w,
            h,
            dtm: vec![f32::NAN; n],
            dsm: vec![f32::NAN; n],
            ndsm: vec![0.0; n],
            ground_seen: vec![false; n],
            returns: vec![0; n],
            building: vec![false; n],
            veg: vec![false; n],
            hag: vec![f32::NAN; cloud.points.len()],
            cell_start: vec![0; n + 1],
            cell_pts: Vec::new(),
            classified: false,
            density: 0.0,
            raster: cloud.raster,
            veg_classed: matches!(cloud.work_unit.as_str(), "swissSURFACE3D" | "IGN_LiDAR_HD" | "EA_National_LIDAR"),
            band_n: vec![0; n],
            band_veg: vec![0; n],
            band_top: vec![f32::NAN; n],
        };
        let mut cells = vec![usize::MAX; cloud.points.len()];
        for (k, p) in cloud.points.iter().enumerate() {
            if class::is_noise(p.class) {
                continue;
            }
            let Some(c) = g.cell_of(p.x, p.y) else { continue };
            cells[k] = c;
            g.returns[c] += 1;
            if g.dsm[c].is_nan() || g.dsm[c] < p.z {
                g.dsm[c] = p.z;
            }
            if p.class == class::GROUND && (g.dtm[c].is_nan() || g.dtm[c] > p.z) {
                g.dtm[c] = p.z;
            }
        }
        let mut acc = 0u32;
        for c in 0..n {
            g.cell_start[c] = acc;
            acc += g.returns[c];
        }
        g.cell_start[n] = acc;
        let mut fill = g.cell_start.clone();
        g.cell_pts = vec![0; acc as usize];
        for (k, &c) in cells.iter().enumerate() {
            if c != usize::MAX {
                g.cell_pts[fill[c] as usize] = k as u32;
                fill[c] += 1;
            }
        }
        g.density = {
            let inner: u64 = (0..n)
                .filter(|&c| {
                    let p = g.centre(c);
                    p.x >= 0.0 && p.y >= 0.0 && p.x < cloud.size as f32 && p.y < cloud.size as f32
                })
                .map(|c| g.returns[c] as u64)
                .sum();
            inner as f32 / (cloud.size * cloud.size) as f32
        };
        let ground_cells = g.dtm.iter().filter(|v| v.is_finite()).count();
        g.ground_seen = g.dtm.iter().map(|v| v.is_finite()).collect();
        if ground_cells < n / 50 {
            let b = 4;
            for bj in (0..h).step_by(b) {
                for bi in (0..w).step_by(b) {
                    let mut lo = f32::NAN;
                    let mut at = usize::MAX;
                    for j in bj..(bj + b).min(h) {
                        for i in bi..(bi + b).min(w) {
                            for &k in g.pts_in(j * w + i) {
                                let z = cloud.points[k as usize].z;
                                if lo.is_nan() || lo > z {
                                    lo = z;
                                    at = j * w + i;
                                }
                            }
                        }
                    }
                    if at != usize::MAX {
                        g.dtm[at] = lo;
                    }
                }
            }
        }
        g.dtm = fill_holes(&g.dtm, w, h, 40);
        for _ in 0..2 {
            let prev = g.dsm.clone();
            for c in 0..n {
                if prev[c].is_finite() {
                    continue;
                }
                let (i, j) = ((c % w) as i64, (c / w) as i64);
                let (mut s, mut k) = (0.0f32, 0);
                for (di, dj) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (-1, 1), (1, -1)] {
                    let (a, b) = (i + di, j + dj);
                    if a >= 0 && b >= 0 && (a as usize) < w && (b as usize) < h && prev[b as usize * w + a as usize].is_finite() {
                        s += prev[b as usize * w + a as usize];
                        k += 1;
                    }
                }
                if k >= 3 {
                    g.dsm[c] = s / k as f32;
                }
            }
        }
        for c in 0..n {
            if !g.dsm[c].is_finite() || g.dsm[c] < g.dtm[c] {
                g.dsm[c] = g.dtm[c];
            }
            g.ndsm[c] = (g.dsm[c] - g.dtm[c]).max(0.0);
        }
        for (k, &c) in cells.iter().enumerate() {
            if c != usize::MAX {
                g.hag[k] = cloud.points[k].z - g.dtm[c];
                let p = &cloud.points[k];
                if (0.6..=2.8).contains(&g.hag[k]) && p.class != class::GROUND && p.class != class::BUILDING {
                    g.band_n[c] = g.band_n[c].saturating_add(1);
                    if !(g.band_top[c] >= g.hag[k]) {
                        g.band_top[c] = g.hag[k];
                    }
                    if matches!(p.class, class::LOW_VEG | class::MED_VEG | class::HIGH_VEG) {
                        g.band_veg[c] = g.band_veg[c].saturating_add(1);
                    }
                }
            }
        }
        let n_b = cloud.points.iter().filter(|p| p.class == class::BUILDING).count();
        let n_v = cloud.points.iter().filter(|p| matches!(p.class, class::LOW_VEG | class::MED_VEG | class::HIGH_VEG)).count();
        g.classified = n_b * 200 >= cloud.points.len() && n_v * 200 >= cloud.points.len();
        g.classify(cloud);
        g
    }

    fn classify(&mut self, cloud: &Cloud) {
        let (w, h) = (self.w, self.h);
        let n = w * h;
        let mut roof = vec![false; n];
        let mut resid = vec![f32::NAN; n];
        let mut multi = vec![f32::NAN; n];
        let mut nb = vec![0u32; n];
        let mut nv = vec![0u32; n];
        for c in 0..n {
            for &k in self.pts_in(c) {
                let p = &cloud.points[k as usize];
                if self.hag[k as usize] > 1.5 {
                    match p.class {
                        class::BUILDING => nb[c] += 1,
                        class::LOW_VEG | class::MED_VEG | class::HIGH_VEG => nv[c] += 1,
                        _ => {}
                    }
                }
            }
        }
        let cell_stats: Vec<(f32, f32, bool)> = (0..n)
            .into_par_iter()
            .map(|c| {
                if self.ndsm[c] <= 1.0 {
                    return (f32::NAN, f32::NAN, false);
                }
                let (ci, cj) = ((c % w) as i64, (c / w) as i64);
                let ctr = self.centre(c);
                let mut xs: Vec<(f64, f64, f64)> = Vec::with_capacity(32);
                let (mut m, mut tot, mut sb, mut sv) = (0u32, 0u32, 0u32, 0u32);
                for dj in -1..=1i64 {
                    for di in -1..=1i64 {
                        let (a, b) = (ci + di, cj + dj);
                        if a < 0 || b < 0 || a as usize >= w || b as usize >= h {
                            continue;
                        }
                        let cc = b as usize * w + a as usize;
                        sb += nb[cc];
                        sv += nv[cc];
                        for &k in self.pts_in(cc) {
                            let k = k as usize;
                            if self.hag[k] > 1.5 {
                                let p = &cloud.points[k];
                                tot += 1;
                                if p.nret > 1 {
                                    m += 1;
                                }
                                xs.push(((p.x - ctr.x) as f64, (p.y - ctr.y) as f64, self.hag[k] as f64));
                            }
                        }
                    }
                }
                let mult = if tot > 0 { m as f32 / tot as f32 } else { f32::NAN };
                let res = fit_plane(&xs).map_or(f32::NAN, |(_, rms)| rms as f32);
                let is_roof = if self.classified {
                    self.ndsm[c] > 2.0 && sb >= 1 && sb >= sv
                } else {
                    self.ndsm[c] > 2.0 && tot >= 4 && res < 0.2 && mult < 0.3
                };
                (mult, res, is_roof)
            })
            .collect();
        for (c, (mult, res, is_roof)) in cell_stats.into_iter().enumerate() {
            multi[c] = mult;
            resid[c] = res;
            roof[c] = is_roof;
        }
        let mut b = majority3(&roof, w, h);
        b = dilate(&erode(&b, w, h, 1), w, h, 1);
        b = erode(&dilate(&b, w, h, 2), w, h, 2);
        b = fill_enclosed(&b, w, h);
        b = drop_small(&b, w, h, (15.0 / (self.cell * self.cell)) as usize);
        let near_b = dilate(&b, w, h, 1);
        self.veg = (0..n)
            .map(|c| {
                self.ndsm[c] > 1.0
                    && !near_b[c]
                    && if self.classified {
                        nv[c] > 0 || nb[c] == 0 && (resid[c].is_nan() || resid[c] >= 0.2 || multi[c] >= 0.25)
                    } else {
                        multi[c].is_nan() || multi[c] >= 0.25 || resid[c].is_nan() || resid[c] >= 0.2 || self.ndsm[c] < 2.0
                    }
            })
            .collect();
        self.building = b;
    }

    pub fn cells_in(&self, poly: &[Vec2], shift: Vec2) -> Vec<usize> {
        if poly.len() < 3 {
            return Vec::new();
        }
        let (lo, hi) = bbox(poly);
        let i0 = (((lo.x + shift.x - self.ox) / self.cell).floor().max(0.0)) as usize;
        let j0 = (((lo.y + shift.y - self.oy) / self.cell).floor().max(0.0)) as usize;
        let i1 = (((hi.x + shift.x - self.ox) / self.cell).ceil().max(0.0) as usize).min(self.w);
        let j1 = (((hi.y + shift.y - self.oy) / self.cell).ceil().max(0.0) as usize).min(self.h);
        let mut out = Vec::new();
        for j in j0..j1 {
            for i in i0..i1 {
                let c = j * self.w + i;
                if point_in_polygon(self.centre(c) - shift, poly) {
                    out.push(c);
                }
            }
        }
        out
    }
}

pub(super) fn fit_plane(pts: &[(f64, f64, f64)]) -> Option<((f64, f64, f64), f64)> {
    if pts.len() < 4 {
        return None;
    }
    let n = pts.len() as f64;
    let (mx, my, mz) = pts.iter().fold((0.0, 0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1, a.2 + p.2));
    let (mx, my, mz) = (mx / n, my / n, mz / n);
    let (mut sxx, mut sxy, mut syy, mut sxz, mut syz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(x, y, z) in pts {
        let (x, y, z) = (x - mx, y - my, z - mz);
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        sxz += x * z;
        syz += y * z;
    }
    let det = sxx * syy - sxy * sxy;
    if det.abs() < 1e-9 * (sxx + syy).max(1e-12).powi(2) || det.abs() < 1e-12 {
        return None;
    }
    let a = (sxz * syy - syz * sxy) / det;
    let b = (syz * sxx - sxz * sxy) / det;
    let c = mz - a * mx - b * my;
    let ss: f64 = pts.iter().map(|&(x, y, z)| (z - (a * x + b * y + c)).powi(2)).sum();
    Some(((a, b, c), (ss / n).sqrt()))
}

fn fill_holes(v: &[f32], w: usize, h: usize, iters: usize) -> Vec<f32> {
    if v.iter().all(|x| x.is_finite()) {
        return v.to_vec();
    }
    if !v.iter().any(|x| x.is_finite()) {
        return vec![0.0; v.len()];
    }
    let mut levels: Vec<(Vec<f32>, usize, usize)> = vec![(v.to_vec(), w, h)];
    while levels.last().unwrap().0.iter().any(|x| !x.is_finite()) && levels.last().unwrap().1 > 1 {
        let (p, pw, ph) = levels.last().unwrap();
        let (nw, nh) = (pw.div_ceil(2), ph.div_ceil(2));
        let mut q = vec![f32::NAN; nw * nh];
        for j in 0..nh {
            for i in 0..nw {
                let (mut s, mut k) = (0.0f32, 0);
                for (a, b) in [(2 * i, 2 * j), (2 * i + 1, 2 * j), (2 * i, 2 * j + 1), (2 * i + 1, 2 * j + 1)] {
                    if a < *pw && b < *ph && p[b * pw + a].is_finite() {
                        s += p[b * pw + a];
                        k += 1;
                    }
                }
                if k > 0 {
                    q[j * nw + i] = s / k as f32;
                }
            }
        }
        levels.push((q, nw, nh));
    }
    for l in (0..levels.len() - 1).rev() {
        let (up, uw) = (levels[l + 1].0.clone(), levels[l + 1].1);
        let (cur, cw, ch) = &mut levels[l];
        for j in 0..*ch {
            for i in 0..*cw {
                if !cur[j * *cw + i].is_finite() {
                    cur[j * *cw + i] = up[(j / 2) * uw + i / 2];
                }
            }
        }
    }
    let mut out = levels.swap_remove(0).0;
    let holes: Vec<usize> = (0..w * h).filter(|&c| !v[c].is_finite()).collect();
    for _ in 0..iters {
        let prev = out.clone();
        for &c in &holes {
            let (i, j) = (c % w, c / w);
            let (mut s, mut k) = (0.0f32, 0);
            if i > 0 {
                s += prev[c - 1];
                k += 1;
            }
            if i + 1 < w {
                s += prev[c + 1];
                k += 1;
            }
            if j > 0 {
                s += prev[c - w];
                k += 1;
            }
            if j + 1 < h {
                s += prev[c + w];
                k += 1;
            }
            out[c] = s / k as f32;
        }
    }
    out
}

fn majority3(m: &[bool], w: usize, h: usize) -> Vec<bool> {
    (0..w * h)
        .map(|c| {
            let (i, j) = ((c % w) as i64, (c / w) as i64);
            let mut k = 0;
            for dj in -1..=1 {
                for di in -1..=1 {
                    let (a, b) = (i + di, j + dj);
                    if a >= 0 && b >= 0 && (a as usize) < w && (b as usize) < h && m[b as usize * w + a as usize] {
                        k += 1;
                    }
                }
            }
            k >= 5
        })
        .collect()
}

pub(super) fn dilate(m: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    let mut cur = m.to_vec();
    for _ in 0..r {
        let prev = cur.clone();
        for c in 0..w * h {
            if prev[c] {
                continue;
            }
            let (i, j) = (c % w, c / w);
            cur[c] = (i > 0 && prev[c - 1]) || (i + 1 < w && prev[c + 1]) || (j > 0 && prev[c - w]) || (j + 1 < h && prev[c + w]);
        }
    }
    cur
}

fn erode(m: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    let inv: Vec<bool> = m.iter().map(|v| !v).collect();
    dilate(&inv, w, h, r).iter().map(|v| !v).collect()
}

fn fill_enclosed(m: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut outside = vec![false; w * h];
    let mut stack: Vec<usize> = (0..w * h).filter(|&c| !m[c] && (c % w == 0 || c % w == w - 1 || c / w == 0 || c / w == h - 1)).collect();
    for &c in &stack {
        outside[c] = true;
    }
    while let Some(c) = stack.pop() {
        let (i, j) = (c % w, c / w);
        let nb: [Option<usize>; 4] = [
            (i > 0).then(|| c - 1),
            (i + 1 < w).then(|| c + 1),
            (j > 0).then(|| c - w),
            (j + 1 < h).then(|| c + w),
        ];
        for d in nb.into_iter().flatten() {
            if !m[d] && !outside[d] {
                outside[d] = true;
                stack.push(d);
            }
        }
    }
    (0..w * h).map(|c| m[c] || !outside[c]).collect()
}

fn drop_small(m: &[bool], w: usize, h: usize, min_cells: usize) -> Vec<bool> {
    let mut out = vec![false; w * h];
    for comp in crate::raster::components(w, h, m, None, false, min_cells) {
        for c in comp {
            out[c] = true;
        }
    }
    out
}

pub(super) fn median(v: &mut [f32]) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}

pub(super) fn pct(sorted: &[f32], q: f32) -> f32 {
    sorted[((sorted.len() - 1) as f32 * q).round() as usize]
}

pub fn height_stats(g: &Grids, polygon: &[Vec2]) -> Option<(f32, f32, f32)> {
    let mut v: Vec<f32> = g.cells_in(polygon, Vec2::ZERO).into_iter().map(|c| g.ndsm[c]).collect();
    if v.is_empty() {
        let c = centroid(polygon);
        return g.ndsm_at(c.x, c.y).map(|z| (z, z, z));
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some((v[0], v[v.len() / 2], v[v.len() - 1]))
}

pub(super) fn building_excl(g: &Grids, buildings: &[&[Vec2]], poly_pad: usize, grid_pad: usize) -> Vec<bool> {
    let mut m = vec![false; g.w * g.h];
    for p in buildings {
        for c in g.cells_in(p, Vec2::ZERO) {
            m[c] = true;
        }
    }
    if poly_pad > 0 {
        m = dilate(&m, g.w, g.h, poly_pad);
    }
    let b = dilate(&g.building, g.w, g.h, grid_pad);
    for c in 0..m.len() {
        m[c] |= b[c];
    }
    m
}
