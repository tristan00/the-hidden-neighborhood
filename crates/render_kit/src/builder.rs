//! The builder: shapes made of flat-shaded triangles, gathered by material. Heights are over the
//! ground: on a map with terrain each triangle is draped over it (cut at the grid's triangles), or
//! lifted whole by a height the caller sets with [`Builder::stand`] (a building on the mean ground
//! under it, a tree on the ground at its trunk).

use crate::plane::{dir, open_ring, triangulate};
use crate::{Grid, Mesh, Paint, Piece, Pt, P3};
use std::collections::BTreeMap;

/// a face whose normal is at least this upright is level (the uv projection drops z: mesh.rs)
const LEVEL_NZ: f32 = std::f32::consts::FRAC_1_SQRT_2;

#[derive(Default)]
pub struct Builder {
    meshes: BTreeMap<String, Mesh>,
    ground: Option<Grid>,
    /// None: draped over the ground; Some(z): lifted whole by z
    lift: Option<f64>,
    /// draped faces take the ground's smooth normal at each corner (the ground's own surface)
    smooth: bool,
}

impl Builder {
    pub fn new(ground: Option<Grid>) -> Builder {
        Builder { meshes: BTreeMap::new(), ground, lift: None, smooth: false }
    }

    pub fn ground(&self) -> Option<&Grid> {
        self.ground.as_ref()
    }

    /// how what follows meets the ground: None drapes it, Some(z) lifts it whole by z (ignored
    /// where the map has no terrain)
    pub fn stand(&mut self, lift: Option<f64>) {
        self.lift = lift;
    }

    /// whether draped faces that follow take the ground's smooth normals (a surface lying on the
    /// ground) or their own (anything standing on it)
    pub fn smooth(&mut self, on: bool) {
        self.smooth = on;
    }

    /// a piece built elsewhere, as it is (already placed), added to its material's mesh
    pub fn add(&mut self, mut piece: Piece) {
        self.meshes.entry(piece.material.clone()).or_default().append(&mut piece.mesh);
    }

    /// the pieces built, one per material
    pub fn finish(self) -> Vec<Piece> {
        self.meshes.into_iter().filter(|(_, m)| !m.is_empty()).map(|(material, mesh)| Piece { mesh, material }).collect()
    }

    /// a triangle, set on the ground
    pub fn tri(&mut self, a: P3, b: P3, c: P3, paint: &Paint) {
        let mesh = self.meshes.entry(paint.material.clone()).or_default();
        let col = paint.colour;
        let from = mesh.wear.len();
        match (&self.ground, self.lift) {
            (None, _) => mesh.push(a, b, c, col),
            (Some(_), Some(dz)) => mesh.push([a[0], a[1], a[2] + dz], [b[0], b[1], b[2] + dz], [c[0], c[1], c[2] + dz], col),
            (Some(g), None) if self.smooth => g.drape(a, b, c, &mut |p, q, r| mesh.push_n(p, q, r, Some([g.normal([p[0], p[1]]), g.normal([q[0], q[1]]), g.normal([r[0], r[1]])]), col)),
            (Some(g), None) => g.drape(a, b, c, &mut |p, q, r| mesh.push(p, q, r, col)),
        }
        if let Some(g) = paint.grain {
            // level faces' surface coordinates turned to run along the grain
            for k in from..mesh.positions.len() {
                if mesh.normals[k][2].abs() >= LEVEL_NZ {
                    let p = mesh.positions[k];
                    let (x, y) = (p[0] as f64, p[1] as f64);
                    mesh.uvs[k] = [(x * g[0] + y * g[1]) as f32, (-x * g[1] + y * g[0]) as f32];
                }
            }
        }
        if paint.wear > 0.0 {
            // the foot is lifted with the faces
            let foot = paint.foot + self.lift.unwrap_or(0.0) as f32;
            for w in &mut mesh.wear[from..] {
                *w = [paint.wear, foot];
            }
        }
    }

    pub fn quad(&mut self, a: P3, b: P3, c: P3, d: P3, paint: &Paint) {
        self.tri(a, b, c, paint);
        self.tri(a, c, d, paint);
    }

    /// a flat polygon (outline and holes) at heights given per point
    pub fn cap(&mut self, poly: &[&Vec<Pt>], z: &dyn Fn(Pt) -> f64, paint: &Paint) {
        let (pts, tris) = triangulate(poly);
        for t in tris.chunks(3) {
            let [a, b, c] = [pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]];
            self.tri([a[0], a[1], z(a)], [b[0], b[1], z(b)], [c[0], c[1], z(c)], paint);
        }
    }

    /// vertical faces along a ring (open, without its closing repeat) from z0 up to z1(point)
    pub fn walls(&mut self, ring: &[Pt], z0: f64, z1: &dyn Fn(Pt) -> f64, paint: &Paint) {
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            if a == b {
                continue;
            }
            self.quad([a[0], a[1], z0], [b[0], b[1], z0], [b[0], b[1], z1(b)], [a[0], a[1], z1(a)], paint);
        }
    }

    /// a polygon extruded from z0 to a flat top at z1: its rings' walls and the top
    pub fn prism(&mut self, poly: &[&Vec<Pt>], z0: f64, z1: f64, paint: &Paint) {
        for ring in poly {
            self.walls(open_ring(ring), z0, &|_| z1, paint);
        }
        self.cap(poly, &|_| z1, paint);
    }

    /// a box: centre, unit axis along its length, length, width, from z0 to z1
    #[allow(clippy::too_many_arguments)]
    pub fn boxy(&mut self, c: Pt, ax: Pt, len: f64, wid: f64, z0: f64, z1: f64, paint: &Paint) {
        let (u, v) = ([ax[0] * len / 2.0, ax[1] * len / 2.0], [-ax[1] * wid / 2.0, ax[0] * wid / 2.0]);
        let ring = [[c[0] - u[0] - v[0], c[1] - u[1] - v[1]], [c[0] + u[0] - v[0], c[1] + u[1] - v[1]], [c[0] + u[0] + v[0], c[1] + u[1] + v[1]], [c[0] - u[0] + v[0], c[1] - u[1] + v[1]]];
        self.walls(&ring, z0, &|_| z1, paint);
        self.quad([ring[0][0], ring[0][1], z1], [ring[1][0], ring[1][1], z1], [ring[2][0], ring[2][1], z1], [ring[3][0], ring[3][1], z1], paint);
        self.quad([ring[0][0], ring[0][1], z0], [ring[3][0], ring[3][1], z0], [ring[2][0], ring[2][1], z0], [ring[1][0], ring[1][1], z0], paint);
    }

    /// a box between two points
    pub fn bar(&mut self, a: Pt, b: Pt, wid: f64, z0: f64, z1: f64, paint: &Paint) {
        let Some((u, len)) = dir(a, b) else { return };
        self.boxy([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], u, len, wid, z0, z1, paint);
    }

    /// a flat ribbon between two points at height z
    pub fn ribbon(&mut self, a: Pt, b: Pt, wid: f64, z: f64, paint: &Paint) {
        let Some((u, _)) = dir(a, b) else { return };
        let v = [-u[1] * wid / 2.0, u[0] * wid / 2.0];
        self.quad([a[0] - v[0], a[1] - v[1], z], [b[0] - v[0], b[1] - v[1], z], [b[0] + v[0], b[1] + v[1], z], [a[0] + v[0], a[1] + v[1], z], paint);
    }

    /// an upright prism of `sides` sides round c, closed at the top
    pub fn cylinder(&mut self, c: Pt, r: f64, z0: f64, z1: f64, sides: usize, paint: &Paint) {
        let ring: Vec<Pt> = (0..sides)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / sides as f64;
                [c[0] + r * a.cos(), c[1] + r * a.sin()]
            })
            .collect();
        self.walls(&ring, z0, &|_| z1, paint);
        for k in 1..sides.saturating_sub(1) {
            self.tri([ring[0][0], ring[0][1], z1], [ring[k][0], ring[k][1], z1], [ring[k + 1][0], ring[k + 1][1], z1], paint);
        }
    }

    /// a solid of revolution about the vertical through c from z0 to z1: outline points [t, share]
    /// give the radius r * share at height z0 + t (z1 - z0); open ends are closed flat
    #[allow(clippy::too_many_arguments)]
    pub fn revolve(&mut self, c: Pt, r: f64, z0: f64, z1: f64, outline: &[[f64; 2]], seg: usize, paint: &Paint) {
        if outline.len() < 2 {
            return;
        }
        let at = |k: usize, i: usize| -> P3 {
            let a = std::f64::consts::TAU * i as f64 / seg as f64;
            let [t, s] = outline[k];
            [c[0] + r * s * a.cos(), c[1] + r * s * a.sin(), z0 + t * (z1 - z0)]
        };
        for k in 0..outline.len() - 1 {
            for i in 0..seg {
                let (a, b, cc, d) = (at(k, i), at(k, i + 1), at(k + 1, i + 1), at(k + 1, i));
                if outline[k][1] > 0.0 {
                    self.tri(a, b, cc, paint);
                }
                if outline[k + 1][1] > 0.0 {
                    self.tri(a, cc, d, paint);
                }
            }
        }
        // flat ends where the outline does not close
        for (k, up) in [(0, false), (outline.len() - 1, true)] {
            if outline[k][1] <= 0.0 {
                continue;
            }
            let z = z0 + outline[k][0] * (z1 - z0);
            for i in 0..seg {
                let (p, q) = (at(k, i), at(k, i + 1));
                if up {
                    self.tri(p, q, [c[0], c[1], z], paint);
                } else {
                    self.tri(q, p, [c[0], c[1], z], paint);
                }
            }
        }
    }

    /// a closed convex cross-section ((offset to the left, z) pairs) drawn along a segment, its
    /// ends capped
    pub fn extrude(&mut self, a: Pt, e: Pt, prof: &[[f64; 2]], paint: &Paint) {
        let Some((u, _)) = dir(a, e) else { return };
        let n = [-u[1], u[0]];
        let at = |p: Pt, q: [f64; 2]| [p[0] + n[0] * q[0], p[1] + n[1] * q[0], q[1]];
        let k = prof.len();
        for i in 0..k {
            let (q0, q1) = (prof[i], prof[(i + 1) % k]);
            self.quad(at(a, q0), at(e, q0), at(e, q1), at(a, q1), paint);
        }
        for i in 1..k.saturating_sub(1) {
            self.tri(at(a, prof[0]), at(a, prof[i]), at(a, prof[i + 1]), paint);
            self.tri(at(e, prof[0]), at(e, prof[i + 1]), at(e, prof[i]), paint);
        }
    }

    /// a strip lofted through cross-sections (each a left and a right point), seen from both
    /// faces when `both` (a leaf)
    pub fn loft(&mut self, sections: &[(P3, P3)], both: bool, paint: &Paint) {
        for w in sections.windows(2) {
            let ((l0, r0), (l1, r1)) = (w[0], w[1]);
            self.quad(l0, r0, r1, l1, paint);
            if both {
                self.quad(l0, l1, r1, r0, paint);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paint(m: &str) -> Paint {
        Paint::new(m, [10, 20, 30])
    }

    #[test]
    fn shapes_have_the_faces_they_should() {
        let mut b = Builder::new(None);
        b.boxy([0.0, 0.0], [1.0, 0.0], 2.0, 1.0, 0.0, 3.0, &paint("a"));
        b.cylinder([5.0, 5.0], 1.0, 0.0, 2.0, 6, &paint("b"));
        let square = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.0, 0.0]];
        b.prism(&[&square], 0.0, 1.0, &paint("b"));
        let pieces = b.finish();
        assert_eq!(pieces.len(), 2, "one piece per material");
        let a = &pieces[0];
        assert_eq!(a.material, "a");
        assert_eq!(a.mesh.triangles(), 12, "a box: six faces, two triangles each");
        let (lo, hi) = a.mesh.bounds().unwrap();
        assert_eq!((lo, hi), ([-1.0, -0.5, 0.0], [1.0, 0.5, 3.0]));
        // every normal of the box points out of it
        for (p, n) in a.mesh.positions.chunks(3).zip(a.mesh.normals.chunks(3)) {
            let c: Vec<f32> = (0..3).map(|k| (p[0][k] + p[1][k] + p[2][k]) / 3.0 - [0.0, 0.0, 1.5][k]).collect();
            assert!(c[0] * n[0][0] + c[1] * n[0][1] + c[2] * n[0][2] > 0.0);
        }
        assert_eq!(pieces[1].mesh.triangles(), 6 * 2 + 4 + 4 * 2 + 2, "a hexagonal prism and a cube without its floor");
    }

    #[test]
    fn lifted_and_draped() {
        let g = Grid { cell: 10.0, x0: -10.0, y0: -10.0, nx: 3, ny: 3, z: vec![5.0; 9] };
        let mut b = Builder::new(Some(g));
        b.stand(Some(2.0));
        b.tri([0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0], &paint("a"));
        b.stand(None);
        b.tri([0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0], &paint("b"));
        let p = b.finish();
        assert!(p[0].mesh.positions.iter().all(|v| v[2] == 3.0), "lifted whole");
        assert!(p[1].mesh.positions.iter().all(|v| v[2] == 6.0), "draped on the ground");
    }

    #[test]
    fn revolve_closes_its_ends_and_loft_has_two_faces() {
        let mut b = Builder::new(None);
        b.revolve([0.0, 0.0], 1.0, 0.0, 1.0, &[[0.0, 1.0], [1.0, 1.0]], 8, &paint("a"));
        b.loft(&[([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]), ([0.0, 1.0, 0.0], [1.0, 1.0, 0.0])], true, &paint("b"));
        b.extrude([0.0, 0.0], [1.0, 0.0], &[[-1.0, 0.0], [1.0, 0.0], [0.0, 1.0]], &paint("c"));
        let p = b.finish();
        assert_eq!(p[0].mesh.triangles(), 8 * 2 + 8 * 2);
        assert_eq!(p[1].mesh.triangles(), 4);
        assert_eq!(p[2].mesh.triangles(), 3 * 2 + 2);
    }
}
