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

#[derive(Default)]
pub struct Geo {
    pos: Vec<[f32; 3]>,
    norm: Vec<[f32; 3]>,
    idx: Vec<u32>,
}

impl Geo {
    pub fn is_empty(&self) -> bool {
        self.idx.is_empty()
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
        }
        self.idx.extend([base, base + 1, base + 2]);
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
    pub fn prism(&mut self, poly: &[MapVec2], y0: f32, y1: f32) {
        self.polygon(poly, y1);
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
            let c = to_bevy(*q, y);
            let (x, z) = (Vec3::X * h, Vec3::Z * h);
            self.quad(c - x - z, c + x - z, c + x + z, c - x + z, Vec3::Y);
        }
    }

    pub fn into_mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.norm)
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
