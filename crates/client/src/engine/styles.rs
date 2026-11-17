//! The soft cartoon styles. Each is one `Style` value built from [`Style::realism`]; `docs/sandbox/style-guide.md`
//! says which one is the game's look and why, and `docs/sandbox/styles/` shows all of them side by side.

use bevy::prelude::*;

use super::look;
use super::style::Outline;
use super::style::*;

/// Every shipped style, in the order the sandbox's V key cycles them.
pub fn all() -> Vec<Style> {
    vec![toon(), pastel(), painterly(), Style::realism()]
}

fn soft_materials(water_roughness: f32, glow: f32) -> MaterialParams {
    MaterialParams {
        map_roughness: 1.0,
        map_reflectance: 0.02,
        creature_roughness: 1.0,
        creature_glow: glow,
        water_roughness,
        water_reflectance: 0.3,
    }
}

/// A: flat pastel colour, soft ambient light and screen-space ambient occlusion in the creases. Animal Crossing's
/// softness: no lines, no ramp, the shape is read from the soft darkening where things meet.
pub fn pastel() -> Style {
    let mut s = Style::realism();
    s.id = "pastel";
    s.label = "Flat pastel + AO";
    s.palette = Palette {
        map_tint: lin(1.55, 1.45, 1.45),
        creature_tint: lin(1.2, 1.1, 1.1),
        water_tint: lin(1.1, 1.5, 1.7),
        sky_mix: lin(1.0, 0.9, 0.95),
        sky_amount: 0.4,
        sky_zenith: lin(0.7, 0.75, 0.9),
    };
    s.materials = soft_materials(0.35, 0.05);
    s.lighting = LightingParams {
        sun_scale: 0.8,
        ambient_scale: 2.3,
        night_ambient_scale: 2.4,
        sun_tint: lin(1.0, 0.95, 0.88),
        ambient_tint: lin(0.95, 0.9, 1.1),
        fog_scale: 1.0,
        shadows: true,
    };
    s.post.bloom = 0.18;
    s.post.saturation = 1.1;
    s.post.exposure = 0.2;
    s.post.tone = Tone::Neutral;
    s.post.ssao = Some(0.9);
    s.post.grade = Grade {
        shade: lin(0.95, 0.92, 1.08),
        shade_amount: 0.45,
        light: lin(1.04, 1.0, 0.95),
        light_amount: 0.4,
        lift: lin(0.22, 0.16, 0.38),
        lift_amount: 0.05,
        grain: 0.006,
    };
    s
}

/// B: soft toon ramp (four steps with soft edges) and a plum ink line on depth edges. Wind Waker's readability.
/// This is the game's default look; every colour and number in it comes from [`look`], which the style guide lists.
pub fn toon() -> Style {
    let mut s = Style::realism();
    s.id = "toon";
    s.label = "Toon ramp + outlines";
    s.palette = Palette {
        map_tint: look::MAP_TINT.colour(),
        creature_tint: look::ANIMAL_TINT.colour(),
        water_tint: look::WATER_TINT.colour(),
        sky_mix: look::SKY_MIX.colour(),
        sky_amount: look::SKY_PULL,
        sky_zenith: look::SKY_ZENITH.colour(),
    };
    s.materials = soft_materials(0.3, look::ANIMAL_GLOW);
    s.lighting = LightingParams {
        sun_scale: look::DAY_SUN,
        ambient_scale: 1.8,
        night_ambient_scale: look::NIGHT_AMBIENT,
        sun_tint: look::SUN_TINT.colour(),
        ambient_tint: look::AMBIENT_TINT.colour(),
        fog_scale: 1.0,
        shadows: true,
    };
    s.post.bloom = 0.08;
    s.post.saturation = 1.1;
    s.post.exposure = 0.1;
    s.post.tone = Tone::Neutral;
    s.post.ramp = Ramp { steps: look::RAMP_STEPS, softness: look::RAMP_SOFTNESS, mix: look::RAMP_MIX, floor: look::RAMP_FLOOR };
    s.post.outline = Outline {
        colour: look::INK.colour(),
        strength: 1.0,
        width_px: look::OUTLINE_PX,
        threshold: look::OUTLINE_THRESHOLD,
        fade_near_m: look::OUTLINE_FADE_NEAR_M,
        fade_far_m: look::OUTLINE_FADE_FAR_M,
    };
    s.post.grade = Grade {
        shade: look::SHADE.colour(),
        shade_amount: 0.45,
        light: look::LIGHT.colour(),
        light_amount: 0.4,
        lift: look::LIFT.colour(),
        lift_amount: 0.05,
        grain: 0.0,
    };
    s
}

/// C: gradient painterly. Warm light and cool shade blend smoothly by luminance, shadows are coloured not black,
/// the air is thick and tinted, edges are a faint pigment line, and a little paper grain sits over everything.
pub fn painterly() -> Style {
    let mut s = Style::realism();
    s.id = "painterly";
    s.label = "Gradient painterly";
    s.palette = Palette {
        map_tint: lin(1.5, 1.35, 1.22),
        creature_tint: lin(1.4, 1.25, 1.12),
        water_tint: lin(0.95, 1.4, 1.6),
        sky_mix: lin(1.1, 0.85, 0.8),
        sky_amount: 0.55,
        sky_zenith: lin(0.5, 0.55, 0.85),
    };
    s.materials = soft_materials(0.4, 0.05);
    s.lighting = LightingParams {
        sun_scale: 0.85,
        ambient_scale: 2.0,
        night_ambient_scale: 2.4,
        sun_tint: lin(1.1, 0.98, 0.8),
        ambient_tint: lin(0.85, 0.9, 1.2),
        fog_scale: 0.6,
        shadows: true,
    };
    s.post.bloom = 0.3;
    s.post.saturation = 1.05;
    s.post.exposure = 0.1;
    s.post.tone = Tone::Neutral;
    s.post.outline = Outline { colour: lin(0.22, 0.12, 0.10), strength: 0.4, width_px: 1.0, threshold: 0.2, fade_near_m: 25.0, fade_far_m: 90.0 };
    s.post.grade = Grade {
        shade: lin(0.78, 0.82, 1.15),
        shade_amount: 0.6,
        light: lin(1.15, 1.04, 0.84),
        light_amount: 0.55,
        lift: lin(0.2, 0.14, 0.34),
        lift_amount: 0.08,
        grain: 0.012,
    };
    s
}
