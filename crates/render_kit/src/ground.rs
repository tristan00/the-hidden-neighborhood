//! The ground's heights as a grid (the map's terrain, handed over by the area crates), and a
//! triangle draped over it: clipped to each grid triangle it crosses, each piece raised by that
//! triangle's plane.

use crate::plane::clip3;
use crate::{Pt, P3};

/// ground heights at the nodes of a square grid: flat on the two triangles of each cell, split
/// from its south-west to its north-east corner; z runs along x first, south row first
#[derive(Clone, Debug, Default)]
pub struct Grid {
    pub cell: f64,
    pub x0: f64,
    pub y0: f64,
    pub nx: usize,
    pub ny: usize,
    pub z: Vec<f32>,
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
        let n: Vec<f64> = (0..3).map(|k| n00[k] * (1.0 - u) * (1.0 - v) + n10[k] * u * (1.0 - v) + n01[k] * (1.0 - u) * v + n11[k] * u * v).collect();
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
        let up = |p: P3| [p[0], p[1], p[2] + self.at([p[0], p[1]])];
        for j in j0..j1.max(j0 + 1).min(self.ny - 1) {
            for i in i0..i1.max(i0 + 1).min(self.nx - 1) {
                let (xa, ya) = (x0 + i as f64 * cell, y0 + j as f64 * cell);
                // below-right of the diagonal, then above-left
                let halves: [[&dyn Fn(P3) -> f64; 3]; 2] = [
                    [&|p: P3| p[1] - ya, &|p: P3| xa + cell - p[0], &|p: P3| (p[0] - xa) - (p[1] - ya)],
                    [&|p: P3| p[0] - xa, &|p: P3| ya + cell - p[1], &|p: P3| (p[1] - ya) - (p[0] - xa)],
                ];
                for h in &halves {
                    let mut poly = vec![a, b, c];
                    for f in h {
                        poly = clip3(&poly, *f);
                        if poly.len() < 3 {
                            break;
                        }
                    }
                    for k in 1..poly.len().saturating_sub(1) {
                        out(up(poly[0]), up(poly[k]), up(poly[k + 1]));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slope() -> Grid {
        // z = x over a 3 x 3 grid of 10 m cells
        Grid { cell: 10.0, x0: 0.0, y0: 0.0, nx: 3, ny: 3, z: vec![0.0, 10.0, 20.0, 0.0, 10.0, 20.0, 0.0, 10.0, 20.0] }
    }

    #[test]
    fn heights_and_drape_follow_the_grid() {
        let g = slope();
        assert!((g.at([5.0, 7.0]) - 5.0).abs() < 1e-9);
        assert!((g.at([-5.0, 7.0])).abs() < 1e-9, "beyond the grid: the edge's height");
        assert_eq!(g.lowest(), 0.0);
        let mut area = 0.0;
        let mut n = 0;
        g.drape([1.0, 1.0, 0.5], [19.0, 1.0, 0.5], [1.0, 19.0, 0.5], &mut |a, b, c| {
            n += 1;
            for p in [a, b, c] {
                assert!((p[2] - (p[0] + 0.5)).abs() < 1e-9, "every corner on the ground plus its lift");
            }
            area += ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0;
        });
        assert!(n > 1, "cut at the cells it crosses");
        assert!((area - 18.0 * 18.0 / 2.0).abs() < 1e-6, "the pieces cover the triangle");
        // the slope z = x: every normal leans west by 45 degrees
        let n = g.normal([7.0, 3.0]);
        assert!((n[0] + std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-9 && n[1].abs() < 1e-9);
    }
}
