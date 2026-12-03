use std::collections::HashMap;
use std::sync::LazyLock;

use bevy::prelude::*;
use serde::Deserialize;

use crate::engine::look::{self, Swatch};

#[derive(Deserialize)]
struct PaintData {
    flat_roof: Vec<[u8; 3]>,
    metal_roof: Vec<[u8; 3]>,
    facade: HashMap<String, Vec<[u8; 3]>>,
}

static DATA: LazyLock<PaintData> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/data/palettes.json")).expect("palettes.json")
});

fn lin(c: Color) -> LinearRgba {
    c.to_linear()
}

pub fn sw(s: &Swatch) -> Color {
    s.colour()
}

pub fn tone(s: &Swatch, k: f32) -> Color {
    shade(s.colour(), k)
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
    Color::linear_rgb((l.red * k).min(1.0), (l.green * k).min(1.0), (l.blue * k).min(1.0))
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

fn real(list: &[[u8; 3]], n: u32, k: f32) -> Color {
    let [r, g, b] = list[n as usize % list.len()];
    let f = |c: u8| (c as f32 * k).min(255.0) as u8;
    candy(f(r), f(g), f(b))
}

pub fn flat_roof(n: usize, v: f32) -> Color {
    real(&DATA.flat_roof, n as u32, 0.92 + v * 0.16)
}

pub fn facade(wall: sim::map::WallKind, region: &str, n: u32, v: f32) -> Color {
    use sim::map::WallKind;
    let key = match wall {
        WallKind::Brick => match region { "uk_ireland" | "europe_central" => "brick_eu", _ => "brick_default" },
        WallKind::Wood => "wood",
        WallKind::Plaster => match region {
            "na_west" => "plaster_na_west",
            "europe_central" | "uk_ireland" => "plaster_eu",
            "au_east" | "au_south" | "nz" => "plaster_au",
            _ => "plaster_default",
        },
        WallKind::Stone => "stone",
        WallKind::Concrete => "concrete",
        WallKind::Glass => "glass",
        WallKind::Metal => "metal",
    };
    real(&DATA.facade[key], n, 0.94 + v * 0.1)
}

pub fn commercial(wall: sim::map::WallKind, region: &str, n: u32, v: f32) -> Color {
    use sim::map::WallKind;
    match wall {
        WallKind::Brick | WallKind::Stone | WallKind::Concrete => facade(wall, region, n, v),
        _ => real(&DATA.facade[if matches!(region, "na_east" | "na_west") { "comm_na" } else { "comm_default" }], n, 0.94 + v * 0.1),
    }
}

pub fn wall_rgb(rgb: [u8; 3], wall: sim::map::WallKind) -> Color {
    let (r, g, b) = (rgb[0] as f32, rgb[1] as f32, rgb[2] as f32);
    let l = 0.3 * r + 0.59 * g + 0.11 * b;
    let chroma = r.max(g).max(b) - r.min(g).min(b);
    let max_c = if matches!(wall, sim::map::WallKind::Brick | sim::map::WallKind::Stone | sim::map::WallKind::Concrete) { 78.0 } else { 88.0 };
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
    let scaled = |r: f32, g: f32, b: f32| candy((r * k).min(255.0) as u8, (g * k).min(255.0) as u8, (b * k).min(255.0) as u8);
    let (charcoal, brown, slate) = (scaled(92.0, 94.0, 104.0), scaled(118.0, 100.0, 88.0), scaled(96.0, 106.0, 126.0));
    match material {
        Some(M::ClayTile) => return if n.is_multiple_of(3) { scaled(124.0, 72.0, 56.0) } else { scaled(160.0, 92.0, 66.0) },
        Some(M::Metal) => return real(&DATA.metal_roof, n, k),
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
