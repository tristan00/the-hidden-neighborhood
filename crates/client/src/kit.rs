use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::prelude::*;

use crate::geom::Geo;
use crate::surface::Surface;

pub struct Kit<'a> {
    pub g: &'a mut Geo,
    pub at: Vec3,
    pub q: Quat,
}

impl<'a> Kit<'a> {
    pub fn new(g: &'a mut Geo, at: Vec3, yaw: f32) -> Kit<'a> {
        Kit { g, at, q: Quat::from_rotation_y(yaw) }
    }

    pub fn p(&self, v: Vec3) -> Vec3 {
        self.at + self.q * v
    }

    pub fn yaw(&self) -> f32 {
        self.q.to_euler(EulerRot::YXZ).0
    }

    pub fn within(&mut self, at: Vec3, q: Quat, build: impl FnOnce(&mut Kit)) {
        let (at, q) = (self.p(at), self.q * q);
        build(&mut Kit { g: self.g, at, q });
    }

    pub fn frustum(&mut self, base: Vec3, rings: &[(f32, f32, f32)]) -> &mut Self {
        let levels: Vec<[Vec3; 4]> = rings.iter().map(|&(w, d, y)| [(-w, -d), (w, -d), (w, d), (-w, d)].map(|(x, z)| self.p(base + Vec3::new(x, y, z)))).collect();
        let mid = |r: &[Vec3; 4]| (r[0] + r[1] + r[2] + r[3]) * 0.25;
        for l in levels.windows(2) {
            let up = mid(&l[1]) - mid(&l[0]);
            for i in 0..4 {
                let j = (i + 1) % 4;
                let side = (l[0][i] + l[0][j] + l[1][i] + l[1][j]) * 0.25 - (mid(&l[0]) + mid(&l[1])) * 0.5;
                let face = (l[0][j] - l[0][i]).cross(l[1][i] - l[0][i]).normalize_or_zero();
                self.g.quad(l[0][i], l[0][j], l[1][j], l[1][i], if face.dot(side).abs() > 1e-4 { side } else { up });
            }
        }
        let (a, b) = (levels[0], levels[levels.len() - 1]);
        let up = mid(&b) - mid(&a);
        self.g.quad(a[0], a[1], a[2], a[3], -up);
        self.g.quad(b[0], b[1], b[2], b[3], up);
        self
    }

    pub fn paint(&mut self, c: Color, s: Surface, v: f32) -> &mut Self {
        self.g.paint(c, s, v);
        self
    }

    pub fn boxed(&mut self, c: Vec3, size: Vec3) -> &mut Self {
        self.turned(c, size, Quat::IDENTITY)
    }

    pub fn turned(&mut self, c: Vec3, size: Vec3, q: Quat) -> &mut Self {
        let bevel = (size.min_element() * 0.22).min(0.012);
        self.round(c, size, bevel, q)
    }

    pub fn slab(&mut self, c: Vec3, size: Vec3) -> &mut Self {
        self.slope(c, size, Quat::IDENTITY)
    }

    pub fn slope(&mut self, c: Vec3, size: Vec3, q: Quat) -> &mut Self {
        let h = size * 0.5;
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            let (u, v) = (Vec3::new(axis.y, axis.z, axis.x), Vec3::new(axis.z, axis.x, axis.y));
            for s in [-1.0f32, 1.0] {
                let p = |x: f32, y: f32| self.p(c + q * (h * (axis * s + u * x + v * y)));
                let [a, b, d, e] = [p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)];
                let out = self.q * (q * (axis * s));
                self.g.quad(a, b, d, e, out);
            }
        }
        self
    }

    pub fn round(&mut self, c: Vec3, size: Vec3, bevel: f32, q: Quat) -> &mut Self {
        let (h, i) = (size * 0.5, size * 0.5 - Vec3::splat(bevel));
        let axes = [Vec3::X, Vec3::Y, Vec3::Z];
        let mut ids = [[0u32; 3]; 8];
        for (k, id) in ids.iter_mut().enumerate() {
            let s = Vec3::new(if k & 1 == 0 { -1.0 } else { 1.0 }, if k & 2 == 0 { -1.0 } else { 1.0 }, if k & 4 == 0 { -1.0 } else { 1.0 });
            for a in 0..3 {
                let v = s * (i * (Vec3::ONE - axes[a]) + h * axes[a]);
                id[a] = self.g.point(self.p(c + q * v), self.q * (q * (axes[a] * s[a])));
            }
        }
        let g = &mut *self.g;
        for a in 0..3 {
            let (b, d) = (1 << ((a + 1) % 3), 1 << ((a + 2) % 3));
            for s in [0, 1 << a] {
                g.quad_ids([ids[s][a], ids[s | b][a], ids[s | b | d][a], ids[s | d][a]]);
            }
            for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let s = x * b + y * d;
                let (e, f) = ((a + 1) % 3, (a + 2) % 3);
                g.quad_ids([ids[s][e], ids[s | 1 << a][e], ids[s | 1 << a][f], ids[s][f]]);
            }
        }
        for id in ids {
            g.tri_ids(id);
        }
        self
    }

    pub fn rod(&mut self, a: Vec3, b: Vec3, r: f32) -> &mut Self {
        self.taper(a, b, r, r, 8)
    }

    pub fn taper(&mut self, a: Vec3, b: Vec3, r0: f32, r1: f32, sides: usize) -> &mut Self {
        let path = [(self.p(a), r0), (self.p(b), r1)];
        self.g.tube(&path, sides);
        self
    }

    pub fn tube(&mut self, pts: &[Vec3], r: f32, sides: usize) -> &mut Self {
        let path: Vec<(Vec3, f32)> = pts.iter().map(|v| (self.p(*v), r)).collect();
        self.g.tube(&path, sides);
        self
    }

    pub fn curve(&mut self, a: Vec3, b: Vec3, c: Vec3, r: f32) -> &mut Self {
        let pts: Vec<Vec3> = (0..=8).map(|i| { let t = i as f32 / 8.0; a * (1.0 - t) * (1.0 - t) + b * 2.0 * t * (1.0 - t) + c * t * t }).collect();
        self.tube(&pts, r, 8)
    }

    pub fn ring(&mut self, c: Vec3, r: f32, thick: f32, axis: Vec3) -> &mut Self {
        let (u, n) = (axis.any_orthonormal_vector(), 24);
        let v = axis.cross(u);
        let pts: Vec<Vec3> = (0..=n).map(|k| { let a = k as f32 / n as f32 * TAU; c + (u * a.cos() + v * a.sin()) * r }).collect();
        self.tube(&pts, thick, 6)
    }

    pub fn turn(&mut self, base: Vec3, axis: Vec3, rings: &[(f32, f32)], sides: usize) -> &mut Self {
        let turn = Quat::from_rotation_arc(Vec3::Y, axis.normalize());
        let mut normals = Vec::with_capacity(rings.len());
        let slope = |a: (f32, f32), b: (f32, f32)| Vec2::new(b.1 - a.1, a.0 - b.0).normalize_or(Vec2::X);
        for i in 0..rings.len() {
            let before = (i > 0).then(|| slope(rings[i - 1], rings[i]));
            let after = (i + 1 < rings.len()).then(|| slope(rings[i], rings[i + 1]));
            let (b, a) = (before.or(after).unwrap_or(Vec2::X), after.or(before).unwrap_or(Vec2::X));
            normals.push(if b.dot(a) > 0.75 { let m = (a + b).normalize_or(Vec2::X); (m, m) } else { (b, a) });
        }
        for i in 1..rings.len() {
            let ((r0, y0), (r1, y1)) = (rings[i - 1], rings[i]);
            if (r0 - r1).abs() < 1e-6 && (y0 - y1).abs() < 1e-6 {
                continue;
            }
            let (n0, n1) = (normals[i - 1].1, normals[i].0);
            let mut row = |r: f32, y: f32, n: Vec2, k: usize| {
                let (s, c) = (k as f32 / sides as f32 * TAU).sin_cos();
                let (p, d) = (base + turn * Vec3::new(c * r, y, s * r), turn * Vec3::new(c * n.x, n.y, s * n.x));
                let (p, d) = (self.p(p), self.q * d);
                self.g.point(p, d)
            };
            let lo: Vec<u32> = (0..sides).map(|k| row(r0, y0, n0, k)).collect();
            let hi: Vec<u32> = (0..sides).map(|k| row(r1, y1, n1, k)).collect();
            for k in 0..sides {
                let j = (k + 1) % sides;
                if r0 > 1e-5 {
                    self.g.tri_ids([lo[k], lo[j], hi[j]]);
                }
                if r1 > 1e-5 {
                    self.g.tri_ids([lo[k], hi[j], hi[k]]);
                }
            }
        }
        let last = rings.len() - 1;
        for (end, next, dir) in [(rings[0], rings[1], -1.0), (rings[last], rings[last - 1], 1.0)] {
            if end.0 > 1e-4 && (end.1 - next.1) * dir >= 0.0 {
                let c = self.p(base + turn * (Vec3::Y * end.1));
                let up = self.q * (turn * Vec3::Y * dir);
                let rim: Vec<Vec3> = (0..sides).map(|k| { let (s, co) = (k as f32 / sides as f32 * TAU).sin_cos(); self.p(base + turn * Vec3::new(co * end.0, end.1, s * end.0)) }).collect();
                for k in 0..sides {
                    self.g.tri(c, rim[k], rim[(k + 1) % sides], up);
                }
            }
        }
        self
    }

    pub fn extrude(&mut self, profile: &[(f32, f32)], x0: f32, x1: f32) -> &mut Self {
        let n = profile.len();
        let mid = profile.iter().fold(Vec2::ZERO, |a, b| a + Vec2::new(b.0, b.1)) / n as f32;
        let v = |x: f32, i: usize| Vec3::new(x, profile[i % n].1, profile[i % n].0);
        for i in 0..n {
            let (a, b) = (profile[i], profile[(i + 1) % n]);
            let out = Vec3::new(0.0, (a.1 + b.1) * 0.5 - mid.y, (a.0 + b.0) * 0.5 - mid.x);
            let (p0, p1, p2, p3) = (self.p(v(x0, i)), self.p(v(x1, i)), self.p(v(x1, i + 1)), self.p(v(x0, i + 1)));
            let out = self.q * out;
            self.g.quad(p0, p1, p2, p3, out);
        }
        for (x, dir) in [(x0, -(x1 - x0).signum()), (x1, (x1 - x0).signum())] {
            let out = self.q * (Vec3::X * dir);
            for i in 1..n - 1 {
                let (a, b, c) = (self.p(v(x, 0)), self.p(v(x, i)), self.p(v(x, i + 1)));
                self.g.tri(a, b, c, out);
            }
        }
        self
    }

    pub fn plate(&mut self, c: Vec3, pts: &[(f32, f32)], thick: f32) -> &mut Self {
        let n = pts.len();
        let v = |i: usize, z: f32| c + Vec3::new(pts[i % n].0, pts[i % n].1, z);
        for i in 0..n {
            for (z, out) in [(thick * 0.5, Vec3::Z), (-thick * 0.5, -Vec3::Z)] {
                let (a, b, d) = (self.p(c + Vec3::Z * z), self.p(v(i, z)), self.p(v(i + 1, z)));
                let out = self.q * out;
                self.g.tri(a, b, d, out);
            }
            let (a, b) = (v(i, 0.0), v(i + 1, 0.0));
            let out = self.q * ((a + b) * 0.5 - c);
            let (p0, p1, p2, p3) = (self.p(v(i, -thick * 0.5)), self.p(v(i + 1, -thick * 0.5)), self.p(v(i + 1, thick * 0.5)), self.p(v(i, thick * 0.5)));
            self.g.quad(p0, p1, p2, p3, out);
        }
        self
    }

    pub fn ball(&mut self, c: Vec3, r: Vec3) -> &mut Self {
        let p = self.p(c);
        self.g.blob_smooth(p, r, 8, 12);
        self
    }

    pub fn boxes(&mut self, items: &[(Vec3, Vec3)]) -> &mut Self {
        for &(c, s) in items {
            self.boxed(c, s);
        }
        self
    }

    pub fn pair_x(&mut self, x: f32, y: f32, z: f32, size: Vec3) -> &mut Self {
        self.boxed(Vec3::new(-x, y, z), size).boxed(Vec3::new(x, y, z), size)
    }

    pub fn sign_board(&mut self, c: Vec3, w: f32, h: f32, thick: f32) -> &mut Self {
        self.plate(c, &rounded(w, h, h.min(w) * 0.12), thick)
    }

    pub fn flanged_post(&mut self, at: Vec3, h: f32, post: Vec2, pad: Vec2, pad_h: f32) -> &mut Self {
        self.boxed(at + Vec3::Y * (h * 0.5), Vec3::new(post.x, h, post.y))
            .boxed(at + Vec3::Y * (pad_h * 0.5), Vec3::new(pad.x, pad_h, pad.y))
    }

    pub fn slat_run(&mut self, start: Vec3, step: Vec3, count: usize, size: Vec3, bevel: f32, q: Quat, mut paint: impl FnMut(&mut Self, usize)) -> &mut Self {
        for i in 0..count {
            paint(self, i);
            let c = start + step * i as f32;
            if bevel > 0.0 {
                self.round(c, size, bevel, q);
            } else {
                self.turned(c, size, q);
            }
        }
        self
    }

    #[allow(clippy::too_many_arguments)]
    pub fn louvered_cabinet(&mut self, w: f32, h: f32, d: f32, pad_h: f32, pad_over: f32, body: Color, pad: Color, vents: &[(f32, usize, f32, f32, f32)]) -> &mut Self {
        self.paint(pad, Surface::Concrete, 0.0)
            .boxed(Vec3::Y * (pad_h * 0.45), Vec3::new(w + pad_over, pad_h, d + pad_over))
            .paint(body, Surface::Paint, 0.5)
            .boxed(Vec3::Y * (h * 0.5 + pad_h * 0.6), Vec3::new(w, h, d));
        for &(y0, n, dy, vw, vd) in vents {
            for s in [-1.0f32, 1.0] {
                self.paint(crate::paint::shade(body, 0.52), Surface::Paint, 0.5)
                    .slat_run(Vec3::new(s * w * 0.25, y0, d * 0.5 + 0.018), Vec3::Y * dy, n, Vec3::new(vw, (dy.abs() * 0.4).max(0.012), vd), 0.0, Quat::IDENTITY, |_, _| {});
            }
        }
        self
    }

    pub fn dome_extrude(&mut self, cy: f32, rx: f32, ry: f32, steps: usize, x0: f32, x1: f32) -> &mut Self {
        let prof: Vec<(f32, f32)> = (0..=steps).map(|i| { let a = i as f32 / steps as f32 * PI; (a.cos() * rx, cy + a.sin() * ry) }).collect();
        self.extrude(&prof, x0, x1)
    }
}

pub fn polygon(n: usize, r: f32, start: f32) -> Vec<(f32, f32)> {
    (0..n).map(|k| { let a = start + k as f32 * TAU / n as f32; (a.cos() * r, a.sin() * r) }).collect()
}

pub fn rounded(w: f32, h: f32, r: f32) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    for (k, (sx, sy)) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0f32)].into_iter().enumerate() {
        for j in 0..=4 {
            let a = k as f32 * FRAC_PI_2 + j as f32 / 4.0 * FRAC_PI_2;
            out.push((sx * (w * 0.5 - r) + a.cos() * r, sy * (h * 0.5 - r) + a.sin() * r));
        }
    }
    out
}

pub fn arch(w: f32, h: f32, steps: usize) -> Vec<(f32, f32)> {
    let mut out = vec![(-w * 0.5, 0.0), (w * 0.5, 0.0)];
    out.extend((0..=steps).map(|i| { let a = i as f32 / steps as f32 * PI; (a.cos() * w * 0.5, h - w * 0.5 + a.sin() * w * 0.5) }));
    out
}
