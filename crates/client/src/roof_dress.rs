
use bevy::prelude::Vec3;
use sim::map::{nearest_on_boundary, pitched_roof, roof_height, Building, BuildingKind, Vec2 as MapVec2};
use sim::motion::world::point_in_polygon;

use crate::geom::to_bevy;

pub const ROOF_VARIANTS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceKind {
    Chimney,
    Vent,
    Unit,
    Skylight,
}

#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub kind: PieceKind,
    pub centre: Vec3,
    pub size: Vec3,
    pub yaw: f32,
}

#[derive(Clone, Debug)]
pub struct RoofPlan {
    pub variant: usize,
    pub pieces: Vec<Piece>,
}

fn hash(x: f32, y: f32, salt: u32) -> u32 {
    let mut h = (x * 7.31).to_bits() ^ (y * 3.17).to_bits().rotate_left(13) ^ salt.wrapping_mul(0x9E37_79B9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}

fn unit(h: u32) -> f32 {
    (h % 1000) as f32 / 1000.0
}

fn centroid(poly: &[MapVec2]) -> MapVec2 {
    let n = poly.len() as f32;
    MapVec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

fn spot(poly: &[MapVec2], seed: u32, margin: f32, avoid: &[MapVec2]) -> Option<MapVec2> {
    let cen = centroid(poly);
    let reach = (area(poly).sqrt() * 0.5).max(2.0);
    let a0 = unit(seed) * std::f32::consts::TAU;
    for k in 0..14 {
        let (r, a) = if k == 0 { (0.0, 0.0) } else { (reach * (0.1 + 0.9 * k as f32 / 14.0), a0 + k as f32 * 2.4) };
        let p = MapVec2::new(cen.x + r * a.cos(), cen.y + r * a.sin());
        if point_in_polygon(p, poly)
            && nearest_on_boundary(poly, p).1 >= margin
            && avoid.iter().all(|q| (q.x - p.x).hypot(q.y - p.y) >= 1.6)
        {
            return Some(p);
        }
    }
    None
}

fn area(poly: &[MapVec2]) -> f32 {
    let mut s = 0.0;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        s += a.x * b.y - b.x * a.y;
    }
    s.abs() * 0.5
}

fn add(bd: &Building, pieces: &mut Vec<Piece>, used: &mut Vec<MapVec2>, kind: PieceKind, p: MapVec2, size: Vec3, lift: f32, yaw: f32) {
    let base = roof_height(bd, p);
    pieces.push(Piece { kind, centre: to_bevy(p, base + lift + size.y * 0.5), size, yaw });
    used.push(p);
}

pub fn plan(bd: &Building, idx: usize) -> RoofPlan {
    let cen = centroid(&bd.footprint);
    let seed = hash(cen.x, cen.y, 17 + idx as u32);
    let variant = (seed >> 6) as usize % ROOF_VARIANTS;
    let roof = pitched_roof(bd);
    let mut pieces = Vec::new();
    if !bd.roof_faces.is_empty() || bd.kind == BuildingKind::Greenhouse { return RoofPlan { variant, pieces }; }
    let mut used: Vec<MapVec2> = Vec::new();
    let big = area(&bd.footprint) > 28.0;
    match roof {
        Some(r) => {
            let (r0, r1) = if matches!(r.form, sim::map::RoofForm::Hip | sim::map::RoofForm::HalfHip | sim::map::RoofForm::Mansard | sim::map::RoofForm::Pyramid) { r.hip_ridge() } else { r.ridge_ends() };
            let t0 = 0.25 + 0.5 * unit(seed >> 8);
            let at = |t: f32| MapVec2::new(r0.x + (r1.x - r0.x) * t, r0.y + (r1.y - r0.y) * t);
            let inset = |p: MapVec2| point_in_polygon(p, &bd.footprint) && nearest_on_boundary(&bd.footprint, p).1 >= 0.45;
            let Some(q) = [t0, 0.5, 0.3, 0.7, 0.15, 0.85].into_iter().map(at).find(|p| inset(*p)) else {
                return RoofPlan { variant, pieces };
            };
            if bd.kind == BuildingKind::House {
                let base = roof_height(bd, q);
                pieces.push(Piece { kind: PieceKind::Chimney, centre: to_bevy(q, base + 0.3), size: Vec3::new(0.6, 1.5, 0.6), yaw: 0.0 });
            } else {
                let base = roof_height(bd, q);
                pieces.push(Piece { kind: PieceKind::Vent, centre: to_bevy(q, base + 0.4), size: Vec3::new(0.32, 0.9, 0.32), yaw: 0.0 });
            }
        }
        None => {
            let primary = if big { seed >> 3 & 3 } else { (seed >> 3 & 1) * 2 };
            let yaw = unit(seed >> 11) * 0.6 - 0.3;
            if let Some(p) = spot(&bd.footprint, seed >> 2, 1.0, &used) {
                match primary {
                    0 => add(bd, &mut pieces, &mut used, PieceKind::Skylight, p, Vec3::new(1.5, 0.04, 1.0), 0.0, yaw),
                    1 => add(bd, &mut pieces, &mut used, PieceKind::Chimney, p, Vec3::new(0.7, 1.7, 0.7), -0.2, 0.0),
                    2 => add(bd, &mut pieces, &mut used, PieceKind::Vent, p, Vec3::new(0.34, 0.9, 0.34), 0.0, 0.0),
                    _ => {
                        if bd.height > 3.5 && big {
                            add(bd, &mut pieces, &mut used, PieceKind::Unit, p, Vec3::new(1.6, 0.9, 1.1), 0.0, yaw)
                        } else {
                            add(bd, &mut pieces, &mut used, PieceKind::Vent, p, Vec3::new(0.34, 0.9, 0.34), 0.0, 0.0)
                        }
                    }
                }
            }
            let extra = if seed >> 13 & 1 == 1 { 1 } else { 0 } + ((area(&bd.footprint) / 90.0) as u32).min(5);
            for k in 0..extra {
                let s2 = seed.rotate_left(5 * k + 3);
                if let Some(p) = spot(&bd.footprint, s2 >> 5, 0.8, &used) {
                    if k % 3 == 1 {
                        add(bd, &mut pieces, &mut used, PieceKind::Skylight, p, Vec3::new(1.5, 0.04, 1.0), 0.0, unit(s2 >> 9) * 0.6 - 0.3);
                    } else {
                        add(bd, &mut pieces, &mut used, PieceKind::Vent, p, Vec3::new(0.3, 0.7, 0.3), 0.0, 0.0);
                    }
                }
            }
        }
    }
    RoofPlan { variant, pieces }
}
