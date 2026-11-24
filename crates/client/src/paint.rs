//! The map's vertex colours, authored from the style guide's swatches (`engine/look.rs`). The default style
//! multiplies every map vertex colour by `MAP_TINT`, so a swatch is divided by that tint here: the colour that
//! reaches the screen, before light, is the swatch. Water has its own tint. Nothing in `world_mesh` writes a raw
//! RGB triple any more; a new colour is a swatch, a `tone` of one or a `mix` of two.

use bevy::prelude::*;

use crate::engine::look::{self, Swatch};

fn lin(c: Color) -> LinearRgba {
    c.to_linear()
}

/// How much brighter than its vertex colour a surface in daylight comes out, on top of the map tint: the sun, the sky
/// fill, the exposure and the grade. Measured on `docs/sandbox/neighbourhood/` (a swatch authored without it renders
/// near white). Authoring divides by it, so the picture reads as the swatch.
pub const LIT_GAIN: f32 = 1.55;

fn divide(c: LinearRgba, t: [f32; 3]) -> Color {
    Color::linear_rgb((c.red / t[0] / LIT_GAIN).min(1.0), (c.green / t[1] / LIT_GAIN).min(1.0), (c.blue / t[2] / LIT_GAIN).min(1.0))
}

/// The vertex colour that reads as `s` once the map tint is applied.
pub fn sw(s: &Swatch) -> Color {
    divide(lin(s.colour()), look::MAP_TINT.rgb)
}

/// `s` scaled in value by `k` (below 1 = deeper, above 1 = lighter), then as a vertex colour.
pub fn tone(s: &Swatch, k: f32) -> Color {
    let c = lin(s.colour());
    divide(LinearRgba::new(c.red * k, c.green * k, c.blue * k, 1.0), look::MAP_TINT.rgb)
}

/// A colour that should read as sRGB `(r, g, b)` (0-255), for the few candy accents (doors, flowers, signs) that
/// are not a swatch. Same rule as `sw`.
pub fn candy(r: u8, g: u8, b: u8) -> Color {
    divide(lin(Color::srgb_u8(r, g, b)), look::MAP_TINT.rgb)
}

/// Blend two vertex colours (linear), `t` = 0 gives `a`.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let (x, y) = (lin(a), lin(b));
    Color::linear_rgb(x.red + (y.red - x.red) * t, x.green + (y.green - x.green) * t, x.blue + (y.blue - x.blue) * t)
}

/// Deeper and bluer, for the shady side of a colour: never grey, never black (the guide's rule).
pub fn shade(c: Color, k: f32) -> Color {
    let l = lin(c);
    let (r, g, b) = (l.red * k * 0.92, l.green * k * 0.94, l.blue * k * 1.08);
    Color::linear_rgb(r.min(1.0), g.min(1.0), b.min(1.0))
}

/// Water: the vertex colour that reads as `WATER` after `WATER_TINT`.
pub fn water() -> Color {
    divide(lin(look::WATER.colour()), look::WATER_TINT.rgb)
}

/// A puddle on a road or path (water layer): darker, wet tarmac with a cool sheen, not pool water, which in daylight
/// reads as a spill of paint.
pub fn puddle() -> Color {
    let road = lin(look::ROAD.colour());
    let water = lin(look::WATER.colour());
    let c = LinearRgba::new(road.red * 0.55 + water.red * 0.12, road.green * 0.55 + water.green * 0.12, road.blue * 0.6 + water.blue * 0.15, 1.0);
    divide(c, look::WATER_TINT.rgb)
}

/// Grass in light, `k` around 1 (0.8 = a darker tuft, 1.0 = lawn).
pub fn grass(k: f32) -> Color {
    tone(&look::GRASS_LIT, k)
}

/// A wall colour: three families alternate, `n` picks the family, `v` (0..1) varies the value a little.
pub fn wall(n: u32, v: f32) -> Color {
    let s = match n % 3 {
        0 => &look::WALL_PERIWINKLE,
        1 => &look::WALL_CORAL,
        _ => &look::WALL_BUTTER,
    };
    tone(s, 0.92 + v * 0.1)
}

/// Ink as a vertex colour (the darkest anything is).
pub fn ink() -> Color {
    sw(&look::INK)
}

/// A colour for the unlit layers (lit windows, signs, lamp bulbs): their materials are not tinted, so it is used as it is.
pub fn raw(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

/// Roof colour variants: terracotta, slate, ochre, sage, plum. All deeper than the walls under them, so a roof reads
/// as a roof and not as a pale slab; `v` (0..1) varies the value a little.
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

/// Chimney brick.
pub fn roof_brick() -> Color {
    tone(&look::WALL_CORAL, 0.7)
}

/// The pale cap of a chimney, vent or unit.
pub fn roof_cap() -> Color {
    tone(&look::PAVEMENT, 0.82)
}

/// Vent pipes and rooftop units: warm lilac grey, never blue.
pub fn roof_metal() -> Color {
    mix(tone(&look::ROAD, 0.62), tone(&look::WALL_BUTTER, 0.6), 0.35)
}

/// A facade colour for a wall material: brick in reds, browns and buff; siding in soft painted colours; render in
/// creams, peaches and pale blues; stone a warm grey. `n` picks the colour, `v` (0..1) varies its value a little. Other
/// materials (shops, offices) keep the three families.
pub fn facade(wall: sim::map::WallKind, n: u32, v: f32) -> Color {
    use sim::map::WallKind;
    let k = 0.94 + v * 0.1;
    match wall {
        WallKind::Brick => {
            // Red, brown, orange-red, dark red-brown and buff brick: warm, never the plum the coral swatch shades to.
            let (r, g, b) = [(190, 104, 84), (164, 112, 88), (206, 122, 92), (146, 86, 72), (214, 178, 136)][n as usize % 5];
            let f = |c: u8| (c as f32 * k).min(255.0) as u8;
            candy(f(r), f(g), f(b))
        }
        WallKind::Wood => match n % 6 {
            0 => tone(&look::WALL_PERIWINKLE, 0.98 * k),
            1 => tone(&look::WALL_BUTTER, 1.0 * k),
            2 => mix(tone(&look::GRASS_SHADE, 1.0 * k), tone(&look::PAVEMENT, 0.9), 0.45),
            3 => tone(&look::PAVEMENT, 0.93 * k),
            4 => mix(tone(&look::ROAD, 1.0 * k), tone(&look::WALL_PERIWINKLE, 0.95), 0.5),
            _ => mix(tone(&look::WALL_BUTTER, 0.95 * k), tone(&look::FENCE_WOOD, 0.95), 0.35),
        },
        WallKind::Plaster => match n % 5 {
            0 => tone(&look::WALL_BUTTER, 1.0 * k),
            1 => tone(&look::PAVEMENT, 0.95 * k),
            2 => mix(tone(&look::WALL_CORAL, 1.0 * k), tone(&look::WALL_BUTTER, 1.0), 0.55),
            3 => mix(tone(&look::WALL_PERIWINKLE, 1.0 * k), tone(&look::PAVEMENT, 0.95), 0.4),
            _ => mix(tone(&look::WALL_BUTTER, 0.92 * k), tone(&look::FENCE_WOOD, 0.95), 0.3),
        },
        WallKind::Stone => mix(tone(&look::ROAD, 0.95 * k), tone(&look::WALL_BUTTER, 0.9 * k), 0.4),
        _ => self::wall(n, v),
    }
}

/// A roof colour for the place and the walls under it: asphalt shingle (charcoal, weathered brown, slate blue) in
/// North America with clay tile over Western stucco; slate and red tile in Britain; terracotta, dark tile and
/// anthracite on the Continent; tile and painted steel in Australia. `region` is the map's region code; `n` picks,
/// `v` (0..1) varies the value. An unknown region keeps the old variants.
pub fn roof_for(region: &str, clay_tile: bool, metal: bool, n: u32, v: f32) -> Color {
    let k = 0.9 + v * 0.2;
    let f = |c: f32| (c * k).min(255.0) as u8;
    // Asphalt shingle and slate: neutral greys and browns (the tinted swatches drift pink on a roof in sun).
    let charcoal = candy(f(92.0), f(94.0), f(104.0));
    let brown = candy(f(118.0), f(100.0), f(88.0));
    let slate = candy(f(96.0), f(106.0), f(126.0));
    let terracotta = candy(f(206.0), f(116.0), f(80.0));
    let red_tile = mix(tone(&look::WALL_CORAL, 0.4 * k), tone(&look::FENCE_WOOD, 0.4 * k), 0.4);
    // The map says whether a roof is clay tile (from the photo's roof colour or a building register); a roof that is
    // not wears the region's other roofing.
    if clay_tile {
        return if n % 3 == 0 { red_tile } else { terracotta };
    }
    // Painted standing seam or zinc.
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
