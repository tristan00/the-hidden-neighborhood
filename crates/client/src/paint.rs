
use bevy::prelude::*;

use crate::engine::look::{self, Swatch};

fn lin(c: Color) -> LinearRgba {
    c.to_linear()
}

pub fn sw(s: &Swatch) -> Color {
    s.colour()
}

pub fn tone(s: &Swatch, k: f32) -> Color {
    let c = lin(s.colour());
    Color::linear_rgb((c.red * k).min(1.0), (c.green * k).min(1.0), (c.blue * k).min(1.0))
}

pub fn candy(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let (x, y) = (lin(a), lin(b));
    Color::linear_rgb(x.red + (y.red - x.red) * t, x.green + (y.green - x.green) * t, x.blue + (y.blue - x.blue) * t)
}

pub fn shade(c: Color, k: f32) -> Color {
    let l = lin(c);
    let (r, g, b) = (l.red * k, l.green * k, l.blue * k);
    Color::linear_rgb(r.min(1.0), g.min(1.0), b.min(1.0))
}

pub fn water() -> Color {
    look::WATER.colour()
}

pub fn grass(k: f32) -> Color {
    let s = crate::season::now();
    shade(mix(mix(sw(&look::GRASS_LIT), candy(140, 128, 86), s.dormant * 0.85), candy(150, 138, 84), s.dry * 0.42), k)
}

pub fn ink() -> Color {
    sw(&look::INK)
}

pub fn raw(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

pub fn roof_variant(n: usize, v: f32) -> Color {
    let k = 0.9 + v * 0.2;
    
    match n % 5 {
        0 => tone(&look::WALL_CORAL, 0.36 * k),
        1 => tone(&look::WALL_PERIWINKLE, 0.38 * k),
        2 => tone(&look::WALL_BUTTER, 0.4 * k),
        3 => tone(&look::GRASS_SHADE, 0.45 * k),
        _ => mix(tone(&look::WALL_CORAL, 0.32 * k), tone(&look::WALL_PERIWINKLE, 0.34 * k), 0.5),
    }
}

pub fn flat_roof(n: usize, v: f32) -> Color {
    let k = 0.92 + v * 0.16;
    real(&[(214, 214, 210), (178, 176, 172), (150, 148, 146), (196, 188, 176), (226, 226, 222)], n as u32, k)
}

fn real(list: &[(u8, u8, u8)], n: u32, k: f32) -> Color {
    let (r, g, b) = list[n as usize % list.len()];
    let f = |c: u8| (c as f32 * k).min(255.0) as u8;
    candy(f(r), f(g), f(b))
}

pub fn facade(wall: sim::map::WallKind, region: &str, n: u32, v: f32) -> Color {
    use sim::map::WallKind;
    let k = 0.94 + v * 0.1;
    match wall {
        WallKind::Brick => match region {
            "uk_ireland" | "europe_central" => real(&[(138, 80, 66), (124, 74, 64), (152, 92, 74), (108, 68, 60), (176, 148, 116), (134, 92, 78)], n, k),
            _ => real(&[(150, 88, 72), (140, 96, 80), (160, 102, 82), (122, 76, 66), (180, 152, 120), (148, 112, 94)], n, k),
        },
        WallKind::Wood => real(
            &[(238, 236, 228), (232, 222, 196), (196, 198, 194), (150, 162, 174), (164, 174, 146), (206, 194, 160), (198, 176, 144), (118, 56, 48), (72, 86, 110), (92, 94, 98), (178, 186, 196)],
            n,
            k,
        ),
        WallKind::Plaster => match region {
            "na_west" => real(&[(234, 222, 196), (214, 194, 160), (196, 170, 132), (224, 204, 168), (204, 202, 194), (238, 236, 228), (214, 162, 132), (184, 188, 160), (228, 190, 160), (190, 168, 146)], n, k),
            "europe_central" | "uk_ireland" => real(&[(240, 238, 232), (234, 226, 210), (238, 222, 168), (218, 178, 112), (228, 198, 188), (208, 208, 204), (226, 214, 190)], n, k),
            "au_east" | "au_south" | "nz" => real(&[(236, 230, 216), (214, 200, 176), (198, 196, 188), (226, 214, 190), (178, 168, 150)], n, k),
            _ => real(&[(234, 222, 196), (214, 194, 160), (238, 236, 228), (208, 208, 204), (228, 198, 188), (226, 214, 190)], n, k),
        },
        WallKind::Stone => real(&[(186, 176, 160), (164, 158, 150), (206, 196, 176), (150, 142, 132)], n, k),
        WallKind::Concrete => real(&[(196, 194, 188), (176, 174, 170), (214, 210, 200), (160, 160, 158)], n, k),
        WallKind::Glass => real(&[(120, 148, 170), (96, 120, 140), (140, 164, 180)], n, k),
        WallKind::Metal => real(&[(200, 204, 206), (170, 176, 180), (226, 228, 226)], n, k),
    }
}

pub fn commercial(wall: sim::map::WallKind, region: &str, n: u32, v: f32) -> Color {
    use sim::map::WallKind;
    let k = 0.94 + v * 0.1;
    match wall {
        WallKind::Brick | WallKind::Stone | WallKind::Concrete => facade(wall, region, n, v),
        _ => match region {
            "na_east" | "na_west" => real(&[(216, 200, 170), (198, 182, 156), (226, 220, 206), (184, 178, 168), (206, 170, 132), (232, 228, 218)], n, k),
            _ => real(&[(236, 234, 228), (212, 210, 204), (226, 216, 196), (190, 190, 188)], n, k),
        },
    }
}

pub fn wall_rgb(rgb: [u8; 3], wall: sim::map::WallKind) -> Color {
    let (r, g, b) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);
    let l = 0.3 * r + 0.59 * g + 0.11 * b;
    let chroma = r.max(g).max(b) - r.min(g).min(b);
    let max_c = match wall {
        sim::map::WallKind::Brick | sim::map::WallKind::Stone | sim::map::WallKind::Concrete => 78.0,
        _ => 88.0,
    };
    let scale = if chroma > max_c { max_c / chroma } else { 1.0 };
    let target = l.clamp(68.0, 224.0);
    let f = |c: f32| (target + (c - l) * scale).clamp(40.0, 240.0) as u8;
    candy(f(r), f(g), f(b))
}

pub fn photo_roof(rgb: [u8; 3]) -> Color {
    let (r, g, b) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);
    let l = 0.3 * r + 0.59 * g + 0.11 * b;
    let target = l * 0.74 - (l - 140.0).max(0.0) * 0.3;
    let f = |c: f32| (target + (c - l) * 0.85).clamp(0.0, 255.0) as u8;
    candy(f(r), f(g), f(b))
}

pub fn roof_for(region: &str, material: Option<area::RoofMaterial>, n: u32, v: f32) -> Color {
    use area::RoofMaterial as M;
    let k = 0.9 + v * 0.2;
    let f = |c: f32| (c * k).min(255.0) as u8;
    let charcoal = candy(f(92.0), f(94.0), f(104.0));
    let brown = candy(f(118.0), f(100.0), f(88.0));
    let slate = candy(f(96.0), f(106.0), f(126.0));
    let terracotta = candy(f(160.0), f(92.0), f(66.0));
    let red_tile = candy(f(124.0), f(72.0), f(56.0));
    match material {
        Some(M::ClayTile) => return if n.is_multiple_of(3) { red_tile } else { terracotta },
        Some(M::Metal) => return [candy(f(84.0), f(122.0), f(104.0)), candy(f(120.0), f(128.0), f(136.0)), candy(f(70.0), f(96.0), f(128.0))][n as usize % 3],
        Some(M::Slate) => return slate,
        Some(M::Wood) => return brown,
        Some(M::Bitumen) => return charcoal,
        Some(M::Glass) => return candy(60, 72, 78),
        Some(M::Green) => return grass(0.8),
        Some(M::Shingle | M::Other) | None => {}
    }
    match region {
        "na_east" | "na_west" => [charcoal, brown, slate, charcoal, mix(brown, charcoal, 0.5)][n as usize % 5],
        "uk_ireland" => [slate, slate, mix(slate, charcoal, 0.5)][n as usize % 3],
        "europe_central" => [charcoal, slate, mix(slate, charcoal, 0.5)][n as usize % 3],
        "au_east" | "au_south" | "nz" => [charcoal, mix(tone(&look::GRASS_SHADE, 0.45 * k), charcoal, 0.4)][n as usize % 2],
        _ => roof_variant(n as usize, v),
    }
}
