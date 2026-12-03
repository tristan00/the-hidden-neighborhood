
use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;

pub fn to_bevy(p: MapVec2, y: f32) -> Vec3 {
    Vec3::new(p.x, y, -p.y)
}

pub fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

pub struct Geo {
    pos: Vec<[f32; 3]>,
    norm: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    uv: Vec<[f32; 2]>,
    idx: Vec<u32>,
    pub cur: [f32; 4],
    pub cur_uv: [f32; 2],
}

impl Default for Geo {
    fn default() -> Self {
        Geo { pos: vec![], norm: vec![], col: vec![], uv: vec![], idx: vec![], cur: [1.0; 4], cur_uv: [0.0; 2] }
    }
}

impl Geo {
    pub fn mark(&self) -> usize {
        self.pos.len()
    }

    pub fn tris_since(&self, start: usize) -> Vec<([Vec3; 3], u8)> {
        let own = |t: &&[u32]| t[0] as usize >= start;
        self.idx.chunks_exact(3).rev().take_while(own).map(|t| ([0, 1, 2].map(|k| Vec3::from(self.pos[t[k] as usize])), self.uv[t[0] as usize][0] as u8)).collect()
    }

    pub fn vertex(&mut self, p: Vec3, n: Vec3, linear: Vec3) -> u32 {
        self.pos.push(p.to_array());
        self.norm.push(n.to_array());
        self.col.push([linear.x, linear.y, linear.z, 1.0]);
        self.uv.push([0.0; 2]);
        self.pos.len() as u32 - 1
    }

    pub fn face(&mut self, f: [u32; 3]) {
        self.idx.extend(f);
    }

    pub fn tint_from(&mut self, start: usize, shade: impl Fn(Vec3) -> f32) {
        for (c, p) in self.col[start..].iter_mut().zip(&self.pos[start..]) {
            let k = shade(Vec3::from(*p));
            c[..3].iter_mut().for_each(|v| *v *= k);
        }
    }

    pub fn translate_from(&mut self, start: usize, height: f32) {
        for p in &mut self.pos[start..] { p[1] += height; }
    }

    pub fn drape_from(&mut self, start: usize, map: &sim::map::MapData) {
        let Some(t) = &map.terrain else { return };
        type V = ([f32; 3], [f32; 4], [f32; 2]);
        fn clip(v: &[V], distance: impl Fn([f32; 3]) -> f32) -> Vec<V> {
            let mut out = Vec::new();
            for i in 0..v.len() {
                let (a, b) = (v[i], v[(i + 1) % v.len()]);
                let (da, db) = (distance(a.0), distance(b.0));
                if da >= -1e-5 { out.push(a); }
                if (da >= 0.0) != (db >= 0.0) {
                    let f = da / (da - db);
                    out.push((std::array::from_fn(|k| a.0[k] + f * (b.0[k] - a.0[k])), std::array::from_fn(|k| a.1[k] + f * (b.1[k] - a.1[k])), std::array::from_fn(|k| a.2[k] + f * (b.2[k] - a.2[k]))));
                }
            }
            out
        }
        let first = self.idx.iter().rposition(|&i| (i as usize) < start).map_or(0, |i| i + 1);
        let triangles: Vec<[V; 3]> = self.idx[first..].as_chunks::<3>().0.iter().map(|t| {
            [t[0], t[1], t[2]].map(|i| { let i = i as usize; (self.pos[i], self.col[i], self.uv[i]) })
        }).collect();
        self.pos.truncate(start);
        self.norm.truncate(start);
        self.col.truncate(start);
        self.uv.truncate(start);
        self.idx.truncate(first);
        let cell = |v: f32, origin: f32, n: u32| (((v - origin) / t.spacing_m).floor() as i32).clamp(-1, n as i32 - 1);
        for v in triangles {
            let (minx, maxx) = (v.iter().map(|v| v.0[0]).fold(f32::INFINITY, f32::min), v.iter().map(|v| v.0[0]).fold(f32::NEG_INFINITY, f32::max));
            let (miny, maxy) = (v.iter().map(|v| -v.0[2]).fold(f32::INFINITY, f32::min), v.iter().map(|v| -v.0[2]).fold(f32::NEG_INFINITY, f32::max));
            for y in cell(miny, t.origin.y, t.height)..=cell(maxy, t.origin.y, t.height) {
                for x in cell(minx, t.origin.x, t.width)..=cell(maxx, t.origin.x, t.width) {
                    let x0 = if x < 0 { minx } else { t.origin.x + x as f32 * t.spacing_m };
                    let y0 = if y < 0 { miny } else { t.origin.y + y as f32 * t.spacing_m };
                    let x1 = if x >= t.width as i32 - 1 { maxx } else { t.origin.x + (x + 1) as f32 * t.spacing_m };
                    let y1 = if y >= t.height as i32 - 1 { maxy } else { t.origin.y + (y + 1) as f32 * t.spacing_m };
                    let q = clip(&clip(&clip(&clip(&v, |p| p[0] - x0), |p| x1 - p[0]), |p| -p[2] - y0), |p| y1 + p[2]);
                    for sign in [1.0_f32, -1.0] {
                        let part = if x < 0 || y < 0 || x >= t.width as i32 - 1 || y >= t.height as i32 - 1 {
                            if sign < 0.0 { continue } q.clone()
                        } else { clip(&q, |p| sign * (t.spacing_m - (p[0] - x0) - (-p[2] - y0))) };
                        for i in 1..part.len().saturating_sub(1) {
                            let vertices = [part[0], part[i], part[i + 1]];
                            let p = vertices.map(|(p, _, _)| Vec3::new(p[0], p[1] + map.ground_height(MapVec2::new(p[0], -p[2])), p[2]));
                            let n = (p[1] - p[0]).cross(p[2] - p[0]);
                            if n.length_squared() < 1e-14 { continue }
                            let n = n.normalize().to_array();
                            let base = self.pos.len() as u32;
                            for j in 0..3 {
                                self.pos.push(p[j].to_array()); self.norm.push(n); self.col.push(vertices[j].1); self.uv.push(vertices[j].2);
                            }
                            self.idx.extend([base, base + 1, base + 2]);
                        }
                    }
                }
            }
        }
    }

    pub fn faces(&self) -> impl Iterator<Item = ([Vec3; 3], [f32; 4], f32)> + '_ {
        self.idx.chunks_exact(3).map(|t| (std::array::from_fn(|k| Vec3::from(self.pos[t[k] as usize])), self.col[t[0] as usize], self.uv[t[0] as usize][0]))
    }

    pub fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }

    pub fn triangles(&self) -> usize {
        self.idx.len() / 3
    }

    pub fn append_transformed(&mut self, other: &Geo, t: &Transform) {
        let base = self.pos.len() as u32;
        for (p, n) in other.pos.iter().zip(&other.norm) {
            self.pos.push(t.transform_point(Vec3::from(*p)).to_array());
            self.norm.push((t.rotation * Vec3::from(*n)).to_array());
        }
        self.col.extend_from_slice(&other.col);
        self.uv.extend_from_slice(&other.uv);
        self.idx.extend(other.idx.iter().map(|i| i + base));
    }

    pub fn colour(&mut self, c: Color) -> &mut Self {
        self.cur = c.to_linear().to_f32_array();
        self.cur_uv = [0.0; 2];
        self
    }

    pub fn paint(&mut self, c: Color, s: crate::surface::Surface, variant: f32) -> &mut Self {
        self.cur = c.to_linear().to_f32_array();
        self.cur_uv = [s as u8 as f32, variant.clamp(0.0, 0.999)];
        self
    }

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

    pub fn blob(&mut self, centre: Vec3, radii: Vec3, sides: usize) {
        let rings = [(0.0, -1.0), (0.72, -0.7), (1.0, 0.0), (0.72, 0.7), (0.0, 1.0)];
        let mut g = Geo { cur: self.cur, ..default() };
        let rr: Vec<(f32, f32)> = rings.iter().map(|&(r, y)| (r, y)).collect();
        g.lathe(Vec3::ZERO, &rr, sides);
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
                self.uv.push(self.cur_uv);
            }
        }
        for r in 0..rings {
            for s in 0..sides {
                let s1 = (s + 1) % sides;
                let at = |r: usize, s: usize| base + (r * sides + s) as u32;
                let (a, b, c, d) = (at(r, s), at(r, s1), at(r + 1, s1), at(r + 1, s));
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

    pub fn point(&mut self, p: Vec3, n: Vec3) -> u32 {
        self.pos.push(p.to_array());
        self.norm.push(n.to_array());
        self.col.push(self.cur);
        self.uv.push(self.cur_uv);
        self.pos.len() as u32 - 1
    }

    pub fn tri_ids(&mut self, [a, b, c]: [u32; 3]) {
        let p = |i: u32| Vec3::from(self.pos[i as usize]);
        let n = |i: u32| Vec3::from(self.norm[i as usize]);
        let face = (p(b) - p(a)).cross(p(c) - p(a));
        if face.length_squared() > 1e-16 {
            self.idx.extend(if face.dot(n(a) + n(b) + n(c)) >= 0.0 { [a, b, c] } else { [a, c, b] });
        }
    }

    pub fn quad_ids(&mut self, [a, b, c, d]: [u32; 4]) {
        self.tri_ids([a, b, c]);
        self.tri_ids([a, c, d]);
    }

    pub fn tube(&mut self, path: &[(Vec3, f32)], sides: usize) {
        let m = path.len();
        let mut x = Vec3::ZERO;
        let base = self.pos.len() as u32;
        for i in 0..m {
            let t = (path[(i + 1).min(m - 1)].0 - path[i.saturating_sub(1)].0).normalize_or(Vec3::Y);
            x = if i == 0 { t.any_orthonormal_vector() } else { (x - t * x.dot(t)).normalize_or(t.any_orthonormal_vector()) };
            let y = t.cross(x);
            for k in 0..sides {
                let (s, c) = (k as f32 / sides as f32 * std::f32::consts::TAU).sin_cos();
                let n = x * c + y * s;
                self.pos.push((path[i].0 + n * path[i].1).to_array());
                self.norm.push(n.to_array());
                self.col.push(self.cur);
                self.uv.push(self.cur_uv);
            }
        }
        let s = sides as u32;
        for i in 0..m as u32 - 1 {
            for k in 0..s {
                let (a, b) = (base + i * s + k, base + i * s + (k + 1) % s);
                self.idx.extend([a, b, b + s, a, b + s, a + s]);
            }
        }
        for (i, out) in [(0, path[0].0 - path[1].0), (m - 1, path[m - 1].0 - path[m - 2].0)] {
            if path[i].1 > 0.004 {
                let ring: Vec<Vec3> = (0..sides).map(|k| Vec3::from(self.pos[base as usize + i * sides + k])).collect();
                for k in 1..sides - 1 {
                    self.tri(ring[0], ring[k], ring[k + 1], out);
                }
            }
        }
    }

    pub fn beam(&mut self, a: Vec3, b: Vec3, wide: f32, tall: f32) {
        let d = (b - a).normalize_or(Vec3::X);
        let x = d.cross(Vec3::Y).normalize_or(Vec3::Z) * wide * 0.5;
        let y = x.cross(d).normalize_or(Vec3::Y) * tall * 0.5;
        let y = if y.y < 0.0 { -y } else { y };
        for (p, q) in [(x, y), (-x, y), (y, x), (-y, x)] {
            self.quad(a + p + q, b + p + q, b + p - q, a + p - q, p);
        }
        for (c, out) in [(a, -d), (b, d)] {
            self.quad(c + x + y, c + x - y, c - x - y, c - x + y, out);
        }
    }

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
            self.uv.push(self.cur_uv);
        }
        self.idx.extend([base, base + 1, base + 2]);
    }

    pub fn level_tri(&mut self, [a, b, c]: [Vec3; 3]) {
        let before = self.norm.len();
        self.tri(a, b, c, Vec3::Y);
        self.norm[before..].fill(Vec3::Y.to_array());
    }

    pub fn tri_graded(&mut self, v: [(Vec3, Color); 3]) {
        let before = self.pos.len();
        self.tri(v[0].0, v[1].0, v[2].0, Vec3::Y);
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

    pub fn polygon(&mut self, poly: &[MapVec2], y: f32) {
        for [a, b, c] in triangulate(poly) {
            self.tri(to_bevy(a, y), to_bevy(b, y), to_bevy(c, y), Vec3::Y);
        }
    }

    pub fn prism(&mut self, poly: &[MapVec2], y0: f32, y1: f32) {
        self.polygon(poly, y1);
        self.walls(poly, y0, y1);
    }

    pub fn walls(&mut self, poly: &[MapVec2], y0: f32, y1: f32) {
        let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let out = Vec3::new(dy * s, 0.0, dx * s);
            self.quad(to_bevy(a, y0), to_bevy(b, y0), to_bevy(b, y1), to_bevy(a, y1), out);
        }
    }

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
        for q in pts.iter().skip(1).take(pts.len().saturating_sub(2)) {
            self.joint(*q, width, y);
        }
    }

    pub fn joint(&mut self, q: MapVec2, width: f32, y: f32) {
        let c = to_bevy(q, y);
        let n = ((width * 2.0).ceil() as usize).clamp(8, 32);
        let at = |k: usize| { let a = k as f32 / n as f32 * std::f32::consts::TAU; c + Vec3::new(a.cos(), 0.0, a.sin()) * width * 0.5 };
        for k in 0..n {
            self.tri(c, at(k), at(k + 1), Vec3::Y);
        }
    }

    pub fn loft(&mut self, rings: &[Ring], sides: usize, up_ref: Vec3, colour: &dyn Fn(f32, f32) -> Color) {
        let m = rings.len();
        if m < 2 || sides < 3 {
            return;
        }
        let mut along = vec![0.0f32; m];
        for i in 1..m {
            along[i] = along[i - 1] + rings[i].c.distance(rings[i - 1].c);
        }
        let total = along[m - 1].max(1e-6);
        let frame = |i: usize| {
            let t = (rings[(i + 1).min(m - 1)].c - rings[i.saturating_sub(1)].c).normalize_or(Vec3::NEG_Z);
            let mut x = t.cross(up_ref);
            if x.length_squared() < 1e-8 {
                x = t.cross(Vec3::X);
            }
            let x = x.normalize();
            (t, x, x.cross(t).normalize())
        };
        let at = |r: &Ring, a: f32| {
            let (c, s) = (a.cos(), a.sin());
            let e = 2.0 / r.n;
            (r.rx * c.signum() * c.abs().powf(e), r.ry * s.signum() * s.abs().powf(e))
        };
        let reach = |r: &Ring, a: f32| {
            let (x, y) = at(r, a);
            (x * x + y * y).sqrt()
        };
        let base = self.pos.len() as u32;
        let mut frames = Vec::with_capacity(m);
        for i in 0..m {
            let (t, x, u) = frame(i);
            frames.push((t, x, u));
            let r = &rings[i];
            let (ip, inx) = (i.saturating_sub(1), (i + 1).min(m - 1));
            let span = rings[inx].c.distance(rings[ip].c).max(1e-5);
            for j in 0..sides {
                let a = j as f32 / sides as f32 * std::f32::consts::TAU;
                let (px, py) = at(r, a);
                let (rx, ry) = (r.rx.max(1e-5), r.ry.max(1e-5));
                let gx = (px / rx).abs().powf(r.n - 1.0) * px.signum() / rx;
                let gy = (py / ry).abs().powf(r.n - 1.0) * py.signum() / ry;
                let mut n = (x * gx + u * gy).normalize_or(x);
                let slope = (reach(&rings[inx], a) - reach(&rings[ip], a)) / span;
                n = (n - t * slope).normalize_or(n);
                self.pos.push((r.c + x * px + u * py).to_array());
                self.norm.push(n.to_array());
                self.col.push(colour(along[i] / total, a).to_linear().to_f32_array());
                self.uv.push(self.cur_uv);
            }
        }
        let s = sides as u32;
        for i in 0..(m - 1) as u32 {
            for j in 0..s {
                let a = base + i * s + j;
                let b = base + i * s + (j + 1) % s;
                let (c, d) = (a + s, b + s);
                self.idx.extend([a, c, b, b, c, d]);
            }
        }
        for (end, sign) in [(0usize, -1.0f32), (m - 1, 1.0)] {
            let r = &rings[end];
            if r.rx < 1e-3 && r.ry < 1e-3 {
                continue;
            }
            let (t, _, _) = frames[end];
            let n = t * sign;
            let centre = self.pos.len() as u32;
            self.pos.push(r.c.to_array());
            self.norm.push(n.to_array());
            self.col.push(colour(if end == 0 { 0.0 } else { 1.0 }, 0.0).to_linear().to_f32_array());
            self.uv.push(self.cur_uv);
            let ring0 = base + end as u32 * s;
            for j in 0..s {
                let (a, b) = (ring0 + j, ring0 + (j + 1) % s);
                if sign > 0.0 {
                    self.idx.extend([centre, a, b]);
                } else {
                    self.idx.extend([centre, b, a]);
                }
            }
        }
    }

    pub fn into_mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.norm)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.col)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
            .with_inserted_indices(Indices::U32(self.idx))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ring {
    pub c: Vec3,
    pub rx: f32,
    pub ry: f32,
    pub n: f32,
}

impl Ring {
    pub fn boxy(c: Vec3, rx: f32, ry: f32, n: f32) -> Ring {
        Ring { c, rx, ry, n }
    }
}

pub use sim::map::signed_area;

pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn unit(h: u32) -> f32 {
    (h % 1000) as f32 / 1000.0
}

pub fn pick<T: Copy>(items: &[T], h: u32) -> T {
    items[h as usize % items.len()]
}

pub fn lerp2(a: MapVec2, b: MapVec2, t: f32) -> MapVec2 {
    a.lerp(b, t)
}

pub fn wall_spans(d0: f32, d1: f32, y0: f32, y1: f32, cuts: &[[f32; 4]], mut emit: impl FnMut(f32, f32, f32, f32)) {
    let active: Vec<[f32; 4]> = cuts.iter().copied().filter(|c| c[1] > d0 && c[0] < d1 && c[3] > y0 && c[2] < y1).collect();
    let mut xs: Vec<f32> = [d0, d1].into_iter().chain(active.iter().flat_map(|c| [c[0], c[1]])).filter(|x| *x >= d0 && *x <= d1).collect();
    xs.sort_by(f32::total_cmp);
    for w in xs.windows(2) {
        if w[1] - w[0] < 1e-4 { continue; }
        let mid = (w[0] + w[1]) * 0.5;
        let mut holes: Vec<(f32, f32)> = active.iter().filter(|c| c[0] < mid && c[1] > mid).map(|c| (c[2].max(y0), c[3].min(y1))).collect();
        holes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut y = y0;
        for (lo, hi) in holes.into_iter().chain([(y1, y1)]) {
            if lo - y > 1e-4 { emit(w[0], w[1], y, lo); }
            y = y.max(hi);
        }
    }
}

fn cross(o: MapVec2, a: MapVec2, b: MapVec2) -> f32 {
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
}

fn in_tri(p: MapVec2, a: MapVec2, b: MapVec2, c: MapVec2) -> bool {
    cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
}

pub fn triangulate(poly: &[MapVec2]) -> Vec<[MapVec2; 3]> {
    let mut v: Vec<MapVec2> = Vec::with_capacity(poly.len());
    for &p in poly {
        if v.last().is_none_or(|q: &MapVec2| (q.x - p.x).abs() > 1e-4 || (q.y - p.y).abs() > 1e-4) {
            v.push(p);
        }
    }
    while v.len() > 1 && (v[0].x - v[v.len() - 1].x).abs() <= 1e-4 && (v[0].y - v[v.len() - 1].y).abs() <= 1e-4 {
        v.pop();
    }
    if v.len() < 3 {
        return Vec::new();
    }
    if signed_area(&v) < 0.0 {
        v.reverse();
    }
    let mut k = 0;
    while v.len() > 3 && k < v.len() {
        let n = v.len();
        let (a, b, c) = (v[(k + n - 1) % n], v[k], v[(k + 1) % n]);
        if cross(a, b, c).abs() <= 1e-7 {
            v.remove(k);
            k = k.saturating_sub(1);
        } else {
            k += 1;
        }
    }
    let mut out = Vec::new();
    let mut stuck = 0;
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
                stuck = 0;
            }
            None => {
                stuck += 1;
                if stuck > 8 {
                    break;
                }
                let worst = (0..n)
                    .min_by(|&i, &j| {
                        let f = |i: usize| cross(v[(i + n - 1) % n], v[i], v[(i + 1) % n]).abs();
                        f(i).total_cmp(&f(j))
                    })
                    .unwrap_or(0);
                v.remove(worst);
            }
        }
    }
    if v.len() == 3 && cross(v[0], v[1], v[2]) > 1e-6 {
        out.push([v[0], v[1], v[2]]);
    }
    out
}

#[cfg(test)]
mod terrain_tests {
    use super::*;

    #[test]
    fn independent_surface_triangulations_share_exact_terrain_planes() {
        let mut map = sim::map::test_map();
        map.terrain = Some(area::Terrain { origin: area::Vec2::new(0.0, 0.0), spacing_m: 2.0, width: 4, height: 4, elevations_m: vec![0.0, 2.0, 1.0, 4.0, 1.0, 4.0, 3.0, 0.0, 3.0, 2.0, 5.0, 4.0, 0.0, 3.0, 1.0, 2.0].into_iter().map(Some).collect(), reference_m: 0.0 });
        for (outline, lift) in [(vec![MapVec2::new(0.0, 0.0), MapVec2::new(6.0, 0.0), MapVec2::new(6.0, 6.0), MapVec2::new(0.0, 6.0)], 0.0), (vec![MapVec2::new(0.3, 0.7), MapVec2::new(5.8, 2.2), MapVec2::new(4.4, 5.7), MapVec2::new(-0.2, 4.0)], 0.004)] {
            let mut g = Geo::default();
            g.polygon(&outline, lift);
            g.drape_from(0, &map);
            assert!(g.triangles() > 10);
            for ids in g.idx.as_chunks::<3>().0 {
                let vertices = [ids[0], ids[1], ids[2]].map(|i| Vec3::from(g.pos[i as usize]));
                for weights in [[0.2, 0.3, 0.5], [0.7, 0.2, 0.1]] {
                    let p = vertices[0] * weights[0] + vertices[1] * weights[1] + vertices[2] * weights[2];
                    assert!((p.y - map.ground_height(MapVec2::new(p.x, -p.z)) - lift).abs() < 0.0001, "{p:?} lift {lift}");
                }
            }
        }
    }
}
