//! Turns any `MapData` into merged static geometry: the whole neighbourhood is a handful of
//! vertex-coloured meshes (four layers per 100 m chunk), not thousands of entities. A 600 m map
//! therefore costs on the order of a hundred draw calls. Pure data in, pure data out (no ECS),
//! so it is unit-tested without a window.

use std::collections::BTreeMap;

use bevy::prelude::*;
use sim::map::{AreaKind, Building, BuildingKind, MapData, PropKind, Vec2 as MapVec2, Way};

use crate::geom::{rgb, signed_area, to_bevy, Geo};

/// Side of a culling chunk in metres.
pub const CHUNK: f32 = 100.0;

/// What a layer is drawn with (see `scene.rs`).
#[derive(Default)]
pub struct Layers {
    /// Opaque, lit, vertex-coloured: walls, roofs, kerbs, fences, props. Casts shadows.
    pub solid: Geo,
    /// Flat ground cover (lawns, roads, paths, road markings): receives shadows, casts none.
    pub flat: Geo,
    /// Lit windows, porch lights, shop signs: bright at night, plain glass by day.
    pub lit: Geo,
    /// Lamp bulbs.
    pub glow: Geo,
    /// Ponds: glossy.
    pub water: Geo,
}

pub struct StaticWorld {
    pub ground: Geo,
    pub chunks: BTreeMap<(i32, i32), Layers>,
    /// Streetlamp bulb positions (Bevy coordinates), for the pool of real point lights.
    pub lamps: Vec<Vec3>,
}

impl StaticWorld {
    /// Number of mesh entities `scene.rs` will spawn for this world (one draw call each).
    pub fn mesh_count(&self) -> usize {
        1 + self
            .chunks
            .values()
            .map(|l| [&l.solid, &l.flat, &l.lit, &l.glow, &l.water].iter().filter(|g| !g.is_empty()).count())
            .sum::<usize>()
    }

    pub fn triangles(&self) -> usize {
        self.ground.triangles()
            + self
                .chunks
                .values()
                .map(|l| l.solid.triangles() + l.flat.triangles() + l.lit.triangles() + l.glow.triangles() + l.water.triangles())
                .sum::<usize>()
    }
}

/// Cheap deterministic hash for visual variety only (never touches the sim).
pub fn vary(x: f32, y: f32, salt: u32) -> u32 {
    let mut h = (x * 7.3) as i32 as u32 ^ ((y * 13.1) as i32 as u32).rotate_left(11) ^ salt.wrapping_mul(0x9E37_79B9);
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^ (h >> 13)
}

fn pick<T: Copy>(items: &[T], h: u32) -> T {
    items[(h as usize) % items.len()]
}

fn unit(h: u32) -> f32 {
    (h % 1000) as f32 / 1000.0
}

struct Chunks(BTreeMap<(i32, i32), Layers>);

impl Chunks {
    fn at(&mut self, p: MapVec2) -> &mut Layers {
        let key = ((p.x / CHUNK).floor() as i32, (p.y / CHUNK).floor() as i32);
        self.0.entry(key).or_default()
    }
}

fn centroid(poly: &[MapVec2]) -> MapVec2 {
    let n = poly.len() as f32;
    MapVec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

fn dist_to_way(p: MapVec2, way: &Way) -> f32 {
    way.points
        .windows(2)
        .map(|s| {
            let (a, b) = (s[0], s[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let l2 = dx * dx + dy * dy;
            let t = if l2 < 1e-6 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
            ((p.x - (a.x + dx * t)).powi(2) + (p.y - (a.y + dy * t)).powi(2)).sqrt()
        })
        .fold(f32::MAX, f32::min)
}

/// Push every vertex of a polygon outward by `d` metres.
fn outset(poly: &[MapVec2], d: f32) -> Vec<MapVec2> {
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let n = poly.len();
    let edge_normal = |a: MapVec2, b: MapVec2| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
        (dy / l * s, -dx / l * s)
    };
    (0..n)
        .map(|i| {
            let (p, prev, next) = (poly[i], poly[(i + n - 1) % n], poly[(i + 1) % n]);
            let (a, b) = (edge_normal(prev, p), edge_normal(p, next));
            let (mx, my) = (a.0 + b.0, a.1 + b.1);
            let l = (mx * mx + my * my).sqrt();
            if l < 1e-4 {
                p
            } else {
                MapVec2::new(p.x + mx / l * d, p.y + my / l * d)
            }
        })
        .collect()
}

fn is_rectangle(poly: &[MapVec2]) -> bool {
    if poly.len() != 4 {
        return false;
    }
    (0..4).all(|i| {
        let (a, b, c) = (poly[i], poly[(i + 1) % 4], poly[(i + 2) % 4]);
        let (u, v) = ((b.x - a.x, b.y - a.y), (c.x - b.x, c.y - b.y));
        let l = ((u.0 * u.0 + u.1 * u.1) * (v.0 * v.0 + v.1 * v.1)).sqrt().max(1e-6);
        ((u.0 * v.0 + u.1 * v.1) / l).abs() < 0.12
    })
}

fn lerp2(a: MapVec2, b: MapVec2, t: f32) -> MapVec2 {
    MapVec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn wall_palette(kind: BuildingKind) -> &'static [(u8, u8, u8)] {
    match kind {
        BuildingKind::House => &[(168, 96, 80), (206, 184, 150), (140, 160, 138), (150, 160, 178), (214, 170, 96), (178, 128, 104)],
        BuildingKind::Terrace => &[(160, 92, 76), (176, 120, 96), (140, 110, 100), (190, 160, 130)],
        BuildingKind::School => &[(176, 140, 110), (150, 120, 100), (190, 170, 130)],
        BuildingKind::Apartments => &[(150, 118, 106), (176, 168, 156), (120, 130, 150), (160, 134, 108)],
        BuildingKind::Shop => &[(200, 150, 94), (170, 100, 92), (120, 148, 156), (204, 190, 150)],
        BuildingKind::Restaurant => &[(176, 90, 80), (126, 108, 148), (198, 152, 90)],
        BuildingKind::Shed => &[(122, 96, 70), (96, 108, 100), (140, 120, 90)],
        BuildingKind::Garage => &[(150, 148, 142), (130, 120, 112), (170, 160, 140)],
        BuildingKind::Other => &[(150, 144, 138), (126, 128, 140), (170, 150, 130)],
    }
}

fn building(c: &mut Chunks, bd: &Building, idx: usize, roads: &[Way]) {
    let cen = centroid(&bd.footprint);
    let seed = vary(cen.x, cen.y, 17 + idx as u32);
    let wall = pick(wall_palette(bd.kind), seed);
    let wall_c = rgb(wall.0, wall.1, wall.2);
    let dark = rgb(wall.0 / 2, wall.1 / 2, wall.2 / 2 + 6);
    let poly = &bd.footprint;
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let h = bd.height;
    let cb = to_bevy(cen, 0.0);
    let l = c.at(cen);

    // Walls, with a darker plinth.
    l.solid.colour(wall_c);
    l.solid.walls(poly, 0.0, h);
    l.solid.colour(dark);
    l.solid.walls(&outset(poly, 0.04), 0.0, 0.5);

    // Roof.
    let pitched = matches!(bd.kind, BuildingKind::House | BuildingKind::Garage | BuildingKind::Shed | BuildingKind::Restaurant)
        && is_rectangle(poly);
    let roof_col = pick(&[(86, 70, 72), (110, 62, 54), (70, 76, 88), (96, 92, 84)], seed >> 4);
    let roof_c = rgb(roof_col.0, roof_col.1, roof_col.2);
    if pitched {
        let mut p: Vec<MapVec2> = outset(poly, 0.4);
        let len = |a: MapVec2, b: MapVec2| ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
        if len(p[1], p[2]) > len(p[0], p[1]) {
            p.rotate_left(1);
        }
        let short = len(p[1], p[2]);
        let rh = (short * 0.28).clamp(0.8, 2.2);
        let (r0, r1) = (lerp2(p[0], p[3], 0.5), lerp2(p[1], p[2], 0.5));
        let top = |q: MapVec2| to_bevy(q, h + rh);
        let eave = |q: MapVec2| to_bevy(q, h - 0.05);
        let out = |a: Vec3, b: Vec3, c2: Vec3, d: Vec3| ((a + b + c2 + d) * 0.25 - cb) * Vec3::new(1.0, 0.0, 1.0) + Vec3::Y * 0.6;
        l.solid.colour(roof_c);
        let (a, bq, cq, d) = (eave(p[0]), eave(p[1]), top(r1), top(r0));
        l.solid.quad(a, bq, cq, d, out(a, bq, cq, d));
        let (a, bq, cq, d) = (eave(p[3]), eave(p[2]), top(r1), top(r0));
        l.solid.quad(a, bq, cq, d, out(a, bq, cq, d));
        l.solid.colour(wall_c);
        for (e0, e1, r) in [(p[0], p[3], r0), (p[1], p[2], r1)] {
            let (a, bq, cq) = (eave(e0), eave(e1), top(r));
            l.solid.tri(a, bq, cq, (a + bq + cq) / 3.0 - cb);
        }
        // Chimney near one end of the ridge.
        if bd.kind == BuildingKind::House {
            let q = lerp2(r0, r1, 0.25 + 0.5 * unit(seed >> 8));
            l.solid.colour(rgb(120, 82, 72));
            l.solid.cuboid(to_bevy(q, h + rh + 0.3), Vec3::new(0.6, 1.5, 0.6), 0.0);
        }
    } else {
        l.solid.colour(rgb(58, 60, 68));
        l.solid.polygon(poly, h);
        l.solid.colour(dark);
        l.solid.walls(&outset(poly, 0.03), h, h + 0.35);
        if h > 3.5 {
            // A rooftop unit and a vent: silhouettes against the night sky.
            l.solid.colour(rgb(120, 124, 130));
            l.solid.cuboid(to_bevy(cen, h + 0.55), Vec3::new(1.6, 1.1, 1.2), 0.0);
            l.solid.cuboid(to_bevy(MapVec2::new(cen.x + 1.4, cen.y - 1.0), h + 0.5), Vec3::new(0.5, 1.0, 0.5), 0.0);
        }
    }

    // The door faces the nearest road (or the longest wall when there is none).
    let n = poly.len();
    let door_edge = (0..n)
        .max_by(|&i, &j| {
            let score = |i: usize| {
                let (a, b) = (poly[i], poly[(i + 1) % n]);
                let m = lerp2(a, b, 0.5);
                let len = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
                if roads.is_empty() {
                    len
                } else if len < 2.5 {
                    -1e6
                } else {
                    -roads.iter().map(|w| dist_to_way(m, w)).fold(f32::MAX, f32::min)
                }
            };
            score(i).partial_cmp(&score(j)).unwrap()
        })
        .unwrap_or(0);

    // Windows and doors on every wall.
    let storeys = ((h - 0.6) / 2.9).floor().max(1.0) as i32;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 2.4 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let (ox, oy) = (uy * s, -ux * s);
        let yaw = uy.atan2(ux);
        let at = |d: f32, out: f32| MapVec2::new(a.x + ux * d + ox * out, a.y + uy * d + oy * out);
        let cols = (len / 3.0).floor().max(1.0) as i32;
        let is_door = i == door_edge && bd.kind != BuildingKind::Shed;
        for k in 0..cols {
            let d = len * (k as f32 + 0.5) / cols as f32;
            for row in 0..storeys {
                let y = 1.7 + row as f32 * 2.9;
                if y + 0.7 > h - 0.2 {
                    continue;
                }
                if is_door && row == 0 && (d - len * 0.5).abs() < 1.5 {
                    continue;
                }
                let sh = vary(a.x + d, a.y + y, 31 + idx as u32);
                let lit = sh % 100 < 52;
                let p = to_bevy(at(d, 0.03), y);
                let (ww, wh) = (1.1_f32.min(len * 0.6), 1.2);
                let l = c.at(cen);
                if lit {
                    let col = match sh >> 8 & 7 {
                        0 => rgb(150, 190, 255),
                        1 | 2 => rgb(255, 170, 80),
                        _ => rgb(255, 205, 120),
                    };
                    l.lit.colour(col);
                    l.lit.cuboid(p, Vec3::new(ww, wh, 0.08), yaw);
                    l.solid.colour(rgb(46, 40, 40));
                    let out_p = to_bevy(at(d, 0.075), y);
                    l.solid.cuboid(out_p, Vec3::new(0.06, wh, 0.05), yaw);
                    l.solid.cuboid(out_p, Vec3::new(ww, 0.06, 0.05), yaw);
                } else {
                    l.solid.colour(rgb(52, 64, 90));
                    l.solid.cuboid(p, Vec3::new(ww, wh, 0.08), yaw);
                }
                l.solid.colour(rgb(214, 206, 190));
                l.solid.cuboid(to_bevy(at(d, 0.1), y - wh * 0.5 - 0.04), Vec3::new(ww + 0.3, 0.08, 0.2), yaw);
            }
        }
        if is_door {
            let d = len * 0.5;
            let l = c.at(cen);
            let door = pick(&[(120, 54, 48), (46, 78, 110), (60, 100, 70), (210, 180, 90), (50, 48, 56)], seed >> 6);
            l.solid.colour(rgb(door.0, door.1, door.2));
            l.solid.cuboid(to_bevy(at(d, 0.05), 1.0), Vec3::new(1.0, 2.0, 0.12), yaw);
            l.solid.colour(rgb(176, 170, 160));
            l.solid.cuboid(to_bevy(at(d, 0.4), 0.07), Vec3::new(1.7, 0.14, 0.8), yaw);
            // Porch light: warm, always on at night.
            l.lit.colour(rgb(255, 196, 110));
            l.lit.cuboid(to_bevy(at(d + 0.95, 0.12), 2.35), Vec3::new(0.2, 0.3, 0.16), yaw);
            if matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant) {
                let sign = pick(&[(255, 90, 120), (90, 230, 200), (255, 190, 70), (140, 160, 255)], seed >> 3);
                l.lit.colour(rgb(sign.0, sign.1, sign.2));
                l.lit.cuboid(to_bevy(at(d, 0.1), (h - 0.6).min(3.3)), Vec3::new((len * 0.5).min(4.0), 0.55, 0.12), yaw);
            }
            // Shrubs either side of the step.
            for sgn in [-1.0_f32, 1.0] {
                let q = at(d + sgn * 1.5, 0.8);
                l.solid.colour(rgb(48 + (seed % 20) as u8, 98, 58));
                l.solid.blob(to_bevy(q, 0.35), Vec3::new(0.55, 0.42, 0.55), 6);
            }
        }
    }
}

fn sub_segments(a: MapVec2, b: MapVec2, max: f32) -> Vec<(MapVec2, MapVec2)> {
    let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
    let n = (len / max).ceil().max(1.0) as usize;
    (0..n).map(|i| (lerp2(a, b, i as f32 / n as f32), lerp2(a, b, (i + 1) as f32 / n as f32))).collect()
}

fn road(c: &mut Chunks, w: &Way) {
    for seg in w.points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-3 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let yaw = dy.atan2(dx);
        for (p, q) in sub_segments(a, b, 40.0) {
            let l = c.at(lerp2(p, q, 0.5));
            l.flat.colour(rgb(150, 148, 144));
            l.flat.strip(&[p, q], w.width + 3.6, 0.02);
            l.flat.colour(rgb(52, 54, 62));
            l.flat.strip(&[p, q], w.width, 0.04);
            let plen = ((q.x - p.x).powi(2) + (q.y - p.y).powi(2)).sqrt();
            let mid = lerp2(p, q, 0.5);
            l.solid.colour(rgb(176, 172, 164));
            for side in [-1.0_f32, 1.0] {
                let off = side * (w.width * 0.5 + 0.09);
                let m = MapVec2::new(mid.x - uy * off, mid.y + ux * off);
                l.solid.cuboid(to_bevy(m, 0.07), Vec3::new(plen, 0.14, 0.18), yaw);
            }
            if w.width >= 5.0 {
                l.solid.colour(rgb(206, 192, 120));
                let mut d = 0.0;
                let (pdx, pdy) = ((q.x - p.x) / plen, (q.y - p.y) / plen);
                while d + 1.6 < plen {
                    let m = MapVec2::new(p.x + pdx * (d + 0.8), p.y + pdy * (d + 0.8));
                    l.flat.cuboid(to_bevy(m, 0.05), Vec3::new(1.6, 0.02, 0.14), yaw);
                    d += 4.0;
                }
            }
        }
    }
    for q in w.points.iter().skip(1).take(w.points.len().saturating_sub(2)) {
        let l = c.at(*q);
        l.solid.colour(rgb(150, 148, 144));
        l.flat.joint(*q, w.width + 3.6, 0.02);
        l.flat.colour(rgb(52, 54, 62));
        l.flat.joint(*q, w.width, 0.04);
    }
}

fn fence(c: &mut Chunks, pts: &[MapVec2], height: f32) {
    let wood = rgb(142, 108, 76);
    let post = rgb(104, 78, 56);
    for seg in pts.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-3 {
            continue;
        }
        let yaw = dy.atan2(dx);
        for (p, q) in sub_segments(a, b, 25.0) {
            let l = c.at(lerp2(p, q, 0.5));
            let plen = ((q.x - p.x).powi(2) + (q.y - p.y).powi(2)).sqrt();
            let mid = lerp2(p, q, 0.5);
            if height >= 1.5 {
                l.solid.colour(wood);
                l.solid.cuboid(to_bevy(mid, height * 0.47), Vec3::new(plen, height * 0.94, 0.06), yaw);
                l.solid.colour(post);
                l.solid.cuboid(to_bevy(mid, height), Vec3::new(plen, 0.07, 0.14), yaw);
            } else {
                l.solid.colour(post);
                for ry in [0.3, height * 0.8] {
                    l.solid.cuboid(to_bevy(mid, ry), Vec3::new(plen, 0.06, 0.05), yaw);
                }
                l.solid.colour(wood);
                let n = (plen / 0.22).floor().max(1.0) as i32;
                let (ux, uy) = ((q.x - p.x) / plen, (q.y - p.y) / plen);
                for k in 0..n {
                    let m = lerp2(p, MapVec2::new(p.x + ux * plen, p.y + uy * plen), (k as f32 + 0.5) / n as f32);
                    l.solid.cuboid(to_bevy(m, height * 0.5), Vec3::new(0.09, height, 0.04), yaw);
                }
            }
            l.solid.colour(post);
            let (ux, uy) = ((q.x - p.x) / plen, (q.y - p.y) / plen);
            let posts = (plen / 2.0).ceil().max(1.0) as i32;
            for k in 0..=posts {
                let m = MapVec2::new(p.x + ux * plen * k as f32 / posts as f32, p.y + uy * plen * k as f32 / posts as f32);
                l.solid.cuboid(to_bevy(m, height * 0.55), Vec3::new(0.1, height * 1.1, 0.1), 0.0);
            }
        }
    }
}

fn prop(c: &mut Chunks, kind: PropKind, pos: MapVec2, lamps: &mut Vec<Vec3>) {
    let seed = vary(pos.x, pos.y, 5);
    let yaw = unit(seed) * std::f32::consts::TAU;
    let at = |y: f32| to_bevy(pos, y);
    let l = c.at(pos);
    let g = &mut l.solid;
    match kind {
        PropKind::Bin => {
            let col = pick(&[(46, 100, 64), (44, 64, 120), (40, 40, 46), (110, 112, 118)], seed >> 5);
            g.colour(rgb(col.0, col.1, col.2));
            g.cuboid(at(0.48), Vec3::new(0.62, 0.96, 0.7), yaw);
            g.colour(rgb(col.0 / 2, col.1 / 2, col.2 / 2));
            g.cuboid(at(1.0), Vec3::new(0.72, 0.09, 0.8), yaw);
            g.colour(rgb(30, 30, 34));
            g.cuboid(at(0.1), Vec3::new(0.7, 0.2, 0.12), yaw + std::f32::consts::FRAC_PI_2);
        }
        PropKind::Dumpster => {
            let col = pick(&[(40, 84, 66), (52, 70, 120), (90, 54, 50)], seed >> 5);
            g.colour(rgb(col.0, col.1, col.2));
            g.cuboid(at(0.7), Vec3::new(3.0, 1.2, 1.4), yaw);
            g.colour(rgb(col.0 / 2, col.1 / 2, col.2 / 2));
            g.cuboid(at(1.35), Vec3::new(3.1, 0.12, 1.5), yaw);
            g.colour(rgb(24, 24, 28));
            g.cuboid(at(0.12), Vec3::new(2.6, 0.25, 1.2), yaw);
        }
        PropKind::Bench => {
            g.colour(rgb(138, 100, 62));
            g.cuboid(at(0.46), Vec3::new(1.6, 0.08, 0.5), yaw);
            g.cuboid(at(0.78) + Quat::from_rotation_y(yaw) * Vec3::Z * -0.22, Vec3::new(1.6, 0.4, 0.06), yaw);
            g.colour(rgb(40, 42, 48));
            for sx in [-0.7, 0.7] {
                g.cuboid(at(0.23) + Quat::from_rotation_y(yaw) * Vec3::X * sx, Vec3::new(0.06, 0.46, 0.46), yaw);
            }
        }
        PropKind::Tree => {
            let k = 0.85 + unit(seed >> 3) * 0.5;
            g.colour(rgb(96, 68, 50));
            g.lathe(at(0.0), &[(0.3 * k, 0.0), (0.2 * k, 2.6 * k)], 6);
            if seed % 3 == 0 {
                // Conifer.
                let col = rgb(34, 84, 62 + (seed % 20) as u8);
                g.colour(col);
                for (i, r) in [1.9_f32, 1.45, 0.95].into_iter().enumerate() {
                    g.lathe(at((1.3 + i as f32 * 1.35) * k), &[(0.0, 0.0), (r * k, -0.01)], 7);
                    g.lathe(at((1.3 + i as f32 * 1.35) * k), &[(r * k, 0.0), (0.0, 1.9 * k)], 7);
                }
            } else {
                let tint = (seed % 24) as u8;
                g.colour(rgb(48 + tint, 104 + tint / 2, 60));
                g.blob(at(4.0 * k) + Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.1 * k, 1.8 * k, 2.1 * k), 8);
                g.colour(rgb(56 + tint, 118 + tint / 2, 66));
                g.blob(at(5.2 * k) + Vec3::new(0.7, 0.0, 0.3), Vec3::new(1.3 * k, 1.2 * k, 1.3 * k), 7);
            }
        }
        PropKind::Streetlamp => {
            g.colour(rgb(58, 62, 72));
            g.lathe(at(0.0), &[(0.14, 0.0), (0.12, 0.35), (0.07, 0.4), (0.06, 4.5)], 6);
            let q = Quat::from_rotation_y(yaw);
            g.cuboid(at(4.55) + q * Vec3::X * 0.35, Vec3::new(0.85, 0.08, 0.08), yaw);
            g.cuboid(at(4.62) + q * Vec3::X * 0.8, Vec3::new(0.5, 0.1, 0.3), yaw);
            let bulb = at(4.52) + q * Vec3::X * 0.8;
            l.glow.colour(rgb(255, 190, 100));
            l.glow.blob(bulb, Vec3::new(0.2, 0.12, 0.2), 6);
            lamps.push(bulb);
        }
        PropKind::Drain => {
            g.colour(rgb(18, 20, 26));
            g.cuboid(at(0.03), Vec3::new(0.8, 0.04, 0.5), yaw);
            g.colour(rgb(80, 82, 92));
            for k in 0..5 {
                g.cuboid(at(0.055) + Quat::from_rotation_y(yaw) * Vec3::X * (-0.3 + k as f32 * 0.15), Vec3::new(0.03, 0.02, 0.46), yaw);
            }
        }
        PropKind::Compost => {
            g.colour(rgb(70, 50, 34));
            g.cuboid(at(0.4), Vec3::new(1.0, 0.8, 1.0), yaw);
        }
        PropKind::Deck => {
            g.colour(rgb(134, 100, 66));
            g.cuboid(at(0.15), Vec3::new(3.5, 0.3, 3.0), yaw);
        }
        PropKind::Hedge => {
            g.colour(rgb(38, 84, 48));
            g.cuboid(at(0.7), Vec3::new(2.0, 1.4, 0.8), yaw);
        }
    }
}

/// Build every static thing in the map into merged geometry.
pub fn build(map: &MapData) -> StaticWorld {
    let mut chunks = Chunks(BTreeMap::new());
    let mut ground = Geo::default();
    let mut lamps = Vec::new();

    let big = 800.0;
    ground.colour(rgb(48, 74, 48));
    ground.polygon(
        &[
            MapVec2::new(-big, -big),
            MapVec2::new(map.width + big, -big),
            MapVec2::new(map.width + big, map.height + big),
            MapVec2::new(-big, map.height + big),
        ],
        -0.04,
    );

    for (i, a) in map.areas.iter().enumerate() {
        let cen = centroid(&a.polygon);
        let l = chunks.at(cen);
        let t = (vary(cen.x, cen.y, i as u32) % 18) as u8;
        match a.kind {
            AreaKind::Park => {
                l.flat.colour(rgb(60 + t / 2, 116 + t, 54));
                l.flat.polygon(&a.polygon, -0.02);
            }
            AreaKind::Yard => {
                l.flat.colour(rgb(86 + t, 130 + t, 58));
                l.flat.polygon(&a.polygon, 0.0);
            }
            AreaKind::Water => {
                l.flat.colour(rgb(120, 116, 104));
                l.flat.polygon(&outset(&a.polygon, 0.35), 0.015);
                l.water.colour(rgb(44, 86, 140));
                l.water.polygon(&a.polygon, 0.03);
            }
        }
    }
    for w in &map.paths {
        for seg in w.points.windows(2) {
            for (p, q) in sub_segments(seg[0], seg[1], 40.0) {
                let l = chunks.at(lerp2(p, q, 0.5));
                l.flat.colour(rgb(110, 96, 78));
                l.flat.strip(&[p, q], w.width + 0.3, 0.03);
                l.flat.colour(rgb(168, 150, 118));
                l.flat.strip(&[p, q], w.width, 0.035);
            }
        }
        for q in w.points.iter().skip(1).take(w.points.len().saturating_sub(2)) {
            let l = chunks.at(*q);
            l.flat.colour(rgb(168, 150, 118));
            l.flat.joint(*q, w.width, 0.035);
        }
    }
    for w in map.roads.iter().chain(&map.alleys) {
        road(&mut chunks, w);
    }
    for w in &map.railways {
        for seg in w.points.windows(2) {
            for (p, q) in sub_segments(seg[0], seg[1], 40.0) {
                let l = chunks.at(lerp2(p, q, 0.5));
                l.flat.colour(rgb(70, 66, 62));
                l.flat.strip(&[p, q], w.width.max(2.5), 0.04);
            }
        }
    }
    for (i, b) in map.buildings.iter().enumerate() {
        building(&mut chunks, b, i, &map.roads);
    }
    for f in &map.fences {
        fence(&mut chunks, &f.points, f.height);
    }
    for p in &map.props {
        prop(&mut chunks, p.kind, p.pos, &mut lamps);
    }
    StaticWorld { ground, chunks: chunks.0, lamps }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{Area, Fence, Prop};

    /// A dense 600 m x 600 m neighbourhood: a street grid with a house, yard, fence, bin and tree
    /// on every plot and a streetlamp every 30 m.
    pub fn big_map() -> MapData {
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
            vec![MapVec2::new(x0, y0), MapVec2::new(x1, y0), MapVec2::new(x1, y1), MapVec2::new(x0, y1)]
        };
        let mut m = MapData {
            name: "big".into(),
            width: 600.0,
            height: 600.0,
            spawn: MapVec2::new(5.0, 5.0),
            buildings: vec![],
            roads: vec![],
            paths: vec![],
            alleys: vec![],
            railways: vec![],
            region: String::new(),
            attribution: String::new(),
            areas: vec![],
            fences: vec![],
            props: vec![],
        };
        for i in 0..7 {
            let c = 10.0 + i as f32 * 96.0;
            m.roads.push(Way { points: vec![MapVec2::new(0.0, c), MapVec2::new(600.0, c)], width: 7.0 });
            m.roads.push(Way { points: vec![MapVec2::new(c, 0.0), MapVec2::new(c, 600.0)], width: 7.0 });
        }
        for bx in 0..6 {
            for by in 0..6 {
                let (x0, y0) = (10.0 + bx as f32 * 96.0 + 8.0, 10.0 + by as f32 * 96.0 + 8.0);
                for px in 0..4 {
                    for py in 0..4 {
                        let (hx, hy) = (x0 + px as f32 * 20.0, y0 + py as f32 * 20.0);
                        m.buildings.push(Building {
                            kind: if (px + py) % 5 == 0 { BuildingKind::Shop } else { BuildingKind::House },
                            footprint: rect(hx + 2.0, hy + 2.0, hx + 12.0, hy + 11.0),
                            height: 6.0,
                        });
                        m.areas.push(Area { kind: AreaKind::Yard, polygon: rect(hx, hy, hx + 18.0, hy + 18.0) });
                        m.fences.push(Fence { points: vec![MapVec2::new(hx, hy), MapVec2::new(hx + 18.0, hy)], height: 1.8 });
                        m.props.push(Prop { kind: PropKind::Bin, pos: MapVec2::new(hx + 14.0, hy + 3.0) });
                        m.props.push(Prop { kind: PropKind::Tree, pos: MapVec2::new(hx + 15.0, hy + 14.0) });
                    }
                }
                for k in 0..3 {
                    m.props.push(Prop { kind: PropKind::Streetlamp, pos: MapVec2::new(x0 + k as f32 * 30.0, y0 - 4.0) });
                }
            }
        }
        m.validate().unwrap();
        m
    }

    #[test]
    fn six_hundred_metre_map_is_under_500_draw_calls() {
        let m = big_map();
        let w = build(&m);
        println!(
            "{} buildings, {} props -> {} draw calls (static meshes), {} triangles, {} lamps",
            m.buildings.len(),
            m.props.len(),
            w.mesh_count(),
            w.triangles(),
            w.lamps.len()
        );
        assert!(m.buildings.len() > 400);
        assert!(w.mesh_count() < 500, "{} meshes", w.mesh_count());
    }

    #[test]
    fn static_geometry_stays_inside_the_map() {
        let m = sim::map::test_map();
        let w = build(&m);
        for (key, l) in &w.chunks {
            for (name, g) in [("solid", &l.solid), ("flat", &l.flat), ("lit", &l.lit), ("glow", &l.glow), ("water", &l.water)] {
                if let Some((lo, hi)) = g.bounds() {
                    println!("chunk {key:?} {name}: {lo:?} .. {hi:?}");
                    assert!(lo.x > -5.0 && hi.x < m.width + 5.0 && lo.z > -m.height - 5.0 && hi.z < 5.0, "{key:?} {name} escapes the map");
                    assert!(lo.y > -0.1 && hi.y < 40.0, "{key:?} {name} has a bad height");
                }
            }
        }
    }

    #[test]
    fn test_map_builds_with_every_layer() {
        let w = build(&sim::map::test_map());
        let any = |f: fn(&Layers) -> &Geo| w.chunks.values().any(|l| !f(l).is_empty());
        assert!(any(|l| &l.solid) && any(|l| &l.lit) && any(|l| &l.glow) && any(|l| &l.water));
        assert!(!w.lamps.is_empty());
    }
}
