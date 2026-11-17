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

/// The deeper roof colour for wall family `n` (a different family from the wall it sits on).
pub fn roof(n: u32, v: f32) -> Color {
    let s = match n % 3 {
        0 => &look::WALL_PERIWINKLE,
        1 => &look::WALL_CORAL,
        _ => &look::WALL_BUTTER,
    };
    shade(tone(s, 0.74 + v * 0.08), 1.0)
}

/// Ink as a vertex colour (the darkest anything is).
pub fn ink() -> Color {
    sw(&look::INK)
}

/// A colour for the unlit layers (lit windows, signs, lamp bulbs): their materials are not tinted, so it is used as it is.
pub fn raw(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}
