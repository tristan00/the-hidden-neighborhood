use std::collections::BTreeSet;

use bevy::prelude::*;
use sim::map::{
    centroid, dist_seg, dist_to_boundary, dist_to_way, door_of, front_of, is_rectangle, outset, pitched_roof, point_in_polygon, roof_height, roof_pieces, shop_slots, vary, yard_axes, Building, BuildingKind, Era, Front, LevelBand, MapData, Passage, PassageKind, PieceKind, RoofPiece, RoofShape, ShopSlot, StoreCategory, Vec2 as MapVec2, WallKind, YardKind, BAY, OUTER_WALL_M, PARAPET_OUT, PARAPET_RISE, PORCH_DEEP, PORCH_FLOOR, STEP_HALF_ALONG, STEP_HALF_OUT, STEP_OUT, STEP_TOP,
};

use crate::engine::look;
use crate::geom::{lerp2, signed_area, to_bevy, triangulate, unit, wall_spans, Geo};
use crate::kit::Kit;
use crate::paint::{self, candy, mix, shade, tone};
use crate::props::{pick, DARK, OAK, STEEL};
use crate::surface::Surface as S;
use crate::vernacular::{self, Eaves, Entry, Facade, Hood};
use crate::world_mesh::{building_paint, building_seed, greenhouse, home, pool_disc, rgb3, window_spill, Layers};

pub const DOORWAY_HALF: f32 = 0.46;
const GRIME: f32 = 0.9;

type Skin = (Color, S, f32);

fn v(x: f32, y: f32, z: f32) -> Vec3 {
    Vec3::new(x, y, z)
}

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
    storefront: bool,
    french: bool,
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
        if signed_area(poly) < 0.0 { std::mem::swap(&mut a, &mut b); }
        let len = a.dist(b).max(1e-4);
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

fn quad(k: &mut Kit, pts: [Vec3; 4], out: Vec3) {
    let [a, b, c, d] = pts.map(|p| k.p(p));
    k.g.quad(a, b, c, d, k.q * out);
}

fn soiled(k: &mut Kit, d0: f32, d1: f32, y0: f32, y1: f32, cuts: &[Cut]) {
    let (mid, from, base) = (GRIME.clamp(y0, y1), k.g.mark(), k.at.y);
    pierced(k, d0, d1, y0, mid, 0.0, cuts);
    k.g.tint_from(from, |p| 0.62 + 0.38 * ((p.y - base) / GRIME).clamp(0.0, 1.0).sqrt());
    pierced(k, d0, d1, mid, y1, 0.0, cuts);
}

fn pierced(k: &mut Kit, d0: f32, d1: f32, y0: f32, y1: f32, z: f32, cuts: &[Cut]) {
    let boxes: Vec<[f32; 4]> = cuts.iter().map(|c| [c.d0, c.d1, c.y0, c.y1]).collect();
    wall_spans(d0, d1, y0, y1, &boxes, |x0, x1, lo, hi| {
        quad(k, [v(x0, lo, z), v(x1, lo, z), v(x1, hi, z), v(x0, hi, z)], Vec3::Z);
    });
}

fn reveal(k: &mut Kit, c: &Cut, z0: f32, z1: f32) {
    let (from, origin, out, span) = (k.g.mark(), k.at, k.q * Vec3::Z, (z0 - z1).abs().max(1e-3));
    quad(k, [v(c.d0, c.y0, z0), v(c.d0, c.y1, z0), v(c.d0, c.y1, z1), v(c.d0, c.y0, z1)], Vec3::X);
    quad(k, [v(c.d1, c.y0, z0), v(c.d1, c.y1, z0), v(c.d1, c.y1, z1), v(c.d1, c.y0, z1)], -Vec3::X);
    quad(k, [v(c.d0, c.y1, z0), v(c.d1, c.y1, z0), v(c.d1, c.y1, z1), v(c.d0, c.y1, z1)], -Vec3::Y);
    quad(k, [v(c.d0, c.y0, z0), v(c.d1, c.y0, z0), v(c.d1, c.y0, z1), v(c.d0, c.y0, z1)], Vec3::Y);
    k.g.tint_from(from, |p| {
        let t = ((z0 - (p - origin).dot(out)) / span).clamp(0.0, 1.0);
        0.95 - 0.50 * t
    });
}

fn glazing(k: &mut Kit, c: &Cut, z: f32, hash: u32) {
    let room = [candy(46, 54, 60), candy(52, 58, 62), candy(60, 58, 54)][(hash >> 3) as usize % 3];
    k.paint(room, S::Glass, 0.03);
    quad(k, [v(c.d0, c.y0, z), v(c.d1, c.y0, z), v(c.d1, c.y1, z), v(c.d0, c.y1, z)], Vec3::Z);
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
    let (c, depth) = (w.cut(), s.fa.reveal.clamp(0.12, 0.22));
    let k = &mut e.kit(&mut l.solid);
    paint_as(k, s.wall);
    reveal(k, &c, 0.0, -depth - 0.03);
    glazing(k, &c, -depth - 0.01, hash);
    let bar = |k: &mut Kit, x: f32, y: f32, bw: f32, bh: f32, z: f32, t: f32| { k.slab(v(x, y, z), v(bw, bh, t)); };
    let z = -depth + 0.014;
    let frame_s = if matches!(s.wall.1, S::Glass | S::Metal) || matches!(s.fa.era, Era::Postwar | Era::Recent) { S::Metal } else { S::Paint };
    let frame_v = if frame_s == S::Metal { 0.25 } else { 0.5 };
    k.paint(s.fa.frame, frame_s, frame_v);
    for sg in [-1.0f32, 1.0] {
        bar(k, w.d + sg * (w.w * 0.5 - 0.025), w.y, 0.05, w.h, z, 0.055);
        bar(k, w.d, w.y + sg * (w.h * 0.5 - 0.025), w.w, 0.05, z, 0.055);
    }
    if w.french {
        let modern = matches!(s.fa.era, Era::Postwar | Era::Recent);
        bar(k, w.d, w.y, if modern { 0.05 } else { 0.065 }, w.h, z + 0.004, 0.055);
        bar(k, w.d, c.y0 + 0.11, w.w - 0.04, 0.22, z + 0.004, 0.05);
        if !modern {
            let rows = if w.h > 1.8 { 3 } else { 2 };
            for q in 1..rows {
                bar(k, w.d, c.y0 + 0.22 + (w.h - 0.26) * q as f32 / rows as f32, w.w - 0.06, 0.026, z - 0.004, 0.03);
            }
        }
        k.paint(STEEL, S::Chrome, 0.3);
        for sg in [-1.0f32, 1.0] {
            bar(k, w.d + sg * 0.055, c.y0 + 1.0, 0.018, 0.16, z + 0.036, 0.028);
        }
    } else {
        let (pc, pr) = if w.storefront {
            (if w.w >= 3.0 { 2 } else { 1 }, 1)
        } else if w.h < 0.9 {
            (1, 1)
        } else {
            s.fa.panes
        };
        for q in 1..pc { bar(k, c.d0 + w.w * q as f32 / pc as f32, w.y, 0.026, w.h, z - 0.004, 0.035); }
        for q in 1..pr { bar(k, w.d, c.y0 + w.h * q as f32 / pr as f32, w.w, if pr == 2 { 0.055 } else { 0.026 }, z, if pr == 2 { 0.05 } else { 0.035 }); }
    }
    if w.raised > 0.0 && !w.french && !w.storefront {
        let up = w.raised.clamp(0.15, w.h * 0.5 - 0.06);
        k.paint(candy(10, 10, 12), S::Render, 0.0);
        bar(k, w.d, c.y0 + up * 0.5, w.w - 0.1, up, z - 0.015, 0.01);
        k.paint(s.fa.frame, frame_s, frame_v);
        for y in [up, up + w.h * 0.5] { bar(k, w.d, c.y0 + y, w.w - 0.06, 0.05, z + 0.02, 0.04); }
    }
    if w.storefront {
        k.paint(s.fa.frame, S::Metal, 0.25);
        bar(k, w.d, c.y1 + 0.04, w.w + 0.12, 0.08, 0.015, 0.06);
        bar(k, w.d, c.y0 - 0.03, w.w + 0.12, 0.06, 0.015, 0.08);
    } else if s.cased {
        k.paint(s.trim, S::Paint, 0.5);
        for sg in [-1.0f32, 1.0] { bar(k, w.d + sg * (w.w * 0.5 + 0.045), w.y, 0.09, w.h + 0.02, 0.012, 0.03); }
        bar(k, w.d, c.y1 + 0.055, w.w + 0.2, 0.11, 0.014, 0.034);
        bar(k, w.d, c.y1 + 0.12, w.w + 0.26, 0.024, 0.025, 0.06);
        if !w.french { bar(k, w.d, c.y0 - 0.025, w.w + 0.26, 0.045, 0.03, 0.09); }
    } else {
        if let Some(lc) = s.fa.lintel { hood(k, &c, s.fa.hood, lc, s.wall.1); }
        k.paint(s.fa.sill.unwrap_or(s.fa.frame), S::Concrete, 0.0);
        if w.french {
            bar(k, w.d, c.y0 - 0.02, w.w + 0.1, 0.04, -depth * 0.4, depth + 0.04);
        } else {
            bar(k, w.d, c.y0 - 0.035, w.w + 0.18, 0.07, 0.0, depth + 0.08);
        }
    }
    if s.fa.shutters && !w.storefront && !(w.french && w.w > 1.45) && w.w <= 1.4 && w.h > 0.8 {
        let n = (w.h / 0.075) as i32;
        for sg in [-1.0f32, 1.0] {
            let x = w.d + sg * (w.w * 0.5 + if s.cased { 0.33 } else { 0.28 });
            k.paint(shade(s.shutter, 0.8), S::Paint, 0.5);
            bar(k, x, w.y, 0.4, w.h + 0.06, 0.016, 0.02);
            k.paint(s.shutter, S::Paint, 0.5);
            for side in [-0.175, 0.175] { bar(k, x + side, w.y, 0.05, w.h + 0.06, 0.026, 0.026); }
            for y in [-0.5f32, 0.0, 0.5] { bar(k, x, w.y + y * w.h, 0.4, 0.07, 0.026, 0.026); }
            for i in 0..n { k.slope(v(x, c.y0 + w.h * (i as f32 + 0.5) / n as f32, 0.028), v(0.3, 0.05, 0.008), Quat::from_rotation_x(-0.5)); }
        }
    }
    if hash % 100 < 52 {
        let amber = if hash >> 8 & 3 == 0 { (255, 190, 100) } else { (255, 210, 122) };
        let k = &mut e.kit(pools);
        k.g.colour(Color::srgba_u8(amber.0, amber.1, amber.2, 235));
        quad(k, [v(c.d0, c.y0, -depth + 0.001), v(c.d1, c.y0, -depth + 0.001), v(c.d1, c.y1, -depth + 0.001), v(c.d0, c.y1, -depth + 0.001)], Vec3::Z);
        if w.row == 0 {
            window_spill(pools, to_bevy(e.at(w.d, 0.05), 0.075), v(e.u.y, 0.0, e.u.x), v(e.u.x, 0.0, -e.u.y), (255, 196, 110), 3.6, w.w);
        }
    }
}

fn hood(k: &mut Kit, c: &Cut, style: Hood, col: Color, wall: S) {
    let (mid, w) = ((c.d0 + c.d1) * 0.5, c.d1 - c.d0);
    let masonry_s = if wall == S::Stone { S::Stone } else { S::Brick };
    match style {
        Hood::None => { k.paint(col, S::Concrete, 0.0).slab(v(mid, c.y1 + 0.1, 0.004), v(w + 0.3, 0.2, 0.02)); }
        Hood::Soldier => {
            let n = ((w + 0.22) / 0.075).round() as i32;
            for i in 0..n {
                k.paint(shade(col, 0.92 + 0.05 * (i * 5 % 4) as f32), masonry_s, 0.25)
                    .slab(v(mid + ((i as f32 + 0.5) / n as f32 - 0.5) * (w + 0.22), c.y1 + 0.115, 0.002), v((w + 0.22) / n as f32 - 0.01, 0.215, 0.018));
            }
        }
        Hood::Arch => {
            let (rise, n) = ((w * 0.18).min(0.24), 11);
            let at = |t: f32, up: f32| v(mid + t * (w * 0.5 + 0.1 + up * 0.25), c.y1 - 0.04 + rise * (1.0 - t * t) + up, 0.0);
            let arch_s = if wall == S::Brick { S::Brick } else if wall == S::Stone { S::Stone } else { S::Concrete };
            for i in 0..n {
                let (a, b, key) = (i as f32 / n as f32 * 2.0 - 1.0, (i + 1) as f32 / n as f32 * 2.0 - 1.0, i == n / 2);
                k.paint(shade(col, if key { 1.12 } else { 0.92 + 0.06 * (i % 3) as f32 }), arch_s, 0.25);
                let (z, up) = (0.035 + 0.02 * key as u8 as f32, 0.24 + 0.06 * key as u8 as f32);
                let [p, q, r, s] = [at(a + 0.012, 0.0), at(b - 0.012, 0.0), at(b - 0.012, up), at(a + 0.012, up)].map(|p| p + Vec3::Z * z);
                quad(k, [p, q, r, s], Vec3::Z);
                quad(k, [s, r, r - Vec3::Z * z, s - Vec3::Z * z], Vec3::Y);
                quad(k, [p, q, q - Vec3::Z * z, p - Vec3::Z * z], -Vec3::Y);
            }
        }
        Hood::Pediment => {
            k.paint(col, S::Concrete, 0.0).slab(v(mid, c.y1 + 0.11, 0.025), v(w + 0.34, 0.18, 0.06)).slab(v(mid, c.y1 + 0.3, 0.1), v(w + 0.56, 0.08, 0.2));
            for s in [-1.0f32, 1.0] {
                k.slab(v(mid + s * (w * 0.5 + 0.09), (c.y0 + c.y1) * 0.5, 0.02), v(0.16, c.y1 - c.y0 + 0.1, 0.05))
                    .slab(v(mid + s * (w * 0.5 + 0.09), c.y1 + 0.16, 0.07), v(0.12, 0.22, 0.14));
            }
        }
    }
}

fn entrance(k: &mut Kit, d: f32, fa: &Facade, trim: Color, roof: Skin, limit: f32) {
    let slope = 0.5f32;
    match fa.entry {
        Entry::Slab if limit > 2.75 => {
            k.paint(candy(176, 174, 168), S::Concrete, 0.0).slab(v(d, 2.5, 0.45), v(1.7, 0.12, 0.9))
                .paint(DARK, S::Paint, 0.4).slab(v(d, 2.5, 0.905), v(1.72, 0.14, 0.02));
        }
        Entry::Gable if limit > 3.1 => {
            let (half, deep) = (0.85, 0.85);
            for s in [-1.0f32, 1.0] {
                paint_as(k, roof);
                k.slope(v(d + s * half * 0.5, 2.5 + half * slope * 0.5, deep * 0.5), v(half / slope.atan().cos() + 0.1, 0.07, deep + 0.1), Quat::from_rotation_z(-s * slope.atan()))
                    .paint(trim, S::Paint, 0.5)
                    .slope(v(d + s * half * 0.5, 2.46 + half * slope * 0.5, deep + 0.03), v(half / slope.atan().cos() + 0.1, 0.12, 0.03), Quat::from_rotation_z(-s * slope.atan()))
                    .slab(v(d + s * (half - 0.1), 2.4, deep * 0.5), v(0.08, 0.1, deep))
                    .slope(v(d + s * (half - 0.1), 2.14, deep * 0.4), v(0.07, 0.07, 0.95), Quat::from_rotation_x(-0.65));
            }
            k.plate(v(d, 2.42, deep - 0.02), &[(-half + 0.06, 0.0), (half - 0.06, 0.0), (0.0, half * slope)], 0.03);
        }
        Entry::Portal if limit > 2.7 => {
            k.paint(trim, S::Paint, 0.5).slab(v(d, 2.38, 0.06), v(1.72, 0.24, 0.12)).slab(v(d, 2.53, 0.11), v(1.9, 0.07, 0.22));
            for s in [-1.0f32, 1.0] {
                k.slab(v(d + s * 0.72, 1.12, 0.04), v(0.2, 2.24, 0.08)).slab(v(d + s * 0.72, 0.16, 0.05), v(0.26, 0.28, 0.1)).slab(v(d + s * 0.72, 2.2, 0.06), v(0.27, 0.1, 0.12));
            }
            if limit > 3.2 { k.plate(v(d, 2.57, 0.08), &[(-0.92, 0.0), (0.92, 0.0), (0.0, 0.42)], 0.14); }
        }
        _ => {}
    }
}

fn eaves(k: &mut Kit, e: &Edge, bd: &Building, fa: &Facade, trim: Color) {
    let h = bd.height;
    let (gap, size, y, col) = match fa.eaves {
        Eaves::Plain => return,
        Eaves::Brackets => (0.75, v(0.12, 0.3, 0.3), h - 0.24, trim),
        Eaves::Rafters => (0.6, v(0.06, 0.11, 0.42), h - 0.12, trim),
        Eaves::Vigas => (0.85, v(0.16, 0.16, 0.36), h - 0.35, candy(96, 68, 48)),
    };
    let n = (e.len / gap) as i32;
    for i in 0..n {
        let d = e.len * (i as f32 + 0.5) / n as f32;
        if fa.eaves != Eaves::Vigas && roof_height(bd, e.at(d, -0.1)) > h + 0.25 { continue; }
        let c = v(d, y, size.z * 0.5);
        if fa.eaves == Eaves::Vigas { k.paint(col, S::Timber, 0.1).taper(c - Vec3::Z * 0.2, c + Vec3::Z * 0.2, 0.085, 0.08, 9); }
        else { k.paint(col, S::Paint, 0.5).slab(c, size); }
    }
    if fa.eaves == Eaves::Brackets {
        k.paint(trim, S::Paint, 0.5).slab(v(e.len * 0.5, h - 0.46, 0.02), v(e.len, 0.08, 0.04));
    }
}

fn corners(k: &mut Kit, len: f32, h: f32, col: Color) {
    k.paint(col, S::Concrete, 0.0);
    for i in 0..(h / 0.34) as i32 {
        let w = if i % 2 == 0 { 0.46 } else { 0.28 };
        for (x, s) in [(0.0, 1.0f32), (len, -1.0)] {
            k.slab(v(x + s * (w * 0.5 - 0.03), (i as f32 + 0.5) * 0.34, 0.015), v(w, 0.31, 0.035));
        }
    }
}

fn condenser(k: &mut Kit, d: f32) {
    k.paint(candy(186, 184, 174), S::Concrete, 0.0).slab(v(d, 0.05, 0.55), v(1.0, 0.1, 1.0))
        .paint(candy(170, 172, 168), S::Paint, 0.5).round(v(d, 0.5, 0.55), v(0.82, 0.8, 0.82), 0.05, Quat::IDENTITY)
        .paint(candy(116, 118, 116), S::Paint, 0.5).slat_run(v(d, 0.2, 0.55), Vec3::Y * 0.045, 14, v(0.835, 0.014, 0.835), 0.0, Quat::IDENTITY, |_, _| {})
        .paint(DARK, S::Plastic, 0.5).turn(v(d, 0.9, 0.55), Vec3::Y, &[(0.34, 0.0), (0.34, 0.02), (0.1, 0.05), (0.0, 0.05)], 20)
        .paint(candy(40, 40, 42), S::Rubber, 0.0).tube(&[v(d + 0.2, 0.3, 0.2), v(d + 0.3, 0.35, 0.06), v(d + 0.3, 0.6, 0.0)], 0.025, 6);
}

fn fittings(l: &mut Layers, e: &Edge, cuts: &[Cut], bd: &Building, map: &MapData, seed: u32, front: bool) {
    let mut edges: Vec<f32> = cuts.iter().filter(|c| c.y0 < 2.4).flat_map(|c| [c.d0, c.d1]).chain([0.0, e.len]).collect();
    edges.sort_by(f32::total_cmp);
    let Some(gap) = edges.windows(2).filter(|w| !cuts.iter().any(|c| c.y0 < 2.4 && c.d0 < (w[0] + w[1]) * 0.5 && c.d1 > (w[0] + w[1]) * 0.5)).max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0]))) else { return };
    let (wide, mid) = (gap[1] - gap[0], (gap[0] + gap[1]) * 0.5);
    let probe = e.at(mid, 0.5);
    let over_vert = map.yard_objects.iter().any(|y| {
        matches!(y.kind, sim::map::YardKind::Balcony | sim::map::YardKind::FireEscape | sim::map::YardKind::ExteriorStairs)
            && point_in_polygon(probe, &y.outline)
    });
    if wide < 1.6 || map.is_blocked(probe) || over_vert { return; }
    let damp = !map.is_arid() && map.climate.as_ref().is_none_or(|c| c.precip_mm_yr >= 650.0 || c.humidity_pct >= 62.0);
    let old_masonry = sim::map::era(bd, map) == Era::Historic && matches!(bd.wall, WallKind::Brick | WallKind::Stone);
    if wide > 3.4 && bd.height > 2.6 && damp && old_masonry && seed % 41 == 0 {
        let (tall, reach) = ((bd.height - 0.5).min(5.5) * (0.6 + 0.4 * (seed >> 6 & 7) as f32 / 7.0), wide * 0.42);
        for i in 0..(reach * tall * 34.0) as u32 {
            let h = vary(mid + i as f32, seed as f32 % 97.0, 71);
            let (u, y) = ((h % 997) as f32 / 498.5 - 1.0, (h / 997 % 991) as f32 / 991.0);
            if u.abs() <= (1.0 - y * y * 0.7) * (0.8 + 0.2 * (y * 9.0 + u * 2.0).sin()) {
                crate::flora::plant::creeper(&mut l.leaf, to_bevy(e.at(mid + u * reach, 0.07), y * tall), v(e.u.x, 0.0, -e.u.y), h);
            }
        }
        return;
    }
    let k = &mut e.kit(&mut l.solid);
    match seed >> 3 & 3 | u32::from(front) << 1 {
        0 | 1 => {
            k.paint(candy(200, 200, 194), S::Paint, 0.5).round(v(mid, 0.85, 0.05), v(0.36, 0.5, 0.12), 0.02, Quat::IDENTITY)
                .paint(candy(182, 180, 174), S::Paint, 0.5).slab(v(mid, 0.85, 0.111), v(0.3, 0.44, 0.004))
                .paint(DARK, S::Paint, 0.5).turn(v(mid + 0.1, 0.85, 0.11), Vec3::Z, &[(0.016, 0.0), (0.014, 0.008), (0.0, 0.009)], 8);
        }
        2 => {
            k.paint(candy(54, 56, 58), S::Paint, 0.5).slab(v(mid - wide * 0.2, 0.42, 0.034), v(0.22, 0.14, 0.012)).slab(v(mid + wide * 0.2, 0.42, 0.034), v(0.22, 0.14, 0.012))
                .paint(STEEL, S::Galvanised, 0.0).rod(v(mid, 0.55, 0.0), v(mid, 0.55, 0.12), 0.016).turn(v(mid, 0.6, 0.12), Vec3::Y, &[(0.035, 0.0), (0.035, 0.015), (0.0, 0.02)], 10)
                .paint(candy(48, 96, 60), S::Rubber, 0.0);
            for r in 0..3 { k.ring(v(mid + 0.3, 0.8, 0.07), 0.17 + r as f32 * 0.012, 0.014, Vec3::Z); }
        }
        _ => {
            k.paint(candy(232, 232, 228), S::Plastic, 0.5).boxed(v(mid, 2.1, 0.04), v(0.2, 0.14, 0.08)).rod(v(mid, 0.3, 0.02), v(mid, 2.1, 0.02), 0.014)
                .paint(DARK, S::Plastic, 0.5).ball(v(mid, 2.02, 0.09), v(0.05, 0.04, 0.05));
        }
    }
}

pub fn front_door(bd: &Building, idx: usize) -> Color {
    let door = pick(&[(228, 226, 220), (120, 82, 56), (34, 36, 38), (40, 56, 88), (112, 34, 38), (78, 96, 78), (142, 106, 72), (52, 78, 84)], building_seed(centroid(&bd.footprint), idx) >> 6);
    candy(door.0, door.1, door.2)
}

fn door(k: &mut Kit, d: f32, col: Color, trim: Color, hash: u32) {
    let (w, h) = (0.92, 2.04);
    k.paint(trim, S::Paint, 0.5)
        .boxes(&[(v(d - (w * 0.5 + 0.07), h * 0.5 + 0.02, 0.015), v(0.14, h + 0.1, 0.07)), (v(d + w * 0.5 + 0.07, h * 0.5 + 0.02, 0.015), v(0.14, h + 0.1, 0.07)), (v(d, h + 0.13, 0.02), v(w + 0.3, 0.2, 0.08)), (v(d, h + 0.245, 0.035), v(w + 0.4, 0.035, 0.13))])
        .paint(col, S::Paint, 0.35).boxed(v(d, h * 0.5 + 0.02, 0.004), v(w, h, 0.05));
    let glazed = hash >> 4 & 3 != 0;
    for (y, ph) in [(0.45, 0.62), (1.14, 0.52), (1.72, 0.42)] {
        for x in [-0.21, 0.21] {
            k.paint(shade(col, 0.72), S::Paint, 0.4).slab(v(d + x, y, 0.028), v(0.35, ph + 0.03, 0.006));
            if glazed && y > 1.5 { k.paint(candy(44, 52, 56), S::Glass, 0.09) } else { k.paint(col, S::Paint, 0.35) }
                .round(v(d + x, y, 0.03), v(0.3, ph - 0.02, 0.016), 0.007, Quat::IDENTITY);
        }
    }
    k.paint(candy(186, 154, 84), S::Chrome, 0.3)
        .turn(v(d + 0.38, 1.0, 0.03), Vec3::Z, &[(0.028, 0.0), (0.012, 0.012), (0.012, 0.035), (0.03, 0.045), (0.03, 0.062), (0.0, 0.07)], 14)
        .turn(v(d + 0.38, 1.14, 0.03), Vec3::Z, &[(0.022, 0.0), (0.02, 0.012), (0.0, 0.014)], 12)
        .paint(STEEL, S::Chrome, 0.35).slab(v(d, 0.12, 0.031), v(w - 0.1, 0.16, 0.004));
}

fn stoop(k: &mut Kit, e: &Edge, bd: &Building, map: &MapData, d: f32) {
    let h = STEP_TOP + (bd.base_m - map.terrain_height(e.at(d, STEP_OUT))).max(0.0) + 0.25;
    k.paint(tone(&look::CONCRETE, 1.1), S::Concrete, 0.0).boxed(v(d, STEP_TOP - h * 0.5, STEP_OUT), v(STEP_HALF_ALONG * 2.0, h, STEP_HALF_OUT * 2.0));
}

fn letterboxes(k: &mut Kit, d: f32, units: u16) {
    let (n, cols) = (units.min(18) as i32, (units.min(18) as i32 + 5) / 6);
    for i in 0..n {
        let at = v(d + ((i % cols) as f32 - (cols - 1) as f32 * 0.5) * 0.27, 1.5 - (i / cols) as f32 * 0.13, 0.05);
        k.paint(STEEL, S::Paint, 0.4).boxed(at, v(0.26, 0.12, 0.1)).paint(DARK, S::Paint, 0.5).boxed(at + v(0.0, 0.025, 0.051), v(0.2, 0.02, 0.004));
    }
}

fn lantern(l: &mut Layers, e: &Edge, d: f32) {
    let c = v(d, 2.0, 0.13);
    e.kit(&mut l.solid).paint(candy(26, 27, 28), S::Paint, 0.4).boxed(v(d, 2.0, 0.015), v(0.1, 0.2, 0.03))
        .curve(v(d, 2.06, 0.02), v(d, 2.24, 0.08), c + Vec3::Y * 0.16, 0.01)
        .turn(c, Vec3::Y, &[(0.05, -0.13), (0.06, -0.12), (0.075, 0.1), (0.1, 0.11), (0.03, 0.17), (0.0, 0.18)], 6);
    l.glow.colour(look::WINDOW_GLOW.colour()).lathe(to_bevy(e.at(d, 0.13), 1.89), &[(0.066, 0.0), (0.08, 0.19)], 6);
}

fn garage_door(k: &mut Kit, g0: f32, g1: f32, trim: Color, seed: u32) {
    let (w, h, m) = (g1 - g0, 2.15, (g0 + g1) * 0.5);
    let col = pick(&[candy(226, 226, 220), candy(222, 220, 212), candy(150, 112, 78), candy(206, 200, 186), candy(96, 100, 102)], seed >> 26);
    k.paint(trim, S::Paint, 0.5).boxes(&[(v(g0 - 0.06, h * 0.5, 0.02), v(0.14, h + 0.02, 0.08)), (v(g1 + 0.06, h * 0.5, 0.02), v(0.14, h + 0.02, 0.08)), (v(m, h + 0.07, 0.025), v(w + 0.36, 0.16, 0.09))]);
    let cols = (w / 0.62).round().max(2.0) as i32;
    for r in 0..4 {
        let y = h * (r as f32 + 0.5) / 4.0;
        k.paint(col, S::Paint, 0.45).boxed(v(m, y, 0.005), v(w, h / 4.0 - 0.008, 0.04));
        for c in 0..cols {
            let (x, pw, ph) = (g0 + w * (c as f32 + 0.5) / cols as f32, w / cols as f32 - 0.1, h / 4.0 - 0.14);
            if r == 3 {
                k.paint(candy(36, 42, 46), S::Glass, 0.09).slab(v(x, y, 0.026), v(pw, ph, 0.006))
                    .paint(shade(col, 0.95), S::Paint, 0.45).slab(v(x, y, 0.03), v(0.025, ph, 0.012));
            } else {
                k.paint(shade(col, 0.85), S::Paint, 0.5).slab(v(x, y, 0.0255), v(pw + 0.02, ph + 0.02, 0.004))
                    .paint(col, S::Paint, 0.45).round(v(x, y, 0.026), v(pw - 0.03, ph - 0.03, 0.018), 0.008, Quat::IDENTITY);
            }
        }
    }
    k.paint(DARK, S::Plastic, 0.4).boxed(v(m, 0.3, 0.05), v(0.2, 0.03, 0.04));
}

fn roof(g: &mut Geo, faces: &[Vec<Vec3>], cover: Skin, trim: Color, gutters: bool, overhang: f32) {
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
        let at = |q: MapVec2, drop: f32| f.iter().find(|p| (p.x - q.x).abs() + (p.z + q.y).abs() < 1e-3).map_or(v(q.x, 0.0, -q.y), |p| *p - Vec3::Y * drop);
        for [a, b, c] in triangulate(&flat) {
            g.paint(cover.0, cover.1, cover.2).tri(at(a, 0.0), at(b, 0.0), at(c, 0.0), n);
            g.paint(shade(trim, 0.9), S::Boards, 0.0).tri(at(a, THICK), at(b, THICK), at(c, THICK), -n);
        }
        let mid = f.iter().copied().sum::<Vec3>() / f.len() as f32;
        for i in 0..f.len() {
            let (a, b) = (f[i], f[(i + 1) % f.len()]);
            let (ka, kb, run) = (key(a), key(b), b - a);
            let len = run.length();
            if len < 0.05 { continue; }
            let sides = &shared[&if ka < kb { (ka, kb) } else { (kb, ka) }];
            if sides.len() == 1 {
                let flat_out = v(-run.z, 0.0, run.x).normalize_or(Vec3::X);
                let out = if flat_out.dot((a + b) * 0.5 - mid) >= 0.0 { flat_out } else { -flat_out };
                let (ea, eb) = if overhang > 0.0 && n.y > 0.35 {
                    let slope = v(out.x, -(out.x * n.x + out.z * n.z) / n.y, out.z) * overhang;
                    let (a2, b2) = (a + slope, b + slope);
                    g.paint(cover.0, cover.1, cover.2).quad(a, b, b2, a2, n);
                    g.paint(shade(trim, 0.9), S::Boards, 0.0).quad(a - Vec3::Y * THICK, b - Vec3::Y * THICK, b2 - Vec3::Y * THICK, a2 - Vec3::Y * THICK, -n);
                    (a2, b2)
                } else {
                    (a, b)
                };
                g.paint(trim, S::Paint, 0.5);
                g.quad(ea + Vec3::Y * 0.004, eb + Vec3::Y * 0.004, eb - Vec3::Y * (THICK + 0.06), ea - Vec3::Y * (THICK + 0.06), out);
                g.quad(ea, eb, eb - Vec3::Y * (THICK + 0.06), ea - Vec3::Y * (THICK + 0.06), -out);
                let level = run.y.abs() < len * 0.04;
                if level && gutters && n.dot(out) > 0.02 && len > 0.6 {
                    let o = out * 0.07 - Vec3::Y * 0.06;
                    g.paint(trim, S::Paint, 0.4).tube(&[(ea + o, 0.052), (eb + o, 0.052)], 8);
                } else if !level {
                    g.paint(trim, S::Paint, 0.5).beam(ea + out * 0.02 - Vec3::Y * 0.05, eb + out * 0.02 - Vec3::Y * 0.05, 0.035, 0.17);
                }
            } else if sides.len() == 2 && ka < kb {
                let other = if sides[0].dot(n) > sides[1].dot(n) { sides[1] } else { sides[0] };
                if n.dot((a + b) * 0.5 - mid) > -1.0 && (n - other).dot(mid - (a + b) * 0.5) > 0.0 && n.dot(other) < 0.97 && len > 0.5 {
                    let cap = shade(cover.0, 0.92);
                    if cover.1 == S::ClayTile || cover.1 == S::Slate {
                        g.paint(if cover.1 == S::Slate { candy(120, 78, 64) } else { cap }, cover.1, 0.0)
                            .tube(&[(a - Vec3::Y * 0.03, 0.095), (b - Vec3::Y * 0.03, 0.095)], 8);
                    } else {
                        g.paint(cap, cover.1, 0.0);
                        for s in [n, other] {
                            let down = (run / len).cross(s).normalize_or(Vec3::X);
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
        return bd.roof_faces.iter().map(|f| f.vertices.iter().map(|p| to_bevy(MapVec2::new(p[0], p[1]), p[2])).collect()).collect();
    }
    pitched_roof(bd).map_or_else(|| vec![bd.footprint.iter().map(|p| to_bevy(*p, bd.height)).collect()], |r| r.faces().into_iter().map(|f| f.iter().map(|p| to_bevy(*p, r.height_at(*p))).collect()).collect())
}

fn panels(g: &mut Geo, faces: &[Vec<Vec3>]) {
    let normal = |f: &Vec<Vec3>| {
        let n = (1..f.len().max(2) - 1).fold(Vec3::ZERO, |s, i| s + (f[i] - f[0]).cross(f[i + 1] - f[0]));
        if n.y < 0.0 { -n } else { n }
    };
    let Some(f) = faces.iter().filter(|f| f.len() > 2).max_by(|a, b| {
        let sc = |f: &Vec<Vec3>| { let n = normal(f); n.length() * (0.3 + n.normalize_or(Vec3::Y).z) };
        sc(a).total_cmp(&sc(b))
    }) else { return };
    let n = normal(f).normalize_or(Vec3::Y);
    let x = if n.y > 0.999 { Vec3::X } else { Vec3::Y.cross(n).normalize() };
    let (y, mid) = (n.cross(x), f.iter().copied().sum::<Vec3>() / f.len() as f32);
    let ring: Vec<MapVec2> = f.iter().map(|p| MapVec2::new((*p - mid).dot(x), (*p - mid).dot(y))).collect();
    for k in 0..20 {
        let at = MapVec2::new(((k % 5) as f32 - 2.0) * 1.06, ((k / 5) as f32 - 1.5) * 1.74);
        if ![(-0.6, -0.95), (0.6, -0.95), (0.6, 0.95), (-0.6, 0.95)].iter().all(|o| point_in_polygon(MapVec2::new(at.x + o.0, at.y + o.1), &ring)) { continue; }
        let p = |u: f32, w: f32, up: f32| mid + x * (at.x + u) + y * (at.y + w) + n * up;
        g.paint(candy(150, 152, 154), S::Galvanised, 0.0).beam(p(0.0, -0.86, 0.06), p(0.0, 0.86, 0.06), 1.04, 0.04);
        g.paint(candy(20, 26, 44), S::Glass, 0.1).quad(p(-0.5, -0.84, 0.085), p(0.5, -0.84, 0.085), p(0.5, 0.84, 0.085), p(-0.5, 0.84, 0.085), n);
    }
}

fn piece(g: &mut Geo, p: &RoofPiece, brick: Color) {
    let k = &mut Kit::new(g, to_bevy(p.at, (p.lo + p.hi) * 0.5), p.yaw);
    let sz = v(p.half.x * 2.0, p.hi - p.lo, p.half.y * 2.0);
    let top = sz.y * 0.5;
    match p.kind {
        PieceKind::Chimney => {
            k.paint(brick, S::Brick, 0.2).slab(Vec3::ZERO, sz).slab(Vec3::Y * (top - 0.1), v(sz.x + 0.08, 0.14, sz.z + 0.08))
                .paint(tone(&look::CONCRETE, 1.1), S::Concrete, 0.0).slab(Vec3::Y * (top + 0.02), v(sz.x + 0.04, 0.08, sz.z + 0.04));
            let pots = if sz.x > 0.7 { 2 } else { 1 };
            for i in 0..pots {
                let x = (i as f32 - (pots - 1) as f32 * 0.5) * sz.x * 0.5;
                k.paint(candy(168, 96, 70), S::ClayTile, 0.0).turn(v(x, top + 0.06, 0.0), Vec3::Y, &[(0.13, 0.0), (0.11, 0.05), (0.1, 0.26), (0.125, 0.28), (0.125, 0.34), (0.085, 0.34), (0.085, 0.12)], 12)
                    .paint(candy(14, 13, 12), S::Render, 0.0).turn(v(x, top + 0.2, 0.0), Vec3::Y, &[(0.086, 0.0), (0.0, 0.001)], 10);
            }
        }
        PieceKind::Vent => {
            k.paint(STEEL, S::Galvanised, 0.0)
                .turn(-Vec3::Y * top, Vec3::Y, &[(sz.x * 0.36, 0.0), (sz.x * 0.36, sz.y), (sz.x * 0.3, sz.y), (sz.x * 0.3, sz.y - 0.1)], 14)
                .turn(Vec3::Y * (top + 0.08), Vec3::Y, &[(0.0, -0.01), (sz.x * 0.6, 0.0), (sz.x * 0.2, 0.08), (0.0, 0.09)], 14);
            for a in 0..3 {
                let d = Quat::from_rotation_y(a as f32 * 2.1) * Vec3::X * sz.x * 0.33;
                k.rod(d + Vec3::Y * (top - 0.05), d + Vec3::Y * (top + 0.09), 0.008);
            }
        }
        PieceKind::Unit => {
            let (n, r) = ((sz.x / 0.07) as i32, sz.x.min(sz.z) * 0.4);
            k.paint(candy(176, 180, 178), S::Paint, 0.5).boxed(Vec3::ZERO, sz).paint(candy(120, 124, 124), S::Galvanised, 0.0);
            for i in 0..n {
                let x = ((i as f32 + 0.5) / n as f32 - 0.5) * sz.x * 0.94;
                for z in [-1.0f32, 1.0] { k.slab(v(x, -0.02, z * (sz.z * 0.5 + 0.004)), v(0.02, sz.y * 0.8, 0.012)); }
            }
            k.paint(DARK, S::Plastic, 0.5).turn(Vec3::Y * top, Vec3::Y, &[(r, 0.0), (r, 0.05), (r * 0.92, 0.05), (r * 0.92, 0.01), (0.0, 0.01)], 20);
            for a in 0..6 { k.slope(Vec3::Y * (top + 0.05), v(r * 1.9, 0.01, 0.012), Quat::from_rotation_y(a as f32 * 0.5236)); }
        }
        PieceKind::Skylight => {
            k.paint(candy(52, 56, 60), S::Paint, 0.5).boxed(Vec3::ZERO, sz)
                .paint(candy(40, 48, 54), S::Glass, 0.03).slab(Vec3::Y * 0.012, v(sz.x - 0.16, sz.y, sz.z - 0.16));
        }
    }
}

fn wall_top(b: &Building, a: MapVec2, e: MapVec2) -> f32 {
    if b.roof_faces.is_empty() { return b.height; }
    let n = (a.dist(e) / 0.4).ceil().max(2.0) as usize;
    (1..n).map(|k| roof_height(b, lerp2(a, e, k as f32 / n as f32))).fold(b.height, f32::min).max(0.5)
}

fn upper_walls(g: &mut Geo, b: &Building, edge_cuts: &[Vec<Cut>]) {
    let poly = &b.footprint;
    for i in 0..poly.len() {
        let e = Edge::of(poly, i);
        let (a, b_end) = (e.a, e.at(e.len, 0.0));
        let (n, from) = ((e.len / 0.4).ceil().max(1.0) as usize, wall_top(b, a, b_end));
        let cuts = edge_cuts.get(i).map_or(&[][..], Vec::as_slice);
        let k = &mut e.kit(g);
        for s in 0..n {
            let (d0, d1) = (e.len * s as f32 / n as f32, e.len * (s + 1) as f32 / n as f32);
            let (hp, hq) = (roof_height(b, e.at(d0, 0.0)), roof_height(b, e.at(d1, 0.0)));
            if hp.max(hq) <= from + 0.02 { continue; }
            let lo = hp.min(hq).max(from);
            if cuts.is_empty() || lo <= from + 0.01 {
                quad(k, [v(d0, from, 0.0), v(d1, from, 0.0), v(d1, hq.max(from), 0.0), v(d0, hp.max(from), 0.0)], Vec3::Z);
            } else {
                pierced(k, d0, d1, from, lo, 0.0, cuts);
                if hp > lo + 0.005 {
                    k.g.tri(k.p(v(d0, lo, 0.0)), k.p(v(d1, lo, 0.0)), k.p(v(d0, hp, 0.0)), k.q * Vec3::Z);
                }
                if hq > lo + 0.005 {
                    k.g.tri(k.p(v(d0, lo, 0.0)), k.p(v(d1, lo, 0.0)), k.p(v(d1, hq, 0.0)), k.q * Vec3::Z);
                }
            }
        }
    }
}

fn is_industrial(bd: &Building) -> bool {
    matches!(bd.purpose.as_deref(), Some("industrial" | "manufacture" | "warehouse" | "storage" | "hangar" | "stable" | "barn" | "farm_auxiliary" | "car_wash" | "service"))
}

fn is_curtain_wall(bd: &Building, fa: &Facade, wall: WallKind) -> bool {
    wall == WallKind::Glass
        || (wall == WallKind::Metal && !matches!(bd.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Shed | BuildingKind::Garage) && !is_industrial(bd) && matches!(fa.era, Era::Postwar | Era::Recent))
}

#[allow(clippy::too_many_arguments)]
fn curtain_wall(k: &mut Kit, e: &Edge, base_y: f32, top_y: f32, bands: &[LevelBand], fa: &Facade, wall_c: Color, wall_kind: WallKind, cuts: &[Cut]) {
    let spandrel = mix(fa.frame, shade(wall_c, 0.55), 0.45);
    let glass_col = mix(candy(44, 54, 64), wall_c, 0.2);
    let mut spandrels: Vec<(f32, f32)> = Vec::new();
    for (r, b) in bands.iter().enumerate() {
        if b.in_roof || b.floor_z >= top_y - 0.4 { continue; }
        if wall_kind == WallKind::Metal {
            let (vy0, vy1) = ((b.floor_z + 0.55).max(base_y), (b.ceiling_z - 0.14).min(top_y - 0.45));
            if vy1 > vy0 + 0.35 {
                k.paint(glass_col, S::Glass, 0.04);
                pierced(k, 0.04, e.len - 0.04, vy0, vy1, 0.008, cuts);
            }
        }
        if r > 0 {
            let (sy0, sy1) = ((b.floor_z - 0.30).max(base_y), (b.floor_z + 0.52).min(top_y));
            if sy1 > sy0 + 0.1 { spandrels.push((sy0, sy1)); }
        }
    }
    if top_y - base_y > 1.2 {
        spandrels.push(((top_y - 0.42).max(base_y), top_y));
    }
    for &(sy0, sy1) in &spandrels {
        k.paint(spandrel, S::Metal, 0.22);
        pierced(k, 0.0, e.len, sy0, sy1, 0.018, cuts);
        k.paint(fa.frame, S::Metal, 0.25);
        for ty in [sy0, sy1] {
            let boxes: Vec<[f32; 4]> = cuts.iter().map(|c| [c.d0, c.d1, c.y0, c.y1]).collect();
            wall_spans(0.0, e.len, ty - 0.03, ty + 0.03, &boxes, |x0, x1, _, _| {
                if x1 - x0 > 0.15 {
                    k.slab(v((x0 + x1) * 0.5, ty, 0.032), v(x1 - x0, 0.065, 0.08));
                }
            });
        }
    }
    k.paint(fa.frame, S::Metal, 0.25);
    let cols = (e.len / 1.65).round().max(2.0) as i32;
    for j in 0..=cols {
        let x = e.len * j as f32 / cols as f32;
        let y0 = cuts.iter().filter(|c| c.d0 - 0.05 < x && c.d1 + 0.05 > x).map(|c| c.y1).fold(base_y.max(0.0), f32::max);
        if top_y - y0 > 0.4 {
            k.slab(v(x, (y0 + top_y) * 0.5, 0.042), v(0.065, top_y - y0, 0.11));
        }
    }
}

fn luma(c: [u8; 3]) -> f32 {
    0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32
}

fn muted_brand(c: [u8; 3]) -> [u8; 3] {
    let avg = (c[0] as f32 + c[1] as f32 + c[2] as f32) / 3.0;
    c.map(|v| (v as f32 * 0.78 + avg * 0.22).round().clamp(0.0, 235.0) as u8)
}

#[allow(clippy::too_many_arguments)]
fn sign_face(c: MapVec2, n: MapVec2, y: f32, w: f32, h: f32, text: &str, bg: [u8; 3], fg: [u8; 3], serif: bool, caps: bool) -> crate::signs::SignFace {
    let right = MapVec2::new(-n.y, n.x);
    let p = |k: f32, dy: f32| to_bevy(MapVec2::new(c.x + right.x * k * w * 0.5, c.y + right.y * k * w * 0.5), y + dy * h * 0.5);
    crate::signs::SignFace { corners: [p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)], normal: Vec3::new(n.x, 0.0, -n.y), text: text.to_string(), bg, fg, serif, caps }
}

fn shop_cut_for(e: &Edge, u: &ShopSlot, max_top: f32, traditional: bool) -> (Cut, f32, f32, f32, f32) {
    let d = e.along(u.centre);
    let w = u.width.min((e.len - 0.16).max(1.8)).max(1.8);
    let max_top = max_top.max(2.4);
    let fascia_h = (if traditional { 0.68f32 } else { 0.78f32 }).min((max_top - 1.95).max(0.45));
    let fascia_y = u.sign_y.min(max_top - fascia_h * 0.5);
    let top_win = (fascia_y - fascia_h * 0.5 - 0.06).max(1.9);
    let d0 = (d - w * 0.5 + 0.16).clamp(0.04, (e.len - 0.44).max(0.04));
    let d1 = (d + w * 0.5 - 0.16).clamp(d0 + 0.4, (e.len - 0.04).max(d0 + 0.4));
    (Cut { d0, d1, y0: 0.0, y1: top_win }, d, w, fascia_y, fascia_h)
}

#[allow(clippy::too_many_arguments)]
fn recessed_shop(l: &mut Layers, e: &Edge, poly: &[MapVec2], u: &ShopSlot, bd: &Building, map: &MapData, h: f32, shop_cap: f32, seed: u32, opens: &[MapVec2]) {
    use StoreCategory as C;
    let traditional = sim::map::era(bd, map) == Era::Historic;
    let (cut, d, w, fascia_y, fascia_h) = shop_cut_for(e, u, shop_cap, traditional);
    let top_win = cut.y1;
    let st = u.store.as_ref();
    let cat = st.map_or(if bd.kind == BuildingKind::Restaurant { C::Restaurant } else { C::Other }, |s| s.category);
    let text = st.map_or(String::new(), |s| {
        if !s.brand.trim().is_empty() { s.brand.trim().to_string() } else if !s.name.trim().is_empty() { s.name.trim().to_string() } else { s.cuisine.clone().unwrap_or_default() }
    });
    let text = if !text.is_empty() { text } else { crate::signs::local_shop_name(bd.kind == BuildingKind::Restaurant, seed).to_string() };
    let (bg, fg, acc_rgb) = match st {
        Some(s) if s.brand_colour.is_some() => {
            let bg = muted_brand(s.brand_colour.expect("checked"));
            let sec = s.secondary_colour.map(muted_brand);
            let fg = sec.filter(|&c| { let (a, b) = (luma(bg) + 12.0, luma(c) + 12.0); a.max(b) / a.min(b) >= 2.8 }).unwrap_or_else(|| crate::signs::ink_for(bg));
            (bg, fg, sec.unwrap_or(fg))
        }
        Some(s) => {
            let key = if s.brand.is_empty() { &s.name } else { &s.brand };
            let (bg, fg, acc) = crate::signs::store_palette(s.category, key);
            (bg, fg, s.secondary_colour.map(muted_brand).unwrap_or(acc))
        }
        None => crate::signs::store_palette(cat, &text),
    };
    let accent = rgb3(acc_rgb);
    let serif = traditional && !matches!(cat, C::Supermarket | C::Pharmacy | C::FastFood | C::Fuel | C::Electronics | C::Department | C::Bank) && st.is_none_or(|s| s.brand_colour.is_none());
    let caps = st.is_some_and(|s| s.brand_colour.is_some()) || !serif;
    let out = MapVec2::new(e.u.y, -e.u.x);
    let face = |l: &mut Layers, dx: f32, o: f32, y: f32, sw: f32, sh: f32| {
        if !text.is_empty() { l.signs.push(sign_face(e.at(d + dx, o), out, y, sw, sh, &text, bg, fg, serif, caps)); }
    };
    if cat == C::Fuel {
        let (cw, cd, cy) = (u.width.clamp(6.0, 12.0), 5.6f32, (u.sign_y + 1.1).max(4.2));
        let off = 2.0 + cd * 0.5;
        {
            let k = &mut e.kit(&mut l.solid);
            k.paint(rgb3(bg), S::Paint, 0.52).slab(v(d, cy, off), v(cw, 0.72, cd))
                .paint(accent, S::Paint, 0.52).slab(v(d, cy - 0.24, off), v(cw + 0.08, 0.16, cd + 0.08));
            for sx in [-1.0f32, 1.0] {
                for sz in [-1.0f32, 1.0] {
                    k.paint(candy(218, 220, 224), S::Paint, 0.52).slab(v(d + sx * (cw * 0.36), (cy - 0.36) * 0.5, off + sz * (cd * 0.32)), v(0.28, cy - 0.36, 0.28));
                }
                k.paint(candy(60, 62, 66), S::Paint, 0.52).slab(v(d + sx * (cw * 0.22), 0.75, off), v(0.75, 1.5, 0.5))
                    .paint(rgb3(bg), S::Paint, 0.52).slab(v(d + sx * (cw * 0.22), 1.55, off), v(0.8, 0.25, 0.55));
            }
        }
        e.kit(&mut l.lit).paint(paint::raw(252, 248, 235), S::Paint, 0.52).slab(v(d, cy - 0.38, off), v(cw - 1.2, 0.04, cd - 1.4));
        face(l, 0.0, off + cd * 0.5 + 0.06, cy + 0.04, cw * 0.75, 0.48);
    }
    if u.anchor {
        let (pw, pd) = (10.0f32.min(u.width * 0.5), 3.0f32);
        {
            let k = &mut e.kit(&mut l.solid);
            k.paint(tone(&look::CONCRETE, 1.08), S::Concrete, 0.0).slab(v(d, (u.sign_y + 0.6) * 0.5, pd * 0.5), v(pw, u.sign_y + 0.6, pd))
                .paint(rgb3(bg), S::Paint, 0.52).slab(v(d, u.sign_y + 0.6, pd * 0.5), v(pw + 0.1, 1.4, pd + 0.1));
            if st.is_some_and(|s| s.secondary_colour.is_some()) {
                k.paint(accent, S::Paint, 0.52).slab(v(d, u.sign_y - 0.14, pd * 0.5), v(pw + 0.16, 0.14, pd + 0.16));
            }
            for c in 0..4 {
                k.paint(tone(&look::ROAD, 0.9), S::Paint, 0.52).slab(v(d + pw * 0.5 + 2.0 + c as f32 * 0.8, 0.5, 2.2), v(0.05, 1.0, 2.4));
            }
        }
        face(l, 0.0, pd + 0.16, u.sign_y + 0.6, pw * 0.92, 1.15);
        let wide = (u.width * 0.8).min(26.0);
        if wide > pw + 4.0 {
            e.kit(&mut l.solid).paint(rgb3(bg), S::Paint, 0.52).slab(v(d, u.sign_y + 2.0, 0.12), v(wide, 1.3, 0.2));
            face(l, 0.0, 0.23, u.sign_y + 2.0, wide * 0.6, 1.05);
        }
        e.kit(&mut l.lit).paint(paint::raw(255, 216, 146), S::Paint, 0.52).slab(v(d, 1.5, pd + 0.02), v(pw * 0.7, 3.0, 0.08));
        for sgn in [-1.0f32, 1.0] {
            let sw = ((u.width - pw) * 0.5 - 1.0).clamp(0.0, 14.0);
            if sw > 1.0 {
                e.kit(&mut l.lit).paint(paint::raw(255, 216, 146), S::Paint, 0.52).slab(v(d + sgn * (pw * 0.5 + 0.5 + sw * 0.5), 1.6, 0.04), v(sw, 2.6, 0.06));
                let m = (sw / 1.5).floor() as i32;
                let k = &mut e.kit(&mut l.solid);
                k.paint(paint::sw(&look::INK), S::Paint, 0.52);
                for j in 1..m {
                    k.slab(v(d + sgn * (pw * 0.5 + 0.5) + sgn * sw * j as f32 / m as f32, 1.6, 0.07), v(0.06, 2.6, 0.05));
                }
            }
        }
        return;
    }
    let frame = if traditional && luma(bg) < 120.0 {
        rgb3(bg)
    } else if traditional {
        pick(&[candy(44, 48, 52), candy(58, 50, 44), candy(38, 52, 46), candy(64, 58, 52)], seed >> 4)
    } else {
        pick(&[candy(46, 50, 54), candy(60, 62, 66), candy(52, 48, 46), candy(72, 70, 66)], seed >> 4)
    };
    let frame_dark = shade(frame, 0.78);
    let (frame_s, frame_v) = if traditional { (S::Paint, 0.45) } else { (S::Metal, 0.25) };
    let depth = if point_in_polygon(e.at(d, -1.05), poly) { 1.0 } else if point_in_polygon(e.at(d, -0.62), poly) { 0.6 } else { 0.32 };
    let (door_w, door_side, riser) = (1.02_f32.min((cut.d1 - cut.d0) * 0.38), if seed >> 7 & 1 == 0 { -1.0f32 } else { 1.0 }, if traditional { 0.52 } else { 0.34 });
    let glass_h = (top_win - riser).max(0.5);
    let door_d = (d + door_side * ((cut.d1 - cut.d0) * 0.5 - door_w * 0.5 - 0.14).max(0.0)).clamp(cut.d0 + door_w * 0.5 + 0.04, cut.d1 - door_w * 0.5 - 0.04);
    let door_lo = door_d - door_w * 0.5;
    let door_hi = door_d + door_w * 0.5;
    let spans = [(cut.d0, door_lo - 0.04), (door_hi + 0.04, cut.d1)];

    {
        let k = &mut e.kit(&mut l.solid);
        let pilaster_h = fascia_y + fascia_h * 0.5;
        k.paint(frame, frame_s, frame_v);
        for x in [d - w * 0.5 + 0.14, d + w * 0.5 - 0.14] {
            k.slab(v(x, pilaster_h * 0.5, 0.06), v(0.28, pilaster_h, 0.14));
            if traditional {
                k.paint(frame_dark, frame_s, frame_v).slab(v(x, fascia_y, 0.16), v(0.32, fascia_h + 0.1, 0.22));
                k.paint(frame, frame_s, frame_v);
            }
        }
        k.paint(rgb3(bg), if traditional { S::Paint } else { S::Metal }, if traditional { 0.48 } else { 0.28 })
            .slab(v(d, fascia_y, 0.1), v(w - 0.04, fascia_h, 0.2))
            .paint(frame_dark, frame_s, frame_v)
            .slab(v(d, fascia_y + fascia_h * 0.5 + 0.055, 0.14), v(w + 0.12, 0.11, 0.32));

        let wall_warm = pick(&[candy(218, 206, 186), candy(208, 198, 182), candy(196, 186, 172)], seed >> 12);
        k.paint(candy(166, 158, 146), S::Tiles, 0.0);
        quad(k, [v(cut.d0, 0.02, 0.0), v(cut.d1, 0.02, 0.0), v(cut.d1, 0.02, -depth), v(cut.d0, 0.02, -depth)], Vec3::Y);
        k.paint(candy(224, 218, 206), S::Render, 0.0);
        quad(k, [v(cut.d0, top_win, 0.0), v(cut.d1, top_win, 0.0), v(cut.d1, top_win, -depth), v(cut.d0, top_win, -depth)], -Vec3::Y);
        k.paint(shade(wall_warm, 0.9), S::Render, 0.0);
        quad(k, [v(cut.d0, 0.0, 0.0), v(cut.d0, top_win, 0.0), v(cut.d0, top_win, -depth), v(cut.d0, 0.0, -depth)], Vec3::X);
        quad(k, [v(cut.d1, 0.0, 0.0), v(cut.d1, top_win, 0.0), v(cut.d1, top_win, -depth), v(cut.d1, 0.0, -depth)], -Vec3::X);
        k.paint(wall_warm, S::Render, 0.0);
        quad(k, [v(cut.d0, 0.0, -depth), v(cut.d1, 0.0, -depth), v(cut.d1, top_win, -depth), v(cut.d0, top_win, -depth)], Vec3::Z);
        k.paint(candy(255, 224, 168), S::Glow, 0.22)
            .slab(v((cut.d0 + cut.d1) * 0.5, top_win - 0.03, -depth * 0.45), v((cut.d1 - cut.d0 - 0.24).max(0.4), 0.035, 0.08));

        let wood = pick(&[OAK, candy(132, 92, 58), candy(174, 138, 96)], seed >> 15);
        for (x0, x1) in spans {
            let (sw, sc) = (x1 - x0, (x0 + x1) * 0.5);
            if sw < 0.35 { continue; }
            k.paint(frame_dark, if traditional { S::Stone } else { frame_s }, if traditional { 0.25 } else { frame_v })
                .slab(v(sc, riser * 0.5, -0.02), v(sw + 0.04, riser, 0.14))
                .paint(frame, frame_s, frame_v)
                .slab(v(sc, riser + 0.025, -0.01), v(sw + 0.06, 0.05, 0.18))
                .slab(v(sc, top_win - 0.035, -0.04), v(sw + 0.04, 0.07, 0.12));
            let bars = (sw / if traditional { 1.25 } else { 2.1 }).round().max(1.0) as i32;
            for j in 0..=bars {
                k.slab(v(x0 + sw * j as f32 / bars as f32, riser + glass_h * 0.5, -0.06), v(0.055, glass_h, 0.075));
            }
            if traditional && glass_h > 1.3 {
                k.slab(v(sc, top_win - 0.42, -0.06), v(sw, 0.055, 0.07));
            }
            if depth >= 0.52 {
                k.paint(shade(wood, 0.92), S::Timber, 0.9)
                    .slab(v(sc, riser - 0.02, -depth * 0.5), v(sw - 0.06, 0.045, depth - 0.14));
                let shelf_w = (sw - 0.22).max(0.28);
                for tier in 0..3 {
                    let sy = riser + 0.34 + tier as f32 * 0.42;
                    if sy > top_win - 0.35 { break; }
                    k.paint(wood, S::Timber, 0.9).slab(v(sc, sy, -depth + 0.18), v(shelf_w, 0.035, 0.26));
                    let items = (shelf_w / 0.34).floor().clamp(1.0, 6.0) as i32;
                    for m in 0..items {
                        let ih = vary(sc + m as f32, sy, seed);
                        let ix = sc + ((m as f32 + 0.5) / items as f32 - 0.5) * (shelf_w - 0.1);
                        let ic = pick(&[accent, candy(194, 174, 148), candy(144, 158, 166), candy(172, 120, 96), candy(116, 134, 114)], ih);
                        let surf = if ih & 1 == 0 { S::Ceramic } else { S::Fabric };
                        let tall = 0.14 + (ih % 5) as f32 * 0.035;
                        k.paint(ic, surf, 0.3).slab(v(ix, sy + 0.018 + tall * 0.5, -depth + 0.18), v(0.16, tall, 0.14));
                    }
                }
                if sw >= 1.0 && depth >= 0.78 {
                    let tw = (sw * 0.55).min(1.1);
                    k.paint(shade(wood, 0.85), S::Timber, 0.1)
                        .slab(v(sc, riser + 0.36, -0.44), v(tw, 0.045, 0.38))
                        .slab(v(sc - tw * 0.42, riser + 0.18, -0.44), v(0.05, 0.34, 0.34))
                        .slab(v(sc + tw * 0.42, riser + 0.18, -0.44), v(0.05, 0.34, 0.34))
                        .paint(mix(accent, candy(228, 222, 210), 0.35), S::Paint, 0.45)
                        .slab(v(sc, riser + 0.50, -0.44), v(tw * 0.55, 0.24, 0.2));
                }
            }
        }

        let door_z = -(depth * 0.45).min(0.45);
        k.paint(frame, frame_s, frame_v)
            .slab(v(door_lo, top_win * 0.5, door_z), v(0.07, top_win, 0.08))
            .slab(v(door_hi, top_win * 0.5, door_z), v(0.07, top_win, 0.08))
            .slab(v(door_d, top_win - 0.04, door_z), v(door_w + 0.08, 0.08, 0.08));
        if !opens.iter().any(|p| p.dist(e.at(door_d, 0.0)) < 1.0) {
            let dh = (top_win - 0.24).clamp(1.75, 2.15);
            k.slab(v(door_d, dh, door_z), v(door_w, 0.06, 0.06))
                .slab(v(door_d, 0.16, door_z), v(door_w - 0.04, 0.32, 0.06))
                .paint(STEEL, S::Chrome, 0.25)
                .slab(v(door_d - door_side * (door_w * 0.34), 1.05, door_z + 0.05), v(0.025, 0.32, 0.04));
        }

        if cat.serves_food() || st.is_some_and(|s| s.outdoor_seating) || (matches!(cat, C::Clothing | C::Books | C::Pharmacy | C::Other) && (seed >> 10 & 1 == 0)) {
            let (aw, y0, y1, reach) = (w - 0.28, top_win + 0.04, top_win - 0.52, 1.45);
            let canvas = if luma(bg) > 170.0 { frame } else { shade(rgb3(bg), 0.88) };
            let stripe_alt = if matches!(cat, C::Bakery | C::Cafe | C::IceCream) && seed >> 11 & 3 == 0 { mix(canvas, candy(238, 232, 218), 0.72) } else { shade(canvas, 0.93) };
            let stripes = (aw / 0.45).round().max(2.0) as i32;
            for j in 0..stripes {
                let (x0, x1) = (d - aw * 0.5 + aw * j as f32 / stripes as f32, d - aw * 0.5 + aw * (j + 1) as f32 / stripes as f32);
                k.paint(if j % 2 == 0 { canvas } else { stripe_alt }, S::Fabric, 0.0);
                let top_q = [v(x0, y0, 0.22), v(x1, y0, 0.22), v(x1, y1, reach), v(x0, y1, reach)];
                quad(k, top_q, Vec3::Y);
                quad(k, top_q, -Vec3::Y);
                k.slab(v((x0 + x1) * 0.5, y1 - 0.11, reach), v(x1 - x0, 0.22, 0.02));
            }
            k.paint(candy(40, 42, 46), S::Metal, 0.3);
            for sg in [-1.0f32, 1.0] {
                k.rod(v(d + sg * (aw * 0.47), y1 - 0.32, 0.08), v(d + sg * (aw * 0.47), y1, reach - 0.06), 0.018);
            }
        }
        if traditional && !text.is_empty() && h >= fascia_y + fascia_h * 0.5 + 1.15 {
            let (bx, by) = (d + door_side * (w * 0.5 - 0.1), (fascia_y + fascia_h * 0.5 + 0.85).min(h - 0.55));
            k.paint(candy(30, 30, 32), S::Metal, 0.3).slab(v(bx, by + 0.42, 0.45), v(0.04, 0.04, 0.9))
                .paint(rgb3(bg), S::Paint, 0.45).slab(v(bx, by, 0.55), v(0.06, 0.62, 0.78));
            for sg in [-1.0f32, 1.0] {
                l.signs.push(sign_face(e.at(bx + sg * 0.035, 0.55), MapVec2::new(e.u.x * sg, e.u.y * sg), by, 0.74, 0.54, &text, bg, fg, serif, caps));
            }
        }
        if st.is_some_and(|s| s.outdoor_seating) && w >= 4.0 {
            let count = ((w - 2.0) / 2.2).floor().clamp(1.0, 3.0) as i32;
            for j in 0..count {
                let dx = if count == 1 { 1.6 * door_side } else { -w * 0.35 + w * 0.7 * j as f32 / (count - 1) as f32 };
                if dx.abs() < 1.1 { continue; }
                let x = d + dx;
                k.paint(candy(54, 52, 50), S::Metal, 0.3).slab(v(x, 0.38, 2.05), v(0.08, 0.76, 0.08))
                    .paint(candy(214, 198, 174), S::Timber, 0.9).slab(v(x, 0.78, 2.05), v(0.85, 0.06, 0.85))
                    .paint(candy(68, 62, 58), S::Timber, 0.1).slab(v(x - 0.62, 0.24, 2.05), v(0.38, 0.48, 0.38)).slab(v(x + 0.62, 0.24, 2.05), v(0.38, 0.48, 0.38))
                    .paint(candy(80, 78, 76), S::Metal, 0.25).slab(v(x, 1.55, 2.05), v(0.05, 1.5, 0.05))
                    .paint(rgb3(bg), S::Fabric, 0.0).slab(v(x, 2.28, 2.05), v(1.5, 0.14, 1.5));
            }
        }
        if st.is_some_and(|s| s.drive_through) {
            let x = d + door_side * (w * 0.5 - 1.2).max(1.4);
            k.paint(rgb3(bg), S::Metal, 0.28).slab(v(x, top_win + 0.18, 1.45), v(2.6, 0.22, 2.7))
                .paint(accent, S::Paint, 0.45).slab(v(x, top_win + 0.05, 1.45), v(2.64, 0.08, 2.74))
                .paint(candy(44, 46, 50), S::Metal, 0.3).slab(v(x + door_side * 1.6, 1.15, 2.2), v(0.18, 1.7, 1.3));
        }
    }

    {
        let kg = &mut e.kit(&mut l.glass);
        kg.g.colour(Color::srgba(0.66, 0.78, 0.84, 0.24));
        for (x0, x1) in spans {
            if x1 - x0 < 0.35 { continue; }
            quad(kg, [v(x0, riser + 0.04, -0.09), v(x1, riser + 0.04, -0.09), v(x1, top_win - 0.04, -0.09), v(x0, top_win - 0.04, -0.09)], Vec3::Z);
        }
        let door_z = -(depth * 0.45).min(0.45);
        if !opens.iter().any(|p| p.dist(e.at(door_d, 0.0)) < 1.0) {
            quad(kg, [v(door_lo + 0.05, 0.32, door_z), v(door_hi - 0.05, 0.32, door_z), v(door_hi - 0.05, top_win - 0.06, door_z), v(door_lo + 0.05, top_win - 0.06, door_z)], Vec3::Z);
        }
    }

    {
        let kl = &mut e.kit(&mut l.lit);
        kl.g.colour(paint::raw(252, 218, 152));
        quad(kl, [v(cut.d0 + 0.12, top_win - 0.04, -depth * 0.45), v(cut.d1 - 0.12, top_win - 0.04, -depth * 0.45), v(cut.d1 - 0.12, top_win - 0.04, -depth * 0.62), v(cut.d0 + 0.12, top_win - 0.04, -depth * 0.62)], -Vec3::Y);
        kl.g.colour(paint::raw(242, 206, 146));
        quad(kl, [v(cut.d0 + 0.15, top_win - 0.38, -depth + 0.015), v(cut.d1 - 0.15, top_win - 0.38, -depth + 0.015), v(cut.d1 - 0.15, top_win - 0.12, -depth + 0.015), v(cut.d0 + 0.15, top_win - 0.12, -depth + 0.015)], Vec3::Z);
        if st.is_some_and(|s| s.drive_through) {
            let x = d + door_side * (w * 0.5 - 1.2).max(1.4);
            kl.g.colour(paint::raw(245, 240, 215));
            kl.slab(v(x + door_side * 1.5, 1.25, 2.2), v(0.04, 1.2, 1.05));
        }
    }

    face(l, 0.0, 0.21, fascia_y, w - 0.5, fascia_h - 0.12);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BalconyKind {
    Juliet,
    IronSlab,
    GlassConcrete,
    Timber,
}

#[derive(Clone, Copy)]
struct BalconySpec {
    d_lo: f32,
    d_hi: f32,
    floor_y: f32,
    depth: f32,
    row: i32,
    kind: BalconyKind,
}

fn balcony_kind(era: Era, wall: WallKind, seed: u32) -> BalconyKind {
    if wall == WallKind::Wood {
        return BalconyKind::Timber;
    }
    match era {
        Era::Historic if matches!(wall, WallKind::Brick | WallKind::Stone | WallKind::Plaster) => {
            if seed % 3 == 0 { BalconyKind::Juliet } else { BalconyKind::IronSlab }
        }
        Era::Historic => BalconyKind::IronSlab,
        Era::Interwar if matches!(wall, WallKind::Brick | WallKind::Stone | WallKind::Plaster) => {
            if seed % 4 == 0 { BalconyKind::Juliet } else { BalconyKind::IronSlab }
        }
        _ => BalconyKind::GlassConcrete,
    }
}

fn edge_balconies(e: &Edge, bd: &Building, map: &MapData, bands: &[LevelBand], h: f32, fa: &Facade, seed: u32) -> Vec<BalconySpec> {
    if bands.len() < 2 || e.len < 3.2 {
        return Vec::new();
    }
    let fallback = balcony_kind(fa.era, bd.wall, seed >> 5);
    let mut out = Vec::new();
    let (a, b) = (e.a, e.at(e.len, 0.0));
    let upper_rows = || bands.iter().enumerate().skip(1).filter(|(_, band)| !band.in_roof && band.floor_z + 1.1 <= h + 0.15);
    for y in map.yard_objects.iter().filter(|y| y.kind == YardKind::Balcony && y.outline.len() >= 3) {
        let c = centroid(&y.outline);
        if dist_seg(c, a, b) > 1.65 { continue; }
        let d = e.along(c);
        let out_d = (c.x - a.x) * e.u.y - (c.y - a.y) * e.u.x;
        if d > 0.5 && d < e.len - 0.5 && out_d > 0.05 && out_d < 1.8 {
            let (_, _, len, wid) = yard_axes(&y.outline);
            let kind = match y.surface {
                None => BalconyKind::Juliet,
                Some(sim::map::StreetSurface::PavingStones) => BalconyKind::IronSlab,
                Some(sim::map::StreetSurface::Concrete) => BalconyKind::GlassConcrete,
                Some(sim::map::StreetSurface::Wood) => BalconyKind::Timber,
                _ => fallback,
            };
            let half = (len.min(e.len - 0.6) * 0.5).min(d - 0.3).min(e.len - 0.3 - d).max(0.6);
            if let Some((r, _)) = upper_rows().min_by(|(_, b1), (_, b2)| (b1.floor_z - y.height_m).abs().total_cmp(&(b2.floor_z - y.height_m).abs())) {
                out.push(BalconySpec { d_lo: d - half, d_hi: d + half, floor_y: y.height_m, depth: wid.clamp(0.32, 1.35), row: r as i32, kind });
            }
        }
    }
    out
}

fn balcony(l: &mut Layers, e: &Edge, b: &BalconySpec, wall_c: Color, frame: Color, seed: u32) {
    let (mid, len, y, dep, rail_h) = ((b.d_lo + b.d_hi) * 0.5, b.d_hi - b.d_lo, b.floor_y, b.depth, 1.0_f32);
    let iron = candy(30, 32, 36);
    match b.kind {
        BalconyKind::Juliet => {
            let k = &mut e.kit(&mut l.solid);
            k.paint(candy(186, 180, 170), S::Stone, 0.25)
                .slab(v(mid, y - 0.055, dep * 0.5), v(len + 0.14, 0.11, dep + 0.04));
            for sg in [-1.0f32, 1.0] {
                k.slab(v(mid + sg * (len * 0.36), y - 0.19, dep * 0.36), v(0.12, 0.18, dep * 0.72));
            }
            k.paint(iron, S::Metal, 0.35);
            let rz = dep - 0.03;
            let posts = ((len / 0.12).floor() as i32).clamp(6, 22);
            for i in 0..=posts {
                let x = b.d_lo + len * i as f32 / posts as f32;
                k.slab(v(x, y + rail_h * 0.5, rz), v(0.018, rail_h, 0.018));
            }
            k.slab(v(mid, y + rail_h, rz), v(len + 0.04, 0.038, 0.038))
                .slab(v(mid, y + rail_h - 0.14, rz), v(len, 0.024, 0.022))
                .slab(v(mid, y + 0.06, rz), v(len, 0.024, 0.022));
            let rings = ((len / 0.26).floor() as i32).clamp(2, 10);
            for i in 0..rings {
                let x = b.d_lo + len * (i as f32 + 0.5) / rings as f32;
                k.ring(v(x, y + rail_h - 0.07, rz), 0.055, 0.009, Vec3::Z);
            }
            for sx in [b.d_lo, b.d_hi] {
                k.slab(v(sx, y + rail_h, rz * 0.5), v(0.026, 0.034, rz))
                    .slab(v(sx, y + 0.06, rz * 0.5), v(0.022, 0.024, rz));
            }
        }
        BalconyKind::IronSlab => {
            let k = &mut e.kit(&mut l.solid);
            let stone = mix(candy(184, 178, 168), wall_c, 0.2);
            k.paint(stone, S::Stone, 0.25)
                .slab(v(mid, y - 0.08, dep * 0.5), v(len + 0.08, 0.16, dep + 0.04))
                .paint(shade(stone, 0.88), S::Stone, 0.25)
                .slab(v(mid, y - 0.19, dep * 0.44), v(len, 0.07, dep * 0.88));
            let corbels = ((len / 1.1).round() as i32).clamp(2, 6);
            for i in 0..corbels {
                let x = b.d_lo + 0.28 + (len - 0.56) * i as f32 / (corbels - 1).max(1) as f32;
                k.slab(v(x, y - 0.34, dep * 0.34), v(0.14, 0.24, dep * 0.66))
                    .slab(v(x, y - 0.50, dep * 0.18), v(0.12, 0.14, dep * 0.36));
            }
            k.paint(iron, S::Metal, 0.35);
            let rz = dep - 0.04;
            let bars = ((len / 0.13).floor() as i32).clamp(8, 42);
            for i in 0..=bars {
                let x = b.d_lo + 0.04 + (len - 0.08) * i as f32 / bars as f32;
                k.slab(v(x, y + rail_h * 0.5, rz), v(0.018, rail_h, 0.018));
            }
            let side_n = ((dep / 0.14).floor() as i32).clamp(3, 8);
            for sx in [b.d_lo + 0.04, b.d_hi - 0.04] {
                for j in 0..=side_n {
                    let z = rz * j as f32 / side_n as f32;
                    k.slab(v(sx, y + rail_h * 0.5, z), v(0.018, rail_h, 0.018));
                }
                k.slab(v(sx, y + rail_h, rz * 0.5), v(0.042, 0.042, rz))
                    .slab(v(sx, y + 0.07, rz * 0.5), v(0.026, 0.026, rz))
                    .slab(v(sx, y + rail_h * 0.5, rz), v(0.044, rail_h, 0.044));
            }
            k.slab(v(mid, y + rail_h, rz), v(len, 0.045, 0.045))
                .slab(v(mid, y + rail_h - 0.14, rz), v(len - 0.04, 0.026, 0.026))
                .slab(v(mid, y + 0.07, rz), v(len - 0.04, 0.026, 0.026));
            let rings = ((len / 0.28).floor() as i32).clamp(3, 18);
            for i in 0..rings {
                let x = b.d_lo + 0.08 + (len - 0.16) * (i as f32 + 0.5) / rings as f32;
                k.ring(v(x, y + rail_h - 0.07, rz), 0.055, 0.009, Vec3::Z);
            }
        }
        BalconyKind::GlassConcrete => {
            let rz = dep - 0.05;
            {
                let k = &mut e.kit(&mut l.solid);
                let deck = mix(candy(182, 180, 176), wall_c, 0.18);
                k.paint(deck, S::Concrete, 0.0)
                    .slab(v(mid, y - 0.1, dep * 0.5), v(len, 0.2, dep))
                    .paint(shade(deck, 0.84), S::Concrete, 0.0)
                    .slab(v(mid, y - 0.18, dep - 0.03), v(len, 0.04, 0.06))
                    .paint(frame, S::Metal, 0.25)
                    .slab(v(mid, y + rail_h + 0.03, rz), v(len, 0.042, 0.055))
                    .slab(v(mid, y + 0.05, rz), v(len, 0.05, 0.05));
                let posts = ((len / 1.25).ceil() as i32).clamp(2, 6);
                for i in 0..=posts {
                    let x = b.d_lo + 0.04 + (len - 0.08) * i as f32 / posts as f32;
                    k.slab(v(x, y + (rail_h + 0.03) * 0.5, rz), v(0.042, rail_h + 0.03, 0.048));
                }
                for sx in [b.d_lo + 0.04, b.d_hi - 0.04] {
                    k.slab(v(sx, y + rail_h + 0.03, rz * 0.5), v(0.042, 0.042, rz))
                        .slab(v(sx, y + 0.05, rz * 0.5), v(0.045, 0.05, rz));
                }
            }
            let frosted = seed >> 13 & 1 == 0;
            let tint = if frosted { Color::srgba(0.80, 0.87, 0.90, 0.44) } else { Color::srgba(0.64, 0.78, 0.84, 0.26) };
            let kg = &mut e.kit(&mut l.glass);
            kg.g.colour(tint);
            quad(kg, [v(b.d_lo + 0.05, y + 0.07, rz), v(b.d_hi - 0.05, y + 0.07, rz), v(b.d_hi - 0.05, y + rail_h, rz), v(b.d_lo + 0.05, y + rail_h, rz)], Vec3::Z);
            for (sx, n) in [(b.d_lo + 0.04, -Vec3::X), (b.d_hi - 0.04, Vec3::X)] {
                quad(kg, [v(sx, y + 0.07, 0.02), v(sx, y + 0.07, rz), v(sx, y + rail_h, rz), v(sx, y + rail_h, 0.02)], n);
            }
        }
        BalconyKind::Timber => {
            let k = &mut e.kit(&mut l.solid);
            let wood = pick(&[shade(OAK, 0.85), candy(118, 82, 52), candy(144, 106, 70)], seed >> 14);
            k.paint(shade(wood, 0.82), S::Timber, 0.1);
            let joists = ((len / 0.65).round() as i32).clamp(3, 9);
            for i in 0..joists {
                let x = b.d_lo + 0.1 + (len - 0.2) * i as f32 / (joists - 1).max(1) as f32;
                k.slab(v(x, y - 0.12, dep * 0.52), v(0.08, 0.14, dep + 0.08));
                if i == 0 || i == joists - 1 || i == joists / 2 {
                    k.rod(v(x, y - 0.58, 0.02), v(x, y - 0.14, dep * 0.76), 0.045);
                }
            }
            k.paint(wood, S::Timber, 0.9)
                .slab(v(mid, y - 0.025, dep * 0.5), v(len + 0.06, 0.05, dep + 0.04));
            let rz = dep - 0.045;
            k.paint(shade(wood, 0.9), S::Timber, 0.1);
            let posts = ((len / 1.3).ceil() as i32).clamp(2, 6);
            for i in 0..=posts {
                let x = b.d_lo + 0.05 + (len - 0.1) * i as f32 / posts as f32;
                k.slab(v(x, y + rail_h * 0.5, rz), v(0.085, rail_h, 0.085));
            }
            k.paint(wood, S::Timber, 0.9)
                .slab(v(mid, y + rail_h, rz), v(len + 0.08, 0.065, 0.095))
                .slab(v(mid, y + 0.12, rz), v(len, 0.055, 0.055));
            let slats = ((len / 0.14).floor() as i32).clamp(8, 34);
            for i in 0..=slats {
                let x = b.d_lo + 0.06 + (len - 0.12) * i as f32 / slats as f32;
                k.paint(shade(wood, 0.92 + 0.06 * (i % 3) as f32), S::Timber, 0.1)
                    .slab(v(x, y + 0.54, rz), v(0.08, rail_h - 0.16, 0.026));
            }
            let side_s = ((dep / 0.15).floor() as i32).clamp(3, 8);
            for sx in [b.d_lo + 0.05, b.d_hi - 0.05] {
                k.paint(wood, S::Timber, 0.9)
                    .slab(v(sx, y + rail_h, rz * 0.5), v(0.09, 0.065, rz))
                    .slab(v(sx, y + 0.12, rz * 0.5), v(0.055, 0.055, rz));
                for j in 1..side_s {
                    let z = rz * j as f32 / side_s as f32;
                    k.paint(shade(wood, 0.92 + 0.06 * (j % 3) as f32), S::Timber, 0.1)
                        .slab(v(sx, y + 0.54, z), v(0.026, rail_h - 0.16, 0.08));
                }
            }
        }
    }
}

fn plinth_skin(wall: Skin, wall_c: Color) -> Skin {
    if matches!(wall.1, S::Weatherboard | S::Boards | S::Metal) {
        (candy(150, 146, 138), S::Concrete, 0.0)
    } else if wall.1 == S::Render {
        (shade(wall_c, 0.72), S::Render, 0.0)
    } else {
        (shade(wall_c, 0.85), wall.1, wall.2)
    }
}

fn edge_plinth(k: &mut Kit, e: &Edge, wall: Skin, wall_c: Color, y_lo: f32, foot: f32, cuts: &[Cut]) {
    paint_as(k, plinth_skin(wall, wall_c));
    let from = k.g.mark();
    pierced(k, -0.03, e.len + 0.03, y_lo, foot, 0.03, cuts);
    k.g.tint_from(from, |_| 0.8);
    quad(k, [v(-0.03, foot, 0.03), v(e.len + 0.03, foot, 0.03), v(e.len + 0.03, foot, 0.0), v(-0.03, foot, 0.0)], Vec3::Y);
}

fn weatherboard_trim(k: &mut Kit, e: &Edge, y0: f32, y1: f32, trim: Color) {
    k.paint(trim, S::Paint, 0.5)
        .slab(v(0.05, (y1 + y0) * 0.5, 0.01), v(0.12, y1 - y0, 0.03))
        .slab(v(e.len - 0.05, (y1 + y0) * 0.5, 0.01), v(0.12, y1 - y0, 0.03))
        .slab(v(e.len * 0.5, y1 - 0.12, 0.01), v(e.len, 0.22, 0.026));
}

fn flat_parapet(g: &mut Geo, poly: &[MapVec2], h: f32, wall: Skin, roof_c: Color) {
    let (inner, outer, top) = (outset(poly, -0.16), outset(poly, PARAPET_OUT), h + PARAPET_RISE);
    g.paint(roof_c, S::Membrane, 0.0).polygon(poly, h);
    g.paint(wall.0, wall.1, wall.2).walls(&outer, h - 0.02, top);
    g.paint(shade(wall.0, 0.9), wall.1, wall.2).walls(&inner.iter().rev().copied().collect::<Vec<_>>(), h, top);
    g.paint(candy(196, 194, 186), S::Concrete, 0.0);
    for i in 0..poly.len() {
        let e = Edge::of(poly, i);
        e.kit(g).boxed(v(e.len * 0.5, top + 0.02, -0.06), v(e.len + 0.14, 0.06, 0.3));
    }
}

fn synthetic_wins(wins: &mut Vec<Win>, e: &Edge, bd: &Building, fa: &Facade, bands: &[LevelBand], street_facing: bool, include_in_roof: bool) {
    let commercial = matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::Other | BuildingKind::School);
    let bay_w = if commercial {
        if street_facing { (fa.bay_w * 1.45).max(3.6) } else { (fa.bay_w * 2.25).max(5.2) }
    } else if street_facing {
        (fa.bay_w * 1.25).max(3.1)
    } else {
        (fa.bay_w * 1.65).max(4.1)
    };
    let cols = (e.len / bay_w).floor().max(1.0) as i32;
    let cols = if !street_facing && e.len < 5.2 { 1 } else { cols };
    for (r, band) in bands.iter().enumerate() {
        if band.in_roof && !include_in_roof { continue; }
        let clear = (band.ceiling_z - band.floor_z).max(1.6);
        let wh = if band.in_roof { fa.win_h.min(1.1) } else { fa.win_h.min((clear - 0.55).max(0.7)) };
        let ww = if band.in_roof { fa.win_w.min(0.95) } else { fa.win_w.min(e.len * 0.55) };
        let sill = band.floor_z + ((clear - wh) * 0.55).clamp(0.42, 1.15);
        for k in 0..cols {
            if band.in_roof && (2 * k + 1 - cols).abs() > 1 { continue; }
            wins.push(Win { d: e.len * (k as f32 + 0.5) / cols as f32, y: sill + wh * 0.5, w: ww, h: wh, row: r as i32, id: None, raised: 0.0, storefront: false, french: false });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn part_shell(l: &mut Layers, pools: &mut Geo, glazed: &mut BTreeSet<(usize, usize)>, bd: &Building, idx: usize, map: &MapData, part: &sim::map::BuildingPart, pi: usize, base: f32, main_wall_c: Color, main_roof_c: Color, home_flag: bool) {
    let poly = &part.outline;
    let p_seed = building_seed(centroid(poly), idx.wrapping_mul(31).wrapping_add(pi + 7));
    let p_wall_kind = part.wall.unwrap_or(bd.wall);
    let p_wall_c = part.wall_colour.map(|rgb| paint::wall_rgb(rgb, p_wall_kind)).unwrap_or_else(|| {
        if p_wall_kind == bd.wall {
            main_wall_c
        } else if home_flag {
            paint::facade(p_wall_kind, p_seed >> 14, unit(p_seed >> 3))
        } else {
            paint::commercial(p_wall_kind, p_seed >> 14, unit(p_seed >> 3))
        }
    });
    let mut part_bd = Building {
        kind: bd.kind,
        footprint: poly.clone(),
        height: if part.base_m > 0.2 { (part.top_m - part.base_m).max(1.0) } else { part.top_m },
        wall: p_wall_kind,
        wall_colour: part.wall_colour.or(bd.wall_colour),
        roof: part.roof,
        storeys: part.storeys,
        year: bd.year,
        style: bd.style,
        purpose: bd.purpose.clone(),
        ..Default::default()
    };
    let (wall_s, bond) = vernacular::wall(p_wall_kind, p_seed);
    let wall: Skin = (p_wall_c, wall_s, bond);
    let fa = vernacular::facade(&part_bd, map, p_wall_c, p_seed >> 2);
    let trim = if p_wall_kind == WallKind::Wood && p_seed >> 9 & 3 == 0 { fa.frame } else { candy(228, 226, 218) };
    let cased = matches!(wall.1, S::Weatherboard | S::Render | S::Boards) && fa.lintel.is_none();
    let shutter = pick(&[candy(58, 80, 62), candy(50, 60, 74), candy(104, 52, 42), candy(40, 42, 44)], p_seed >> 24);
    let p_sloped = sim::map::pitched_outline(poly, &part.roof, 0.0, part.top_m, None).is_some();
    let p_roof_c = match part.roof.colour {
        Some(rgb) => paint::photo_roof(rgb),
        None if part.roof.material != bd.roof.material && p_sloped => paint::roof_for(part.roof.material, p_seed >> 20, unit(p_seed >> 5)),
        None => main_roof_c,
    };
    let curtain = is_curtain_wall(&part_bd, &fa, p_wall_kind);
    let shift = if part.base_m > 0.2 { part.base_m } else { 0.0 };
    let bands: Vec<LevelBand> = part_bd.level_plan().storeys.iter().map(|b| LevelBand { floor_z: b.floor_z + shift, ceiling_z: b.ceiling_z + shift, in_roof: b.in_roof }).filter(|b| b.floor_z < part.top_m - 0.8).collect();
    let storeys = bands.len().max(1) as i32;
    let it = map.interior_of(idx);
    let mut gable_cuts: Vec<Vec<Cut>> = vec![Vec::new(); poly.len()];

    for i in 0..poly.len() {
        let e = Edge::of(poly, i);
        let (a, b_end) = (e.a, e.at(e.len, 0.0));
        let street_facing = map.roads.iter().chain(&map.alleys).any(|w| dist_to_way(e.at(e.len * 0.5, 6.0), w) < w.width * 0.5 + 8.0);
        let party = map.buildings.iter().enumerate().any(|(bi, o)| bi != idx && (point_in_polygon(e.at(e.len * 0.5, 1.0), &o.footprint) || dist_to_boundary(&o.footprint, e.at(e.len * 0.5, 0.4)) < 1.6));
        let mut wins: Vec<Win> = Vec::new();
        if e.len >= 2.4 && !party {
            if let Some(it) = it {
                for (wi, w) in it.windows.iter().enumerate().filter(|(_, w)| dist_seg(w.a, a, b_end) <= 0.05 && dist_seg(w.b, a, b_end) <= 0.05) {
                    let row = it.levels.iter().take(w.level as usize + 1).filter(|lv| lv.kind == sim::map::LevelKind::Storey).count().saturating_sub(1) as i32;
                    let floor_z = it.levels.get(w.level as usize).map_or(base, |lv| lv.floor_z);
                    wins.push(Win { d: e.along(lerp2(w.a, w.b, 0.5)), y: (w.top_z + w.sill_z) * 0.5 - base, w: w.a.dist(w.b), h: w.top_z - w.sill_z, row, id: Some(wi), raised: crate::indoor::ajar(it, w).map_or(0.0, |p| p.headroom_m), storefront: w.is_storefront(floor_z), french: false });
                }
            }
            if wins.is_empty() && !(curtain && p_wall_kind == WallKind::Glass) {
                synthetic_wins(&mut wins, &e, &part_bd, &fa, &bands, street_facing, false);
            }
            wins.retain(|w| {
                let p_out = e.at(w.d, 0.35);
                let inside_main = w.y < bd.height - 0.15 && point_in_polygon(p_out, &bd.footprint);
                let inside_other_part = bd.parts.iter().enumerate().any(|(oj, op)| oj != pi && w.y >= op.base_m && w.y <= op.top_m - 0.1 && point_in_polygon(p_out, &op.outline));
                w.y - w.h * 0.5 >= part.base_m + 0.25
                    && w.y + w.h * 0.5 <= part.top_m - 0.22
                    && w.d - w.w * 0.5 > 0.08
                    && w.d + w.w * 0.5 < e.len - 0.08
                    && !inside_main
                    && !inside_other_part
                    && !map.buildings.iter().enumerate().any(|(bi, o)| bi != idx && o.base_m + o.height > base + w.y && point_in_polygon(p_out, &o.footprint))
            });
        }
        let cuts: Vec<Cut> = wins.iter().filter(|w| w.y + w.h * 0.5 < part.top_m).map(Win::cut).collect();
        gable_cuts[i] = wins.iter().filter(|w| w.y + w.h * 0.5 >= part.top_m).map(Win::cut).collect();
        {
            let k = &mut e.kit(&mut l.solid);
            paint_as(k, wall);
            soiled(k, 0.0, e.len, if part.base_m <= 0.2 { -0.1 } else { part.base_m }, part.top_m, &cuts);
            if part.base_m <= 0.2 { edge_plinth(k, &e, wall, p_wall_c, -1.6, 0.32, &cuts); }
            if wall.1 == S::Weatherboard { weatherboard_trim(k, &e, if part.base_m <= 0.2 { 0.32 } else { part.base_m }, part.top_m, trim); }
            if curtain {
                curtain_wall(k, &e, part.base_m, part.top_m, &bands, &fa, p_wall_c, p_wall_kind, &cuts);
            } else {
                if let Some(band_c) = fa.string_course {
                    k.paint(band_c, S::Concrete, 0.0);
                    for y in bands.iter().skip(1).filter(|b| !b.in_roof).map(|b| b.floor_z).filter(|y| *y < part.top_m - 0.5 && *y > part.base_m + 2.2 && !cuts.iter().any(|c| c.y0 < *y + 0.18 && c.y1 > *y - 0.18)) {
                        k.slab(v(e.len * 0.5, y, 0.03), v(e.len + 0.08, 0.16, 0.08));
                    }
                }
                if let Some(q) = fa.quoins {
                    if part.base_m <= 0.2 && storeys >= 2 { corners(k, e.len, part.top_m - 0.1, q); }
                }
                if !p_sloped {
                    if let Some(c) = fa.cornice {
                        k.paint(c, S::Concrete, 0.0).extrude(&[(0.0, part.top_m - 0.45), (0.06, part.top_m - 0.45), (0.1, part.top_m - 0.25), (0.24, part.top_m - 0.16), (0.28, part.top_m), (0.0, part.top_m)], -0.1, e.len + 0.1);
                    }
                }
            }
        }
        for w in &wins {
            glazed.extend(w.id.map(|wi| (idx, wi)));
            let p = e.at(w.d, 0.0);
            window(l, pools, &e, w, &Look { fa: &fa, wall, trim, cased, shutter, seed: p_seed }, vary(p.x, p.y + w.y, 31 + idx as u32));
        }
    }
    let g = &mut l.solid;
    if let Some(r) = sim::map::pitched_outline(poly, &part.roof, 0.0, part.top_m, None) {
        let over = outset(poly, sim::map::ROOF_OVERHANG);
        let faces: Vec<Vec<Vec3>> = r.faces().into_iter().map(|f| crate::indoor::clip_convex(&over, &f)).filter(|f| f.len() > 2).map(|f| f.iter().map(|p| to_bevy(*p, r.height_at(*p))).collect()).collect();
        let pcover = (p_roof_c, vernacular::pitched_roof(&part_bd), 0.0);
        roof(g, &faces, pcover, trim, true, 0.0);
        g.paint(wall.0, wall.1, wall.2);
        part_bd.height = part.top_m;
        upper_walls(g, &part_bd, &gable_cuts);
    } else if part.top_m - part.base_m >= 1.2 {
        flat_parapet(g, poly, part.top_m, wall, p_roof_c);
    } else {
        g.paint(p_roof_c, S::Membrane, 0.0).polygon(poly, part.top_m);
    }
}

pub fn building(l: &mut Layers, pools: &mut Geo, glazed: &mut BTreeSet<(usize, usize)>, bd: &Building, idx: usize, map: &MapData) {
    let (roads, poly) = (&map.roads[..], &bd.footprint);
    let seed = building_seed(centroid(poly), idx);
    if bd.kind == BuildingKind::Greenhouse && bd.roof_faces.is_empty() {
        return greenhouse(l, poly, bd.height + bd.roof.rise_m);
    }
    let (wall_c, roof_c, sloped) = building_paint(bd, idx);
    let (home, outbuilding, h) = (home(bd), bd.kind == BuildingKind::Garage || bd.kind == BuildingKind::Shed && bd.height < 4.0, bd.height);
    let (wall_s, bond) = vernacular::wall(bd.wall, seed);
    let wall: Skin = if bd.kind == BuildingKind::Shed && bd.wall == WallKind::Wood { (shade(wall_c, 0.95), S::Boards, 0.4) } else { (wall_c, wall_s, bond) };
    let fa = vernacular::facade(bd, map, wall_c, seed >> 2);
    let trim = if bd.wall == WallKind::Wood && seed >> 9 & 3 == 0 { fa.frame } else { candy(228, 226, 218) };
    let cased = matches!(wall.1, S::Weatherboard | S::Render | S::Boards) && fa.lintel.is_none();
    let shutter = pick(&[candy(58, 80, 62), candy(50, 60, 74), candy(104, 52, 42), candy(40, 42, 44)], seed >> 24);
    let (base, door_at, units, fronts, n) = (map.buildings[idx].base_m, door_of(bd, roads), shop_slots(map, idx), front_of(map, idx), poly.len());
    let it = map.interior_of(idx);
    let passages: Vec<&Passage> = it.map_or(Vec::new(), |it| it.passages.iter().filter(|p| p.kind == PassageKind::OpenDoor && !outbuilding).collect());
    let plan = bd.level_plan();
    let (opens, storeys) = (passages.iter().map(|p| p.a).collect::<Vec<_>>(), plan.storey_count() as i32);
    let curtain = !outbuilding && is_curtain_wall(bd, &fa, bd.wall);
    let front = outbuilding.then(|| if bd.kind == BuildingKind::Garage { door_at.map_or(0, |d| d.edge) } else {
        let long = (0..n).map(|i| Edge::of(poly, i).len).fold(0.0, f32::max);
        let far = |i: usize| { let e = Edge::of(poly, i); let q = e.at(e.len * 0.5, 0.2); roads.iter().map(|w| dist_to_way(q, w)).fold(f32::MAX, f32::min) };
        (0..n).filter(|&i| Edge::of(poly, i).len > long * 0.9).min_by(|&i, &j| far(i).total_cmp(&far(j))).unwrap_or(0)
    });
    let sv = sim::map::shed_void(bd);
    if sv > 0.0 && poly.len() >= 3 {
        let mid = centroid(poly);
        l.solid.paint(candy(132, 128, 122), S::Concrete, 0.0);
        for &pt in poly {
            let d = mid - pt;
            let len = d.x.hypot(d.y).max(1e-3);
            let pier = MapVec2::new(pt.x + d.x / len * 0.18, pt.y + d.y / len * 0.18);
            l.solid.cuboid(to_bevy(pier, (sv - 0.15) * 0.5), Vec3::new(0.24, sv + 0.15, 0.24), 0.0);
        }
        l.solid.paint(shade(wall_c, 0.55), S::Timber, 0.9);
        l.solid.prism(poly, sv, sv + 0.08);
    }

    let mut gable_cuts: Vec<Vec<Cut>> = vec![Vec::new(); n];

    for i in 0..n {
        let e = Edge::of(poly, i);
        let (a, b) = (e.a, e.at(e.len, 0.0));
        let (h, is_door) = (wall_top(bd, a, b), !outbuilding && door_at.is_some_and(|d| d.edge == i));
        let (door_s, face) = (door_at.filter(|_| is_door).map_or(e.len * 0.5, |d| e.along(d.at)), fronts.iter().find(|f| f.edge == i));
        let garage = face.and_then(|f| f.garage).filter(|_| !outbuilding);
        let street_facing = is_door || face.is_some() || map.roads.iter().chain(&map.alleys).any(|w| dist_to_way(e.at(e.len * 0.5, 6.0), w) < w.width * 0.5 + 8.0);
        let party = map.buildings.iter().enumerate().any(|(bi, o)| bi != idx && (point_in_polygon(e.at(e.len * 0.5, 1.2), &o.footprint) || dist_to_boundary(&o.footprint, e.at(e.len * 0.5, 0.5)) < 1.8));
        let ajar: Vec<Cut> = passages.iter().filter(|p| (0..n).min_by(|&x, &y| dist_seg(p.a, poly[x], poly[(x + 1) % n]).total_cmp(&dist_seg(p.a, poly[y], poly[(y + 1) % n]))) == Some(i)).map(|p| {
            let (d, low) = (e.along(p.a), p.bottom_z - base);
            Cut { d0: d - DOORWAY_HALF, d1: d + DOORWAY_HALF, y0: low, y1: (low + 2.0).min(h - 0.05) }
        }).collect();
        let flipped = sim::map::signed_area(poly) < 0.0;
        let backs: Vec<f32> = it.filter(|_| home).into_iter().flat_map(|it| &it.passages)
            .filter(|p| p.kind == PassageKind::DoorGap && dist_seg(p.a, a, b) < 0.05 && door_at.is_none_or(|d| d.at.dist(p.a) > 1.2))
            .map(|p| e.along(p.a))
            .chain(bd.secondary_entrances.iter().filter(|&&(se, _)| se as usize == i).map(|&(_, t)| (if flipped { 1.0 - t } else { t }) * e.len))
            .filter(|d| *d > 0.6 && *d < e.len - 0.6 && garage.is_none_or(|(g0, g1)| *d < g0 - 0.6 || *d > g1 + 0.6)).collect();
        let edge_units: Vec<(usize, &ShopSlot)> = if outbuilding || e.len < 2.4 { Vec::new() } else { units.iter().enumerate().filter(|(_, u)| u.edge == i).collect() };
        let traditional_shop = fa.era == Era::Historic;
        let shop_cap = plan.storeys.get(1).filter(|b| !b.in_roof).map_or(h - 0.14, |b| (b.floor_z - 0.08).min(h - 0.14));
        let shop_cuts: Vec<Cut> = edge_units.iter().filter(|(_, u)| !u.anchor).map(|(_, u)| shop_cut_for(&e, u, shop_cap, traditional_shop).0).collect();
        let plinth_shop_cuts: Vec<Cut> = edge_units.iter().map(|(_, u)| { let d = e.along(u.centre); Cut { d0: d - u.width * 0.5 - 0.1, d1: d + u.width * 0.5 + 0.1, y0: -0.5, y1: u.sign_y + 0.65 } }).collect();
        let balconies = if outbuilding || curtain || party { Vec::new() } else { edge_balconies(&e, bd, map, &plan.storeys, h, &fa, seed.rotate_left(i as u32 * 7)) };
        let mut wins: Vec<Win> = Vec::new();
        if e.len >= 2.4 && !outbuilding {
            if let Some(it) = it {
                for (wi, w) in it.windows.iter().enumerate().filter(|(_, w)| dist_seg(w.a, a, b) <= 0.05 && dist_seg(w.b, a, b) <= 0.05) {
                    let row = it.levels.iter().take(w.level as usize + 1).filter(|lv| lv.kind == sim::map::LevelKind::Storey).count().saturating_sub(1) as i32;
                    let floor_z = it.levels.get(w.level as usize).map_or(base, |lv| lv.floor_z);
                    wins.push(Win { d: e.along(lerp2(w.a, w.b, 0.5)), y: (w.top_z + w.sill_z) * 0.5 - base, w: w.a.dist(w.b), h: w.top_z - w.sill_z, row, id: Some(wi), raised: crate::indoor::ajar(it, w).map_or(0.0, |p| p.headroom_m), storefront: w.is_storefront(floor_z), french: false });
                }
            } else if !party && !(curtain && bd.wall == WallKind::Glass) {
                let skip_blank_side = !street_facing && e.len < 5.0 && seed.rotate_left(i as u32 * 3) % 3 == 0;
                if !skip_blank_side {
                    synthetic_wins(&mut wins, &e, bd, &fa, &plan.storeys, street_facing, true);
                    if home && plan.attic.is_some() && !plan.storeys.iter().any(|s| s.in_roof) {
                        let cols = (e.len / (fa.bay_w * 1.25).max(3.1)).floor().max(1.0) as i32;
                        wins.extend((0..cols).filter(|k| (2 * k + 1 - cols).abs() <= 1).map(|k| Win { d: e.len * (k as f32 + 0.5) / cols as f32, y: h + 0.9, w: fa.win_w.min(0.95), h: fa.win_h.min(1.1), row: storeys, id: None, raised: 0.0, storefront: false, french: false }));
                    }
                }
            }
            for bal in &balconies {
                let d_mid = (bal.d_lo + bal.d_hi) * 0.5;
                let band_ceil = plan.storeys.get(bal.row as usize).map_or(bal.floor_y + fa.storey_h - 0.25, |b| b.ceiling_z);
                let y0 = bal.floor_y + 0.04;
                let y1 = (bal.floor_y + 2.12).min(h - 0.18).min(band_ceil - 0.12);
                if y1 - y0 < 1.55 { continue; }
                let max_fw = ((bal.d_hi - bal.d_lo) - 0.34).clamp(1.15, if bal.kind == BalconyKind::GlassConcrete { 2.05 } else { 1.65 });
                let mut matched = false;
                for w in &mut wins {
                    if w.row == bal.row && w.d >= bal.d_lo + 0.2 && w.d <= bal.d_hi - 0.2 && !w.storefront {
                        w.y = (y0 + y1) * 0.5;
                        w.h = y1 - y0;
                        w.w = w.w.clamp(1.2, max_fw);
                        w.french = true;
                        matched = true;
                    }
                }
                if !matched {
                    let span = bal.d_hi - bal.d_lo;
                    let doors = if span >= 4.5 { (span / 2.6).floor().clamp(2.0, 3.0) as i32 } else { 1 };
                    for j in 0..doors {
                        let dd = if doors == 1 { d_mid } else { bal.d_lo + span * (j as f32 + 0.5) / doors as f32 };
                        wins.retain(|w| !(w.row == bal.row && (w.d - dd).abs() < max_fw * 0.5 + w.w * 0.5 + 0.15));
                        wins.push(Win { d: dd, y: (y0 + y1) * 0.5, w: max_fw, h: y1 - y0, row: bal.row, id: None, raised: 0.0, storefront: false, french: true });
                    }
                }
            }
            wins.retain(|w| {
                let in_roof = w.y + w.h * 0.5 > h - 0.1 || plan.storeys.get(w.row as usize).is_some_and(|b| b.in_roof) || w.row >= storeys;
                let limit = if in_roof || !bd.roof_faces.is_empty() { [-0.5, 0.0, 0.5].into_iter().map(|s| roof_height(bd, e.at(w.d + w.w * s, -0.02))).fold(f32::INFINITY, f32::min) } else { h };
                w.y + w.h * 0.5 <= limit - 0.22
                    && !(is_door && w.row == 0 && (w.d - door_s).abs() < w.w * 0.5 + 0.7)
                    && !(w.row == 0 && garage.is_some_and(|(g0, g1)| w.d > g0 - 0.7 && w.d < g1 + 0.7))
                    && !(w.y < 4.2 && edge_units.iter().any(|(_, u)| (w.d - e.along(u.centre)).abs() < u.width * 0.5 + 0.35))
                    && w.d - w.w * 0.5 > 0.02 && w.d + w.w * 0.5 < e.len - 0.02
                    && !map.buildings.iter().enumerate().any(|(bi, o)| bi != idx && o.base_m + o.height > base + w.y && point_in_polygon(e.at(w.d, 0.3), &o.footprint))
            });
        }
        let cuts: Vec<Cut> = wins.iter().filter(|w| w.y + w.h * 0.5 < h).map(Win::cut).chain(ajar.iter().copied()).collect();
        let wall_cuts: Vec<Cut> = cuts.iter().copied().chain(shop_cuts.iter().copied()).collect();
        gable_cuts[i] = wins.iter().filter(|w| w.y + w.h * 0.5 >= h).map(Win::cut).collect();
        {
            let k = &mut e.kit(&mut l.solid);
            paint_as(k, wall);
            soiled(k, 0.0, e.len, if sv > 0.0 { sv } else { -0.1 }, h, &wall_cuts);
            let foot = if sv > 0.0 { sv + 0.10 } else if outbuilding { 0.12 } else { 0.32 };
            let high: Vec<Cut> = wall_cuts.iter().copied().chain(plinth_shop_cuts.iter().copied()).chain(garage.map(|(g0, g1)| Cut { d0: g0, d1: g1, y0: 0.0, y1: 2.2 })).chain(is_door.then_some(Cut { d0: door_s - 0.5, d1: door_s + 0.5, y0: 0.0, y1: 2.1 })).chain(backs.iter().map(|d| Cut { d0: d - 0.5, d1: d + 0.5, y0: 0.0, y1: 2.1 })).collect();
            edge_plinth(k, &e, wall, wall_c, if sv > 0.0 { sv } else { -1.6 }, foot, &high);
            if wall.1 == S::Weatherboard && (!outbuilding || bd.kind == BuildingKind::Garage) {
                weatherboard_trim(k, &e, foot, h, trim);
            }
        }
        if front == Some(i) { outbuilding_front(l, bd, &e, trim, wall_c, seed); }
        if outbuilding || e.len < 2.4 { continue; }
        if let Some((g0, g1)) = garage { garage_door(&mut e.kit(&mut l.solid), g0, g1, trim, seed); }
        {
            let k = &mut e.kit(&mut l.solid);
            let rustic_cuts: Vec<Cut> = wall_cuts.iter().chain(&plinth_shop_cuts).copied().collect();
            if curtain {
                let cw_cuts: Vec<Cut> = plinth_shop_cuts.iter().copied().chain(ajar.iter().copied()).chain(garage.map(|(g0, g1)| Cut { d0: g0, d1: g1, y0: 0.0, y1: 2.4 })).collect();
                curtain_wall(k, &e, 0.0, h, &plan.storeys, &fa, wall_c, bd.wall, &cw_cuts);
            } else {
                if let Some(band_c) = fa.string_course {
                    k.paint(band_c, S::Concrete, 0.0);
                    for row in plan.storeys.iter().skip(1).filter(|b| !b.in_roof).map(|b| b.floor_z).filter(|y| *y < h - 0.5 && *y > 2.2 && !rustic_cuts.iter().any(|c| c.y0 < *y + 0.18 && c.y1 > *y - 0.18)) {
                        k.slab(v(e.len * 0.5, row, 0.03), v(e.len + 0.08, 0.16, 0.08));
                    }
                }
                if fa.rustic && h > 4.0 && plinth_shop_cuts.is_empty() {
                    let skin = (shade(wall.0, 0.95), wall.1, wall.2);
                    for j in 0..(fa.storey_h / 0.44) as i32 {
                        let y = 0.34 + j as f32 * 0.44;
                        paint_as(k, skin);
                        pierced(k, 0.0, e.len, y, y + 0.4, 0.035, &rustic_cuts);
                        quad(k, [v(0.0, y + 0.4, 0.035), v(e.len, y + 0.4, 0.035), v(e.len, y + 0.4, 0.0), v(0.0, y + 0.4, 0.0)], Vec3::Y);
                        k.paint(shade(skin.0, 0.6), wall.1, wall.2);
                        pierced(k, 0.0, e.len, y + 0.4, y + 0.44, 0.006, &rustic_cuts);
                    }
                }
                if let Some(q) = fa.quoins { corners(k, e.len, h - 0.1, q); }
                eaves(k, &e, bd, &fa, trim);
                if let (Some(c), true) = (fa.cornice, pitched_roof(bd).is_none() && bd.roof_faces.is_empty()) {
                    k.paint(c, S::Concrete, 0.0).extrude(&[(0.0, h - 0.5), (0.06, h - 0.5), (0.1, h - 0.28), (0.24, h - 0.2), (0.3, h - 0.12), (0.3, h), (0.0, h)], -0.15, e.len + 0.15);
                    let m = (e.len / 0.5) as i32;
                    for j in 0..m { k.slab(v(e.len * (j as f32 + 0.5) / m as f32, h - 0.26, 0.1), v(0.12, 0.14, 0.2)); }
                }
            }
            for c in &ajar {
                let (tall, mid) = (c.y1 - c.y0, (c.y0 + c.y1) * 0.5);
                k.paint(trim, S::Paint, 0.5);
                reveal(k, c, 0.02, -OUTER_WALL_M);
                k.slab(v(c.d0 - 0.05, mid, 0.012), v(0.1, tall, 0.04)).slab(v(c.d1 + 0.05, mid, 0.012), v(0.1, tall, 0.04))
                    .slab(v((c.d0 + c.d1) * 0.5, c.y1 + 0.06, 0.014), v(c.d1 - c.d0 + 0.2, 0.12, 0.044))
                    .paint(front_door(bd, idx), S::Paint, 0.35).turned(v(c.d0 + 0.05, mid, -OUTER_WALL_M * 0.5 - 0.1), v(0.045, tall, 0.5), Quat::from_rotation_y(0.26))
                    .paint(candy(16, 16, 18), S::Render, 0.0);
                quad(k, [v(c.d0, c.y0, -OUTER_WALL_M), v(c.d1, c.y0, -OUTER_WALL_M), v(c.d1, c.y1, -OUTER_WALL_M), v(c.d0, c.y1, -OUTER_WALL_M)], Vec3::Z);
            }
        }
        for w in &wins {
            glazed.extend(w.id.map(|wi| (idx, wi)));
            let p = e.at(w.d, 0.0);
            window(l, pools, &e, w, &Look { fa: &fa, wall, trim, cased, shutter, seed }, vary(p.x, p.y + w.y, 31 + idx as u32));
        }
        for bal in &balconies {
            balcony(l, &e, bal, wall_c, fa.frame, seed.wrapping_add(i as u32 * 97 + bal.row as u32 * 13));
        }
        for &(k_idx, u) in &edge_units {
            recessed_shop(l, &e, poly, u, bd, map, h, shop_cap, seed.wrapping_add(k_idx as u32 * 7919), &opens);
        }
        for &d in &backs {
            let k = &mut e.kit(&mut l.solid);
            door(k, d, trim, trim, seed.rotate_left(7));
            stoop(k, &e, bd, map, d);
        }
        if is_door {
            let edge_shop = !edge_units.is_empty();
            let k = &mut e.kit(&mut l.solid);
            if !edge_shop && !ajar.iter().any(|c| (c.d0 + DOORWAY_HALF - door_s).abs() < 1.0) {
                door(k, door_s, front_door(bd, idx), trim, seed);
                if face.is_none_or(|f| f.porch.is_none()) {
                    entrance(k, door_s, &fa, trim, (roof_c, vernacular::pitched_roof(bd), 0.0), h.min(fa.storey_h + 0.3));
                }
            }
            stoop(k, &e, bd, map, door_s);
            if !edge_shop {
                k.paint(candy(86, 70, 54), S::Carpet, 0.0).slab(v(door_s, STEP_TOP + 0.006, STEP_OUT), v(0.7, 0.014, 0.42));
                lantern(l, &e, door_s + 0.85);
                if bd.units > 1 && !cuts.iter().any(|c| c.y0 < 1.6 && c.y1 > 1.1 && c.d0 < door_s - 0.6 && c.d1 > door_s - 1.5) {
                    letterboxes(&mut e.kit(&mut l.solid), door_s - 1.05, bd.units);
                }
            }
            pool_disc(pools, to_bevy(e.at(door_s + 0.95, 1.2), 0.072), 2.6, (255, 190, 100), 0.5);
        }
        if let Some(d) = face.and_then(|f| f.unit) { condenser(&mut e.kit(&mut l.solid), d); }
        if home && h >= 2.4 {
            let taken: Vec<Cut> = wall_cuts.iter().copied().chain(garage.map(|(g0, g1)| Cut { d0: g0, d1: g1, y0: 0.0, y1: 2.2 })).chain(is_door.then_some(Cut { d0: door_s - 1.0, d1: door_s + 1.0, y0: 0.0, y1: 2.4 })).collect();
            fittings(l, &e, &taken, bd, map, seed.rotate_left(i as u32 * 5), is_door);
        }
        if is_door || map.roads.iter().chain(&map.alleys).chain(&map.paths).any(|w| w.width > 2.5 && dist_to_way(e.at(e.len * 0.5, 9.0), w) < w.width * 0.5 + 4.0) {
            extras(l, pools, glazed, &Extra { e: &e, front: face, look: Look { fa: &fa, wall, trim, cased, shutter, seed }, roof: (roof_c, vernacular::pitched_roof(bd), 0.0), it, idx, base });
        }
    }
    let (g, cover): (&mut Geo, Skin) = (&mut l.solid, (roof_c, if sloped { vernacular::pitched_roof(bd) } else { S::Membrane }, 0.0));
    if !bd.roof_faces.is_empty() {
        let (faces, drops): (Vec<_>, Vec<_>) = bd.roof_faces.iter().chain(&bd.roof_completion).partition(|f| f.plane().is_some());
        let placed = |f: &area::RoofFace| -> Vec<Vec3> { f.vertices.iter().map(|p| to_bevy(MapVec2::new(p[0], p[1]), p[2])).collect() };
        roof(g, &faces.into_iter().map(placed).collect::<Vec<_>>(), cover, trim, sloped, if sloped { 0.28 } else { 0.0 });
        g.paint(wall.0, wall.1, wall.2);
        for d in drops.into_iter().map(placed).filter(|d| d.len() == 4) {
            let n = (d[1] - d[0]).cross(Vec3::Y).normalize_or(Vec3::X);
            g.quad(d[0], d[1], d[2], d[3], n);
            g.quad(d[3], d[2], d[1], d[0], -n);
        }
        upper_walls(g, bd, &gable_cuts);
    } else if let Some(r) = pitched_roof(bd) {
        let (over, rect) = (outset(poly, sim::map::ROOF_OVERHANG), is_rectangle(poly) && bd.roof.shape == RoofShape::Auto);
        let faces: Vec<Vec<Vec3>> = r.faces().into_iter().map(|f| if rect { f } else { crate::indoor::clip_convex(&over, &f) }).filter(|f| f.len() > 2).map(|f| f.iter().map(|p| to_bevy(*p, r.height_at(*p))).collect()).collect();
        roof(g, &faces, cover, trim, true, 0.0);
        g.paint(shade(trim, 0.88), S::Boards, 0.0);
        for [a, b, c] in triangulate(&over) { g.tri(to_bevy(a, r.eave - 0.1), to_bevy(b, r.eave - 0.1), to_bevy(c, r.eave - 0.1), Vec3::NEG_Y); }
        g.paint(wall.0, wall.1, wall.2);
        upper_walls(g, bd, &gable_cuts);
    } else {
        flat_parapet(g, poly, h, wall, roof_c);
    }
    if bd.solar { panels(g, &solar_faces(bd)); }
    for hole in bd.holes.iter().filter(|h| h.len() >= 3) {
        g.paint(shade(wall.0, 0.88), wall.1, wall.2).walls(&hole.iter().rev().copied().collect::<Vec<_>>(), -0.1, h);
    }
    for (pi, part) in bd.parts.iter().enumerate().filter(|(_, p)| p.outline.len() >= 3 && p.top_m > p.base_m + 0.1) {
        part_shell(l, pools, glazed, bd, idx, map, part, pi, base, wall_c, roof_c, home);
    }
    let brick = if wall.1 == S::Brick { shade(wall_c, 0.92) } else { candy(150, 92, 76) };
    for p in &roof_pieces(bd, idx) { piece(&mut l.solid, p, brick); }
}

fn outbuilding_front(l: &mut Layers, bd: &Building, e: &Edge, trim: Color, wall: Color, seed: u32) {
    let (h, k) = (bd.height, &mut e.kit(&mut l.solid));
    if bd.kind == BuildingKind::Garage && e.len >= 2.6 && h >= 2.2 {
        let w = if e.len >= 5.6 { 4.9 } else { (e.len - 0.4).min(2.7) };
        return garage_door(k, e.len * 0.5 - w * 0.5, e.len * 0.5 + w * 0.5, trim, seed);
    }
    let (w, dh, d) = ((e.len * 0.5).clamp(0.8, 1.5), 1.85_f32.min(h - 0.12), e.len * if e.len > 2.6 { 0.36 } else { 0.5 });
    let leaves = if w > 1.1 { 2 } else { 1 };
    k.paint(trim, S::Paint, 0.5)
        .slab(v(d - (w * 0.5 + 0.045), dh * 0.5 + 0.05, 0.018), v(0.09, dh + 0.06, 0.04))
        .slab(v(d + w * 0.5 + 0.045, dh * 0.5 + 0.05, 0.018), v(0.09, dh + 0.06, 0.04))
        .slab(v(d, dh + 0.11, 0.018), v(w + 0.18, 0.1, 0.04));
    for j in 0..leaves {
        let (lw, x) = (w / leaves as f32 - 0.012, d + (j as f32 - (leaves - 1) as f32 * 0.5) * w / leaves as f32);
        let m = (lw / 0.12).round().max(3.0) as i32;
        for b in 0..m {
            k.paint(shade(wall, 0.84 + 0.06 * (b % 3) as f32), S::Timber, 0.1)
                .slab(v(x + ((b as f32 + 0.5) / m as f32 - 0.5) * lw, dh * 0.5 + 0.05, 0.014), v(lw / m as f32 - 0.006, dh, 0.025));
        }
        let rise = dh - 0.5;
        k.paint(trim, S::Paint, 0.5).slab(v(x, 0.25, 0.034), v(lw, 0.1, 0.02)).slab(v(x, dh - 0.15, 0.034), v(lw, 0.1, 0.02))
            .slope(v(x, dh * 0.5 + 0.05, 0.034), v(lw.hypot(rise) * 0.95, 0.09, 0.018), Quat::from_rotation_z(rise.atan2(lw) * if j == 0 { 1.0 } else { -1.0 }))
            .paint(candy(24, 25, 26), S::Paint, 0.45);
        for y in [0.25, dh - 0.15] {
            k.slab(v(x + (if j == 0 { -1.0 } else { 1.0 }) * lw * 0.3, y, 0.046), v(lw * 0.38, 0.03, 0.006));
        }
    }
    k.rod(v(d + 0.07, dh * 0.5, 0.03), v(d + 0.07, dh * 0.5 + 0.12, 0.05), 0.012);
    if e.len > 2.6 {
        let c = Cut { d0: e.len * 0.74 - 0.3, d1: e.len * 0.74 + 0.3, y0: (h * 0.6).min(1.5) - 0.26, y1: (h * 0.6).min(1.5) + 0.26 };
        glazing(k, &c, 0.012, 5);
        k.paint(trim, S::Paint, 0.5);
        for (x, y, w, t) in [(0.0, 0.29, 0.72, 0.07), (0.0, -0.29, 0.76, 0.08), (-0.33, 0.0, 0.07, 0.52), (0.33, 0.0, 0.07, 0.52), (0.0, 0.0, 0.025, 0.52), (0.0, 0.0, 0.6, 0.025)] {
            k.slab(v(e.len * 0.74 + x, (c.y0 + c.y1) * 0.5 + y, 0.018), v(w, t, 0.035));
        }
    }
}

struct Extra<'a> {
    e: &'a Edge,
    look: Look<'a>,
    front: Option<&'a Front>,
    roof: Skin,
    it: Option<&'a sim::map::Interior>,
    idx: usize,
    base: f32,
}

fn extras(l: &mut Layers, pools: &mut Geo, glazed: &mut BTreeSet<(usize, usize)>, f: &Extra) {
    let (e, fa, trim) = (f.e, f.look.fa, f.look.trim);
    if let Some((c0, len, door, top)) = f.front.and_then(|f| f.porch) {
        crate::yard::porch(&mut Kit::new(&mut l.solid, to_bevy(e.at(c0, PORCH_DEEP * 0.5), 0.0), e.yaw), &crate::yard::Porch { len, wid: PORCH_DEEP, deck: PORCH_FLOOR, top, door: door - c0, trim, roof: f.roof });
    }
    if let Some((d, top)) = f.front.and_then(|f| f.bay) {
        bay(l, pools, &BAY.map(|(x, o)| e.at(d + x, o)), top, fa.bay_storeys as i32, fa.storey_h, &f.look, f.roof);
    }
    if let Some(front) = f.front {
        let (a, b_end) = (e.a, e.at(e.len, 0.0));
        for &(d, t0, t1, y0, ty) in &front.dormers {
            if let Some(it) = f.it {
                let backed = it.windows.iter().enumerate().find(|(_, w)| {
                    let mid = lerp2(w.a, w.b, 0.5);
                    let wy = (w.sill_z + w.top_z) * 0.5 - f.base;
                    (e.along(mid) - d).abs() < 1.6 && wy >= y0 - 0.45 && wy <= ty + 0.45 && dist_seg(mid, a, b_end) <= t1 + 0.6
                });
                let Some((wi, _)) = backed else { continue };
                glazed.insert((f.idx, wi));
            }
            let k = &mut e.kit(&mut l.solid);
            let c = Cut { d0: d - 0.5, d1: d + 0.5, y0: y0 + 0.28, y1: ty - 0.1 };
            paint_as(k, f.look.wall);
            pierced(k, d - 0.8, d + 0.8, y0 - 0.15, ty, -t0, &[c]);
            for s in [-0.8f32, 0.8] {
                quad(k, [v(d + s, y0 - 0.2, -t0), v(d + s, ty, -t0), v(d + s, ty, -t1), v(d + s, y0 - 0.2, -t1)], Vec3::X * s);
            }
            quad(k, [v(d - 0.8, ty, -t0), v(d + 0.8, ty, -t0), v(d, ty + 0.5, -t0), v(d, ty + 0.5, -t0)], Vec3::Z);
            paint_as(k, f.look.wall);
            reveal(k, &c, -t0, -t0 - 0.14);
            glazing(k, &c, -t0 - 0.13, f.look.seed >> 5);
            k.paint(fa.frame, S::Paint, 0.5);
            for (x, y, w, t) in [(0.0, c.y1 + 0.04, 1.2, 0.09), (0.0, c.y0 - 0.03, 1.24, 0.07), (-0.54, (c.y0 + c.y1) * 0.5, 0.09, c.y1 - c.y0), (0.54, (c.y0 + c.y1) * 0.5, 0.09, c.y1 - c.y0)] {
                k.slab(v(d + x, y, -t0 + 0.01), v(w, t, 0.05));
            }
            let (pc, pr) = fa.panes;
            for q in 1..pc { k.slab(v(c.d0 + (c.d1 - c.d0) * q as f32 / pc as f32, (c.y0 + c.y1) * 0.5, -t0 - 0.11), v(0.026, c.y1 - c.y0, 0.035)); }
            for q in 1..pr { k.slab(v(d, c.y0 + (c.y1 - c.y0) * q as f32 / pr as f32, -t0 - 0.11), v(c.d1 - c.d0, 0.035, 0.035)); }
            for s in [-1.0f32, 1.0] {
                let run = [v(d, ty + 0.54, -t0 + 0.2), v(d, ty + 0.54, -t1), v(d + s * 0.98, ty - 0.08, -t1), v(d + s * 0.98, ty - 0.08, -t0 + 0.2)];
                paint_as(k, f.roof);
                quad(k, run, v(s * 0.5, 1.0, 0.0));
                k.paint(trim, S::Paint, 0.5);
                quad(k, run.map(|p| p - Vec3::Y * 0.05), v(-s * 0.5, -1.0, 0.0));
                k.g.beam(k.p(v(d, ty + 0.5, -t0 + 0.2)), k.p(v(d + s * 0.98, ty - 0.12, -t0 + 0.2)), 0.04, 0.12);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn bay_window(l: &mut Layers, pools: &mut Geo, poly: &[MapVec2], top: f32, storeys: i32, trim: Color, roof: Color, frame: Color, seed: u32) {
    let fa = Facade { storey_h: top / storeys as f32, sill0: 0.7, win_h: (top / storeys as f32 - 1.2).max(0.8), reveal: 0.13, ..Facade::plain(frame) };
    bay(l, pools, poly, top, storeys, fa.storey_h, &Look { fa: &fa, wall: (trim, S::Render, 0.0), trim: frame, cased: true, shutter: trim, seed }, (roof, S::Membrane, 0.0));
}

#[allow(clippy::too_many_arguments)]
fn bay(l: &mut Layers, pools: &mut Geo, shape: &[MapVec2], top: f32, storeys: i32, storey_h: f32, look: &Look, roof: Skin) {
    let (flip, mid) = (signed_area(shape) < 0.0, centroid(shape));
    for i in 0..shape.len() - 1 {
        let pair = if flip { [shape[i + 1], shape[i]] } else { [shape[i], shape[i + 1]] };
        let mut e = Edge::of(&[pair[0], pair[1], mid], 0);
        if e.at(e.len * 0.5, 0.1).dist(mid) < e.at(e.len * 0.5, -0.1).dist(mid) {
            e = Edge::of(&[pair[1], pair[0], mid], 0);
        }
        let wins: Vec<Win> = (0..storeys).map(|r| Win { d: e.len * 0.5, y: r as f32 * storey_h + look.fa.sill0 + look.fa.win_h * 0.5, w: (e.len - 0.26).max(0.3), h: look.fa.win_h, row: r, id: None, raised: 0.0, storefront: false, french: false }).filter(|w| e.len > 0.6 && w.y + w.h * 0.5 < top - 0.1).collect();
        let cuts: Vec<Cut> = wins.iter().map(Win::cut).collect();
        let k = &mut e.kit(&mut l.solid);
        paint_as(k, look.wall);
        pierced(k, 0.0, e.len, -0.3, top, 0.0, &cuts);
        k.paint(look.trim, S::Paint, 0.5).slab(v(e.len * 0.5, top + 0.06, 0.04), v(e.len + 0.16, 0.18, 0.12))
            .slab(v(0.03, top * 0.5, 0.01), v(0.08, top, 0.03)).slab(v(e.len - 0.03, top * 0.5, 0.01), v(0.08, top, 0.03));
        for (j, w) in wins.iter().enumerate() {
            window(l, pools, &e, w, &Look { cased: false, ..*look }, look.seed.rotate_left((i * 5 + j * 3) as u32));
        }
    }
    let (up, g, back, outer) = (top + 0.15, &mut l.solid, lerp2(shape[0], shape[shape.len() - 1], 0.5), outset(shape, 0.12));
    g.paint(roof.0, roof.1, roof.2);
    for i in 0..shape.len() - 1 {
        g.tri(to_bevy(outer[i], up), to_bevy(outer[i + 1], up), to_bevy(back, up + 0.4), Vec3::Y);
    }
    g.paint(look.trim, S::Paint, 0.5).polygon(&outer, up - 0.02);
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{test_map, BuildingPart, Interior, Level, LevelKind, Roof, Way, Window};

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<MapVec2> {
        vec![MapVec2::new(x0, y0), MapVec2::new(x1, y0), MapVec2::new(x1, y1), MapVec2::new(x0, y1)]
    }

    #[test]
    fn building_storefront_curtain_parts_balconies_and_no_plain_surface() {
        let mut map = test_map();
        map.roads.push(Way::new(vec![MapVec2::new(0.0, 4.0), MapVec2::new(60.0, 4.0)], 7.0));

        let mut shop = Building::new(BuildingKind::Shop, rect(10.0, 10.0, 22.0, 20.0), 4.0);
        shop.wall = WallKind::Brick;
        shop.year = Some(1910);
        shop.roof.shape = RoofShape::Flat;
        let shop_i = map.buildings.len();
        map.buildings.push(shop.clone());

        let mut tower = Building::new(BuildingKind::Other, rect(28.0, 10.0, 42.0, 22.0), 12.0);
        tower.wall = WallKind::Glass;
        tower.year = Some(2016);
        tower.storeys = 4.0;
        tower.roof.shape = RoofShape::Flat;
        tower.parts.push(BuildingPart {
            outline: rect(30.0, 12.0, 40.0, 20.0),
            storeys: 2.0,
            base_m: 12.0,
            top_m: 18.0,
            roof: Roof { shape: RoofShape::Flat, ..Default::default() },
            wall: Some(WallKind::Metal),
            wall_colour: Some([110, 120, 130]),
        });
        let tower_i = map.buildings.len();
        map.buildings.push(tower.clone());

        let mut apt = Building::new(BuildingKind::Apartments, rect(46.0, 10.0, 58.0, 20.0), 12.0);
        apt.wall = WallKind::Concrete;
        apt.year = Some(2012);
        apt.storeys = 4.0;
        apt.roof.shape = RoofShape::Flat;
        let apt_i = map.buildings.len();
        map.buildings.push(apt.clone());

        let mut house = Building::new(BuildingKind::House, rect(10.0, 28.0, 20.0, 36.0), 3.4);
        house.wall = WallKind::Brick;
        house.storeys = 1.0;
        house.roof = Roof { shape: RoofShape::Gabled, rise_m: 2.8, ..Default::default() };
        let house_i = map.buildings.len();
        map.buildings.push(house.clone());
        map.interiors.push(Interior {
            building: house_i as u32,
            levels: vec![Level { kind: LevelKind::Storey, floor_z: 0.14, ceiling_z: 2.9 }],
            rooms: Vec::new(),
            walls: Vec::new(),
            passages: Vec::new(),
            furniture: Vec::new(),
            stashes: Vec::new(),
            windows: vec![Window { level: 0, a: MapVec2::new(13.0, 28.0), b: MapVec2::new(14.2, 28.0), sill_z: 1.0, top_z: 2.4 }],
        });

        let mut shop_layers = Layers::default();
        let (mut pools, mut glazed) = (Geo::default(), BTreeSet::new());
        building(&mut shop_layers, &mut pools, &mut glazed, &shop, shop_i, &map);
        assert!(!shop_layers.glass.is_empty());
        assert!(!shop_layers.lit.is_empty());
        assert!(!shop_layers.signs.is_empty());
        assert!(shop_layers.solid.faces().all(|(_, _, s)| s as u8 != S::Plain as u8));

        let mut tower_layers = Layers::default();
        building(&mut tower_layers, &mut pools, &mut glazed, &tower, tower_i, &map);
        assert!(tower_layers.solid.triangles() > 40);
        assert!(tower_layers.solid.faces().all(|(_, _, s)| s as u8 != S::Plain as u8));

        let mut apt_layers = Layers::default();
        building(&mut apt_layers, &mut pools, &mut glazed, &apt, apt_i, &map);
        assert!(apt_layers.solid.faces().all(|(_, _, s)| s as u8 != S::Plain as u8));

        let mut house_layers = Layers::default();
        building(&mut house_layers, &mut pools, &mut glazed, &house, house_i, &map);
        assert!(glazed.contains(&(house_i, 0)));
        let gable_glass = house_layers.solid.faces().filter(|(pts, _, s)| *s as u8 == S::Glass as u8 && pts[0].y > house.height).count();
        assert_eq!(gable_glass, 0);
        assert!(house_layers.solid.faces().all(|(_, _, s)| s as u8 != S::Plain as u8));

        let e = Edge::of(&apt.footprint, 0);
        for kind in [BalconyKind::Juliet, BalconyKind::IronSlab, BalconyKind::GlassConcrete, BalconyKind::Timber] {
            let mut bl = Layers::default();
            let spec = BalconySpec { d_lo: 2.0, d_hi: 5.0, floor_y: 3.1, depth: 1.0, row: 1, kind };
            balcony(&mut bl, &e, &spec, candy(180, 175, 168), candy(52, 54, 58), 11);
            assert!(bl.solid.triangles() > 0);
            if kind == BalconyKind::GlassConcrete {
                assert!(!bl.glass.is_empty());
            }
            assert!(bl.solid.faces().all(|(_, _, s)| s as u8 != S::Plain as u8));
        }
    }
}
