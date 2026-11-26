//! Styles: the whole look of the world as data. A [`Style`] is a palette (tints on the vertex colours the
//! geometry carries), material parameters, lighting scales and post effects. The active one is the
//! [`ActiveStyle`] resource; changing it re-skins everything at once, with no mesh rebuilt, because meshes
//! carry only neutral vertex colours and every material is reached through a [`StyleRole`].
//!
//! To add a style, write one `Style` value and register it (see `crates/traverse/README.md`). The shipped styles
//! live in `styles.rs`; `look.rs` holds the palette the style guide fixes.

use bevy::anti_alias::fxaa::Fxaa;
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::pbr::ScreenSpaceAmbientOcclusion;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::view::{ColorGrading, Msaa};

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
    /// Lit windows, porch lights and signs: unlit, their brightness follows the time of day (`lighting.rs`).
    Lit,
    /// Lamp bulbs: unlit, brightness follows the time of day.
    Glow,
    /// Pools of warm light on the ground: additive, fade out by day.
    Pools,
    /// The sky dome, sun, moon and stars: unlit, no fog, colour follows the time of day.
    Sky,
}

impl MatRole {
    /// Roles that belong to the world (scenery and sky), as opposed to creatures.
    pub fn is_world(self) -> bool {
        !matches!(self, MatRole::Creature | MatRole::Eye)
    }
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
    /// The sky dome at its top, as a multiple of the horizon colour (0.38 grey = the original dome).
    pub sky_zenith: Color,
}

#[derive(Clone, Debug)]
pub struct MaterialParams {
    pub map_roughness: f32,
    pub map_reflectance: f32,
    pub creature_roughness: f32,
    /// A flat glow added to animal and person bodies so they stay readable in shadow and at night (linear grey; 0 = none).
    pub creature_glow: f32,
    pub water_roughness: f32,
    pub water_reflectance: f32,
}

/// Scales on the time-of-day lighting in `lighting.rs`.
#[derive(Clone, Debug)]
pub struct LightingParams {
    pub sun_scale: f32,
    pub ambient_scale: f32,
    /// Extra multiplier on ambient light at full night (blended in as daylight falls); 1 = none.
    pub night_ambient_scale: f32,
    /// Multipliers on the sun/moon colour and on the ambient colour (white = unchanged).
    pub sun_tint: Color,
    pub ambient_tint: Color,
    /// Fog visibility multiplier (above 1 = clearer air).
    pub fog_scale: f32,
    pub shadows: bool,
}

/// Display transform before the style post pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The engine default (TonyMcMapface: desaturates highlights).
    Standard,
    /// Keeps hue and saturation (SomewhatBoringDisplayTransform): what flat pastel colour needs.
    Neutral,
}

/// Ink lines where depth jumps (needs the post pass).
#[derive(Clone, Debug)]
pub struct Outline {
    pub colour: Color,
    /// 0 = no outline.
    pub strength: f32,
    pub width_px: f32,
    /// Relative second difference of depth that counts as an edge (smaller = more lines).
    pub threshold: f32,
    /// Lines fade out between these distances, metres.
    pub fade_near_m: f32,
    pub fade_far_m: f32,
}

/// Soft toon steps on luminance (needs the post pass).
#[derive(Clone, Debug)]
pub struct Ramp {
    /// 0 = off.
    pub steps: f32,
    /// Width of each step's soft edge, 0 (hard) to 0.5 (a plain gradient).
    pub softness: f32,
    /// 0 = untouched, 1 = fully stepped.
    pub mix: f32,
    /// The darkest step's luminance as a fraction of the brightest, so shade stays soft, never black (0 = none).
    pub floor: f32,
}

/// Colour gradient by luminance, shadow lift and paper grain (needs the post pass).
#[derive(Clone, Debug)]
pub struct Grade {
    pub shade: Color,
    pub shade_amount: f32,
    pub light: Color,
    pub light_amount: f32,
    /// Shadows are pulled toward this colour...
    pub lift: Color,
    /// ...this far.
    pub lift_amount: f32,
    pub grain: f32,
}

#[derive(Clone, Debug)]
pub struct PostEffects {
    pub bloom: f32,
    /// 1 = unchanged, 0 = grey.
    pub saturation: f32,
    /// Exposure offset in stops.
    pub exposure: f32,
    pub tone: Tone,
    /// Screen-space ambient occlusion radius in metres (`None` = off). Needs depth and normal prepasses.
    pub ssao: Option<f32>,
    pub outline: Outline,
    pub ramp: Ramp,
    pub grade: Grade,
}

impl PostEffects {
    /// Does this style need the post pass (and so depth as a texture, so no MSAA)?
    pub fn post_pass(&self) -> bool {
        self.outline.strength > 0.0
            || self.ramp.steps > 0.0
            || self.grade.shade_amount > 0.0
            || self.grade.light_amount > 0.0
            || self.grade.lift_amount > 0.0
            || self.grade.grain > 0.0
    }
    /// Does it need MSAA off (the pass reads depth; SSAO reads depth and normals)?
    pub fn needs_no_msaa(&self) -> bool {
        self.post_pass() || self.ssao.is_some()
    }
    /// The uniform the pass reads.
    pub fn uniform(&self) -> super::post::StylePost {
        let v = |c: Color, a: f32| {
            let l = c.to_linear();
            Vec4::new(l.red, l.green, l.blue, a)
        };
        let (o, r, g) = (&self.outline, &self.ramp, &self.grade);
        super::post::StylePost {
            outline: v(o.colour, o.strength),
            edge: Vec4::new(o.width_px, o.threshold, o.fade_near_m, o.fade_far_m),
            ramp: Vec4::new(r.steps, r.softness, r.mix, g.grain),
            shade: v(g.shade, g.shade_amount),
            light: v(g.light, g.light_amount),
            lift: v(g.lift, g.lift_amount),
            misc: Vec4::new(0.05, self.post_pass() as u32 as f32, super::post::SKY_CUT_M, r.floor),
        }
    }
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

/// The style the game starts in. Changing it is the whole switch: `ActiveStyle::default` reads it.
pub const DEFAULT_STYLE_ID: &str = "toon";

pub(super) const NEUTRAL: Color = Color::WHITE;

/// A linear-RGB colour; as a tint it multiplies, so 1 is "no change".
pub(super) fn lin(r: f32, g: f32, b: f32) -> Color {
    Color::linear_rgb(r, g, b)
}

impl Style {
    /// Everything neutral: the engine's plain realistic render, the game's look before the soft styles. Every other
    /// style starts from this and changes fields. `the_realism_style_is_the_look_the_game_always_had` pins it.
    pub fn realism() -> Style {
        Style {
            id: "realism",
            label: "Realism (old default)",
            palette: Palette {
                map_tint: NEUTRAL,
                creature_tint: NEUTRAL,
                water_tint: NEUTRAL,
                sky_mix: NEUTRAL,
                sky_amount: 0.0,
                sky_zenith: lin(0.38, 0.38, 0.38),
            },
            materials: MaterialParams {
                map_roughness: 0.92,
                map_reflectance: 0.1,
                creature_roughness: 0.95,
                creature_glow: 0.0,
                water_roughness: 0.12,
                water_reflectance: 0.6,
            },
            lighting: LightingParams {
                sun_scale: 1.0,
                ambient_scale: 1.0,
                night_ambient_scale: 1.0,
                sun_tint: NEUTRAL,
                ambient_tint: NEUTRAL,
                fog_scale: 1.0,
                shadows: true,
            },
            post: PostEffects {
                bloom: 0.12,
                saturation: 1.0,
                exposure: 0.0,
                tone: Tone::Standard,
                ssao: None,
                outline: Outline { colour: Color::BLACK, strength: 0.0, width_px: 1.0, threshold: 0.2, fade_near_m: 60.0, fade_far_m: 200.0 },
                ramp: Ramp { steps: 0.0, softness: 0.1, mix: 0.0, floor: 0.0 },
                grade: Grade {
                    shade: NEUTRAL,
                    shade_amount: 0.0,
                    light: NEUTRAL,
                    light_amount: 0.0,
                    lift: Color::BLACK,
                    lift_amount: 0.0,
                    grain: 0.0,
                },
            },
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
        StyleRegistry { styles: super::styles::all() }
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
        ActiveStyle(StyleRegistry::default().get(DEFAULT_STYLE_ID).cloned().expect("the default style is registered"))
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

pub(super) fn mul(c: Color, k: Color) -> Color {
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
            mat.emissive = LinearRgba::gray(m.creature_glow);
        }
        MatRole::Eye => {}
        // The time-of-day systems own the colour of these; the style owns what kind of material they are.
        MatRole::Lit | MatRole::Glow => {
            mat.unlit = true;
            mat.fog_enabled = true;
        }
        MatRole::Pools => {
            mat.unlit = true;
            mat.alpha_mode = AlphaMode::Add;
            mat.fog_enabled = true;
            mat.cull_mode = None;
        }
        MatRole::Sky => {
            mat.unlit = true;
            mat.fog_enabled = false;
            mat.cull_mode = None;
        }
    }
}

/// Every world material is made here, by the active style: a fresh `StandardMaterial` skinned for `role`.
pub fn make_material(style: &Style, role: MatRole) -> StandardMaterial {
    let mut m = StandardMaterial::default();
    match role {
        MatRole::Pools => m.base_color = Color::linear_rgba(1.0, 1.0, 1.0, 0.0),
        MatRole::Sky => m.base_color = Color::BLACK,
        _ => m.base_color = Color::WHITE,
    }
    skin(&mut m, role, style);
    m
}

/// Which style made (and currently skins) each world material, so a test, or a debugging session, can ask whether
/// anything in the world slipped past the style.
#[derive(Resource, Default, Debug)]
pub struct StyleLedger {
    pub made: std::collections::HashMap<AssetId<StandardMaterial>, (&'static str, MatRole)>,
}

impl StyleLedger {
    /// Make a material for `role` under `style`, add it to `mats` and record it.
    pub fn make(&mut self, mats: &mut Assets<StandardMaterial>, style: &Style, role: MatRole) -> Handle<StandardMaterial> {
        let h = mats.add(make_material(style, role));
        self.made.insert(h.id(), (style.id, role));
        h
    }
}

/// Re-skin every styled material when the style changes, and skin new ones as they appear. On a change it also
/// sets the camera's post effects: bloom, grading, display transform, MSAA, SSAO, FXAA and the style post pass.
#[allow(clippy::type_complexity)]
pub fn apply_style(
    style: Res<ActiveStyle>,
    all: Query<(&StyleRole, &MeshMaterial3d<StandardMaterial>)>,
    fresh: Query<(&StyleRole, &MeshMaterial3d<StandardMaterial>), Added<StyleRole>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut cam: Query<(Entity, &mut Bloom, &mut ColorGrading, &mut Tonemapping, &mut Msaa), With<FollowCamera>>,
    mut commands: Commands,
    mut ledger: ResMut<StyleLedger>,
) {
    if style.is_changed() {
        for v in ledger.made.values_mut() {
            v.0 = style.0.id;
        }
        for (role, h) in &all {
            if let Some(mut m) = mats.get_mut(&h.0) {
                skin(&mut m, role.0, &style.0);
            }
        }
        let post = &style.0.post;
        for (e, mut bloom, mut grading, mut tone, mut msaa) in &mut cam {
            bloom.intensity = post.bloom;
            grading.global.post_saturation = post.saturation;
            grading.global.exposure = post.exposure;
            *tone = match post.tone {
                Tone::Standard => Tonemapping::TonyMcMapface,
                Tone::Neutral => Tonemapping::SomewhatBoringDisplayTransform,
            };
            *msaa = if post.needs_no_msaa() { Msaa::Off } else { Msaa::Sample4 };
            let mut cmd = commands.entity(e);
            cmd.insert(post.uniform());
            match post.ssao {
                Some(radius) => {
                    cmd.insert(ScreenSpaceAmbientOcclusion { radius, ..default() });
                }
                None => {
                    cmd.remove::<(ScreenSpaceAmbientOcclusion, DepthPrepass, NormalPrepass)>();
                }
            }
            if post.needs_no_msaa() {
                cmd.insert(Fxaa::default());
            } else {
                cmd.remove::<Fxaa>();
            }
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
    // Ambient is scaled by `ambient_scale`, and more by `night_ambient_scale` as the daylight goes.
    s.ambient *= style.lighting.ambient_scale * (1.0 + (style.lighting.night_ambient_scale - 1.0) * (1.0 - s.daylight));
    s.light_colour = mul(s.light_colour, style.lighting.sun_tint);
    s.ambient_colour = mul(s.ambient_colour, style.lighting.ambient_tint);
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
