//! What the camera cannot pass through: the triangles of the solid pieces (the material table's
//! `solid` rows), binned on a grid over the map. A body is pushed out of them as a sphere, and a
//! ray finds the first one it meets (the third-person camera pulls in in front of it). The camera
//! is moved; nothing is hidden.

use render_kit::Mesh;

type V = [f64; 3];

pub struct Solids {
    cell: f64,
    x0: f64,
    y0: f64,
    nx: usize,
    ny: usize,
    bins: Vec<Vec<u32>>,
    tris: Vec<[V; 3]>,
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
    pub fn new(meshes: &[&Mesh], cell: f64) -> Solids {
        let tris: Vec<[V; 3]> = meshes.iter().flat_map(|m| m.positions.chunks(3).map(|t| [t[0], t[1], t[2]].map(|p| p.map(|v| v as f64)))).collect();
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for t in &tris {
            for p in t {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
        }
        if tris.is_empty() {
            return Solids { cell, x0: 0.0, y0: 0.0, nx: 1, ny: 1, bins: vec![vec![]], tris };
        }
        let (nx, ny) = (((hi[0] - lo[0]) / cell).floor() as usize + 1, ((hi[1] - lo[1]) / cell).floor() as usize + 1);
        let mut s = Solids { cell, x0: lo[0], y0: lo[1], nx, ny, bins: vec![vec![]; nx * ny], tris };
        for (k, t) in s.tris.iter().enumerate() {
            let (a, b) = (t.iter().fold([f64::MAX; 2], |m, p| [m[0].min(p[0]), m[1].min(p[1])]), t.iter().fold([f64::MIN; 2], |m, p| [m[0].max(p[0]), m[1].max(p[1])]));
            let (i0, j0, i1, j1) = (s.index(a[0], s.x0), s.index(a[1], s.y0), s.index(b[0], s.x0), s.index(b[1], s.y0));
            for j in j0..=j1.min(ny - 1) {
                for i in i0..=i1.min(nx - 1) {
                    s.bins[j * nx + i].push(k as u32);
                }
            }
        }
        s
    }

    fn index(&self, v: f64, origin: f64) -> usize {
        ((v - origin) / self.cell).floor().max(0.0) as usize
    }

    /// the triangles in the bins a box from lo to hi (x, y) touches
    fn near(&self, lo: [f64; 2], hi: [f64; 2]) -> Vec<u32> {
        if hi[0] < self.x0 || hi[1] < self.y0 {
            return vec![];
        }
        let (i0, j0) = (self.index(lo[0], self.x0), self.index(lo[1], self.y0));
        let (i1, j1) = (self.index(hi[0], self.x0).min(self.nx - 1), self.index(hi[1], self.y0).min(self.ny - 1));
        let mut out = vec![];
        for j in j0..=j1 {
            for i in i0..=i1 {
                if let Some(b) = self.bins.get(j * self.nx + i) {
                    out.extend(b);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// a sphere at p of radius r moved out of every solid it overlaps; `level` keeps the push
    /// horizontal (a walker slides along walls, never up them)
    pub fn push_out(&self, mut p: V, r: f64, level: bool) -> V {
        for k in self.near([p[0] - r, p[1] - r], [p[0] + r, p[1] + r]) {
            let q = closest(p, self.tris[k as usize]);
            let mut d = sub(p, q);
            if level {
                d[2] = 0.0;
            }
            let l = dot(d, d).sqrt();
            if l < r && l > f64::EPSILON {
                p = add(p, mul(d, (r - l) / l));
            }
        }
        p
    }

    /// the share (0..1) of the way from `from` to `to` at which the segment first meets a solid
    pub fn ray(&self, from: V, to: V) -> Option<f64> {
        let d = sub(to, from);
        self.near([from[0].min(to[0]), from[1].min(to[1])], [from[0].max(to[0]), from[1].max(to[1])])
            .into_iter()
            .filter_map(|k| hit(from, d, self.tris[k as usize]))
            .min_by(f64::total_cmp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_kit::{Builder, Paint};

    #[test]
    fn walls_stop_bodies_and_rays() {
        let mut b = Builder::new(None);
        // a wall along x = 5 from y -10 to 10, 6 m high
        b.quad([5.0, -10.0, 0.0], [5.0, 10.0, 0.0], [5.0, 10.0, 6.0], [5.0, -10.0, 6.0], &Paint::new("wall", [1, 1, 1]));
        let wall = b.finish().remove(0).mesh;
        let s = Solids::new(&[&wall], 4.0);
        // a body walking into the wall is held 0.3 m short of it
        let p = s.push_out([4.9, 0.0, 1.0], 0.3, true);
        assert!((p[0] - 4.7).abs() < 1e-9 && p[2] == 1.0, "{p:?}");
        // far from it nothing moves
        assert_eq!(s.push_out([0.0, 0.0, 1.0], 0.3, true), [0.0, 0.0, 1.0]);
        // a ray through the wall stops at it; one over it goes on
        let t = s.ray([0.0, 0.0, 2.0], [10.0, 0.0, 2.0]).unwrap();
        assert!((t - 0.5).abs() < 1e-9);
        assert!(s.ray([0.0, 0.0, 8.0], [10.0, 0.0, 8.0]).is_none());
    }
}
