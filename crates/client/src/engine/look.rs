//! The game's look (the `toon` style): its palette and shared numbers, in code so the
//! game's style uses them and the guide cannot drift from them. `the_style_guide_lists_every_palette_entry_and_value`
//! fails if a swatch, tint or number here is missing from the guide, or the default style stops using them.
//!
//! Two kinds of entry. A [`Swatch`] is an absolute colour (sRGB hex): the colours the world, sky and ink are
//! meant to read as, which the world-style task authors the map's vertex colours towards. A [`Tint`] is a
//! multiplier (linear RGB, 1 = no change) the style applies to whatever the geometry carries.

use bevy::prelude::*;

/// An absolute colour: what a thing should read as under the default style.
pub struct Swatch {
    pub name: &'static str,
    pub hex: &'static str,
    pub role: &'static str,
}

impl Swatch {
    pub fn colour(&self) -> Color {
        Color::from(Srgba::hex(self.hex).expect("a valid hex colour"))
    }
}

/// A multiplier on a colour (linear RGB).
pub struct Tint {
    pub name: &'static str,
    pub rgb: [f32; 3],
    pub role: &'static str,
}

impl Tint {
    pub fn colour(&self) -> Color {
        Color::linear_rgb(self.rgb[0], self.rgb[1], self.rgb[2])
    }
}

const fn swatch(name: &'static str, hex: &'static str, role: &'static str) -> Swatch {
    Swatch { name, hex, role }
}
const fn tint(name: &'static str, rgb: [f32; 3], role: &'static str) -> Tint {
    Tint { name, rgb, role }
}

// --- Swatches: ink, ground, walls, water, sky, glow, gaps ---------------------------------------------------------
pub const INK: Swatch = swatch("INK", "#3F284F", "every outline; the deepest any colour may go (never black)");
pub const GRASS_LIT: Swatch = swatch("GRASS_LIT", "#B4E37A", "grass and parks in light");
pub const GRASS_SHADE: Swatch = swatch("GRASS_SHADE", "#5FA58B", "the same grass in shade: bluer, not darker grey");
pub const PAVEMENT: Swatch = swatch("PAVEMENT", "#FFF1D8", "pavements, kerbs, steps, roof-edge caps");
pub const ROAD: Swatch = swatch("ROAD", "#C0B6BD", "road surface (lilac grey, the quietest colour on the map)");
pub const WALL_PERIWINKLE: Swatch = swatch("WALL_PERIWINKLE", "#ABB7DC", "walls, cool family");
pub const WALL_CORAL: Swatch = swatch("WALL_CORAL", "#E78E90", "walls, warm family (brick)");
pub const WALL_BUTTER: Swatch = swatch("WALL_BUTTER", "#F2D58A", "walls, light family (render, stone)");
pub const FENCE_WOOD: Swatch = swatch("FENCE_WOOD", "#E0AD87", "wooden fences; hedges use GRASS_SHADE");
pub const WATER: Swatch = swatch("WATER", "#6CC4D0", "ponds, puddles, canals");
pub const CANOPY: Swatch = swatch("CANOPY", "#58B968", "tree crowns and bushes in light");
pub const SKY_HORIZON: Swatch = swatch("SKY_HORIZON", "#CFE3FF", "day sky at the horizon");
pub const SKY_TOP: Swatch = swatch("SKY_TOP", "#78BEFF", "day sky overhead");
pub const WINDOW_GLASS: Swatch = swatch("WINDOW_GLASS", "#85AAED", "unlit window glass by day");
pub const WINDOW_GLOW: Swatch = swatch("WINDOW_GLOW", "#FFD27A", "lit windows and lamps at night: the warmest, brightest thing");
pub const GAP_RIM: Swatch = swatch("GAP_RIM", "#FFF1D8", "the lit lip of a gap an animal can pass");
pub const WAY_IN: Swatch = swatch("WAY_IN", "#FFC857", "a small warm accent inside a gap an animal can pass; used nowhere else");

pub const SWATCHES: &[&Swatch] = &[
    &INK,
    &GRASS_LIT,
    &GRASS_SHADE,
    &PAVEMENT,
    &ROAD,
    &WALL_PERIWINKLE,
    &WALL_CORAL,
    &WALL_BUTTER,
    &FENCE_WOOD,
    &WATER,
    &CANOPY,
    &SKY_HORIZON,
    &SKY_TOP,
    &WINDOW_GLASS,
    &WINDOW_GLOW,
    &GAP_RIM,
    &WAY_IN,
];

// --- Tints: what the style does to light and colour ---------------------------------------------------------------
pub const MAP_TINT: Tint = tint("MAP_TINT", [1.4, 1.32, 1.3], "multiplies the map's vertex colours: brighter, a touch warm");
pub const ANIMAL_TINT: Tint = tint("ANIMAL_TINT", [1.35, 1.28, 1.22], "multiplies animal and person colours: lighter than the world around them");
pub const WATER_TINT: Tint = tint("WATER_TINT", [0.9, 1.4, 1.7], "multiplies water: cool and clear");
pub const SUN_TINT: Tint = tint("SUN_TINT", [1.0, 0.96, 0.88], "the sun is warm cream; the moon keeps its blue under the same tint");
pub const AMBIENT_TINT: Tint = tint("AMBIENT_TINT", [0.95, 0.98, 1.05], "sky light fills shade with blue");
pub const SKY_MIX: Tint = tint("SKY_MIX", [0.9, 1.0, 1.15], "the clear colour is pulled towards this product by SKY_PULL");
pub const SKY_ZENITH: Tint = tint("SKY_ZENITH", [0.55, 0.70, 1.0], "the dome's top as a multiple of its horizon colour: deeper and bluer overhead");
pub const SHADE: Tint = tint("SHADE", [0.95, 0.96, 1.03], "shadows lean blue-violet");
pub const LIGHT: Tint = tint("LIGHT", [1.05, 1.0, 0.94], "highlights lean warm");
pub const LIFT: Tint = tint("LIFT", [0.15, 0.1, 0.3], "the colour dark areas are pulled toward: violet, never grey or black");

pub const TINTS: &[&Tint] =
    &[&MAP_TINT, &ANIMAL_TINT, &WATER_TINT, &SUN_TINT, &AMBIENT_TINT, &SKY_MIX, &SKY_ZENITH, &SHADE, &LIGHT, &LIFT];

// --- Shared numbers -----------------------------------------------------------------------------------------------
/// Soft steps of light. Four: lit, half-lit, shade, deep shade.
pub const RAMP_STEPS: f32 = 4.0;
/// Width of each step's soft edge (0 = hard, 0.5 = gradient).
pub const RAMP_SOFTNESS: f32 = 0.14;
/// The ramp mixes this far into the picture; the rest stays smooth.
pub const RAMP_MIX: f32 = 0.85;
/// Darkest step as a fraction of the brightest, in daylight: shade is soft, never black.
pub const RAMP_FLOOR: f32 = 0.5;
/// Outline width in pixels at 720p-1080p.
pub const OUTLINE_PX: f32 = 1.0;
/// Relative depth second-difference that draws a line (smaller = more lines).
pub const OUTLINE_THRESHOLD: f32 = 0.1;
/// Lines fade out between these distances, metres: the near street is inked, the far city is not.
pub const OUTLINE_FADE_NEAR_M: f32 = 45.0;
pub const OUTLINE_FADE_FAR_M: f32 = 170.0;
/// How far the clear colour and fog are pulled to SKY_MIX.
pub const SKY_PULL: f32 = 0.4;
/// Ambient light is this much stronger at night than the realism look's, so the dark stays readable and soft.
pub const NIGHT_AMBIENT: f32 = 2.6;
/// The sun's strength as a multiple of the realism look's. Under 1 so up-facing surfaces (roofs, pavement, road) at
/// midday do not blow out to white while walls stay in their swatch.
pub const DAY_SUN: f32 = 0.72;
/// A flat glow on animals (linear grey) so they stay readable in shade. Small: a flat glow adds the same light to
/// every colour, so at 0.05 black fur (skunk, badger stripes, black cat) rendered mid-grey and the dark markings that
/// tell species apart washed out. The night ambient (`NIGHT_AMBIENT`) keeps them readable after dark.
pub const ANIMAL_GLOW: f32 = 0.008;

/// Every shared number as `NAME = value`, the form the guide uses.
pub fn numbers() -> Vec<(&'static str, f32)> {
    vec![
        ("RAMP_STEPS", RAMP_STEPS),
        ("RAMP_SOFTNESS", RAMP_SOFTNESS),
        ("RAMP_MIX", RAMP_MIX),
        ("RAMP_FLOOR", RAMP_FLOOR),
        ("OUTLINE_PX", OUTLINE_PX),
        ("OUTLINE_THRESHOLD", OUTLINE_THRESHOLD),
        ("OUTLINE_FADE_NEAR_M", OUTLINE_FADE_NEAR_M),
        ("OUTLINE_FADE_FAR_M", OUTLINE_FADE_FAR_M),
        ("SKY_PULL", SKY_PULL),
        ("NIGHT_AMBIENT", NIGHT_AMBIENT),
        ("DAY_SUN", DAY_SUN),
        ("ANIMAL_GLOW", ANIMAL_GLOW),
    ]
}
