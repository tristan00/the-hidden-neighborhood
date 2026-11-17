//! Styles: the whole look of the world as data. A [`Style`] is a palette (tints on the vertex colours the
//! geometry carries), material parameters, lighting scales and post effects. The active one is the
//! [`ActiveStyle`] resource; changing it re-skins everything at once, with no mesh rebuilt, because meshes
//! carry only neutral vertex colours and every material is reached through a [`StyleRole`].
//!
//! To add a style, write one `Style` value and register it (see `docs/sandbox/engine.md`).

use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::view::ColorGrading;

use crate::camera::FollowCamera;

/// What a material is for. A style decides how each role looks; geometry and models only name the role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MatRole {
    /// Lit static map surfaces (ground, walls, roofs, props).
    Map,
    Water,
    /// Animal, person and pet bodies (vertex-coloured, lit).
    Creature,
    /// Glowing eyes: emissive, left to the model.
    Eye,
}

/// Put on every mesh entity that uses a styled material.
#[derive(Component, Clone, Copy, Debug)]
pub struct StyleRole(pub MatRole);

/// Multipliers on the vertex colours (linear RGB; white = no change).
#[derive(Clone, Debug)]
pub struct Palette {
    pub map_tint: Color,
    pub creature_tint: Color,
    pub water_tint: Color,
    /// Sky, fog and clear colour are mixed this far towards their product with `sky_mix` (0 = untouched).
    pub sky_mix: Color,
    pub sky_amount: f32,
}

#[derive(Clone, Debug)]
pub struct MaterialParams {
    pub map_roughness: f32,
    pub map_reflectance: f32,
    pub creature_roughness: f32,
    pub water_roughness: f32,
    pub water_reflectance: f32,
}

/// Scales on the time-of-day lighting in `lighting.rs`.
#[derive(Clone, Debug)]
pub struct LightingParams {
    pub sun_scale: f32,
    pub ambient_scale: f32,
    /// Fog visibility multiplier (above 1 = clearer air).
    pub fog_scale: f32,
    pub shadows: bool,
}

#[derive(Clone, Debug)]
pub struct PostEffects {
    pub bloom: f32,
    /// 1 = unchanged, 0 = grey.
    pub saturation: f32,
    /// Exposure offset in stops.
    pub exposure: f32,
}

#[derive(Clone, Debug)]
pub struct Style {
    pub id: &'static str,
    pub label: &'static str,
    pub palette: Palette,
    pub materials: MaterialParams,
    pub lighting: LightingParams,
    pub post: PostEffects,
}

impl Style {
    /// The look the game has always had. Every value here equals what the code did before styles existed.
    pub fn current() -> Style {
        Style {
            id: "current",
            label: "Current",
            palette: Palette {
                map_tint: Color::WHITE,
                creature_tint: Color::WHITE,
                water_tint: Color::WHITE,
                sky_mix: Color::WHITE,
                sky_amount: 0.0,
            },
            materials: MaterialParams {
                map_roughness: 0.92,
                map_reflectance: 0.1,
                creature_roughness: 0.95,
                water_roughness: 0.12,
                water_reflectance: 0.6,
            },
            lighting: LightingParams { sun_scale: 1.0, ambient_scale: 1.0, fog_scale: 1.0, shadows: true },
            post: PostEffects { bloom: 0.12, saturation: 1.0, exposure: 0.0 },
        }
    }

    /// A STUB second look, here to prove the switch and to show where a real one goes: soft pastel, flat and
    /// airy (more ambient, less sun, no shadows, milky sky, desaturated). Not a finished style.
    pub fn pastel_stub() -> Style {
        Style {
            id: "pastel-stub",
            label: "Pastel (stub)",
            palette: Palette {
                map_tint: Color::linear_rgb(1.35, 1.25, 1.35),
                creature_tint: Color::linear_rgb(1.3, 1.2, 1.3),
                water_tint: Color::linear_rgb(1.2, 1.3, 1.5),
                sky_mix: Color::linear_rgb(1.0, 0.82, 0.9),
                sky_amount: 0.5,
            },
            materials: MaterialParams {
                map_roughness: 1.0,
                map_reflectance: 0.02,
                creature_roughness: 1.0,
                water_roughness: 0.3,
                water_reflectance: 0.3,
            },
            lighting: LightingParams { sun_scale: 0.55, ambient_scale: 2.4, fog_scale: 1.0, shadows: false },
            post: PostEffects { bloom: 0.3, saturation: 0.7, exposure: 0.15 },
        }
    }
}

/// Every style the game knows. Add yours with [`StyleRegistry::register`].
#[derive(Resource)]
pub struct StyleRegistry {
    styles: Vec<Style>,
}

impl Default for StyleRegistry {
    fn default() -> Self {
        StyleRegistry { styles: vec![Style::current(), Style::pastel_stub()] }
    }
}

impl StyleRegistry {
    /// Add a style, replacing one with the same id.
    pub fn register(&mut self, style: Style) {
        match self.styles.iter().position(|s| s.id == style.id) {
            Some(i) => self.styles[i] = style,
            None => self.styles.push(style),
        }
    }
    pub fn get(&self, id: &str) -> Option<&Style> {
        self.styles.iter().find(|s| s.id == id)
    }
    pub fn ids(&self) -> Vec<&'static str> {
        self.styles.iter().map(|s| s.id).collect()
    }
    /// The style after `id`, wrapping round.
    pub fn next_after(&self, id: &str) -> &Style {
        let i = self.styles.iter().position(|s| s.id == id).map_or(0, |i| i + 1);
        &self.styles[i % self.styles.len()]
    }
}

/// The style in force. Replace the value to switch; everything follows next frame.
#[derive(Resource, Clone, Debug)]
pub struct ActiveStyle(pub Style);

impl Default for ActiveStyle {
    fn default() -> Self {
        ActiveStyle(Style::current())
    }
}

/// The sandbox key that cycles styles.
pub const STYLE_KEY: KeyCode = KeyCode::KeyV;

pub fn cycle_style_on_key(keys: Res<ButtonInput<KeyCode>>, reg: Res<StyleRegistry>, mut active: ResMut<ActiveStyle>) {
    if keys.just_pressed(STYLE_KEY) {
        let next = reg.next_after(active.0.id).clone();
        println!("style: {}", next.id);
        active.0 = next;
    }
}

fn mul(c: Color, k: Color) -> Color {
    let (a, b) = (c.to_linear(), k.to_linear());
    Color::LinearRgba(LinearRgba::new(a.red * b.red, a.green * b.green, a.blue * b.blue, a.alpha))
}

/// Set a material's look for `role` under `style`. The only place that knows how roles map to parameters.
pub fn skin(mat: &mut StandardMaterial, role: MatRole, style: &Style) {
    let (p, m) = (&style.palette, &style.materials);
    match role {
        MatRole::Map => {
            mat.base_color = p.map_tint;
            mat.perceptual_roughness = m.map_roughness;
            mat.reflectance = m.map_reflectance;
        }
        MatRole::Water => {
            mat.base_color = p.water_tint;
            mat.perceptual_roughness = m.water_roughness;
            mat.reflectance = m.water_reflectance;
        }
        MatRole::Creature => {
            mat.base_color = p.creature_tint;
            mat.perceptual_roughness = m.creature_roughness;
        }
        MatRole::Eye => {}
    }
}

/// Re-skin every styled material when the style changes, and skin new ones as they appear.
pub fn apply_style(
    style: Res<ActiveStyle>,
    all: Query<(&StyleRole, &MeshMaterial3d<StandardMaterial>)>,
    fresh: Query<(&StyleRole, &MeshMaterial3d<StandardMaterial>), Added<StyleRole>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut cam: Query<(&mut Bloom, &mut ColorGrading), With<FollowCamera>>,
) {
    if style.is_changed() {
        for (role, h) in &all {
            if let Some(mut m) = mats.get_mut(&h.0) {
                skin(&mut m, role.0, &style.0);
            }
        }
        for (mut bloom, mut grading) in &mut cam {
            bloom.intensity = style.0.post.bloom;
            grading.global.post_saturation = style.0.post.saturation;
            grading.global.exposure = style.0.post.exposure;
        }
    } else {
        for (role, h) in &fresh {
            if let Some(mut m) = mats.get_mut(&h.0) {
                skin(&mut m, role.0, &style.0);
            }
        }
    }
}

/// Apply a style's lighting and sky parameters to the time-of-day `Sky` (called by `lighting.rs`).
pub fn styled_sky(mut s: crate::lighting::Sky, style: &Style) -> crate::lighting::Sky {
    s.illuminance *= style.lighting.sun_scale;
    s.ambient *= style.lighting.ambient_scale;
    s.fog_visibility *= style.lighting.fog_scale;
    let t = style.palette.sky_amount;
    if t > 0.0 {
        let k = mul(s.clear, style.palette.sky_mix).to_linear();
        let c = s.clear.to_linear();
        s.clear = Color::LinearRgba(LinearRgba::new(
            c.red + (k.red - c.red) * t,
            c.green + (k.green - c.green) * t,
            c.blue + (k.blue - c.blue) * t,
            1.0,
        ));
    }
    s
}
