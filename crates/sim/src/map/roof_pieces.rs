use super::{centroid, nearest_on_boundary, pitched_roof, point_in_polygon, roof_height, signed_area, Building, BuildingKind, RoofForm, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceKind {
    Chimney,
    Vent,
    Unit,
    Skylight,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoofPiece {
    pub kind: PieceKind,
    pub at: Vec2,
    pub half: Vec2,
    pub lo: f32,
    pub hi: f32,
    pub yaw: f32,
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

fn spot(poly: &[Vec2], seed: u32, margin: f32, avoid: &[RoofPiece]) -> Option<Vec2> {
    let cen = centroid(poly);
    let reach = (signed_area(poly).abs().sqrt() * 0.5).max(2.0);
    let a0 = unit(seed) * std::f32::consts::TAU;
    (0..14).map(|k| {
        let (r, a) = if k == 0 { (0.0, 0.0) } else { (reach * (0.1 + 0.9 * k as f32 / 14.0), a0 + k as f32 * 2.4) };
        Vec2::new(cen.x + r * a.cos(), cen.y + r * a.sin())
    }).find(|p| point_in_polygon(*p, poly) && nearest_on_boundary(poly, *p).1 >= margin && avoid.iter().all(|q| (q.at.x - p.x).hypot(q.at.y - p.y) >= 1.6))
}

pub fn roof_pieces(b: &Building, bi: usize) -> Vec<RoofPiece> {
    let mut out = pieces(b, bi);
    out.retain(|p| p.kind != PieceKind::Vent || !matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage));
    out
}

fn pieces(b: &Building, bi: usize) -> Vec<RoofPiece> {
    let cen = centroid(&b.footprint);
    let seed = hash(cen.x, cen.y, 17 + bi as u32);
    let mut out: Vec<RoofPiece> = Vec::new();
    if b.kind == BuildingKind::Greenhouse || !b.roof_faces.is_empty() && b.kind != BuildingKind::House {
        return out;
    }
    let piece = |kind, at: Vec2, (x, h, y): (f32, f32, f32), lift: f32, yaw: f32| {
        let lo = roof_height(b, at) + lift;
        RoofPiece { kind, at, half: Vec2::new(x * 0.5, y * 0.5), lo, hi: lo + h, yaw }
    };
    let ridge = b.roof_faces.iter().flat_map(|f| &f.vertices).max_by(|a, b| a[2].total_cmp(&b[2]));
    if let Some(v) = ridge {
        let top = Vec2::new(v[0], v[1]);
        let spots = [0.12, 0.3, 0.5, 0.75].map(|t| Vec2::new(top.x + (cen.x - top.x) * t, top.y + (cen.y - top.y) * t));
        out.extend(spots.into_iter().find(|p| point_in_polygon(*p, &b.footprint) && nearest_on_boundary(&b.footprint, *p).1 >= 0.45).map(|q| piece(PieceKind::Chimney, q, (0.6, 1.5, 0.6), -0.45, 0.0)));
        return out;
    }
    let area = signed_area(&b.footprint).abs();
    if let Some(r) = pitched_roof(b) {
        let (r0, r1) = if matches!(r.form, RoofForm::Hip | RoofForm::HalfHip | RoofForm::Mansard | RoofForm::Pyramid) { r.hip_ridge() } else { r.ridge_ends() };
        let at = |t: f32| Vec2::new(r0.x + (r1.x - r0.x) * t, r0.y + (r1.y - r0.y) * t);
        let inset = |p: &Vec2| point_in_polygon(*p, &b.footprint) && nearest_on_boundary(&b.footprint, *p).1 >= 0.45;
        let spots = [0.25 + 0.5 * unit(seed >> 8), 0.5, 0.3, 0.7, 0.15, 0.85];
        out.extend(spots.into_iter().map(at).find(inset).map(|q| match b.kind {
            BuildingKind::House => piece(PieceKind::Chimney, q, (0.6, 1.5, 0.6), -0.45, 0.0),
            _ => piece(PieceKind::Vent, q, (0.32, 0.9, 0.32), -0.05, 0.0),
        }));
        return out;
    }
    let big = area > 28.0;
    let primary = if big { seed >> 3 & 3 } else { (seed >> 3 & 1) * 2 };
    let yaw = unit(seed >> 11) * 0.6 - 0.3;
    if let Some(p) = spot(&b.footprint, seed >> 2, 1.0, &out) {
        out.push(match primary {
            0 => piece(PieceKind::Skylight, p, (1.5, 0.04, 1.0), 0.0, yaw),
            1 => piece(PieceKind::Chimney, p, (0.7, 1.7, 0.7), -0.2, 0.0),
            3 if b.height > 3.5 && big => piece(PieceKind::Unit, p, (1.6, 0.9, 1.1), 0.0, yaw),
            _ => piece(PieceKind::Vent, p, (0.34, 0.9, 0.34), 0.0, 0.0),
        });
    }
    let extra = (seed >> 13 & 1) + ((area / 80.0) as u32).min(6);
    for k in 0..extra {
        let s2 = seed.rotate_left(5 * k + 3);
        if let Some(p) = spot(&b.footprint, s2 >> 5, 0.8, &out) {
            out.push(match k % 3 {
                0 if area > 120.0 && b.height > 3.5 => piece(PieceKind::Unit, p, (1.6, 0.9, 1.1), 0.0, unit(s2 >> 9) * 0.6 - 0.3),
                1 => piece(PieceKind::Skylight, p, (1.5, 0.04, 1.0), 0.0, unit(s2 >> 9) * 0.6 - 0.3),
                _ => piece(PieceKind::Vent, p, (0.3, 0.7, 0.3), 0.0, 0.0),
            });
        }
    }
    out
}
