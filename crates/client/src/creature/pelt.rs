use std::f32::consts::{PI, TAU};

use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;

use super::sdf::Site;
use crate::geom::Geo;
pub use crate::geom::smooth as step;

pub fn hex(c: u32) -> Vec3 {
    Vec3::new((c >> 16) as f32, (c >> 8 & 255) as f32, (c & 255) as f32) / 255.0
}

pub fn band(lo: f32, hi: f32, soft: f32, x: f32) -> f32 {
    step(lo - soft, lo + soft, x) * (1.0 - step(hi - soft, hi + soft, x))
}

pub fn oval(p: Vec2, c: Vec2, r: Vec2, soft: f32) -> f32 {
    1.0 - step(1.0 - soft, 1.0 + soft, ((p - c) / r).length())
}

pub fn noise(p: Vec3) -> f32 {
    let (i, f) = (p.floor(), p - p.floor());
    let w = f * f * (3.0 - 2.0 * f);
    let h = |dx: i32, dy: i32, dz: i32| {
        let (x, y, z) = (i.x as i32 + dx, i.y as i32 + dy, i.z as i32 + dz);
        let mut n = (x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263) ^ z.wrapping_mul(1274126177)) as u32;
        n = (n ^ (n >> 13)).wrapping_mul(1274126177);
        ((n ^ (n >> 16)) & 0xffff) as f32 / 32767.5 - 1.0
    };
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let plane = |z: i32| l(l(h(0, 0, z), h(1, 0, z), w.x), l(h(0, 1, z), h(1, 1, z), w.x), w.y);
    l(plane(0), plane(1), w.z)
}

pub struct Rng(pub u32);

impl Rng {
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(747796405).wrapping_add(2891336453);
        let w = ((self.0 >> ((self.0 >> 28) + 4)) ^ self.0).wrapping_mul(277803737);
        ((w >> 22) ^ w) as f32 / u32::MAX as f32
    }
    pub fn signed(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
}

#[derive(Clone, Copy)]
pub struct Pelt {
    pub base: Vec3,
    pub tip: Vec3,
    pub bare: f32,
}

pub fn pelt(base: u32, tip: u32) -> Pelt {
    Pelt { base: hex(base), tip: hex(tip), bare: 0.0 }
}

impl Pelt {
    pub fn skin(c: Vec3) -> Pelt {
        Pelt { bare: 1.0, ..Pelt::plain(c) }
    }
    pub fn plain(c: Vec3) -> Pelt {
        Pelt { base: c, tip: c, bare: 0.0 }
    }
    pub fn mix(self, o: Pelt, t: f32) -> Pelt {
        Pelt { base: self.base.lerp(o.base, t), tip: self.tip.lerp(o.tip, t), bare: self.bare + (o.bare - self.bare) * t }
    }
    pub fn to(self, c: Vec3, t: f32) -> Pelt {
        self.mix(Pelt::plain(c), t)
    }
}

pub type Coat<'a> = &'a (dyn Fn(&Site) -> Pelt + Sync);
pub type Surface = Vec<(Vec<Site>, Vec<[u32; 3]>)>;

#[derive(Clone, Copy)]
pub struct Groom {
    pub cover: f32,
    pub width: f32,
    pub rough: f32,
    pub profile: &'static [(f32, f32)],
    pub shade: f32,
    pub root: f32,
}

const SHORT: &[(f32, f32)] = &[(0.0, 0.8), (1.0, 0.0)];
pub const PLUME: &[(f32, f32)] = &[(0.0, 0.35), (0.45, 0.5), (0.85, 0.36), (1.0, 0.0)];

struct Tuft {
    site: Site,
    dir: Vec3,
    len: f32,
    width: f32,
    lift: f32,
    cols: [Vec3; 2],
}

fn grow(sites: &[Site], faces: &[[u32; 3]], g: &Groom, coat: Coat) -> Vec<Tuft> {
    let mut rng = Rng(faces.first().map_or(1, |f| f[0].wrapping_mul(7919) + 9177));
    let mut due = 0.0;
    let mut out = Vec::new();
    for f in faces {
        let v = f.map(|i| &sites[i as usize]);
        let fur = (v[0].fur + v[1].fur + v[2].fur) / 3.0;
        if fur < 0.004 {
            continue;
        }
        let width = g.width * (0.4 + fur * 16.0).min(1.3);
        due += (v[1].p - v[0].p).cross(v[2].p - v[0].p).length() * 0.5 * g.cover / (fur * width * 0.6);
        while due > 0.0 {
            due -= 0.7 + 0.6 * rng.unit();
            let (mut a, mut b) = (rng.unit(), rng.unit());
            if a + b > 1.0 {
                (a, b) = (1.0 - a, 1.0 - b);
            }
            let s = Site::blend(v, a, b);
            let c = coat(&s);
            if c.bare > 0.4 {
                continue;
            }
            let lift = (s.lift + (0.3 - fur * 12.0).max(0.0) + g.rough * 0.5 * rng.signed()).clamp(0.02, 1.4);
            let side = s.flow.cross(s.n);
            let flow = (s.flow + side * (g.rough * rng.signed()) + Vec3::NEG_Y * 0.15).normalize();
            let flow = (flow - s.n * flow.dot(s.n)).normalize_or(s.flow);
            let k = (1.0 + g.shade * rng.signed()) * (0.55 + 0.45 * s.ao);
            let tip = c.base.lerp(c.tip, rng.unit().powf(0.6));
            out.push(Tuft { site: s, dir: flow * lift.cos() + s.n * lift.sin(), len: s.fur * (0.7 + 0.6 * rng.unit()), width, lift, cols: [c.base * (g.root * k), tip * k] });
        }
    }
    out
}

#[derive(Default)]
pub struct Sheet {
    pub geo: Geo,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
}

impl Sheet {
    pub fn bind(&mut self, joints: [u16; 4], weights: [f32; 4]) {
        self.joints.resize(self.geo.mark(), joints);
        self.weights.resize(self.geo.mark(), weights);
    }

    pub fn rigid(&mut self, bone: u16) {
        self.bind([bone, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]);
    }

    pub fn vertex(&mut self, p: Vec3, n: Vec3, srgb: Vec3) -> u32 {
        let l = srgb.clamp(Vec3::ZERO, Vec3::ONE);
        let c = Color::srgb(l.x, l.y, l.z).to_linear();
        self.geo.vertex(p, n, Vec3::new(c.red, c.green, c.blue))
    }

    pub fn skin(&mut self, surface: &mut Surface, coat: Coat) {
        for (sites, faces) in surface {
            std::thread::scope(|scope| {
                for part in sites.chunks_mut(3000) {
                    scope.spawn(|| {
                        for s in part {
                            let c = coat(s);
                            s.col = c.base.lerp(c.tip, 0.25);
                        }
                    });
                }
            });
            let base = self.geo.mark() as u32;
            for s in sites.iter() {
                self.vertex(s.p, s.n, s.col * (0.42 + 0.58 * s.ao));
                self.bind(s.joints, s.weights);
            }
            for f in faces {
                self.geo.face(f.map(|i| i + base));
            }
        }
    }

    pub fn blade(&mut self, root: Vec3, dir: Vec3, n: Vec3, len: f32, width: f32, droop: f32, profile: &[(f32, f32)], cols: [Vec3; 2]) {
        let side = dir.cross(n).normalize_or(dir.any_orthonormal_vector());
        let mut last: Option<[u32; 2]> = None;
        for &(t, w) in profile {
            let p = root + dir * (t * len) - n * (droop * t * t * len);
            let c = cols[0].lerp(cols[1], t);
            let half = side * (w * width * 0.5);
            let here = if w > 0.0 {
                [self.vertex(p - half, (n - side * 0.35).normalize(), c), self.vertex(p + half, (n + side * 0.35).normalize(), c)]
            } else {
                [self.vertex(p, n, c); 2]
            };
            if let Some(l) = last {
                self.geo.face([l[0], l[1], here[0]]);
                if here[0] != here[1] {
                    self.geo.face([l[1], here[1], here[0]]);
                }
            }
            last = Some(here);
        }
    }

    pub fn tufts(&mut self, surface: &Surface, g: &Groom, coat: Coat) {
        let grown: Vec<Vec<Tuft>> = std::thread::scope(|scope| {
            let crew: Vec<_> = surface.iter().flat_map(|(sites, faces)| faces.chunks(6000).map(move |part| (sites, part))).map(|(sites, part)| scope.spawn(move || grow(sites, part, g, coat))).collect();
            crew.into_iter().map(|c| c.join().unwrap()).collect()
        });
        for t in grown.iter().flatten() {
            let s = &t.site;
            let profile = if s.fur < 0.016 { SHORT } else { g.profile };
            self.blade(s.p - s.n * (0.05 * t.len), t.dir, s.n, t.len, t.width, t.lift * 0.45, profile, t.cols);
            self.bind(s.joints, s.weights);
        }
    }

    pub fn shell(&mut self, rows: usize, cols: usize, flip: bool, at: &dyn Fn(f32, f32) -> (Vec3, Vec3)) {
        let base = self.geo.mark() as u32;
        for i in 0..=rows {
            for j in 0..=cols {
                let (u, v) = (i as f32 / rows as f32, j as f32 / cols as f32);
                let (p, c) = at(u, v);
                let e = 0.004;
                let du = at((u + e).min(1.0), v).0 - at((u - e).max(0.0), v).0;
                let dv = at(u, (v + e).min(1.0)).0 - at(u, (v - e).max(0.0)).0;
                let n = du.cross(dv).normalize_or(Vec3::Y) * if flip { -1.0 } else { 1.0 };
                self.vertex(p, n, c);
            }
        }
        let w = cols as u32 + 1;
        for i in 0..rows as u32 {
            for j in 0..cols as u32 {
                let a = base + i * w + j;
                let q = [a, a + w, a + w + 1, a + 1];
                for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                    self.geo.face(if flip { [t[0], t[2], t[1]] } else { t });
                }
            }
        }
    }

    pub fn tube(&mut self, pts: &[(Vec3, f32, f32)], sides: usize, across: Vec3, col: &dyn Fn(f32, f32) -> Vec3) {
        let n = pts.len() - 1;
        let frame = |i: usize| {
            let t = (pts[(i + 1).min(n)].0 - pts[i.saturating_sub(1)].0).normalize_or(Vec3::Z);
            let x = (across - t * across.dot(t)).normalize_or(t.any_orthonormal_vector());
            (x, x.cross(t))
        };
        self.shell(n, sides, false, &|u, v| {
            let f = u * n as f32;
            let i = (f as usize).min(n - 1);
            let k = f - i as f32;
            let (a, b) = (pts[i], pts[i + 1]);
            let ((xa, ya), (xb, yb)) = (frame(i), frame(i + 1));
            let th = v * TAU;
            let x = xa.lerp(xb, k).normalize_or(xa);
            let y = ya.lerp(yb, k).normalize_or(ya);
            let (rx, ry) = (a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k);
            (a.0.lerp(b.0, k) + x * (th.cos() * rx) + y * (th.sin() * ry), col(u, th))
        });
    }

    pub fn ball(&mut self, c: Vec3, r: Vec3, rot: Quat, rings: usize, sides: usize, col: &dyn Fn(Vec3) -> Vec3) {
        self.shell(rings, sides, false, &|u, v| {
            let (a, b) = ((u * PI).clamp(1e-3, PI - 1e-3), v * TAU);
            let d = Vec3::new(a.sin() * b.cos(), a.sin() * b.sin(), a.cos());
            (c + rot * (d * r), col(d))
        });
    }

    pub fn claw(&mut self, at: Vec3, dir: Vec3, down: Vec3, len: f32, r: f32, col: Vec3) {
        let pts: Vec<_> = (0..=4)
            .map(|i| {
                let t = i as f32 / 4.0;
                let w = r * (1.0 - t * 0.92);
                (at + dir * (len * t) + down * (len * 0.55 * t * t), w * 0.7, w)
            })
            .collect();
        self.tube(&pts, 7, dir.cross(Vec3::Y), &|u, _| col * (0.85 + 0.35 * u));
    }

    pub fn mesh(self) -> Mesh {
        self.geo
            .into_mesh()
            .with_inserted_attribute(Mesh::ATTRIBUTE_JOINT_INDEX, VertexAttributeValues::Uint16x4(self.joints))
            .with_inserted_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, self.weights)
    }
}
