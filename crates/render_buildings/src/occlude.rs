use map::schema::Building;
use render_kit::plane::{bbox, inside, open_ring, signed_area};
use render_kit::{Grid, Pt};
use std::collections::HashMap;

pub struct Volume {
    pub bi: usize,
    pub part: Option<usize>,
    pub rings: Vec<Vec<Pt>>,
    pub base: f64,
    pub eave: f64,
    pub bbox: [f64; 4],
}

pub struct Neighbours {
    vols: Vec<Volume>,
    cell: f64,
    x0: f64,
    y0: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<usize>>,
}

impl Neighbours {
    pub fn new(buildings: &[Building], ground: Option<&Grid>) -> Self {
        let mut vols = Vec::new();
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        let mut push_vol = |bi: usize, part: Option<usize>, rings: &[Vec<Pt>], base: f64, eave: f64| {
            let bb = bbox(rings);
            if bb[0] <= bb[2] && bb[1] <= bb[3] {
                min_x = min_x.min(bb[0]);
                min_y = min_y.min(bb[1]);
                max_x = max_x.max(bb[2]);
                max_y = max_y.max(bb[3]);
                vols.push(Volume { bi, part, rings: rings.to_vec(), base, eave, bbox: bb });
            }
        };
        for (bi, bl) in buildings.iter().enumerate() {
            let g = bl.ground.unwrap_or(0.0);
            let foot = if ground.is_some() {
                crate::building_foot(ground, bl.ground, &bl.rings)
            } else if bl.base <= 0.1 {
                -1.5
            } else {
                0.0
            };
            for spec in crate::resolved_bodies(bl) {
                let base_z = if spec.grounded { spec.base + foot } else { spec.base };
                push_vol(bi, spec.part, &spec.rings, g + base_z - 0.05, g + spec.eave);
            }
        }
        let cell = 20.0;
        let (x0, y0, nx, ny) = if min_x.is_finite() {
            let nx = (((max_x - min_x) / cell).floor() as usize) + 1;
            let ny = (((max_y - min_y) / cell).floor() as usize) + 1;
            (min_x, min_y, nx.max(1), ny.max(1))
        } else {
            (0.0, 0.0, 0, 0)
        };
        let mut cells = vec![Vec::new(); nx * ny];
        for (vi, v) in vols.iter().enumerate() {
            if nx == 0 {
                continue;
            }
            let ix0 = (((v.bbox[0] - x0) / cell).floor().max(0.0) as usize).min(nx - 1);
            let ix1 = (((v.bbox[2] - x0) / cell).floor().max(0.0) as usize).min(nx - 1);
            let iy0 = (((v.bbox[1] - y0) / cell).floor().max(0.0) as usize).min(ny - 1);
            let iy1 = (((v.bbox[3] - y0) / cell).floor().max(0.0) as usize).min(ny - 1);
            for iy in iy0..=iy1 {
                for ix in ix0..=ix1 {
                    cells[iy * nx + ix].push(vi);
                }
            }
        }
        Neighbours { vols, cell, x0, y0, nx, ny, cells }
    }

    fn query(&self, bb: [f64; 4]) -> Vec<usize> {
        if self.nx == 0 || self.ny == 0 {
            return vec![];
        }
        let ix0 = ((bb[0] - self.x0) / self.cell).floor().clamp(0.0, (self.nx - 1) as f64) as usize;
        let ix1 = ((bb[2] - self.x0) / self.cell).floor().clamp(0.0, (self.nx - 1) as f64) as usize;
        let iy0 = ((bb[1] - self.y0) / self.cell).floor().clamp(0.0, (self.ny - 1) as f64) as usize;
        let iy1 = ((bb[3] - self.y0) / self.cell).floor().clamp(0.0, (self.ny - 1) as f64) as usize;
        let mut seen = HashMap::new();
        let mut out = Vec::new();
        for iy in iy0..=iy1 {
            for ix in ix0..=ix1 {
                for &vi in &self.cells[iy * self.nx + ix] {
                    if seen.insert(vi, ()).is_none() {
                        out.push(vi);
                    }
                }
            }
        }
        out
    }

    pub fn part_volumes(&self, bi: usize) -> Vec<&Volume> {
        self.vols.iter().filter(|v| v.bi == bi).collect()
    }

    pub fn is_occluded_at(&self, bi: usize, part: Option<usize>, my_eave: f64, p: Pt, out: Pt, z: f64) -> bool {
        let bb = [p[0] - 0.15, p[1] - 0.15, p[0] + 0.15, p[1] + 0.15];
        for vi in self.query(bb) {
            let v = &self.vols[vi];
            if z <= v.base + 0.01 || z >= v.eave - 0.01 {
                continue;
            }
            if p[0] + 0.12 < v.bbox[0] || p[0] - 0.12 > v.bbox[2] || p[1] + 0.12 < v.bbox[1] || p[1] - 0.12 > v.bbox[3] {
                continue;
            }
            if vol_occludes_pt(v, bi, part, my_eave, p, out, None) {
                return true;
            }
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    pub fn edge_occlusions(&self, bi: usize, part: Option<usize>, my_eave: f64, a: Pt, c: Pt, out: Pt, z0: f64, z1: f64) -> Vec<(f64, f64, Vec<(f64, f64)>)> {
        let len = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
        if len <= 1e-4 || z1 <= z0 {
            return vec![];
        }
        let u = [(c[0] - a[0]) / len, (c[1] - a[1]) / len];
        let bb = [a[0].min(c[0]) - 0.15, a[1].min(c[1]) - 0.15, a[0].max(c[0]) + 0.15, a[1].max(c[1]) + 0.15];
        let cands: Vec<&Volume> = self
            .query(bb)
            .into_iter()
            .map(|vi| &self.vols[vi])
            .filter(|v| v.base < z1 - 1e-3 && v.eave > z0 + 1e-3 && bb[0] <= v.bbox[2] && bb[2] >= v.bbox[0] && bb[1] <= v.bbox[3] && bb[3] >= v.bbox[1])
            .collect();
        if cands.is_empty() {
            return vec![];
        }
        let mut cuts = vec![0.0, len];
        for v in &cands {
            for ring in &v.rings {
                let r = open_ring(ring);
                for k in 0..r.len() {
                    let (va, vb) = (r[k], r[(k + 1) % r.len()]);
                    if let Some(s) = seg_cross_param(a, u, len, va, vb) {
                        cuts.push(s);
                    }
                    let pa = ((va[0] - a[0]) * (-u[1]) + (va[1] - a[1]) * u[0]).abs();
                    let pb = ((vb[0] - a[0]) * (-u[1]) + (vb[1] - a[1]) * u[0]).abs();
                    if pa <= 0.12 && pb <= 0.12 {
                        let sa = ((va[0] - a[0]) * u[0] + (va[1] - a[1]) * u[1]).clamp(0.0, len);
                        let sb = ((vb[0] - a[0]) * u[0] + (vb[1] - a[1]) * u[1]).clamp(0.0, len);
                        cuts.push(sa);
                        cuts.push(sb);
                    }
                }
            }
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|x, y| (*x - *y).abs() <= 1e-4);
        let mut out_spans = Vec::new();
        for w in cuts.windows(2) {
            let (s0, s1) = (w[0], w[1]);
            if s1 - s0 <= 1e-3 {
                continue;
            }
            let mid_s = (s0 + s1) * 0.5;
            let mid = [a[0] + u[0] * mid_s, a[1] + u[1] * mid_s];
            let mut blocked: Vec<(f64, f64)> = Vec::new();
            for v in &cands {
                if vol_occludes_pt(v, bi, part, my_eave, mid, out, Some(u)) {
                    blocked.push((v.base, v.eave));
                }
            }
            if !blocked.is_empty() {
                blocked.sort_by(|x, y| x.0.total_cmp(&y.0));
                let mut merged: Vec<(f64, f64)> = Vec::with_capacity(blocked.len());
                for (lo, hi) in blocked {
                    if let Some(last) = merged.last_mut() {
                        if lo <= last.1 + 1e-3 {
                            last.1 = last.1.max(hi);
                            continue;
                        }
                    }
                    merged.push((lo, hi));
                }
                out_spans.push((s0, s1, merged));
            }
        }
        out_spans
    }
}

fn vol_occludes_pt(v: &Volume, bi: usize, part: Option<usize>, my_eave: f64, mid: Pt, out: Pt, edge_u: Option<Pt>) -> bool {
    let p_out = [mid[0] + out[0] * 0.04, mid[1] + out[1] * 0.04];
    let p_in = [mid[0] - out[0] * 0.04, mid[1] - out[1] * 0.04];
    if inside(&v.rings, p_out) && inside(&v.rings, p_in) {
        return true;
    }
    if inside(&v.rings, p_out) {
        return true;
    }
    let u = edge_u.unwrap_or([-out[1], out[0]]);
    for (ri, ring) in v.rings.iter().enumerate() {
        let r = open_ring(ring);
        if r.len() < 3 {
            continue;
        }
        let hole = ri > 0 && r.first().is_some_and(|p| v.rings.iter().enumerate().any(|(j, o)| j != ri && inside(std::slice::from_ref(o), *p)));
        let sgn = if (signed_area(r) > 0.0) != hole { 1.0 } else { -1.0 };
        for k in 0..r.len() {
            let (va, vb) = (r[k], r[(k + 1) % r.len()]);
            let (dx, dy) = (vb[0] - va[0], vb[1] - va[1]);
            let l = dx.hypot(dy);
            if l <= 1e-4 {
                continue;
            }
            let vu = [dx / l, dy / l];
            if (u[0] * vu[0] + u[1] * vu[1]).abs() < 0.99 {
                continue;
            }
            let along = (mid[0] - va[0]) * vu[0] + (mid[1] - va[1]) * vu[1];
            if along < -0.04 || along > l + 0.04 {
                continue;
            }
            let perp = ((mid[0] - va[0]) * (-vu[1]) + (mid[1] - va[1]) * vu[0]).abs();
            if perp > 0.10 {
                continue;
            }
            let v_out = [vu[1] * sgn, -vu[0] * sgn];
            let d = out[0] * v_out[0] + out[1] * v_out[1];
            if d < -0.5 {
                return true;
            }
            if d > 0.5 && !(v.bi == bi && v.part == part) && (v.eave > my_eave + 1e-3 || ((v.eave - my_eave).abs() <= 1e-3 && (v.bi, v.part) < (bi, part))) {
                return true;
            }
        }
    }
    false
}

fn seg_cross_param(a: Pt, u: Pt, len: f64, p: Pt, q: Pt) -> Option<f64> {
    let v = [q[0] - p[0], q[1] - p[1]];
    let denom = u[0] * v[1] - u[1] * v[0];
    if denom.abs() <= 1e-9 {
        return None;
    }
    let d = [p[0] - a[0], p[1] - a[1]];
    let s = (d[0] * v[1] - d[1] * v[0]) / denom;
    let t = (d[0] * u[1] - d[1] * u[0]) / denom;
    (s > 1e-4 && s < len - 1e-4 && (-1e-4..=1.0 + 1e-4).contains(&t)).then_some(s)
}
