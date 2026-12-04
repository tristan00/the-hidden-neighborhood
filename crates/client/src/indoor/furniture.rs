use bevy::prelude::*;
use sim::map::{Furniture, FurnitureKind as F, Level, RoomKind, Vec2 as MapVec2};

use super::{along_from, c3, left, len, lerp, step, yaw, House, Rgb};
use crate::geom::{to_bevy, Geo};
use crate::paint::{candy, shade};
use crate::surface::Surface;

const WOODS: [Rgb; 4] = [(150, 110, 72), (120, 84, 56), (190, 158, 116), (96, 70, 52)];
const FABRICS: [Rgb; 6] = [(96, 110, 128), (140, 128, 112), (110, 124, 100), (150, 90, 72), (86, 86, 92), (178, 160, 130)];
const ACCENTS: [Rgb; 5] = [(200, 84, 60), (220, 180, 80), (70, 120, 130), (230, 225, 210), (120, 70, 110)];
const DUVETS: [Rgb; 5] = [(206, 214, 224), (196, 170, 160), (150, 168, 150), (228, 220, 200), (120, 134, 160)];
const CABINETS: [Rgb; 4] = [(238, 236, 228), (196, 206, 196), (90, 104, 120), (176, 140, 100)];
const WORKTOPS: [Rgb; 3] = [(60, 62, 66), (214, 208, 196), (170, 128, 84)];
const BOOKS: [Rgb; 6] = [(150, 60, 50), (60, 90, 130), (220, 200, 150), (70, 110, 80), (40, 44, 52), (200, 140, 60)];
const WHITE: Rgb = (240, 240, 236);
const STEEL: Rgb = (176, 180, 184);
const DARK: Rgb = (40, 42, 46);
const CARD: Rgb = (176, 140, 98);
const RUGS: [Rgb; 5] = [(140, 72, 60), (78, 96, 116), (176, 160, 132), (100, 114, 94), (128, 104, 92)];

struct Pen<'a> {
    g: &'a mut Geo,
    panes: &'a mut Geo,
    c: MapVec2,
    u: MapVec2,
    v: MapVec2,
    floor: f32,
}

impl Pen<'_> {
    fn at(&self, s: f32, t: f32, y: f32) -> Vec3 {
        to_bevy(step(step(self.c, self.u, s), self.v, t), self.floor + y)
    }

    fn ink(&mut self, c: Color) -> &mut Self {
        self.g.colour(c);
        self
    }

    fn bx(&mut self, s: f32, t: f32, y: f32, w: f32, d: f32, h: f32) -> &mut Self {
        self.g.cuboid(self.at(s, t, y + h * 0.5), Vec3::new(w, h, d), yaw(self.u));
        self
    }

    fn turned(&mut self, s: f32, t: f32, y: f32, rings: &[(f32, f32)]) -> &mut Self {
        self.g.lathe(self.at(s, t, y), rings, 10);
        self
    }

    fn knob(&mut self, s: f32, t: f32, y: f32, r: f32) -> &mut Self {
        self.g.taper(self.at(s, t, y), Vec3::new(self.v.x, 0.0, -self.v.y), 0.03, r, r * 0.8, 8);
        self
    }

    fn legs(&mut self, hx: f32, hy: f32, h: f32, w: f32) -> &mut Self {
        for (s, t) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            self.bx(s * (hx - w), t * (hy - w), 0.0, w, w, h);
        }
        self
    }

    fn fronts(&mut self, c: Color, n: usize, l: f32, t: f32, y: f32, h: f32, pull: (f32, f32)) -> &mut Self {
        self.g.colour(c);
        let w = l / n as f32;
        for k in 0..n {
            let s = (k as f32 + 0.5) * w - l * 0.5;
            self.bx(s, t, y, w - 0.025, 0.014, h);
            self.g.colour(c3(STEEL));
            self.bx(s + pull.0 * (w * 0.5 - 0.07), t + 0.014, y + h * pull.1 - 0.07, 0.018, 0.02, 0.14);
            self.g.colour(c);
        }
        self
    }
}

pub(super) fn facing(h: &House, f: &Furniture) -> (MapVec2, f32, f32) {
    let li = f.level as usize;
    let back = |v: MapVec2, reach: f32| h.gap(li, step(f.centre, v, -reach));
    let flip = |v: MapVec2| MapVec2::new(-v.x, -v.y);
    let (p, a) = (left(f.along), f.along);
    let table = h.it.furniture.iter().filter(|t| t.level == f.level && matches!(t.kind, F::Table | F::Desk | F::Workbench) && len(t.centre, f.centre) < 1.6).min_by(|x, y| len(x.centre, f.centre).total_cmp(&len(y.centre, f.centre)));
    match (f.kind, table) {
        (F::Chair, Some(t)) => {
            let (s, across) = (along_from(f.centre, t.centre, a), along_from(f.centre, t.centre, p));
            if s.abs() > across.abs() { (step(MapVec2::new(0.0, 0.0), a, s.signum()), f.half.y, f.half.x) } else { (step(MapVec2::new(0.0, 0.0), p, across.signum()), f.half.x, f.half.y) }
        }
        (F::Bed, _) if f.half.x > f.half.y => (if back(a, f.half.x) <= back(flip(a), f.half.x) { a } else { flip(a) }, f.half.y, f.half.x),
        _ => (if back(p, f.half.y) <= back(flip(p), f.half.y) { p } else { flip(p) }, f.half.x, f.half.y),
    }
}

pub(super) fn furniture(g: &mut Geo, panes: &mut Geo, h: &House, f: &Furniture, fi: usize, level: &Level) {
    let (v, hx, hy) = facing(h, f);
    let (l, d, top, li) = (hx * 2.0, hy * 2.0, f.kind.top_m(), f.level as usize);
    let u = MapVec2::new(v.y, -v.x);
    let back_mid = h.gap(li, step(f.centre, v, -hy));
    let back_l = h.gap(li, step(step(f.centre, v, -hy), u, -hx * 0.7));
    let back_r = h.gap(li, step(step(f.centre, v, -hy), u, hx * 0.7));
    let wall = -hy - back_mid;
    let on_wall = back_mid < 0.28 && back_l < 0.34 && back_r < 0.34 && !h.it.windows.iter().any(|w| w.level == f.level && along_from(f.centre, lerp(w.a, w.b, 0.5), u).abs() < hx + len(w.a, w.b) * 0.5 + 0.1 && (along_from(f.centre, lerp(w.a, w.b, 0.5), v) - wall).abs() < 0.6);
    let own = |salt: u32, n: usize| h.pick(salt + fi as u32 * 13, n);
    let room = h.room(li, f.centre).map(|(_, r)| r.kind);
    let wood = c3(WOODS[h.pick(11, 4)]);
    let (white, steel, dark) = (c3(WHITE), c3(STEEL), c3(DARK));
    let clear = level.ceiling_z - level.floor_z;
    let rect = |s: f32, t: f32, w: f32, deep: f32| [(-w, -deep), (w, -deep), (w, deep), (-w, deep)].map(|(x, y)| step(step(f.centre, u, s + x * 0.5), v, t + y * 0.5));
    let rug = |k: usize| (shade(c3(RUGS[k]), 0.62), c3(RUGS[k]));
    let mut p = Pen { g, panes, c: f.centre, u, v, floor: level.floor_z };
    let picture = |p: &mut Pen, y: f32, w: f32, tall: f32, glass: bool| {
        let art = c3(ACCENTS[own(5, 5)]);
        p.ink(if glass { candy(196, 168, 96) } else { shade(wood, 0.7) }).bx(0.0, wall + 0.012, y, w, 0.024, tall);
        p.ink(if glass { candy(190, 206, 214) } else { c3(WHITE) }).bx(0.0, wall + 0.02, y + 0.04, w - 0.08, 0.024, tall - 0.08);
        if !glass {
            p.ink(art).bx(-w * 0.12, wall + 0.024, y + 0.1, w * 0.4, 0.024, tall * 0.45).ink(shade(art, 0.6)).bx(w * 0.18, wall + 0.026, y + tall * 0.3, w * 0.28, 0.024, tall * 0.4);
        }
    };
    match f.kind {
        F::Sofa | F::Armchair => {
            let fabric = c3(FABRICS[h.pick(20 + f.level as u32, 6)]);
            let seats = ((l - 0.36) / 0.7).round().max(1.0);
            p.ink(dark).bx(0.0, 0.0, 0.0, l - 0.12, d - 0.12, 0.08);
            p.ink(shade(fabric, 0.86)).bx(0.0, 0.0, 0.08, l, d, 0.22).bx(-hx + 0.09, 0.0, 0.3, 0.18, d, 0.28).bx(hx - 0.09, 0.0, 0.3, 0.18, d, 0.28);
            p.ink(shade(fabric, 0.93)).bx(0.0, -hy + 0.12, 0.3, l - 0.36, 0.24, top - 0.3).ink(fabric);
            for k in 0..seats as usize {
                p.bx((k as f32 + 0.5 - seats * 0.5) * (l - 0.36) / seats, 0.1, 0.3, (l - 0.36) / seats - 0.02, d - 0.26, 0.15);
            }
            p.ink(c3(ACCENTS[own(1, 5)])).bx(-hx + 0.4, -hy + 0.3, 0.45, 0.34, 0.1, 0.3);
            if f.kind == F::Sofa && on_wall {
                picture(&mut p, 1.25, 1.0, 0.65, false);
            }
        }
        F::Bed => {
            let duvet = c3(DUVETS[own(2, 5)]);
            p.ink(wood).bx(0.0, 0.0, 0.08, l, d, 0.2).bx(0.0, -hy + 0.03, 0.0, l, 0.06, 1.05).legs(hx, hy, 0.08, 0.07);
            p.ink(white).bx(0.0, 0.0, 0.28, l - 0.06, d - 0.06, 0.22).bx(0.0, -hy * 0.42, 0.5, l - 0.02, 0.12, 0.06);
            for k in 0..(l / 0.7) as usize {
                p.bx((k as f32 + 0.5) * 0.7 - (l / 0.7).floor() * 0.35, -hy + 0.32, 0.5, 0.56, 0.36, 0.12);
            }
            p.ink(duvet).bx(0.0, d * 0.16, 0.5, l + 0.04, d * 0.68, top - 0.5).ink(shade(duvet, 0.8)).bx(0.0, d * 0.4, 0.5, l + 0.05, d * 0.14, top - 0.495);
            h.rug(p.g, li, &rect(0.0, hy * 0.75, l + 1.3, d * 0.8), level.floor_z, rug(own(3, 5)));
            if on_wall {
                picture(&mut p, 1.35, 0.7, 0.5, false);
            }
        }
        F::Table | F::CoffeeTable | F::Desk | F::Workbench => {
            let thick = if f.kind == F::Workbench { 0.07 } else { 0.04 };
            p.ink(wood).bx(0.0, 0.0, top - thick, l, d, thick).ink(shade(wood, 0.8)).legs(hx - 0.03, hy - 0.03, top - thick, 0.06);
            match f.kind {
                F::CoffeeTable => {
                    p.bx(0.0, 0.0, 0.12, l - 0.14, d - 0.14, 0.025).ink(c3(BOOKS[own(1, 6)])).bx(hx * 0.4, 0.02, top, 0.26, 0.19, 0.03);
                    h.rug(p.g, li, &rect(0.0, 0.0, l + 1.5, d + 1.4), level.floor_z, rug(h.pick(16, 5)));
                }
                F::Table if room == Some(RoomKind::Dining) => h.rug(p.g, li, &rect(0.0, 0.0, l + 1.7, d + 1.7), level.floor_z, rug(h.pick(17, 5))),
                F::Desk if l > 1.0 => {
                    p.bx(hx - 0.24, 0.0, 0.1, 0.4, d - 0.08, top - 0.14).fronts(wood, 1, 0.4, hy - 0.04, 0.42, 0.26, (0.0, 0.5));
                    p.ink(dark).bx(0.0, -hy + 0.16, top, 0.22, 0.14, 0.015).bx(0.0, -hy + 0.14, top, 0.04, 0.03, 0.12).bx(0.0, -hy + 0.16, top + 0.1, 0.56, 0.03, 0.34);
                }
                F::Workbench => {
                    p.bx(0.0, 0.0, 0.2, l - 0.12, d - 0.12, 0.03).ink(shade(wood, 1.15)).bx(0.0, -hy + 0.02, top, l, 0.03, 0.55);
                    p.ink(c3(ACCENTS[0])).bx(-hx + 0.32, 0.0, top, 0.42, 0.2, 0.18).ink(steel).bx(hx - 0.25, 0.1, top, 0.14, 0.18, 0.12);
                }
                _ => {}
            }
        }
        F::Chair => {
            p.ink(wood).bx(0.0, 0.0, top - 0.04, l, d, 0.04).ink(shade(wood, 0.8)).legs(hx, hy, top - 0.04, 0.035);
            p.bx(-hx + 0.02, -hy + 0.02, top, 0.035, 0.035, 0.45).bx(hx - 0.02, -hy + 0.02, top, 0.035, 0.035, 0.45).bx(0.0, -hy + 0.02, top + 0.33, l, 0.025, 0.12).bx(0.0, -hy + 0.02, top + 0.14, l, 0.02, 0.05);
        }
        F::Counter | F::Sink | F::ServiceCounter | F::Pantry => {
            let cabinet = if f.kind == F::ServiceCounter { wood } else { c3(CABINETS[h.pick(13, 4)]) };
            let doors = (l / 0.5).round().max(1.0) as usize;
            p.ink(dark).bx(0.0, -0.04, 0.0, l, d - 0.08, 0.1).ink(shade(cabinet, 0.7)).bx(0.0, -0.01, 0.1, l, d - 0.02, top - 0.14);
            p.fronts(cabinet, doors, l, hy - 0.004, 0.13, top - 0.2, (if doors > 1 { 0.0 } else { 1.0 }, if top > 1.5 { 0.5 } else { 0.9 }));
            p.ink(if top > 1.5 { cabinet } else { c3(WORKTOPS[h.pick(14, 3)]) }).bx(0.0, 0.01, top - 0.04, l, d + 0.02, 0.04);
            match f.kind {
                F::Sink => {
                    p.ink(steel).bx(0.0, 0.0, top, 0.62, 0.46, 0.008).bx(0.0, -hy + 0.09, top, 0.032, 0.032, 0.28).bx(0.0, -hy + 0.18, top + 0.26, 0.026, 0.18, 0.026).bx(0.0, -hy + 0.26, top + 0.2, 0.022, 0.022, 0.06);
                    p.ink(shade(steel, 0.42)).bx(0.0, 0.02, top + 0.004, 0.5, 0.34, 0.006);
                    if on_wall {
                        p.ink(c3(super::BATH_TILES[0])).bx(0.0, wall + 0.015, top, l, 0.03, 0.52);
                    }
                }
                F::ServiceCounter => drop(p.ink(dark).bx(hx * 0.5, 0.0, top, 0.3, 0.3, 0.16).bx(hx * 0.5, -0.08, top + 0.16, 0.26, 0.04, 0.2)),
                F::Counter if on_wall => {
                    p.ink(c3(super::BATH_TILES[0])).bx(0.0, wall + 0.015, top, l, 0.03, 0.55);
                    p.ink(shade(cabinet, 0.7)).bx(0.0, wall + 0.17, 1.45, l, 0.34, clear.min(2.2) - 1.45).fronts(cabinet, doors, l, wall + 0.34, 1.47, clear.min(2.2) - 1.49, (0.0, 0.2));
                }
                _ => {}
            }
        }
        F::Fridge => {
            let body = if h.pick(15, 2) == 0 { steel } else { white };
            p.ink(dark).bx(0.0, -0.02, 0.0, l - 0.1, d - 0.12, 0.04).ink(shade(body, 0.92)).bx(0.0, -0.02, 0.04, l - 0.02, d - 0.06, top - 0.04);
            p.ink(body).bx(0.0, hy - 0.025, 0.07, l - 0.04, 0.04, 1.12).bx(0.0, hy - 0.025, 1.21, l - 0.04, 0.04, top - 1.23);
            p.ink(shade(steel, 0.6)).bx(-hx + 0.09, hy + 0.01, 0.55, 0.025, 0.035, 0.55).bx(-hx + 0.09, hy + 0.01, 1.28, 0.025, 0.035, 0.34);
        }
        F::Stove => {
            let body = if h.pick(15, 2) == 0 { steel } else { white };
            p.ink(body).bx(0.0, -0.01, 0.0, l, d - 0.02, top - 0.04).bx(0.0, hy - 0.004, 0.12, l - 0.06, 0.014, 0.5).ink(steel).bx(0.0, hy + 0.025, 0.66, l - 0.14, 0.025, 0.025);
            p.ink(c3((24, 24, 26))).bx(0.0, 0.0, top - 0.04, l, d, 0.04).bx(0.0, hy + 0.004, 0.2, l - 0.2, 0.01, 0.3);
            p.ink(c3((84, 84, 88)));
            for (s, t) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                p.turned(s * l * 0.23, t * d * 0.21, top, &[(0.085 + 0.01 * s * t, 0.0), (0.075, 0.01)]).knob((s * 0.5 + t) * l * 0.16, hy, top - 0.1, 0.02);
            }
            if on_wall {
                p.ink(c3(super::BATH_TILES[0])).bx(0.0, wall + 0.015, top, l, 0.03, 0.65);
                p.ink(steel).bx(0.0, wall + 0.24, 1.55, l, 0.48, 0.12).bx(0.0, wall + 0.14, 1.67, 0.26, 0.24, clear - 1.67).ink(dark).bx(0.0, wall + 0.24, 1.545, l - 0.08, 0.38, 0.01);
            }
        }
        F::Wardrobe | F::Dresser | F::Nightstand | F::TvUnit => {
            let tall = f.kind == F::Wardrobe;
            let foot = if tall { 0.0 } else { 0.1 };
            p.ink(shade(wood, 0.7)).legs(hx, hy, foot, 0.05).bx(0.0, 0.0, 0.0, l - 0.04, d - 0.04, 0.08 - foot * 0.8);
            p.ink(shade(wood, 0.92)).bx(0.0, -0.01, 0.08, l, d - 0.02, top - 0.12).ink(shade(wood, 0.8)).bx(0.0, 0.0, top - 0.04, l + 0.03, d + 0.02, 0.04).ink(wood);
            if tall {
                p.fronts(wood, (l / 0.55).round().max(2.0) as usize, l - 0.04, hy - 0.004, 0.12, top - 0.2, (0.0, 0.55));
            } else {
                let rows = ((top - 0.14) / 0.2).round().max(1.0) as usize;
                for k in 0..rows {
                    let (y, tall) = (0.11 + k as f32 * (top - 0.17) / rows as f32, (top - 0.17) / rows as f32 - 0.02);
                    p.ink(wood).bx(0.0, hy - 0.004, y, l - 0.05, 0.014, tall).ink(candy(196, 168, 96)).knob(-l * 0.25, hy, y + tall * 0.5, 0.016).knob(l * 0.25, hy, y + tall * 0.5, 0.016);
                }
            }
            match f.kind {
                F::TvUnit => {
                    let wide = (l - 0.2).min(1.15);
                    p.ink(dark).bx(0.0, -0.02, top, 0.32, 0.18, 0.015).bx(0.0, -0.04, top, 0.06, 0.03, 0.09).bx(0.0, -0.04, top + 0.08, wide, 0.035, wide * 0.56);
                    p.ink(c3((26, 32, 40))).bx(0.0, -0.02, top + 0.1, wide - 0.04, 0.004, wide * 0.56 - 0.04);
                }
                F::Nightstand => {
                    p.ink(c3(ACCENTS[own(6, 5)])).turned(0.0, 0.0, top, &[(0.06, 0.0), (0.05, 0.02), (0.015, 0.05), (0.015, 0.2)]);
                    p.g.paint(Color::srgb(1.0, 0.9, 0.74), Surface::Glow, 0.35);
                    p.turned(0.0, 0.0, top + 0.18, &[(0.1, 0.0), (0.065, 0.14)]);
                }
                F::Dresser if on_wall => picture(&mut p, top + 0.2, 0.6, 0.75, room == Some(RoomKind::Bedroom)),
                _ => {}
            }
        }
        F::Bookcase | F::Shelving | F::ShopShelf => {
            let (frame, rows) = (if f.kind == F::Bookcase { wood } else { c3((120, 124, 130)) }, (top / 0.4).floor().max(2.0) as usize);
            p.ink(frame).bx(-hx + 0.02, 0.0, 0.0, 0.04, d, top).bx(hx - 0.02, 0.0, 0.0, 0.04, d, top);
            if f.kind != F::Shelving {
                p.ink(shade(frame, 0.8)).bx(0.0, if f.kind == F::Bookcase { -hy + 0.01 } else { 0.0 }, 0.0, l - 0.04, 0.02, top);
            }
            for k in 0..=rows {
                let y = k as f32 * (top - 0.03) / rows as f32;
                p.ink(frame).bx(0.0, 0.0, y, l - 0.04, d, 0.03);
                let stock = if k == rows { 0 } else { (l / 0.28) as usize };
                for j in 0..stock {
                    let (roll, w) = (sim::map::vary(fi as f32 * 3.1 + j as f32, k as f32 * 5.3, 7), (l - 0.12) / stock as f32);
                    let (tall, s) = ((0.5 + (roll % 40) as f32 / 100.0) * (top / rows as f32 - 0.06), (j as f32 + 0.5) * w - (l - 0.12) * 0.5);
                    match f.kind {
                        F::Bookcase => drop(p.ink(c3(BOOKS[(roll >> 8) as usize % 6])).bx(s, 0.02, y + 0.03, w - 0.02, d - 0.1, tall)),
                        F::ShopShelf => drop(p.ink(c3(ACCENTS[(roll >> 8) as usize % 5])).bx(s, hy * 0.5, y + 0.03, w - 0.03, hy * 0.8, tall).ink(c3(BOOKS[(roll >> 12) as usize % 6])).bx(s, -hy * 0.5, y + 0.03, w - 0.03, hy * 0.8, tall * 0.8)),
                        _ if roll % 3 > 0 => drop(p.ink(shade(c3(CARD), 0.8 + (roll % 5) as f32 * 0.08)).bx(s, 0.0, y + 0.03, w - 0.05, d - 0.08, tall * 0.8)),
                        _ => drop(p.ink(c3(ACCENTS[(roll >> 8) as usize % 5])).turned(s, 0.0, y + 0.03, &[(0.08, 0.0), (0.08, 0.17)])),
                    }
                }
            }
        }
        F::Toilet => {
            p.ink(white).bx(0.0, -hy + 0.13, 0.0, 0.24, 0.22, 0.38).bx(0.0, -hy + 0.12, 0.36, 0.4, 0.2, 0.38).bx(0.0, -hy + 0.12, 0.74, 0.42, 0.22, 0.03).turned(0.0, 0.05, 0.0, &[(0.13, 0.0), (0.12, 0.2), (0.19, 0.34), (0.2, top - 0.03)]);
            p.ink(shade(white, 0.93)).bx(0.0, 0.05, top - 0.03, 0.37, 0.42, 0.03).ink(steel).knob(0.0, -hy + 0.22, 0.62, 0.02);
        }
        F::Basin => {
            p.ink(white).turned(0.0, -0.04, 0.0, &[(0.1, 0.0), (0.07, 0.45), (0.11, top - 0.16)]).bx(0.0, 0.0, top - 0.16, l, d, 0.16).ink(shade(white, 0.78)).bx(0.0, 0.03, top, l - 0.12, d - 0.16, 0.003);
            p.ink(steel).bx(0.0, -hy + 0.06, top, 0.03, 0.03, 0.12).bx(0.0, -hy + 0.1, top + 0.1, 0.025, 0.1, 0.025);
            if on_wall {
                picture(&mut p, 1.15, 0.5, 0.65, true);
            }
        }
        F::Bath | F::Shower => {
            let (rim, deep) = if f.kind == F::Bath { (top, top - 0.14) } else { (0.09, 0.05) };
            p.ink(shade(white, 0.95)).bx(0.0, 0.0, 0.0, l, d, rim - deep).ink(white).bx(0.0, hy - 0.04, rim - deep, l, 0.08, deep).bx(0.0, -hy + 0.04, rim - deep, l, 0.08, deep);
            p.bx(hx - 0.05, 0.0, rim - deep, 0.1, d - 0.16, deep).bx(-hx + 0.05, 0.0, rim - deep, 0.1, d - 0.16, deep).ink(shade(white, 0.74)).bx(0.0, 0.0, rim - deep, l - 0.2, d - 0.16, 0.004);
            p.ink(steel).bx(-hx + 0.05, 0.0, rim, 0.04, 0.14, 0.1);
            if f.kind == F::Shower {
                let cloth = c3(DUVETS[own(2, 5)]);
                p.bx(0.0, -hy + 0.04, 0.9, 0.025, 0.025, 1.08).bx(0.0, -hy + 0.13, 1.95, 0.14, 0.2, 0.03).bx(0.0, hy - 0.02, 1.95, l, 0.025, 0.025).bx(-hx + 0.02, hy - 0.02, rim, 0.03, 0.03, 1.96 - rim).bx(hx - 0.02, hy - 0.02, rim, 0.03, 0.03, 1.96 - rim);
                for k in 0..5 {
                    p.ink(shade(cloth, 1.0 - 0.1 * (k % 2) as f32)).bx(-hx + 0.08 + k as f32 * 0.09, hy - 0.035 + (k % 2) as f32 * 0.03, 0.2, 0.1, 0.02, 1.74);
                }
            }
            h.rug(p.g, li, &rect(0.0, hy + 0.32, 0.7, 0.45), level.floor_z, (c3(DUVETS[own(2, 5)]), c3(WHITE)));
        }
        F::Washer => {
            p.ink(white).bx(0.0, -0.01, 0.0, l, d - 0.02, top).ink(shade(white, 0.85)).bx(0.0, hy - 0.004, top - 0.13, l - 0.04, 0.012, 0.1);
            p.ink(steel).knob(0.0, hy - 0.01, 0.38, 0.21).ink(c3((36, 44, 54))).knob(0.0, hy, 0.38, 0.16).ink(dark).knob(hx - 0.1, hy, top - 0.08, 0.025);
        }
        F::Furnace => {
            p.ink(c3((150, 152, 150))).bx(0.0, 0.0, 0.0, l - 0.1, d - 0.1, top).ink(c3((128, 130, 128))).bx(0.0, hy - 0.05, 0.1, l - 0.2, 0.012, 0.6).bx(0.0, hy - 0.05, 0.8, l - 0.2, 0.012, 0.5);
            p.ink(steel).bx(0.0, 0.0, top, l - 0.3, d - 0.3, clear - top).ink(c3(ACCENTS[1])).bx(hx - 0.2, hy - 0.04, 1.0, 0.12, 0.012, 0.08);
        }
        F::WaterHeater => {
            p.ink(c3((228, 228, 222))).turned(0.0, 0.0, 0.0, &[(0.2, 0.0), (hx - 0.03, 0.05), (hx - 0.03, top - 0.08), (hx - 0.1, top)]);
            p.ink(c3((176, 110, 70))).bx(-0.1, 0.0, top, 0.03, 0.03, clear - top).bx(0.1, 0.0, top, 0.03, 0.03, clear - top).ink(dark).bx(0.0, hx - 0.04, 0.25, 0.12, 0.06, 0.16);
        }
        F::Boxes => {
            let card = c3(CARD);
            p.ink(card).bx(-l * 0.2, 0.0, 0.0, l * 0.56, d * 0.92, top * 0.5).ink(shade(card, 0.86)).bx(l * 0.27, -d * 0.12, 0.0, l * 0.42, d * 0.62, top * 0.4);
            p.ink(shade(card, 1.1)).bx(-l * 0.16, 0.03, top * 0.5, l * 0.46, d * 0.7, top * 0.5).ink(c3((214, 196, 150))).bx(-l * 0.16, 0.03, top, l * 0.46, 0.06, 0.003).bx(-l * 0.2, 0.0, top * 0.5, 0.06, d * 0.92, 0.003);
        }
        F::KitchenBin => {
            p.ink(if own(1, 2) == 0 { steel } else { c3(CABINETS[2]) }).turned(0.0, 0.0, 0.0, &[(hx - 0.06, 0.0), (hx - 0.03, top - 0.1)]);
            p.ink(dark).turned(0.0, 0.0, top - 0.1, &[(hx - 0.02, 0.0), (hx - 0.02, 0.04), (hx - 0.1, 0.1)]).bx(0.0, hy - 0.04, 0.0, 0.1, 0.07, 0.03);
        }
        F::Car => {
            crate::car::parked(p.g, p.panes, crate::geom::to_bevy(f.centre, level.floor_z), f.along, l.max(d), l.min(d), sim::map::vary(f.centre.x, f.centre.y, 3));
        }
    }
}
