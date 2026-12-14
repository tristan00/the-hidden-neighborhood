//! A roof the map gives as planar faces (Building.roof_faces: fitted to the lidar, or a wing
//! roof's): each face drawn as its own polygon on its plane, a vertical drop face wherever a face's
//! edge stands over a lower neighbour (a step between roofs), and the walls raised to the faces:
//! at each corner to the face over it, and between, a gable's infill up to the faces' profile.

use render_kit::plane::{dir, inside, seg_dist, triangulate};
use render_kit::{Builder, Paint, Pt};

/// one face: its plan ring and plane (z = c0 + c1 x + c2 y, over the building's ground)
struct Face {
    ring: Vec<Pt>,
    c: [f64; 3],
}

pub struct Faces {
    faces: Vec<Face>,
    base: f64,
}

/// a 3D ring's plane by Newell's method; none for a face standing on edge
fn plane(r: &[[f64; 3]]) -> Option<[f64; 3]> {
    let mut n = [0.0; 3];
    for i in 0..r.len() {
        let (p, q) = (r[i], r[(i + 1) % r.len()]);
        n[0] += (p[1] - q[1]) * (p[2] + q[2]);
        n[1] += (p[2] - q[2]) * (p[0] + q[0]);
        n[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    let k = r.len() as f64;
    let m = r.iter().fold([0.0; 3], |a, p| [a[0] + p[0] / k, a[1] + p[1] / k, a[2] + p[2] / k]);
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if !(l > 0.0) || n[2].abs() / l < f64::EPSILON.sqrt() {
        return None;
    }
    // n . (p - m) = 0
    Some([m[2] + (n[0] * m[0] + n[1] * m[1]) / n[2], -n[0] / n[2], -n[1] / n[2]])
}

fn ev(c: [f64; 3], p: Pt) -> f64 {
    c[0] + c[1] * p[0] + c[2] * p[1]
}

/// a ring's distance from p: zero inside
fn dist(ring: &[Pt], p: Pt) -> f64 {
    if inside(&[ring.to_vec()], p) {
        return 0.0;
    }
    (0..ring.len()).map(|i| seg_dist(p, ring[i], ring[(i + 1) % ring.len()])).fold(f64::INFINITY, f64::min)
}

impl Faces {
    pub fn of(faces: &[map::schema::RoofFace], base: f64) -> Option<Faces> {
        let faces: Vec<Face> = faces
            .iter()
            .filter_map(|f| {
                let r: Vec<[f64; 3]> = open_ring_3(&f.ring);
                plane(&r).map(|c| Face { ring: r.iter().map(|p| [p[0], p[1]]).collect(), c })
            })
            .collect();
        (!faces.is_empty()).then_some(Faces { faces, base })
    }

    /// the roof's height (absolute) over p: the highest face within `tol` of it, else the nearest
    pub fn top(&self, p: Pt, tol: f64) -> f64 {
        let ds: Vec<f64> = self.faces.iter().map(|f| dist(&f.ring, p)).collect();
        let near = ds.iter().copied().fold(f64::INFINITY, f64::min);
        let z = self.faces.iter().zip(&ds).filter(|(_, d)| **d <= near + tol).map(|(f, _)| ev(f.c, p)).fold(f64::NEG_INFINITY, f64::max);
        self.base + z
    }

    /// the faces, each on its plane, and a drop face down from each edge that stands over a lower
    /// neighbour by more than `step` (m); `tol` (m): how far past an edge its neighbour is sought
    pub fn draw(&self, b: &mut Builder, step: f64, tol: f64, paint: &Paint) {
        for (i, f) in self.faces.iter().enumerate() {
            let (pts, tris) = triangulate(&[&f.ring]);
            let at = |p: Pt| [p[0], p[1], self.base + ev(f.c, p)];
            for t in tris.chunks(3) {
                b.tri(at(pts[t[0] as usize]), at(pts[t[1] as usize]), at(pts[t[2] as usize]), paint);
            }
            let r = &f.ring;
            for k in 0..r.len() {
                let (a, c) = (r[k], r[(k + 1) % r.len()]);
                let Some((u, _)) = dir(a, c) else { continue };
                let mid = [(a[0] + c[0]) / 2.0, (a[1] + c[1]) / 2.0];
                // the side away from this face
                let n = [-u[1] * tol, u[0] * tol];
                let probe = if inside(&[r.clone()], [mid[0] + n[0], mid[1] + n[1]]) { [mid[0] - n[0], mid[1] - n[1]] } else { [mid[0] + n[0], mid[1] + n[1]] };
                let Some(o) = self.faces.iter().enumerate().find(|(j, g)| *j != i && inside(&[g.ring.clone()], probe)).map(|x| x.1) else { continue };
                let (ha, hc, la, lc) = (ev(f.c, a), ev(f.c, c), ev(o.c, a), ev(o.c, c));
                if ha - la > step && hc - lc > step {
                    let z = |h: f64| self.base + h;
                    b.quad([a[0], a[1], z(la)], [c[0], c[1], z(lc)], [c[0], c[1], z(hc)], [a[0], a[1], z(ha)], paint);
                    b.quad([a[0], a[1], z(ha)], [c[0], c[1], z(hc)], [c[0], c[1], z(lc)], [a[0], a[1], z(la)], paint);
                }
            }
        }
    }

    /// over each edge of a wall ring, the faces' profile above the straight line between its
    /// corners' tops (a gable): filled as a vertical face
    pub fn gables(&self, b: &mut Builder, ring: &[Pt], tol: f64, paint: &Paint) {
        for i in 0..ring.len() {
            let (a, c) = (ring[i], ring[(i + 1) % ring.len()]);
            let Some((u, len)) = dir(a, c) else { continue };
            // the faces' corners on this edge, by distance along it
            let mut ss: Vec<f64> = self.faces.iter().flat_map(|f| f.ring.iter()).filter(|p| seg_dist(**p, a, c) <= tol).map(|p| (p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1]).filter(|s| *s > tol && *s < len - tol).collect();
            if ss.is_empty() {
                continue;
            }
            ss.sort_by(f64::total_cmp);
            ss.dedup_by(|x, y| (*x - *y).abs() <= tol);
            let (za, zc) = (self.top(a, tol), self.top(c, tol));
            let mut prof = vec![(0.0, za)];
            prof.extend(ss.iter().map(|s| (*s, self.top([a[0] + u[0] * s, a[1] + u[1] * s], tol))));
            prof.push((len, zc));
            let line = |s: f64| za + (zc - za) * s / len;
            let p = |s: f64, z: f64| [a[0] + u[0] * s, a[1] + u[1] * s, z];
            for w in prof.windows(2) {
                let ((s0, z0), (s1, z1)) = (w[0], w[1]);
                if z0 - line(s0) > tol || z1 - line(s1) > tol {
                    b.quad(p(s0, line(s0)), p(s1, line(s1)), p(s1, z1.max(line(s1))), p(s0, z0.max(line(s0))), paint);
                    b.quad(p(s0, z0.max(line(s0))), p(s1, z1.max(line(s1))), p(s1, line(s1)), p(s0, line(s0)), paint);
                }
            }
        }
    }
}

/// a closed 3D ring without its repeated last point
fn open_ring_3(r: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let n = if r.len() > 1 && r[0] == r[r.len() - 1] { r.len() - 1 } else { r.len() };
    r[..n].to_vec()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_plane_through_a_sloped_square() {
        let c = super::plane(&[[0.0, 0.0, 3.0], [4.0, 0.0, 3.0], [4.0, 2.0, 5.0], [0.0, 2.0, 5.0]]).unwrap();
        assert!((super::ev(c, [1.0, 1.0]) - 4.0).abs() < 1e-9);
    }
}
