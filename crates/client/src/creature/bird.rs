use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bevy::prelude::*;
use serde::Deserialize;

use super::eye::{Eye, Sockets};
use super::pelt::*;
use super::quad::{Blob, Look};
use super::sdf::*;
use super::{Joint, Model};
use crate::models::{Build, Locomotion};

pub const BODY: u16 = 0;
pub const NECK: u16 = 1;
pub const HEAD: u16 = 2;
pub const JAW: u16 = 3;
pub const TAIL: u16 = 4;
pub const FOLD: u16 = 5;
pub const ARM: u16 = 7;
pub const HAND: u16 = 9;
pub const LEG: u16 = 11;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Row {
    Lesser,
    Median,
    Greater,
    Cover,
    Scapular,
    Tertial,
    Secondary,
    Primary,
    Tail,
}

pub struct Quill {
    pub row: Row,
    pub u: f32,
    pub t: f32,
    pub seed: f32,
    pub lane: f32,
    pub s: f32,
    pub v: f32,
    pub under: bool,
    pub open: bool,
}

pub struct Spot<'a> {
    pub look: Look<'a>,
    pub along: f32,
    pub throat: f32,
}

impl<'a> std::ops::Deref for Spot<'a> {
    type Target = Look<'a>;
    fn deref(&self) -> &Look<'a> {
        &self.look
    }
}

impl Spot<'_> {
    pub fn leg(&self) -> f32 {
        step(0.4, 0.7, self.s.is(Part::Leg))
    }
}

struct Frame {
    head: Vec3,
    chest: Vec3,
    mid: Vec3,
    rear: Vec3,
    up: Vec3,
}

impl Frame {
    fn at<'a>(&self, s: &'a Site) -> Spot<'a> {
        let neck = self.head - self.chest;
        Spot { look: Look { s, h: s.p - self.head, p: s.p, up: s.n.dot(self.up) }, along: (s.p - self.mid).dot(self.rear), throat: (s.p - self.chest).dot(neck) / neck.length_squared() }
    }
}

fn default_bird_coat() -> fn(&Spot) -> Pelt {
    |_| Pelt::plain(Vec3::ZERO)
}

fn default_bird_quill() -> fn(&Quill) -> Vec3 {
    |_| Vec3::ZERO
}

#[derive(Clone, Deserialize)]
pub struct Bill {
    pub at: [f32; 2],
    pub len: f32,
    pub w: f32,
    pub h: f32,
    pub low: f32,
    #[serde(default)]
    pub bend: f32,
    pub taper: f32,
    #[serde(default)]
    pub hook: f32,
    pub tip: f32,
    #[serde(default)]
    pub gony: f32,
    pub reach: f32,
    #[serde(default)]
    pub scoop: Option<f32>,
    pub upper_col: [u32; 2],
    pub lower_col: [u32; 2],
    pub fade: [f32; 2],
    #[serde(default)]
    pub mark: Option<(f32, f32, u32, bool)>,
    #[serde(default)]
    pub nare: Option<[f32; 4]>,
    #[serde(default)]
    pub bristle: Option<(f32, u32)>,
    #[serde(default)]
    pub cere: Option<(f32, f32, u32)>,
}

#[derive(Clone, Deserialize)]
pub struct Wing {
    pub from: f32,
    pub tip: [f32; 2],
    pub low: [f32; 2],
    pub width: f32,
    pub primaries: f32,
    pub span: f32,
    pub chord: f32,
    pub round: f32,
}

#[derive(Clone, Deserialize)]
pub struct Tail {
    pub at: [f32; 2],
    pub len: f32,
    pub width: f32,
    pub spread: f32,
    pub pitch: f32,
    pub graded: f32,
    pub blunt: f32,
}

#[derive(Clone, Deserialize)]
pub struct Leg {
    pub hip: [f32; 3],
    pub heel: [f32; 2],
    #[serde(default)]
    pub foot: f32,
    pub thigh: [f32; 3],
    pub boot: f32,
    pub r: f32,
    pub toes: Vec<(f32, f32)>,
    pub toe_r: f32,
    pub claw: f32,
    pub col: u32,
    pub claw_col: u32,
    #[serde(default)]
    pub web: bool,
}

#[derive(Clone, Deserialize)]
pub struct Bird {
    pub head: [f32; 2],
    pub neck: Vec<[f32; 4]>,
    pub torso: Vec<[f32; 4]>,
    pub skull: Vec<[f32; 4]>,
    #[serde(default)]
    pub blobs: Vec<Blob>,
    pub eye: Eye,
    #[serde(default)]
    pub ring: Option<(u32, f32)>,
    pub bill: Bill,
    pub wing: Wing,
    pub tail: Tail,
    pub leg: Leg,
    #[serde(default)]
    pub crest: Option<f32>,
    #[serde(default)]
    pub lace: Option<u32>,
    #[serde(default)]
    pub patch: Option<u32>,
    #[serde(skip)]
    pub trim: Option<fn(&Spot) -> f32>,
    #[serde(skip)]
    pub speckle: Option<(u32, fn(&Spot) -> f32)>,
    pub fur: [f32; 3],
    pub plume: f32,
    #[serde(skip, default = "default_bird_coat")]
    pub coat: fn(&Spot) -> Pelt,
    #[serde(skip, default = "default_bird_quill")]
    pub quill: fn(&Quill) -> Vec3,
}

fn along(list: &[[f32; 4]], t: f32) -> [f32; 4] {
    let x = t.clamp(0.0, 1.0) * (list.len() - 1) as f32;
    let i = (x as usize).min(list.len() - 2);
    let f = x - i as f32;
    let g = |k: isize, c: usize| list[(i as isize + k).clamp(0, list.len() as isize - 1) as usize][c];
    std::array::from_fn(|c| {
        let (a, b, d, e) = (g(-1, c), g(0, c), g(1, c), g(2, c));
        0.5 * (2.0 * b + (d - a) * f + (2.0 * a - 5.0 * b + 4.0 * d - e) * f * f + (3.0 * b - a - 3.0 * d + e) * f * f * f)
    })
}

fn section(list: &[[f32; 4]], z: f32) -> f32 {
    (0..=240).map(|i| i as f32 / 240.0).min_by(|a, b| (along(list, *a)[0] - z).abs().total_cmp(&(along(list, *b)[0] - z).abs())).unwrap()
}

fn ray(list: &[[f32; 4]], sx: f32, t: f32, a: f32) -> (Vec3, Vec3, Vec3, [f32; 2]) {
    let [z, y, rx, ry] = along(list, t);
    let (b, c) = (along(list, t - 0.04), along(list, t + 0.04));
    let up = Vec3::new(0.0, c[0] - b[0], b[1] - c[1]).normalize_or(Vec3::Y);
    (Vec3::new(0.0, y, z), Vec3::X * sx * a.cos() + up * a.sin(), up, [rx.max(0.004), ry.max(0.004)])
}

fn hull(list: &[[f32; 4]], sx: f32, t: f32, a: f32) -> (Vec3, Vec3, f32) {
    let (c, _, up, [rx, ry]) = ray(list, sx, t, a);
    let n = (Vec3::X * (sx * a.cos() / rx) + up * (a.sin() / ry)).normalize();
    (c + Vec3::X * (sx * rx * a.cos()) + up * (ry * a.sin()), n, (rx * a.sin()).hypot(ry * a.cos()).max(0.012))
}

struct Vane<'a> {
    width: &'a dyn Fn(f32) -> f32,
    blunt: f32,
    square: f32,
    relief: f32,
    camber: f32,
    shaft: usize,
    grid: (usize, usize),
    col: &'a dyn Fn(f32, f32) -> Vec3,
    hold: &'a dyn Fn(&mut Sheet, Vec3),
}

const LOOSE: &dyn Fn(&mut Sheet, Vec3) = &|_, _| ();

fn taper(s: f32, blunt: f32, square: f32) -> f32 {
    let tip = ((s - (1.0 - blunt)) / blunt).clamp(0.0, 1.0);
    (0.4 + 0.6 * step(0.0, 0.35, s)) * (1.0 - tip.powf(square)).max(0.0).powf(1.0 / square)
}

fn spread(w: f32) -> f32 {
    w.signum() * (1.0 - (1.0 - w.abs()).powf(2.4))
}

fn vane(sheet: &mut Sheet, at: &dyn Fn(f32, f32) -> (Vec3, Vec3), v: &Vane) {
    let (rows, cols) = v.grid;
    let half = |s: f32| (v.width)(s) * 0.5 * taper(s, v.blunt, v.square);
    let grid: Vec<(Vec3, Vec3, f32, f32)> = (0..=rows)
        .flat_map(|i| {
            let s = 1.0 - (1.0 - i as f32 / rows as f32).powf(1.6);
            (0..=cols).map(move |j| (s, spread(j as f32 / cols as f32 * 2.0 - 1.0)))
        })
        .map(|(s, w)| {
            let (p, n) = at(s, w * half(s));
            (p + n * ((v.width)(s) * v.camber * (1.0 - w * w) * (1.0 - 0.4 * s)), n, s, w)
        })
        .collect();
    let c = cols + 1;
    let base = sheet.geo.mark() as u32;
    for i in 0..=rows {
        for j in 0..=cols {
            let (p, n, s, w) = grid[i * c + j];
            let du = grid[(i + 1).min(rows) * c + j].0 - grid[i.saturating_sub(1) * c + j].0;
            let dv = grid[i * c + (j + 1).min(cols)].0 - grid[i * c + j.saturating_sub(1)].0;
            let m = du.cross(dv).normalize_or(n);
            let m = if m.dot(n) < 0.0 { -m } else { m };
            let shade = (0.82 + 0.18 * step(0.3, 0.9, s)) * if j == v.shaft { 0.9 } else { 1.0 };
            sheet.vertex(p, (m * v.relief + n).normalize_or(n), (v.col)(s, w) * shade);
            (v.hold)(sheet, p);
        }
    }
    for i in 0..rows as u32 {
        for j in 0..cols as u32 {
            let a = base + i * c as u32 + j;
            let q = [a, a + c as u32, a + c as u32 + 1, a + 1];
            sheet.geo.face([q[0], q[1], q[2]]);
            sheet.geo.face([q[0], q[2], q[3]]);
        }
    }
}

struct Flight {
    row: Row,
    u: f32,
    f: f32,
    root: Vec2,
    tip: Vec2,
    gap: [f32; 2],
}

struct Beak<'a> {
    b: &'a Bill,
    path: Vec<(Vec3, Vec3)>,
}

impl Beak<'_> {
    fn new(b: &Bill, base: Vec3) -> Beak<'_> {
        let n = 32;
        let mut p = base;
        let path = (0..=n)
            .map(|i| {
                let s = i as f32 / n as f32;
                let th = b.bend * s.powf(1.3) + b.hook * step(0.72, 1.0, s);
                let dir = Vec3::new(0.0, -th.sin(), -th.cos());
                let here = p;
                p += dir * (b.len / n as f32);
                (here, dir)
            })
            .collect();
        Beak { b, path }
    }

    fn line(&self, s: f32) -> (Vec3, Vec3) {
        let n = self.path.len() - 1;
        let x = s.clamp(0.0, 1.0) * n as f32;
        let i = (x as usize).min(n - 1);
        let (a, b) = (self.path[i], self.path[i + 1]);
        let dir = a.1.lerp(b.1, x - i as f32).normalize();
        (a.0.lerp(b.0, x - i as f32) + dir * (s.min(0.0) * self.b.len), dir)
    }

    fn swell(&self, s: f32, taper: f32) -> f32 {
        let s = s.clamp(0.0, 1.0);
        ((1.0 - self.b.tip) * (1.0 - s.powf(taper)) + self.b.tip) * (1.0 - s.powf(20.0)).max(0.0).sqrt()
    }

    fn upper(&self, s: f32, th: f32) -> (Vec3, Vec3) {
        let b = self.b;
        let (c, dir) = self.line(s);
        let up = Vec3::new(0.0, -dir.z, dir.y);
        let (w, h) = (b.w * self.swell(s, b.taper * 0.7), b.h * self.swell(s, b.taper));
        let (x, y) = (th.cos(), th.sin());
        let y = if y > 0.0 { y.powf(0.9) * h } else { y * h * 0.14 };
        let p = c + Vec3::X * (w * x) + up * y;
        (p, (Vec3::X * (x / w.max(1e-4)) + up * (th.sin() / h.max(1e-4))).normalize())
    }

    fn lower(&self, s: f32, th: f32) -> Vec3 {
        let b = self.b;
        let (c, dir) = match b.scoop {
            Some(rise) => {
                let (c, _) = self.line(0.0);
                let dir = Vec3::new(0.0, rise * s * s - 0.15, -1.0).normalize();
                (c + dir * (s * b.len * b.reach) - Vec3::Y * b.low * 0.1, Vec3::NEG_Z)
            }
            None => self.line(s * b.reach),
        };
        let up = Vec3::new(0.0, -dir.z, dir.y);
        let k = self.swell(s, b.taper);
        let d = b.low * (k + b.gony * band(0.6, 0.74, 0.16, s) * k.sqrt());
        let w = b.w * 0.9 * self.swell(s, b.taper * 0.7);
        let y = if th.sin() < 0.0 { th.sin() * d } else { th.sin() * d.min(b.h * self.swell(s * b.reach, b.taper)) * 0.35 };
        c + Vec3::X * (w * th.cos()) + up * y
    }
}

impl Bird {
    pub fn built(mut self, b: Build) -> Bird {
        let g = 1.0 + (b.girth - 1.0) * 0.5;
        for s in &mut self.torso {
            s[2] *= g;
            s[3] *= 1.0 + (g - 1.0) * 0.6;
        }
        self
    }

    fn joints(&self) -> Vec<Joint> {
        let at = |parent: i16, p: Vec3| Joint { parent, at: p, rot: Quat::IDENTITY };
        let head = Vec3::new(0.0, self.head[0], self.head[1]);
        let n = self.neck.last().unwrap();
        let mut out = vec![
            at(-1, Vec3::new(0.0, self.torso[2][1], self.torso[2][0])),
            at(0, Vec3::new(0.0, n[1], n[0])),
            at(1, head),
            at(2, head + Vec3::new(0.0, self.bill.at[0], self.bill.at[1])),
            at(0, Vec3::new(0.0, self.tail.at[0], self.tail.at[1])),
        ];
        let t = section(&self.torso, self.wing.from + 0.07);
        let shoulder = |sx: f32| {
            let (p, n, _) = hull(&self.torso, sx, t, 0.72);
            p - n * 0.035
        };
        for sx in [-1.0, 1.0, -1.0, 1.0] {
            out.push(at(0, shoulder(sx)));
        }
        for (i, sx) in [-1.0, 1.0].into_iter().enumerate() {
            out.push(at(ARM as i16 + i as i16, shoulder(sx) + Vec3::new(sx * self.wing.span * 0.42, 0.0, -0.03)));
        }
        for (i, sx) in [-1.0, 1.0].into_iter().enumerate() {
            let l = &self.leg;
            let base = LEG as i16 + i as i16 * 3;
            out.push(at(0, Vec3::new(l.hip[0] * sx, l.hip[1], l.hip[2])));
            out.push(at(base, Vec3::new(l.hip[0] * sx, l.heel[0], l.heel[1])));
            out.push(at(base + 1, Vec3::new(l.hip[0] * sx, l.toe_r, l.foot)));
        }
        out
    }

    fn field(&self, joints: &[Joint]) -> Field {
        let mut f = Field::default();
        let head = joints[HEAD as usize].at;
        let [fh, fnk, ft] = self.fur;
        let knots = |list: &[[f32; 4]], o: Vec3| list.iter().map(|s| Knot(o + Vec3::new(0.0, s[1], s[0]), s[2], s[3])).collect::<Vec<_>>();
        let base = Chain { bone: &|_| BODY, part: Part::Torso, s: (0.0, 1.0), k: 0.05, fur: (ft, ft), lift: 0.12, up: Vec3::Y, per: 5 };
        f.chain(&knots(&self.rump(), Vec3::ZERO), Chain { bone: &|t| if t < 0.72 { BODY } else { TAIL }, fur: (ft, ft * 0.45), ..base });
        f.chain(&knots(&self.neck, Vec3::ZERO), Chain { bone: &|t| if t < 0.06 { HEAD } else if t < 0.85 { NECK } else { BODY }, part: Part::Neck, fur: (fnk * 0.7, fnk), lift: 0.3, up: Vec3::Z, per: 8, ..base });
        f.chain(&knots(&self.skull, head), Chain { bone: &|_| HEAD, part: Part::Head, fur: (fh * 0.6, fh), k: 0.035, ..base });
        for l in &self.blobs {
            let o = if l.bone == HEAD { head } else { Vec3::ZERO };
            for sx in if l.p[0] == 0.0 { &[1.0_f32][..] } else { &[-1.0, 1.0] } {
                f.blob(o + Vec3::new(l.p[0] * sx, l.p[1], l.p[2]), Vec3::from(l.r), Quat::IDENTITY, l.bone, Chain { part: l.part, k: l.k, fur: (l.fur, l.fur), lift: l.lift, up: Vec3::Z, ..base });
            }
        }
        for i in 0..2 {
            let b = LEG + i * 3;
            let (hip, heel) = (joints[b as usize].at, joints[b as usize + 1].at);
            let [top, mid, low] = self.leg.thigh;
            let knots = [Knot(hip + Vec3::Y * 0.03, top, top * 1.25), Knot(hip.lerp(heel, 0.4 * self.leg.boot), mid, mid * 1.25), Knot(hip.lerp(heel, self.leg.boot), low, low * 1.1)];
            f.chain(&knots, Chain { bone: &|t| if t < 0.25 { BODY } else { b }, part: Part::Leg, k: 0.06, fur: (ft * 0.8, ft * 0.5), lift: 0.3, up: Vec3::Z, per: 6, ..base });
        }
        f
    }

    fn rump(&self) -> Vec<[f32; 4]> {
        let t = &self.tail;
        let mut out = self.torso.clone();
        let end = out.last_mut().unwrap();
        end[3] = end[3].max(0.04);
        let from = (end[0] - t.at[1]) / t.pitch.cos();
        let to = (t.len * 0.5).min(0.19).max(from + 0.06);
        for (k, w, h) in [(0.5, 0.33, 0.026), (1.0, 0.2, 0.014)] {
            let reach = from + (to - from) * k;
            out.push([t.at[1] + t.pitch.cos() * reach, t.at[0] + t.pitch.sin() * reach, t.width * w, h]);
        }
        out
    }

    fn mantle(&self) -> Vec<[f32; 4]> {
        let w = &self.wing;
        let rump = self.rump();
        let rest = |z: f32| self.tail.at[0] + self.tail.pitch.tan() * (z - self.tail.at[1]) + w.tip[1];
        let edge = along(&rump, section(&rump, w.from + (w.tip[0] - w.from) * 0.4));
        let end = rump[rump.len() - 1];
        (0..=14)
            .map(|i| {
                let f = i as f32 / 14.0;
                let z = w.from + (w.tip[0] - w.from) * f;
                let [_, y, rx, ry] = along(&rump, section(&rump, z));
                let (k, g) = (step(0.3, 0.85, f), ((f - 0.4) / 0.6).max(0.0));
                let l = |a: f32, b: f32| a + (b - a) * k;
                let blade = 1.0 - g.powf(1.15);
                let puff = 0.003 + 0.010 * step(0.05, 0.25, f) * step(0.95, 0.75, f);
                let inside = step(end[0] + 0.03, end[0] - 0.02, z);
                [z, l(y, rest(z) + (edge[1] - rest(edge[0])) * (1.0 - g).powf(1.7)), l(rx, 0.006 + edge[2] * 0.36 * blade).max(rx * inside) + puff, l(ry, 0.016 + edge[3] * 0.62 * blade).max(ry * inside) + puff]
            })
            .collect()
    }

    pub fn model(&self) -> Model {
        let joints = self.joints();
        let head = joints[HEAD as usize].at;
        let mut f = self.field(&joints);
        let eyes: Sockets = self.eye.sockets(&mut f, head, HEAD);
        let (first, last) = (self.torso[0], self.torso[self.torso.len() - 1]);
        let rear = Vec3::new(0.0, last[1] - first[1], last[0] - first[0]).normalize();
        let up = Vec3::new(0.0, rear.z, -rear.y);
        let (mid, chest) = (joints[BODY as usize].at, Vec3::new(0.0, self.torso[1][1], self.torso[1][0]));
        let spot = Frame { head, chest, mid, rear, up };
        let coat = |s: &Site| {
            let c = (self.coat)(&spot.at(s));
            if s.is(Part::Head) > 0.3 { self.eye.line(c, s.p, &eyes) } else { c }
        };
        let (lo, hi) = f.bounds();
        let pad = Vec3::splat(0.02);
        let wide = self.skull.iter().map(|s| s[2].max(s[3])).fold(0.0, f32::max) + 0.02;
        let front = self.skull[0][0];
        let (a, b) = self.neck.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), k| {
            let (c, r) = (Vec3::new(0.0, k[1], k[0]), Vec3::splat(k[2].max(k[3])));
            (a.min(c - r), b.max(c + r))
        });
        let mut zones = vec![
            Zone { min: lo - pad, max: hi + pad, h: 0.013 },
            Zone { min: a - pad, max: b + pad, h: 0.008 },
            Zone { min: head + Vec3::new(-wide, -wide, front - 0.02), max: head + Vec3::new(wide, wide * 1.2, self.skull.last().unwrap()[0] + 0.02), h: wide * 0.055 },
        ];
        zones.extend(self.eye.zones(&eyes));
        let mut surface = f.surface(&zones);
        for s in surface.iter_mut().flat_map(|(sites, _)| sites) {
            let d = eyes.iter().map(|(e, _)| e.distance(s.p)).fold(1.0, f32::min);
            s.fur *= step(self.eye.r * 1.2, self.eye.r * 1.35, d) * (0.5 + 0.5 * step(self.eye.r * 1.3, self.eye.r * 2.4, d)) * self.trim.map_or(1.0, |trim| trim(&spot.at(s)));
        }
        let mut coarse = f.surface(&[zones[0], zones[2]].map(|z| Zone { h: z.h * 2.2, ..z }));
        let groom = Groom { cover: 2.3, width: self.plume, rough: 0.08, profile: VANE, shade: 0.02, root: 0.94 };
        let (mut near, mut far, mut down) = (Sheet::default(), Sheet::default(), Sheet::default());
        let mantle = self.mantle();
        for (sheet, surface, detail) in [(&mut near, &mut surface, true), (&mut far, &mut coarse, false)] {
            let grid = if detail { (12, 4) } else { (4, 2) };
            sheet.skin(surface, &coat);
            self.beak(sheet, head, detail);
            self.folded(sheet, &mantle, grid);
            self.scapulars(sheet, &mantle, grid);
            self.rectrices(sheet, (grid.0 * 3 / 2, grid.1 * 3 / 2));
            self.feet(sheet, &joints, detail);
            self.crown(sheet, &f, head);
            self.patch(sheet, &f, &eyes);
            self.lace(sheet, &mantle, grid);
        }
        down.tufts(&surface, &groom, &coat);
        self.speckle(&mut down, &surface, &spot);
        far.tufts(&coarse, &Groom { cover: 0.35, width: groom.width * 2.2, ..groom }, &coat);
        let mut air = Sheet::default();
        self.spread(&mut air, &joints);
        let mut wet = Sheet::default();
        self.eye.balls(&mut wet, &eyes);
        wet.rigid(HEAD);
        for (c, rot) in eyes {
            far.ball(c, Vec3::splat(self.eye.r * 1.1), Quat::IDENTITY, 4, 6, &|_| hex(0x0c0a09));
            if let Some((col, at)) = self.ring {
                let r = self.eye.r;
                let pts: Vec<_> = (0..=28)
                    .map(|i| {
                        let (s, o) = (i as f32 / 28.0 * TAU).sin_cos();
                        (c + rot * Vec3::new(o * r * at, s * r * at * 0.74 * self.eye.open, r * (0.9 * at - 0.145)), r * 0.06, r * 0.06)
                    })
                    .collect();
                near.tube(&pts, 6, rot * Vec3::Z, &|_, _| hex(col));
            }
        }
        near.rigid(HEAD);
        far.rigid(HEAD);
        Model { near, air: Some(air), coat: down, far, wet, joints }
    }

    fn beak(&self, sheet: &mut Sheet, head: Vec3, detail: bool) {
        let b = &self.bill;
        let beak = Beak::new(b, head + Vec3::new(0.0, b.at[0], b.at[1]));
        let grid = if detail { (30, 24) } else { (8, 8) };
        let mark = |c: Vec3, s: f32, lower: bool| match b.mark {
            Some((from, to, col, both)) if both || lower => c.lerp(hex(col), band(from, to, 0.025, s)),
            _ => c,
        };
        let (uc, lc) = (b.upper_col.map(hex), b.lower_col.map(hex));
        let grade = |c: [Vec3; 2], s: f32| c[0].lerp(c[1], step(b.fade[0], b.fade[1], s));
        let start = -0.12;
        sheet.shell(grid.0, grid.1, false, &|u, v| {
            let (s, th) = (1.0 - (1.0 - start) * (1.0 - u).powf(1.4), v * TAU);
            (beak.upper(s, th).0, mark(grade(uc, s), s, false) * (0.72 + 0.28 * step(-0.02, 0.22, th.sin())))
        });
        if detail {
            for sx in [-1.0_f32, 1.0] {
                if let Some([s, th, len, tall]) = b.nare {
                    let th = th * PI;
                    let (p, n) = beak.upper(s, if sx > 0.0 { th } else { PI - th });
                    let dir = beak.line(s).1;
                    let rot = Quat::from_mat3(&Mat3::from_cols(n, dir.cross(n).normalize(), dir));
                    sheet.ball(p - n * b.w * 0.05, Vec3::new(b.w * 0.13, tall * b.h, len * b.len), rot, 6, 10, &|_| hex(0x050404));
                }
            }
            if let Some((reach, col)) = b.bristle {
                let mut rng = Rng(77);
                for row in 0..5 {
                    for i in 0..26 {
                        let th = PI * (0.06 + 0.88 * (i as f32 + rng.unit()) / 26.0);
                        let s = reach * (row as f32 * 0.14 - 0.35 + 0.1 * rng.unit());
                        let len = reach * (0.5 + 0.25 * rng.unit());
                        let ((p, n), (q, m)) = (beak.upper(s, th), beak.upper(s + len, th + 0.12 * rng.signed()));
                        let (p, q) = (p - n * 0.0006, q + m * (0.0012 + 0.0016 * rng.unit()));
                        let c = hex(col) * (0.85 + 0.3 * rng.unit());
                        sheet.blade(p, (q - p).normalize(), n, p.distance(q), b.w * 0.16, 0.02, PLUME, [c, c]);
                    }
                }
            }
        }
        if let Some((reach, thick, col)) = b.cere {
            sheet.shell(12, 16, false, &|u, v| {
                let s = -0.06 + (reach + 0.06) * u;
                let th = PI * (0.5 + (v - 0.5) * (0.86 - 0.3 * u * u));
                let (p, n) = beak.upper(s, th);
                let x = v * 2.0 - 1.0;
                let round = ((1.0 - x * x) * (1.0 - u.powi(3))).max(0.0).sqrt();
                let cleft = 1.0 - 0.45 * (-(x * x) * 26.0).exp() * step(0.0, 0.5, u);
                (p + n * (thick * round * cleft - 0.001), hex(col) * (0.82 + 0.18 * round * cleft))
            });
        }
        sheet.rigid(HEAD);
        sheet.shell(grid.0, grid.1, false, &|u, v| {
            let (s, th) = (1.0 - (1.0 - start) * (1.0 - u).powf(1.4), v * TAU);
            (beak.lower(s.max(0.0), th) + beak.line(0.0).1 * (s.min(0.0) * b.len), mark(grade(lc, s), s * b.reach, true) * (0.72 + 0.28 * step(0.1, -0.5, th.sin())))
        });
        sheet.rigid(JAW);
    }

    fn folded(&self, sheet: &mut Sheet, mantle: &[[f32; 4]], grid: (usize, usize)) {
        let w = &self.wing;
        let rump = self.rump();
        let (first, last) = (mantle[0][0], mantle[mantle.len() - 1][0]);
        let girth: Vec<_> = (0..=64).map(|i| along(&rump, section(&rump, first + (last - first) * i as f32 / 64.0))).collect();
        let flank = |p: Vec3| {
            let g = (p.z - first) / (last - first);
            let [z, y, rx, ry] = along(&girth, g);
            let (b, c) = (along(&girth, g - 0.03), along(&girth, g + 0.03));
            let lean = 1.0_f32.hypot((c[1] - b[1]) / (c[0] - b[0]).max(1e-3));
            let pad = 0.011 + 0.013 * step(0.18, 0.0, (p.z - self.leg.hip[2]).abs());
            let r = if p.z > z + 0.02 { Vec2::splat(1e-3) } else { Vec2::new(rx + pad, (ry + 0.009) * lean) };
            let from = Vec2::new(p.x, p.y - y);
            let d = (from / r).length().max(0.1);
            let q = from * (0.5 * (d + 1.0 + ((d - 1.0).powi(2) + 0.0004).sqrt()) / d);
            Vec3::new(q.x, y + q.y, p.z)
        };
        for (side, sx) in [-1.0_f32, 1.0].into_iter().enumerate() {
            let mut feather = |row: Row, u: f32, t: f32, from: [f32; 2], to: [f32; 2], width: f32, [near, far, lap]: [f32; 3], blunt: f32, next: f32| {
                let flight = matches!(row, Row::Primary | Row::Secondary | Row::Tertial);
                let settle = |s: f32| if row == Row::Tertial { 1.0 - 0.7 * (1.0 - u) * step(0.86, 1.0, s) } else { 1.0 };
                let at = |s: f32, x: f32| {
                    let t = from[0] + (to[0] - from[0]) * s;
                    let low = w.low[0] + (w.low[1] - w.low[0]) * t.clamp(0.0, 1.0);
                    let arc = FRAC_PI_2 - low;
                    let a = low + arc * (from[1] + (to[1] - from[1]) * s);
                    let (_, _, spin) = hull(mantle, sx, if row == Row::Tertial { 0.45 } else { t }, a);
                    let shown = next * arc - (w.width * width * 0.5 - 0.004) / spin;
                    let inner = ((1.59 - a) * spin / (w.width * width * 0.5)).clamp(0.0, 1.0);
                    let a = a + (if x > 0.0 { x * inner } else { x } / spin).min(shown + step(0.8, 0.95, s));
                    let v = (a - low) / arc;
                    let (p, n, _) = hull(mantle, sx, t, a);
                    let p = flank(p);
                    let tuck = 0.046 * step(0.18, -0.04, t - 0.17 * v) + if row == Row::Primary { 0.0 } else { 0.036 * step(0.05, -0.12, v) } + if flight { 0.0 } else { 0.034 * step(0.4, 0.74, v) };
                    (p + n * ((near + (far - near) * s) * (1.0 - 0.75 * step(0.45, 0.75, v)) + lap * settle(s) - tuck), n)
                };
                let (shade, grid) = if flight { (if row == Row::Tertial { 0.1 } else { 0.2 }, grid) } else { (0.1, (grid.0 * 3 / 4, grid.1)) };
                let seed = noise(Vec3::new(u * 91.7, t * 37.1, 1.7 * sx));
                vane(sheet, &at, &Vane { width: &|_| width * w.width, blunt, square: 2.0, relief: 0.8, camber: 0.0, shaft: grid.1 / 2, grid, col: &|s, v| (self.quill)(&Quill { row, u, t, seed, lane: 0.0, s, v, under: false, open: false }) * (1.0 - shade * (step(-1.0, -0.3, v) - 0.4 * step(0.85, 1.0, s))), hold: LOOSE });
            };
            for i in 0..7 {
                let u = i as f32 / 6.0;
                let end = 1.0 - w.primaries * u.powf(0.85);
                feather(Row::Primary, u, 0.0, [0.42, 0.12 + 0.18 * u], [end, 0.30 + 0.56 * u], 1.0, [-0.004 - 0.011 * u, 0.0, 0.004 + 0.0019 * i as f32], 0.3, 9.0);
            }
            for i in 0..9 {
                let u = i as f32 / 8.0;
                feather(Row::Secondary, u, 0.0, [0.12 + 0.18 * u, 0.06 + 0.5 * u], [0.61 + 0.05 * u, 0.08 + 0.52 * u], 1.25, [0.002, 0.007, 0.0011 * i as f32], 0.12, 0.065);
            }
            for i in 0..4 {
                let u = i as f32 / 3.0;
                feather(Row::Tertial, u, 0.0, [0.28, 0.57 + 0.31 * u], [0.74 - 0.07 * u, 0.57 + 0.33 * u], 1.3, [0.003, 0.003, 0.0130 + 0.001 * i as f32], 0.28, 9.0);
            }
            let slant = |base: f32, u: f32| base + 0.21 * u;
            for i in 0..13 {
                let u = i as f32 / 12.0;
                feather(Row::Greater, u, 0.0, [slant(0.05, u), 0.02 + 0.71 * u], [slant(0.30, u), 0.01 + 0.75 * u], 1.1, [0.005, 0.005, 0.0105 + 0.0010 * i as f32], 0.2, if i < 12 { 0.062 } else { 9.0 });
            }
            for i in 0..14 {
                let u = i as f32 / 13.0;
                feather(Row::Median, u, 0.5, [slant(0.05, u), 0.02 + 0.71 * u], [slant(0.195, u), 0.01 + 0.75 * u], 0.95, [0.006, 0.006, 0.0165 + 0.0006 * i as f32], 0.35, 9.0);
            }
            for r in 0..6 {
                for i in 0..15 {
                    let u = (i as f32 + 0.5 * (r % 2) as f32) / 14.5;
                    let t = slant(0.145 - 0.034 * r as f32, u);
                    feather(Row::Lesser, u, 1.0 + r as f32 / 5.0, [t - 0.085, 0.01 + 0.74 * u], [t, 0.01 + 0.75 * u], 0.85, [0.004, 0.008, 0.0185 + 0.0016 * r as f32 + 0.0006 * i as f32], 0.5, 9.0);
                }
            }
            sheet.rigid(FOLD + side as u16);
        }
    }

    fn scapulars(&self, sheet: &mut Sheet, mantle: &[[f32; 4]], grid: (usize, usize)) {
        let width = self.wing.width * 0.95;
        let wide = mantle.iter().map(|m| m[2]).fold(0.0, f32::max);
        for (side, sx) in [-1.0_f32, 1.0].into_iter().enumerate() {
            let hold = |sheet: &mut Sheet, p: Vec3| {
                let tuck = 0.28 * step(0.45, 0.95, sx * p.x / wide);
                sheet.bind([BODY, FOLD + side as u16, 0, 0], [1.0 - tuck, tuck, 0.0, 0.0]);
            };
            for r in (0..9).rev() {
                for i in 0..12 {
                    let u = (i as f32 + 0.5 * (r % 2) as f32) / 11.5;
                    let k = r as f32 / 8.0;
                    let (bow, low) = (0.05 * (u * PI).sin(), 0.58 + 0.10 * k);
                    let place = |s: f32| (0.10 + 0.43 * k + bow - 0.14 * (1.0 - s), low + (FRAC_PI_2 - low) * u);
                    let at = |s: f32, x: f32| {
                        let (t, a) = place(s);
                        let (_, _, spin) = hull(mantle, sx, t, a);
                        let (p, n, _) = hull(mantle, sx, t, a + x / spin);
                        (p + n * ((0.013 + 0.016 * s.min(0.7) + 0.0005 * (8 - r) as f32 + 0.0004 * i as f32) * step(-0.05, 0.36, t) - 0.026 * step(0.18, -0.04, t)), n)
                    };
                    let (t, a) = place(0.8);
                    let slide = width * 0.5 / (hull(mantle, sx, t, a).2 * (FRAC_PI_2 - low));
                    let seed = noise(Vec3::new(u * 91.7, k * 37.1, 2.9 * sx));
                    vane(sheet, &at, &Vane { width: &|_| width, blunt: 0.45, square: 2.0, relief: 0.8, camber: 0.0, shaft: grid.1 / 2, grid: (grid.0 * 3 / 4 + 1, grid.1 * 3 / 2), col: &|s, v| {
                        let (t, _) = place(s);
                        let u = u + v * slide * taper(s, 0.45, 2.0);
                        let lane = hull(mantle, sx, t, low + (FRAC_PI_2 - low) * u).0.x;
                        (self.quill)(&Quill { row: Row::Scapular, u, t: k - (1.0 - s) * 0.326 + (bow - 0.05 * (u.min(1.0) * PI).sin()) / 0.43, seed, lane, s, v, under: false, open: false })
                    }, hold: &hold });
                }
            }
        }
        sheet.rigid(BODY);
    }

    fn edge(&self, f: f32) -> f32 {
        -0.24 * self.wing.chord * if f < 0.42 { (f.max(0.0) / 0.42 * FRAC_PI_2).sin() } else { ((f - 0.42) / 0.3 * FRAC_PI_2).cos() }
    }

    fn flights(&self) -> Vec<Flight> {
        let w = &self.wing;
        let wrist = Vec2::new(0.42 * w.span, self.edge(0.42) + 0.12 * w.chord);
        let mut out: Vec<Flight> = Vec::new();
        let mut add = |row, u, f: f32, deep: f32, tip: Vec2| out.push(Flight { row, u, f, root: Vec2::new(f * w.span, self.edge(f) + deep * w.chord), tip, gap: [0.0; 2] });
        for i in 0..5 {
            let q = i as f32 / 4.0;
            let f = -0.03 + 0.035 * q;
            add(Row::Tertial, 1.0 - q, f, 0.16, Vec2::new((f - 0.01) * w.span, w.chord * (0.56 + 0.40 * q.powf(0.7))));
        }
        for i in 0..10 {
            let q = i as f32 / 9.0;
            let f = 0.035 + 0.365 * q;
            add(Row::Secondary, 1.0 - q, f, 0.16, Vec2::new((f + 0.02 * q) * w.span, wrist.y * q + w.chord * (1.0 - 0.02 * q)));
        }
        for i in 0..10 {
            let q = i as f32 / 9.0;
            let ang = 1.46 - 1.34 * q.powf(0.9);
            let (hand, e) = (w.span * 0.58, w.round);
            let rho = 1.0 / ((ang.cos() / hand).powf(e) + (ang.sin() / w.chord).powf(e)).powf(1.0 / e);
            add(Row::Primary, 1.0 - q, 0.425 + 0.2 * q.powf(0.9), 0.14 - 0.08 * q, wrist + Vec2::new(ang.cos(), ang.sin()) * rho);
        }
        for k in 0..out.len() {
            let (a, b) = (k.saturating_sub(1), (k + 1).min(out.len() - 1));
            let d = (out[k].tip - out[k].root).normalize();
            let across = |p: Vec2, q: Vec2| d.perp_dot(q - p).abs() / (b - a) as f32;
            out[k].gap = [across(out[a].root, out[b].root), across(out[a].tip, out[b].tip)];
        }
        out
    }

    fn spread(&self, sheet: &mut Sheet, joints: &[Joint]) {
        let w = &self.wing;
        let flights = self.flights();
        let reach = |f: f32| if f > 0.415 { (0.66 - f) / 0.24 } else { 1.0 - f / 0.45 };
        let depth = |f: f32| w.chord * (0.36 - 0.22 * step(0.3, 0.66, f));
        let body = |x: f32, z: f32| {
            let f = (x / w.span).clamp(-0.1, 0.72);
            let b = (z - self.edge(f)) / depth(f);
            let k = if b < 0.3 { (1.0 - (1.0 - (b / 0.3).max(0.0)).powi(2)).max(0.0).sqrt() } else { 1.0 - step(0.3, 1.5, b) };
            (0.075 * w.chord * (1.0 - step(-0.05, 0.75, f)) + 0.02 * w.chord) * k
        };
        let camber = |x: f32, z: f32| 0.03 * (x / w.span * PI).sin().max(0.0) - 0.06 * (z / w.chord).max(0.0).powi(2) * w.chord;
        for (side, sx) in [-1.0_f32, 1.0].into_iter().enumerate() {
            let root = joints[ARM as usize + side].at;
            let hold = |sheet: &mut Sheet, p: Vec3| {
                let h = step(0.34, 0.5, (p.x - root.x).abs() / w.span);
                sheet.bind([ARM + side as u16, HAND + side as u16, 0, 0], [1.0 - h, h, 0.0, 0.0]);
            };
            for seg in 0..8 {
                let (from, to) = (-0.1 + 0.1 * seg as f32, 0.1 * seg as f32);
                sheet.shell(2, 18, sx > 0.0, &|u, v| {
                    let f = from + (to - from) * u;
                    let th = v * TAU;
                    let z = self.edge(f) + depth(f) * (0.48 - 0.5 * th.cos());
                    let x = f * w.span;
                    let c = (self.quill)(&Quill { row: if f > 0.415 { Row::Cover } else { Row::Lesser }, u: reach(f), t: 1.5, seed: 0.5, lane: 0.0, s: 0.4, v: 0.0, under: th.sin() < 0.0, open: true });
                    (root + Vec3::new(sx * x, camber(x, z) + body(x, z) * 0.85 * th.sin().signum() * th.sin().abs().sqrt(), z), c * 0.9)
                });
                hold(sheet, root + Vec3::X * ((from + to) * 0.5 * w.span));
            }
            let feather = |sheet: &mut Sheet, row: Row, [u, t, f]: [f32; 3], from: Vec2, to: Vec2, width: &dyn Fn(f32) -> f32, shown: &dyn Fn(f32) -> f32, off: f32, [blunt, square, curl]: [f32; 3]| {
                let d = (to - from).normalize();
                let len = from.distance(to);
                let inner = Vec2::new(-d.y, d.x);
                let flight = matches!(row, Row::Primary | Row::Secondary | Row::Tertial);
                for under in [false, true] {
                    let (sign, n) = if under { (-1.0, Vec3::NEG_Y) } else { (1.0, Vec3::Y) };
                    let at = |s: f32, x: f32| {
                        let q = from + d * (len * s) + inner * (x.min(shown(s)) + curl * len * s * s);
                        let q = Vec2::new(q.x, if flight { q.y } else { q.y.max(self.edge(q.x / w.span) + 0.004) });
                        let lay = if flight { 0.0005 * sign - 0.004 * x } else { sign * (body(q.x, q.y) + off * (0.35 + 0.65 * s)) - 0.012 * x };
                        (root + Vec3::new(sx * q.x, camber(q.x, q.y) + lay, q.y), n)
                    };
                    let (shaft, grid) = if flight { (if row == Row::Primary { 1 } else { 2 }, (14, 4)) } else if matches!(row, Row::Greater | Row::Median) { (2, (6, 4)) } else { (1, (5, 2)) };
                    vane(sheet, &at, &Vane { width, blunt, square, relief: 0.8, camber: 0.0, shaft, grid, col: &|s, v| (self.quill)(&Quill { row, u, t, seed: noise(Vec3::new(f * 91.7, t * 37.1, 3.3)), lane: 0.0, s, v, under, open: true }), hold: &hold });
                }
            };
            let girth = |q: &Flight, s: f32| {
                let (slot, cap) = if q.row == Row::Primary { (1.0 - q.u, 0.78) } else { (0.0, 1.0) };
                ((q.gap[0] + (q.gap[1] - q.gap[0]) * s.min(cap)) * 1.75).max(w.span * 0.04) * (1.0 - 0.35 * step(0.65, 1.0, s) * slot)
            };
            for (k, q) in flights.iter().enumerate() {
                let hand = q.row == Row::Primary;
                let [a, b] = q.gap;
                let slot = if hand { 1.0 - q.u } else { 0.0 };
                let shape = if hand { [0.22 + 0.14 * slot, 2.0, 0.05 * slot] } else { [0.07, 3.0, 0.0] };
                let shown = |s: f32| {
                    let Some(p) = k.checked_sub(1).map(|k| &flights[k]) else { return 1.0 };
                    let at = q.root.lerp(q.tip, s);
                    let along = p.tip - p.root;
                    let past = (at - p.root).dot(along) / along.length_squared();
                    let gap = (at - p.root).perp_dot(along).abs() / along.length();
                    gap - girth(p, past.clamp(0.0, 1.0)) * (0.2 + 0.3 * step(0.0, 0.35, past)) + 0.010 + step(0.74, 0.88, past)
                };
                feather(sheet, q.row, [q.u, 0.0, q.f], q.root, q.tip, &|s| girth(q, s), &shown, 0.0, shape);
                let (d, len) = ((q.tip - q.root).normalize(), q.root.distance(q.tip));
                let cover = if hand { (0.46 * w.chord).min(len * 0.5) } else { 0.50 * len };
                let wide = |s: f32| ((a + (b - a) * s * cover / len) * 1.7).max(w.span * 0.036);
                feather(sheet, if hand { Row::Cover } else { Row::Greater }, [reach(q.f), 0.0, q.f], q.root - d * (0.06 * w.chord), q.root + d * cover, &wide, &|_| 1.0, 0.0065, [0.22, 2.2, 0.0]);
                if let Some(n) = flights.get(k + 1) {
                    let (f, at) = ((q.f + n.f) * 0.5, (q.root + n.root) * 0.5);
                    let wide = |_: f32| (a * 1.9).max(w.span * 0.032);
                    feather(sheet, if hand { Row::Cover } else { Row::Median }, [reach(f), 0.5, f], at - d * (0.10 * w.chord), at + d * if hand { cover * 0.5 } else { 0.29 * w.chord }, &wide, &|_| 1.0, 0.0085, [0.35, 2.0, 0.0]);
                }
            }
            let first = flights.last().unwrap();
            let (d, len) = ((first.tip - first.root).normalize(), first.root.distance(first.tip));
            let spar: Vec<_> = (0..=12)
                .map(|i| {
                    let s = i as f32 / 12.0 * 0.97;
                    let q = first.root + d * (len * s) + Vec2::new(-d.y, d.x) * (0.05 * len * s * s - girth(first, s) * 0.36 * taper(s, 0.36, 2.0));
                    let thick = 0.0065 * (1.0 - 0.8 * s);
                    (root + Vec3::new(sx * q.x, camber(q.x, q.y), q.y), thick, thick)
                })
                .collect();
            sheet.tube(&spar, 6, Vec3::Z, &|s, _| (self.quill)(&Quill { row: Row::Primary, u: 0.0, t: 0.0, seed: 0.5, lane: 0.0, s, v: -0.9, under: false, open: true }));
            hold(sheet, root + Vec3::X * w.span);
            for r in 0..4 {
                for i in 0..22 {
                    let f = -0.09 + 0.76 * (i as f32 + 0.5 * (r % 2) as f32) / 22.0;
                    let near = flights.iter().min_by(|a, b| (a.f - f).abs().total_cmp(&(b.f - f).abs())).unwrap();
                    let d = (near.tip - near.root).normalize();
                    let from = Vec2::new(f * w.span, self.edge(f) + depth(f) * (0.02 + 0.16 * (3 - r) as f32));
                    let fold = 1.0 - 0.6 * step(0.4, 0.66, f);
                    feather(sheet, if f > 0.415 { Row::Cover } else { Row::Lesser }, [reach(f), 1.0 + r as f32 / 3.0, f], from, from + d * (0.17 * w.chord * fold), &|_| w.span * 0.052 * fold, &|_| 1.0, 0.0105 + 0.0014 * r as f32 + 0.0004 * (i % 3) as f32, [0.5, 2.0, 0.0]);
                }
            }
            for i in 0..3 {
                let from = Vec2::new((0.425 - 0.006 * i as f32) * w.span, self.edge(0.42) + 0.03 * w.chord * (1 + i) as f32);
                let way = Vec2::from_angle(0.28 + 0.14 * i as f32);
                feather(sheet, Row::Cover, [reach(0.46), 1.5, 0.5], from, from + way * (w.chord * (0.44 - 0.07 * i as f32)), &|_| w.span * 0.036, &|_| 1.0, 0.014 + 0.001 * i as f32, [0.35, 2.0, 0.06]);
            }
        }
    }

    fn rectrices(&self, sheet: &mut Sheet, grid: (usize, usize)) {
        let t = &self.tail;
        let base = Vec3::new(0.0, t.at[0], t.at[1]);
        let (way, up) = (Vec3::new(0.0, t.pitch.sin(), t.pitch.cos()), Vec3::new(0.0, t.pitch.cos(), -t.pitch.sin()));
        for i in 0..12 {
            let k = (i as f32 - 5.5) / 5.5;
            let d = k.abs();
            let len = t.len * (1.0 - t.graded * d.powf(1.15));
            let half = t.width * 0.5;
            for under in [false, true] {
                let side = if under { -1.0 } else { 1.0 };
                let at = |s: f32, x: f32| {
                    let gap = (t.width * 0.26 + t.spread * len * s) * 2.0 / 11.0;
                    let past = step(0.9, 0.99, s * len / (t.len * (1.0 - t.graded * (d - side * 2.0 / 11.0).max(0.0).powf(1.15))));
                    let x = x * k.signum() * side;
                    let x = x.max(t.width * (0.15 + 0.05 * s) - gap - 0.0006 - if d < 0.1 && !under || d > 0.95 && under { 1.0 } else { past }) * k.signum() * side;
                    let x = k * (t.width * 0.26 + t.spread * len * s) + x;
                    let drop = 0.10 * t.width * (x / half).hypot(0.3) - 0.0009 * side;
                    (base + Vec3::X * x + way * (len * s) + up * (0.004 - drop), (up * (0.45 * side) + Vec3::X * ((x / half * 2.0).clamp(-1.0, 1.0) * 1.1) + way * 0.35).normalize())
                };
                let col = |s: f32, v: f32| (self.quill)(&Quill { row: Row::Tail, u: d, t: 0.0, seed: 0.5, lane: 0.0, s, v: v * k.signum(), under, open: false }) * (1.0 - 0.07 * step(0.8, 0.95, v * k.signum() * side));
                vane(sheet, &at, &Vane { width: &|s| t.width * (0.30 + 0.10 * s), blunt: t.blunt, square: 2.3, relief: 0.0, camber: 0.0, shaft: grid.1 / 2, grid, col: &col, hold: LOOSE });
            }
        }
        sheet.rigid(TAIL);
    }

    fn feet(&self, sheet: &mut Sheet, joints: &[Joint], detail: bool) {
        let l = &self.leg;
        let col = hex(l.col);
        let fine = |n: usize| if detail { n } else { (n / 4).max(5) };
        for i in 0..2 {
            let b = LEG + i * 3;
            let [hip, heel, foot] = [0, 1, 2].map(|k| joints[(b + k) as usize].at);
            let bare: Vec<_> = (0..=8)
                .map(|k| (hip.lerp(heel, l.boot - 0.4 + (1.4 - l.boot) * k as f32 / 8.0), l.r * 0.82, l.r * 0.88))
                .collect();
            sheet.tube(&bare, fine(12), Vec3::X, &|u, _| col * if ((u * 16.0) as usize).is_multiple_of(2) { 0.98 } else { 0.93 });
            sheet.rigid(b);
            let down = (foot - heel).normalize();
            let front = (Vec3::NEG_Z + down * down.z).normalize();
            sheet.shell(fine(66), fine(16), false, &|u, v| {
                let th = v * TAU;
                let face = step(0.1, 0.75, th.sin());
                let saw = (u * 11.0).fract();
                let knob = 0.55 * (-(u / 0.09).powi(2)).exp() + 0.3 * step(0.86, 1.0, u);
                let r = l.r * (0.86 + knob + 0.07 * face * saw);
                let c = col * (1.0 - 0.22 * face * step(0.86, 0.98, saw) - 0.06 * (1.0 - face));
                (heel.lerp(foot, u) + Vec3::X * (th.cos() * r * 0.84) + front * (th.sin() * r * 1.12), c)
            });
            sheet.ball(heel, Vec3::new(1.3, 1.5, 1.45) * l.r, Quat::IDENTITY, fine(12), fine(12), &|_| col * 0.94);
            sheet.rigid(b + 1);
            sheet.ball(foot, Vec3::new(1.4, 1.1, 1.5) * l.r, Quat::IDENTITY, fine(12), fine(12), &|_| col * 0.95);
            let mut tips = Vec::new();
            for &(yaw, len) in &l.toes {
                let dir = Vec3::new(yaw.sin(), 0.0, -yaw.cos());
                let side = Vec3::new(-dir.z, 0.0, dir.x);
                let rise = if l.web && yaw.abs() > 2.0 { l.r * 2.2 } else { 0.0 };
                let path = |t: f32| foot + dir * (len * t) + Vec3::Y * (rise * (1.0 - t * 0.4) + l.toe_r * (0.5 * (t * PI).sin() - 0.25 * t));
                sheet.shell(fine(28), fine(12), true, &|t, v| {
                    let (s, c) = (v * TAU).sin_cos();
                    let joint = (t * 4.0 * PI).sin().abs();
                    let r = l.toe_r * (1.0 - 0.36 * t) * (0.9 + 0.1 * if c < 0.0 { joint } else { 0.4 });
                    let tint = if c > 0.3 { 1.0 - 0.12 * step(0.75, 0.98, (t * 14.0).fract()) } else { 0.86 };
                    (path(t) + side * (s * r) + Vec3::Y * (c * r * 0.92), col * tint)
                });
                sheet.claw(path(1.0) - dir * l.toe_r * 0.5, (dir + Vec3::Y * 0.3).normalize(), Vec3::NEG_Y, l.claw, l.toe_r * 0.62, hex(l.claw_col));
                tips.push(path(1.0));
            }
            if l.web {
                for w in tips[..3].windows(2) {
                    for lay in [0.0, l.toe_r * 0.25] {
                        sheet.shell(fine(12), fine(12), lay > 0.0, &|u, v| {
                            let k = u * (1.0 - 0.10 * (v * PI).sin());
                            (foot.lerp(w[0], k).lerp(foot.lerp(w[1], k), v) + Vec3::Y * (lay - l.toe_r * (0.1 + 0.15 * (v * PI).sin())), col * (0.9 - 0.06 * (v * 7.0 * PI).sin().abs()))
                        });
                    }
                }
            }
            sheet.rigid(b + 2);
        }
    }

    fn crown(&self, sheet: &mut Sheet, f: &Field, head: Vec3) {
        let Some(len) = self.crest else { return };
        let mut plume = |z: f32, x: f32, rise: f32, l: f32, width: f32, curl: f32, c: Vec3| {
            let root = f.hit(head + Vec3::new(x, 0.3, z), Vec3::NEG_Y) - Vec3::Y * 0.005;
            let way = Vec3::new(x * 2.0, rise.sin(), rise.cos()).normalize();
            let n = Vec3::Y;
            let across = Vec3::new(0.75 * x.signum(), way.z * 0.66, -way.y * 0.66).normalize();
            let at = |s: f32, w: f32| (root + way * (l * s) + across * w + Vec3::new(0.0, 0.8, -0.75) * (l * curl * s * s * s), n);
            vane(sheet, &at, &Vane { width: &|_| width, blunt: 0.5, square: 2.0, relief: 0.15, camber: 0.015, shaft: 9, grid: (12, 2), col: &|s, _| c * (0.9 + 0.1 * s), hold: LOOSE });
        };
        for i in 0..12 {
            let u = i as f32 / 11.0;
            plume(-0.045 + 0.075 * u + 0.004 * (i as f32 * 1.7).sin(), 0.006 * if i % 2 == 0 { 1.0 } else { -1.0 }, 0.40 - 0.30 * u, len * (0.62 + 0.38 * (u * PI * 0.8).sin()) * (0.88 + 0.12 * (i as f32 * 2.4).sin()), len * 0.14, 0.36, hex(0xffdf3a));
        }
        for i in 0..24 {
            let u = (i / 4) as f32 / 5.0;
            plume(-0.058 + 0.06 * u, ((i % 4) as f32 - 1.5) * 0.010, 0.5 - 0.25 * u, len * (0.22 + 0.16 * u), len * 0.11, 0.1, hex(0xe9e7e0));
        }
        sheet.rigid(HEAD);
    }

    fn patch(&self, sheet: &mut Sheet, f: &Field, eyes: &Sockets) {
        let Some(col) = self.patch else { return };
        let r = self.eye.r;
        let thick = |s: f32| r * 0.85 * (PI * s.powf(0.8)).sin().max(0.0);
        for (&(c, rot), sx) in eyes.iter().zip([-1.0_f32, 1.0]) {
            let (out, rear) = (rot * Vec3::Z, rot * Vec3::X * -sx);
            let at = |s: f32, x: f32| {
                let way = -0.9 + 2.6 * s;
                let spoke = rear * way.sin() - rot * Vec3::Y * way.cos();
                let p = c + spoke * (r * (0.84 + 4.4 * (s - 0.5).max(0.0).powi(2)) + thick(s) * 0.5 + x);
                (f.hit(p + out * 0.1, -out) + out * 0.004, out)
            };
            vane(sheet, &at, &Vane { width: &thick, blunt: 0.02, square: 2.0, relief: 0.8, camber: 0.0, shaft: 9, grid: (40, 6), col: &|_, _| hex(col), hold: LOOSE });
        }
        sheet.rigid(HEAD);
    }

    fn speckle(&self, sheet: &mut Sheet, surface: &Surface, spot: &Frame) {
        let Some((col, dense)) = self.speckle else { return };
        let mut rng = Rng(5150);
        let mut due = 0.0;
        for (sites, faces) in surface {
            for f in faces {
                let [a, b, c] = f.map(|i| &sites[i as usize]);
                due += (b.p - a.p).cross(c.p - a.p).length() * 0.5 * dense(&spot.at(a));
                while due > 0.5 {
                    due -= 0.6 + 0.8 * rng.unit();
                    let s = Site::blend([a, b, c], rng.unit() * 0.5, rng.unit() * 0.5);
                    let size = 0.004 + 0.0035 * rng.unit();
                    let c = hex(col) * (0.8 + 0.3 * rng.unit());
                    let (tip, side) = (s.p + s.n * (0.08 * s.fur + 0.0006), s.flow.cross(s.n) * 0.55);
                    for way in [side, -side] {
                        sheet.blade(tip, (way - s.flow - s.n * 0.05).normalize(), s.n, size, size * 0.42, 0.0, &[(0.0, 0.8), (0.5, 1.0), (1.0, 0.0)], [c, c]);
                    }
                    sheet.bind(s.joints, s.weights);
                }
            }
        }
    }

    fn lace(&self, sheet: &mut Sheet, mantle: &[[f32; 4]], grid: (usize, usize)) {
        let Some(col) = self.lace else { return };
        let mut rng = Rng(991);
        for i in 0..150 {
            let sx = if i % 2 == 0 { 1.0 } else { -1.0 };
            let (start, root) = (0.85 + 0.72 * rng.unit(), 0.42 + 0.22 * rng.unit());
            let (len, hang, wave) = (0.22 + 0.36 * rng.unit(), 0.7 * rng.unit(), rng.signed());
            let (c, rise) = (hex(col) * (0.8 + 0.6 * rng.unit()), 0.012 + 0.016 * rng.unit());
            let at = |s: f32, x: f32| {
                let t = root + len * s;
                let a = start - hang * s * s + 0.2 * wave * (s * 5.0).sin() * s;
                let (_, _, spin) = hull(mantle, sx, t, a);
                let (p, n, _) = hull(mantle, sx, t, (a + x / spin.max(0.03)).min(1.6));
                let over = (t - 0.9).max(0.0);
                (p + n * (0.012 + rise * s) + Vec3::new(0.02 * wave, -0.7 * over, 0.5) * over, n)
            };
            vane(sheet, &at, &Vane { width: &|s| 0.0055 * (1.0 + 0.6 * (s * 70.0 + i as f32).sin()), blunt: 0.7, square: 1.2, relief: 0.5, camber: 0.015, shaft: 9, grid: (grid.0, 2), col: &|_, _| c, hold: LOOSE });
        }
        sheet.rigid(BODY);
    }
}

const VANE: &[(f32, f32)] = &[(0.0, 0.4), (0.5, 0.5), (0.82, 0.4), (0.95, 0.2), (1.0, 0.0)];

pub fn animate(a: &Locomotion, t: f32, bones: &[Entity], parts: &mut Query<&mut Transform>) {
    let x = Quat::from_rotation_x;
    let at = |bone: u16| parts.get(bones[bone as usize]).map_or(Vec3::ZERO, |t| t.translation);
    let angle = |v: Vec3| v.z.atan2(-v.y);
    let (pace, phase) = (a.pace.min(1.3), a.phase * 4.0);
    let tail = at(TAIL);
    let (level, reach, folded) = if a.flying { (0.85 * (-tail.y).atan2(tail.z), 0.25, 1e-3) } else { (0.0, 0.0, 1.0) };
    let mut pose = vec![(BODY, x(-level), 1.0)];
    let beat = t * 22.0;
    let power = step(0.32, 0.48, a.pace);
    for i in 0..2 {
        let sx = if i == 0 { -1.0 } else { 1.0 };
        let base = LEG + i * 3;
        let (shin, shank) = (at(base + 1), at(base + 2));
        let (l1, l2) = (shin.length(), shank.length());
        let stride = phase + i as f32 * PI;
        let step = Vec3::new(0.0, stride.cos().max(0.0) * 0.16, -stride.sin() * 0.3) * ((l1 + l2) * pace);
        let goal = if a.flying { (tail - Vec3::Y * 0.05).normalize() * (l1 + l2) } else { shin + shank + step };
        let d = goal.yz().length().clamp((l1 - l2).abs() + 1e-4, (l1 + l2) * 0.999);
        let hip = angle(goal) + ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0).acos();
        let knee = angle(goal.normalize() * d - Vec3::new(0.0, -hip.cos(), hip.sin()) * l1);
        let (q1, q2) = (angle(shin) - hip, angle(shank) - knee);
        pose.push((base, x(q1), 1.0));
        pose.push((base + 1, x(q2 - q1), 1.0));
        pose.push((base + 2, x(if a.flying { -2.6 - q2 } else { -q2 }), 1.0));
        pose.push((FOLD + i, Quat::IDENTITY, folded));
        pose.push((ARM + i, x(level) * Quat::from_rotation_z(sx * (0.12 + 0.6 * power * beat.sin())), 1.0));
        pose.push((HAND + i, Quat::from_rotation_z(sx * (0.35 * power * (beat - 1.0).sin() - 0.06)), 1.0));
    }
    let bob = (phase * 2.0).sin() * 0.14 * pace;
    let peck = if a.flying || pace > 0.1 { 0.0 } else { ((t * 0.6).sin() - 0.93).max(0.0) * 9.0 };
    let look = Quat::from_rotation_y(((t * 0.7).sin() + (t * 0.31).sin()).clamp(-1.0, 1.0) * 0.25 * (1.0 - pace.min(1.0)));
    pose.push((NECK, x(-bob - peck - reach), 1.0));
    pose.push((HEAD, x(bob * 0.8 - peck * 0.4 + reach + level) * look, 1.0));
    pose.push((TAIL, x((t * 1.9).sin() * 0.03 + reach * 0.2), 1.0));
    for (bone, q, scale) in pose {
        if let Ok(mut tr) = parts.get_mut(bones[bone as usize]) {
            tr.rotation = q;
            tr.scale = Vec3::splat(scale);
        }
    }
}
