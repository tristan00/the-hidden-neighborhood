//! Cells under shapes: the cells whose centres lie inside rings (even-odd scanline), and the cells a
//! line passes through, 4-connected so that no diagonal step slips between two of them.

use map::schema::Pt;

/// the grid's frame
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x0: f64,
    pub y0: f64,
    pub cell: f64,
    pub nx: usize,
    pub ny: usize,
}

impl Frame {
    pub fn centre(&self, k: usize) -> Pt {
        let (i, j) = (k % self.nx, k / self.nx);
        [self.x0 + (i as f64 + 0.5) * self.cell, self.y0 + (j as f64 + 0.5) * self.cell]
    }
    pub fn at(&self, p: Pt) -> Option<usize> {
        let i = ((p[0] - self.x0) / self.cell).floor();
        let j = ((p[1] - self.y0) / self.cell).floor();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.nx && (j as usize) < self.ny).then(|| j as usize * self.nx + i as usize)
    }
    pub fn ij(&self, k: usize) -> (i64, i64) {
        ((k % self.nx) as i64, (k / self.nx) as i64)
    }
    pub fn k(&self, i: i64, j: i64) -> Option<usize> {
        (i >= 0 && j >= 0 && (i as usize) < self.nx && (j as usize) < self.ny).then(|| j as usize * self.nx + i as usize)
    }
    pub fn len(&self) -> usize {
        self.nx * self.ny
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// every cell whose centre lies inside the rings (holes by the even-odd rule)
pub fn cells_in(f: &Frame, rings: &[Vec<Pt>], mut each: impl FnMut(usize)) {
    let ys = rings.iter().flatten().map(|p| p[1]);
    let (ymin, ymax) = ys.fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)));
    if ymin > ymax {
        return;
    }
    let j0 = ((ymin - f.y0) / f.cell - 0.5).ceil().max(0.0) as usize;
    let j1 = ((ymax - f.y0) / f.cell - 0.5).floor();
    if j1 < 0.0 {
        return;
    }
    let j1 = (j1 as usize).min(f.ny.saturating_sub(1));
    let mut xs: Vec<f64> = vec![];
    for j in j0..=j1 {
        let yc = f.y0 + (j as f64 + 0.5) * f.cell;
        xs.clear();
        for r in rings {
            for s in r.windows(2) {
                if (s[0][1] <= yc) != (s[1][1] <= yc) {
                    xs.push(s[0][0] + (yc - s[0][1]) / (s[1][1] - s[0][1]) * (s[1][0] - s[0][0]));
                }
            }
        }
        xs.sort_by(|a, b| a.total_cmp(b));
        for pr in xs.chunks(2) {
            if pr.len() < 2 {
                continue;
            }
            let i0 = ((pr[0] - f.x0) / f.cell - 0.5).ceil().max(0.0) as usize;
            let i1 = ((pr[1] - f.x0) / f.cell - 0.5).floor();
            if i1 < 0.0 {
                continue;
            }
            for i in i0..=(i1 as usize).min(f.nx.saturating_sub(1)) {
                each(j * f.nx + i);
            }
        }
    }
}

/// the cells a polyline passes through, with the corner cell added wherever it steps diagonally,
/// so the run of cells is 4-connected; each cell is given with its distance along the line
pub fn cells_on(f: &Frame, line: &[Pt], mut each: impl FnMut(usize, f64)) {
    let step = f.cell * 0.5 * 0.5;
    let mut last: Option<(i64, i64)> = None;
    let mut s0 = 0.0;
    for w in line.windows(2) {
        let d = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
        let n = (d / step).ceil().max(1.0) as usize;
        for t in 0..=n {
            let u = t as f64 / n as f64;
            let p = [w[0][0] + u * (w[1][0] - w[0][0]), w[0][1] + u * (w[1][1] - w[0][1])];
            let ij = (((p[0] - f.x0) / f.cell).floor() as i64, ((p[1] - f.y0) / f.cell).floor() as i64);
            if last == Some(ij) {
                continue;
            }
            if let Some(l) = last {
                if l.0 != ij.0 && l.1 != ij.1 {
                    if let Some(k) = f.k(l.0, ij.1) {
                        each(k, s0 + u * d);
                    }
                }
            }
            if let Some(k) = f.k(ij.0, ij.1) {
                each(k, s0 + u * d);
            }
            last = Some(ij);
        }
        s0 += d;
    }
}

/// cells within r of a point
pub fn cells_near(f: &Frame, p: Pt, r: f64, mut each: impl FnMut(usize)) {
    let n = (r / f.cell).ceil() as i64;
    let Some(c) = f.at(p) else { return };
    let (ci, cj) = f.ij(c);
    each(c);
    for dj in -n..=n {
        for di in -n..=n {
            if di == 0 && dj == 0 {
                continue;
            }
            if let Some(k) = f.k(ci + di, cj + dj) {
                let q = f.centre(k);
                if (q[0] - p[0]).hypot(q[1] - p[1]) <= r {
                    each(k);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn square_and_diagonal_line() {
        let f = Frame { x0: 0.0, y0: 0.0, cell: 1.0, nx: 10, ny: 10 };
        let mut n = 0;
        cells_in(&f, &[vec![[2.0, 2.0], [6.0, 2.0], [6.0, 6.0], [2.0, 6.0], [2.0, 2.0]]], |_| n += 1);
        assert_eq!(n, 16);
        let mut v = vec![];
        cells_on(&f, &[[0.5, 0.5], [5.5, 5.5]], |k, _| v.push(k));
        // every consecutive pair shares an edge
        for w in v.windows(2) {
            let (a, b) = (f.ij(w[0]), f.ij(w[1]));
            assert_eq!((a.0 - b.0).abs() + (a.1 - b.1).abs(), 1, "{a:?} {b:?}");
        }
    }
}
