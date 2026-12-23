use crate::gx;
use geo::{MultiPolygon, Simplify};
use rayon::prelude::*;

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
    pub fn fill(&mut self, m: &MultiPolygon, on: bool) {
        let nx = self.nx;
        crate::scan::scan_mp(m, self.x0, self.y0, self.cell, nx, self.ny, |i, j| {
            self.v[j * nx + i] = on;
        });
    }
    pub fn of(o: &Mask, m: &MultiPolygon) -> Mask {
        let mut k = Mask::like(o);
        k.fill(m, true);
        k
    }
    pub fn and(&self, o: &Mask) -> Mask {
        Mask { nx: self.nx, ny: self.ny, x0: self.x0, y0: self.y0, cell: self.cell, v: self.v.iter().zip(&o.v).map(|(a, b)| *a && *b).collect() }
    }
    pub fn or(&self, o: &Mask) -> Mask {
        Mask { nx: self.nx, ny: self.ny, x0: self.x0, y0: self.y0, cell: self.cell, v: self.v.iter().zip(&o.v).map(|(a, b)| *a || *b).collect() }
    }
    pub fn count(&self) -> usize {
        self.v.iter().filter(|x| **x).count()
    }
    fn edt(&self, target: bool) -> Vec<f64> {
        const INF: f64 = 1e20;
        let (nx, ny) = (self.nx, self.ny);
        let mut f: Vec<f64> = self.v.iter().map(|&x| if x == target { 0.0 } else { INF }).collect();
        let pass_slice = |row: &mut [f64], g: &mut [f64], v: &mut [usize], z: &mut [f64]| {
            let n = row.len();
            if n == 0 {
                return;
            }
            g[..n].copy_from_slice(row);
            v[0] = 0;
            let mut k = 0;
            z[0] = -INF;
            z[1] = INF;
            for q in 1..n {
                loop {
                    let p = v[k];
                    let s = ((g[q] + (q * q) as f64) - (g[p] + (p * p) as f64)) / (2.0 * (q as f64 - p as f64));
                    if s <= z[k] {
                        if k == 0 {
                            v[0] = q;
                            z[1] = INF;
                            break;
                        }
                        k -= 1;
                    } else {
                        k += 1;
                        v[k] = q;
                        z[k] = s;
                        z[k + 1] = INF;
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
                row[q] = (q as f64 - p as f64).powi(2) + g[p];
            }
        };
        if nx * ny >= 65_536 {
            f.par_chunks_mut(nx).for_each_init(
                || (vec![0.0f64; nx], vec![0usize; nx], vec![0.0f64; nx + 1]),
                |(g, v, z), row| pass_slice(row, g, v, z),
            );
            let mut ft = vec![0.0f64; nx * ny];
            ft.par_chunks_mut(ny).enumerate().for_each_init(
                || (vec![0.0f64; ny], vec![0usize; ny], vec![0.0f64; ny + 1]),
                |(g, v, z), (i, col)| {
                    for j in 0..ny {
                        col[j] = f[j * nx + i];
                    }
                    pass_slice(col, g, v, z);
                },
            );
            f.par_chunks_mut(nx).enumerate().for_each(|(j, row)| {
                for i in 0..nx {
                    row[i] = ft[i * ny + j];
                }
            });
            return f;
        }
        let max_n = nx.max(ny);
        let mut g = vec![0.0f64; max_n];
        let mut v = vec![0usize; max_n];
        let mut z = vec![0.0f64; max_n + 1];
        for j in 0..ny {
            pass_slice(&mut f[j * nx..(j + 1) * nx], &mut g, &mut v, &mut z);
        }
        let mut col = vec![0.0f64; ny];
        for i in 0..nx {
            for j in 0..ny {
                col[j] = f[j * nx + i];
            }
            pass_slice(&mut col, &mut g, &mut v, &mut z);
            for j in 0..ny {
                f[j * nx + i] = col[j];
            }
        }
        f
    }
    fn morph(&self, r: f64, grow: bool) -> Mask {
        let k = r / self.cell;
        if k <= 0.0 || self.v.is_empty() {
            return self.clone();
        }
        let any_true = self.v.iter().any(|&x| x);
        if !any_true {
            return Mask::like(self);
        }
        if !grow && self.v.iter().all(|&x| x) {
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
    pub fn open(&self, r: f64) -> Mask {
        self.shrink(r).grow(r)
    }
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
                let mut nb = [0usize; 4];
                let mut nn = 0;
                if i > 0 {
                    nb[nn] = k - 1;
                    nn += 1;
                }
                if i + 1 < self.nx {
                    nb[nn] = k + 1;
                    nn += 1;
                }
                if j > 0 {
                    nb[nn] = k - self.nx;
                    nn += 1;
                }
                if j + 1 < self.ny {
                    nb[nn] = k + self.nx;
                    nn += 1;
                }
                for &n in &nb[..nn] {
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
    pub fn fill_holes(&self, max_cells: usize) -> Mask {
        let (nx, ny) = (self.nx, self.ny);
        let mut out = self.clone();
        if max_cells == 0 || nx == 0 || ny == 0 {
            return out;
        }
        let mut seen = vec![false; self.v.len()];
        let mut part = vec![];
        let mut stack = vec![];
        for s in 0..self.v.len() {
            if self.v[s] || seen[s] {
                continue;
            }
            part.clear();
            stack.push(s);
            seen[s] = true;
            let mut border = false;
            while let Some(k) = stack.pop() {
                part.push(k);
                let (i, j) = (k % nx, k / nx);
                if i == 0 || j == 0 || i + 1 == nx || j + 1 == ny {
                    border = true;
                }
                let nb = [(i > 0).then(|| k - 1), (i + 1 < nx).then(|| k + 1), (j > 0).then(|| k - nx), (j + 1 < ny).then(|| k + nx)];
                for n in nb.into_iter().flatten() {
                    if !self.v[n] && !seen[n] {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
            if !border && part.len() <= max_cells {
                for &k in &part {
                    out.v[k] = true;
                }
            }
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
    pub fn crop(o: &Mask, cells: &[usize], pad: usize) -> (Mask, usize, usize) {
        if cells.is_empty() || o.nx == 0 || o.ny == 0 {
            return (Mask::empty(0, 0, o.x0, o.y0, o.cell), 0, 0);
        }
        let (mut i0, mut j0, mut i1, mut j1) = (usize::MAX, usize::MAX, 0usize, 0usize);
        for &k in cells {
            let (i, j) = (k % o.nx, k / o.nx);
            i0 = i0.min(i);
            j0 = j0.min(j);
            i1 = i1.max(i);
            j1 = j1.max(j);
        }
        let i0 = i0.saturating_sub(pad);
        let j0 = j0.saturating_sub(pad);
        let i1 = (i1 + pad).min(o.nx - 1);
        let j1 = (j1 + pad).min(o.ny - 1);
        let (nx, ny) = (i1 - i0 + 1, j1 - j0 + 1);
        let mut m = Mask::empty(nx, ny, o.x0 + i0 as f64 * o.cell, o.y0 + j0 as f64 * o.cell, o.cell);
        for &k in cells {
            let (i, j) = (k % o.nx - i0, k / o.nx - j0);
            m.v[j * nx + i] = true;
        }
        (m, i0, j0)
    }
    pub fn cells_polys(o: &Mask, cells: &[usize], tol: f64) -> MultiPolygon {
        if cells.is_empty() {
            return gx::empty();
        }
        let (m, _, _) = Mask::crop(o, cells, 0);
        m.polys(tol)
    }
    pub fn polys(&self, tol: f64) -> MultiPolygon {
        let (mut i0, mut j0, mut i1, mut j1) = (usize::MAX, usize::MAX, 0usize, 0usize);
        for j in 0..self.ny {
            let row = j * self.nx;
            for i in 0..self.nx {
                if self.v[row + i] {
                    i0 = i0.min(i);
                    j0 = j0.min(j);
                    i1 = i1.max(i);
                    j1 = j1.max(j);
                }
            }
        }
        if i0 > i1 {
            return gx::empty();
        }
        let (nx, ny) = (i1 - i0 + 1, j1 - j0 + 1);
        let r = gx::grid_region(nx, ny, self.x0 + i0 as f64 * self.cell, self.y0 + j0 as f64 * self.cell, self.cell, |i, j| self.v[(j0 + j) * self.nx + (i0 + i)]);
        gx::clean(r.simplify(tol))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_holes_closes_small_enclosed_holes_only() {
        let mut m = Mask::empty(20, 10, 0.0, 0.0, 1.0);
        for j in 0..10 {
            for i in 0..20 {
                m.v[j * 20 + i] = true;
            }
        }
        let holes = [vec![(3, 3)], vec![(8, 4), (9, 4), (9, 5)], vec![(14, 2), (15, 2), (14, 3), (15, 3)], vec![(0, 6), (1, 6)]];
        for h in &holes {
            for &(i, j) in h {
                m.v[j * 20 + i] = false;
            }
        }
        let f = m.fill_holes(3);
        let at = |i: usize, j: usize| f.v[j * 20 + i];
        assert!(at(3, 3));
        assert!(at(8, 4) && at(9, 4) && at(9, 5));
        assert!(!at(14, 2) && !at(15, 2) && !at(14, 3) && !at(15, 3));
        assert!(!at(0, 6) && !at(1, 6));
        assert_eq!(f.count(), m.count() + 4);
        assert_eq!(m.fill_holes(0).v, m.v);
    }

    #[test]
    fn crop_shrink_matches_full_mask_including_window_edge() {
        let mut m = Mask::empty(40, 40, 0.0, 0.0, 1.0);
        for j in 5..15 {
            for i in 0..10 {
                m.v[j * 40 + i] = true;
            }
        }
        for j in 22..32 {
            for i in 20..30 {
                m.v[j * 40 + i] = true;
            }
        }
        for part in m.parts() {
            let full = Mask::from_cells(&m, &part).shrink(2.0);
            let (cropped, i0, j0) = Mask::crop(&m, &part, 1);
            let shrunk = cropped.shrink(2.0);
            for j in 0..m.ny {
                for i in 0..m.nx {
                    let got = i >= i0 && i < i0 + shrunk.nx && j >= j0 && j < j0 + shrunk.ny && shrunk.v[(j - j0) * shrunk.nx + (i - i0)];
                    assert_eq!(got, full.v[j * m.nx + i], "mismatch at ({i},{j})");
                }
            }
        }
    }
}
