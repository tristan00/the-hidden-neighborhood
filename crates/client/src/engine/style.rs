
use bevy::anti_alias::fxaa::Fxaa;
use bevy::core_pipeline::prepass::{DepthPrepass, NormalPrepass};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::pbr::ScreenSpaceAmbientOcclusion;
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::view::{ColorGrading, Msaa};

use crate::camera::FollowCamera;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MatRole {
    Map,
    Water,
    Creature,
    Eye,
    Lit,
    Glow,
    Pools,
    Sky,
}

impl MatRole {
    pub fn is_world(self) -> bool {
        !matches!(self, MatRole::Creature | MatRole::Eye)
    }
}

#[derive(Component, Clone, Copy, Debug)]
pub struct StyleRole(pub MatRole);

#[derive(Clone, Debug)]
pub struct Palette {
    pub map_tint: Color,
    pub creature_tint: Color,
    pub water_tint: Color,
    pub sky_mix: Color,
    pub sky_amount: f32,
    pub sky_zenith: Color,
}

#[derive(Clone, Debug)]
pub struct MaterialParams {
    pub map_roughness: f32,
    pub map_reflectance: f32,
    pub creature_roughness: f32,
    pub creature_glow: f32,
    pub water_roughness: f32,
    pub water_reflectance: f32,
}

#[derive(Clone, Debug)]
pub struct LightingParams {
    pub sun_scale: f32,
    pub ambient_scale: f32,
    pub night_ambient_scale: f32,
    pub sun_tint: Color,
    pub ambient_tint: Color,
    pub fog_scale: f32,
    pub shadows: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Standard,
    Neutral,
}

#[derive(Clone, Debug)]
pub struct Outline {
    pub colour: Color,
    pub strength: f32,
    pub width_px: f32,
    pub threshold: f32,
    pub fade_near_m: f32,
    pub fade_far_m: f32,
}

#[derive(Clone, Debug)]
pub struct Ramp {
    pub steps: f32,
    pub softness: f32,
    pub mix: f32,
    pub floor: f32,
}

#[derive(Clone, Debug)]
pub struct Grade {
    pub shade: Color,
    pub shade_amount: f32,
    pub light: Color,
    pub light_amount: f32,
    pub lift: Color,
    pub lift_amount: f32,
    pub grain: f32,
}

#[derive(Clone, Debug)]
pub struct PostEffects {
    pub bloom: f32,
    pub saturation: f32,
    pub exposure: f32,
    pub tone: Tone,
    pub ssao: Option<f32>,
    pub outline: Outline,
    pub ramp: Ramp,
    pub grade: Grade,
}

impl PostEffects {
    pub fn post_pass(&self) -> bool {
        self.outline.strength > 0.0
            || self.ramp.steps > 0.0
            || self.grade.shade_amount > 0.0
            || self.grade.light_amount > 0.0
            || self.grade.lift_amount > 0.0
            || self.grade.grain > 0.0
    }
    pub fn needs_no_msaa(&self) -> bool {
        self.post_pass() || self.ssao.is_some()
    }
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

pub const DEFAULT_STYLE_ID: &str = "place";

pub(super) const NEUTRAL: Color = Color::WHITE;

pub(super) fn lin(r: f32, g: f32, b: f32) -> Color {
    Color::linear_rgb(r, g, b)
}

impl Style {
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
    pub fn next_after(&self, id: &str) -> &Style {
        let i = self.styles.iter().position(|s| s.id == id).map_or(0, |i| i + 1);
        &self.styles[i % self.styles.len()]
    }
}

#[derive(Resource, Clone, Debug)]
pub struct ActiveStyle(pub Style);

impl Default for ActiveStyle {
    fn default() -> Self {
        ActiveStyle(StyleRegistry::default().get(DEFAULT_STYLE_ID).cloned().expect("the default style is registered"))
    }
}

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

#[derive(Resource, Default, Debug)]
pub struct StyleLedger {
    pub made: std::collections::HashMap<AssetId<StandardMaterial>, (&'static str, MatRole)>,
}

impl StyleLedger {
    pub fn make(&mut self, mats: &mut Assets<StandardMaterial>, style: &Style, role: MatRole) -> Handle<StandardMaterial> {
        let h = mats.add(make_material(style, role));
        self.made.insert(h.id(), (style.id, role));
        h
    }
}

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

pub fn styled_sky(mut s: crate::lighting::Sky, style: &Style) -> crate::lighting::Sky {
    s.illuminance *= style.lighting.sun_scale;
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
