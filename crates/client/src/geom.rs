//! Flat-shaded mesh building for map polygons, strips and prisms.
//! Sim coordinates (x east, y north) map to Bevy (x, height, -y); see `to_bevy`.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;

/// Sim map point + height -> Bevy world position.
pub fn to_bevy(p: MapVec2, y: f32) -> Vec3 {
    Vec3::new(p.x, y, -p.y)
}

/// Colour from 0-255 sRGB bytes.
pub fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

/// Flat-shaded triangle soup with a per-vertex colour. Everything static in the world is
/// built into a few of these and merged, so one material draws thousands of objects.
pub struct Geo {
    pos: Vec<[f32; 3]>,
    norm: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    idx: Vec<u32>,
    cur: [f32; 4],
}

impl Default for Geo {
    fn default() -> Self {
        Geo { pos: vec![], norm: vec![], col: vec![], idx: vec![], cur: [1.0; 4] }
    }
}

impl Geo {
    pub fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }

    /// Axis-aligned bounds of every vertex, or `None` when empty.
    #[cfg(test)]
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut it = self.pos.iter().map(|p| Vec3::from(*p));
        let first = it.next()?;
        Some(it.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))))
    }

    /// Test helper: the height of the highest upward-facing surface (normal.y above 0.3) over the point
    /// `(x, z)` among triangles of at least `min_area` square metres, which leaves out blades, litter and
    /// other decoration. This is "the rendered surface" a foot sees.
    #[cfg(test)]
    pub fn top_at(&self, x: f32, z: f32, min_area: f32, max_y: f32) -> Option<f32> {
        let mut best: Option<f32> = None;
        for t in self.idx.chunks(3) {
            let v = |i: u32| Vec3::from(self.pos[i as usize]);
            let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
            let n = (b - a).cross(c - a);
            let area = n.length() * 0.5;
            if area < min_area || n.y / n.length() < 0.3 {
                continue;
            }
            // Barycentric test in the xz plane.
            let d = (b.z - c.z) * (a.x - c.x) + (c.x - b.x) * (a.z - c.z);
            if d.abs() < 1e-9 {
                continue;
            }
            let l1 = ((b.z - c.z) * (x - c.x) + (c.x - b.x) * (z - c.z)) / d;
            let l2 = ((c.z - a.z) * (x - c.x) + (a.x - c.x) * (z - c.z)) / d;
            let l3 = 1.0 - l1 - l2;
            if l1 >= -1e-6 && l2 >= -1e-6 && l3 >= -1e-6 {
                let y = l1 * a.y + l2 * b.y + l3 * c.y;
                if y > max_y {
                    continue; // overhead (an eave, say), not the floor
                }
                best = Some(best.map_or(y, |m: f32| m.max(y)));
            }
        }
        best
    }
    pub fn triangles(&self) -> usize {
        self.idx.len() / 3
    }

    /// Add all of `other`'s triangles, moved and turned by `t` (normals turned, not scaled).
    pub fn append_transformed(&mut self, other: &Geo, t: &Transform) {
        let base = self.pos.len() as u32;
        for (p, n) in other.pos.iter().zip(&other.norm) {
            self.pos.push(t.transform_point(Vec3::from(*p)).to_array());
            self.norm.push((t.rotation * Vec3::from(*n)).to_array());
        }
        self.col.extend_from_slice(&other.col);
        self.idx.extend(other.idx.iter().map(|i| i + base));
    }

    /// Colour for everything added from now on.
    pub fn colour(&mut self, c: Color) -> &mut Self {
        self.cur = c.to_linear().to_f32_array();
        self
    }

    /// An oriented box: `size.x` runs along the direction `yaw` (about +Y, as `Quat::from_rotation_y`).
    pub fn cuboid(&mut self, centre: Vec3, size: Vec3, yaw: f32) {
        let rot = Quat::from_rotation_y(yaw);
        let h = size * 0.5;
        let p = |sx: f32, sy: f32, sz: f32| centre + rot * Vec3::new(h.x * sx, h.y * sy, h.z * sz);
        let faces: [([f32; 3], [f32; 3], [f32; 3], [f32; 3]); 6] = [
            ([-1., -1., 1.], [1., -1., 1.], [1., 1., 1.], [-1., 1., 1.]),
            ([1., -1., -1.], [-1., -1., -1.], [-1., 1., -1.], [1., 1., -1.]),
            ([1., -1., 1.], [1., -1., -1.], [1., 1., -1.], [1., 1., 1.]),
            ([-1., -1., -1.], [-1., -1., 1.], [-1., 1., 1.], [-1., 1., -1.]),
            ([-1., 1., 1.], [1., 1., 1.], [1., 1., -1.], [-1., 1., -1.]),
            ([-1., -1., -1.], [1., -1., -1.], [1., -1., 1.], [-1., -1., 1.]),
        ];
        for (a, b, c, d) in faces {
            let (a, b, c, d) = (p(a[0], a[1], a[2]), p(b[0], b[1], b[2]), p(c[0], c[1], c[2]), p(d[0], d[1], d[2]));
            let mid = (a + b + c + d) * 0.25;
            self.quad(a, b, c, d, mid - centre);
        }
    }

    /// A solid of revolution about +Y: `rings` are `(radius, y)` from the bottom up. A ring of
    /// radius 0 closes the end to a point; the open ends are capped flat.
    pub fn lathe(&mut self, base: Vec3, rings: &[(f32, f32)], sides: usize) {
        let ring = |r: f32, y: f32, i: usize| {
            let a = i as f32 / sides as f32 * std::f32::consts::TAU;
            base + Vec3::new(a.cos() * r, y, a.sin() * r)
        };
        for w in rings.windows(2) {
            let ((r0, y0), (r1, y1)) = (w[0], w[1]);
            for i in 0..sides {
                let (a0, a1) = (ring(r0, y0, i), ring(r0, y0, i + 1));
                let (b0, b1) = (ring(r1, y1, i), ring(r1, y1, i + 1));
                let out = (a0 + a1 + b0 + b1) * 0.25 - (base + Vec3::new(0.0, (y0 + y1) * 0.5, 0.0));
                if r1 <= 1e-5 {
                    self.tri(a0, a1, b0, out);
                } else if r0 <= 1e-5 {
                    self.tri(a0, b0, b1, out);
                } else {
                    self.quad(a0, a1, b1, b0, out);
                }
            }
        }
        for (end, dir) in [(rings.first(), -Vec3::Y), (rings.last(), Vec3::Y)] {
            if let Some(&(r, y)) = end {
                if r > 1e-5 {
                    for i in 0..sides {
                        self.tri(base + Vec3::Y * y, ring(r, y, i), ring(r, y, i + 1), dir);
                    }
                }
            }
        }
    }

    /// A chunky low-poly ellipsoid.
    pub fn blob(&mut self, centre: Vec3, radii: Vec3, sides: usize) {
        let rings = [(0.0, -1.0), (0.72, -0.7), (1.0, 0.0), (0.72, 0.7), (0.0, 1.0)];
        let mut g = Geo { cur: self.cur, ..default() };
        let rr: Vec<(f32, f32)> = rings.iter().map(|&(r, y)| (r, y)).collect();
        g.lathe(Vec3::ZERO, &rr, sides);
        // Squash the unit sphere into the ellipsoid (radii.x for x, radii.z for z); normals are
        // recomputed per face, so flat shading stays correct.
        for tri in g.idx.chunks(3) {
            let v = |i: u32| {
                let q = Vec3::from(g.pos[i as usize]);
                centre + Vec3::new(q.x * radii.x, q.y * radii.y, q.z * radii.z)
            };
            let (a, b, c) = (v(tri[0]), v(tri[1]), v(tri[2]));
            let out = (a + b + c) / 3.0 - centre;
            self.tri(a, b, c, out);
        }
    }

    /// A smooth-shaded ellipsoid: a UV sphere whose vertex normals follow the surface, so the toon ramp bands
    /// across it softly and the silhouette reads as round, not faceted. Used for animals.
    pub fn blob_smooth(&mut self, centre: Vec3, radii: Vec3, rings: usize, sides: usize) {
        let base = self.pos.len() as u32;
        let inv = Vec3::new(1.0 / radii.x.max(1e-5), 1.0 / radii.y.max(1e-5), 1.0 / radii.z.max(1e-5));
        for r in 0..=rings {
            let phi = r as f32 / rings as f32 * std::f32::consts::PI;
            for s in 0..sides {
                let th = s as f32 / sides as f32 * std::f32::consts::TAU;
                let u = Vec3::new(phi.sin() * th.cos(), phi.cos(), phi.sin() * th.sin());
                self.pos.push((centre + u * radii).to_array());
                self.norm.push((u * inv).normalize_or_zero().to_array());
                self.col.push(self.cur);
            }
        }
        for r in 0..rings {
            for s in 0..sides {
                let s1 = (s + 1) % sides;
                let at = |r: usize, s: usize| base + (r * sides + s) as u32;
                let (a, b, c, d) = (at(r, s), at(r, s1), at(r + 1, s1), at(r + 1, s));
                // Counter-clockwise seen from outside: ring r is above ring r + 1.
                for t in [[a, c, b], [a, d, c]] {
                    let (p0, p1, p2) = (Vec3::from(self.pos[t[0] as usize]), Vec3::from(self.pos[t[1] as usize]), Vec3::from(self.pos[t[2] as usize]));
                    if (p1 - p0).cross(p2 - p0).length_squared() < 1e-14 {
                        continue;
                    }
                    let out = (p0 + p1 + p2) / 3.0 - centre;
                    if (p1 - p0).cross(p2 - p0).dot(out) >= 0.0 {
                        self.idx.extend(t);
                    } else {
                        self.idx.extend([t[0], t[2], t[1]]);
                    }
                }
            }
        }
    }

    /// A cone/frustum along local `-Z` (tip forward) used for snouts, beaks and ears:
    /// base radius `r0` at `from`, tip radius `r1` at `from + dir * len`.
    pub fn taper(&mut self, from: Vec3, dir: Vec3, len: f32, r0: f32, r1: f32, sides: usize) {
        let dir = dir.normalize_or_zero();
        let up = if dir.y.abs() > 0.95 { Vec3::X } else { Vec3::Y };
        let (u, v) = (dir.cross(up).normalize(), dir.cross(dir.cross(up)).normalize());
        let ring = |r: f32, d: f32, i: usize| {
            let a = i as f32 / sides as f32 * std::f32::consts::TAU;
            from + dir * d + (u * a.cos() + v * a.sin()) * r
        };
        for i in 0..sides {
            let (a0, a1, b0, b1) = (ring(r0, 0.0, i), ring(r0, 0.0, i + 1), ring(r1, len, i), ring(r1, len, i + 1));
            let out = (a0 + a1 + b0 + b1) * 0.25 - (from + dir * len * 0.5);
            if r1 <= 1e-5 {
                self.tri(a0, a1, b0, out);
            } else {
                self.quad(a0, a1, b1, b0, out);
            }
            self.tri(from, a0, a1, -dir);
            if r1 > 1e-5 {
                self.tri(from + dir * len, b0, b1, dir);
            }
        }
    }

    /// Triangle wound so that it faces `facing` (any vector on the visible side).
    pub fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, facing: Vec3) {
        let mut n = (b - a).cross(c - a);
        let (b, c) = if n.dot(facing) < 0.0 {
            n = -n;
            (c, b)
        } else {
            (b, c)
        };
        let n = n.normalize_or_zero();
        let base = self.pos.len() as u32;
        for v in [a, b, c] {
            self.pos.push(v.to_array());
            self.norm.push(n.to_array());
            self.col.push(self.cur);
        }
        self.idx.extend([base, base + 1, base + 2]);
    }

    /// An upward triangle whose three corners carry their own colours (light pools fade to nothing).
    pub fn tri_graded(&mut self, v: [(Vec3, Color); 3]) {
        let before = self.pos.len();
        self.tri(v[0].0, v[1].0, v[2].0, Vec3::Y);
        // `tri` may swap b and c to face up; colour each vertex by its position.
        for i in before..self.pos.len() {
            let p = Vec3::from(self.pos[i]);
            if let Some((_, c)) = v.iter().find(|(q, _)| q.distance_squared(p) < 1e-8) {
                self.col[i] = c.to_linear().to_f32_array();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn quad_graded(&mut self, a: Vec3, ca: Color, b: Vec3, cb: Color, c: Vec3, cc: Color, d: Vec3, cd: Color) {
        self.tri_graded([(a, ca), (b, cb), (c, cc)]);
        self.tri_graded([(a, ca), (c, cc), (d, cd)]);
    }

    pub fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, facing: Vec3) {
        self.tri(a, b, c, facing);
        self.tri(a, c, d, facing);
    }

    /// A horizontal polygon at height `y`, facing up (ear clipping; handles concave outlines).
    pub fn polygon(&mut self, poly: &[MapVec2], y: f32) {
        for [a, b, c] in triangulate(poly) {
            self.tri(to_bevy(a, y), to_bevy(b, y), to_bevy(c, y), Vec3::Y);
        }
    }

    /// Walls from `y0` up to a flat roof at `y1`.
    #[allow(dead_code)]
    pub fn prism(&mut self, poly: &[MapVec2], y0: f32, y1: f32) {
        self.polygon(poly, y1);
        self.walls(poly, y0, y1);
    }

    /// Outward-facing wall quads only (no roof).
    pub fn walls(&mut self, poly: &[MapVec2], y0: f32, y1: f32) {
        let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            // Outward normal in sim coords for a CCW polygon is (dy, -dx);
            // sim (ox, oy) -> bevy (ox, 0, -oy).
            let out = Vec3::new(dy * s, 0.0, dx * s);
            self.quad(to_bevy(a, y0), to_bevy(b, y0), to_bevy(b, y1), to_bevy(a, y1), out);
        }
    }

    /// A flat ribbon of `width` along a polyline at height `y`.
    pub fn strip(&mut self, pts: &[MapVec2], width: f32, y: f32) {
        let h = width * 0.5;
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-4 {
                continue;
            }
            let (nx, ny) = (-dy / len * h, dx / len * h);
            let p = |q: MapVec2, s: f32| to_bevy(MapVec2::new(q.x + nx * s, q.y + ny * s), y);
            self.quad(p(a, 1.0), p(b, 1.0), p(b, -1.0), p(a, -1.0), Vec3::Y);
        }
        // A small square at each interior vertex hides gaps at bends.
        for q in pts.iter().skip(1).take(pts.len().saturating_sub(2)) {
            self.joint(*q, width, y);
        }
    }

    /// A square of side `width` centred on `q`, to hide the gap where two strips meet at a bend.
    pub fn joint(&mut self, q: MapVec2, width: f32, y: f32) {
        let c = to_bevy(q, y);
        let (x, z) = (Vec3::X * width * 0.5, Vec3::Z * width * 0.5);
        self.quad(c - x - z, c + x - z, c + x + z, c - x + z, Vec3::Y);
    }

    pub fn into_mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.norm)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.col)
            .with_inserted_indices(Indices::U32(self.idx))
    }
}

pub fn signed_area(poly: &[MapVec2]) -> f32 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        a += p.x * q.y - q.x * p.y;
    }
    a * 0.5
}

fn cross(o: MapVec2, a: MapVec2, b: MapVec2) -> f32 {
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
}

fn in_tri(p: MapVec2, a: MapVec2, b: MapVec2, c: MapVec2) -> bool {
    cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
}

/// Ear-clipping triangulation of a simple polygon (either winding).
pub fn triangulate(poly: &[MapVec2]) -> Vec<[MapVec2; 3]> {
    let mut v: Vec<MapVec2> = poly.to_vec();
    if signed_area(&v) < 0.0 {
        v.reverse();
    }
    let mut out = Vec::new();
    while v.len() > 3 {
        let n = v.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
            cross(a, b, c) > 1e-6 && !v.iter().any(|&p| p != a && p != b && p != c && in_tri(p, a, b, c))
        });
        match ear {
            Some(i) => {
                out.push([v[(i + n - 1) % n], v[i], v[(i + 1) % n]]);
                v.remove(i);
            }
            None => break, // degenerate outline: fall through to a fan
        }
    }
    if v.len() >= 3 {
        for i in 1..v.len() - 1 {
            out.push([v[0], v[i], v[i + 1]]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangulates_concave_l_shape() {
        let l = [
            MapVec2::new(0.0, 0.0),
            MapVec2::new(4.0, 0.0),
            MapVec2::new(4.0, 2.0),
            MapVec2::new(2.0, 2.0),
            MapVec2::new(2.0, 4.0),
            MapVec2::new(0.0, 4.0),
        ];
        let tris = triangulate(&l);
        assert_eq!(tris.len(), 4);
        let area: f32 = tris.iter().map(|t| cross(t[0], t[1], t[2]).abs() * 0.5).sum();
        assert!((area - 12.0).abs() < 1e-4);
        let mut rev = l;
        rev.reverse();
        assert_eq!(triangulate(&rev).len(), 4);
    }
}
