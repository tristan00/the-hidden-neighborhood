
use bevy::prelude::*;

use crate::engine::look::{self, Swatch};

fn lin(c: Color) -> LinearRgba {
    c.to_linear()
}

/// Colours are what they are: an sRGB value from the data or from a swatch is the surface's albedo, untinted.
fn divide(c: LinearRgba, _t: [f32; 3]) -> Color {
    Color::linear_rgb(c.red.min(1.0), c.green.min(1.0), c.blue.min(1.0))
}

pub fn sw(s: &Swatch) -> Color {
    divide(lin(s.colour()), look::MAP_TINT.rgb)
}

pub fn tone(s: &Swatch, k: f32) -> Color {
    let c = lin(s.colour());
    divide(LinearRgba::new(c.red * k, c.green * k, c.blue * k, 1.0), look::MAP_TINT.rgb)
}

pub fn candy(r: u8, g: u8, b: u8) -> Color {
    divide(lin(Color::srgb_u8(r, g, b)), look::MAP_TINT.rgb)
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
    divide(lin(look::WATER.colour()), look::WATER_TINT.rgb)
}

pub fn grass(k: f32) -> Color {
    let s = crate::season::now();
    shade(mix(mix(sw(&look::GRASS_LIT), candy(140, 128, 86), s.dormant * 0.85), candy(176, 154, 98), s.dry * 0.85), k)
}

pub fn ink() -> Color {
    sw(&look::INK)
}

pub fn raw(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

pub fn roof_variant(n: usize, v: f32) -> Color {
    let k = 0.9 + v * 0.2;
    let c = match n % 5 {
        0 => tone(&look::WALL_CORAL, 0.36 * k),
        1 => tone(&look::WALL_PERIWINKLE, 0.38 * k),
        2 => tone(&look::WALL_BUTTER, 0.4 * k),
        3 => tone(&look::GRASS_SHADE, 0.45 * k),
        _ => mix(tone(&look::WALL_CORAL, 0.32 * k), tone(&look::WALL_PERIWINKLE, 0.34 * k), 0.5),
    };
    c
}

pub fn flat_roof(n: usize, v: f32) -> Color {
    let k = 0.92 + v * 0.16;
    real(&[(214, 214, 210), (178, 176, 172), (150, 148, 146), (196, 188, 176), (226, 226, 222)], n as u32, k)
}

pub fn roof_brick() -> Color {
    tone(&look::WALL_CORAL, 0.7)
}

pub fn roof_cap() -> Color {
    tone(&look::PAVEMENT, 0.82)
}

pub fn roof_metal() -> Color {
    mix(tone(&look::ROAD, 0.62), tone(&look::WALL_BUTTER, 0.6), 0.35)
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
            "uk_ireland" | "europe_central" => real(&[(150, 78, 62), (128, 72, 60), (170, 96, 72), (112, 66, 58), (196, 160, 120), (140, 90, 74)], n, k),
            _ => real(&[(176, 92, 72), (156, 100, 80), (196, 112, 84), (136, 78, 64), (206, 170, 128), (166, 120, 96)], n, k),
        },
        WallKind::Wood => real(
            &[(238, 236, 228), (232, 222, 196), (196, 198, 194), (150, 162, 174), (164, 174, 146), (226, 206, 146), (198, 176, 144), (146, 62, 52), (72, 86, 110), (92, 94, 98), (178, 186, 196)],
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

pub fn photo_roof(rgb: [u8; 3]) -> Color {
    let (r, g, b) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);
    let l = 0.3 * r + 0.59 * g + 0.11 * b;
    let target = l * 0.74 - (l - 140.0).max(0.0) * 0.3;
    let f = |c: f32| (target + (c - l) * 0.85).clamp(0.0, 255.0) as u8;
    candy(f(r), f(g), f(b))
}

pub fn roof_for(region: &str, clay_tile: bool, metal: bool, n: u32, v: f32) -> Color {
    let k = 0.9 + v * 0.2;
    let f = |c: f32| (c * k).min(255.0) as u8;
    let charcoal = candy(f(92.0), f(94.0), f(104.0));
    let brown = candy(f(118.0), f(100.0), f(88.0));
    let slate = candy(f(96.0), f(106.0), f(126.0));
    let terracotta = candy(f(206.0), f(116.0), f(80.0));
    let red_tile = mix(tone(&look::WALL_CORAL, 0.4 * k), tone(&look::FENCE_WOOD, 0.4 * k), 0.4);
    if clay_tile {
        return if n % 3 == 0 { red_tile } else { terracotta };
    }
    if metal {
        return [candy(f(84.0), f(122.0), f(104.0)), candy(f(120.0), f(128.0), f(136.0)), candy(f(70.0), f(96.0), f(128.0))][n as usize % 3];
    }
    let c = match region {
        "na_east" | "na_west" => [charcoal, brown, slate, charcoal, mix(brown, charcoal, 0.5)][n as usize % 5],
        "uk_ireland" => [slate, slate, mix(slate, charcoal, 0.5)][n as usize % 3],
        "europe_central" => [charcoal, slate, mix(slate, charcoal, 0.5)][n as usize % 3],
        "au_east" | "au_south" | "nz" => [charcoal, mix(tone(&look::GRASS_SHADE, 0.45 * k), charcoal, 0.4)][n as usize % 2],
        _ => return roof_variant(n as usize, v),
    };
    c
}
