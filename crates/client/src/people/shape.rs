use std::f32::consts::TAU;

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;

pub type Bond = ([u16; 4], [f32; 4]);

pub fn only(joint: usize) -> Bond {
    ([joint as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
}

pub fn share(a: usize, b: usize, k: f32) -> Bond {
    ([a as u16, b as u16, 0, 0], [1.0 - k, k, 0.0, 0.0])
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn ramp(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn bump(c: f32, w: f32, x: f32) -> f32 {
    (-((x - c) / w).powi(2)).exp()
}

pub fn noise(p: Vec3) -> f32 {
    let (i, f) = (p.floor(), p - p.floor());
    let u = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let h = |x: f32, y: f32, z: f32| {
        let mut n = ((i.x + x) as i32 as u32).wrapping_mul(0x9E37_79B1) ^ ((i.y + y) as i32 as u32).wrapping_mul(0x85EB_CA6B) ^ ((i.z + z) as i32 as u32).wrapping_mul(0xC2B2_AE35);
        n = (n ^ (n >> 15)).wrapping_mul(0x2C1B_3C6D);
        ((n ^ (n >> 12)) & 0xFFFF) as f32 / 32768.0 - 1.0
    };
    let x = |y: f32, z: f32| mix(h(0.0, y, z), h(1.0, y, z), u.x);
    mix(mix(x(0.0, 0.0), x(1.0, 0.0), u.y), mix(x(0.0, 1.0), x(1.0, 1.0), u.y), u.z)
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Cut {
    pub side: f32,
    pub front: f32,
    pub back: f32,
    pub x: f32,
    pub z: f32,
    pub n: f32,
}

impl Cut {
    fn of(v: [f32; 6]) -> Cut {
        Cut { side: v[0], front: v[1], back: v[2], x: v[3], z: v[4], n: v[5] }
    }
    fn raw(self) -> [f32; 6] {
        [self.side, self.front, self.back, self.x, self.z, self.n]
    }
    fn reach(&self, sin: f32, cos: f32) -> f32 {
        let d = if cos > 0.0 { self.front } else { self.back };
        ((sin / self.side).abs().powf(self.n) + (cos / d).abs().powf(self.n)).powf(-1.0 / self.n)
    }
    pub fn grown(self, by: f32) -> Cut {
        Cut { side: self.side + by, front: self.front + by, back: self.back + by, ..self }
    }
    pub fn least(self, r: f32) -> Cut {
        Cut { side: self.side.max(r), front: self.front.max(r), back: self.back.max(r), ..self }
    }
}

const STEPS: usize = 64;

#[derive(Clone)]
pub struct Tube {
    pub a: Vec3,
    pub dir: Vec3,
    pub len: f32,
    pub x: Vec3,
    pub f: Vec3,
    pub flip: bool,
    pub span: [f32; 2],
    pub k: f32,
    pub apart: bool,
    pub cuts: Vec<Cut>,
}

impl Tube {
    pub fn new(a: Vec3, b: Vec3, front: Vec3, k: f32, scale: f32, keys: &[(f32, [f32; 6])]) -> Tube {
        let dir = (b - a).normalize();
        let x = dir.cross(front).normalize();
        let flip = x.x < 0.0;
        let x = if flip { -x } else { x };
        let f = (front - dir * front.dot(dir)).normalize();
        let span = [keys[0].0, keys[keys.len() - 1].0];
        let cuts = (0..=STEPS)
            .map(|i| {
                let t = mix(span[0], span[1], i as f32 / STEPS as f32);
                let s = keys.iter().rposition(|q| q.0 <= t).unwrap_or(0).min(keys.len() - 2);
                let ((t0, p), (t1, q)) = (keys[s], keys[s + 1]);
                let u = (t - t0) / (t1 - t0);
                let slope = |j: usize, c: usize| {
                    if j == 0 || j == keys.len() - 1 {
                        return (q[c] - p[c]) / (t1 - t0);
                    }
                    let (l, r) = ((keys[j].1[c] - keys[j - 1].1[c]) / (keys[j].0 - keys[j - 1].0), (keys[j + 1].1[c] - keys[j].1[c]) / (keys[j + 1].0 - keys[j].0));
                    if l * r <= 0.0 { 0.0 } else { 2.0 * l * r / (l + r) }
                };
                let mut v: [f32; 6] = std::array::from_fn(|c| {
                    let (m0, m1) = (slope(s, c) * (t1 - t0), slope(s + 1, c) * (t1 - t0));
                    let (u2, u3) = (u * u, u * u * u);
                    (2.0 * u3 - 3.0 * u2 + 1.0) * p[c] + (u3 - 2.0 * u2 + u) * m0 + (3.0 * u2 - 2.0 * u3) * q[c] + (u3 - u2) * m1
                });
                v[..5].iter_mut().for_each(|c| *c *= scale);
                Cut::of(v)
            })
            .collect();
        Tube { a, dir, len: a.distance(b), x, f, flip, span, k, apart: false, cuts }
    }

    pub fn eased(&self, ease: impl Fn(f32, Cut) -> Cut) -> Tube {
        let mut t = self.clone();
        for (i, c) in t.cuts.iter_mut().enumerate() {
            *c = ease(mix(self.span[0], self.span[1], i as f32 / STEPS as f32), *c);
        }
        t
    }

    pub fn cut(&self, t: f32) -> Cut {
        let at = ((t - self.span[0]) / (self.span[1] - self.span[0]) * STEPS as f32).clamp(0.0, STEPS as f32 - 0.001);
        let (p, q, u) = (self.cuts[at as usize].raw(), self.cuts[at as usize + 1].raw(), at.fract());
        Cut::of(std::array::from_fn(|c| mix(p[c], q[c], u)))
    }

    fn steep(&self, t: f32) -> f32 {
        let at = (((t - self.span[0]) / (self.span[1] - self.span[0]) * STEPS as f32) as usize).min(STEPS - 1);
        let (p, q) = (&self.cuts[at], &self.cuts[at + 1]);
        let slope = (q.side + q.front + q.back - p.side - p.front - p.back) / 3.0 * STEPS as f32 / ((self.span[1] - self.span[0]) * self.len);
        (1.0 + slope * slope).sqrt().recip()
    }

    pub fn along(&self, p: Vec3) -> f32 {
        (p - self.a).dot(self.dir) / self.len
    }

    pub fn centre(&self, t: f32) -> Vec3 {
        let c = self.cut(t);
        self.a + self.dir * (t * self.len) + self.x * c.x + self.f * c.z
    }

    pub fn out(&self, angle: f32) -> Vec3 {
        self.f * angle.cos() + self.x * angle.sin()
    }

    pub fn reach(&self, t: f32, angle: f32) -> f32 {
        self.cut(t).reach(angle.sin(), angle.cos())
    }

    pub fn dist(&self, p: Vec3) -> f32 {
        let t = self.along(p);
        let c = self.cut(t);
        let q = p - self.a;
        let (lx, lz) = (q.dot(self.x) - c.x, q.dot(self.f) - c.z);
        let rho = lx.hypot(lz);
        let edge = if rho > 1e-6 { c.reach(lx / rho, lz / rho) } else { c.side.min(c.front) };
        let over = (t - t.clamp(self.span[0], self.span[1])) * self.len;
        if over == 0.0 {
            return (rho - edge) * self.steep(t);
        }
        (rho - edge).max(0.0).hypot(over)
    }
}

#[derive(Clone, Copy)]
pub struct Blob {
    pub c: Vec3,
    pub r: Vec3,
    pub q: Quat,
    pub k: f32,
    pub cut: bool,
}

impl Blob {
    pub fn at(c: Vec3, r: Vec3, k: f32) -> Blob {
        Blob { c, r, q: Quat::IDENTITY, k, cut: false }
    }
    pub fn dist(&self, p: Vec3) -> f32 {
        let q = self.q.inverse() * (p - self.c);
        let (k0, k1) = ((q / self.r).length(), (q / (self.r * self.r)).length());
        if k1 < 1e-6 { -self.r.min_element() } else { k0 * (k0 - 1.0) / k1 }
    }
}

fn smin(x: f32, y: f32, k: f32) -> f32 {
    let h = (k - (x - y).abs()).max(0.0);
    x.min(y) - h * h / k * 0.25
}

#[derive(Clone, Default)]
pub struct Field {
    pub tubes: Vec<Tube>,
    pub blobs: Vec<Blob>,
}

impl Field {
    pub fn at(&self, p: Vec3) -> f32 {
        let trunk = self.tubes.iter().filter(|t| !t.apart).fold(1e3, |d, t| smin(d, t.dist(p), t.k));
        let mut d = self.tubes.iter().filter(|t| t.apart).fold(trunk, |d, t| d.min(smin(trunk, t.dist(p), t.k)));
        for b in &self.blobs {
            d = if b.cut { -smin(-d, b.dist(p), b.k) } else { smin(d, b.dist(p), b.k) };
        }
        d
    }

    pub fn march(&self, from: Vec3, dir: Vec3, start: f32, most: f32) -> f32 {
        let mut r = start;
        for _ in 0..14 {
            let d = self.at(from + dir * r);
            r = (r - d * 0.85).clamp(0.0, most);
            if d.abs() < 2e-4 || r == most {
                break;
            }
        }
        r
    }

    pub fn gradient(&self, p: Vec3) -> Vec3 {
        let e = 0.004;
        [Vec3::new(1.0, -1.0, -1.0), Vec3::new(-1.0, -1.0, 1.0), Vec3::new(-1.0, 1.0, -1.0), Vec3::ONE].into_iter().map(|s| s * self.at(p + s * e)).sum::<Vec3>().normalize_or(Vec3::Y)
    }

    pub fn push(&self, p: Vec3, clear: f32) -> Vec3 {
        let d = self.at(p);
        if d < clear { p + self.gradient(p) * (clear - d) } else { p }
    }

    pub fn shade(&self, p: Vec3, n: Vec3) -> f32 {
        [(0.03f32, 0.3f32), (0.09, 0.35)].iter().fold(1.0, |a, (r, k)| a - k * (1.0 - self.at(p + n * *r) / r).clamp(0.0, 1.0))
    }
}

#[derive(Clone, Copy)]
pub struct Skin {
    pub col: Vec3,
    pub uv: [f32; 2],
    pub tag: [f32; 2],
    pub bond: Bond,
}

#[derive(Default, Clone)]
pub struct Sheet {
    pub pos: Vec<[f32; 3]>,
    norm: Vec<[f32; 3]>,
    col: Vec<[f32; 4]>,
    uv: Vec<[f32; 2]>,
    tag: Vec<[f32; 2]>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    idx: Vec<u32>,
}

impl Sheet {
    #[cfg(test)]
    pub fn triangles(&self) -> usize {
        self.idx.len() / 3
    }

    pub fn grid(&mut self, nu: usize, nv: usize, wrap: bool, flip: bool, at: &dyn Fn(usize, usize) -> Vec3, dress: &dyn Fn(Vec3, Vec3, usize, usize) -> Option<Skin>) {
        let w = nu + 1;
        let p: Vec<Vec3> = (0..=nv).flat_map(|j| (0..=nu).map(move |i| (i, j))).map(|(i, j)| at(if wrap { i % nu } else { i }, j)).collect();
        let mut n = vec![Vec3::ZERO; p.len()];
        let mut faces = Vec::with_capacity(nu * nv * 2);
        for j in 0..nv {
            for i in 0..nu {
                let (a, b, c, d) = (j * w + i, j * w + i + 1, (j + 1) * w + i, (j + 1) * w + i + 1);
                for t in if p[a].distance_squared(p[d]) < p[b].distance_squared(p[c]) { [[a, b, d], [a, d, c]] } else { [[a, b, c], [b, d, c]] } {
                    let t = if flip { [t[0], t[2], t[1]] } else { t };
                    let m = (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]);
                    t.iter().for_each(|&v| n[v] += m);
                    if m.length_squared() > 1e-18 {
                        faces.push(t);
                    }
                }
            }
        }
        if wrap {
            for j in 0..=nv {
                let s = n[j * w] + n[j * w + nu];
                (n[j * w], n[j * w + nu]) = (s, s);
            }
        }
        for j in [0, nv] {
            if p[j * w].distance(p[j * w + nu / 2]) + p[j * w].distance(p[j * w + nu / 4]) < 1e-5 {
                let s: Vec3 = n[j * w..(j + 1) * w].iter().sum();
                n[j * w..(j + 1) * w].fill(s);
            }
        }
        let mut id = vec![u32::MAX; p.len()];
        for (v, slot) in id.iter_mut().enumerate() {
            let m = n[v].normalize_or(Vec3::Y);
            if let Some(s) = dress(p[v], m, v % w, v / w) {
                *slot = self.pos.len() as u32;
                self.vertex(p[v], m, s);
            }
        }
        for t in faces.iter().map(|t| t.map(|v| id[v])).filter(|t| !t.contains(&u32::MAX)) {
            let tag = self.tag[t[0] as usize];
            let ours = t.map(|v| {
                let mine = self.tag[v as usize];
                if mine[0] == tag[0] && mine[1].floor() == tag[1].floor() {
                    return v;
                }
                let v = v as usize;
                self.pos.push(self.pos[v]);
                self.norm.push(self.norm[v]);
                self.col.push(self.col[v]);
                self.uv.push(self.uv[v]);
                self.tag.push(tag);
                self.joints.push(self.joints[v]);
                self.weights.push(self.weights[v]);
                self.pos.len() as u32 - 1
            });
            self.idx.extend(ours);
        }
    }

    fn vertex(&mut self, p: Vec3, n: Vec3, s: Skin) {
        self.pos.push(p.to_array());
        self.norm.push(n.to_array());
        self.col.push([s.col.x, s.col.y, s.col.z, 1.0]);
        self.uv.push(s.uv);
        self.tag.push(s.tag);
        self.joints.push(s.bond.0);
        self.weights.push(s.bond.1);
    }

    pub fn loft(&mut self, rings: &[(Vec3, f32, f32)], sides: usize, up: Vec3, skin: &dyn Fn(f32, f32, Vec3) -> Skin) {
        let m = rings.len();
        let frames: Vec<_> = (0..m)
            .map(|j| {
                let t = (rings[(j + 1).min(m - 1)].0 - rings[j.saturating_sub(1)].0).normalize_or(Vec3::Y);
                let x = t.cross(up).normalize_or(t.any_orthonormal_vector());
                (x, x.cross(t))
            })
            .collect();
        let at = |i: usize, j: usize| {
            let (c, rx, ry) = rings[j];
            let a = i as f32 / sides as f32 * TAU;
            c + frames[j].0 * (a.cos() * rx) + frames[j].1 * (a.sin() * ry)
        };
        self.grid(sides, m - 1, true, true, &at, &|p, _, i, j| Some(skin(i as f32 / sides as f32, j as f32 / (m - 1) as f32, p)));
    }

    pub fn posed(mut self, rest: &[Vec3], pose: &[(Vec3, Quat)]) -> Mesh {
        for v in 0..self.pos.len() {
            let (p, n) = (Vec3::from(self.pos[v]), Vec3::from(self.norm[v]));
            let (mut to, mut m) = (Vec3::ZERO, Vec3::ZERO);
            for (j, w) in self.joints[v].into_iter().zip(self.weights[v]).map(|(j, w)| (j as usize, w)) {
                to += (pose[j].0 + pose[j].1 * (p - rest[j])) * w;
                m += pose[j].1 * n * w;
            }
            (self.pos[v], self.norm[v]) = (to.to_array(), m.normalize_or(Vec3::Y).to_array());
        }
        let mut mesh = self.mesh();
        for a in [Mesh::ATTRIBUTE_JOINT_INDEX, Mesh::ATTRIBUTE_JOINT_WEIGHT, Mesh::ATTRIBUTE_UV_1] {
            mesh.remove_attribute(a);
        }
        mesh
    }

    pub fn mesh(self) -> Mesh {
        Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.pos)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.norm)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.col)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uv)
            .with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, self.tag)
            .with_inserted_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(self.joints))
            .with_inserted_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, self.weights)
            .with_inserted_indices(Indices::U32(self.idx))
    }
}
