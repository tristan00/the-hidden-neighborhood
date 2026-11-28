use super::style::*;

/// The one look: the place's own colours under natural light. No tints, no toon ramp, no ink outlines; filmic
/// tonemapping, ambient occlusion and a touch of bloom on lamps and windows.
pub fn all() -> Vec<Style> {
    vec![place()]
}

pub fn place() -> Style {
    let mut s = Style::realism();
    s.id = "place";
    s.label = "The place as it looks";
    s.materials = MaterialParams {
        map_roughness: 0.88,
        map_reflectance: 0.35,
        creature_roughness: 0.85,
        creature_glow: 0.0,
        water_roughness: 0.08,
        water_reflectance: 0.6,
    };
    s.lighting = LightingParams {
        sun_scale: 1.0,
        ambient_scale: 1.9,
        night_ambient_scale: 1.6,
        sun_tint: NEUTRAL,
        ambient_tint: NEUTRAL,
        fog_scale: 1.8,
        shadows: true,
    };
    s.post.bloom = 0.05;
    s.post.saturation = 1.08;
    s.post.exposure = -0.95;
    s.post.tone = Tone::Standard;
    s.post.ssao = Some(0.6);
    s
}
