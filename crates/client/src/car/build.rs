use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::OnceLock;

use bevy::prelude::*;

use super::forms::{Form, Front, Rear, FORMS};
use super::hull::{convex, Detail, Part, Skin};
use super::parts::{letters, pod, seat, wheel};
use crate::geom::Geo;
use crate::kit::Kit;
use crate::paint::{candy, shade};
use crate::surface::Surface as S;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Finish {
    pub paint: Color,
    pub flake: f32,
    pub look: u32,
    pub wheel: u8,
    pub left_hand: bool,
    pub livery: Livery,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Livery {
    Private,
    Taxi,
    Delivery,
}

fn skin(form: usize, detail: Detail) -> &'static Skin {
    static SKINS: [[OnceLock<Skin>; 3]; FORMS.len()] = [const { [const { OnceLock::new() }; 3] }; FORMS.len()];
    SKINS[form][detail as usize].get_or_init(|| FORMS[form].skin(detail))
}

struct Maker<'a> {
    form: usize,
    f: &'static Form,
    k: Kit<'a>,
    panes: Geo,
    look: Finish,
    detail: Detail,
}

fn rgba(g: &mut Geo, c: [f32; 4], s: S, v: f32) {
    g.paint(Color::linear_rgb(c[0], c[1], c[2]), s, v);
    g.cur[3] = c[3];
}

const BLACK: Color = Color::srgb(0.035, 0.036, 0.038);

impl Maker<'_> {
    fn full(&self) -> bool {
        self.detail == Detail::Full
    }

    fn dirt(&self, p: Vec3) -> f32 {
        let y = (p.y - self.f.floor) / 0.5;
        let s = self.f.len * 0.5 - p.x;
        let behind = [self.f.axles.0, self.f.axles.1].iter().map(|a| (1.0 - ((s - a - 0.45) / 0.3).abs()).max(0.0)).fold(0.0, f32::max);
        ((1.0 - y).clamp(0.0, 1.0).powi(2) * (0.16 + 0.26 * behind) + 0.015) * (0.4 + 0.6 * (self.look.look >> 11 & 7) as f32 / 7.0)
    }

    fn ink(&mut self, part: Part, p: Vec3, n: Vec3) {
        let (full, dirt) = (self.full(), self.dirt(p));
        let g = &mut *self.k.g;
        match part {
            Part::Paint | Part::Recess | Part::Roof => {
                g.paint(if part == Part::Roof && self.look.look & 16 != 0 { candy(18, 18, 20) } else { self.look.paint }, S::Enamel, self.look.flake);
                g.cur[3] = 1.0 - dirt;
                return;
            }
            Part::Black => g.paint(BLACK, S::Paint, 0.1),
            Part::Glass | Part::Screen => g.paint(candy(16, 19, 20), S::Glass, 0.04),
            Part::Under => g.paint(candy(17, 17, 18), S::Plastic, 0.9),
            Part::Bright => g.paint(candy(196, 198, 200), S::Chrome, 0.16),
            Part::Trim | Part::Bumper | Part::Bed => g.paint(if n.y > 0.5 { candy(22, 22, 23) } else { candy(29, 30, 31) }, S::Plastic, 0.6),
            Part::Grille => g.paint(candy(9, 9, 10), S::Plastic, 0.6),
            Part::Lamp if full => g.paint(candy(26, 28, 31), S::Plastic, 0.3),
            Part::Lamp => g.paint(candy(140, 147, 152), S::Glass, 0.05),
            Part::Tail if full => g.paint(candy(74, 6, 10), S::Plastic, 0.3),
            Part::Tail => g.paint(candy(104, 4, 10), S::Glass, 0.4),
            Part::Hole => g.paint(candy(8, 8, 9), S::Plain, 0.0),
        };
    }

    fn depth(&self, part: Part, n: Vec3) -> Vec3 {
        match part {
            _ if !self.full() => if part == Part::Bed { Vec3::Y * 0.42 } else { Vec3::ZERO },
            Part::Glass => n * 0.006,
            Part::Screen => n * 0.003,
            Part::Grille => n * 0.035,
            Part::Lamp => n * 0.05,
            Part::Tail => n * 0.028,
            Part::Recess => n * 0.022,
            Part::Bed => Vec3::Y * sim::map::BED_M,
            Part::Hole => Vec3::Z * 0.022,
            _ => Vec3::ZERO,
        }
    }

    fn glass(&mut self, part: Part, s: f32, n: Vec3) {
        let dark = self.f.tint;
        let c = match part {
            Part::Lamp => [0.3, 0.33, 0.36, 0.05],
            Part::Tail => [0.2, 0.002, 0.004, 0.58],
            Part::Screen if n.x > 0.0 => [0.014, 0.02, 0.02, 0.46],
            _ => [0.01, 0.014, 0.014, if s > self.f.posts.first().map_or(9.0, |p| p.0) { dark.max(0.58) } else { 0.54 }],
        };
        rgba(&mut self.panes, c, S::Glass, match part { Part::Tail => 0.5, Part::Lamp => 0.2, _ => 0.04 });
    }

    fn shell(&mut self, skin: &Skin) {
        let full = self.full();
        let holed = self.detail != Detail::Low;
        let mut edges: HashMap<(u32, u32), [Option<usize>; 2]> = HashMap::new();
        if holed {
            for (i, t) in skin.t.iter().enumerate() {
                for k in 0..3 {
                    let (a, b) = (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]));
                    let e = edges.entry((a, b)).or_default();
                    if e[0].is_none() { e[0] = Some(i) } else { e[1] = Some(i) }
                }
            }
        }
        let mut walls: Vec<_> = edges.into_iter().filter_map(|((a, b), [x, y])| {
            let (x, y) = (x?, y?);
            (skin.parts[x] != skin.parts[y]).then_some((a, b, x, y))
        }).collect();
        walls.sort_unstable();
        for side in [1.0f32, -1.0] {
            let flip = Vec3::new(1.0, 1.0, side);
            let mut ids: HashMap<(u32, Part), u32> = HashMap::new();
            let mut covers: HashMap<(u32, Part), u32> = HashMap::new();
            for (t, &part) in skin.t.iter().zip(&skin.parts) {
                if part == Part::Hole && holed {
                    continue;
                }
                let order = |v: [u32; 3]| if side > 0.0 { v } else { [v[0], v[2], v[1]] };
                let lens = full && matches!(part, Part::Glass | Part::Screen | Part::Lamp | Part::Tail);
                if lens {
                    let v = t.map(|i| *covers.entry((i, part)).or_insert_with(|| {
                        let q = &skin.q[i as usize];
                        self.glass(part, q.s, q.n);
                        let sunk = if matches!(part, Part::Glass | Part::Screen) { self.depth(part, q.n) } else { q.n * 0.001 };
                        let (p, n) = (self.k.p((q.p - sunk) * flip), self.k.q * (q.n * flip));
                        self.panes.point(p, n)
                    }));
                    self.panes.face(order(v));
                    if matches!(part, Part::Glass | Part::Screen) {
                        continue;
                    }
                }
                let v = t.map(|i| *ids.entry((i, part)).or_insert_with(|| {
                    let q = &skin.q[i as usize];
                    self.ink(part, q.p, q.n);
                    let sunk = self.depth(part, q.n);
                    let (p, n) = (self.k.p((q.p - sunk) * flip), self.k.q * (q.n * flip));
                    self.k.g.point(p, n)
                }));
                self.k.g.face(order(v));
            }
            for &(a, b, x, y) in &walls {
                let (px, py) = (skin.parts[x], skin.parts[y]);
                let (qa, qb) = (&skin.q[a as usize], &skin.q[b as usize]);
                let (low, high) = if self.depth(px, qa.n).length_squared() > self.depth(py, qa.n).length_squared() { (x, y) } else { (y, x) };
                let (pl, ph) = (skin.parts[low], skin.parts[high]);
                let [ha, hb, lb, la] = [(ph, qa), (ph, qb), (pl, qb), (pl, qa)].map(|(p, q)| q.p - self.depth(p, q.n));
                if ha.distance_squared(la) < 1e-8 {
                    continue;
                }
                let inner = skin.t[low].iter().map(|i| skin.q[*i as usize].p).sum::<Vec3>() / 3.0;
                match pl {
                    Part::Recess | Part::Bed => self.ink(if pl == Part::Bed { Part::Paint } else { ph }, qa.p, qa.n),
                    Part::Lamp => { self.k.paint(candy(40, 42, 45), S::Plastic, 0.4); }
                    _ => { self.k.paint(BLACK, S::Plastic, 0.6); }
                }
                let quad = [ha, hb, lb, la].map(|p| self.k.p(p * flip));
                let out = self.k.q * ((inner - (qa.p + qb.p) * 0.5) * flip);
                self.k.g.quad(quad[0], quad[1], quad[2], quad[3], out);
            }
        }
        if full {
            self.lining();
            self.seams(skin);
        }
    }

    fn seams(&mut self, skin: &Skin) {
        for side in [1.0f32, -1.0] {
            let flip = Vec3::new(1.0, 1.0, side);
            for s in skin.seams.iter().filter(|s| side > 0.0 || !s.handed) {
                let [a, b] = s.ends;
                let along = (b.0 - a.0).normalize_or(Vec3::X);
                let rows = [-0.0055f32, 0.0, 0.0055].map(|w| [a, b].map(|(p, n)| {
                    let out = n.cross(along) * w;
                    self.ink(s.part, p, n);
                    if w == 0.0 { self.k.g.cur = [0.002, 0.002, 0.002, 1.0] }
                    let (at, m) = (self.k.p((p + out + n * 0.0016) * flip), self.k.q * ((n + out * 30.0).normalize() * flip));
                    self.k.g.point(at, m)
                }));
                for w in rows.windows(2) {
                    self.k.g.quad_ids([w[0][0], w[0][1], w[1][1], w[1][0]]);
                }
            }
        }
    }

    fn lining(&mut self) {
        let skin = skin(self.form, Detail::Mid);
        for side in [1.0f32, -1.0] {
            let flip = Vec3::new(1.0, 1.0, side);
            let mut inside: HashMap<u32, u32> = HashMap::new();
            for t in &skin.liner {
                let m = t.iter().map(|i| skin.q[*i as usize].p).sum::<Vec3>() / 3.0;
                let s = self.f.len * 0.5 - m.x;
                if m.y < self.f.floor + 0.1 || s < self.f.hood.0 - 0.1 || self.f.bed.is_some_and(|b| s > b.0 - 0.1) || s > self.f.len - 0.12 {
                    continue;
                }
                let v = t.map(|i| *inside.entry(i).or_insert_with(|| {
                    let q = &skin.q[i as usize];
                    let over = q.p.y > self.f.belt_at(q.s) + 0.06;
                    self.k.paint(if over { candy(96, 94, 90) } else { candy(34, 34, 36) }, S::Fabric, 0.0);
                    let (p, n) = (self.k.p((q.p - q.n * 0.04) * flip), self.k.q * (q.n * flip * -1.0));
                    self.k.g.point(p, n)
                }));
                self.k.g.face(order_back(v, side));
            }
        }
    }

    fn running_gear(&mut self) {
        let f = self.f;
        let hw = f.wide * 0.5;
        let tyre = f.tyre();
        for s in [f.axles.0, f.axles.1] {
            let face = f.on_side(s, f.r * 2.0 + f.gap + 0.03).p.z - 0.022;
            for side in [1.0f32, -1.0] {
                let c = Vec3::new(f.x(s), f.r, side * face);
                wheel(&mut self.k, c, side, f.r, tyre, self.look.wheel, self.look.look >> 2, self.detail);
                if self.detail == Detail::Low { continue }
                self.k.paint(candy(13, 13, 14), S::Plastic, 0.9);
                let r = f.r + f.gap + 0.004;
                let at = |i: i32, z: f32| { let a = -0.5 + (PI + 1.0) * i as f32 / 14.0; Vec3::new(f.x(s) + a.cos() * r, (f.r + a.sin() * r).max(f.under(s - a.cos() * r) + 0.03), side * z) };
                let (inner, outer) = (hw - 0.31, hw - 0.02);
                let lip = |i: i32| { let v = at(i, outer); v.with_z(side * (f.on_side(f.len * 0.5 - v.x, v.y.max(f.floor + 0.18)).p.z - 0.02)) };
                let hub = Vec3::new(f.x(s), f.r, side * inner);
                for i in 0..14 {
                    let quad = [at(i, inner), at(i + 1, inner), lip(i + 1), lip(i)];
                    let out = self.k.q * ((hub - (quad[0] + quad[1]) * 0.5) * Vec3::new(1.0, 1.0, 0.0));
                    let [a, b, c, d] = quad.map(|p| self.k.p(p));
                    self.k.g.quad(a, b, c, d, out);
                    let (h, out) = (self.k.p(hub), self.k.q * (Vec3::Z * side));
                    self.k.g.tri(h, a, b, out);
                }
            }
        }
        if self.full() {
            self.k.paint(candy(34, 33, 32), S::Plastic, 0.8);
            for s in [f.axles.0, f.axles.1] {
                let (x, y) = (f.x(s), f.r - 0.02);
                self.k.rod(Vec3::new(x, y, -hw + 0.2), Vec3::new(x, y, hw - 0.2), 0.035);
            }
            self.k.paint(candy(52, 50, 48), S::Galvanised, 0.0);
            let (z, y) = (hw * 0.25, f.floor - 0.005);
            self.k.rod(Vec3::new(f.x(f.axles.0 + 0.4), y, z), Vec3::new(f.x(f.axles.1 - 0.3), y, z), 0.03);
            self.k.rod(Vec3::new(f.x(f.len - 0.5), f.floor + 0.04, -hw * 0.5), Vec3::new(f.x(f.len - 0.5), f.floor + 0.04, hw * 0.1), 0.07);
        }
    }

    fn sides(&mut self) {
        let f = self.f;
        let full = self.full();
        let door = f.windows.0 .0 + 0.1;
        let q = f.on_side(door, f.belt_at(door) - 0.01);
        let c = q.p + Vec3::new(0.02, 0.075, 0.125);
        for side in [1.0f32, -1.0] {
            let flip = Vec3::new(1.0, 1.0, side);
            let tall = if f.len > 5.0 { 1.3 } else { 1.0 };
            let grid = if full { (10, 16) } else { (4, 6) };
            self.ink(if f.two_tone { Part::Roof } else { Part::Paint }, Vec3::Y * 2.0, Vec3::Y);
            pod(&mut self.k, c * flip, Vec3::new(0.06, 0.07 * tall, 0.105), Quat::from_rotation_y(side * -0.12), 2.7, grid);
            if !full { continue }
            self.k.paint(BLACK, S::Plastic, 0.4);
            pod(&mut self.k, (c - Vec3::Y * 0.035) * flip, Vec3::new(0.061, 0.04 * tall, 0.106), Quat::from_rotation_y(side * -0.12), 2.7, (6, 14));
            self.k.taper((c - Vec3::new(0.0, 0.05, 0.03)) * flip, (q.p + Vec3::new(0.02, 0.01, -0.03)) * flip, 0.022, 0.03, 6);
            self.k.paint(candy(120, 130, 138), S::Chrome, 0.05);
            pod(&mut self.k, (c - Vec3::X * 0.054) * flip, Vec3::new(0.01, 0.055 * tall, 0.09), Quat::from_rotation_y(side * -0.12), 2.7, (4, 12));
            for &(s, y) in f.handles {
                let h = f.on_side(s, y);
                self.k.paint(shade(BLACK, 0.7), S::Plastic, 0.5);
                pod(&mut self.k, (h.p + h.n * -0.004) * flip, Vec3::new(0.075, 0.026, 0.008), Quat::IDENTITY, 2.6, (4, 12));
                self.ink(Part::Paint, Vec3::Y * 2.0, Vec3::Y);
                if f.chrome { self.k.paint(candy(190, 192, 194), S::Chrome, 0.15); }
                pod(&mut self.k, (h.p + h.n * 0.022) * flip, Vec3::new(0.1, 0.0125, 0.01), Quat::from_rotation_x(side * 0.15), 3.2, (6, 10));
                for e in [-0.085, 0.085] {
                    self.k.round((h.p + h.n * 0.008 + Vec3::X * e) * flip, Vec3::new(0.026, 0.022, 0.03), 0.007, Quat::IDENTITY);
                }
            }
            let (s0, s1) = (f.windows.0 .0, f.windows.1 .0);
            let strip: Vec<Vec3> = (0..=14).map(|i| { let s = s0 + (s1 - s0) * i as f32 / 14.0; let q = f.on_side(s, f.belt_at(s) + 0.014); (q.p + q.n * 0.003) * flip }).collect();
            if f.chrome { self.k.paint(candy(200, 202, 204), S::Chrome, 0.12); } else { self.k.paint(BLACK, S::Rubber, 0.0); }
            self.k.tube(&strip, 0.008, 5);
            if let Some((s0, s1, inner)) = f.bed {
                let pts: Vec<Vec3> = (0..=6).map(|i| f.on_top(s0 + (s1 - 0.06 - s0) * i as f32 / 6.0, f.wide * 0.5 - inner * 0.75).p * flip).collect();
                self.k.paint(BLACK, S::Plastic, 0.6);
                self.k.tube(&pts, 0.026, 6);
            }
            if f.rails {
                let (a, b) = (f.head + 0.25, f.len - 0.75);
                let pts: Vec<Vec3> = (0..=12).map(|i| {
                    let t = i as f32 / 12.0;
                    let q = f.on_top(a + (b - a) * t, f.wide * 0.5 - f.lean.0 - 0.27);
                    (q.p + Vec3::Y * (0.05 * (1.0 - (t * 2.0 - 1.0).powi(8)) + 0.006)) * flip
                }).collect();
                self.k.paint(if f.chrome { candy(160, 163, 166) } else { BLACK }, S::Paint, 0.3);
                self.k.tube(&pts, 0.015, 7);
                for i in [1, 6, 11] {
                    self.k.round(pts[i] - Vec3::Y * 0.022, Vec3::new(0.09, 0.045, 0.026), 0.008, Quat::IDENTITY);
                }
            }
        }
    }

    fn spread(&self, pts: &[(f32, f32)]) -> (Vec2, Vec2) {
        pts.iter().fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(Vec2::new(p.0, p.1)), b.max(Vec2::new(p.0, p.1))))
    }

    fn lamps(&mut self) {
        let f = self.f;
        for &(rear, part, _, pts) in f.faces {
            let (lo, hi) = self.spread(pts);
            let (mid, span) = ((lo + hi) * 0.5, hi - lo);
            if matches!(part, Part::Lamp | Part::Tail) {
                let grid = 12;
                let inside: Vec<(f32, f32, f32)> = (0..=grid).filter_map(|i| {
                    let g = lo.x + span.x * i as f32 / grid as f32;
                    let ys: Vec<f32> = (0..=40).map(|j| lo.y + span.y * j as f32 / 40.0).filter(|y| convex(g, *y, pts, 0.02) < -0.012).collect();
                    (ys.len() > 3).then(|| (g, ys[0], ys[ys.len() - 1]))
                }).collect();
                if inside.len() < 3 { continue }
                for side in [1.0f32, -1.0] {
                    let flip = Vec3::new(1.0, 1.0, side);
                    let line = |v: f32, sink: f32| -> Vec<Vec3> { inside.iter().map(|&(g, a, b)| { let q = f.on_girth(rear, g, a + (b - a) * v); (q.p - q.n * sink) * flip }).collect() };
                    if part == Part::Lamp {
                        self.k.paint(candy(235, 238, 240), S::Plastic, 0.2);
                        self.k.tube(&line(if span.y > 0.14 { 0.06 } else { 0.95 }, 0.012), 0.0075, 6);
                        let units = if span.x > 0.5 { 3 } else { 2 };
                        for u in 0..units {
                            let t = (u as f32 + 0.6) / (units as f32 + 0.35);
                            let (g, a, b) = inside[((inside.len() - 1) as f32 * t * 0.85) as usize];
                            let q = f.on_girth(rear, g, a + (b - a) * 0.5);
                            let aim = (q.n * Vec3::new(1.0, 0.0, 0.35) + Vec3::X).normalize();
                            let r = ((b - a) * 0.46).clamp(0.018, 0.075);
                            let c = q.p - q.n * 0.046;
                            self.k.paint(candy(190, 194, 198), S::Chrome, 0.12);
                            self.k.turn(c * flip, aim * flip, &[(r * 0.45, 0.004), (r * 0.8, 0.014), (r, 0.03), (r * 1.04, 0.026)], 16);
                            self.k.paint(candy(96, 108, 118), S::Glass, 0.03);
                            pod(&mut self.k, (c + aim * 0.012) * flip, Vec3::splat(r * 0.62), Quat::IDENTITY, 2.0, (6, 12));
                        }
                        self.k.paint(candy(206, 120, 30), S::Plastic, 0.3);
                        let (g, a, b) = inside[inside.len() - 2];
                        let q = f.on_girth(rear, g, (a + b) * 0.5);
                        pod(&mut self.k, (q.p - q.n * 0.034) * flip, Vec3::new(0.022, 0.02, 0.012), Quat::IDENTITY, 2.6, (4, 8));
                    } else {
                        let rows = if span.y > 0.22 { 4 } else { 2 };
                        let upright = span.y > span.x * 0.9;
                        for r in 0..rows {
                            let v = (r as f32 + 0.5) / rows as f32;
                            let y = lo.y + span.y * (0.06 + 0.88 * v);
                            let level: Vec<Vec3> = (0..=24).map(|i| lo.x + span.x * i as f32 / 24.0).filter(|g| convex(*g, y, pts, 0.02) < -0.02).map(|g| { let q = f.on_girth(rear, g, y); (q.p - q.n * 0.016) * flip }).collect();
                            let row = if upright { level } else { line(v, 0.016) };
                            if row.len() < 3 { continue }
                            if r == rows / 2 && span.y > 0.22 {
                                self.k.paint(candy(150, 150, 150), S::Plastic, 0.25);
                            } else if r == rows - 1 && span.y > 0.3 {
                                self.k.paint(candy(214, 110, 20), S::Plastic, 0.25);
                            } else {
                                self.k.paint(candy(176, 16, 20), S::Plastic, 0.25);
                            }
                            self.k.tube(&row, (span.y / rows as f32 * 0.22).min(0.016), 5);
                        }
                    }
                }
            } else if part == Part::Grille {
                let rows = match f.front { Front::Slats => (span.y / 0.036).max(1.0) as usize, Front::Mesh => (span.y / 0.026).max(1.0) as usize, Front::Bars => (span.y / 0.07).max(1.0) as usize, Front::Closed => 2 };
                let edge = |y: f32| (0..40).map(|i| hi.x * i as f32 / 39.0).filter(|z| convex(*z, y, pts, 0.02) < -0.006).fold(0.0, f32::max);
                let point = |z: f32, y: f32, sink: f32| { let q = f.on_end(rear, z.abs(), y); (q.p - q.n * sink) * Vec3::new(1.0, 1.0, if z < 0.0 { -1.0 } else { 1.0 }) };
                let shiny = f.chrome && mid.y > 0.5;
                if shiny { self.k.paint(candy(196, 198, 200), S::Chrome, 0.14); } else { self.k.paint(candy(24, 24, 26), S::Plastic, 0.4); }
                for r in 0..rows {
                    let y = lo.y + span.y * (r as f32 + 0.5) / rows as f32;
                    let z = edge(y);
                    if z < 0.06 { continue }
                    let n = 8;
                    let pts: Vec<Vec3> = (0..=n).map(|i| point(z * (i as f32 / n as f32 * 2.0 - 1.0), y, 0.014)).collect();
                    self.k.tube(&pts, if f.front == Front::Bars { 0.012 } else { 0.0055 }, 5);
                }
                if f.front == Front::Mesh {
                    self.k.paint(candy(20, 20, 22), S::Plastic, 0.45);
                    let cols = (hi.x * 2.0 / 0.045) as i32;
                    for c in -cols / 2..=cols / 2 {
                        let z = c as f32 * 0.045;
                        let ys: Vec<f32> = (0..24).map(|i| lo.y + span.y * i as f32 / 23.0).filter(|y| convex(z.abs(), *y, pts, 0.02) < -0.006).collect();
                        if ys.len() > 2 {
                            self.k.taper(point(z, ys[0], 0.018), point(z, ys[ys.len() - 1], 0.018), 0.004, 0.004, 4);
                        }
                    }
                }
                let n = pts.len();
                let ring: Vec<Vec3> = (0..=n * 5).map(|i| { let (a, b, t) = (pts[i / 5 % n], pts[(i / 5 + 1) % n], (i % 5) as f32 / 5.0); point(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, -0.001) }).collect();
                if shiny { self.k.paint(candy(206, 208, 210), S::Chrome, 0.1); } else { self.k.paint(candy(18, 18, 19), S::Plastic, 0.35); }
                self.k.tube(&ring, 0.008, 5);
            }
        }
        let badge = f.on_end(false, 0.0, f.hood.1 - if f.front == Front::Closed { 0.06 } else { 0.03 });
        let rear = f.on_end(true, 0.0, (f.lid.0 + 0.36).max(f.plates.1 + 0.13));
        for q in [badge, rear] {
            let turn = facing(q.n);
            self.k.paint(candy(196, 198, 200), S::Chrome, 0.12);
            pod(&mut self.k, q.p + q.n * 0.004, Vec3::new(0.007, 0.036, 0.05), turn, 2.0, (6, 18));
            self.k.paint(candy(22, 26, 34), S::Paint, 0.1);
            pod(&mut self.k, q.p + q.n * 0.008, Vec3::new(0.006, 0.026, 0.039), turn, 2.0, (5, 14));
        }
        for side in [1.0f32, -1.0] {
            let z = f.wide * 0.5 * 0.72;
            let q = f.on_end(true, z, f.floor + 0.3);
            self.k.paint(candy(96, 4, 8), S::Glass, 0.08);
            let turn = facing(q.n * Vec3::new(1.0, 1.0, side));
            pod(&mut self.k, q.p * Vec3::new(1.0, 1.0, side), Vec3::new(0.005, 0.014, 0.07), turn, 4.0, (4, 10));
            let Some(&(_, _, _, pocket)) = f.faces.iter().find(|x| !x.0 && x.1 == Part::Trim && x.3[0].0 > 0.0) else { continue };
            let mid = pocket.iter().fold(Vec2::ZERO, |a, p| a + Vec2::new(p.0, p.1)) / pocket.len() as f32;
            let q = f.on_girth(false, mid.x - f.wide * 0.5, mid.y - 0.02);
            let turn = facing((q.n * Vec3::new(1.0, 0.0, 0.5)).normalize() * Vec3::new(1.0, 1.0, side));
            self.k.paint(candy(150, 152, 154), S::Chrome, 0.2);
            pod(&mut self.k, q.p * Vec3::new(1.0, 1.0, side), Vec3::new(0.006, 0.036, 0.04), turn, 2.0, (5, 14));
            self.k.paint(candy(66, 72, 78), S::Glass, 0.03);
            pod(&mut self.k, (q.p + q.n * 0.002) * Vec3::new(1.0, 1.0, side), Vec3::new(0.008, 0.03, 0.034), turn, 2.0, (5, 12));
        }
    }

    fn fittings(&mut self) {
        let f = self.f;
        self.k.paint(candy(14, 14, 15), S::Plastic, 0.6);
        let hand = if self.look.left_hand { -1.0f32 } else { 1.0 };
        for (pivot, tip) in [(0.1f32, -0.52f32), (0.62, 0.0)] {
            let base = |z: f32, up: f32| { let q = f.on_top(f.hood.0 + 0.03 + up, z * hand); q.p + q.n * 0.02 };
            let pts: Vec<Vec3> = (0..=8).map(|i| base(pivot + (tip - pivot) * (0.12 + 0.88 * i as f32 / 8.0), 0.07 + 0.06 * i as f32 / 8.0)).collect();
            self.k.tube(&pts, 0.009, 5);
            self.k.tube(&[base(pivot, -0.02), base(pivot * 0.75 + tip * 0.25, 0.06) + Vec3::Y * 0.01, pts[4] + Vec3::Y * 0.012], 0.007, 5);
        }
        if matches!(f.rear, Rear::Hatch) && f.back.1 < 3.0 {
            let y = f.back.1 + 0.03;
            let pts: Vec<Vec3> = (0..=6).map(|i| { let q = f.on_end(true, 0.06 + 0.3 * i as f32 / 6.0, y + 0.04 * i as f32 / 6.0); (q.p + q.n * 0.014) * Vec3::new(1.0, 1.0, hand) }).collect();
            self.k.tube(&pts, 0.008, 5);
            let q = f.on_end(true, 0.02, y - 0.01);
            pod(&mut self.k, q.p, Vec3::new(0.025, 0.022, 0.04), Quat::IDENTITY, 2.4, (5, 10));
        }
        let top = f.on_top(f.len - if f.bed.is_some() { f.len * 0.42 } else { 0.5 }.max(0.4), 0.0);
        if f.rear != Rear::Boot && f.bed.is_none() && f.back.1 < 3.0 {
            let y = f.on_end(true, 0.0, top.p.y - 0.085);
            self.k.paint(candy(120, 8, 14), S::Glass, 0.06);
            self.k.round(y.p, Vec3::new(0.008, 0.016, 0.28), 0.003, Quat::from_rotation_arc(Vec3::X, y.n));
        }
        self.ink(if f.two_tone { Part::Roof } else { Part::Paint }, Vec3::Y * 2.0, Vec3::Y);
        let fin = f.on_top(f.head + (f.len - f.head) * if f.bed.is_some() { 0.3 } else { 0.62 }, 0.0);
        pod(&mut self.k, fin.p + Vec3::Y * 0.008, Vec3::new(0.07, 0.03, 0.011), Quat::from_rotation_z(0.2), 2.0, (6, 10));
        match self.look.livery {
            Livery::Taxi => {
                let c = f.on_top(f.head + 0.5, 0.0).p + Vec3::Y * 0.07;
                self.k.paint(candy(238, 214, 90), S::Plastic, 0.35);
                self.k.round(c, Vec3::new(0.16, 0.14, 0.46), 0.03, Quat::IDENTITY);
                for d in [1.0f32, -1.0] {
                    self.k.within(c + Vec3::X * d * 0.081, Quat::from_rotation_y(d * FRAC_PI_2), |k| letters(k, Vec3::ZERO, "TAXI", 0.085, BLACK));
                }
            }
            Livery::Delivery => {
                for side in [1.0f32, -1.0] {
                    let (s, y) = (f.axles.1 - 0.95, if f.posts.len() > 1 { f.shoulder_at(f.len * 0.6) - 0.27 } else { f.belt_at(f.len * 0.6) + 0.28 });
                    let q = f.on_side(s, y);
                    let at = q.p * Vec3::new(1.0, 1.0, side) + Vec3::Z * side * 0.006;
                    let tilt = Quat::from_rotation_x(-side * q.n.y.asin());
                    let turn = tilt * if side > 0.0 { Quat::IDENTITY } else { Quat::from_rotation_y(PI) };
                    let word = ["PARCEL", "FRESH", "FLORIST", "ELECTRIC", "PLUMBING"][(self.look.look >> 3) as usize % 5];
                    let ink = [candy(20, 60, 130), candy(170, 40, 36), candy(26, 100, 60), candy(40, 42, 46)][(self.look.look >> 9) as usize % 4];
                    self.k.within(at, turn, |k| {
                        letters(k, Vec3::Y * 0.08, word, 0.17, ink);
                        letters(k, Vec3::Y * -0.12, "555 0142", 0.085, ink);
                    });
                }
            }
            Livery::Private => {}
        }
    }

    fn cabin(&mut self) {
        let f = self.f;
        let hw = f.wide * 0.5 - 0.07;
        let floor = f.floor + 0.1;
        let cloth = [candy(36, 37, 40), candy(54, 52, 50), candy(120, 106, 88), candy(24, 25, 27), candy(84, 84, 86)][(self.look.look >> 14) as usize % 5];
        let (nose, end) = (f.x(f.hood.0 + 0.1), f.bed.map_or(f.x(f.len - 0.2), |b| f.x(b.0 - 0.12)));
        self.k.paint(candy(24, 24, 25), S::Fabric, 0.0);
        let sill = f.x(f.axles.1 - f.r - 0.1);
        for (a, b, y, w) in [(nose, sill.max(end), floor, hw * 1.72), (sill, end + 0.12, floor + 0.26, hw * 1.3)] {
            if a - b > 0.1 { self.k.slab(Vec3::new((a + b) * 0.5, y, 0.0), Vec3::new(a - b, 0.02, w)); }
        }
        let dash = f.belt_at(f.hood.0) + 0.01;
        self.k.paint(candy(28, 29, 31), S::Plastic, 0.75);
        let dx = f.x(f.rows[0] - 0.5);
        let deep = ((f.rows[0] - 0.5 - f.hood.0 - 0.08) * 0.5).max(0.1);
        pod(&mut self.k, Vec3::new(dx + deep, dash - 0.11, 0.0), Vec3::new(deep, 0.12, hw - 0.06), Quat::IDENTITY, 4.0, (8, 16));
        self.k.round(Vec3::new(dx + deep, floor + 0.26, 0.0), Vec3::new(deep * 1.2, 0.5, hw * 1.7), 0.06, Quat::IDENTITY);
        self.k.round(Vec3::new(dx - 0.5, floor + 0.18, 0.0), Vec3::new(0.95, 0.3, 0.2), 0.04, Quat::IDENTITY);
        self.k.paint(candy(16, 20, 24), S::Glass, 0.06);
        self.k.round(Vec3::new(dx + 0.02, dash + 0.05, 0.0), Vec3::new(0.02, 0.15, 0.26), 0.008, Quat::from_rotation_z(0.2));
        let hand = if self.look.left_hand { -1.0f32 } else { 1.0 };
        let z = hw * 0.46;
        let hub = Vec3::new(dx - 0.14, dash - 0.04, hand * z);
        let axis = Vec3::new(-1.0, 0.42, 0.0).normalize();
        self.k.paint(candy(18, 18, 20), S::Plastic, 0.6);
        self.k.ring(hub, 0.182, 0.0155, axis);
        self.k.turn(hub - axis * 0.02, axis, &[(0.075, 0.0), (0.07, 0.03), (0.0, 0.036)], 14);
        for a in [0.0f32, PI, -FRAC_PI_2] {
            let d = Vec3::Z * a.cos() + Vec3::new(0.39, 0.92, 0.0) * a.sin();
            self.k.taper(hub, hub + d * 0.175, 0.02, 0.014, 5);
        }
        self.k.rod(hub, hub - axis * 0.3, 0.035);
        pod(&mut self.k, Vec3::new(dx + 0.06, dash + 0.02, hand * z), Vec3::new(0.1, 0.045, 0.18), Quat::IDENTITY, 3.0, (5, 10));
        for (i, &s) in f.rows.iter().enumerate() {
            let room = f.on_top(s + 0.5, 0.2).p.y - floor;
            let tall = ((room - 0.42) / 0.93).clamp(0.5, 1.0);
            let base = Vec3::new(f.x(s), floor + if f.floor > 0.2 || f.roof[4].1 > 1.6 { 0.3 } else { 0.22 }, 0.0);
            if i == 0 {
                for d in [-1.0, 1.0] {
                    seat(&mut self.k, base + Vec3::Z * d * z, 0.5, tall, cloth, false);
                }
            } else {
                for d in [-1.0, 0.0, 1.0] {
                    seat(&mut self.k, base + Vec3::new(0.0, 0.03, d * hw * 0.62), hw * 0.62, tall, cloth, true);
                }
            }
        }
        let last = f.rows[f.rows.len() - 1] + 0.62;
        if f.rear == Rear::Boot || f.rear == Rear::Hatch {
            self.k.paint(candy(30, 30, 32), S::Fabric, 0.0);
            let (a, b) = (f.x(last), f.x(f.len - 0.18));
            self.k.slab(Vec3::new((a + b) * 0.5, f.belt_at(f.len * 0.85) - 0.07, 0.0), Vec3::new(a - b, 0.02, hw * 1.86));
        } else if f.posts.len() < 2 && f.bed.is_none() {
            let wall = f.x(f.rows[f.rows.len() - 1] + 0.6);
            self.k.paint(candy(40, 41, 43), S::Fabric, 0.0);
            self.k.slab(Vec3::new(wall, (floor + f.roof[4].1) * 0.5, 0.0), Vec3::new(0.02, f.roof[4].1 - floor - 0.12, hw * 1.6));
        }
        self.k.paint(candy(20, 20, 22), S::Plastic, 0.5);
        let q = f.on_top(f.head, 0.0);
        self.k.round(q.p - Vec3::Y * 0.1, Vec3::new(0.03, 0.06, 0.22), 0.012, Quat::IDENTITY);
    }
}

fn facing(n: Vec3) -> Quat {
    let z = n.cross(Vec3::Y).normalize_or(Vec3::Z);
    Quat::from_mat3(&Mat3::from_cols(n, z.cross(n), z))
}

fn order_back(v: [u32; 3], side: f32) -> [u32; 3] {
    if side > 0.0 { [v[0], v[2], v[1]] } else { v }
}

pub fn build(form: usize, look: Finish, detail: Detail, at: Vec3, yaw: f32) -> (Geo, Geo) {
    let mut solid = Geo::default();
    let mut m = Maker { form, f: &FORMS[form], k: Kit::new(&mut solid, at, yaw), panes: Geo::default(), look, detail };
    m.shell(skin(form, detail));
    m.running_gear();
    if detail != Detail::Low {
        m.sides();
    }
    if detail == Detail::Full {
        m.lamps();
        m.fittings();
        m.cabin();
    }
    let panes = std::mem::take(&mut m.panes);
    (solid, panes)
}

pub fn plate_spots(form: usize) -> [(Vec3, Vec3); 2] {
    let f = &FORMS[form];
    [(false, f.plates.0), (true, f.plates.1)].map(|(rear, y)| {
        let q = f.on_end(rear, 0.0, y);
        let sunk = f.faces.iter().any(|x| x.1 == Part::Recess && x.0 == rear && convex(0.0, y, x.3, x.2) < 0.0);
        (q.p + q.n * if sunk { -0.008 } else { 0.012 }, q.n)
    })
}
