//! The ground's heights as a grid (the map's terrain, handed over by the area crates), and a
//! triangle draped over it: clipped to each grid triangle it crosses, each piece raised by that
//! triangle's plane.

use crate::{Pt, P3};
use std::sync::Arc;

/// stack-allocated convex polygon clipping against half-plane `f(p) >= 0` (at most 8 vertices)
#[inline]
fn clip3_stack(src: &[P3], dst: &mut [P3; 8], f: impl Fn(P3) -> f64) -> usize {
    let n = src.len();
    if n < 3 {
        return 0;
    }
    let mut len = 0usize;
    let mut p = src[n - 1];
    let mut fp = f(p);
    for &q in src {
        let fq = f(q);
        if (fp >= 0.0) != (fq >= 0.0) {
            let u = fp / (fp - fq);
            dst[len] = [p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u, p[2] + (q[2] - p[2]) * u];
            len += 1;
        }
        if fq >= 0.0 {
            dst[len] = q;
            len += 1;
        }
        p = q;
        fp = fq;
    }
    len
}

/// ground heights at the nodes of a square grid: flat on the two triangles of each cell, split
/// from its south-west to its north-east corner; z runs along x first, south row first
#[derive(Clone, Debug)]
pub struct Grid {
    pub cell: f64,
    pub x0: f64,
    pub y0: f64,
    pub nx: usize,
    pub ny: usize,
    pub z: Arc<[f32]>,
}

impl Default for Grid {
    fn default() -> Self {
        Grid { cell: 0.0, x0: 0.0, y0: 0.0, nx: 0, ny: 0, z: Arc::from([]) }
    }
}

impl Grid {
    /// the ground's height at a point (the nearest edge's beyond the grid)
    pub fn at(&self, p: Pt) -> f64 {
        let fx = ((p[0] - self.x0) / self.cell).clamp(0.0, (self.nx - 1) as f64);
        let fy = ((p[1] - self.y0) / self.cell).clamp(0.0, (self.ny - 1) as f64);
        let (i, j) = ((fx as usize).min(self.nx - 2), (fy as usize).min(self.ny - 2));
        let (u, v) = (fx - i as f64, fy - j as f64);
        let z = |a: usize, b: usize| self.z[b * self.nx + a] as f64;
        if u >= v {
            z(i, j) + u * (z(i + 1, j) - z(i, j)) + v * (z(i + 1, j + 1) - z(i + 1, j))
        } else {
            z(i, j) + v * (z(i, j + 1) - z(i, j)) + u * (z(i + 1, j + 1) - z(i, j + 1))
        }
    }

    /// the ground's smooth normal at a point: the normals at the four nodes round it (each from
    /// the slope between its neighbours) blended by distance
    pub fn normal(&self, p: Pt) -> P3 {
        let fx = ((p[0] - self.x0) / self.cell).clamp(0.0, (self.nx - 1) as f64);
        let fy = ((p[1] - self.y0) / self.cell).clamp(0.0, (self.ny - 1) as f64);
        let (i, j) = ((fx as usize).min(self.nx.saturating_sub(2)), (fy as usize).min(self.ny.saturating_sub(2)));
        let (u, v) = (fx - i as f64, fy - j as f64);
        let z = |a: usize, b: usize| self.z[b.min(self.ny - 1) * self.nx + a.min(self.nx - 1)] as f64;
        let at = |a: usize, b: usize| -> P3 {
            let (a0, a1, b0, b1) = (a.saturating_sub(1), a + 1, b.saturating_sub(1), b + 1);
            let gx = (z(a1, b) - z(a0, b)) / ((a1.min(self.nx - 1) - a0) as f64 * self.cell).max(f64::MIN_POSITIVE);
            let gy = (z(a, b1) - z(a, b0)) / ((b1.min(self.ny - 1) - b0) as f64 * self.cell).max(f64::MIN_POSITIVE);
            [-gx, -gy, 1.0]
        };
        let (n00, n10, n01, n11) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
        let (w00, w10, w01, w11) = ((1.0 - u) * (1.0 - v), u * (1.0 - v), (1.0 - u) * v, u * v);
        let n = [
            n00[0] * w00 + n10[0] * w10 + n01[0] * w01 + n11[0] * w11,
            n00[1] * w00 + n10[1] * w10 + n01[1] * w01 + n11[1] * w11,
            n00[2] * w00 + n10[2] * w10 + n01[2] * w01 + n11[2] * w11,
        ];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        [n[0] / l, n[1] / l, n[2] / l]
    }

    pub fn lowest(&self) -> f64 {
        self.z.iter().fold(f64::INFINITY, |a, b| a.min(*b as f64))
    }

    /// a triangle (heights over the ground) laid on the ground: the planar pieces it falls into,
    /// with absolute heights
    pub fn drape(&self, a: P3, b: P3, c: P3, out: &mut dyn FnMut(P3, P3, P3)) {
        let (cell, x0, y0) = (self.cell, self.x0, self.y0);
        let (lo, hi) = ([a[0].min(b[0]).min(c[0]), a[1].min(b[1]).min(c[1])], [a[0].max(b[0]).max(c[0]), a[1].max(b[1]).max(c[1])]);
        let i0 = ((lo[0] - x0) / cell).floor().max(0.0) as usize;
        let j0 = ((lo[1] - y0) / cell).floor().max(0.0) as usize;
        let i1 = (((hi[0] - x0) / cell).ceil().max(0.0) as usize).min(self.nx - 1);
        let j1 = (((hi[1] - y0) / cell).ceil().max(0.0) as usize).min(self.ny - 1);
        let i_end = i1.max(i0 + 1).min(self.nx - 1);
        let j_end = j1.max(j0 + 1).min(self.ny - 1);
        let up = |p: P3| [p[0], p[1], p[2] + self.at([p[0], p[1]])];
        // fast path: triangle lies wholly inside one cell's single half-triangle (zero clipping)
        if i0 + 1 == i_end && j0 + 1 == j_end {
            let (xa, ya) = (x0 + i0 as f64 * cell, y0 + j0 as f64 * cell);
            if lo[0] >= xa && hi[0] <= xa + cell && lo[1] >= ya && hi[1] <= ya + cell {
                let d0 = (a[0] - xa) - (a[1] - ya);
                let d1 = (b[0] - xa) - (b[1] - ya);
                let d2 = (c[0] - xa) - (c[1] - ya);
                if (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0) {
                    out(up(a), up(b), up(c));
                    return;
                }
            }
        }
        let tri = [a, b, c];
        let mut buf_a = [[0.0; 3]; 8];
        let mut buf_b = [[0.0; 3]; 8];
        for j in j0..j_end {
            let ya = y0 + j as f64 * cell;
            for i in i0..i_end {
                let xa = x0 + i as f64 * cell;
                // lower-right half of cell
                let n = clip3_stack(&tri, &mut buf_a, |p| p[1] - ya);
                let n = clip3_stack(&buf_a[..n], &mut buf_b, |p| xa + cell - p[0]);
                let n = clip3_stack(&buf_b[..n], &mut buf_a, |p| (p[0] - xa) - (p[1] - ya));
                for k in 1..n.saturating_sub(1) {
                    out(up(buf_a[0]), up(buf_a[k]), up(buf_a[k + 1]));
                }
                // upper-left half of cell
                let n = clip3_stack(&tri, &mut buf_a, |p| p[0] - xa);
                let n = clip3_stack(&buf_a[..n], &mut buf_b, |p| ya + cell - p[1]);
                let n = clip3_stack(&buf_b[..n], &mut buf_a, |p| (p[1] - ya) - (p[0] - xa));
                for k in 1..n.saturating_sub(1) {
                    out(up(buf_a[0]), up(buf_a[k]), up(buf_a[k + 1]));
                }
            }
        }
    }
}
