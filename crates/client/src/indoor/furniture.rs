use bevy::prelude::*;
use sim::map::{Furniture, FurnitureKind as F, Level, RoomKind, Vec2 as MapVec2};

use super::{along_from, c3, left, len, lerp, step, yaw, House, Rgb};
use crate::geom::{to_bevy, Geo};
use crate::kit::Kit;
use crate::paint::{candy, mix, shade};
use crate::surface::Surface;

const BOOKS: [Rgb; 6] = [(148, 62, 52), (62, 88, 124), (214, 196, 154), (72, 108, 82), (48, 52, 58), (186, 132, 62)];
const WHITE: Rgb = (242, 240, 236);
const STEEL: Rgb = (182, 186, 190);
const DARK: Rgb = (38, 40, 44);
const CARD: Rgb = (176, 140, 98);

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

    fn fabric(&mut self, c: Color) -> &mut Self {
        self.g.paint(c, Surface::Fabric, 0.0);
        self
    }

    fn leather(&mut self, c: Color) -> &mut Self {
        self.g.paint(c, Surface::Paint, 0.28);
        self
    }

    fn upholster(&mut self, c: Color, leather: bool) -> &mut Self {
        if leather { self.leather(c) } else { self.fabric(c) }
    }

    fn timber(&mut self, c: Color, horiz: bool) -> &mut Self {
        self.g.paint(c, Surface::Timber, if horiz { 0.75 } else { 0.15 });
        self
    }

    fn paint(&mut self, c: Color, rough: f32) -> &mut Self {
        self.g.paint(c, Surface::Paint, rough);
        self
    }

    fn ceramic(&mut self, c: Color) -> &mut Self {
        self.g.paint(c, Surface::Ceramic, 0.0);
        self
    }

    fn stone(&mut self, c: Color, surf: Surface) -> &mut Self {
        self.g.paint(c, surf, 0.0);
        self
    }

    fn chrome(&mut self, c: Color, rough: f32) -> &mut Self {
        self.g.paint(c, Surface::Chrome, rough);
        self
    }

    fn galv(&mut self, c: Color) -> &mut Self {
        self.g.paint(c, Surface::Galvanised, 0.0);
        self
    }

    fn metal(&mut self, c: Color) -> &mut Self {
        self.g.paint(c, Surface::Metal, 0.2);
        self
    }

    fn rubber(&mut self, c: Color) -> &mut Self {
        self.g.paint(c, Surface::Rubber, 0.0);
        self
    }

    fn glow(&mut self, c: Color, power: f32) -> &mut Self {
        self.g.paint(c, Surface::Glow, power);
        self
    }

    fn bx(&mut self, s: f32, t: f32, y: f32, w: f32, d: f32, h: f32) -> &mut Self {
        self.g.cuboid(self.at(s, t, y + h * 0.5), Vec3::new(w, h, d), yaw(self.u));
        self
    }

    fn rbx(&mut self, s: f32, t: f32, y: f32, w: f32, d: f32, h: f32, bevel: f32) -> &mut Self {
        self.rbx_tilt(s, t, y, w, d, h, bevel, 0.0, 0.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn rbx_tilt(&mut self, s: f32, t: f32, y: f32, w: f32, d: f32, h: f32, bevel: f32, pitch: f32, roll: f32) -> &mut Self {
        let b = bevel.min(w.min(d).min(h) * 0.42).max(0.002);
        let q = Quat::from_euler(EulerRot::YXZ, 0.0, pitch, roll);
        let mut k = Kit::new(self.g, to_bevy(self.c, self.floor), yaw(self.u));
        k.round(Vec3::new(s, y + h * 0.5, -t), Vec3::new(w, h, d), b, q);
        self
    }

    fn turned(&mut self, s: f32, t: f32, y: f32, rings: &[(f32, f32)]) -> &mut Self {
        self.g.lathe(self.at(s, t, y), rings, 10);
        self
    }

    fn knob(&mut self, s: f32, t: f32, y: f32, r: f32) -> &mut Self {
        self.g.taper(self.at(s, t, y), Vec3::new(self.v.x, 0.0, -self.v.y), 0.028, r, r * 0.82, 8);
        self
    }

    fn tapered_legs(&mut self, hx: f32, hy: f32, h: f32, r_bot: f32, r_top: f32) -> &mut Self {
        let inset_x = (r_top * 1.45).min(hx * 0.4);
        let inset_y = (r_top * 1.45).min(hy * 0.4);
        for (s, t) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let base = self.at(s * (hx - inset_x), t * (hy - inset_y), 0.0);
            self.g.taper(base, Vec3::Y, h, r_bot, r_top, 6);
        }
        self
    }

    #[allow(clippy::too_many_arguments)]
    fn shaker_fronts(&mut self, c: Color, wood: bool, metal_c: Color, n: usize, l: f32, t: f32, dir: f32, y: f32, h: f32, pull: (f32, f32)) -> &mut Self {
        let w = l / n as f32;
        let frame = 0.048_f32.min(w * 0.22).min(h * 0.22);
        for k in 0..n {
            let s = (k as f32 + 0.5) * w - l * 0.5;
            let dw = (w - 0.018).max(0.08);
            if wood { self.timber(shade(c, 0.88), false); } else { self.paint(shade(c, 0.90), 0.46); }
            self.bx(s, t, y, dw, 0.012, h);
            if wood { self.timber(c, false); } else { self.paint(c, 0.40); }
            self.bx(s - (dw - frame) * 0.5, t + 0.008 * dir, y, frame, 0.010, h);
            self.bx(s + (dw - frame) * 0.5, t + 0.008 * dir, y, frame, 0.010, h);
            self.bx(s, t + 0.008 * dir, y, dw - frame * 1.9, 0.010, frame);
            self.bx(s, t + 0.008 * dir, y + h - frame, dw - frame * 1.9, 0.010, frame);
            let px = s + pull.0 * (dw * 0.5 - 0.055);
            let py = y + h * pull.1 - 0.065;
            self.chrome(metal_c, 0.16);
            self.bx(px, t + 0.022 * dir, py, 0.012, 0.014, 0.13);
            self.bx(px, t + 0.014 * dir, py + 0.015, 0.010, 0.014, 0.010);
            self.bx(px, t + 0.014 * dir, py + 0.105, 0.010, 0.014, 0.010);
        }
        self
    }

    #[allow(clippy::too_many_arguments)]
    fn upper_cabinets(&mut self, wall: f32, top: f32, l: f32, clear: f32, doors: usize, tile: Color, cabinet: Color, metal_c: Color) {
        self.ceramic(tile).bx(0.0, wall + 0.014, top, l, 0.024, 0.56);
        if clear > 1.85 {
            let up_top = clear.min(2.15);
            self.paint(shade(cabinet, 0.82), 0.45).bx(0.0, wall + 0.17, 1.45, l, 0.34, up_top - 1.45);
            self.shaker_fronts(cabinet, false, metal_c, doors, l, wall + 0.34, 1.0, 1.47, up_top - 1.49, (0.0, 0.18));
            self.paint(cabinet, 0.42).bx(0.0, wall + 0.18, up_top - 0.02, l + 0.02, 0.36, 0.04);
            self.glow(Color::srgb(1.0, 0.89, 0.68), 0.32).bx(0.0, wall + 0.14, 1.442, (l - 0.10).max(0.2), 0.028, 0.012);
        }
    }

    fn mirror_or_art(&mut self, wall: f32, y: f32, w: f32, tall: f32, mirror: bool, wood: Color, accent: Color, metal_c: Color) {
        if mirror {
            self.chrome(metal_c, 0.20).rbx(0.0, wall + 0.014, y, w, 0.026, tall, 0.006);
            self.chrome(candy(212, 224, 232), 0.05).bx(0.0, wall + 0.024, y + 0.035, w - 0.07, 0.010, tall - 0.07);
        } else {
            self.timber(shade(wood, 0.72), true).rbx(0.0, wall + 0.014, y, w, 0.026, tall, 0.005);
            self.paint(candy(242, 239, 232), 0.72).bx(0.0, wall + 0.022, y + 0.036, w - 0.072, 0.012, tall - 0.072);
            self.paint(accent, 0.65).bx(-w * 0.12, wall + 0.027, y + tall * 0.16, w * 0.42, 0.008, tall * 0.46);
            self.paint(shade(accent, 0.58), 0.68).bx(w * 0.16, wall + 0.029, y + tall * 0.34, w * 0.30, 0.008, tall * 0.42);
            self.paint(mix(accent, candy(234, 218, 186), 0.55), 0.65).bx(-w * 0.02, wall + 0.031, y + tall * 0.54, w * 0.24, 0.006, tall * 0.22);
        }
    }
}

pub(super) fn facing(h: &House, f: &Furniture) -> (MapVec2, f32, f32) {
    let li = f.level as usize;
    let back = |v: MapVec2, reach: f32| h.gap(li, step(f.centre, v, -reach));
    let flip = |v: MapVec2| MapVec2::new(-v.x, -v.y);
    let (p, a) = (left(f.along), f.along);
    let table = h
        .it
        .furniture
        .iter()
        .filter(|t| t.level == f.level && matches!(t.kind, F::Table | F::Desk | F::Workbench | F::Counter) && len(t.centre, f.centre) < 1.6)
        .min_by(|x, y| len(x.centre, f.centre).total_cmp(&len(y.centre, f.centre)));
    match (f.kind, table) {
        (F::Chair, Some(t)) => {
            let (s, across) = (along_from(f.centre, t.centre, a), along_from(f.centre, t.centre, p));
            if s.abs() > across.abs() {
                (step(MapVec2::new(0.0, 0.0), a, s.signum()), f.half.y, f.half.x)
            } else {
                (step(MapVec2::new(0.0, 0.0), p, across.signum()), f.half.x, f.half.y)
            }
        }
        (F::Bed, _) if f.half.x > f.half.y => (if back(a, f.half.x) <= back(flip(a), f.half.x) { a } else { flip(a) }, f.half.y, f.half.x),
        _ => (if back(p, f.half.y) <= back(flip(p), f.half.y) { p } else { flip(p) }, f.half.x, f.half.y),
    }
}

pub(super) fn rug_spec(h: &House, f: &Furniture, fi: usize) -> Option<([MapVec2; 4], (Color, Color))> {
    let (v, hx, hy) = facing(h, f);
    let (l, d, li) = (hx * 2.0, hy * 2.0, f.level as usize);
    let u = MapVec2::new(v.y, -v.x);
    let room = h.room(li, f.centre).map(|(_, r)| r.kind);
    let rect = |s: f32, t: f32, w: f32, deep: f32| [(-w, -deep), (w, -deep), (w, deep), (-w, deep)].map(|(x, y)| step(step(f.centre, u, s + x * 0.5), v, t + y * 0.5));
    let base = shade(h.palette.rug, 0.92 + (h.pick(16 + fi as u32 * 7, 3) as f32) * 0.06);
    match f.kind {
        F::Bed => Some((rect(0.0, hy * 0.72, l + 1.5, d * 0.85), (shade(base, 0.65), base))),
        F::CoffeeTable => Some((rect(0.0, 0.0, l + 1.9, d + 1.8), (shade(base, 0.62), base))),
        F::Table if room == Some(RoomKind::Dining) => Some((rect(0.0, 0.0, l + 2.0, d + 2.0), (shade(base, 0.64), base))),
        F::Bath | F::Shower => Some((rect(0.0, hy + 0.34, 0.80, 0.50), (shade(h.palette.duvet, 0.86), c3(WHITE)))),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn furniture(g: &mut Geo, panes: &mut Geo, h: &House, f: &Furniture, fi: usize, level: &Level, floor_y: f32) {
    let (v, hx, hy) = facing(h, f);
    let (l, d, top, li) = (hx * 2.0, hy * 2.0, f.kind.top_m(), f.level as usize);
    let u = MapVec2::new(v.y, -v.x);
    let back_mid = h.gap(li, step(f.centre, v, -hy));
    let back_l = h.gap(li, step(step(f.centre, v, -hy), u, -hx * 0.7));
    let back_r = h.gap(li, step(step(f.centre, v, -hy), u, hx * 0.7));
    let wall = -hy - back_mid;
    let backed = back_mid < 0.28 && back_l < 0.36 && back_r < 0.36;
    let near_window = h.it.windows.iter().any(|w| {
        w.level == f.level
            && along_from(f.centre, lerp(w.a, w.b, 0.5), u).abs() < hx + len(w.a, w.b) * 0.5 + 0.1
            && (along_from(f.centre, lerp(w.a, w.b, 0.5), v) - wall).abs() < 0.6
    });
    let on_wall = backed && !near_window;
    let own = |salt: u32, n: usize| h.pick(salt + fi as u32 * 13, n);
    let room = h.room(li, f.centre).map(|(_, r)| r.kind);
    let pal = h.palette;
    let (wood, white, steel, dark) = (pal.wood, c3(WHITE), c3(STEEL), c3(DARK));
    let clear = level.ceiling_z - floor_y;
    let mut p = Pen { g, panes, c: f.centre, u, v, floor: floor_y };
    match f.kind {
        F::Sofa | F::Armchair => {
            let fabric = shade(pal.fabric, 0.94 + (own(20, 3) as f32) * 0.05);
            let leather = pal.leather;
            let arm_w = 0.16_f32.min(l * 0.22);
            let inner_l = (l - arm_w * 2.0).max(0.36);
            let seats = (inner_l / 0.68).round().max(1.0);
            let seat_w = inner_l / seats;
            p.timber(shade(wood, 0.62), false).tapered_legs(hx - 0.04, hy - 0.04, 0.11, 0.016, 0.026);
            p.upholster(shade(fabric, 0.84), leather).rbx(0.0, 0.0, 0.11, l, d, 0.18, 0.025);
            p.upholster(shade(fabric, 0.88), leather)
                .rbx(-hx + arm_w * 0.5, 0.02, 0.26, arm_w, d - 0.04, 0.34, 0.042)
                .rbx(hx - arm_w * 0.5, 0.02, 0.26, arm_w, d - 0.04, 0.34, 0.042)
                .rbx(0.0, -hy + 0.11, 0.26, l - 0.04, 0.22, top - 0.32, 0.04);
            for k in 0..seats as usize {
                let sx = (k as f32 + 0.5 - seats * 0.5) * seat_w;
                p.upholster(fabric, leather).rbx(sx, 0.09, 0.29, seat_w - 0.018, d - 0.22, 0.155, 0.045);
                p.upholster(shade(fabric, 0.95), leather).rbx_tilt(sx, -hy + 0.21, 0.43, seat_w - 0.024, 0.17, top - 0.43, 0.048, -0.14, 0.0);
            }
            p.fabric(pal.accent).rbx_tilt(-hx + arm_w + 0.19, -hy + 0.33, 0.44, 0.34, 0.11, 0.32, 0.038, -0.22, 0.14);
            if f.kind == F::Sofa && inner_l > 1.1 {
                let acc2 = mix(pal.accent, c3(WHITE), 0.38);
                p.fabric(acc2).rbx_tilt(hx - arm_w - 0.19, -hy + 0.33, 0.44, 0.32, 0.10, 0.30, 0.036, -0.20, -0.16);
                p.fabric(shade(pal.accent, 0.78))
                    .rbx(hx - arm_w * 0.55, 0.10, 0.56, arm_w + 0.06, 0.40, 0.04, 0.015)
                    .rbx(hx - 0.01, 0.10, 0.22, 0.04, 0.38, 0.36, 0.014);
            }
            if f.kind == F::Sofa && on_wall {
                let art_w = (l * 0.62).clamp(0.85, 1.35);
                p.mirror_or_art(wall, 1.24, art_w, 0.66, own(8, 4) == 0, wood, pal.accent, pal.metal);
            }
        }
        F::Bed => {
            let duvet = shade(pal.duvet, 0.94 + (own(2, 3) as f32) * 0.04);
            p.timber(shade(wood, 0.78), false).tapered_legs(hx - 0.02, hy - 0.02, 0.10, 0.020, 0.030);
            p.timber(wood, true).rbx(0.0, 0.0, 0.10, l, d, 0.18, 0.012);
            p.timber(shade(wood, 0.86), false).rbx(0.0, -hy + 0.035, 0.06, l + 0.02, 0.07, 1.04, 0.014);
            p.upholster(mix(pal.fabric, white, 0.35), false).rbx(0.0, -hy + 0.062, 0.46, l - 0.14, 0.04, 0.56, 0.022);
            p.fabric(white).rbx(0.0, 0.01, 0.28, l - 0.05, d - 0.07, 0.21, 0.035);
            p.fabric(shade(white, 0.96)).rbx(0.0, -hy * 0.34, 0.47, l + 0.02, 0.16, 0.07, 0.025);
            let pillows = ((l / 0.68).floor() as usize).max(1);
            let pw = ((l - 0.14) / pillows as f32 - 0.05).clamp(0.42, 0.62);
            for k in 0..pillows {
                let sx = (k as f32 + 0.5 - pillows as f32 * 0.5) * (pw + 0.05);
                p.fabric(white).rbx_tilt(sx, -hy + 0.28, 0.48, pw, 0.34, 0.14, 0.052, -0.22, 0.0);
            }
            p.fabric(duvet).rbx(0.0, d * 0.16, 0.48, l + 0.04, d * 0.68, (top - 0.46).max(0.11), 0.042);
            p.fabric(pal.accent).rbx(0.0, d * 0.39, 0.495, l + 0.06, d * 0.17, (top - 0.45).max(0.115), 0.036);
            if on_wall {
                p.mirror_or_art(wall, 1.32, (l * 0.55).clamp(0.65, 1.05), 0.54, false, wood, pal.accent, pal.metal);
            }
        }
        F::Table | F::CoffeeTable | F::Desk | F::Workbench => {
            let thick = if f.kind == F::Workbench { 0.065 } else { 0.038 };
            p.timber(wood, true).rbx(0.0, 0.0, top - thick, l, d, thick, 0.010);
            p.timber(shade(wood, 0.80), true).bx(0.0, 0.0, top - thick - 0.05, l - 0.10, d - 0.10, 0.05);
            p.timber(shade(wood, 0.76), false).tapered_legs(hx - 0.03, hy - 0.03, top - thick, 0.018, 0.030);
            match f.kind {
                F::CoffeeTable => {
                    p.timber(shade(wood, 0.86), true).rbx(0.0, 0.0, 0.12, l - 0.14, d - 0.14, 0.024, 0.006);
                    p.paint(c3(BOOKS[own(1, 6)]), 0.65).rbx(hx * 0.36, 0.03, top, 0.26, 0.19, 0.028, 0.004);
                    p.paint(c3(BOOKS[own(2, 6)]), 0.65).rbx(hx * 0.34, 0.02, top + 0.028, 0.22, 0.16, 0.022, 0.004);
                    p.paint(c3(WHITE), 0.16).turned(-hx * 0.32, -0.02, top, &[(0.04, 0.0), (0.042, 0.085), (0.036, 0.085)]);
                }
                F::Table if room == Some(RoomKind::Dining) => {
                    p.fabric(mix(pal.accent, c3(WHITE), 0.45)).bx(0.0, 0.0, top, l * 0.78, 0.26, 0.005);
                    p.paint(pal.accent, 0.18).turned(0.0, 0.0, top + 0.005, &[(0.055, 0.0), (0.085, 0.09), (0.05, 0.18), (0.06, 0.21)]);
                }
                F::Desk if l > 1.0 => {
                    p.timber(shade(wood, 0.88), false).bx(hx - 0.24, 0.0, 0.08, 0.40, d - 0.08, top - 0.12);
                    p.shaker_fronts(wood, true, pal.metal, 1, 0.38, hy - 0.04, 1.0, 0.38, 0.26, (0.0, 0.5));
                    p.metal(dark).bx(0.0, -hy + 0.16, top, 0.22, 0.14, 0.014).bx(0.0, -hy + 0.14, top, 0.035, 0.028, 0.12).rbx(0.0, -hy + 0.16, top + 0.10, 0.56, 0.028, 0.34, 0.006);
                    p.rubber(candy(24, 30, 38)).bx(0.0, -hy + 0.175, top + 0.12, 0.52, 0.006, 0.30);
                    p.rubber(candy(44, 46, 50)).bx(0.0, 0.08, top, 0.36, 0.12, 0.012);
                    p.chrome(pal.metal, 0.22).turned(-hx + 0.18, -hy + 0.16, top, &[(0.065, 0.0), (0.055, 0.02), (0.012, 0.04), (0.012, 0.26)]);
                    p.glow(Color::srgb(1.0, 0.90, 0.72), 0.35).turned(-hx + 0.18, -hy + 0.16, top + 0.24, &[(0.10, 0.0), (0.06, 0.12)]);
                }
                F::Workbench => {
                    p.timber(shade(wood, 0.85), true).bx(0.0, 0.0, 0.20, l - 0.12, d - 0.12, 0.03);
                    p.timber(shade(wood, 1.1), true).bx(0.0, -hy + 0.02, top, l, 0.03, 0.55);
                    p.paint(candy(180, 58, 46), 0.35).rbx(-hx + 0.32, 0.0, top, 0.42, 0.20, 0.18, 0.01);
                    p.galv(steel).bx(hx - 0.25, 0.10, top, 0.14, 0.18, 0.12);
                }
                _ => {}
            }
        }
        F::Chair => {
            let near_island = h.it.furniture.iter().any(|o| {
                o.level == f.level && o.kind == F::Counter && len(o.centre, f.centre) < 1.15 && h.gap(li, step(o.centre, left(o.along), -o.half.y)) > 0.35 && h.gap(li, step(o.centre, left(o.along), o.half.y)) > 0.35
            });
            let seat_h = if near_island { 0.64 } else { top };
            p.timber(shade(wood, 0.78), false).tapered_legs(hx - 0.01, hy - 0.01, seat_h - 0.04, 0.013, 0.020);
            p.timber(wood, true).rbx(0.0, 0.0, seat_h - 0.045, l, d, 0.035, 0.008);
            p.upholster(mix(pal.fabric, pal.accent, 0.25), pal.leather).rbx(0.0, 0.01, seat_h - 0.01, l - 0.03, d - 0.03, 0.042, 0.016);
            if near_island {
                p.metal(dark).bx(0.0, hy - 0.04, 0.22, l - 0.06, 0.018, 0.018).bx(0.0, -hy + 0.04, 0.22, l - 0.06, 0.018, 0.018);
                p.timber(shade(wood, 0.80), false).rbx(0.0, -hy + 0.025, seat_h + 0.03, l - 0.04, 0.03, 0.22, 0.010);
            } else {
                p.timber(shade(wood, 0.80), false)
                    .bx(-hx + 0.022, -hy + 0.022, seat_h, 0.030, 0.030, 0.44)
                    .bx(hx - 0.022, -hy + 0.022, seat_h, 0.030, 0.030, 0.44);
                p.timber(wood, true).rbx_tilt(0.0, -hy + 0.026, seat_h + 0.28, l, 0.032, 0.14, 0.010, -0.08, 0.0);
                p.upholster(mix(pal.fabric, pal.accent, 0.25), pal.leather).rbx_tilt(0.0, -hy + 0.034, seat_h + 0.14, l - 0.08, 0.034, 0.24, 0.014, -0.08, 0.0);
            }
        }
        F::Counter | F::Sink | F::ServiceCounter | F::Pantry => {
            let is_wood_cab = f.kind == F::ServiceCounter;
            let cabinet = if is_wood_cab { wood } else { pal.cabinet };
            let doors = (l / 0.52).round().max(1.0) as usize;
            let island = f.kind == F::Counter && !backed;
            if island {
                p.rubber(dark).bx(0.0, 0.0, 0.0, l - 0.10, d - 0.10, 0.10);
                p.paint(shade(cabinet, 0.86), 0.44).bx(0.0, 0.0, 0.10, l - 0.02, d - 0.02, top - 0.145);
                p.shaker_fronts(cabinet, false, pal.metal, doors, l - 0.02, hy - 0.01, 1.0, 0.12, top - 0.20, (if doors > 1 { 0.0 } else { 1.0 }, 0.85));
                p.shaker_fronts(cabinet, false, pal.metal, doors, l - 0.02, -hy + 0.01, -1.0, 0.12, top - 0.20, (0.0, 0.85));
                p.stone(pal.worktop, Surface::Kerb).rbx(0.0, 0.0, top - 0.045, l + 0.08, d + 0.12, 0.045, 0.010);
                p.timber(wood, true).rbx(-l * 0.22, 0.02, top, 0.34, 0.24, 0.022, 0.005);
                p.paint(c3(WHITE), 0.16).turned(l * 0.18, -0.02, top, &[(0.06, 0.0), (0.12, 0.05), (0.13, 0.08)]);
            } else {
                p.rubber(dark).bx(0.0, -0.04, 0.0, l, d - 0.08, 0.10);
                if is_wood_cab {
                    p.timber(shade(cabinet, 0.78), false);
                } else {
                    p.paint(shade(cabinet, 0.82), 0.45);
                }
                p.bx(0.0, -0.01, 0.10, l, d - 0.02, top - 0.145);
                p.shaker_fronts(cabinet, is_wood_cab, pal.metal, doors, l, hy - 0.004, 1.0, 0.12, top - 0.20, (if doors > 1 { 0.0 } else { 1.0 }, if top > 1.5 { 0.5 } else { 0.86 }));
                if top > 1.5 {
                    p.paint(cabinet, 0.42).rbx(0.0, 0.01, top - 0.04, l + 0.02, d + 0.02, 0.04, 0.008);
                } else {
                    p.stone(pal.worktop, pal.worktop_surface).rbx(0.0, 0.015, top - 0.045, l + 0.01, d + 0.04, 0.045, 0.009);
                }
            }
            match f.kind {
                F::Sink => {
                    p.chrome(steel, 0.18)
                        .rbx(0.0, 0.0, top, 0.64, 0.46, 0.010, 0.004)
                        .turned(0.0, -hy + 0.08, top, &[(0.022, 0.0), (0.018, 0.03), (0.014, 0.24)])
                        .bx(0.0, -hy + 0.15, top + 0.23, 0.020, 0.16, 0.020)
                        .bx(0.0, -hy + 0.22, top + 0.17, 0.018, 0.018, 0.07)
                        .bx(0.055, -hy + 0.08, top + 0.05, 0.07, 0.016, 0.014);
                    p.galv(shade(steel, 0.48)).bx(0.0, 0.02, top + 0.005, 0.52, 0.34, 0.008);
                    if on_wall {
                        p.upper_cabinets(wall, top, l, clear, doors, pal.bath_tile, cabinet, pal.metal);
                    } else if backed {
                        p.ceramic(pal.bath_tile).bx(0.0, wall + 0.014, top, l, 0.024, 0.12);
                    }
                }
                F::ServiceCounter => {
                    p.metal(dark).rbx(hx * 0.45, 0.0, top, 0.32, 0.28, 0.14, 0.012).rbx(hx * 0.45, -0.07, top + 0.14, 0.28, 0.035, 0.22, 0.008);
                    p.rubber(candy(26, 34, 42)).bx(hx * 0.45, -0.052, top + 0.16, 0.24, 0.006, 0.18);
                }
                F::Counter if on_wall => {
                    p.upper_cabinets(wall, top, l, clear, doors, pal.bath_tile, cabinet, pal.metal);
                    let prop_s = (own(9, 3) as f32 - 1.0) * (l * 0.22).min(0.45);
                    match own(10, 4) {
                        0 => {
                            p.chrome(steel, 0.15).turned(prop_s, -0.05, top, &[(0.075, 0.0), (0.085, 0.04), (0.068, 0.20), (0.052, 0.23)]);
                            p.rubber(dark).bx(prop_s + 0.085, -0.05, top + 0.05, 0.025, 0.025, 0.14).bx(prop_s, -0.05, top + 0.22, 0.09, 0.09, 0.02);
                            p.paint(c3(WHITE), 0.16).turned(prop_s - 0.16, 0.04, top, &[(0.036, 0.0), (0.038, 0.09)]);
                        }
                        1 => {
                            p.chrome(steel, 0.16).rbx(prop_s, -0.04, top, 0.24, 0.16, 0.18, 0.020);
                            p.rubber(dark).bx(prop_s, -0.04, top + 0.175, 0.18, 0.08, 0.01);
                            if l >= 1.0 {
                                p.timber(wood, true).rbx(-prop_s * 0.8 + 0.18, 0.05, top, 0.32, 0.22, 0.022, 0.005);
                            }
                        }
                        2 if l >= 0.85 => {
                            p.chrome(steel, 0.26).rbx(prop_s, -0.06, top, 0.46, 0.32, 0.28, 0.014);
                            p.rubber(candy(24, 28, 34)).bx(prop_s - 0.05, 0.102, top + 0.04, 0.28, 0.01, 0.20);
                            p.chrome(steel, 0.18).bx(prop_s + 0.16, 0.102, top + 0.04, 0.08, 0.012, 0.20);
                        }
                        _ => {
                            p.timber(wood, true).rbx(prop_s, 0.02, top, 0.34, 0.24, 0.024, 0.006);
                            p.paint(pal.accent, 0.18).turned(prop_s + 0.18, -0.08, top, &[(0.055, 0.0), (0.065, 0.08), (0.05, 0.17)]);
                        }
                    }
                }
                F::Counter if backed => {
                    p.ceramic(pal.bath_tile).bx(0.0, wall + 0.014, top, l, 0.024, 0.12);
                }
                _ => {}
            }
        }
        F::Fridge => {
            let stainless = h.pick(15, 2) == 0;
            let body = if stainless { steel } else { white };
            p.rubber(dark).bx(0.0, -0.02, 0.0, l - 0.10, d - 0.12, 0.04);
            if stainless { p.chrome(shade(body, 0.92), 0.28); } else { p.paint(shade(body, 0.94), 0.26); }
            p.rbx(0.0, -0.02, 0.04, l - 0.02, d - 0.06, top - 0.04, 0.012);
            if stainless { p.chrome(body, 0.26); } else { p.paint(body, 0.22); }
            p.rbx(0.0, hy - 0.025, 0.07, l - 0.04, 0.045, 1.10, 0.010).rbx(0.0, hy - 0.025, 1.20, l - 0.04, 0.045, top - 1.22, 0.010);
            p.chrome(shade(steel, 0.82), 0.14)
                .bx(-hx + 0.08, hy + 0.015, 0.56, 0.020, 0.030, 0.52)
                .bx(-hx + 0.08, hy + 0.015, 1.28, 0.020, 0.030, 0.34);
            if l >= 0.65 {
                p.rubber(dark).bx(0.05, hy - 0.002, 1.26, 0.14, 0.016, 0.22);
            }
        }
        F::Stove => {
            let stainless = h.pick(15, 2) == 0;
            let body = if stainless { steel } else { white };
            if stainless { p.chrome(body, 0.28); } else { p.paint(body, 0.28); }
            p.rbx(0.0, -0.01, 0.0, l, d - 0.02, top - 0.04, 0.008).bx(0.0, hy - 0.004, 0.12, l - 0.06, 0.016, 0.52);
            p.chrome(steel, 0.15).bx(0.0, hy + 0.026, 0.66, l - 0.14, 0.022, 0.022);
            p.rubber(candy(22, 24, 28)).bx(0.0, 0.0, top - 0.04, l, d, 0.04).bx(0.0, hy + 0.005, 0.20, l - 0.18, 0.010, 0.32);
            for (s, t) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                p.metal(candy(54, 54, 58)).turned(s * l * 0.23, t * d * 0.21, top, &[(0.088 + 0.01 * s * t, 0.0), (0.078, 0.014)]);
                p.chrome(steel, 0.16).knob((s * 0.5 + t) * l * 0.16, hy, top - 0.095, 0.020);
            }
            if on_wall {
                p.ceramic(pal.bath_tile).bx(0.0, wall + 0.014, top, l, 0.024, 0.66);
                let hood_y = 1.55_f32.min(clear - 0.22);
                if hood_y > top + 0.45 {
                    p.chrome(steel, 0.28)
                        .rbx(0.0, wall + 0.24, hood_y, l + 0.02, 0.48, 0.10, 0.010)
                        .rbx(0.0, wall + 0.20, hood_y + 0.10, l * 0.72, 0.36, 0.10, 0.012)
                        .bx(0.0, wall + 0.14, hood_y + 0.20, 0.28, 0.24, (clear - hood_y - 0.20).max(0.05));
                    p.metal(dark).bx(0.0, wall + 0.24, hood_y - 0.006, l - 0.08, 0.36, 0.010);
                    p.glow(Color::srgb(1.0, 0.90, 0.70), 0.36).bx(0.0, wall + 0.16, hood_y - 0.008, l * 0.55, 0.04, 0.010);
                }
            }
        }
        F::Wardrobe | F::Dresser | F::Nightstand | F::TvUnit => {
            let tall = f.kind == F::Wardrobe;
            let foot = if tall { 0.0 } else { 0.10 };
            p.timber(shade(wood, 0.72), false);
            if tall {
                p.bx(0.0, 0.0, 0.0, l - 0.04, d - 0.04, 0.08);
            } else {
                p.tapered_legs(hx - 0.02, hy - 0.02, foot, 0.016, 0.024);
            }
            p.timber(shade(wood, 0.92), false).rbx(0.0, -0.01, 0.08, l, d - 0.02, top - 0.12, 0.008);
            p.timber(shade(wood, 0.82), true).rbx(0.0, 0.0, top - 0.04, l + 0.03, d + 0.02, 0.04, 0.008);
            if tall {
                p.shaker_fronts(wood, true, pal.metal, (l / 0.55).round().max(2.0) as usize, l - 0.04, hy - 0.004, 1.0, 0.12, top - 0.20, (0.0, 0.55));
            } else {
                let rows = ((top - 0.14) / 0.20).round().max(1.0) as usize;
                let rh = (top - 0.17) / rows as f32;
                for k in 0..rows {
                    let y = 0.11 + k as f32 * rh;
                    p.timber(wood, true).rbx(0.0, hy - 0.004, y, l - 0.05, 0.016, rh - 0.018, 0.004);
                    p.chrome(pal.metal, 0.18).knob(-l * 0.25, hy + 0.004, y + (rh - 0.018) * 0.5, 0.014).knob(l * 0.25, hy + 0.004, y + (rh - 0.018) * 0.5, 0.014);
                }
            }
            match f.kind {
                F::TvUnit => {
                    let wide = (l - 0.18).min(1.18);
                    p.metal(dark).bx(0.0, -0.02, top, 0.34, 0.18, 0.014).bx(0.0, -0.04, top, 0.055, 0.03, 0.09).rbx(0.0, -0.04, top + 0.08, wide, 0.032, wide * 0.56, 0.006);
                    p.rubber(candy(22, 26, 34)).bx(0.0, -0.022, top + 0.10, wide - 0.04, 0.006, wide * 0.56 - 0.04);
                }
                F::Nightstand => {
                    p.paint(pal.accent, 0.18).turned(0.0, 0.0, top, &[(0.06, 0.0), (0.072, 0.08), (0.045, 0.16), (0.018, 0.20)]);
                    p.glow(Color::srgb(1.0, 0.90, 0.72), 0.38).turned(0.0, 0.0, top + 0.18, &[(0.11, 0.0), (0.075, 0.15)]);
                }
                F::Dresser if on_wall => p.mirror_or_art(wall, top + 0.18, 0.64, 0.76, room == Some(RoomKind::Bedroom), wood, pal.accent, pal.metal),
                _ => {}
            }
        }
        F::Bookcase | F::Shelving | F::ShopShelf => {
            let is_wood = f.kind == F::Bookcase;
            let frame = if is_wood { wood } else { candy(126, 130, 136) };
            let rows = (top / 0.38).floor().max(2.0) as usize;
            if is_wood { p.timber(frame, false); } else { p.galv(frame); }
            p.bx(-hx + 0.02, 0.0, 0.0, 0.04, d, top).bx(hx - 0.02, 0.0, 0.0, 0.04, d, top);
            if f.kind != F::Shelving {
                if is_wood { p.timber(shade(frame, 0.78), false); } else { p.paint(shade(frame, 0.86), 0.45); }
                p.bx(0.0, if is_wood { -hy + 0.01 } else { 0.0 }, 0.0, l - 0.04, 0.02, top);
            }
            if is_wood {
                p.timber(shade(wood, 0.85), true).rbx(0.0, 0.01, top - 0.035, l + 0.03, d + 0.03, 0.035, 0.006);
            }
            for k in 0..=rows {
                let y = k as f32 * (top - 0.03) / rows as f32;
                if is_wood { p.timber(frame, true); } else { p.galv(frame); }
                p.bx(0.0, 0.0, y, l - 0.04, d, 0.028);
                let stock = if k == rows { 0 } else { (l / 0.22) as usize };
                for j in 0..stock {
                    let (roll, w) = (sim::map::vary(fi as f32 * 3.1 + j as f32, k as f32 * 5.3, 7), (l - 0.12) / stock as f32);
                    let (tall, s) = ((0.52 + (roll % 36) as f32 / 100.0) * (top / rows as f32 - 0.05), (j as f32 + 0.5) * w - (l - 0.12) * 0.5);
                    match f.kind {
                        F::Bookcase if roll % 7 == 0 => {
                            p.paint(pal.accent, 0.18).turned(s, 0.02, y + 0.028, &[(0.042, 0.0), (0.056, 0.07), (0.035, 0.15)]);
                        }
                        F::Bookcase => {
                            let n_books = 2 + (roll % 3) as usize;
                            let bw = (w - 0.02) / n_books as f32;
                            for b in 0..n_books {
                                let bs = s - (w - 0.02) * 0.5 + (b as f32 + 0.5) * bw;
                                let bh = tall * (0.82 + ((roll >> (b * 3)) % 25) as f32 * 0.01);
                                let bc = c3(BOOKS[((roll >> (b * 4 + 4)) as usize) % BOOKS.len()]);
                                p.paint(bc, 0.68).bx(bs, 0.02, y + 0.028, (bw - 0.004).max(0.015), d - 0.10, bh);
                            }
                        }
                        F::ShopShelf => {
                            p.paint(c3(BOOKS[(roll >> 8) as usize % 6]), 0.42).rbx(s, hy * 0.48, y + 0.028, w - 0.03, hy * 0.78, tall, 0.008);
                            p.paint(mix(pal.accent, c3(BOOKS[(roll >> 12) as usize % 6]), 0.5), 0.45).rbx(s, -hy * 0.48, y + 0.028, w - 0.03, hy * 0.78, tall * 0.82, 0.008);
                        }
                        _ if roll % 3 > 0 => {
                            p.paint(shade(c3(CARD), 0.82 + (roll % 5) as f32 * 0.07), 0.84).bx(s, 0.0, y + 0.028, w - 0.04, d - 0.08, tall * 0.80);
                        }
                        _ => {
                            p.chrome(steel, 0.25).turned(s, 0.0, y + 0.028, &[(0.07, 0.0), (0.07, 0.17)]);
                        }
                    }
                }
            }
        }
        F::Toilet => {
            p.paint(white, 0.16)
                .rbx(0.0, -hy + 0.13, 0.0, 0.24, 0.22, 0.38, 0.015)
                .rbx(0.0, -hy + 0.12, 0.36, 0.40, 0.20, 0.38, 0.020)
                .rbx(0.0, -hy + 0.12, 0.74, 0.42, 0.22, 0.035, 0.010)
                .turned(0.0, 0.05, 0.0, &[(0.13, 0.0), (0.12, 0.20), (0.19, 0.34), (0.20, top - 0.03)]);
            p.paint(shade(white, 0.94), 0.18).rbx(0.0, 0.05, top - 0.03, 0.37, 0.42, 0.032, 0.012);
            p.chrome(steel, 0.12).knob(0.0, -hy + 0.22, 0.62, 0.018);
        }
        F::Basin => {
            p.paint(white, 0.16)
                .turned(0.0, -0.04, 0.0, &[(0.10, 0.0), (0.075, 0.45), (0.115, top - 0.16)])
                .rbx(0.0, 0.0, top - 0.16, l, d, 0.16, 0.022);
            p.paint(shade(white, 0.80), 0.18).bx(0.0, 0.03, top, l - 0.12, d - 0.16, 0.004);
            p.chrome(steel, 0.12).bx(0.0, -hy + 0.06, top, 0.028, 0.028, 0.12).bx(0.0, -hy + 0.10, top + 0.10, 0.024, 0.10, 0.024);
            if on_wall {
                p.mirror_or_art(wall, 1.15, 0.54, 0.68, true, wood, pal.accent, pal.metal);
            }
        }
        F::Bath | F::Shower => {
            let (rim, deep) = if f.kind == F::Bath { (top, top - 0.14) } else { (0.09, 0.05) };
            p.paint(shade(white, 0.96), 0.16).bx(0.0, 0.0, 0.0, l, d, rim - deep);
            p.paint(white, 0.16)
                .rbx(0.0, hy - 0.04, rim - deep, l, 0.08, deep, 0.016)
                .rbx(0.0, -hy + 0.04, rim - deep, l, 0.08, deep, 0.016)
                .rbx(hx - 0.05, 0.0, rim - deep, 0.10, d - 0.14, deep, 0.016)
                .rbx(-hx + 0.05, 0.0, rim - deep, 0.10, d - 0.14, deep, 0.016);
            p.paint(shade(white, 0.78), 0.18).bx(0.0, 0.0, rim - deep, l - 0.20, d - 0.16, 0.005);
            p.chrome(steel, 0.12).bx(-hx + 0.05, 0.0, rim, 0.036, 0.14, 0.10);
            if f.kind == F::Shower {
                let cloth = shade(pal.duvet, 0.96);
                p.chrome(steel, 0.14)
                    .bx(0.0, -hy + 0.04, 0.90, 0.022, 0.022, 1.08)
                    .bx(0.0, -hy + 0.13, 1.95, 0.12, 0.18, 0.028)
                    .bx(0.0, hy - 0.02, 1.95, l, 0.022, 0.022)
                    .bx(-hx + 0.02, hy - 0.02, rim, 0.028, 0.028, 1.96 - rim)
                    .bx(hx - 0.02, hy - 0.02, rim, 0.028, 0.028, 1.96 - rim);
                for k in 0..6 {
                    let wave = (k as f32 * 1.2).sin();
                    p.fabric(shade(cloth, 0.92 + 0.10 * wave)).bx(-hx + 0.07 + k as f32 * 0.075, hy - 0.032 + 0.018 * wave, 0.18, 0.085, 0.022, 1.76);
                }
            }
        }
        F::Washer => {
            p.paint(white, 0.26).rbx(0.0, -0.01, 0.0, l, d - 0.02, top, 0.010);
            p.paint(shade(white, 0.88), 0.30).bx(0.0, hy - 0.004, top - 0.13, l - 0.04, 0.012, 0.10);
            p.chrome(steel, 0.14).knob(0.0, hy - 0.01, 0.38, 0.21);
            p.rubber(candy(32, 38, 48)).knob(0.0, hy, 0.38, 0.16);
            p.metal(dark).knob(hx - 0.10, hy, top - 0.08, 0.024);
        }
        F::Furnace => {
            p.galv(candy(150, 152, 150)).rbx(0.0, 0.0, 0.0, l - 0.10, d - 0.10, top, 0.010);
            p.metal(candy(120, 124, 126)).bx(0.0, hy - 0.05, 0.10, l - 0.20, 0.012, 0.60).bx(0.0, hy - 0.05, 0.80, l - 0.20, 0.012, 0.50);
            p.galv(steel).bx(0.0, 0.0, top, l - 0.30, d - 0.30, (clear - top).max(0.05));
            p.paint(pal.accent, 0.45).bx(hx - 0.20, hy - 0.04, 1.0, 0.12, 0.012, 0.08);
        }
        F::WaterHeater => {
            p.paint(candy(228, 228, 222), 0.32).turned(0.0, 0.0, 0.0, &[(0.20, 0.0), (hx - 0.03, 0.05), (hx - 0.03, top - 0.08), (hx - 0.10, top)]);
            p.chrome(candy(186, 120, 74), 0.24).bx(-0.10, 0.0, top, 0.028, 0.028, (clear - top).max(0.05)).bx(0.10, 0.0, top, 0.028, 0.028, (clear - top).max(0.05));
            p.metal(dark).bx(0.0, hx - 0.04, 0.25, 0.12, 0.06, 0.16);
        }
        F::Boxes => {
            let card = c3(CARD);
            p.paint(card, 0.86).bx(-l * 0.20, 0.0, 0.0, l * 0.56, d * 0.92, top * 0.50);
            p.paint(shade(card, 0.86), 0.86).bx(l * 0.27, -d * 0.12, 0.0, l * 0.42, d * 0.62, top * 0.40);
            p.paint(shade(card, 1.10), 0.86).bx(-l * 0.16, 0.03, top * 0.50, l * 0.46, d * 0.70, top * 0.50);
            p.paint(candy(214, 196, 150), 0.55).bx(-l * 0.16, 0.03, top, l * 0.46, 0.06, 0.003).bx(-l * 0.20, 0.0, top * 0.50, 0.06, d * 0.92, 0.003);
        }
        F::KitchenBin => {
            if own(1, 2) == 0 {
                p.galv(steel);
            } else {
                p.paint(pal.cabinet, 0.36);
            }
            p.turned(0.0, 0.0, 0.0, &[(hx - 0.06, 0.0), (hx - 0.03, top - 0.10)]);
            p.rubber(dark).turned(0.0, 0.0, top - 0.10, &[(hx - 0.02, 0.0), (hx - 0.02, 0.04), (hx - 0.10, 0.10)]).bx(0.0, hy - 0.04, 0.0, 0.10, 0.07, 0.025);
        }
        F::Car => {
            crate::car::parked(p.g, p.panes, to_bevy(f.centre, floor_y), f.along, l.max(d), l.min(d), sim::map::vary(f.centre.x, f.centre.y, 3));
        }
    }
}
