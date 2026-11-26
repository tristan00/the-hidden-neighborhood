//! What a place's buildings and boundaries are usually like, for what its description leaves unknown: wall
//! materials, roof tile, fence materials, heights. Each is a regional habit; a value the area gives always wins.

use sim::map::{BuildingKind, FenceMaterial, WallKind};

/// A building's height (eave) when nothing measured it: from its storeys, else its kind.
pub fn height(kind: BuildingKind, storeys: Option<f32>) -> f32 {
    if let Some(s) = storeys.filter(|s| *s > 0.0) {
        return (s * 3.0 + 1.0).clamp(2.5, 300.0);
    }
    match kind {
        BuildingKind::House => 7.0,
        BuildingKind::Terrace => 9.0,
        BuildingKind::Apartments => 15.0,
        BuildingKind::Shop | BuildingKind::Restaurant => 5.0,
        BuildingKind::School => 9.0,
        BuildingKind::Shed => 2.5,
        BuildingKind::Garage => 3.0,
        BuildingKind::Other => 6.0,
    }
}

/// A stable number in 0..1 from a footprint's place (spreads choices across a street without a generator).
fn hash01(x: f32, y: f32, salt: u64) -> f64 {
    let mut h = ((x * 3.1).floor() as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((y * 2.3).floor() as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ salt;
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h % 10_000) as f64 / 10_000.0
}

/// The usual walls of a home here, picked per footprint from the place's mix (brick, siding, render, stone).
pub fn wall(kind: BuildingKind, lat: f64, lon: f64, cx: f32, cy: f32) -> WallKind {
    let flats = kind == BuildingKind::Apartments;
    if !matches!(kind, BuildingKind::House | BuildingKind::Terrace) && !flats {
        return kind.default_wall();
    }
    let us = (24.0..50.0).contains(&lat) && (-125.0..-66.0).contains(&lon);
    // Blocks of flats are built like the houses round them, except in North America, where a block is mostly brick.
    if flats && us {
        return WallKind::Brick;
    }
    let mix: [f64; 4] = if us {
        if (37.0..49.0).contains(&lat) && (-117.0..-104.0).contains(&lon) {
            [0.55, 0.3, 0.13, 0.02] // the Mountain West: brick bungalows, siding
        } else if lon < -104.0 && lat >= 42.0 {
            [0.05, 0.85, 0.1, 0.0] // Pacific Northwest
        } else if lon < -104.0 {
            [0.05, 0.12, 0.83, 0.0] // California and the desert Southwest
        } else if lat >= 41.0 && lon > -74.0 {
            [0.1, 0.85, 0.02, 0.03] // New England: clapboard and vinyl
        } else if lat < 37.0 && lon < -97.5 {
            [0.6, 0.1, 0.3, 0.0] // Texas west of Dallas, Oklahoma
        } else if lat < 37.0 {
            [0.75, 0.2, 0.05, 0.0] // the South: brick veneer
        } else {
            [0.27, 0.53, 0.15, 0.05] // the Northeast and Midwest
        }
    } else if (41.0..72.0).contains(&lat) && (-141.0..-52.0).contains(&lon) {
        [0.35, 0.6, 0.05, 0.0] // Canada
    } else if (51.25..51.6).contains(&lat) && (-2.8..-2.2).contains(&lon) {
        [0.25, 0.0, 0.35, 0.4] // Bristol and Bath
    } else if (49.8..61.0).contains(&lat) && (-11.0..2.0).contains(&lon) {
        [0.8, 0.02, 0.15, 0.03] // Britain and Ireland
    } else if (50.6..54.0).contains(&lat) && (2.5..7.5).contains(&lon) {
        [0.92, 0.0, 0.08, 0.0] // the Netherlands and Flanders
    } else if (51.5..56.0).contains(&lat) && (7.5..15.0).contains(&lon) {
        [0.55, 0.0, 0.45, 0.0] // northern Germany
    } else if (43.0..44.4).contains(&lat) && (0.6..2.4).contains(&lon) {
        [0.45, 0.0, 0.5, 0.05] // Toulouse: brick and pink or ochre render
    } else if (35.0..72.0).contains(&lat) && (-10.0..45.0).contains(&lon) {
        [0.05, 0.0, 0.85, 0.1] // the rest of Europe: render
    } else if lat < -10.0 && lon > 110.0 {
        [0.65, 0.25, 0.1, 0.0] // Australia and New Zealand
    } else {
        [0.4, 0.3, 0.3, 0.0]
    };
    let r = hash01(cx, cy, 0);
    let mut acc = 0.0;
    for (k, share) in [WallKind::Brick, WallKind::Wood, WallKind::Plaster, WallKind::Stone].into_iter().zip(mix) {
        acc += share;
        if r < acc {
            return k;
        }
    }
    WallKind::Brick
}

/// Where clay tile is the roof over stucco: California, the desert Southwest, south Texas, Florida.
pub fn clay_tile_country(lat: f64, lon: f64) -> bool {
    let california = (32.5..42.0).contains(&lat) && (-124.5..-114.1).contains(&lon);
    let southwest = (31.3..37.3).contains(&lat) && (-115.0..-103.0).contains(&lon);
    let texas = ((25.8..29.9).contains(&lat) && (-100.5..-96.5).contains(&lon)) || ((31.3..32.2).contains(&lat) && (-106.7..-104.0).contains(&lon));
    let florida = (24.4..31.0).contains(&lat) && (-87.7..-79.8).contains(&lon);
    california || southwest || texas || florida
}

/// Whether a pitched roof no photo saw is clay tile: most stucco houses in the US tile regions; most roofs in
/// Europe and Australia.
pub fn clay_tile(wall: WallKind, lat: f64, lon: f64, cx: f32, cy: f32) -> bool {
    let europe = (35.0..61.0).contains(&lat) && (-11.0..25.0).contains(&lon);
    let australia = (-45.0..-10.0).contains(&lat) && (110.0..155.0).contains(&lon);
    let r = hash01(cx, cy, 811);
    if clay_tile_country(lat, lon) {
        wall == WallKind::Plaster && r >= 0.33
    } else {
        (europe || australia) && r < 0.7
    }
}

/// What a measured fence of unknown material is, by region and height (`front`: within a front yard's reach of a
/// road). In the West back yards are boarded (a low top there is sparse returns on a 6 ft board fence).
pub fn fence_material(region: &str, h: f32, front: bool, walled: bool) -> FenceMaterial {
    let low = h < 1.45;
    if walled {
        // Where lots are walled, a line that stands is a wall, low lines too (Bordeaux audit).
        return FenceMaterial::Stone;
    }
    match region {
        "na_west" if low => FenceMaterial::Wood,
        "na_east" if low => if front { FenceMaterial::Wood } else { FenceMaterial::ChainLink },
        "uk_ireland" if low && front && h < 1.2 => FenceMaterial::Brick,
        "europe_central" if low => if front { FenceMaterial::Metal } else { FenceMaterial::ChainLink },
        "au_east" | "au_south" if low && front => FenceMaterial::Brick,
        _ => FenceMaterial::Wood,
    }
}

/// A barrier's height when no source gives it.
pub fn barrier_height(m: FenceMaterial) -> f32 {
    match m {
        FenceMaterial::Hedge => 1.4,
        FenceMaterial::ChainLink | FenceMaterial::Metal => 1.2,
        _ => 1.5,
    }
}
