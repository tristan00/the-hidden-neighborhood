//! The builder: shapes made of flat-shaded triangles, gathered by material. Heights are over the
//! ground: on a map with terrain each triangle is draped over it (cut at the grid's triangles), or
//! lifted whole by a height the caller sets with [`Builder::stand`] (a building on the mean ground
//! under it, a tree on the ground at its trunk).

use crate::plane::{dir, open_ring, triangulate};
use crate::{Grid, Mesh, Paint, Piece, Pt, P3};
use std::collections::HashMap;

/// a face whose normal is at least this upright receives sloped-grain UV projection (up to ~81 deg)
const ROOF_NZ: f32 = 0.15;

#[derive(Default)]
pub struct Builder {
    meshes: Vec<(String, Mesh)>,
    index: HashMap<String, usize>,
    last: usize,
    ground: Option<Grid>,
    /// None: draped over the ground; Some(z): lifted whole by z
    lift: Option<f64>,
    /// draped faces take the ground's smooth normal at each corner (the ground's own surface)
    smooth: bool,
}

impl Builder {
    pub fn new(ground: Option<Grid>) -> Builder {
        Builder { meshes: Vec::new(), index: HashMap::new(), last: 0, ground, lift: None, smooth: false }
    }

    #[inline]
    fn mesh_idx(&mut self, material: &str) -> usize {
        if self.meshes.get(self.last).is_some_and(|(k, _)| k == material) {
            return self.last;
        }
        if let Some(&i) = self.index.get(material) {
            self.last = i;
            return i;
        }
        let i = self.meshes.len();
        let owned = material.to_string();
        self.meshes.push((owned.clone(), Mesh::default()));
        self.index.insert(owned, i);
        self.last = i;
        i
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
        let i = self.mesh_idx(&piece.material);
        self.meshes[i].1.append(&mut piece.mesh);
    }

    /// the pieces built, one per material (sorted by material for deterministic output)
    pub fn finish(self) -> Vec<Piece> {
        let mut out: Vec<Piece> = self.meshes.into_iter().filter(|(_, m)| !m.is_empty()).map(|(material, mesh)| Piece { mesh, material }).collect();
        out.sort_by(|a, b| a.material.cmp(&b.material));
        out
    }

    /// a triangle, set on the ground
    pub fn tri(&mut self, a: P3, b: P3, c: P3, paint: &Paint) {
        self.tri_n(a, b, c, None, paint);
    }

    /// a triangle with explicit per-corner normals (smooth shading), set on the ground
    pub fn tri_n(&mut self, a: P3, b: P3, c: P3, normals: Option<[P3; 3]>, paint: &Paint) {
        self.tri_n_uv(a, b, c, normals, None, paint);
    }

    /// a triangle with explicit per-corner normals and optional explicit UVs, set on the ground
    pub fn tri_n_uv(&mut self, a: P3, b: P3, c: P3, normals: Option<[P3; 3]>, uvs: Option<[[f32; 2]; 3]>, paint: &Paint) {
        let idx = self.mesh_idx(&paint.material);
        let lift = self.lift;
        let smooth = self.smooth;
        let ground = &self.ground;
        let mesh = &mut self.meshes[idx].1;
        let col = paint.colour;
        let from = mesh.wear.len();
        match (ground, lift) {
            (None, _) => mesh.push_nc_uv(a, b, c, normals, [col; 3], uvs),
            (Some(_), Some(dz)) => mesh.push_nc_uv([a[0], a[1], a[2] + dz], [b[0], b[1], b[2] + dz], [c[0], c[1], c[2] + dz], normals, [col; 3], uvs),
            (Some(g), None) if smooth => g.drape(a, b, c, &mut |p, q, r| mesh.push_n(p, q, r, Some([g.normal([p[0], p[1]]), g.normal([q[0], q[1]]), g.normal([r[0], r[1]])]), col)),
            (Some(g), None) => g.drape(a, b, c, &mut |p, q, r| mesh.push_n(p, q, r, normals, col)),
        }
        if let Some(g) = paint.grain {
            // flat faces align to the stated grain (floorboards along the room's longest wall);
            // pitched roof faces align horizontal courses along the true eave tangent (-ny, nx, 0)
            // and measure true distance up the slope (n x u), preventing stretching at steep pitches
            for k in from..mesh.positions.len() {
                let n = mesh.normals[k];
                if n[2].abs() >= ROOF_NZ {
                    let p = mesh.positions[k];
                    let (nx, ny, nz) = (n[0] as f64, n[1] as f64, n[2] as f64);
                    let hl = nx.hypot(ny);
                    let (px, py, pz) = (p[0] as f64, p[1] as f64, p[2] as f64);
                    if hl > 1e-3 {
                        let (ux, uy) = (-ny / hl, nx / hl);
                        let (vx, vy, vz) = (-nx * nz / hl, -ny * nz / hl, hl);
                        mesh.uvs[k] = [(px * ux + py * uy) as f32, (px * vx + py * vy + pz * vz) as f32];
                    } else {
                        mesh.uvs[k] = [(px * g[0] + py * g[1]) as f32, (-px * g[1] + py * g[0]) as f32];
                    }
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

    /// emit the smooth terrain square `[-half, half]^2` directly from the height grid without
    /// running Sutherland-Hodgman clipping or repeated per-vertex normal interpolation over
    /// tens of thousands of interior cells
    pub fn ground_square(&mut self, half: f64, paint: &Paint) {
        let Some(g) = self.ground.clone() else {
            self.quad([-half, -half, 0.0], [half, -half, 0.0], [half, half, 0.0], [-half, half, 0.0], paint);
            return;
        };
        if g.nx < 2 || g.ny < 2 {
            self.quad([-half, -half, 0.0], [half, -half, 0.0], [half, half, 0.0], [-half, half, 0.0], paint);
            return;
        }
        let cell = g.cell;
        let i0 = ((-half - g.x0) / cell).floor().max(0.0) as usize;
        let j0 = ((-half - g.y0) / cell).floor().max(0.0) as usize;
        let i1 = (((half - g.x0) / cell).ceil().max(0.0) as usize).min(g.nx - 1);
        let j1 = (((half - g.y0) / cell).ceil().max(0.0) as usize).min(g.ny - 1);
        if i0 >= i1 || j0 >= j1 {
            return;
        }
        // precompute unit vertex normals once for the covered grid nodes
        let gw = i1 - i0 + 1;
        let gh = j1 - j0 + 1;
        let mut normals = vec![[0.0f64; 3]; gw * gh];
        let z_at = |a: usize, b: usize| g.z[b.min(g.ny - 1) * g.nx + a.min(g.nx - 1)] as f64;
        for dj in 0..gh {
            let j = j0 + dj;
            let (b0, b1) = (j.saturating_sub(1), (j + 1).min(g.ny - 1));
            let inv_dy = 1.0 / ((b1 - b0) as f64 * cell).max(f64::MIN_POSITIVE);
            let row = dj * gw;
            for di in 0..gw {
                let i = i0 + di;
                let (a0, a1) = (i.saturating_sub(1), (i + 1).min(g.nx - 1));
                let inv_dx = 1.0 / ((a1 - a0) as f64 * cell).max(f64::MIN_POSITIVE);
                let gx = (z_at(a1, j) - z_at(a0, j)) * inv_dx;
                let gy = (z_at(i, b1) - z_at(i, b0)) * inv_dy;
                let inv_l = 1.0 / (gx * gx + gy * gy + 1.0).sqrt();
                normals[row + di] = [-gx * inv_l, -gy * inv_l, inv_l];
            }
        }
        let idx = self.mesh_idx(&paint.material);
        let mesh = &mut self.meshes[idx].1;
        let col = paint.colour;
        let est_verts = (i1 - i0) * (j1 - j0) * 6;
        mesh.positions.reserve(est_verts);
        mesh.normals.reserve(est_verts);
        mesh.uvs.reserve(est_verts);
        mesh.colours.reserve(est_verts);
        mesh.wear.reserve(est_verts);
        for j in j0..j1 {
            let ya = g.y0 + j as f64 * cell;
            let yb = ya + cell;
            let y_in = ya >= -half && yb <= half;
            let nr0 = (j - j0) * gw;
            let nr1 = nr0 + gw;
            let zr0 = j * g.nx;
            let zr1 = zr0 + g.nx;
            for i in i0..i1 {
                let xa = g.x0 + i as f64 * cell;
                let xb = xa + cell;
                if y_in && xa >= -half && xb <= half {
                    let di = i - i0;
                    let p00 = [xa, ya, g.z[zr0 + i] as f64];
                    let p10 = [xb, ya, g.z[zr0 + i + 1] as f64];
                    let p11 = [xb, yb, g.z[zr1 + i + 1] as f64];
                    let p01 = [xa, yb, g.z[zr1 + i] as f64];
                    let n00 = normals[nr0 + di];
                    let n10 = normals[nr0 + di + 1];
                    let n11 = normals[nr1 + di + 1];
                    let n01 = normals[nr1 + di];
                    mesh.push_n(p00, p10, p11, Some([n00, n10, n11]), col);
                    mesh.push_n(p00, p11, p01, Some([n00, n11, n01]), col);
                } else {
                    let cx0 = xa.max(-half);
                    let cx1 = xb.min(half);
                    let cy0 = ya.max(-half);
                    let cy1 = yb.min(half);
                    if cx1 > cx0 && cy1 > cy0 {
                        let a = [cx0, cy0, 0.0];
                        let b = [cx1, cy0, 0.0];
                        let c = [cx1, cy1, 0.0];
                        let d = [cx0, cy1, 0.0];
                        g.drape(a, b, c, &mut |p, q, r| mesh.push_n(p, q, r, Some([g.normal([p[0], p[1]]), g.normal([q[0], q[1]]), g.normal([r[0], r[1]])]), col));
                        g.drape(a, c, d, &mut |p, q, r| mesh.push_n(p, q, r, Some([g.normal([p[0], p[1]]), g.normal([q[0], q[1]]), g.normal([r[0], r[1]])]), col));
                    }
                }
            }
        }
    }

    pub fn quad_n(&mut self, a: P3, b: P3, c: P3, d: P3, normals: [P3; 4], paint: &Paint) {
        self.tri_n(a, b, c, Some([normals[0], normals[1], normals[2]]), paint);
        self.tri_n(a, c, d, Some([normals[0], normals[2], normals[3]]), paint);
    }

    pub fn quad_n_uv(&mut self, a: P3, b: P3, c: P3, d: P3, normals: [P3; 4], uvs: [[f32; 2]; 4], paint: &Paint) {
        self.tri_n_uv(a, b, c, Some([normals[0], normals[1], normals[2]]), Some([uvs[0], uvs[1], uvs[2]]), paint);
        self.tri_n_uv(a, c, d, Some([normals[0], normals[2], normals[3]]), Some([uvs[0], uvs[2], uvs[3]]), paint);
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
        let u = [ax[0] * len / 2.0, ax[1] * len / 2.0];
        if wid <= 0.0 {
            let (a, b) = ([c[0] - u[0], c[1] - u[1]], [c[0] + u[0], c[1] + u[1]]);
            if paint.material.starts_with("foliage") {
                // ground flora cards receive soft upward-tilted normals so rosettes catch overhead sky
                // and sunlight instead of reading as dark vertical slats against sunlit lawns
                let nx = ax[1] * 0.38;
                let ny = -ax[0] * 0.38;
                let nz = (1.0 - nx * nx - ny * ny).sqrt();
                let n = [nx, ny, nz];
                self.quad_n([a[0], a[1], z0], [b[0], b[1], z0], [b[0], b[1], z1], [a[0], a[1], z1], [n, n, n, n], paint);
            } else {
                self.quad([a[0], a[1], z0], [b[0], b[1], z0], [b[0], b[1], z1], [a[0], a[1], z1], paint);
            }
            return;
        }
        let v = [-ax[1] * wid / 2.0, ax[0] * wid / 2.0];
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

    /// an upright prism of `sides` sides round c, smooth radial walls, closed flat at the top
    pub fn cylinder(&mut self, c: Pt, r: f64, z0: f64, z1: f64, sides: usize, paint: &Paint) {
        let mut ring = Vec::with_capacity(sides);
        let mut dirs = Vec::with_capacity(sides);
        for k in 0..sides {
            let a = std::f64::consts::TAU * k as f64 / sides as f64;
            let (sa, ca) = a.sin_cos();
            ring.push([c[0] + r * ca, c[1] + r * sa]);
            dirs.push([ca, sa, 0.0]);
        }
        for k in 0..sides {
            let j = (k + 1) % sides;
            let (a, b) = (ring[k], ring[j]);
            self.quad_n([a[0], a[1], z0], [b[0], b[1], z0], [b[0], b[1], z1], [a[0], a[1], z1], [dirs[k], dirs[j], dirs[j], dirs[k]], paint);
        }
        for k in 1..sides.saturating_sub(1) {
            self.tri([ring[0][0], ring[0][1], z1], [ring[k][0], ring[k][1], z1], [ring[k + 1][0], ring[k + 1][1], z1], paint);
        }
    }

    /// a solid of revolution about the vertical through c from z0 to z1: outline points [t, share]
    /// give the radius r * share at height z0 + t (z1 - z0); smooth radial normals along the curved
    /// sides, flat caps where open ends close
    #[allow(clippy::too_many_arguments)]
    pub fn revolve(&mut self, c: Pt, r: f64, z0: f64, z1: f64, outline: &[[f64; 2]], seg: usize, paint: &Paint) {
        if outline.len() < 2 {
            return;
        }
        let h = z1 - z0;
        let seg_n: Vec<[f64; 2]> = outline
            .windows(2)
            .map(|w| {
                let (dr, dz) = (r * (w[1][1] - w[0][1]), h * (w[1][0] - w[0][0]));
                let l = dz.hypot(dr).max(f64::EPSILON);
                [dz / l, -dr / l]
            })
            .collect();
        let ring_n: Vec<[f64; 2]> = (0..outline.len())
            .map(|k| {
                let (mut nr, mut nz) = (0.0, 0.0);
                if k > 0 {
                    nr += seg_n[k - 1][0];
                    nz += seg_n[k - 1][1];
                }
                if k < seg_n.len() {
                    nr += seg_n[k][0];
                    nz += seg_n[k][1];
                }
                let l = nr.hypot(nz).max(f64::EPSILON);
                [nr / l, nz / l]
            })
            .collect();
        let mut sc_buf = [[0.0f64; 2]; 33];
        let sc_vec;
        let sc: &[[f64; 2]] = if seg < sc_buf.len() {
            for i in 0..=seg {
                let (s, co) = (std::f64::consts::TAU * i as f64 / seg as f64).sin_cos();
                sc_buf[i] = [co, s];
            }
            &sc_buf[..=seg]
        } else {
            sc_vec = (0..=seg)
                .map(|i| {
                    let (s, co) = (std::f64::consts::TAU * i as f64 / seg as f64).sin_cos();
                    [co, s]
                })
                .collect::<Vec<_>>();
            &sc_vec
        };
        let at = |k: usize, i: usize| -> P3 {
            let [ca, sa] = sc[i];
            let [t, s] = outline[k];
            [c[0] + r * s * ca, c[1] + r * s * sa, z0 + t * h]
        };
        let nrm = |k: usize, i: usize| -> P3 {
            let [nr, nz] = ring_n[k];
            if outline[k][1] <= 0.0 && nz.abs() > 0.7 {
                return [0.0, 0.0, nz.signum()];
            }
            let [ca, sa] = sc[i];
            [nr * ca, nr * sa, nz]
        };
        for k in 0..outline.len() - 1 {
            for i in 0..seg {
                let (a, b, cc, d) = (at(k, i), at(k, i + 1), at(k + 1, i + 1), at(k + 1, i));
                let (na, nb, nc, nd) = (nrm(k, i), nrm(k, i + 1), nrm(k + 1, i + 1), nrm(k + 1, i));
                if outline[k][1] > 0.0 {
                    self.tri_n(a, b, cc, Some([na, nb, nc]), paint);
                }
                if outline[k + 1][1] > 0.0 {
                    self.tri_n(a, cc, d, Some([na, nc, nd]), paint);
                }
            }
        }
        // flat ends where the outline does not close
        for (k, up) in [(0, false), (outline.len() - 1, true)] {
            if outline[k][1] <= 0.0 {
                continue;
            }
            let z = z0 + outline[k][0] * h;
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
            self.quad(at(a, q0), at(a, q1), at(e, q1), at(e, q0), paint);
        }
        for i in 1..k.saturating_sub(1) {
            self.tri(at(a, prof[0]), at(a, prof[i + 1]), at(a, prof[i]), paint);
            self.tri(at(e, prof[0]), at(e, prof[i]), at(e, prof[i + 1]), paint);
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

    #[test]
    fn zero_width_boxy_emits_single_card_quad() {
        let mut b = Builder::new(None);
        b.boxy([0.0, 0.0], [1.0, 0.0], 0.6, 0.0, 0.0, 0.4, &Paint::new("foliage/oval", [74, 116, 52]));
        let pieces = b.finish();
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].mesh.positions.len(), 6);
        assert!(pieces[0].mesh.normals.iter().all(|n| (n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.0).abs() < 1e-4));
    }

    #[test]
    fn cylinder_and_revolve_emit_smooth_unit_radial_normals() {
        let mut b = Builder::new(None);
        let paint = Paint::new("bark", [95, 75, 55]);
        b.cylinder([0.0, 0.0], 1.0, 0.0, 2.0, 8, &paint);
        b.revolve([5.0, 0.0], 1.0, 0.0, 2.0, &[[0.0, 0.0], [0.5, 1.0], [1.0, 0.0]], 8, &paint);
        b.tube([0.0, 5.0, 0.0], [0.0, 5.0, 2.0], 0.5, 8, &paint);
        let m = &b.finish()[0].mesh;
        assert!(m.normals.iter().all(|n| (n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.0).abs() < 1e-3));
        // first side triangle of the cylinder has distinct radial corner normals
        assert_ne!(m.normals[0], m.normals[1]);
    }

    #[test]
    fn extrude_emits_outward_normals_on_sides_and_caps() {
        let mut b = Builder::new(None);
        let paint = Paint::new("concrete", [180, 180, 180]);
        let prof = [[-1.0, 0.0], [1.0, 0.0], [1.0, 1.0], [-1.0, 1.0]];
        b.extrude([0.0, 0.0], [2.0, 0.0], &prof, &paint);
        let m = &b.finish()[0].mesh;
        let center = [1.0f32, 0.0, 0.5];
        for tri in m.positions.chunks_exact(3).zip(m.normals.chunks_exact(3)) {
            let (ps, ns) = tri;
            let mid = [(ps[0][0] + ps[1][0] + ps[2][0]) / 3.0, (ps[0][1] + ps[1][1] + ps[2][1]) / 3.0, (ps[0][2] + ps[1][2] + ps[2][2]) / 3.0];
            let out = [mid[0] - center[0], mid[1] - center[1], mid[2] - center[2]];
            let dot = out[0] * ns[0][0] + out[1] * ns[0][1] + out[2] * ns[0][2];
            assert!(dot > 0.0, "extrude face normal {:?} at {:?} points inward", ns[0], mid);
        }
    }
}
