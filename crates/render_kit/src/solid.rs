//! Solids in any direction: a tube between two points, and a flat outline extruded across its plane
//! (a sign plate, a disc, a wheel, a pane).

use crate::{Builder, Paint, Pt, P3};

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: P3, b: P3, k: f64) -> P3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

fn norm(a: P3) -> Option<P3> {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    (l > 0.0).then(|| [a[0] / l, a[1] / l, a[2] / l])
}

fn cross(a: P3, b: P3) -> P3 {
    crate::mesh::cross(a, b)
}

impl Builder {
    /// a tube of `sides` sides and radius r from a to e, its ends closed
    pub fn tube(&mut self, a: P3, e: P3, r: f64, sides: usize, paint: &Paint) {
        let Some(t) = norm(sub(e, a)) else { return };
        // any axis not along the tube gives the ring's frame
        let other = if t[2].abs() < t[0].abs().max(t[1].abs()) { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let Some(u) = norm(cross(t, other)) else { return };
        let v = cross(t, u);
        let ring = |c: P3| -> Vec<P3> {
            (0..sides)
                .map(|k| {
                    let ang = std::f64::consts::TAU * k as f64 / sides as f64;
                    add(add(c, u, r * ang.cos()), v, r * ang.sin())
                })
                .collect()
        };
        let (ra, re) = (ring(a), ring(e));
        for k in 0..sides {
            let j = (k + 1) % sides;
            self.quad(ra[k], ra[j], re[j], re[k], paint);
        }
        for k in 1..sides.saturating_sub(1) {
            self.tri(re[0], re[k], re[k + 1], paint);
            self.tri(ra[0], ra[k + 1], ra[k], paint);
        }
    }

    /// an outline drawn in the plane through c spanned by u and v (unit, square to each other),
    /// extruded `thick` across it (half each side); the face toward u x v is the front
    pub fn plate(&mut self, c: P3, u: P3, v: P3, outline: &[Pt], thick: f64, paint: &Paint) {
        let n = cross(u, v);
        let at = |q: Pt, s: f64| add(add(add(c, u, q[0]), v, q[1]), n, s * thick / 2.0);
        let k = outline.len();
        if k < 3 {
            return;
        }
        for i in 1..k - 1 {
            self.tri(at(outline[0], 1.0), at(outline[i], 1.0), at(outline[i + 1], 1.0), paint);
            self.tri(at(outline[0], -1.0), at(outline[i + 1], -1.0), at(outline[i], -1.0), paint);
        }
        if thick > 0.0 {
            for i in 0..k {
                let (p, q) = (outline[i], outline[(i + 1) % k]);
                self.quad(at(p, -1.0), at(q, -1.0), at(q, 1.0), at(p, 1.0), paint);
            }
        }
    }
}

/// a regular polygon of `sides` corners inscribed in the ellipse of width w and height h, the first
/// corner `start` of a turn round from the right (counter-clockwise); a rectangle when sides < 3
pub fn polygon(w: f64, h: f64, sides: usize, start: f64) -> Vec<Pt> {
    if sides < 3 {
        return vec![[-w / 2.0, -h / 2.0], [w / 2.0, -h / 2.0], [w / 2.0, h / 2.0], [-w / 2.0, h / 2.0]];
    }
    (0..sides)
        .map(|k| {
            let a = std::f64::consts::TAU * (start + k as f64 / sides as f64);
            [w / 2.0 * a.cos(), h / 2.0 * a.sin()]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tube_and_plate() {
        let mut b = Builder::new(None);
        let p = Paint::new("a", [1, 2, 3]);
        b.tube([0.0, 0.0, 0.0], [0.0, 0.0, 2.0], 0.1, 6, &p);
        b.tube([0.0, 0.0, 1.0], [3.0, 0.0, 1.0], 0.1, 6, &p);
        let m = &b.finish()[0].mesh;
        assert_eq!(m.triangles(), 2 * (6 * 2 + 4 * 2));
        let (lo, hi) = m.bounds().unwrap();
        assert!((hi[0] - 3.0).abs() < 1e-6 && (hi[2] - 2.0).abs() < 1e-6 && lo[2] > -1e-6);
        let mut b = Builder::new(None);
        // an octagon facing north (u east, v up: u x v points south, so the front faces south)
        b.plate([0.0, 0.0, 2.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], &polygon(0.75, 0.75, 8, 1.0 / 16.0), 0.02, &p);
        let m = &b.finish()[0].mesh;
        assert_eq!(m.triangles(), 6 * 2 + 8 * 2);
        let (lo, hi) = m.bounds().unwrap();
        assert!((hi[2] - lo[2] - 0.75 * (std::f64::consts::PI / 8.0).cos() as f32).abs() < 1e-5);
        assert!((hi[1] - lo[1] - 0.02).abs() < 1e-6);
        assert_eq!(polygon(2.0, 1.0, 0, 0.0)[2], [1.0, 0.5]);
    }
}
