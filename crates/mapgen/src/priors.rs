
use sim::map::{BuildingKind, FenceMaterial, WallKind};

pub fn height(kind: BuildingKind, storeys: Option<f32>) -> f32 {
    if let Some(s) = storeys.filter(|s| *s > 0.0) {
        return (s.floor().max(1.0) * 3.0 + 1.0).clamp(2.5, 300.0);
    }
    match kind {
        BuildingKind::House => 7.0,
        BuildingKind::Terrace => 9.0,
        BuildingKind::Apartments => 15.0,
        BuildingKind::Shop | BuildingKind::Restaurant => 5.0,
        BuildingKind::School => 9.0,
        BuildingKind::Shed | BuildingKind::Greenhouse => 2.5,
        BuildingKind::Garage => 3.0,
        BuildingKind::Other => 6.0,
    }
}

fn hash01(x: f32, y: f32, salt: u64) -> f64 {
    let mut h = ((x * 3.1).floor() as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((y * 2.3).floor() as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ salt;
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    (h % 10_000) as f64 / 10_000.0
}

pub fn wall(kind: BuildingKind, lat: f64, lon: f64, cx: f32, cy: f32) -> WallKind {
    if kind == BuildingKind::Greenhouse { return WallKind::Glass; }
    let flats = kind == BuildingKind::Apartments;
    let us = (24.0..50.0).contains(&lat) && (-125.0..-66.0).contains(&lon);
    let mix: [f64; 4] = if us {
        if (37.0..49.0).contains(&lat) && (-117.0..-104.0).contains(&lon) {
            [0.55, 0.3, 0.13, 0.02]
        } else if lon < -104.0 && lat >= 42.0 {
            [0.05, 0.85, 0.1, 0.0]
        } else if lon < -104.0 {
            [0.05, 0.12, 0.83, 0.0]
        } else if lat >= 41.0 && lon > -74.0 {
            [0.1, 0.85, 0.02, 0.03]
        } else if lat < 37.0 && lon < -97.5 {
            [0.6, 0.1, 0.3, 0.0]
        } else if lat < 37.0 {
            [0.75, 0.2, 0.05, 0.0]
        } else {
            [0.27, 0.53, 0.15, 0.05]
        }
    } else if (41.0..72.0).contains(&lat) && (-141.0..-52.0).contains(&lon) {
        [0.35, 0.6, 0.05, 0.0]
    } else if (51.25..51.6).contains(&lat) && (-2.8..-2.2).contains(&lon) {
        [0.25, 0.0, 0.35, 0.4]
    } else if (49.8..61.0).contains(&lat) && (-11.0..2.0).contains(&lon) {
        [0.8, 0.02, 0.15, 0.03]
    } else if (50.6..54.0).contains(&lat) && (2.5..7.5).contains(&lon) {
        [0.92, 0.0, 0.08, 0.0]
    } else if (51.5..56.0).contains(&lat) && (7.5..15.0).contains(&lon) {
        [0.55, 0.0, 0.45, 0.0]
    } else if (43.0..44.4).contains(&lat) && (0.6..2.4).contains(&lon) {
        [0.45, 0.0, 0.5, 0.05]
    } else if (35.0..72.0).contains(&lat) && (-10.0..45.0).contains(&lon) {
        [0.05, 0.0, 0.85, 0.1]
    } else if lat < -10.0 && lon > 110.0 {
        [0.65, 0.25, 0.1, 0.0]
    } else {
        [0.4, 0.3, 0.3, 0.0]
    };
    let plaster_town = mix[2] >= 0.5;
    if !matches!(kind, BuildingKind::House | BuildingKind::Terrace) && !flats {
        return match kind {
            BuildingKind::Restaurant | BuildingKind::School | BuildingKind::Other | BuildingKind::Garage if plaster_town => WallKind::Plaster,
            _ => kind.default_wall(),
        };
    }
    if flats && us && !plaster_town && mix[0] >= 0.25 {
        return WallKind::Brick;
    }
    if flats && plaster_town {
        return WallKind::Plaster;
    }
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

pub fn clay_tile_country(lat: f64, lon: f64) -> bool {
    let california = (32.5..42.0).contains(&lat) && (-124.5..-114.1).contains(&lon);
    let southwest = (31.3..37.3).contains(&lat) && (-115.0..-103.0).contains(&lon);
    let texas = ((25.8..29.9).contains(&lat) && (-100.5..-96.5).contains(&lon)) || ((31.3..32.2).contains(&lat) && (-106.7..-104.0).contains(&lon));
    let florida = (24.4..31.0).contains(&lat) && (-87.7..-79.8).contains(&lon);
    california || southwest || texas || florida
}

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

pub fn fence_material(region: &str, h: f32, front: bool, walled: bool) -> FenceMaterial {
    let low = h < 1.45;
    if walled {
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

pub fn barrier_height(m: FenceMaterial) -> f32 {
    match m {
        FenceMaterial::Hedge => 1.4,
        FenceMaterial::ChainLink | FenceMaterial::Metal => 1.2,
        _ => 1.5,
    }
}
