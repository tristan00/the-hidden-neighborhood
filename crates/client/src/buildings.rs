use std::collections::BTreeSet;

use bevy::prelude::*;
use sim::map::{
    centroid, dist_to_way, door_of, front_of, roof_pieces, shop_slots, Front, PieceKind, RoofPiece, BAY, PARAPET_OUT, PARAPET_RISE, PORCH_DEEP, PORCH_FLOOR, is_rectangle, outset, pitched_roof, point_in_polygon, roof_height, vary, Building, BuildingKind, MapData, Passage, PassageKind, RoofShape, Vec2 as MapVec2, WallKind, OUTER_WALL_M, STEP_HALF_ALONG, STEP_HALF_OUT, STEP_OUT, STEP_TOP,
};

use crate::engine::look;
use crate::geom::{signed_area, to_bevy, triangulate, Geo};
use crate::kit::Kit;
use crate::paint::{candy, shade, tone};
use crate::props::{pick, DARK, STEEL};
use crate::surface::Surface as S;
use crate::vernacular::{self, Eaves, Entry, Facade, Hood};
use crate::world_mesh::{building_paint, building_seed, greenhouse, home, lerp2, pool_disc, shop_look, shop_unit, window_spill, Layers};

pub const DOORWAY_HALF: f32 = 0.46;

type Skin = (Color, S, f32);

#[derive(Clone, Copy)]
struct Cut {
    d0: f32,
    d1: f32,
    y0: f32,
    y1: f32,
}

#[derive(Clone, Copy)]
struct Win {
    d: f32,
    y: f32,
    w: f32,
    h: f32,
    row: i32,
    id: Option<usize>,
    raised: f32,
}

impl Win {
    fn cut(&self) -> Cut {
        Cut { d0: self.d - self.w * 0.5, d1: self.d + self.w * 0.5, y0: self.y - self.h * 0.5, y1: self.y + self.h * 0.5 }
    }
}

struct Edge {
    a: MapVec2,
    u: MapVec2,
    len: f32,
    yaw: f32,
}

impl Edge {
    fn of(poly: &[MapVec2], i: usize) -> Edge {
        let (mut a, mut b) = (poly[i], poly[(i + 1) % poly.len()]);
        if signed_area(poly) < 0.0 {
            std::mem::swap(&mut a, &mut b);
        }
        let len = (b.x - a.x).hypot(b.y - a.y).max(1e-4);
        let u = MapVec2::new((b.x - a.x) / len, (b.y - a.y) / len);
        Edge { a, u, len, yaw: u.y.atan2(u.x) }
    }

    fn at(&self, d: f32, out: f32) -> MapVec2 {
        MapVec2::new(self.a.x + self.u.x * d + self.u.y * out, self.a.y + self.u.y * d - self.u.x * out)
    }

    fn along(&self, p: MapVec2) -> f32 {
        (p.x - self.a.x) * self.u.x + (p.y - self.a.y) * self.u.y
    }

    fn kit<'a>(&self, g: &'a mut Geo) -> Kit<'a> {
        Kit::new(g, to_bevy(self.a, 0.0), self.yaw)
    }
}

fn paint_as(k: &mut Kit, s: Skin) {
    k.paint(s.0, s.1, s.2);
}

fn quad(k: &mut Kit, v: [Vec3; 4], out: Vec3) {
    let [a, b, c, d] = v.map(|p| k.p(p));
    let out = k.q * out;
    k.g.quad(a, b, c, d, out);
}

const GRIME: f32 = 0.9;

fn soiled(k: &mut Kit, d0: f32, d1: f32, y0: f32, y1: f32, cuts: &[Cut]) {
    let mid = GRIME.clamp(y0, y1);
    let from = k.g.mark();
    pierced(k, d0, d1, y0, mid, 0.0, cuts);
    let base = k.at.y;
    k.g.tint_from(from, |p| 0.62 + 0.38 * ((p.y - base) / GRIME).clamp(0.0, 1.0).sqrt());
    pierced(k, d0, d1, mid, y1, 0.0, cuts);
}

fn pierced(k: &mut Kit, d0: f32, d1: f32, y0: f32, y1: f32, z: f32, cuts: &[Cut]) {
    let cuts: Vec<Cut> = cuts.iter().filter(|c| c.d1 > d0 && c.d0 < d1 && c.y1 > y0 && c.y0 < y1).copied().collect();
    let mut xs: Vec<f32> = [d0, d1].into_iter().chain(cuts.iter().flat_map(|c| [c.d0, c.d1])).filter(|x| *x >= d0 && *x <= d1).collect();
    xs.sort_by(f32::total_cmp);
    for w in xs.windows(2) {
        if w[1] - w[0] < 1e-4 {
            continue;
        }
        let mid = (w[0] + w[1]) * 0.5;
        let mut holes: Vec<(f32, f32)> = cuts.iter().filter(|c| c.d0 < mid && c.d1 > mid).map(|c| (c.y0.max(y0), c.y1.min(y1))).collect();
        holes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut y = y0;
        for (lo, hi) in holes.into_iter().chain([(y1, y1)]) {
            if lo - y > 1e-4 {
                quad(k, [Vec3::new(w[0], y, z), Vec3::new(w[1], y, z), Vec3::new(w[1], lo, z), Vec3::new(w[0], lo, z)], Vec3::Z);
            }
            y = y.max(hi);
        }
    }
}

fn reveal(k: &mut Kit, c: &Cut, z0: f32, z1: f32) {
    let v = |d: f32, y: f32, z: f32| Vec3::new(d, y, z);
    quad(k, [v(c.d0, c.y0, z0), v(c.d0, c.y1, z0), v(c.d0, c.y1, z1), v(c.d0, c.y0, z1)], Vec3::X);
    quad(k, [v(c.d1, c.y0, z0), v(c.d1, c.y1, z0), v(c.d1, c.y1, z1), v(c.d1, c.y0, z1)], -Vec3::X);
    quad(k, [v(c.d0, c.y1, z0), v(c.d1, c.y1, z0), v(c.d1, c.y1, z1), v(c.d0, c.y1, z1)], -Vec3::Y);
    quad(k, [v(c.d0, c.y0, z0), v(c.d1, c.y0, z0), v(c.d1, c.y0, z1), v(c.d0, c.y0, z1)], Vec3::Y);
}

fn glazing(k: &mut Kit, c: &Cut, z: f32, hash: u32) {
    let (w, h) = (c.d1 - c.d0, c.y1 - c.y0);
    let mut pane = |d0: f32, d1: f32, y0: f32, y1: f32, col: Color| {
        k.paint(col, S::Glass, 0.03);
        quad(k, [Vec3::new(d0, y0, z), Vec3::new(d1, y0, z), Vec3::new(d1, y1, z), Vec3::new(d0, y1, z)], Vec3::Z);
    };
    let room = [candy(48, 56, 62), candy(54, 60, 64), candy(64, 62, 58)][(hash >> 3) as usize % 3];
    let cloth = [candy(176, 168, 152), candy(142, 148, 146), candy(160, 132, 112), candy(120, 128, 140), candy(188, 184, 176)][(hash >> 7) as usize % 5];
    match hash % 6 {
        0 | 1 => {
            let s = w * (0.16 + 0.1 * (hash >> 11 & 3) as f32 / 3.0);
            for i in 0..3 {
                let (x, k2) = (s * i as f32 / 3.0, 0.82 + 0.18 * (i % 2) as f32);
                pane(c.d0 + x, c.d0 + x + s / 3.0, c.y0, c.y1, shade(cloth, k2 * 0.7));
                pane(c.d1 - x - s / 3.0, c.d1 - x, c.y0, c.y1, shade(cloth, k2 * 0.7));
            }
            pane(c.d0 + s, c.d1 - s, c.y0, c.y1, room);
        }
        2 => {
            let drop = c.y1 - h * (0.25 + 0.5 * (hash >> 11 & 7) as f32 / 7.0);
            pane(c.d0, c.d1, drop, c.y1, shade(candy(206, 202, 192), 0.72));
            pane(c.d0, c.d1, c.y0, drop, room);
        }
        3 => {
            let n = (h / 0.14).ceil().max(2.0) as i32;
            for i in 0..n {
                pane(c.d0, c.d1, c.y0 + h * i as f32 / n as f32, c.y0 + h * (i + 1) as f32 / n as f32, shade(candy(196, 194, 188), if i % 2 == 0 { 0.6 } else { 0.48 }));
            }
        }
        _ => {
            pane(c.d0, c.d1, c.y0, c.y0 + h * 0.5, shade(room, 0.85));
            pane(c.d0, c.d1, c.y0 + h * 0.5, c.y1, room);
        }
    }
}

#[derive(Clone, Copy)]
struct Look<'a> {
    fa: &'a Facade,
    wall: Skin,
    trim: Color,
    cased: bool,
    shutter: Color,
    seed: u32,
}

fn window(l: &mut Layers, pools: &mut Geo, e: &Edge, w: &Win, s: &Look, hash: u32) {
    let c = w.cut();
    let depth = if s.cased { 0.035 } else { s.fa.reveal.max(0.07) };
    let k = &mut e.kit(&mut l.solid);
    paint_as(k, (shade(s.wall.0, 0.95), s.wall.1, s.wall.2));
    reveal(k, &c, 0.0, -depth - 0.03);
    glazing(k, &c, -depth - 0.01, hash);
    let bar = |k: &mut Kit, x: f32, y: f32, bw: f32, bh: f32, z: f32, t: f32| {
        k.slab(Vec3::new(x, y, z), Vec3::new(bw, bh, t));
    };
    k.paint(s.fa.frame, S::Paint, 0.5);
    let z = -depth + 0.012;
    for sg in [-1.0f32, 1.0] {
        bar(k, w.d + sg * (w.w * 0.5 - 0.025), w.y, 0.05, w.h, z, 0.05);
        bar(k, w.d, w.y + sg * (w.h * 0.5 - 0.025), w.w, 0.05, z, 0.05);
    }
    let (pc, pr) = if w.h < 0.9 { (1, 1) } else { s.fa.panes };
    for q in 1..pc {
        bar(k, c.d0 + w.w * q as f32 / pc as f32, w.y, 0.024, w.h, z - 0.006, 0.03);
    }
    for q in 1..pr {
        let thick = if pr == 2 { 0.055 } else { 0.024 };
        bar(k, w.d, c.y0 + w.h * q as f32 / pr as f32, w.w, thick, z, if pr == 2 { 0.05 } else { 0.03 });
    }
    if w.raised > 0.0 {
        let up = w.raised.clamp(0.15, w.h * 0.5 - 0.06);
        k.paint(candy(6, 6, 8), S::Plain, 0.0);
        bar(k, w.d, c.y0 + up * 0.5, w.w - 0.1, up, z - 0.015, 0.01);
        k.paint(s.fa.frame, S::Paint, 0.5);
        for y in [up, up + w.h * 0.5] {
            bar(k, w.d, c.y0 + y, w.w - 0.06, 0.05, z + 0.02, 0.04);
        }
    }
    if s.cased {
        k.paint(s.trim, S::Paint, 0.5);
        for sg in [-1.0f32, 1.0] {
            bar(k, w.d + sg * (w.w * 0.5 + 0.045), w.y, 0.09, w.h + 0.02, 0.012, 0.03);
        }
        bar(k, w.d, c.y1 + 0.055, w.w + 0.2, 0.11, 0.014, 0.034);
        bar(k, w.d, c.y1 + 0.12, w.w + 0.26, 0.024, 0.025, 0.06);
        bar(k, w.d, c.y0 - 0.025, w.w + 0.26, 0.045, 0.03, 0.09);
    } else {
        if let Some(lc) = s.fa.lintel {
            hood(k, &c, s.fa.hood, lc, s.wall.1);
        }
        k.paint(s.fa.sill.unwrap_or(s.fa.frame), S::Concrete, 0.0);
        bar(k, w.d, c.y0 - 0.035, w.w + 0.18, 0.07, 0.0, 0.14);
    }
    if s.fa.shutters && w.w <= 1.4 && w.h > 0.8 {
        for sg in [-1.0f32, 1.0] {
            let x = w.d + sg * (w.w * 0.5 + if s.cased { 0.33 } else { 0.28 });
            k.paint(shade(s.shutter, 0.8), S::Paint, 0.5);
            bar(k, x, w.y, 0.4, w.h + 0.06, 0.016, 0.02);
            k.paint(s.shutter, S::Paint, 0.5);
            for side in [-0.175, 0.175] {
                bar(k, x + side, w.y, 0.05, w.h + 0.06, 0.026, 0.026);
            }
            for y in [-0.5f32, 0.0, 0.5] {
                bar(k, x, w.y + y * w.h, 0.4, 0.07, 0.026, 0.026);
            }
            let n = (w.h / 0.075) as i32;
            for i in 0..n {
                k.slope(Vec3::new(x, c.y0 + w.h * (i as f32 + 0.5) / n as f32, 0.028), Vec3::new(0.3, 0.05, 0.008), Quat::from_rotation_x(-0.5));
            }
        }
    }
    if hash % 100 < 52 {
        let amber = if hash >> 8 & 3 == 0 { (255, 190, 100) } else { (255, 210, 122) };
        let k = &mut e.kit(pools);
        k.g.colour(Color::srgba_u8(amber.0, amber.1, amber.2, 235));
        quad(k, [Vec3::new(c.d0, c.y0, -depth + 0.001), Vec3::new(c.d1, c.y0, -depth + 0.001), Vec3::new(c.d1, c.y1, -depth + 0.001), Vec3::new(c.d0, c.y1, -depth + 0.001)], Vec3::Z);
        if w.row == 0 {
            let (out, along) = (Vec3::new(e.u.y, 0.0, e.u.x), Vec3::new(e.u.x, 0.0, -e.u.y));
            window_spill(pools, to_bevy(e.at(w.d, 0.05), 0.075), out, along, (255, 196, 110), 3.6, w.w);
        }
    }
}

fn hood(k: &mut Kit, c: &Cut, style: Hood, col: Color, wall: S) {
    let (mid, w) = ((c.d0 + c.d1) * 0.5, c.d1 - c.d0);
    match style {
        Hood::None => {
            k.paint(col, S::Concrete, 0.0);
            k.slab(Vec3::new(mid, c.y1 + 0.1, 0.004), Vec3::new(w + 0.3, 0.2, 0.02));
        }
        Hood::Soldier => {
            let n = ((w + 0.22) / 0.075).round() as i32;
            for i in 0..n {
                let t = (i as f32 + 0.5) / n as f32 - 0.5;
                k.paint(shade(col, 0.92 + 0.05 * (i * 5 % 4) as f32), S::Plain, 0.0);
                k.slab(Vec3::new(mid + t * (w + 0.22), c.y1 + 0.115, 0.002), Vec3::new((w + 0.22) / n as f32 - 0.01, 0.215, 0.018));
            }
        }
        Hood::Arch => {
            let (rise, n) = ((w * 0.18).min(0.24), 11);
            let at = |t: f32, up: f32| Vec3::new(mid + t * (w * 0.5 + 0.1 + up * 0.25), c.y1 - 0.04 + rise * (1.0 - t * t) + up, 0.0);
            for i in 0..n {
                let (a, b) = (i as f32 / n as f32 * 2.0 - 1.0, (i + 1) as f32 / n as f32 * 2.0 - 1.0);
                let key = i == n / 2;
                k.paint(shade(col, if key { 1.12 } else { 0.92 + 0.06 * (i % 3) as f32 }), if wall == S::Brick { S::Plain } else { S::Concrete }, 0.0);
                let (z, up) = (0.035 + 0.02 * key as u8 as f32, 0.24 + 0.06 * key as u8 as f32);
                let [p, q, r, s] = [at(a + 0.012, 0.0), at(b - 0.012, 0.0), at(b - 0.012, up), at(a + 0.012, up)].map(|v| v + Vec3::Z * z);
                quad(k, [p, q, r, s], Vec3::Z);
                quad(k, [s, r, r - Vec3::Z * z, s - Vec3::Z * z], Vec3::Y);
                quad(k, [p, q, q - Vec3::Z * z, p - Vec3::Z * z], -Vec3::Y);
            }
        }
        Hood::Pediment => {
            k.paint(col, S::Concrete, 0.0);
            for s in [-1.0f32, 1.0] {
                k.slab(Vec3::new(mid + s * (w * 0.5 + 0.09), (c.y0 + c.y1) * 0.5, 0.02), Vec3::new(0.16, c.y1 - c.y0 + 0.1, 0.05));
                k.slab(Vec3::new(mid + s * (w * 0.5 + 0.09), c.y1 + 0.16, 0.07), Vec3::new(0.12, 0.22, 0.14));
            }
            k.slab(Vec3::new(mid, c.y1 + 0.11, 0.025), Vec3::new(w + 0.34, 0.18, 0.06));
            k.slab(Vec3::new(mid, c.y1 + 0.3, 0.1), Vec3::new(w + 0.56, 0.08, 0.2));
        }
    }
}

fn entrance(k: &mut Kit, d: f32, fa: &Facade, trim: Color, roof: Skin, limit: f32) {
    let slope = 0.5f32;
    match fa.entry {
        Entry::Plain => {}
        Entry::Slab if limit > 2.75 => {
            k.paint(candy(176, 174, 168), S::Concrete, 0.0);
            k.slab(Vec3::new(d, 2.5, 0.45), Vec3::new(1.7, 0.12, 0.9));
            k.paint(DARK, S::Paint, 0.4);
            k.slab(Vec3::new(d, 2.5, 0.905), Vec3::new(1.72, 0.14, 0.02));
        }
        Entry::Gable if limit > 3.1 => {
            let (half, deep) = (0.85, 0.85);
            for s in [-1.0f32, 1.0] {
                paint_as(k, roof);
                k.slope(Vec3::new(d + s * half * 0.5, 2.5 + half * slope * 0.5, deep * 0.5), Vec3::new(half / slope.atan().cos() + 0.1, 0.07, deep + 0.1), Quat::from_rotation_z(-s * slope.atan()));
                k.paint(trim, S::Paint, 0.5);
                k.slope(Vec3::new(d + s * half * 0.5, 2.46 + half * slope * 0.5, deep + 0.03), Vec3::new(half / slope.atan().cos() + 0.1, 0.12, 0.03), Quat::from_rotation_z(-s * slope.atan()));
                k.slab(Vec3::new(d + s * (half - 0.1), 2.4, deep * 0.5), Vec3::new(0.08, 0.1, deep));
                k.slope(Vec3::new(d + s * (half - 0.1), 2.14, deep * 0.4), Vec3::new(0.07, 0.07, 0.95), Quat::from_rotation_x(-0.65));
            }
            k.plate(Vec3::new(d, 2.42, deep - 0.02), &[(-half + 0.06, 0.0), (half - 0.06, 0.0), (0.0, half * slope)], 0.03);
        }
        Entry::Portal if limit > 2.7 => {
            k.paint(trim, S::Paint, 0.5);
            for s in [-1.0f32, 1.0] {
                k.slab(Vec3::new(d + s * 0.72, 1.12, 0.04), Vec3::new(0.2, 2.24, 0.08));
                k.slab(Vec3::new(d + s * 0.72, 0.16, 0.05), Vec3::new(0.26, 0.28, 0.1));
                k.slab(Vec3::new(d + s * 0.72, 2.2, 0.06), Vec3::new(0.27, 0.1, 0.12));
            }
            k.slab(Vec3::new(d, 2.38, 0.06), Vec3::new(1.72, 0.24, 0.12));
            k.slab(Vec3::new(d, 2.53, 0.11), Vec3::new(1.9, 0.07, 0.22));
            if limit > 3.2 {
                k.plate(Vec3::new(d, 2.57, 0.08), &[(-0.92, 0.0), (0.92, 0.0), (0.0, 0.42)], 0.14);
            }
        }
        _ => {}
    }
}

fn eaves(k: &mut Kit, e: &Edge, bd: &Building, fa: &Facade, trim: Color) {
    let h = bd.height;
    let (gap, size, y, col) = match fa.eaves {
        Eaves::Plain => return,
        Eaves::Brackets => (0.75, Vec3::new(0.12, 0.3, 0.3), h - 0.24, trim),
        Eaves::Rafters => (0.6, Vec3::new(0.06, 0.11, 0.42), h - 0.12, trim),
        Eaves::Vigas => (0.85, Vec3::new(0.16, 0.16, 0.36), h - 0.35, candy(96, 68, 48)),
    };
    let n = (e.len / gap) as i32;
    for i in 0..n {
        let d = e.len * (i as f32 + 0.5) / n as f32;
        if fa.eaves != Eaves::Vigas && roof_height(bd, e.at(d, -0.1)) > h + 0.25 {
            continue;
        }
        let c = Vec3::new(d, y, size.z * 0.5);
        if fa.eaves == Eaves::Vigas {
            k.paint(col, S::Timber, 0.1);
            k.taper(c - Vec3::Z * 0.2, c + Vec3::Z * 0.2, 0.085, 0.08, 9);
        } else {
            k.paint(col, S::Paint, 0.5);
            k.slab(c, size);
        }
    }
    if fa.eaves == Eaves::Brackets {
        k.paint(trim, S::Paint, 0.5);
        k.slab(Vec3::new(e.len * 0.5, h - 0.46, 0.02), Vec3::new(e.len, 0.08, 0.04));
    }
}

fn corners(k: &mut Kit, len: f32, h: f32, col: Color) {
    k.paint(col, S::Concrete, 0.0);
    let n = (h / 0.34) as i32;
    for i in 0..n {
        let w = if i % 2 == 0 { 0.46 } else { 0.28 };
        for (x, s) in [(0.0, 1.0f32), (len, -1.0)] {
            k.slab(Vec3::new(x + s * (w * 0.5 - 0.03), (i as f32 + 0.5) * 0.34, 0.015), Vec3::new(w, 0.31, 0.035));
        }
    }
}

fn condenser(k: &mut Kit, d: f32) {
    k.paint(candy(186, 184, 174), S::Concrete, 0.0);
    k.slab(Vec3::new(d, 0.05, 0.55), Vec3::new(1.0, 0.1, 1.0));
    k.paint(candy(170, 172, 168), S::Paint, 0.5);
    k.round(Vec3::new(d, 0.5, 0.55), Vec3::new(0.82, 0.8, 0.82), 0.05, Quat::IDENTITY);
    k.paint(candy(116, 118, 116), S::Paint, 0.5);
    for i in 0..14 {
        k.slab(Vec3::new(d, 0.2 + i as f32 * 0.045, 0.55), Vec3::new(0.835, 0.014, 0.835));
    }
    k.paint(DARK, S::Plastic, 0.5);
    k.turn(Vec3::new(d, 0.9, 0.55), Vec3::Y, &[(0.34, 0.0), (0.34, 0.02), (0.1, 0.05), (0.0, 0.05)], 20);
    k.paint(candy(40, 40, 42), S::Rubber, 0.0);
    k.tube(&[Vec3::new(d + 0.2, 0.3, 0.2), Vec3::new(d + 0.3, 0.35, 0.06), Vec3::new(d + 0.3, 0.6, 0.0)], 0.025, 6);
}

fn fittings(l: &mut Layers, e: &Edge, cuts: &[Cut], bd: &Building, map: &MapData, seed: u32, front: bool) {
    let mut edges: Vec<f32> = cuts.iter().filter(|c| c.y0 < 2.4).flat_map(|c| [c.d0, c.d1]).chain([0.0, e.len]).collect();
    edges.sort_by(f32::total_cmp);
    let Some(gap) = edges.windows(2).filter(|w| !cuts.iter().any(|c| c.y0 < 2.4 && c.d0 < (w[0] + w[1]) * 0.5 && c.d1 > (w[0] + w[1]) * 0.5)).max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0]))) else { return };
    let (wide, mid) = (gap[1] - gap[0], (gap[0] + gap[1]) * 0.5);
    let clear = |d: f32, out: f32| !map.is_blocked(e.at(d, out));
    if wide < 1.6 || !clear(mid, 0.5) {
        return;
    }
    let us = matches!(sim::map::country(map), "US" | "CA");
    if wide > 3.4 && seed % 3 == 0 && bd.height > 2.6 {
        let tall = (bd.height - 0.5).min(5.5) * (0.6 + 0.4 * (seed >> 6 & 7) as f32 / 7.0);
        let reach = wide * 0.42;
        for i in 0..(reach * tall * 34.0) as u32 {
            let h = vary(mid + i as f32, seed as f32 % 97.0, 71);
            let (u, v) = ((h % 997) as f32 / 498.5 - 1.0, (h / 997 % 991) as f32 / 991.0);
            let spread = (1.0 - v * v * 0.7) * (0.8 + 0.2 * (v * 9.0 + u * 2.0).sin());
            if u.abs() > spread {
                continue;
            }
            let p = to_bevy(e.at(mid + u * reach, 0.07), v * tall);
            crate::flora::plant::creeper(&mut l.leaf, p, Vec3::new(e.u.x, 0.0, -e.u.y), h);
        }
        return;
    }
    let k = &mut e.kit(&mut l.solid);
    match seed >> 3 & 3 | u32::from(front) << 1 {
        0 | 1 => {
            k.paint(if us { candy(150, 154, 154) } else { candy(228, 226, 218) }, S::Paint, 0.5);
            k.round(Vec3::new(mid, 0.85, 0.05), Vec3::new(0.36, 0.5, 0.12), 0.02, Quat::IDENTITY);
            k.paint(candy(196, 194, 186), S::Paint, 0.5);
            k.slab(Vec3::new(mid, 0.85, 0.111), Vec3::new(0.3, 0.44, 0.004));
            k.paint(DARK, S::Paint, 0.5);
            k.turn(Vec3::new(mid + 0.1, 0.85, 0.11), Vec3::Z, &[(0.016, 0.0), (0.014, 0.008), (0.0, 0.009)], 8);
            if us {
                k.paint(STEEL, S::Galvanised, 0.0);
                k.rod(Vec3::new(mid, 0.0, 0.05), Vec3::new(mid, 0.6, 0.05), 0.02);
                k.turn(Vec3::new(mid, 0.95, 0.15), Vec3::Z, &[(0.1, 0.0), (0.1, 0.06), (0.08, 0.1), (0.0, 0.11)], 18);
                k.rod(Vec3::new(mid, 1.1, 0.05), Vec3::new(mid, bd.height - 0.2, 0.05), 0.024);
            }
        }
        2 => {
            k.paint(candy(54, 56, 58), S::Paint, 0.5);
            for d in [mid - wide * 0.2, mid + wide * 0.2] {
                k.slab(Vec3::new(d, 0.42, 0.034), Vec3::new(0.22, 0.14, 0.012));
            }
            k.paint(STEEL, S::Galvanised, 0.0);
            k.rod(Vec3::new(mid, 0.55, 0.0), Vec3::new(mid, 0.55, 0.12), 0.016);
            k.turn(Vec3::new(mid, 0.6, 0.12), Vec3::Y, &[(0.035, 0.0), (0.035, 0.015), (0.0, 0.02)], 10);
            k.paint(candy(48, 96, 60), S::Rubber, 0.0);
            for r in 0..3 {
                k.ring(Vec3::new(mid + 0.3, 0.8, 0.07), 0.17 + r as f32 * 0.012, 0.014, Vec3::Z);
            }
        }
        _ => {
            k.paint(candy(232, 232, 228), S::Plastic, 0.5);
            k.boxed(Vec3::new(mid, 2.1, 0.04), Vec3::new(0.2, 0.14, 0.08));
            k.rod(Vec3::new(mid, 0.3, 0.02), Vec3::new(mid, 2.1, 0.02), 0.014);
            k.paint(DARK, S::Plastic, 0.5);
            k.ball(Vec3::new(mid, 2.02, 0.09), Vec3::new(0.05, 0.04, 0.05));
        }
    }
}

pub fn front_door(bd: &Building, idx: usize) -> Color {
    let door = pick(&[(228, 226, 220), (120, 82, 56), (34, 36, 38), (40, 56, 88), (112, 34, 38), (78, 96, 78), (142, 106, 72), (52, 78, 84)], building_seed(centroid(&bd.footprint), idx) >> 6);
    candy(door.0, door.1, door.2)
}

fn door(k: &mut Kit, d: f32, col: Color, trim: Color, hash: u32) {
    let (w, h) = (0.92, 2.04);
    k.paint(trim, S::Paint, 0.5);
    for sg in [-1.0f32, 1.0] {
        k.boxed(Vec3::new(d + sg * (w * 0.5 + 0.07), h * 0.5 + 0.02, 0.015), Vec3::new(0.14, h + 0.1, 0.07));
    }
    k.boxed(Vec3::new(d, h + 0.13, 0.02), Vec3::new(w + 0.3, 0.2, 0.08));
    k.boxed(Vec3::new(d, h + 0.245, 0.035), Vec3::new(w + 0.4, 0.035, 0.13));
    k.paint(col, S::Paint, 0.35);
    k.boxed(Vec3::new(d, h * 0.5 + 0.02, 0.004), Vec3::new(w, h, 0.05));
    let glazed = hash >> 4 & 3 != 0;
    for (x, y, pw, ph) in [(-0.21, 0.45, 0.32, 0.62), (0.21, 0.45, 0.32, 0.62), (-0.21, 1.14, 0.32, 0.52), (0.21, 1.14, 0.32, 0.52), (-0.21, 1.72, 0.32, 0.42), (0.21, 1.72, 0.32, 0.42)] {
        let glass = glazed && y > 1.5;
        k.paint(shade(col, 0.72), S::Paint, 0.4);
        k.slab(Vec3::new(d + x, y, 0.028), Vec3::new(pw + 0.03, ph + 0.03, 0.006));
        if glass {
            k.paint(candy(44, 52, 56), S::Glass, 0.05);
        } else {
            k.paint(col, S::Paint, 0.35);
        }
        k.round(Vec3::new(d + x, y, 0.03), Vec3::new(pw - 0.02, ph - 0.02, 0.016), 0.007, Quat::IDENTITY);
    }
    k.paint(candy(186, 154, 84), S::Chrome, 0.3);
    k.turn(Vec3::new(d + 0.38, 1.0, 0.03), Vec3::Z, &[(0.028, 0.0), (0.012, 0.012), (0.012, 0.035), (0.03, 0.045), (0.03, 0.062), (0.0, 0.07)], 14);
    k.turn(Vec3::new(d + 0.38, 1.14, 0.03), Vec3::Z, &[(0.022, 0.0), (0.02, 0.012), (0.0, 0.014)], 12);
    k.paint(STEEL, S::Chrome, 0.35);
    k.slab(Vec3::new(d, 0.12, 0.031), Vec3::new(w - 0.1, 0.16, 0.004));
}

fn letterboxes(k: &mut Kit, d: f32, units: u16) {
    let n = units.min(18) as i32;
    let cols = (n + 5) / 6;
    for i in 0..n {
        let at = Vec3::new(d + ((i % cols) as f32 - (cols - 1) as f32 * 0.5) * 0.27, 1.5 - (i / cols) as f32 * 0.13, 0.05);
        k.paint(STEEL, S::Paint, 0.4);
        k.boxed(at, Vec3::new(0.26, 0.12, 0.1));
        k.paint(DARK, S::Paint, 0.5);
        k.boxed(at + Vec3::new(0.0, 0.025, 0.051), Vec3::new(0.2, 0.02, 0.004));
    }
}

fn lantern(l: &mut Layers, e: &Edge, d: f32) {
    let k = &mut e.kit(&mut l.solid);
    let c = Vec3::new(d, 2.0, 0.13);
    k.paint(candy(26, 27, 28), S::Paint, 0.4);
    k.boxed(Vec3::new(d, 2.0, 0.015), Vec3::new(0.1, 0.2, 0.03));
    k.curve(Vec3::new(d, 2.06, 0.02), Vec3::new(d, 2.24, 0.08), c + Vec3::Y * 0.16, 0.01);
    k.turn(c, Vec3::Y, &[(0.05, -0.13), (0.06, -0.12), (0.075, 0.1), (0.1, 0.11), (0.03, 0.17), (0.0, 0.18)], 6);
    l.glow.colour(look::WINDOW_GLOW.colour());
    l.glow.lathe(to_bevy(e.at(d, 0.13), 1.89), &[(0.066, 0.0), (0.08, 0.19)], 6);
}

fn garage_door(k: &mut Kit, g0: f32, g1: f32, trim: Color, seed: u32) {
    let (w, h, m) = (g1 - g0, 2.15, (g0 + g1) * 0.5);
    let col = pick(&[candy(226, 226, 220), candy(222, 220, 212), candy(150, 112, 78), candy(206, 200, 186), candy(96, 100, 102)], seed >> 26);
    k.paint(trim, S::Paint, 0.5);
    for x in [g0 - 0.06, g1 + 0.06] {
        k.boxed(Vec3::new(x, h * 0.5, 0.02), Vec3::new(0.14, h + 0.02, 0.08));
    }
    k.boxed(Vec3::new(m, h + 0.07, 0.025), Vec3::new(w + 0.36, 0.16, 0.09));
    let rows = 4;
    let cols = (w / 0.62).round().max(2.0) as i32;
    for r in 0..rows {
        let y = h * (r as f32 + 0.5) / rows as f32;
        k.paint(col, S::Paint, 0.45);
        k.boxed(Vec3::new(m, y, 0.005), Vec3::new(w, h / rows as f32 - 0.008, 0.04));
        for c in 0..cols {
            let x = g0 + w * (c as f32 + 0.5) / cols as f32;
            let (pw, ph) = (w / cols as f32 - 0.1, h / rows as f32 - 0.14);
            if r == rows - 1 {
                k.paint(candy(36, 42, 46), S::Glass, 0.05);
                k.slab(Vec3::new(x, y, 0.026), Vec3::new(pw, ph, 0.006));
                k.paint(shade(col, 0.95), S::Paint, 0.45);
                k.slab(Vec3::new(x, y, 0.03), Vec3::new(0.025, ph, 0.012));
            } else {
                k.paint(shade(col, 0.85), S::Paint, 0.5);
                k.slab(Vec3::new(x, y, 0.0255), Vec3::new(pw + 0.02, ph + 0.02, 0.004));
                k.paint(col, S::Paint, 0.45);
                k.round(Vec3::new(x, y, 0.026), Vec3::new(pw - 0.03, ph - 0.03, 0.018), 0.008, Quat::IDENTITY);
            }
        }
    }
    k.paint(DARK, S::Plastic, 0.4);
    k.boxed(Vec3::new(m, 0.3, 0.05), Vec3::new(0.2, 0.03, 0.04));
}

fn roof(g: &mut Geo, faces: &[Vec<Vec3>], cover: Skin, trim: Color, gutters: bool) {
    const THICK: f32 = 0.1;
    let key = |p: Vec3| ((p.x * 12.0).round() as i32, (p.y * 12.0).round() as i32, (p.z * 12.0).round() as i32);
    let up = |f: &Vec<Vec3>| {
        let n = (0..f.len()).fold(Vec3::ZERO, |s, i| s + (f[i] - f[0]).cross(f[(i + 1) % f.len()] - f[0]));
        if n.y < 0.0 { -n } else { n }.normalize_or(Vec3::Y)
    };
    let mut shared = std::collections::HashMap::new();
    for f in faces {
        for i in 0..f.len() {
            let (a, b) = (key(f[i]), key(f[(i + 1) % f.len()]));
            shared.entry(if a < b { (a, b) } else { (b, a) }).or_insert_with(Vec::new).push(up(f));
        }
    }
    for f in faces {
        let n = up(f);
        let flat: Vec<MapVec2> = f.iter().map(|p| MapVec2::new(p.x, -p.z)).collect();
        let at = |q: MapVec2, drop: f32| f.iter().find(|p| (p.x - q.x).abs() + (p.z + q.y).abs() < 1e-3).map_or(Vec3::new(q.x, 0.0, -q.y), |p| *p - Vec3::Y * drop);
        for [a, b, c] in triangulate(&flat) {
            g.paint(cover.0, cover.1, cover.2);
            g.tri(at(a, 0.0), at(b, 0.0), at(c, 0.0), n);
            g.paint(shade(trim, 0.9), S::Boards, 0.0);
            g.tri(at(a, THICK), at(b, THICK), at(c, THICK), -n);
        }
        let mid = f.iter().copied().sum::<Vec3>() / f.len() as f32;
        for i in 0..f.len() {
            let (a, b) = (f[i], f[(i + 1) % f.len()]);
            let (ka, kb) = (key(a), key(b));
            let run = b - a;
            let len = run.length();
            if len < 0.05 {
                continue;
            }
            let sides = &shared[&if ka < kb { (ka, kb) } else { (kb, ka) }];
            let dir = run / len;
            if sides.len() == 1 {
                let flat_out = Vec3::new(-run.z, 0.0, run.x).normalize_or(Vec3::X);
                let out = if flat_out.dot((a + b) * 0.5 - mid) >= 0.0 { flat_out } else { -flat_out };
                g.paint(trim, S::Paint, 0.5);
                g.quad(a + Vec3::Y * 0.004, b + Vec3::Y * 0.004, b - Vec3::Y * (THICK + 0.06), a - Vec3::Y * (THICK + 0.06), out);
                g.quad(a, b, b - Vec3::Y * (THICK + 0.06), a - Vec3::Y * (THICK + 0.06), -out);
                let level = run.y.abs() < len * 0.04;
                if level && gutters && n.dot(out) > 0.02 && len > 0.6 {
                    g.paint(trim, S::Paint, 0.4);
                    let o = out * 0.07 - Vec3::Y * 0.06;
                    let hung: Vec<(Vec3, f32)> = [(a + o, 0.052), (b + o, 0.052)].to_vec();
                    g.tube(&hung, 8);
                } else if !level {
                    g.paint(trim, S::Paint, 0.5);
                    g.beam(a + out * 0.02 - Vec3::Y * 0.05, b + out * 0.02 - Vec3::Y * 0.05, 0.035, 0.17);
                }
            } else if sides.len() == 2 && ka < kb {
                let other = if sides[0].dot(n) > sides[1].dot(n) { sides[1] } else { sides[0] };
                let convex = n.dot((a + b) * 0.5 - mid) > -1.0 && (n - other).dot(mid - (a + b) * 0.5) > 0.0;
                if convex && n.dot(other) < 0.97 && len > 0.5 {
                    let cap = shade(cover.0, 0.92);
                    if cover.1 == S::ClayTile || cover.1 == S::Slate {
                        g.paint(if cover.1 == S::Slate { candy(120, 78, 64) } else { cap }, S::Plain, 0.0);
                        g.tube(&[(a - Vec3::Y * 0.03, 0.095), (b - Vec3::Y * 0.03, 0.095)], 8);
                    } else {
                        g.paint(cap, cover.1, 0.0);
                        for s in [n, other] {
                            let down = dir.cross(s).normalize_or(Vec3::X);
                            let down = if down.y < 0.0 { down } else { -down };
                            let lift = s * 0.018;
                            g.quad(a + lift, b + lift, b + lift + down * 0.15, a + lift + down * 0.15, s);
                        }
                    }
                }
            }
        }
    }
}

fn solar_faces(bd: &Building) -> Vec<Vec<Vec3>> {
    if !bd.roof_faces.is_empty() {
        return bd.roof_faces.iter().map(|f| f.vertices.iter().map(|v| to_bevy(MapVec2::new(v[0], v[1]), v[2])).collect()).collect();
    }
    pitched_roof(bd).map_or_else(|| vec![bd.footprint.iter().map(|p| to_bevy(*p, bd.height)).collect()], |r| r.faces().into_iter().map(|f| f.iter().map(|p| to_bevy(*p, r.height_at(*p))).collect()).collect())
}

fn panels(g: &mut Geo, faces: &[Vec<Vec3>]) {
    let normal = |f: &Vec<Vec3>| {
        let n = (1..f.len().max(2) - 1).fold(Vec3::ZERO, |s, i| s + (f[i] - f[0]).cross(f[i + 1] - f[0]));
        if n.y < 0.0 { -n } else { n }
    };
    let score = |f: &Vec<Vec3>| { let n = normal(f); n.length() * (0.3 + n.normalize_or(Vec3::Y).z) };
    let Some(f) = faces.iter().filter(|f| f.len() > 2).max_by(|a, b| score(a).total_cmp(&score(b))) else { return };
    let n = normal(f).normalize_or(Vec3::Y);
    let x = if n.y > 0.999 { Vec3::X } else { Vec3::Y.cross(n).normalize() };
    let y = n.cross(x);
    let mid = f.iter().copied().sum::<Vec3>() / f.len() as f32;
    let ring: Vec<MapVec2> = f.iter().map(|p| MapVec2::new((*p - mid).dot(x), (*p - mid).dot(y))).collect();
    for k in 0..20 {
        let (c, r) = (k % 5, k / 5);
        let at = MapVec2::new((c as f32 - 2.0) * 1.06, (r as f32 - 1.5) * 1.74);
        if ![(-0.6, -0.95), (0.6, -0.95), (0.6, 0.95), (-0.6, 0.95)].iter().all(|o| point_in_polygon(MapVec2::new(at.x + o.0, at.y + o.1), &ring)) {
            continue;
        }
        let p = |u: f32, v: f32, up: f32| mid + x * (at.x + u) + y * (at.y + v) + n * up;
        g.paint(candy(150, 152, 154), S::Galvanised, 0.0);
        g.beam(p(0.0, -0.86, 0.06), p(0.0, 0.86, 0.06), 1.04, 0.04);
        g.paint(candy(20, 26, 44), S::Glass, 0.1);
        g.quad(p(-0.5, -0.84, 0.085), p(0.5, -0.84, 0.085), p(0.5, 0.84, 0.085), p(-0.5, 0.84, 0.085), n);
    }
}

fn piece(g: &mut Geo, p: &RoofPiece, brick: Color) {
    let k = &mut Kit::new(g, to_bevy(p.at, (p.lo + p.hi) * 0.5), p.yaw);
    let sz = Vec3::new(p.half.x * 2.0, p.hi - p.lo, p.half.y * 2.0);
    let top = sz.y * 0.5;
    match p.kind {
        PieceKind::Chimney => {
            k.paint(brick, S::Brick, 0.2);
            k.slab(Vec3::ZERO, sz);
            k.slab(Vec3::Y * (top - 0.1), Vec3::new(sz.x + 0.08, 0.14, sz.z + 0.08));
            k.paint(tone(&look::CONCRETE, 1.1), S::Concrete, 0.0);
            k.slab(Vec3::Y * (top + 0.02), Vec3::new(sz.x + 0.04, 0.08, sz.z + 0.04));
            let pots = if sz.x > 0.7 { 2 } else { 1 };
            for i in 0..pots {
                let x = (i as f32 - (pots - 1) as f32 * 0.5) * sz.x * 0.5;
                k.paint(candy(168, 96, 70), S::Plain, 0.0);
                k.turn(Vec3::new(x, top + 0.06, 0.0), Vec3::Y, &[(0.13, 0.0), (0.11, 0.05), (0.1, 0.26), (0.125, 0.28), (0.125, 0.34), (0.085, 0.34), (0.085, 0.12)], 12);
                k.paint(candy(14, 13, 12), S::Plain, 0.0);
                k.turn(Vec3::new(x, top + 0.2, 0.0), Vec3::Y, &[(0.086, 0.0), (0.0, 0.001)], 10);
            }
        }
        PieceKind::Vent => {
            k.paint(STEEL, S::Galvanised, 0.0);
            k.turn(-Vec3::Y * top, Vec3::Y, &[(sz.x * 0.36, 0.0), (sz.x * 0.36, sz.y), (sz.x * 0.3, sz.y), (sz.x * 0.3, sz.y - 0.1)], 14);
            k.turn(Vec3::Y * (top + 0.08), Vec3::Y, &[(0.0, -0.01), (sz.x * 0.6, 0.0), (sz.x * 0.2, 0.08), (0.0, 0.09)], 14);
            for a in 0..3 {
                let d = Quat::from_rotation_y(a as f32 * 2.1) * Vec3::X * sz.x * 0.33;
                k.rod(d + Vec3::Y * (top - 0.05), d + Vec3::Y * (top + 0.09), 0.008);
            }
        }
        PieceKind::Unit => {
            k.paint(candy(176, 180, 178), S::Paint, 0.5);
            k.boxed(Vec3::ZERO, sz);
            k.paint(candy(120, 124, 124), S::Galvanised, 0.0);
            let n = (sz.x / 0.07) as i32;
            for i in 0..n {
                let x = ((i as f32 + 0.5) / n as f32 - 0.5) * sz.x * 0.94;
                for z in [-1.0f32, 1.0] {
                    k.slab(Vec3::new(x, -0.02, z * (sz.z * 0.5 + 0.004)), Vec3::new(0.02, sz.y * 0.8, 0.012));
                }
            }
            let r = sz.x.min(sz.z) * 0.4;
            k.paint(DARK, S::Plastic, 0.5);
            k.turn(Vec3::Y * top, Vec3::Y, &[(r, 0.0), (r, 0.05), (r * 0.92, 0.05), (r * 0.92, 0.01), (0.0, 0.01)], 20);
            for a in 0..6 {
                k.slope(Vec3::Y * (top + 0.05), Vec3::new(r * 1.9, 0.01, 0.012), Quat::from_rotation_y(a as f32 * 0.5236));
            }
        }
        PieceKind::Skylight => {
            k.paint(candy(52, 56, 60), S::Paint, 0.5);
            k.boxed(Vec3::ZERO, sz);
            k.paint(candy(40, 48, 54), S::Glass, 0.03);
            k.slab(Vec3::Y * 0.012, Vec3::new(sz.x - 0.16, sz.y, sz.z - 0.16));
        }
    }
}

fn wall_top(b: &Building, a: MapVec2, e: MapVec2) -> f32 {
    if b.roof_faces.is_empty() {
        return b.height;
    }
    let n = ((e.x - a.x).hypot(e.y - a.y) / 0.4).ceil().max(2.0) as usize;
    (1..n).map(|k| roof_height(b, lerp2(a, e, k as f32 / n as f32))).fold(b.height, f32::min).max(0.5)
}

fn upper_walls(g: &mut Geo, b: &Building) {
    let poly = &b.footprint;
    let s = signed_area(poly).signum();
    for i in 0..poly.len() {
        let (a, e) = (poly[i], poly[(i + 1) % poly.len()]);
        let (dx, dy) = (e.x - a.x, e.y - a.y);
        let n = (dx.hypot(dy) / 0.4).ceil() as usize;
        let from = wall_top(b, a, e);
        for k in 0..n {
            let (p, q) = (lerp2(a, e, k as f32 / n as f32), lerp2(a, e, (k + 1) as f32 / n as f32));
            let (hp, hq) = (roof_height(b, p), roof_height(b, q));
            if hp.max(hq) > from + 0.02 {
                g.quad(to_bevy(p, from), to_bevy(q, from), to_bevy(q, hq.max(from)), to_bevy(p, hp.max(from)), Vec3::new(dy * s, 0.0, dx * s));
            }
        }
    }
}

pub fn building(l: &mut Layers, pools: &mut Geo, glazed: &mut BTreeSet<(usize, usize)>, bd: &Building, idx: usize, map: &MapData) {
    let roads = &map.roads[..];
    let poly = &bd.footprint;
    let cen = centroid(poly);
    let seed = building_seed(cen, idx);
    if bd.kind == BuildingKind::Greenhouse && bd.roof_faces.is_empty() {
        greenhouse(l, poly, bd.height + bd.roof.rise_m);
        return;
    }
    let (wall_c, roof_c, sloped) = building_paint(bd, idx, map);
    let home = home(bd);
    let outbuilding = bd.kind == BuildingKind::Garage || bd.kind == BuildingKind::Shed && bd.height < 4.0;
    let h = bd.height;
    let (wall_s, bond) = vernacular::wall(bd.wall, map);
    let wall: Skin = if bd.kind == BuildingKind::Shed && bd.wall == WallKind::Wood { (shade(wall_c, 0.95), S::Boards, 0.4) } else { (wall_c, wall_s, bond) };
    let upper = vernacular::upper_wall(bd, map).map(|(kind, colour)| { let (s, v) = vernacular::wall(kind, map); (colour, s, v) });
    let split = if upper.is_some() { (h / bd.storey_count().max(1) as f32).max(2.6).min(h) } else { h };
    let top_skin = upper.unwrap_or(wall);
    let fa = vernacular::facade(bd, map, wall_c, seed >> 2);
    let trim = if bd.wall == WallKind::Wood && seed >> 9 & 3 == 0 { fa.frame } else { candy(228, 226, 218) };
    let cased = matches!(top_skin.1, S::Weatherboard | S::Render | S::Boards) && fa.lintel.is_none();
    let shutter = pick(&[candy(58, 80, 62), candy(50, 60, 74), candy(104, 52, 42), candy(40, 42, 44)], seed >> 24);
    let base = map.buildings[idx].base_m;
    let door_at = door_of(bd, roads);
    let units = shop_slots(map, idx);
    let shop = !units.is_empty();
    let fronts = front_of(map, idx);
    let n = poly.len();
    let open = |p: &&Passage| p.kind == PassageKind::OpenDoor && !outbuilding;
    let passages: Vec<&Passage> = map.interior_of(idx).map_or(Vec::new(), |it| it.passages.iter().filter(open).collect());
    let opens: Vec<MapVec2> = passages.iter().map(|p| p.a).collect();
    let storeys = bd.storey_count() as i32;
    let front = outbuilding.then(|| if bd.kind == BuildingKind::Garage { door_at.map_or(0, |d| d.edge) } else { {
        let long = (0..n).map(|i| Edge::of(poly, i).len).fold(0.0, f32::max);
        let far = |i: usize| { let e = Edge::of(poly, i); let q = e.at(e.len * 0.5, 0.2); roads.iter().map(|w| dist_to_way(q, w)).fold(f32::MAX, f32::min) };
        (0..n).filter(|&i| Edge::of(poly, i).len > long * 0.9).min_by(|&i, &j| far(i).total_cmp(&far(j))).unwrap_or(0)
    } });

    for i in 0..n {
        let e = Edge::of(poly, i);
        let (a, b) = (e.a, e.at(e.len, 0.0));
        let h = wall_top(bd, a, b);
        let split = split.min(h);
        let is_door = !outbuilding && door_at.is_some_and(|d| d.edge == i);
        let door_s = door_at.filter(|_| is_door).map_or(e.len * 0.5, |d| e.along(d.at));
        let face = fronts.iter().find(|f| f.edge == i);
        let garage = face.and_then(|f| f.garage).filter(|_| !outbuilding);
        let ajar: Vec<Cut> = passages.iter().filter(|p| (0..n).min_by(|&x, &y| sim::map::dist_seg(p.a, poly[x], poly[(x + 1) % n]).total_cmp(&sim::map::dist_seg(p.a, poly[y], poly[(y + 1) % n]))) == Some(i)).map(|p| {
            let (d, low) = (e.along(p.a), p.bottom_z - base);
            Cut { d0: d - DOORWAY_HALF, d1: d + DOORWAY_HALF, y0: low, y1: (low + 2.0).min(split - 0.05) }
        }).collect();
        let backs: Vec<f32> = map.interior_of(idx).filter(|_| home).into_iter().flat_map(|it| &it.passages)
            .filter(|p| p.kind == PassageKind::DoorGap && sim::map::dist_seg(p.a, a, b) < 0.05 && door_at.is_none_or(|d| (d.at.x - p.a.x).hypot(d.at.y - p.a.y) > 1.2))
            .map(|p| e.along(p.a)).filter(|d| *d > 0.6 && *d < e.len - 0.6 && garage.is_none_or(|(g0, g1)| *d < g0 - 0.6 || *d > g1 + 0.6)).collect();
        let cols = (e.len / fa.bay_w).floor().max(1.0) as i32;
        let mut wins: Vec<Win> = Vec::new();
        if e.len >= 2.4 && !outbuilding {
            if let Some(it) = map.interior_of(idx) {
                for (wi, w) in it.windows.iter().enumerate() {
                    if sim::map::dist_seg(w.a, a, b) > 0.05 || sim::map::dist_seg(w.b, a, b) > 0.05 {
                        continue;
                    }
                    let row = it.levels.iter().take(w.level as usize + 1).filter(|l| l.kind == sim::map::LevelKind::Storey).count().saturating_sub(1) as i32;
                    wins.push(Win { d: e.along(lerp2(w.a, w.b, 0.5)), y: (w.top_z + w.sill_z) * 0.5 - base, w: (w.b.x - w.a.x).hypot(w.b.y - w.a.y), h: w.top_z - w.sill_z, row, id: Some(wi), raised: crate::indoor::ajar(it, w).map_or(0.0, |p| p.headroom_m) });
                }
            } else {
                for k in 0..cols * storeys {
                    let (k, row) = (k / storeys, k % storeys);
                    wins.push(Win { d: e.len * (k as f32 + 0.5) / cols as f32, y: row as f32 * fa.storey_h + fa.sill0 + fa.win_h * 0.5, w: fa.win_w.min(e.len * 0.6), h: fa.win_h, row, id: None, raised: 0.0 });
                }
            }
            if home {
                wins.extend((0..cols).filter(|k| (2 * k + 1 - cols).abs() <= 1).map(|k| Win { d: e.len * (k as f32 + 0.5) / cols as f32, y: h + 0.9, w: fa.win_w.min(0.95), h: fa.win_h.min(1.1), row: storeys, id: None, raised: 0.0 }));
            }
            wins.retain(|w| {
                let limit = if w.row == storeys || !bd.roof_faces.is_empty() { [-0.5, 0.0, 0.5].into_iter().map(|s| roof_height(bd, e.at(w.d + w.w * s, -0.02))).fold(f32::INFINITY, f32::min) } else { h };
                w.y + w.h * 0.5 <= limit - 0.25
                    && !(is_door && w.row == 0 && (w.d - door_s).abs() < w.w * 0.5 + 0.7)
                    && !(w.row == 0 && garage.is_some_and(|(g0, g1)| w.d > g0 - 0.7 && w.d < g1 + 0.7))
                    && !(w.y < 4.2 && units.iter().any(|u| u.edge == i && (w.d - e.along(u.centre)).abs() < u.width * 0.5 + 0.6))
                    && w.d - w.w * 0.5 > 0.02 && w.d + w.w * 0.5 < e.len - 0.02
                    && !map.buildings.iter().enumerate().any(|(bi, o)| bi != idx && o.base_m + o.height > base + w.y && point_in_polygon(e.at(w.d, 0.3), &o.footprint))
            });
        }
        let cuts: Vec<Cut> = wins.iter().filter(|w| w.row < storeys && w.y + w.h * 0.5 < h).map(Win::cut).chain(ajar.iter().copied()).collect();
        {
            let k = &mut e.kit(&mut l.solid);
            paint_as(k, wall);
            soiled(k, 0.0, e.len, -0.1, split, &cuts);
            paint_as(k, top_skin);
            pierced(k, 0.0, e.len, split, h, 0.0, &cuts);
            let plinth: Skin = if matches!(wall.1, S::Weatherboard | S::Boards | S::Metal) { (candy(150, 146, 138), S::Concrete, 0.0) } else if wall.1 == S::Render { (shade(wall_c, 0.72), S::Render, 0.0) } else { (shade(wall_c, 0.85), wall.1, wall.2) };
            paint_as(k, plinth);
            let foot = if outbuilding { 0.12 } else { 0.32 };
            let high: Vec<Cut> = cuts.iter().map(|c| Cut { y1: c.y1, ..*c }).chain(garage.map(|(g0, g1)| Cut { d0: g0, d1: g1, y0: 0.0, y1: 2.2 })).chain(is_door.then_some(Cut { d0: door_s - 0.5, d1: door_s + 0.5, y0: 0.0, y1: 2.1 })).chain(backs.iter().map(|d| Cut { d0: d - 0.5, d1: d + 0.5, y0: 0.0, y1: 2.1 })).collect();
            let from = k.g.mark();
            pierced(k, -0.03, e.len + 0.03, -1.6, foot, 0.03, &high);
            k.g.tint_from(from, |_| 0.8);
            quad(k, [Vec3::new(-0.03, foot, 0.03), Vec3::new(e.len + 0.03, foot, 0.03), Vec3::new(e.len + 0.03, foot, 0.0), Vec3::new(-0.03, foot, 0.0)], Vec3::Y);
            if upper.is_some() {
                k.paint(trim, S::Paint, 0.5);
                k.slab(Vec3::new(e.len * 0.5, split, 0.012), Vec3::new(e.len + 0.04, 0.12, 0.03));
            }
            if wall.1 == S::Weatherboard && !outbuilding || bd.kind == BuildingKind::Garage && wall.1 == S::Weatherboard {
                k.paint(trim, S::Paint, 0.5);
                for x in [0.05, e.len - 0.05] {
                    k.slab(Vec3::new(x, (h + foot) * 0.5, 0.01), Vec3::new(0.12, h - foot, 0.03));
                }
                k.slab(Vec3::new(e.len * 0.5, h - 0.12, 0.01), Vec3::new(e.len, 0.22, 0.026));
            }
        }
        if let (Some(_), true) = (front, front == Some(i)) {
            outbuilding_front(l, bd, &e, trim, wall_c, seed);
        }
        if outbuilding || e.len < 2.4 {
            continue;
        }
        if let Some((g0, g1)) = garage {
            garage_door(&mut e.kit(&mut l.solid), g0, g1, trim, seed);
        }
        {
            let k = &mut e.kit(&mut l.solid);
            if let Some(band) = fa.string_course {
                k.paint(band, S::Concrete, 0.0);
                for row in (1..storeys).map(|r| r as f32 * fa.storey_h).filter(|y| *y < h - 0.5 && *y > 2.5 && !cuts.iter().any(|c| c.y0 < *y + 0.12 && c.y1 > *y - 0.12)) {
                    k.slab(Vec3::new(e.len * 0.5, row, 0.03), Vec3::new(e.len + 0.08, 0.16, 0.08));
                }
            }
            if fa.rustic && h > 4.0 {
                let skin = (shade(top_skin.0, 0.95), top_skin.1, top_skin.2);
                for j in 0..(fa.storey_h / 0.44) as i32 {
                    paint_as(k, skin);
                    let y = 0.34 + j as f32 * 0.44;
                    pierced(k, 0.0, e.len, y, y + 0.4, 0.035, &cuts);
                    quad(k, [Vec3::new(0.0, y + 0.4, 0.035), Vec3::new(e.len, y + 0.4, 0.035), Vec3::new(e.len, y + 0.4, 0.0), Vec3::new(0.0, y + 0.4, 0.0)], Vec3::Y);
                    k.paint(shade(skin.0, 0.6), S::Plain, 0.0);
                    pierced(k, 0.0, e.len, y + 0.4, y + 0.44, 0.006, &cuts);
                }
            }
            if let Some(q) = fa.quoins {
                corners(k, e.len, h - 0.1, q);
            }
            eaves(k, &e, bd, &fa, trim);
            if let (Some(c), true) = (fa.cornice, pitched_roof(bd).is_none() && bd.roof_faces.is_empty()) {
                k.paint(c, S::Concrete, 0.0);
                k.extrude(&[(0.0, h - 0.5), (0.06, h - 0.5), (0.1, h - 0.28), (0.24, h - 0.2), (0.3, h - 0.12), (0.3, h), (0.0, h)], -0.15, e.len + 0.15);
                let n = (e.len / 0.5) as i32;
                for j in 0..n {
                    k.slab(Vec3::new(e.len * (j as f32 + 0.5) / n as f32, h - 0.26, 0.1), Vec3::new(0.12, 0.14, 0.2));
                }
            }
            for c in &ajar {
                let (tall, mid) = (c.y1 - c.y0, (c.y0 + c.y1) * 0.5);
                k.paint(trim, S::Paint, 0.5);
                reveal(k, c, 0.02, -OUTER_WALL_M);
                for x in [c.d0 - 0.05, c.d1 + 0.05] {
                    k.slab(Vec3::new(x, mid, 0.012), Vec3::new(0.1, tall, 0.04));
                }
                k.slab(Vec3::new((c.d0 + c.d1) * 0.5, c.y1 + 0.06, 0.014), Vec3::new(c.d1 - c.d0 + 0.2, 0.12, 0.044));
                k.paint(front_door(bd, idx), S::Paint, 0.35);
                k.turned(Vec3::new(c.d0 + 0.05, mid, -OUTER_WALL_M * 0.5 - 0.1), Vec3::new(0.045, tall, 0.5), Quat::from_rotation_y(0.26));
                k.paint(candy(16, 16, 18), S::Plain, 0.0);
                quad(k, [Vec3::new(c.d0, c.y0, -OUTER_WALL_M), Vec3::new(c.d1, c.y0, -OUTER_WALL_M), Vec3::new(c.d1, c.y1, -OUTER_WALL_M), Vec3::new(c.d0, c.y1, -OUTER_WALL_M)], Vec3::Z);
            }
        }
        for w in &wins {
            glazed.extend(w.id.map(|wi| (idx, wi)));
            let p = e.at(w.d, 0.0);
            let skin = if w.y >= split { top_skin } else { wall };
            window(l, pools, &e, w, &Look { fa: &fa, wall: skin, trim, cased, shutter, seed }, vary(p.x, p.y + w.y, 31 + idx as u32));
        }
        for &d in &backs {
            let k = &mut e.kit(&mut l.solid);
            door(k, d, trim, trim, seed.rotate_left(7));
            k.paint(tone(&look::CONCRETE, 1.1), S::Concrete, 0.0);
            k.boxed(Vec3::new(d, STEP_TOP * 0.5, STEP_OUT), Vec3::new(STEP_HALF_ALONG * 2.0, STEP_TOP, STEP_HALF_OUT * 2.0));
        }
        if is_door {
            let k = &mut e.kit(&mut l.solid);
            if !shop && !ajar.iter().any(|c| (c.d0 + DOORWAY_HALF - door_s).abs() < 1.0) {
                door(k, door_s, front_door(bd, idx), trim, seed);
                if face.is_none_or(|f| f.porch.is_none()) {
                    entrance(k, door_s, &fa, trim, (roof_c, vernacular::pitched_roof(bd, map), 0.0), h.min(fa.storey_h + 0.3));
                }
            }
            k.paint(tone(&look::CONCRETE, 1.1), S::Concrete, 0.0);
            k.boxed(Vec3::new(door_s, STEP_TOP * 0.5, STEP_OUT), Vec3::new(STEP_HALF_ALONG * 2.0, STEP_TOP, STEP_HALF_OUT * 2.0));
            if !shop {
                k.paint(candy(86, 70, 54), S::Carpet, 0.0);
                k.slab(Vec3::new(door_s, STEP_TOP + 0.006, STEP_OUT), Vec3::new(0.7, 0.014, 0.42));
                lantern(l, &e, door_s + 0.85);
                if bd.units > 1 && !cuts.iter().any(|c| c.y0 < 1.6 && c.y1 > 1.1 && c.d0 < door_s - 0.6 && c.d1 > door_s - 1.5) {
                    letterboxes(&mut e.kit(&mut l.solid), door_s - 1.05, bd.units);
                }
            }
            pool_disc(pools, to_bevy(e.at(door_s + 0.95, 1.2), 0.072), 2.6, (255, 190, 100), 0.5);
            let shop_style = shop_look(map, bd);
            for (k, u) in units.iter().enumerate() {
                shop_unit(l, u, shop_style, seed.wrapping_add(k as u32 * 7919), &opens);
            }
        }
        if let Some(d) = face.and_then(|f| f.unit) {
            condenser(&mut e.kit(&mut l.solid), d);
        }
        if home && h >= 2.4 {
            let taken: Vec<Cut> = cuts.iter().copied().chain(garage.map(|(g0, g1)| Cut { d0: g0, d1: g1, y0: 0.0, y1: 2.2 })).chain(is_door.then_some(Cut { d0: door_s - 1.0, d1: door_s + 1.0, y0: 0.0, y1: 2.4 })).collect();
            fittings(l, &e, &taken, bd, map, seed.rotate_left(i as u32 * 5), is_door);
        }
        let street = map.roads.iter().chain(&map.alleys).chain(&map.paths).any(|w| w.width > 2.5 && dist_to_way(e.at(e.len * 0.5, 9.0), w) < w.width * 0.5 + 4.0);
        if is_door || street {
            extras(l, pools, &Extra { bd, idx, h, map, e: &e, front: face, look: Look { fa: &fa, wall: top_skin, trim, cased, shutter, seed }, roof: (roof_c, vernacular::pitched_roof(bd, map), 0.0), cols });
        }
    }
    let g = &mut l.solid;
    let cover: Skin = (roof_c, if sloped { vernacular::pitched_roof(bd, map) } else { S::Membrane }, 0.0);
    if !bd.roof_faces.is_empty() {
        let (faces, drops): (Vec<_>, Vec<_>) = bd.roof_faces.iter().chain(&bd.roof_completion).partition(|f| f.plane().is_some());
        let placed = |f: &area::RoofFace| -> Vec<Vec3> { f.vertices.iter().map(|v| to_bevy(MapVec2::new(v[0], v[1]), v[2])).collect() };
        roof(g, &faces.into_iter().map(placed).collect::<Vec<_>>(), cover, trim, sloped);
        paint_as(&mut Kit::new(g, Vec3::ZERO, 0.0), top_skin);
        for d in drops.into_iter().map(placed).filter(|d| d.len() == 4) {
            let n = (d[1] - d[0]).cross(Vec3::Y).normalize_or(Vec3::X);
            g.quad(d[0], d[1], d[2], d[3], n);
            g.quad(d[3], d[2], d[1], d[0], -n);
        }
        upper_walls(g, bd);
    } else if let Some(r) = pitched_roof(bd) {
        let over = outset(poly, sim::map::ROOF_OVERHANG);
        let rect = is_rectangle(poly) && bd.roof.shape == RoofShape::Auto;
        let faces: Vec<Vec<Vec3>> = r.faces().into_iter().map(|f| if rect { f } else { crate::indoor::clip_convex(&over, &f) }).filter(|f| f.len() > 2).map(|f| f.iter().map(|p| to_bevy(*p, r.height_at(*p))).collect()).collect();
        roof(g, &faces, cover, trim, true);
        g.paint(shade(trim, 0.88), S::Boards, 0.0);
        for [a, b, c] in triangulate(&over) {
            g.tri(to_bevy(a, r.eave - 0.1), to_bevy(b, r.eave - 0.1), to_bevy(c, r.eave - 0.1), Vec3::NEG_Y);
        }
        paint_as(&mut Kit::new(g, Vec3::ZERO, 0.0), top_skin);
        upper_walls(g, bd);
    } else {
        g.paint(roof_c, S::Membrane, 0.0);
        g.polygon(poly, h);
        let (inner, outer) = (outset(poly, -0.16), outset(poly, PARAPET_OUT));
        let top = h + PARAPET_RISE;
        g.paint(top_skin.0, top_skin.1, top_skin.2);
        g.walls(&outer, h - 0.02, top);
        g.paint(shade(top_skin.0, 0.9), top_skin.1, top_skin.2);
        g.walls(&inner.iter().rev().copied().collect::<Vec<_>>(), h, top);
        g.paint(candy(196, 194, 186), S::Concrete, 0.0);
        for i in 0..n {
            let e = Edge::of(poly, i);
            e.kit(g).boxed(Vec3::new(e.len * 0.5, top + 0.02, -0.06), Vec3::new(e.len + 0.14, 0.06, 0.3));
        }
    }
    if bd.solar {
        panels(g, &solar_faces(bd));
    }
    {
        let brick = if wall.1 == S::Brick { shade(wall_c, 0.92) } else { candy(150, 92, 76) };
        for p in &roof_pieces(bd, idx) {
            piece(g, p, brick);
        }
    }
}

fn outbuilding_front(l: &mut Layers, bd: &Building, e: &Edge, trim: Color, wall: Color, seed: u32) {
    let h = bd.height;
    let k = &mut e.kit(&mut l.solid);
    if bd.kind == BuildingKind::Garage && e.len >= 2.6 && h >= 2.2 {
        let w = if e.len >= 5.6 { 4.9 } else { (e.len - 0.4).min(2.7) };
        garage_door(k, e.len * 0.5 - w * 0.5, e.len * 0.5 + w * 0.5, trim, seed);
        return;
    }
    let (w, dh) = ((e.len * 0.5).clamp(0.8, 1.5), 1.85_f32.min(h - 0.12));
    let d = e.len * if e.len > 2.6 { 0.36 } else { 0.5 };
    let leaves = if w > 1.1 { 2 } else { 1 };
    k.paint(trim, S::Paint, 0.5);
    for sg in [-1.0f32, 1.0] {
        k.slab(Vec3::new(d + sg * (w * 0.5 + 0.045), dh * 0.5 + 0.05, 0.018), Vec3::new(0.09, dh + 0.06, 0.04));
    }
    k.slab(Vec3::new(d, dh + 0.11, 0.018), Vec3::new(w + 0.18, 0.1, 0.04));
    for j in 0..leaves {
        let lw = w / leaves as f32 - 0.012;
        let x = d + (j as f32 - (leaves - 1) as f32 * 0.5) * w / leaves as f32;
        let m = (lw / 0.12).round().max(3.0) as i32;
        for b in 0..m {
            k.paint(shade(wall, 0.84 + 0.06 * (b % 3) as f32), S::Timber, 0.1);
            k.slab(Vec3::new(x + ((b as f32 + 0.5) / m as f32 - 0.5) * lw, dh * 0.5 + 0.05, 0.014), Vec3::new(lw / m as f32 - 0.006, dh, 0.025));
        }
        k.paint(trim, S::Paint, 0.5);
        for y in [0.25, dh - 0.15] {
            k.slab(Vec3::new(x, y, 0.034), Vec3::new(lw, 0.1, 0.02));
        }
        let rise = dh - 0.5;
        k.slope(Vec3::new(x, dh * 0.5 + 0.05, 0.034), Vec3::new(lw.hypot(rise) * 0.95, 0.09, 0.018), Quat::from_rotation_z(rise.atan2(lw) * if j == 0 { 1.0 } else { -1.0 }));
        k.paint(candy(24, 25, 26), S::Paint, 0.45);
        for y in [0.25, dh - 0.15] {
            k.slab(Vec3::new(x + (if j == 0 { -1.0 } else { 1.0 }) * lw * 0.3, y, 0.046), Vec3::new(lw * 0.38, 0.03, 0.006));
        }
    }
    k.rod(Vec3::new(d + 0.07, dh * 0.5, 0.03), Vec3::new(d + 0.07, dh * 0.5 + 0.12, 0.05), 0.012);
    if e.len > 2.6 {
        let c = Cut { d0: e.len * 0.74 - 0.3, d1: e.len * 0.74 + 0.3, y0: (h * 0.6).min(1.5) - 0.26, y1: (h * 0.6).min(1.5) + 0.26 };
        glazing(k, &c, 0.012, 5);
        k.paint(trim, S::Paint, 0.5);
        for (x, y, w, t) in [(0.0, 0.29, 0.72, 0.07), (0.0, -0.29, 0.76, 0.08), (-0.33, 0.0, 0.07, 0.52), (0.33, 0.0, 0.07, 0.52), (0.0, 0.0, 0.025, 0.52), (0.0, 0.0, 0.6, 0.025)] {
            k.slab(Vec3::new(e.len * 0.74 + x, (c.y0 + c.y1) * 0.5 + y, 0.018), Vec3::new(w, t, 0.035));
        }
    }
}

struct Extra<'a> {
    bd: &'a Building,
    idx: usize,
    h: f32,
    map: &'a MapData,
    e: &'a Edge,
    look: Look<'a>,
    front: Option<&'a Front>,
    roof: Skin,
    cols: i32,
}

fn extras(l: &mut Layers, pools: &mut Geo, f: &Extra) {
    let (e, fa, trim) = (f.e, f.look.fa, f.look.trim);
    let storeys = f.bd.storey_count() as i32;
    let col = |k: i32| e.len * (k as f32 + 0.5) / f.cols as f32;
    let clear = |d: f32, out: f32| {
        let q = e.at(d, out);
        !f.map.is_blocked(q) && !f.map.roads.iter().any(|w| dist_to_way(q, w) < w.width * 0.5 + 0.5)
    };
    if let Some((c0, len, door, top)) = f.front.and_then(|f| f.porch) {
        let at = to_bevy(e.at(c0, PORCH_DEEP * 0.5), 0.0);
        crate::yard::porch(&mut Kit::new(&mut l.solid, at, e.yaw), &crate::yard::Porch { len, wid: PORCH_DEEP, deck: PORCH_FLOOR, top, door: door - c0, trim, roof: f.roof });
    }
    if let Some((d, top)) = f.front.and_then(|f| f.bay) {
        bay(l, pools, &BAY.map(|(x, o)| e.at(d + x, o)), top, fa.bay_storeys as i32, fa.storey_h, &f.look, f.roof);
    }
    let k = &mut e.kit(&mut l.solid);
    if let Some((rail_c, iron)) = fa.balcony {
        for row in 1..storeys {
            if iron && row != 1 && row != storeys - 1 {
                continue;
            }
            let y = row as f32 * fa.storey_h;
            if y + 1.2 > f.h {
                continue;
            }
            for c in 0..f.cols {
                if !iron && (c + (f.look.seed & 1) as i32) % 2 == 1 {
                    continue;
                }
                let (d, wide, deep) = (col(c), (fa.win_w + if iron { 0.5 } else { 1.0 }).min(e.len / f.cols as f32), if iron { 0.45 } else { 1.2 });
                let (a, b) = (e.at(d - wide * 0.5, 0.0), e.at(d + wide * 0.5, 0.0));
                let hit = f.map.buildings.iter().enumerate().any(|(bi, o)| bi != f.idx && o.base_m + o.height > f.bd.base_m + y && point_in_polygon(e.at(d, 0.3), &o.footprint));
                if hit || d - wide * 0.5 < 0.15 || d + wide * 0.5 > e.len - 0.15 || wall_top(f.bd, a, b) < y + 1.2 || !clear(d, deep + 0.2) {
                    continue;
                }
                k.paint(tone(&look::CONCRETE, 1.1), S::Concrete, 0.0);
                k.boxed(Vec3::new(d, y + 0.08, deep * 0.5), Vec3::new(wide, 0.16, deep));
                k.paint(rail_c, S::Paint, 0.45);
                k.slab(Vec3::new(d, y + 1.06, deep - 0.03), Vec3::new(wide, 0.05, 0.05));
                for s in [-1.0f32, 1.0] {
                    k.slab(Vec3::new(d + s * wide * 0.5, y + 1.06, deep * 0.5), Vec3::new(0.05, 0.05, deep));
                }
                let bars = (wide / 0.13) as i32;
                for j in 0..=bars {
                    k.slab(Vec3::new(d - wide * 0.5 + wide * j as f32 / bars as f32, y + 0.6, deep - 0.03), Vec3::new(0.02, 0.9, 0.02));
                }
                for s in [-1.0f32, 1.0] {
                    for j in 0..(deep / 0.13) as i32 {
                        k.slab(Vec3::new(d + s * wide * 0.5, y + 0.6, j as f32 * 0.13), Vec3::new(0.02, 0.9, 0.02));
                    }
                }
            }
        }
    }
    if let Some(front) = f.front {
        for &(d, t0, t1, y0, ty) in &front.dormers {
            let k = &mut e.kit(&mut l.solid);
            let c = Cut { d0: d - 0.5, d1: d + 0.5, y0: y0 + 0.28, y1: ty - 0.1 };
            paint_as(k, f.look.wall);
            pierced(k, d - 0.8, d + 0.8, y0 - 0.15, ty, -t0, &[c]);
            for s in [-0.8f32, 0.8] {
                quad(k, [Vec3::new(d + s, y0 - 0.2, -t0), Vec3::new(d + s, ty, -t0), Vec3::new(d + s, ty, -t1), Vec3::new(d + s, y0 - 0.2, -t1)], Vec3::X * s);
            }
            quad(k, [Vec3::new(d - 0.8, ty, -t0), Vec3::new(d + 0.8, ty, -t0), Vec3::new(d, ty + 0.5, -t0), Vec3::new(d, ty + 0.5, -t0)], Vec3::Z);
            glazing(k, &c, -t0 - 0.03, f.look.seed >> 5);
            k.paint(trim, S::Paint, 0.5);
            for (x, y, w, t) in [(0.0, c.y1 + 0.04, 1.2, 0.09), (0.0, c.y0 - 0.03, 1.24, 0.07), (-0.54, (c.y0 + c.y1) * 0.5, 0.09, c.y1 - c.y0), (0.54, (c.y0 + c.y1) * 0.5, 0.09, c.y1 - c.y0), (0.0, (c.y0 + c.y1) * 0.5, 0.04, c.y1 - c.y0), (0.0, (c.y0 + c.y1) * 0.5, 1.0, 0.05)] {
                k.slab(Vec3::new(d + x, y, -t0 + 0.01), Vec3::new(w, t, 0.05));
            }
            paint_as(k, f.roof);
            for s in [-1.0f32, 1.0] {
                let run = [Vec3::new(d, ty + 0.54, -t0 + 0.2), Vec3::new(d, ty + 0.54, -t1), Vec3::new(d + s * 0.98, ty - 0.08, -t1), Vec3::new(d + s * 0.98, ty - 0.08, -t0 + 0.2)];
                paint_as(k, f.roof);
                quad(k, run, Vec3::new(s * 0.5, 1.0, 0.0));
                k.paint(trim, S::Paint, 0.5);
                quad(k, run.map(|p| p - Vec3::Y * 0.05), Vec3::new(-s * 0.5, -1.0, 0.0));
                let (p0, p1) = (k.p(Vec3::new(d, ty + 0.5, -t0 + 0.2)), k.p(Vec3::new(d + s * 0.98, ty - 0.12, -t0 + 0.2)));
                k.g.beam(p0, p1, 0.04, 0.12);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn bay_window(l: &mut Layers, pools: &mut Geo, poly: &[MapVec2], top: f32, storeys: i32, trim: Color, roof: Color, frame: Color, seed: u32) {
    let fa = Facade { storey_h: top / storeys as f32, sill0: 0.7, win_h: (top / storeys as f32 - 1.2).max(0.8), reveal: 0.05, ..Facade::plain(frame) };
    bay(l, pools, poly, top, storeys, fa.storey_h, &Look { fa: &fa, wall: (trim, S::Render, 0.0), trim: frame, cased: true, shutter: trim, seed }, (roof, S::Membrane, 0.0));
}

#[allow(clippy::too_many_arguments)]
fn bay(l: &mut Layers, pools: &mut Geo, shape: &[MapVec2], top: f32, storeys: i32, storey_h: f32, look: &Look, roof: Skin) {
    let flip = signed_area(shape) < 0.0;
    for i in 0..shape.len() - 1 {
        let (a, b) = (shape[i], shape[i + 1]);
        let pair = if flip { [b, a] } else { [a, b] };
        let mid = centroid(shape);
        let mut e = Edge::of(&[pair[0], pair[1], mid], 0);
        if (e.at(e.len * 0.5, 0.1).x - mid.x).hypot(e.at(e.len * 0.5, 0.1).y - mid.y) < (e.at(e.len * 0.5, -0.1).x - mid.x).hypot(e.at(e.len * 0.5, -0.1).y - mid.y) {
            e = Edge::of(&[pair[1], pair[0], mid], 0);
        }
        let wins: Vec<Win> = (0..storeys).map(|r| Win { d: e.len * 0.5, y: r as f32 * storey_h + look.fa.sill0 + look.fa.win_h * 0.5, w: (e.len - 0.26).max(0.3), h: look.fa.win_h, row: r, id: None, raised: 0.0 }).filter(|w| e.len > 0.6 && w.y + w.h * 0.5 < top - 0.1).collect();
        let cuts: Vec<Cut> = wins.iter().map(Win::cut).collect();
        let k = &mut e.kit(&mut l.solid);
        paint_as(k, look.wall);
        pierced(k, 0.0, e.len, -0.3, top, 0.0, &cuts);
        k.paint(look.trim, S::Paint, 0.5);
        k.slab(Vec3::new(e.len * 0.5, top + 0.06, 0.04), Vec3::new(e.len + 0.16, 0.18, 0.12));
        for x in [0.03, e.len - 0.03] {
            k.slab(Vec3::new(x, top * 0.5, 0.01), Vec3::new(0.08, top, 0.03));
        }
        for (j, w) in wins.iter().enumerate() {
            let small = Look { cased: false, ..*look };
            window(l, pools, &e, w, &small, look.seed.rotate_left((i * 5 + j * 3) as u32));
        }
    }
    let up = top + 0.15;
    let g = &mut l.solid;
    g.paint(roof.0, roof.1, roof.2);
    let back = lerp2(shape[0], shape[shape.len() - 1], 0.5);
    let outer = outset(shape, 0.12);
    for i in 0..shape.len() - 1 {
        let (a, b, c) = (to_bevy(outer[i], up), to_bevy(outer[i + 1], up), to_bevy(back, up + 0.4));
        g.tri(a, b, c, Vec3::Y);
    }
    g.paint(look.trim, S::Paint, 0.5);
    g.polygon(&outer, up - 0.02);
}
