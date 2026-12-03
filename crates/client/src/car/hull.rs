use std::collections::HashMap;

use bevy::prelude::*;

use serde::Deserialize;
use sim::map::smax;

use super::forms::{Form, Rear};

pub fn convex(x: f32, y: f32, pts: &[(f32, f32)], r: f32) -> f32 {
    let n = pts.len();
    let turn: f32 = (0..n).map(|i| { let (a, b) = (pts[i], pts[(i + 1) % n]); a.0 * b.1 - b.0 * a.1 }).sum::<f32>().signum();
    (0..n).map(|i| {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        ((x - a.0) * dy - (y - a.1) * dx) / dx.hypot(dy) * turn
    }).reduce(|a, b| smax(a, b, r)).unwrap_or(1.0)
}

#[derive(Clone, Copy, Default)]
pub struct Probe {
    pub p: Vec3,
    pub n: Vec3,
    pub s: f32,
    pub bowed: f32,
    pub side: f32,
    pub deck: f32,
    pub pillar: f32,
    pub roof: f32,
    pub cabin: f32,
    pub d: f32,
}

impl Probe {
    pub fn girth(&self, f: &Form, rear: bool) -> f32 {
        self.p.z.abs() + if rear { f.len - self.s } else { self.s } - f.wide * 0.5
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord, Deserialize)]
pub enum Part {
    Paint,
    Roof,
    Black,
    Glass,
    Screen,
    Trim,
    Under,
    Grille,
    Lamp,
    Tail,
    Recess,
    Bumper,
    Bright,
    Bed,
    Hole,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Detail {
    Full,
    Mid,
    Low,
}

pub struct Skin {
    pub q: Vec<Probe>,
    pub t: Vec<[u32; 3]>,
    pub parts: Vec<Part>,
    pub liner: Vec<[u32; 3]>,
    pub seams: Vec<Seam>,
}

pub struct Seam {
    pub ends: [(Vec3, Vec3); 2],
    pub handed: bool,
    pub part: Part,
}

struct Cut<'a> {
    f: Box<dyn Fn(&Probe) -> f32 + 'a>,
    on: Box<dyn Fn(&Probe) -> bool + 'a>,
    part: Option<Part>,
    fine: f32,
}

fn area<'a>(part: Part, fine: f32, on: impl Fn(&Probe) -> bool + 'a, f: impl Fn(&Probe) -> f32 + 'a) -> Cut<'a> {
    Cut { f: Box::new(f), on: Box::new(on), part: Some(part), fine }
}

const CREASE: f32 = 0.0;

fn crease<'a>(on: impl Fn(&Probe) -> bool + 'a, f: impl Fn(&Probe) -> f32 + 'a) -> Cut<'a> {
    Cut { fine: CREASE, ..groove(on, f) }
}

fn groove<'a>(on: impl Fn(&Probe) -> bool + 'a, f: impl Fn(&Probe) -> f32 + 'a) -> Cut<'a> {
    Cut { f: Box::new(f), on: Box::new(on), part: None, fine: 0.075 }
}

impl Form {
    pub fn probe(&self, p: Vec3) -> Probe {
        let s = self.len * 0.5 - p.x;
        let c = self.cut(s, p.y, p.z);
        Probe { p, n: Vec3::ZERO, s, bowed: c.bowed, side: c.side, deck: c.deck, pillar: c.pillar, roof: c.roof, cabin: c.cabin, d: c.d }
    }

    fn slope(&self, p: Vec3) -> Vec3 {
        let e = 0.0025;
        let d = |v: Vec3| self.probe(p + v).d - self.probe(p - v).d;
        Vec3::new(d(Vec3::X * e), d(Vec3::Y * e), d(Vec3::Z * e)) / (2.0 * e)
    }

    fn settle(&self, mut p: Vec3) -> Probe {
        let flat = p.z == 0.0;
        for _ in 0..3 {
            let d = self.probe(p).d;
            if d.abs() < 4e-5 {
                break;
            }
            let g = self.slope(p);
            p -= g * (d / g.length_squared().max(0.1)).clamp(-0.1, 0.1);
            if flat { p.z = 0.0 }
        }
        let n = self.slope(p) * if flat { Vec3::new(1.0, 1.0, 0.0) } else { Vec3::ONE };
        Probe { n: n.normalize_or(Vec3::Y), ..self.probe(p) }
    }

    fn hit(&self, o: Vec3, d: Vec3) -> Probe {
        let d = d.normalize();
        let mut t = 0.0;
        for _ in 0..90 {
            let v = self.probe(o + d * t).d;
            if v < 2e-4 || t > 9.0 {
                break;
            }
            t += (v * 0.75).max(4e-4);
        }
        Probe { n: self.slope(o + d * t).normalize_or(Vec3::Y), ..self.probe(o + d * t) }
    }

    pub fn on_side(&self, s: f32, y: f32) -> Probe {
        self.hit(Vec3::new(self.x(s), y, self.wide * 0.5 + 0.15), -Vec3::Z)
    }

    pub fn on_top(&self, s: f32, z: f32) -> Probe {
        self.hit(Vec3::new(self.x(s), 2.8, z), -Vec3::Y)
    }

    pub fn on_end(&self, rear: bool, z: f32, y: f32) -> Probe {
        let d = if rear { -1.0 } else { 1.0 };
        self.hit(Vec3::new(d * (self.len * 0.5 + 0.2), y, z), Vec3::X * -d)
    }

    pub fn on_girth(&self, rear: bool, g: f32, y: f32) -> Probe {
        let d = if rear { -1.0 } else { 1.0 };
        let (a, b) = (g * 0.5 - 0.5, self.wide * 0.5 + g * 0.5 + 0.5);
        self.hit(Vec3::new(d * (self.len * 0.5 - a), y, b), Vec3::new(-d, 0.0, -1.0))
    }

    pub fn dlo(&self, q: &Probe) -> f32 {
        let y = q.p.y;
        let lean = |(s, k): (f32, f32)| s + k * (y - self.belt_at(q.s));
        let d = smax(q.roof + self.frame, self.belt_at(q.s) + 0.018 - y, 0.03);
        smax(smax(d, q.s - lean(self.windows.1), 0.06), lean(self.windows.0) - q.s, 0.03)
    }

    pub fn pane(&self, q: &Probe) -> f32 {
        self.posts.iter().fold(self.dlo(q) + 0.016, |d, &(s, k, w)| smax(d, w - (q.s - s - k * (q.p.y - self.belt_at(q.s))).abs(), 0.012))
    }

    pub fn screen(&self, q: &Probe) -> f32 {
        smax(smax(q.pillar + 0.052, q.bowed - self.head, 0.05), 0.03 + q.roof - q.deck, 0.03)
    }

    pub fn backlight(&self, q: &Probe) -> f32 {
        let (inset, base, top) = self.back;
        match self.rear {
            Rear::Boot | Rear::Bed => smax(smax(q.pillar + inset, top - q.bowed, 0.06), base + q.roof - q.deck, 0.05),
            _ => smax(smax(q.pillar + inset, q.roof + top, 0.06), base - q.p.y, 0.06),
        }
    }

    pub fn doors(&self, q: &Probe) -> f32 {
        let (a, b, sill) = self.doors;
        let y = q.p.y;
        let a = a + 0.05 * ((y - 0.6) / 0.4).tanh();
        smax(smax(smax(smax(a - q.s, q.s - b, 0.03), sill - y, 0.07), q.roof + self.frame * 0.45, 0.05), 0.045 - self.arch(q.s, y), 0.03)
    }

    pub fn lid(&self, q: &Probe) -> f32 {
        match self.rear {
            Rear::Boot => smax(smax(q.side + 0.1, self.lid.0 - q.p.y, 0.05), self.lid.1 - q.bowed, 0.05),
            Rear::Bed => smax(q.side + 0.09, self.lid.0 - q.p.y, 0.02),
            _ => smax(smax(q.pillar + 0.035, self.lid.0 - q.p.y, 0.06), q.roof + 0.035, 0.05),
        }
    }

    fn cuts(&self, detail: Detail) -> Vec<Cut<'_>> {
        let hw = self.wide * 0.5;
        let (full, low) = (detail == Detail::Full, detail == Detail::Low);
        let fine = |a: f32| match detail { Detail::Full => a, Detail::Mid => a * 3.5, Detail::Low => 9.0 };
        let half = self.len * 0.5;
        let upper = |q: &Probe| q.cabin.abs() < 0.03;
        let ahead = move |q: &Probe| q.s < half && q.n.x > 0.04 && upper(q);
        let behind = move |q: &Probe| q.s > half && q.n.x < -0.1 && upper(q) && self.back.1 < 3.0;
        let beside = move |q: &Probe| q.pillar > -0.05 && upper(q) && q.p.z > 0.2;
        let frit = if low { -0.02 } else { 0.033 };
        let mut out = vec![
            area(Part::Screen, fine(0.07), ahead, move |q| self.screen(q) + frit),
            area(Part::Screen, fine(0.07), behind, move |q| self.backlight(q) + frit),
            area(Part::Glass, if detail == Detail::Mid { 0.1 } else { fine(0.06) }, beside, move |q| if low { self.dlo(q) } else { self.pane(q) }),
            area(Part::Hole, fine(0.045), |q| q.p.z > 0.2, move |q| self.arch(q.s, q.p.y).max(hw - 0.3 - q.p.z)),
        ];
        if !low {
            out.push(area(Part::Black, fine(0.07), ahead, |q| self.screen(q)));
            out.push(area(Part::Black, fine(0.07), behind, |q| self.backlight(q)));
            out.push(area(Part::Black, fine(0.06), beside, |q| self.dlo(q)));
        }
        if !low {
            out.push(area(Part::Trim, 9.0, move |q| q.s < half && q.n.y > 0.5 && q.pillar < -0.05 && q.s < self.head, move |q| smax(q.roof - q.deck - 0.032, q.deck - q.roof - 0.06, 0.02)));
        }
        if !low {
            out.push(area(Part::Under, 9.0, |_| true, |q| q.p.y - self.floor - 0.016));
        }
        if let Some((s0, s1, inner)) = self.bed {
            out.push(area(Part::Bed, 9.0, |q| q.n.y > 0.6, move |q| smax(smax(q.side + inner, s0 - q.s, 0.04), q.s - s1, 0.04)));
        }
        for &(rear, part, r, ref pts) in &self.faces {
            let pts = pts.as_slice();
            let wraps = !matches!(part, Part::Grille | Part::Recess);
            let shift = if part == Part::Trim { hw } else { 0.0 };
            let reach = if wraps { pts.iter().map(|p| p.0 - shift).fold(0.0, f32::max) + 0.35 } else { 0.4 };
            if low && !matches!(part, Part::Lamp | Part::Tail) { continue }
            let on = move |q: &Probe| (if rear { self.len - q.s } else { q.s }) < reach && (wraps || (q.n.x < 0.0) == rear && q.n.x.abs() > 0.25);
            let shape = move |q: &Probe| convex(if wraps { q.girth(self, rear) + shift } else { q.p.z.abs() }, q.p.y, pts, r);
            out.push(area(part, fine(if wraps || part == Part::Grille { 0.045 } else { 0.06 }), on, shape));
            if full && part == Part::Tail {
                out.push(area(Part::Black, 9.0, on, move |q| shape(q) - 0.01));
            }
        }
        if self.clad > 0.0 && !low {
            out.push(area(Part::Trim, fine(0.09), |_| true, move |q| (q.p.y - self.floor - self.clad * 1.7).min(self.arch(q.s, q.p.y) - self.clad)));
        } else if !low {
            out.push(area(Part::Trim, 9.0, |_| true, |q| q.p.y - self.floor - 0.06));
        }
        if self.two_tone {
            out.push(area(Part::Roof, 9.0, upper, |q| self.belt_at(q.s) + 0.02 - q.p.y));
        }
        if full {
            let side = |q: &Probe| q.n.z > 0.35;
            out.push(groove(side, |q| self.doors(q)));
            for &s in &self.shuts {
                out.push(groove(move |q| side(q) && self.doors(q) < -0.002, move |q| q.s - s - 0.04 * ((q.p.y - 0.6) / 0.4).tanh()));
            }
            let (cowl, front) = self.hood;
            out.push(groove(move |q| q.s < cowl + 0.3 && (q.n.y > 0.1 || q.p.y > front - 0.1), move |q| smax(smax(q.side + 0.075, q.deck - q.roof + 0.034, 0.06), front - q.p.y, 0.06)));
            let (a, b) = self.bumpers;
            out.push(groove(move |q| q.s < self.axles.0 && self.arch(q.s, q.p.y) > 0.0 && q.n.z > 0.4, move |q| q.p.y - a));
            out.push(groove(move |q| q.s > self.axles.1 && self.arch(q.s, q.p.y) > 0.0 && q.n.y < 0.8, move |q| q.p.y - b));
            out.push(groove(move |q| q.s > half && (q.n.x < -0.2 || q.n.y > 0.4 && q.s > self.lid.1 - 0.2), |q| self.lid(q)));
            if matches!(self.rear, Rear::Doors) {
                out.push(groove(|q| q.n.x < -0.4, |q| q.p.z - 0.004));
            }
            for &s in &self.splits {
                out.push(groove(move |q| q.n.z > 0.4 && q.p.y > self.floor + 0.1 && q.roof < -0.06, move |q| q.s - s));
            }
            for &(y, s0, s1) in &self.lines {
                out.push(groove(move |q| q.n.z > 0.4 && q.s > s0 && q.s < s1 && self.arch(q.s, q.p.y) > 0.0, move |q| q.p.y - y));
            }
            if let Some((s, y, w, h)) = self.flap {
                out.push(groove(move |q| q.n.z > 0.4 && (q.s - s).abs() < 0.3 && (q.p.y - y).abs() < 0.3, move |q| convex(q.s - s, q.p.y - y, &[(-w, -h), (w, -h), (w, h), (-w, h)], 0.05)));
            }
        }
        out
    }

    fn grid(&self, detail: Detail) -> Skin {
        let (nx, ny, nz) = match detail { Detail::Full => (26, 8, 5), Detail::Mid => (16, 5, 3), Detail::Low => (8, 3, 2) };
        let top = self.high() + 0.02;
        let (half, hw, core) = (self.len * 0.5 + 0.02, self.wide * 0.5 + 0.04, self.floor + (top - self.floor) * 0.36);
        let mut xs: Vec<f32> = (0..=nx).map(|i| half - 2.0 * half * i as f32 / nx as f32).collect();
        for s in [self.axles.0 - self.r, self.axles.0 + self.r, self.axles.1 - self.r, self.axles.1 + self.r, self.head, self.roof[0].0] {
            if let Some(x) = xs[1..nx].iter_mut().min_by(|a, b| (**a - self.x(s)).abs().total_cmp(&(**b - self.x(s)).abs())) { *x = self.x(s) }
        }
        xs.sort_by(|a, b| b.total_cmp(a));
        let mut ids: HashMap<(usize, usize, usize), u32> = HashMap::new();
        let mut skin = Skin { q: Vec::new(), t: Vec::new(), parts: Vec::new(), liner: Vec::new(), seams: Vec::new() };
        let mut vertex = |skin: &mut Skin, (i, j, k): (usize, usize, usize)| *ids.entry((i, j, k)).or_insert_with(|| {
            let b = Vec3::new(xs[i], self.floor - 0.06 + (top + 0.06 - self.floor) * j as f32 / ny as f32, hw * k as f32 / nz as f32);
            let c = Vec3::new(b.x.clamp(-half + 0.6, half - 0.6), core, 0.0);
            let p = self.hit(b, c - b).p;
            skin.q.push(self.settle(if k == 0 { p.with_z(0.0) } else { p }));
            skin.q.len() as u32 - 1
        });
        let mut quads = Vec::new();
        for i in 0..nx {
            quads.extend((0..ny).map(|j| [(i, j, nz), (i + 1, j, nz), (i + 1, j + 1, nz), (i, j + 1, nz)]));
            quads.extend((0..nz).flat_map(|k| [0, ny].map(|j| [(i, j, k), (i + 1, j, k), (i + 1, j, k + 1), (i, j, k + 1)])));
        }
        for j in 0..ny {
            quads.extend((0..nz).flat_map(|k| [0, nx].map(|i| [(i, j, k), (i, j + 1, k), (i, j + 1, k + 1), (i, j, k + 1)])));
        }
        for quad in quads {
            let [a, b, c, d] = quad.map(|v| vertex(&mut skin, v));
            let at = |i: u32| skin.q[i as usize].p;
            let tris = if at(a).distance_squared(at(c)) < at(b).distance_squared(at(d)) { [[a, b, c], [a, c, d]] } else { [[a, b, d], [b, c, d]] };
            for [a, b, c] in tris {
                let face = (at(b) - at(a)).cross(at(c) - at(a));
                let n: Vec3 = [a, b, c].iter().map(|i| skin.q[*i as usize].n).sum();
                if face.length_squared() > 1e-12 { skin.t.push(if face.dot(n) >= 0.0 { [a, b, c] } else { [a, c, b] }); }
            }
        }
        skin
    }

    fn split(&self, skin: &mut Skin, exact: bool, cut: &dyn Fn(&Probe, &Probe, usize, usize) -> Option<Vec3>) -> bool {
        let mut seen: HashMap<(u32, u32), Option<u32>> = HashMap::new();
        let tris = std::mem::take(&mut skin.t);
        let before = skin.q.len();
        for t in tris {
            let m: [Option<u32>; 3] = std::array::from_fn(|k| {
                let (a, b) = (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]));
                *seen.entry((a, b)).or_insert_with(|| {
                    let (p, q) = (skin.q[a as usize], skin.q[b as usize]);
                    cut(&p, &q, a as usize, b as usize).map(|v| {
                        let mut m = self.settle(if p.p.z == 0.0 && q.p.z == 0.0 { v.with_z(0.0) } else { v });
                        if !exact {
                            let d = q.p.distance(p.p);
                            if d > 1e-6 {
                                m.n = p.n.lerp(q.n, (v.distance(p.p) / d).clamp(0.0, 1.0)).normalize_or(m.n);
                            }
                        }
                        skin.q.push(m);
                        skin.q.len() as u32 - 1
                    })
                })
            });
            let at = |i: u32| skin.q[i as usize].p;
            match m {
                [None, None, None] => skin.t.push(t),
                [Some(e), Some(g), Some(h)] => skin.t.extend([[t[0], e, h], [e, t[1], g], [h, g, t[2]], [e, g, h]]),
                _ if m.iter().flatten().count() == 1 => {
                    let k = m.iter().position(Option::is_some).unwrap_or(0);
                    let (a, b, c, e) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3], m[k].unwrap_or(0));
                    skin.t.extend([[a, e, c], [e, b, c]]);
                }
                _ => {
                    let k = m.iter().position(Option::is_none).unwrap_or(0);
                    let (c, a, b) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                    let (e, g) = (m[(k + 1) % 3].unwrap_or(0), m[(k + 2) % 3].unwrap_or(0));
                    skin.t.push([e, b, g]);
                    skin.t.extend(if at(a).distance_squared(at(g)) < at(e).distance_squared(at(c)) { [[a, e, g], [a, g, c]] } else { [[a, e, c], [e, g, c]] });
                }
            }
        }
        skin.q.len() > before
    }

    fn slice(&self, skin: &mut Skin, c: &Cut) {
        let d: Vec<f32> = skin.q.iter().map(|q| (c.f)(q)).collect();
        let eps = 5e-4;
        self.split(skin, c.fine == CREASE, &|a, b, i, j| {
            let (mut da, mut db) = (d[i], d[j]);
            if da * db >= 0.0 || da.abs() < eps || db.abs() < eps {
                return None;
            }
            let (mut pa, mut pb) = (a.p, b.p);
            let mut m = pa.lerp(pb, da / (da - db));
            for _ in 0..3 {
                let q = self.settle(m);
                let dm = (c.f)(&q);
                m = q.p;
                if dm.abs() < 2e-4 { break }
                if dm * da > 0.0 { (pa, da) = (m, dm) } else { (pb, db) = (m, dm) }
                m = pa.lerp(pb, da / (da - db));
            }
            let q = Probe { n: (a.n + b.n).normalize_or(Vec3::Y), ..self.settle(m) };
            (c.on)(&q).then_some(m)
        });
    }

    fn crease(&self, skin: &mut Skin) {
        for lift in [-0.06, 0.0, 0.06] {
            self.slice(skin, &crease(|q| q.cabin > 0.05, move |q| q.deck - q.side - lift));
            self.slice(skin, &crease(|q| q.cabin < 0.05, move |q| q.roof - q.pillar - lift * 1.4));
        }
        for lift in [-0.02, 0.0, 0.013] {
            self.slice(skin, &crease(|q| q.n.z > 0.2, move |q| q.p.y - lift - self.shoulder_at(q.s)));
        }
        for lift in [-0.07, -0.035, 0.0] {
            self.slice(skin, &crease(|q| q.n.z > 0.2 && q.s > self.axles.0 && q.s < self.axles.1, move |q| q.p.y - lift - self.sill_at(q.s)));
        }
        for ring in [0.06, 0.14] {
            self.slice(skin, &crease(|q| q.n.z > 0.2, move |q| self.arch(q.s, q.p.y) - ring));
        }
        if self.dome > 0.0 {
            for edge in [0.43, 0.53] {
                self.slice(skin, &crease(|q| q.n.y > 0.2 && q.s < self.hood.0, move |q| q.p.z - (edge + 0.1 * q.s) * self.wide * 0.5));
            }
        }
        for (rear, line) in [(false, self.nose), (true, self.tail)] {
            for w in line.windows(2).filter(|w| (w[1].1 - w[0].1).abs() > 0.7 * (w[1].0 - w[0].0) && w[0].0 > 0.4) {
                for y in [w[0].0, w[1].0] {
                    self.slice(skin, &crease(move |q| (if rear { self.len - q.s } else { q.s }) < 0.5, move |q| q.p.y - y));
                }
            }
        }
    }

    pub fn skin(&self, detail: Detail) -> Skin {
        let mut skin = self.grid(detail);
        let cuts = self.cuts(detail);
        let (tol, turn, least, passes) = match detail { Detail::Full => (0.005, 1.0, 0.06, 4), Detail::Mid => (0.02, 0.97, 0.2, 2), Detail::Low => (0.1, -1.0, 0.5, 1) };
        if detail == Detail::Full {
            self.crease(&mut skin);
        }
        for _ in 0..passes {
            let grown = self.split(&mut skin, true, &|a, b, _, _| {
                let m = (a.p + b.p) * 0.5;
                (a.p.distance(b.p) > least && (self.probe(m).d.abs() > tol || turn > 0.0 && a.n.y > -0.4 && self.settle(m).n.dot((a.n + b.n).normalize_or(Vec3::Y)) < if detail == Detail::Full { 1.0 - (6e-4 / a.p.distance(b.p)).min(0.003) } else { turn })).then_some(m)
            });
            if !grown { break }
        }
        if detail == Detail::Full {
            self.crease(&mut skin);
        }
        let areas: Vec<&Cut> = cuts.iter().filter(|c| c.fine < 1.0).collect();
        for _ in 0..4 {
            let d: Vec<Vec<f32>> = areas.iter().map(|c| skin.q.iter().map(|q| (c.f)(q)).collect()).collect();
            let grown = self.split(&mut skin, true, &|a, b, i, j| {
                let (l, m) = (a.p.distance(b.p), (a.p + b.p) * 0.5);
                let mut half = None;
                areas.iter().zip(&d).any(|(c, d)| {
                    let near = d[i].abs().min(d[j].abs());
                    if l < c.fine || d[i] * d[j] > 0.0 && near > l * 0.6 || !(c.on)(a) && !(c.on)(b) { return false }
                    let v = (c.f)(half.get_or_insert_with(|| self.probe(m)));
                    (v - (d[i] + d[j]) * 0.5).abs() > c.fine * 0.07 && v.abs() < l
                }).then_some(m)
            });
            if !grown { break }
        }
        let (shape, rest): (Vec<&Cut>, Vec<&Cut>) = cuts.iter().partition(|c| matches!(c.part, Some(Part::Screen | Part::Glass | Part::Hole)));
        for c in &shape {
            self.slice(&mut skin, c);
        }
        let label = |skin: &Skin, t: &[u32; 3], cuts: &[&Cut]| {
            let mid: Vec3 = t.iter().map(|i| skin.q[*i as usize].p).sum::<Vec3>() / 3.0;
            let n: Vec3 = t.iter().map(|i| skin.q[*i as usize].n).sum();
            let q = Probe { n: n.normalize_or(Vec3::Y), ..self.probe(self.settle(mid).p) };
            cuts.iter().find(|c| c.part.is_some() && (c.f)(&q) < 0.0 && (c.on)(&q)).and_then(|c| c.part).unwrap_or(Part::Paint)
        };
        if detail == Detail::Full {
            skin.liner = skin.t.iter().filter(|t| !matches!(label(&skin, t, &shape), Part::Screen | Part::Glass | Part::Hole)).copied().collect();
        }
        for c in rest.iter().filter(|c| c.part.is_some()) {
            self.slice(&mut skin, c);
        }
        let order: Vec<&Cut> = cuts.iter().collect();
        skin.parts = skin.t.iter().map(|t| label(&skin, t, &order)).collect();
        let grooves = rest.iter().filter(|c| c.part.is_none()).count();
        for (gi, c) in rest.iter().filter(|c| c.part.is_none()).enumerate() {
            let d: Vec<f32> = skin.q.iter().map(|q| (c.f)(q)).collect();
            for (t, part) in skin.t.iter().zip(&skin.parts) {
                if !matches!(part, Part::Paint | Part::Roof | Part::Recess) { continue }
                let hits: Vec<(Vec3, Vec3)> = (0..3).filter_map(|k| {
                    let (a, b) = (t[k] as usize, t[(k + 1) % 3] as usize);
                    let (da, db) = (d[a], d[b]);
                    ((da < 0.0) != (db < 0.0)).then(|| { let f = da / (da - db); (skin.q[a].p.lerp(skin.q[b].p, f), skin.q[a].n.lerp(skin.q[b].n, f).normalize_or(Vec3::Y)) })
                }).collect();
                let [a, b] = hits[..] else { continue };
                let q = Probe { n: (a.1 + b.1).normalize_or(Vec3::Y), ..self.probe((a.0 + b.0) * 0.5) };
                if (c.on)(&q) && a.0.distance_squared(b.0) > 1e-8 {
                    skin.seams.push(Seam { ends: [a, b], handed: self.flap.is_some() && gi + 1 == grooves, part: *part });
                }
            }
        }
        skin
    }
}
