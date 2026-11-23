//! Drawing a building's interior while the animal is inside it.
//!
//! The static world draws every building as walls and a roof whose faces point outward, so from inside a
//! footprint they are culled and the room shows through. When the sandbox animal is inside building `b` (below
//! its roof), [`IndoorPlugin`] builds that building's interior up to the animal's level (nothing above it, so the
//! camera, kept inside the room, looks down into it): floors with a tint per room, the inner face of the outer
//! walls with windows, inner walls with doorways and closed doors, stairs, furniture, the food people keep, and
//! the ways in and the hidden spaces as dark holes with the warm lip the style gives a gap an animal can pass.
//! One mesh, one draw call, rebuilt when the animal changes building or level.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::map::{
    outset, pitched_roof, roof_height, Furniture, FurnitureKind, Interior, LevelKind, MapData, PassageKind, RoomKind, StashKind, Vec2 as MapVec2,
    INNER_WALL_HALF_M, OUTER_WALL_M, ROOF_THICK_M,
};

use crate::engine::{look, MatRole, StyleRole};
use crate::geom::{to_bevy, Geo};
use crate::paint::{candy, ink, mix, shade, sw, tone};

/// Which building and level is drawn, and the entity drawing it.
#[derive(Resource, Default)]
pub struct IndoorShown {
    pub key: Option<(usize, usize)>,
    pub entity: Option<Entity>,
    /// Triangles of the last interior built (for the log and tests).
    pub triangles: usize,
}

/// The building and level a body at `p` with its feet at `z` is inside, if any.
pub fn inside_of(map: &MapData, p: MapVec2, z: f32) -> Option<(usize, usize)> {
    for it in &map.interiors {
        let b = &map.buildings[it.building as usize];
        if !sim::map::point_in_polygon(p, &b.footprint) || z >= roof_height(b, p) - 0.02 {
            continue;
        }
        let li = it.level_at(b, p, z + 0.05).or_else(|| it.levels.iter().rposition(|l| l.floor_z <= z + 0.05)).unwrap_or(0);
        return Some((it.building as usize, li));
    }
    None
}

fn yaw_of(a: MapVec2, b: MapVec2) -> f32 {
    (b.y - a.y).atan2(b.x - a.x)
}

fn len(a: MapVec2, b: MapVec2) -> f32 {
    (b.x - a.x).hypot(b.y - a.y)
}

fn lerp(a: MapVec2, b: MapVec2, t: f32) -> MapVec2 {
    MapVec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

/// Sutherland-Hodgman: `subject` clipped to the convex polygon `clip` (any winding).
pub fn clip_convex(subject: &[MapVec2], clip: &[MapVec2]) -> Vec<MapVec2> {
    let s = if sim::map::signed_area(clip) >= 0.0 { 1.0 } else { -1.0 };
    let inside = |p: MapVec2, a: MapVec2, b: MapVec2| s * ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)) >= -1e-6;
    let cut = |p: MapVec2, q: MapVec2, a: MapVec2, b: MapVec2| {
        let (d1, d2) = ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x), (b.x - a.x) * (q.y - a.y) - (b.y - a.y) * (q.x - a.x));
        let t = d1 / (d1 - d2);
        lerp(p, q, t)
    };
    let mut out = subject.to_vec();
    for i in 0..clip.len() {
        let (a, b) = (clip[i], clip[(i + 1) % clip.len()]);
        let input = std::mem::take(&mut out);
        if input.is_empty() {
            break;
        }
        for j in 0..input.len() {
            let (p, q) = (input[j], input[(j + 1) % input.len()]);
            match (inside(p, a, b), inside(q, a, b)) {
                (true, true) => out.push(q),
                (true, false) => out.push(cut(p, q, a, b)),
                (false, true) => {
                    out.push(cut(p, q, a, b));
                    out.push(q);
                }
                (false, false) => {}
            }
        }
    }
    out
}

fn floor_colour(k: RoomKind) -> Color {
    match k {
        RoomKind::Kitchen | RoomKind::Bathroom | RoomKind::Utility => tone(&look::PAVEMENT, 0.92),
        RoomKind::Living | RoomKind::Dining | RoomKind::Hall | RoomKind::Office => tone(&look::FENCE_WOOD, 0.9),
        RoomKind::Bedroom => candy(196, 170, 214),
        RoomKind::GarageBay | RoomKind::Basement | RoomKind::Storage | RoomKind::Back => tone(&look::ROAD, 0.95),
        RoomKind::Public => tone(&look::PAVEMENT, 0.85),
        RoomKind::Crawlspace => candy(150, 120, 96),
        RoomKind::Attic => tone(&look::FENCE_WOOD, 0.75),
    }
}

fn furniture_colour(k: FurnitureKind) -> Color {
    match k {
        FurnitureKind::Sofa | FurnitureKind::Armchair => candy(110, 140, 220),
        FurnitureKind::Bed => candy(240, 226, 236),
        FurnitureKind::Table | FurnitureKind::Chair | FurnitureKind::Desk | FurnitureKind::Dresser | FurnitureKind::Bookcase | FurnitureKind::Wardrobe | FurnitureKind::TvUnit => {
            tone(&look::FENCE_WOOD, 0.8)
        }
        FurnitureKind::Counter | FurnitureKind::Pantry | FurnitureKind::ServiceCounter => candy(236, 236, 226),
        FurnitureKind::Fridge | FurnitureKind::Stove | FurnitureKind::Washer | FurnitureKind::Toilet | FurnitureKind::Bath => tone(&look::PAVEMENT, 1.0),
        FurnitureKind::Furnace | FurnitureKind::WaterHeater => tone(&look::ROAD, 0.8),
        FurnitureKind::Shelving | FurnitureKind::ShopShelf => tone(&look::ROAD, 0.9),
        FurnitureKind::Workbench | FurnitureKind::Boxes => tone(&look::FENCE_WOOD, 0.95),
        FurnitureKind::Car => candy(214, 84, 104),
        FurnitureKind::KitchenBin => tone(&look::WALL_PERIWINKLE, 0.8),
    }
}

/// One piece of furniture on a floor at `floor`.
fn furniture(g: &mut Geo, f: &Furniture, floor: f32) {
    let yaw = f.along.y.atan2(f.along.x);
    let (l, d, h) = (f.half.x * 2.0, f.half.y * 2.0, f.kind.top_m());
    let c = |y: f32| to_bevy(f.centre, floor + y);
    let col = furniture_colour(f.kind);
    let off = |s: f32, t: f32| MapVec2::new(f.centre.x + f.along.x * s - f.along.y * t, f.centre.y + f.along.y * s + f.along.x * t);
    match f.kind {
        FurnitureKind::Table | FurnitureKind::Desk | FurnitureKind::Workbench | FurnitureKind::Chair => {
            g.colour(col);
            g.cuboid(c(h - 0.025), Vec3::new(l, 0.05, d), yaw);
            g.colour(shade(col, 0.8));
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let p = off(sx * (f.half.x - 0.05), sy * (f.half.y - 0.05));
                g.cuboid(to_bevy(p, floor + (h - 0.05) * 0.5), Vec3::new(0.05, h - 0.05, 0.05), yaw);
            }
            if f.kind == FurnitureKind::Chair {
                // A back.
                let p = off(0.0, f.half.y - 0.02);
                g.cuboid(to_bevy(p, floor + h + 0.2), Vec3::new(l, 0.4, 0.04), yaw);
            }
        }
        FurnitureKind::Bed => {
            g.colour(tone(&look::FENCE_WOOD, 0.8));
            g.cuboid(c(0.15), Vec3::new(l, 0.3, d), yaw);
            g.colour(col);
            g.cuboid(c(0.45), Vec3::new(l - 0.04, 0.3, d - 0.04), yaw);
            g.colour(candy(255, 255, 250));
            g.cuboid(to_bevy(off(0.0, -f.half.y + 0.25), floor + 0.64), Vec3::new(l * 0.8, 0.1, 0.35), yaw);
        }
        FurnitureKind::Sofa | FurnitureKind::Armchair => {
            g.colour(col);
            g.cuboid(c(0.22), Vec3::new(l, 0.44, d), yaw);
            g.colour(shade(col, 0.85));
            g.cuboid(to_bevy(off(0.0, -f.half.y + 0.1), floor + 0.6), Vec3::new(l, 0.5, 0.2), yaw);
            for s in [-1.0, 1.0] {
                g.cuboid(to_bevy(off(s * (f.half.x - 0.08), 0.0), floor + 0.55), Vec3::new(0.16, 0.22, d), yaw);
            }
        }
        FurnitureKind::Car => {
            g.colour(col);
            g.cuboid(c(0.5), Vec3::new(l, 0.7, d), yaw);
            g.colour(shade(col, 0.85));
            g.cuboid(c(1.1), Vec3::new(l * 0.55, 0.55, d * 0.92), yaw);
            g.colour(sw(&look::WINDOW_GLASS));
            g.cuboid(c(1.12), Vec3::new(l * 0.56, 0.4, d * 0.94), yaw);
            g.colour(ink());
            for (sx, sy) in [(-0.65, -1.0), (0.65, -1.0), (0.65, 1.0), (-0.65, 1.0)] {
                g.cuboid(to_bevy(off(sx * f.half.x, sy * f.half.y), floor + 0.32), Vec3::new(0.6, 0.6, 0.2), yaw);
            }
        }
        FurnitureKind::Shelving | FurnitureKind::ShopShelf | FurnitureKind::Bookcase => {
            g.colour(col);
            let shelves = (h / 0.45).floor().max(2.0) as i32;
            for k in 0..=shelves {
                g.cuboid(c(k as f32 * h / shelves as f32), Vec3::new(l, 0.03, d), yaw);
            }
            for s in [-1.0, 1.0] {
                g.cuboid(to_bevy(off(s * (f.half.x - 0.02), 0.0), floor + h * 0.5), Vec3::new(0.04, h, d), yaw);
            }
            // Things on the shelves.
            g.colour(candy(236, 170, 70));
            for k in 0..shelves {
                g.cuboid(c(k as f32 * h / shelves as f32 + 0.12), Vec3::new(l * 0.7, 0.2, d * 0.7), yaw);
            }
        }
        FurnitureKind::Stove => {
            g.colour(col);
            g.cuboid(c(h * 0.5), Vec3::new(l, h, d), yaw);
            g.colour(ink());
            g.cuboid(c(h + 0.005), Vec3::new(l * 0.8, 0.01, d * 0.8), yaw);
        }
        FurnitureKind::Bath => {
            g.colour(col);
            g.cuboid(c(h * 0.5), Vec3::new(l, h, d), yaw);
            g.colour(sw(&look::WATER));
            g.cuboid(c(h + 0.002), Vec3::new(l - 0.16, 0.004, d - 0.16), yaw);
        }
        _ => {
            g.colour(col);
            g.cuboid(c(h * 0.5), Vec3::new(l, h, d), yaw);
            g.colour(shade(col, 0.82));
            g.cuboid(c(h + 0.01), Vec3::new(l + 0.02, 0.02, d + 0.02), yaw);
        }
    }
}

/// The interior of building `bi`, levels up to `upto` (inclusive).
pub fn interior_geo(map: &MapData, bi: usize, upto: usize) -> Geo {
    let mut g = Geo::default();
    let Some(it) = map.interior_of(bi) else { return g };
    let b = &map.buildings[bi];
    let inner = outset(&b.footprint, -OUTER_WALL_M);
    for (li, l) in it.levels.iter().enumerate().take(upto + 1) {
        let fz = l.floor_z;
        let ceil = if l.kind == LevelKind::Attic { l.floor_z + 0.5 } else { l.ceiling_z };
        // The floor, then a tint per room.
        g.colour(match l.kind {
            LevelKind::Crawlspace => candy(150, 120, 96),
            LevelKind::Basement => tone(&look::ROAD, 0.9),
            _ => tone(&look::FENCE_WOOD, 0.85),
        });
        g.polygon(&b.footprint, fz + 0.002);
        for rm in it.rooms.iter().filter(|r| r.level as usize == li) {
            let part = clip_convex(&inner, &rm.outline);
            if part.len() >= 3 && sim::map::signed_area(&part).abs() > 0.5 {
                g.colour(floor_colour(rm.kind));
                g.polygon(&outset(&part, -0.04), fz + 0.006);
            }
        }
        // The inside of the outer walls, the colour of the building's own walls but lighter.
        let wall_c = match l.kind {
            LevelKind::Basement | LevelKind::Crawlspace => tone(&look::ROAD, 1.0),
            LevelKind::Attic => tone(&look::FENCE_WOOD, 0.9),
            LevelKind::Storey => tone(&look::PAVEMENT, 0.97),
        };
        g.colour(wall_c);
        let n = inner.len();
        let s = if sim::map::signed_area(&inner) > 0.0 { 1.0 } else { -1.0 };
        for i in 0..n {
            let (a, c) = (inner[i], inner[(i + 1) % n]);
            let (dx, dy) = (c.x - a.x, c.y - a.y);
            let into = Vec3::new(-dy * s, 0.0, -dx * s);
            g.quad(to_bevy(a, fz), to_bevy(c, fz), to_bevy(c, ceil), to_bevy(a, ceil), into);
            // A skirting board in INK-blended wall colour.
            g.colour(mix(wall_c, ink(), 0.25));
            g.quad(to_bevy(a, fz), to_bevy(c, fz), to_bevy(c, fz + 0.08), to_bevy(a, fz + 0.08), into);
            g.colour(wall_c);
        }
        // Windows: glass panes set into the inner wall face.
        for w in it.windows.iter().filter(|w| w.level as usize == li) {
            let mid = lerp(w.a, w.b, 0.5);
            // Move to the inner face: towards the footprint's inside.
            let c0 = sim::map::nearest_on_boundary(&inner, mid).0;
            g.colour(sw(&look::WINDOW_GLASS));
            g.cuboid(to_bevy(c0, (w.sill_z + w.top_z) * 0.5), Vec3::new(len(w.a, w.b), w.top_z - w.sill_z, 0.03), yaw_of(w.a, w.b));
            g.colour(sw(&look::PAVEMENT));
            g.cuboid(to_bevy(c0, w.sill_z - 0.03), Vec3::new(len(w.a, w.b) + 0.1, 0.05, 0.12), yaw_of(w.a, w.b));
        }
        // Inner walls, cut for doorways; a closed door is a panel.
        for w in it.walls.iter().filter(|w| w.level as usize == li) {
            let wl = len(w.a, w.b);
            if wl < 0.05 {
                continue;
            }
            let u = MapVec2::new((w.b.x - w.a.x) / wl, (w.b.y - w.a.y) / wl);
            let mut cuts: Vec<(f32, f32, bool)> = Vec::new();
            for ps in it.passages.iter().filter(|p| matches!(p.kind, PassageKind::Doorway | PassageKind::InnerDoorGap) && (p.bottom_z - fz).abs() < 0.05) {
                let c = ps.centre();
                if sim::map::dist_seg(c, w.a, w.b) > INNER_WALL_HALF_M + 0.05 {
                    continue;
                }
                let s0 = (c.x - w.a.x) * u.x + (c.y - w.a.y) * u.y;
                cuts.push((s0 - ps.half_width_m, s0 + ps.half_width_m, ps.kind == PassageKind::InnerDoorGap));
            }
            cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut at = 0.0;
            let piece = |g: &mut Geo, s0: f32, s1: f32| {
                if s1 - s0 > 0.02 {
                    let m = MapVec2::new(w.a.x + u.x * (s0 + s1) * 0.5, w.a.y + u.y * (s0 + s1) * 0.5);
                    g.colour(tone(&look::PAVEMENT, 0.9));
                    g.cuboid(to_bevy(m, fz + (ceil - fz) * 0.5), Vec3::new(s1 - s0, ceil - fz, INNER_WALL_HALF_M * 2.0), yaw_of(w.a, w.b));
                }
            };
            for (c0, c1, closed) in cuts {
                piece(&mut g, at, c0.max(at));
                let door_top = (fz + 2.0).min(ceil);
                let m = MapVec2::new(w.a.x + u.x * (c0 + c1) * 0.5, w.a.y + u.y * (c0 + c1) * 0.5);
                if closed {
                    g.colour(tone(&look::FENCE_WOOD, 1.05));
                    g.cuboid(to_bevy(m, fz + 0.015 + (door_top - fz - 0.015) * 0.5), Vec3::new(c1 - c0, door_top - fz - 0.015, 0.05), yaw_of(w.a, w.b));
                }
                if door_top < ceil {
                    g.colour(tone(&look::PAVEMENT, 0.9));
                    g.cuboid(to_bevy(m, (door_top + ceil) * 0.5), Vec3::new(c1 - c0, ceil - door_top, INNER_WALL_HALF_M * 2.0), yaw_of(w.a, w.b));
                }
                at = c1;
            }
            piece(&mut g, at, wl);
        }
        // Stairs up from this level: one block per step.
        for st in it.passages.iter().filter(|p| p.kind == PassageKind::Stair && (p.bottom_z - fz).abs() < 0.05) {
            let steps = ((st.rise_m.abs() / 0.18).round() as usize).max(2);
            let yaw = yaw_of(st.a, st.b);
            for k in 0..steps {
                let t0 = k as f32 / steps as f32;
                let t1 = (k + 1) as f32 / steps as f32;
                let top = st.floor_at(t1);
                let m = lerp(st.a, st.b, (t0 + t1) * 0.5);
                g.colour(if k % 2 == 0 { tone(&look::FENCE_WOOD, 0.95) } else { tone(&look::FENCE_WOOD, 0.85) });
                let bottom = st.bottom_z.min(top);
                g.cuboid(to_bevy(m, (bottom + top) * 0.5), Vec3::new(st.length() / steps as f32, (top - bottom).max(0.02), st.half_width_m * 2.0), yaw);
            }
        }
        for f in it.furniture.iter().filter(|f| f.level as usize == li) {
            furniture(&mut g, f, fz);
        }
        // Food.
        for s in it.stashes.iter().filter(|s| s.level as usize == li) {
            let at = |dy: f32| to_bevy(s.pos, s.z + dy);
            match s.kind {
                StashKind::Worktop => {
                    g.colour(candy(255, 196, 70));
                    g.blob(at(0.06), Vec3::splat(0.06), 6);
                    g.colour(candy(232, 72, 90));
                    g.blob(at(0.06) + Vec3::new(0.09, 0.0, 0.03), Vec3::splat(0.05), 6);
                }
                StashKind::PetFood => {
                    g.colour(candy(92, 120, 206));
                    g.taper(at(0.0), Vec3::Y, 0.06, 0.12, 0.1, 8);
                    g.colour(candy(170, 110, 70));
                    g.cuboid(at(0.06), Vec3::new(0.16, 0.01, 0.16), 0.0);
                }
                StashKind::KitchenBin => {}
                StashKind::Fridge => {}
                StashKind::Pantry | StashKind::StoredFeed | StashKind::ShopStock | StashKind::Restaurant => {
                    g.colour(candy(236, 170, 70));
                    g.cuboid(at(0.15), Vec3::new(0.3, 0.3, 0.22), 0.3);
                    g.colour(candy(255, 225, 150));
                    g.cuboid(at(0.36), Vec3::new(0.24, 0.12, 0.2), 0.9);
                }
            }
        }
        // Ways through on this level: a dark hole with a warm lip on the face of a wall or floor.
        for ps in &it.passages {
            let (bz, tz) = (ps.bottom_z, ps.bottom_z + ps.headroom_m);
            if matches!(ps.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::Stair | PassageKind::WallCavity | PassageKind::Duct | PassageKind::JoistGap) {
                continue;
            }
            if bz > ceil + 0.3 || tz < fz - 0.3 {
                continue;
            }
            let c = ps.b;
            let face = sim::map::nearest_on_boundary(&inner, c).0;
            let near_wall = sim::map::nearest_on_boundary(&inner, c).1 < 0.5;
            let w = (ps.gap_w_cm / 100.0).clamp(0.04, 1.0);
            let h = (ps.gap_h_cm / 100.0).clamp(0.02, 1.0);
            if ps.kind.is_shaft() || ps.kind == PassageKind::Register {
                // A hole in the floor or ceiling.
                let y = if bz < fz + 0.3 && bz > fz - 0.3 { fz + 0.008 } else { ceil - 0.01 };
                g.colour(sw(&look::GAP_RIM));
                g.cuboid(to_bevy(ps.centre(), y), Vec3::new(w + 0.06, 0.012, w + 0.06), yaw_of(ps.a, ps.b));
                g.colour(ink());
                g.cuboid(to_bevy(ps.centre(), y + 0.004), Vec3::new(w, 0.012, w), yaw_of(ps.a, ps.b));
            } else if near_wall {
                let y = bz.max(fz) + h * 0.5;
                let yaw = {
                    let (q, _) = sim::map::nearest_on_boundary(&inner, c);
                    let n = inner.len();
                    let k = (0..n).min_by(|&i, &j| sim::map::dist_seg(q, inner[i], inner[(i + 1) % n]).total_cmp(&sim::map::dist_seg(q, inner[j], inner[(j + 1) % n]))).unwrap_or(0);
                    yaw_of(inner[k], inner[(k + 1) % n])
                };
                g.colour(sw(&look::GAP_RIM));
                g.cuboid(to_bevy(face, y), Vec3::new(w + 0.05, h + 0.05, 0.02), yaw);
                g.colour(ink());
                g.cuboid(to_bevy(face, y), Vec3::new(w, h, 0.03), yaw);
                g.colour(sw(&look::WAY_IN));
                g.cuboid(to_bevy(face, bz.max(fz) + 0.005), Vec3::new(w * 0.6, 0.01, 0.035), yaw);
            }
        }
        // Ducts run under the ceiling of a basement: draw them from below.
        if l.kind == LevelKind::Basement {
            for ps in it.passages.iter().filter(|p| p.kind == PassageKind::Duct && (p.bottom_z - l.ceiling_z).abs() < 0.3) {
                g.colour(tone(&look::ROAD, 1.1));
                g.cuboid(to_bevy(ps.centre(), l.ceiling_z - 0.12), Vec3::new(ps.length(), 0.24, ps.half_width_m * 2.0 + 0.04), yaw_of(ps.a, ps.b));
            }
        }
        // In the attic, the underside of the roof.
        if l.kind == LevelKind::Attic {
            if let Some(r) = pitched_roof(b) {
                let pts: Vec<MapVec2> = sample_grid(&b.footprint, 0.6);
                g.colour(tone(&look::FENCE_WOOD, 0.7));
                for p in pts {
                    let y = r.height_at(p) - ROOF_THICK_M;
                    if y > fz + 0.05 {
                        g.cuboid(to_bevy(p, y), Vec3::new(0.62, 0.02, 0.62), 0.0);
                    }
                }
            }
        }
    }
    g
}

/// Points on a grid of `step` inside a polygon.
fn sample_grid(poly: &[MapVec2], step: f32) -> Vec<MapVec2> {
    let (lo, hi) = sim::map::bbox(poly);
    let mut v = Vec::new();
    let mut y = lo.y + step * 0.5;
    while y < hi.y {
        let mut x = lo.x + step * 0.5;
        while x < hi.x {
            let p = MapVec2::new(x, y);
            if sim::map::point_in_polygon(p, poly) {
                v.push(p);
            }
            x += step;
        }
        y += step;
    }
    v
}

/// Rebuild the interior mesh when the animal at `p` (feet at `z`) changes building or level.
pub fn update_indoor(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mat: Handle<StandardMaterial>,
    shown: &mut IndoorShown,
    map: &MapData,
    p: MapVec2,
    z: f32,
) {
    let key = inside_of(map, p, z);
    if key == shown.key {
        return;
    }
    if let Some(e) = shown.entity.take() {
        commands.entity(e).despawn();
    }
    shown.key = key;
    if let Some((bi, li)) = key {
        let g = interior_geo(map, bi, li);
        shown.triangles = g.triangles();
        if !g.is_empty() {
            let it = map.interior_of(bi).expect("interior");
            let l = it.levels[li];
            // A room has its own light: warm, from under the level's ceiling over the building's middle, no shadows
            // (the house's own roof would put everything in shade, and the style's shade is blue).
            let (lo, hi) = sim::map::bbox(&map.buildings[bi].footprint);
            let c = MapVec2::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5);
            let span = (hi.x - lo.x).max(hi.y - lo.y);
            let ceil = if l.kind == LevelKind::Attic { l.floor_z + 1.2 } else { l.ceiling_z - 0.2 };
            let e = commands
                .spawn((StyleRole(MatRole::Map), NotShadowCaster, Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(mat)))
                .with_children(|p| {
                    p.spawn((
                        PointLight { color: Color::srgb(1.0, 0.86, 0.66), intensity: 90_000.0 * (span / 10.0).clamp(1.0, 4.0), range: span.max(8.0) * 1.2, shadow_maps_enabled: false, ..default() },
                        Transform::from_translation(to_bevy(c, ceil)),
                    ));
                })
                .id();
            shown.entity = Some(e);
        }
        let it: &Interior = map.interior_of(bi).expect("interior");
        let room = it.room_at(li, p).map_or("no room", |r| r.kind.name());
        println!("sandbox: inside building {bi} ({:?}), level {li} ({:?}), {room}; interior {} triangles", map.buildings[bi].kind, it.levels[li].kind, shown.triangles);
    }
}

/// What the HUD says about the store the animal is in or next to (within 12 m of its walls): its name, chain,
/// category and whether it is open at `hour` (a Wednesday).
pub fn store_line(map: &MapData, p: MapVec2, z: f32, hour: f32) -> Option<String> {
    let _ = z;
    let minute = (hour.rem_euclid(24.0) * 60.0) as u16;
    let (bi, _) = (0..map.buildings.len())
        .filter(|&bi| !map.stores_in(bi).is_empty())
        .map(|bi| (bi, if sim::map::point_in_polygon(p, &map.buildings[bi].footprint) { 0.0 } else { sim::map::dist_to_boundary(&map.buildings[bi].footprint, p) }))
        .filter(|(_, d)| *d <= 12.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let st = map.stores_in(bi);
    let s = st.iter().find(|s| matches!(s.category, sim::map::StoreCategory::Supermarket | sim::map::StoreCategory::Department)).unwrap_or(&st[0]);
    let name = if s.name.is_empty() { s.category.name().to_string() } else { s.name.clone() };
    let chain = if s.brand.is_empty() || s.brand == s.name { String::new() } else { format!(" ({})", s.brand) };
    let open = s.hours.open_at(2, minute);
    let (o, c) = s.hours.days[2];
    let when = if open { format!("open until {:02}:{:02}", (c / 60) % 24, c % 60) } else if c > o { format!("closed, opens {:02}:{:02}", o / 60, o % 60) } else { "closed today".to_string() };
    let more = if st.len() > 1 { format!(", +{} more in the building", st.len() - 1) } else { String::new() };
    Some(format!("{name}{chain}: {}, {when}{more}", s.category.name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_interior_of_a_us_suburb_draws_and_stays_inside_its_building() {
        let f = mapgen::usfixtures::find("us-bayview-wi").unwrap();
        let (m, _, _) = mapgen::usfixtures::build(f, mapgen::fill::DEFAULT_SEED).unwrap();
        let mut total = 0;
        for it in &m.interiors {
            let bi = it.building as usize;
            let g = interior_geo(&m, bi, it.levels.len() - 1);
            assert!(!g.is_empty(), "building {bi} draws something");
            let (lo, hi) = g.bounds().unwrap();
            let (blo, bhi) = sim::map::bbox(&m.buildings[bi].footprint);
            assert!(lo.x >= blo.x - 0.6 && hi.x <= bhi.x + 0.6 && -hi.z >= blo.y - 0.6 && -lo.z <= bhi.y + 0.6, "building {bi}: drawn inside its footprint's box");
            total += g.triangles();
        }
        assert!(total / m.interiors.len().max(1) < 20_000, "a house's interior stays small: {} triangles on average", total / m.interiors.len().max(1));
    }

    #[test]
    fn the_animal_is_inside_the_building_it_stands_in() {
        let mut m = sim::map::test_map();
        mapgen::interior::add_interiors(&mut m, 3);
        let b = &m.buildings[0];
        let it = m.interior_of(0).unwrap();
        let c = sim::map::bbox(&b.footprint);
        let mid = MapVec2::new((c.0.x + c.1.x) * 0.5, (c.0.y + c.1.y) * 0.5);
        let g = it.levels.iter().position(|l| l.kind == LevelKind::Storey).unwrap();
        assert_eq!(inside_of(&m, mid, it.levels[g].floor_z), Some((0, g)));
        assert_eq!(inside_of(&m, mid, roof_height(b, mid) + 0.01), None, "on the roof is not inside");
        assert_eq!(inside_of(&m, MapVec2::new(100.0, 60.0), 0.0), None);
    }
}
