//! Cell masks on a regular grid (the aerial cover's): polygons in, morphology, connected parts,
//! polygons out.

use crate::gx::{self, P};
use geo::{MultiPolygon, Simplify};

#[derive(Clone)]
pub struct Mask {
    pub nx: usize,
    pub ny: usize,
    pub x0: f64,
    pub y0: f64,
    pub cell: f64,
    pub v: Vec<bool>,
}

impl Mask {
    pub fn empty(nx: usize, ny: usize, x0: f64, y0: f64, cell: f64) -> Self {
        Mask { nx, ny, x0, y0, cell, v: vec![false; nx * ny] }
    }
    pub fn like(o: &Mask) -> Self {
        Mask::empty(o.nx, o.ny, o.x0, o.y0, o.cell)
    }
    /// set every cell whose centre lies inside `m` (even-odd scanline fill)
    pub fn fill(&mut self, m: &MultiPolygon, on: bool) {
        for p in &m.0 {
            let rings: Vec<&Vec<P>> = std::iter::once(&p.exterior().0).chain(p.interiors().iter().map(|h| &h.0)).collect();
            let ymin = rings.iter().flat_map(|r| r.iter()).map(|q| q.y).fold(f64::MAX, f64::min);
            let ymax = rings.iter().flat_map(|r| r.iter()).map(|q| q.y).fold(f64::MIN, f64::max);
            let j0 = (((ymin - self.y0) / self.cell - 0.5).ceil().max(0.0)) as usize;
            let j1 = ((((ymax - self.y0) / self.cell - 0.5).floor()) as i64).min(self.ny as i64 - 1);
            if j1 < 0 {
                continue;
            }
            for j in j0..=(j1 as usize) {
                let yc = self.y0 + (j as f64 + 0.5) * self.cell;
                let mut xs = vec![];
                for r in &rings {
                    for s in r.windows(2) {
                        if (s[0].y <= yc) != (s[1].y <= yc) {
                            xs.push(s[0].x + (yc - s[0].y) / (s[1].y - s[0].y) * (s[1].x - s[0].x));
                        }
                    }
                }
                xs.sort_by(|a, b| a.total_cmp(b));
                for pr in xs.chunks(2) {
                    if pr.len() < 2 {
                        continue;
                    }
                    let i0 = (((pr[0] - self.x0) / self.cell - 0.5).ceil().max(0.0)) as usize;
                    let i1 = (((pr[1] - self.x0) / self.cell - 0.5).floor()) as i64;
                    if i1 < 0 {
                        continue;
                    }
                    for i in i0..=(i1 as usize).min(self.nx - 1) {
                        self.v[j * self.nx + i] = on;
                    }
                }
            }
        }
    }
    pub fn of(o: &Mask, m: &MultiPolygon) -> Mask {
        let mut k = Mask::like(o);
        k.fill(m, true);
        k
    }
    pub fn and(&self, o: &Mask) -> Mask {
        Mask { v: self.v.iter().zip(&o.v).map(|(a, b)| *a && *b).collect(), ..self.clone() }
    }
    pub fn or(&self, o: &Mask) -> Mask {
        Mask { v: self.v.iter().zip(&o.v).map(|(a, b)| *a || *b).collect(), ..self.clone() }
    }
    pub fn count(&self) -> usize {
        self.v.iter().filter(|x| **x).count()
    }
    /// squared distance (in cells) from every cell to the nearest cell whose value is `target`
    /// (exact Euclidean distance transform, Felzenszwalb-Huttenlocher, separable)
    fn edt(&self, target: bool) -> Vec<f64> {
        let inf = 1e20;
        let (nx, ny) = (self.nx, self.ny);
        let mut f: Vec<f64> = self.v.iter().map(|&x| if x == target { 0.0 } else { inf }).collect();
        let pass = |f: &mut [f64], n: usize, stride: usize, start: usize| {
            let g: Vec<f64> = (0..n).map(|i| f[start + i * stride]).collect();
            let (mut v, mut z) = (vec![0usize; n], vec![0f64; n + 1]);
            let mut k = 0;
            z[0] = -inf;
            z[1] = inf;
            for q in 1..n {
                loop {
                    let p = v[k];
                    let s = ((g[q] + (q * q) as f64) - (g[p] + (p * p) as f64)) / (2.0 * (q as f64 - p as f64));
                    if s <= z[k] {
                        if k == 0 {
                            v[0] = q;
                            z[1] = inf;
                            break;
                        }
                        k -= 1;
                    } else {
                        k += 1;
                        v[k] = q;
                        z[k] = s;
                        z[k + 1] = inf;
                        break;
                    }
                }
            }
            k = 0;
            for q in 0..n {
                while z[k + 1] < q as f64 {
                    k += 1;
                }
                let p = v[k];
                f[start + q * stride] = (q as f64 - p as f64).powi(2) + g[p];
            }
        };
        for j in 0..ny {
            pass(&mut f, nx, 1, j * nx);
        }
        for i in 0..nx {
            pass(&mut f, ny, nx, i);
        }
        f
    }
    /// dilation (grow) or erosion (shrink) by a disc of `r` metres
    fn morph(&self, r: f64, grow: bool) -> Mask {
        let k = r / self.cell;
        if k <= 0.0 || self.v.is_empty() {
            return self.clone();
        }
        let k2 = k * k;
        let mut out = Mask::like(self);
        if grow {
            let d = self.edt(true);
            for (o, x) in out.v.iter_mut().zip(d) {
                *o = x <= k2;
            }
        } else {
            // cells outside the window count as set: erosion does not eat in from the window's edge
            let d = self.edt(false);
            for (i, (o, x)) in out.v.iter_mut().zip(d).enumerate() {
                *o = self.v[i] && x > k2;
            }
        }
        out
    }
    pub fn grow(&self, r: f64) -> Mask {
        self.morph(r, true)
    }
    pub fn shrink(&self, r: f64) -> Mask {
        self.morph(r, false)
    }
    /// removes parts narrower than 2r
    pub fn open(&self, r: f64) -> Mask {
        self.shrink(r).grow(r)
    }
    /// 4-connected parts, each a list of cell indices
    pub fn parts(&self) -> Vec<Vec<usize>> {
        let mut seen = vec![false; self.v.len()];
        let mut out = vec![];
        for s in 0..self.v.len() {
            if !self.v[s] || seen[s] {
                continue;
            }
            let mut part = vec![];
            let mut stack = vec![s];
            seen[s] = true;
            while let Some(k) = stack.pop() {
                part.push(k);
                let (i, j) = (k % self.nx, k / self.nx);
                let mut nb = vec![];
                if i > 0 {
                    nb.push(k - 1);
                }
                if i + 1 < self.nx {
                    nb.push(k + 1);
                }
                if j > 0 {
                    nb.push(k - self.nx);
                }
                if j + 1 < self.ny {
                    nb.push(k + self.nx);
                }
                for n in nb {
                    if self.v[n] && !seen[n] {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
            out.push(part);
        }
        out
    }
    pub fn from_cells(o: &Mask, cells: &[usize]) -> Mask {
        let mut m = Mask::like(o);
        for &k in cells {
            m.v[k] = true;
        }
        m
    }
    /// the mask as polygons, its cell steps simplified away within `tol` metres
    pub fn polys(&self, tol: f64) -> MultiPolygon {
        let r = gx::grid_region(self.nx, self.ny, self.x0, self.y0, self.cell, |i, j| self.v[j * self.nx + i]);
        gx::clean(r.simplify(tol))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_removes_thin_parts_keeps_thick() {
        // a 10x10 block with a 1-cell-wide tail
        let mut m = Mask::empty(30, 20, 0.0, 0.0, 1.0);
        for j in 5..15 {
            for i in 2..12 {
                m.v[j * 30 + i] = true;
            }
        }
        for i in 12..28 {
            m.v[10 * 30 + i] = true;
        }
        let o = m.open(2.0);
        assert!(o.v[10 * 30 + 6], "block centre survives");
        assert!(!o.v[10 * 30 + 20], "tail is removed");
        assert_eq!(m.grow(1.0).shrink(1.0).v[10 * 30 + 6], true);
        // erosion does not eat in from the window edge
        let full = Mask { v: vec![true; 30 * 20], ..m.clone() };
        assert_eq!(full.shrink(3.0).count(), 600);
    }
}
