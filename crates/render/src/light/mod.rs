pub mod lamps;
pub mod moon;
pub mod season;
pub mod occlusion;
mod precip;
pub use lamps::roofed;
pub mod rooms;
pub mod sky;
pub mod weather;

use crate::assets::ModelLibrary;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::material::{self, Table, World};
use crate::TheMap;
use anyhow::Result;
use bevy::anti_alias::taa::TemporalAntiAliasing;
use bevy::camera::{Exposure, Hdr, ShadowLodOrigin};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::atmosphere::ScatteringMedium;
use bevy::light::cluster::GlobalClusterSettings;
use bevy::light::{
    Atmosphere, CascadeShadowConfigBuilder, DirectionalLightShadowMap, EnvironmentMapLight,
    GeneratedEnvironmentMapLight, GlobalAmbientLight, NotShadowCaster, NotShadowReceiver, PointLightShadowMap, ShadowFilteringMethod,
};
use bevy::pbr::{AtmosphereSettings, ContactShadows, DistanceFog, FogFalloff, ScreenSpaceAmbientOcclusion};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension};
use bevy::render::view::{ColorGrading, ColorGradingGlobal, ColorGradingSection, Msaa};
use lamps::LampsDef;
use occlusion::OcclusionDef;
use serde::Deserialize;
use sky::{DaylightDef, ExposureDef, PlanckDef, RenderTime, TimeDef};
use weather::Weather;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SunDef {
    pub outside_lux: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct SkyDef {
    pub falloff_resolution: u32,
    pub phase_resolution: u32,
    pub env_intensity: f64,
    pub cloud_pixels: [usize; 2],
    pub cloud_zenith_gain: f64,
    pub cloud_contrast: f64,
    pub night_lux: f64,
    pub night_colour: [u8; 3],
    pub twilight_glow_gain: f64,
    pub twilight_glow_fade_deg: f64,
    pub twilight_glow_width_deg: f64,
    pub twilight_glow_height_deg: f64,
    pub twilight_glow_rgb: [u8; 3],
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ShadowsDef {
    pub map: u32,
    pub cascades: usize,
    pub first_cascade: f64,
    pub max_distance: f64,
    pub normal_bias: f64,
    #[serde(default = "default_depth_bias")]
    pub depth_bias: f64,
    pub contact_steps: u32,
    pub contact_thickness: f64,
    pub contact_length: f64,
}

fn default_depth_bias() -> f64 {
    0.01
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct FogDef {
    pub colour: [u8; 3],
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct MoodDef {
    pub elevation: Vec<f64>,
    pub exposure: Vec<f64>,
    pub contrast: Vec<f64>,
    pub saturation: Vec<f64>,
    pub warmth: Vec<f64>,
    pub ambient: Vec<f64>,
    pub sky: Vec<f64>,
    pub key: Vec<f64>,
    pub haze_m: Vec<f64>,
    pub key_dusk: [f32; 3],
    pub key_night: [f32; 3],
    pub key_dusk_deg: f64,
    pub key_night_deg: [f64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mood {
    pub exposure: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub warmth: f64,
    pub ambient: f64,
    pub sky: f64,
    pub key: f64,
    pub haze_m: f64,
}

impl MoodDef {
    pub fn at(&self, elevation: f64) -> Mood {
        let x = &self.elevation;
        let hi = x.iter().position(|&e| e >= elevation).unwrap_or(x.len() - 1).max(1);
        let t = ((elevation - x[hi - 1]) / (x[hi] - x[hi - 1])).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        let f = |v: &[f64]| v[hi - 1] + (v[hi] - v[hi - 1]) * t;
        Mood {
            exposure: f(&self.exposure),
            contrast: f(&self.contrast),
            saturation: f(&self.saturation),
            warmth: f(&self.warmth),
            ambient: f(&self.ambient),
            sky: f(&self.sky),
            key: f(&self.key),
            haze_m: f(&self.haze_m),
        }
    }

    fn check(&self) -> Result<()> {
        let n = self.elevation.len();
        anyhow::ensure!(n >= 2 && self.elevation.is_sorted(), "defs/render/light.toml: mood.elevation needs two or more rising values");
        for (k, v) in [("exposure", &self.exposure), ("contrast", &self.contrast), ("saturation", &self.saturation), ("warmth", &self.warmth), ("ambient", &self.ambient), ("sky", &self.sky), ("key", &self.key), ("haze_m", &self.haze_m)] {
            anyhow::ensure!(v.len() == n, "defs/render/light.toml: mood.{k} needs {n} values");
        }
        Ok(())
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LightDef {
    pub mood: MoodDef,
    pub time: TimeDef,
    pub sun: SunDef,
    pub daylight: DaylightDef,
    pub exposure: ExposureDef,
    pub sky: SkyDef,
    pub shadows: ShadowsDef,
    pub occlusion: OcclusionDef,
    pub moon: moon::MoonDef,
    pub season: season::SeasonDef,
    pub fog: FogDef,
    pub lamps: LampsDef,
    pub rooms: rooms::RoomsDef,
    pub planck: PlanckDef,
}

impl LightDef {
    pub fn load() -> Result<LightDef> {
        let d: LightDef = map::defs::load("render/light")?;
        d.mood.check()?;
        Ok(d)
    }
}

#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Conditions {
    pub time: RenderTime,
    pub weather: Weather,
}

#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct Lighting {
    pub elevation: f64,
    pub azimuth: f64,
    pub daylight_lux: f64,
    pub ev100: f64,
    pub lamps_on: bool,
    pub moon: moon::MoonAt,
}

#[derive(Component)]
pub struct Sun;

#[derive(Component)]
pub struct Moon;

#[derive(Component)]
pub struct Cloud(Handle<StandardMaterial>);

#[derive(Component)]
pub struct NightSky { material: Handle<StandardMaterial>, stars: bool, glow_key: Option<i32> }

const TWILIGHT_TINT: [f32; 3] = [0.35, 0.78, 1.85];
const GLOW_STEPS: f64 = 80.0;
const GLOW_COVER: f32 = 0.8;

pub fn twilight_glow(d: &SkyDef, elevation: f64, cloud: f64) -> f64 {
    let risen = (1.0 - elevation / 9.0).clamp(0.0, 1.0);
    d.twilight_glow_gain * risen * (elevation.min(0.0) / d.twilight_glow_fade_deg.max(1e-3)).exp() * (1.0 - cloud.clamp(0.0, 1.0))
}

pub fn glow_lobe(d: &SkyDef, view_el_deg: f32, rel_az_deg: f32) -> f32 {
    let rel = ((rel_az_deg + 180.0).rem_euclid(360.0) - 180.0).abs();
    let across = (rel / d.twilight_glow_width_deg.max(1.0) as f32).min(1.0);
    let az = (std::f32::consts::FRAC_PI_2 * across).cos().powi(2);
    let el = (-view_el_deg.max(0.0) / d.twilight_glow_height_deg.max(1.0) as f32).exp();
    az * el
}

fn glow_rgb(d: &SkyDef) -> [f32; 3] {
    let c = LinearRgba::from(Color::srgb_u8(d.twilight_glow_rgb[0], d.twilight_glow_rgb[1], d.twilight_glow_rgb[2]));
    let lum = (0.2126 * c.red + 0.7152 * c.green + 0.0722 * c.blue).max(1e-4);
    [c.red / lum, c.green / lum, c.blue / lum]
}

pub fn sky_texel(d: &SkyDef, sin_el: f32, rel_az_deg: f32, nightglow: f32, glow: f32) -> [f32; 3] {
    let glow_mul = 0.65 + 1.10 * nightglow;
    let horizon = (1.0 - sin_el).powf(3.2);
    let skyglow = (1.0 - sin_el).powf(6.0);
    let base = [
        0.026 + (0.11 * horizon + 0.16 * skyglow) * glow_mul,
        0.036 + (0.14 * horizon + 0.12 * skyglow) * glow_mul,
        0.068 + (0.22 * horizon + 0.06 * skyglow) * (0.75 + 0.45 * nightglow),
    ];
    if glow <= 0.0 {
        return base;
    }
    let shape = glow_lobe(d, sin_el.asin().to_degrees(), rel_az_deg);
    let cover = 1.0 - GLOW_COVER * shape * glow.min(1.0);
    let rgb = glow_rgb(d);
    [0, 1, 2].map(|c| base[c] * cover + glow * shape * rgb[c] / TWILIGHT_TINT[c])
}

pub fn glow_dome_yaw(sun_azimuth_deg: f64) -> f32 {
    let az = sun_azimuth_deg.to_radians();
    (-az.cos()).atan2(-az.sin()) as f32
}

pub fn plugin(app: &mut App, d: &LightDef, staged: bool) {
    precip::plugin(app, staged);
    app.add_systems(PreStartup, |mut settings: ResMut<bevy::light::cluster::GlobalClusterSettings>| {
        settings.gpu_clustering = None;
    });
    app.insert_resource(DirectionalLightShadowMap { size: d.shadows.map as usize })
        .insert_resource(PointLightShadowMap { size: 1024 })
        .insert_resource(GlobalAmbientLight { brightness: 0.0, color: Color::linear_rgb(0.66, 0.78, 0.96), ..default() })
        .insert_resource(ClearColor(Color::srgb_u8(8, 11, 18)))
        .init_resource::<Lighting>();
    if staged {
        let playing = in_state(crate::AppState::Playing);
        app.add_systems(OnEnter(crate::AppState::Playing), spawn).add_systems(
            PostUpdate,
            (
                follow.run_if(resource_exists::<Conditions>),
                scent_fog.after(follow).run_if(resource_exists::<Conditions>),
                crate::flora::sync_season.after(follow).run_if(resource_exists::<Conditions>),
                rooms::update.after(follow),
                lamps::update_shadows.after(rooms::update),
                lamps::meter.after(lamps::update_shadows),
            )
                .run_if(playing),
        );
    } else {
        app.add_systems(Startup, spawn).add_systems(
            PostUpdate,
            (
                follow.run_if(resource_exists::<Conditions>),
                scent_fog.after(follow).run_if(resource_exists::<Conditions>),
                crate::flora::sync_season.after(follow).run_if(resource_exists::<Conditions>),
                rooms::update.after(follow),
                lamps::update_shadows.after(rooms::update),
                lamps::meter.after(lamps::update_shadows),
            ),
        );
    }
}

pub fn camera(d: &LightDef) -> impl Bundle {
    (
        (Hdr, Tonemapping::AgX, Exposure::default(), ShadowLodOrigin, Msaa::Off, TemporalAntiAliasing::default(), ShadowFilteringMethod::Gaussian),
        ScreenSpaceAmbientOcclusion { constant_object_thickness: d.occlusion.ssao_thickness as f32, ..default() },
        ContactShadows { linear_steps: d.shadows.contact_steps, thickness: d.shadows.contact_thickness as f32, length: d.shadows.contact_length as f32 },
        AtmosphereSettings {
            transmittance_lut_size: UVec2::new(128, 64),
            multiscattering_lut_size: UVec2::new(16, 16),
            sky_view_lut_size: UVec2::new(200, 100),
            aerial_view_lut_size: UVec3::new(16, 16, 16),
            transmittance_lut_samples: 8,
            multiscattering_lut_samples: 8,
            ..default()
        },
        DistanceFog { color: Color::NONE, ..default() },
        Bloom::NATURAL,
        ColorGrading::default(),
    )
}

pub fn plan_camera(d: &LightDef) -> impl Bundle {
    (
        Hdr,
        Tonemapping::AgX,
        Exposure::default(),
        Msaa::Off,
        GeneratedEnvironmentMapLight { intensity: d.sky.env_intensity as f32, ..default() },
        DistanceFog { color: Color::NONE, ..default() },
    )
}

#[derive(Default)]
struct FollowCache {
    sun_entity: Option<Entity>,
    env_key: Option<[i32; 5]>,
    env_img: Option<Handle<Image>>,
}

fn f32_to_f16_bits(v: f32) -> u16 {
    let b = v.to_bits();
    let sign = ((b >> 16) & 0x8000) as u16;
    let exp = ((b >> 23) & 0xff) as i32;
    let mant = b & 0x7fffff;
    if exp == 255 {
        return sign | 0x7c00 | if mant != 0 { 0x0200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 31 {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (mant | 0x800000) >> (1 - e + 13);
        return sign | (m as u16);
    }
    sign | ((e as u16) << 10) | ((mant >> 13) as u16)
}

fn sky_env_cubemap(
    zenith: LinearRgba,
    horizon: LinearRgba,
    ground: LinearRgba,
    sun_dir: Vec3,
    sun_rgb: [f32; 3],
    sun_vis: f32,
) -> Image {
    let sz = 32usize;
    let mut bytes = Vec::with_capacity(6 * sz * sz * 8);
    let cube_dir = |face: usize, u: f32, v: f32| -> Vec3 {
        match face {
            0 => Vec3::new(1.0, -v, -u),
            1 => Vec3::new(-1.0, -v, u),
            2 => Vec3::new(u, 1.0, v),
            3 => Vec3::new(u, -1.0, -v),
            4 => Vec3::new(u, -v, 1.0),
            _ => Vec3::new(-u, -v, -1.0),
        }
        .normalize()
    };
    let z_rgb = Vec3::new(zenith.red, zenith.green, zenith.blue);
    let h_rgb = Vec3::new(horizon.red, horizon.green, horizon.blue);
    let g_rgb = Vec3::new(ground.red, ground.green, ground.blue);
    let s_rgb = Vec3::from(sun_rgb) * (3.5 * sun_vis);
    for face in 0..6 {
        for y in 0..sz {
            let v = (y as f32 + 0.5) / sz as f32 * 2.0 - 1.0;
            for x in 0..sz {
                let u = (x as f32 + 0.5) / sz as f32 * 2.0 - 1.0;
                let dir = cube_dir(face, u, v);
                let mut rgb = if dir.y >= 0.0 {
                    h_rgb.lerp(z_rgb, dir.y.powf(0.55))
                } else {
                    h_rgb.lerp(g_rgb, (-dir.y).powf(0.45))
                };
                if sun_vis > 0.01 {
                    let sd = dir.dot(sun_dir).max(0.0);
                    rgb += s_rgb * (sd.powf(16.0) * 0.18 + sd.powf(96.0) * 0.45);
                }
                for c in [rgb.x.max(0.0), rgb.y.max(0.0), rgb.z.max(0.0), 1.0] {
                    bytes.extend_from_slice(&f32_to_f16_bits(c).to_le_bytes());
                }
            }
        }
    }
    let mut img = Image::new(
        Extent3d { width: sz as u32, height: sz as u32, depth_or_array_layers: 6 },
        TextureDimension::D2,
        bytes,
        TextureFormat::Rgba16Float,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    img.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    img
}

fn sky_image(w: usize, h: usize, data: Vec<u8>, format: TextureFormat) -> Image {
    let mut img = Image::new(
        Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        format,
        bevy::asset::RenderAssetUsages::RENDER_WORLD,
    );
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..Default::default()
    });
    img
}

fn cloud_image(d: &SkyDef) -> Image {
    use rayon::prelude::*;
    let [w, h] = [(d.cloud_pixels[0] * 2).max(1024), (d.cloud_pixels[1] * 2).max(512)];
    let gain = d.cloud_zenith_gain.max(f64::EPSILON) as f32;
    let mut data = vec![0u8; w * h * 4];
    data.par_chunks_mut(w * 4).enumerate().for_each(|(j, row)| {
        let v = (j as f32 + 0.5) / h as f32;
        let theta = std::f32::consts::PI * v;
        let sin_el = theta.cos().max(0.0);
        let cos_el = theta.sin();
        let cie = (3.0 / 7.0) * (1.0 + 2.0 * sin_el);
        let inv_h = 1.0 / (sin_el + 0.18);
        let horizon_fade = ((sin_el - 0.01) / 0.12).clamp(0.0, 1.0);
        for i in 0..w {
            let u = (i as f32 + 0.5) / w as f32;
            let phi = std::f32::consts::TAU * u;
            let px = cos_el * phi.cos() * inv_h * 0.13;
            let pz = cos_el * phi.sin() * inv_h * 0.13;
            let wrap = |x: f32| x.rem_euclid(1.0);
            let wx = (material::noise::fbm(wrap(px), wrap(pz), 4, 4, 3, 29) - 0.5) * 0.22;
            let wz = (material::noise::fbm(wrap(px + 0.37), wrap(pz + 0.61), 4, 4, 3, 53) - 0.5) * 0.22;
            let macro_c = material::noise::fbm(wrap(px + wx), wrap(pz + wz), 5, 5, 4, 17);
            let mid_c = material::noise::fbm(wrap(px * 2.2 + wz), wrap(pz * 2.2 - wx), 7, 7, 3, 71);
            let fine_c = material::noise::fbm(wrap(px * 4.8 - wx * 0.8), wrap(pz * 4.8 + wz * 0.8), 9, 9, 3, 103);
            let billow = (macro_c * 0.50 + mid_c * 0.32 + fine_c * 0.18).clamp(0.0, 1.0);
            let ridge = (1.0 - (billow * 2.0 - 1.0).abs()).powf(1.6) * 0.14;
            let shaped = (billow - 0.5) * 2.65 + ridge;
            let contrast_term = (1.0 + shaped * d.cloud_contrast as f32 * horizon_fade).clamp(0.28, 1.85);
            let l = (cie * contrast_term / gain).clamp(0.0, 1.0);
            let cool = (1.0 - billow).clamp(0.0, 1.0) * 0.28 * horizon_fade;
            let silver = (billow - 0.58).max(0.0) * 0.32 * horizon_fade;
            let r = ((l * (1.0 - cool * 0.82 + silver * 0.35)) * u8::MAX as f32).clamp(0.0, 255.0).round() as u8;
            let g = ((l * (1.0 - cool * 0.28 + silver * 0.26)) * u8::MAX as f32).clamp(0.0, 255.0).round() as u8;
            let b = ((l * (1.0 + cool * 0.56 + silver * 0.14)) * u8::MAX as f32).clamp(0.0, 255.0).round() as u8;
            let p = i * 4;
            row[p..p + 4].copy_from_slice(&[r, g, b, u8::MAX]);
        }
    });
    sky_image(w, h, data, TextureFormat::Rgba8Unorm)
}

fn night_image(d: &SkyDef, scale_div: u32, nightglow: f32, stars: bool, glow: f32) -> Image {
    use rayon::prelude::*;
    let div = scale_div.max(1) as usize;
    let [w, h] = if stars {
        [((d.cloud_pixels[0] * 6).max(3072) / div).max(1024), ((d.cloud_pixels[1] * 6).max(1536) / div).max(512)]
    } else {
        [64, 128]
    };
    let mut data = vec![0u8; w * h * 8];
    let to_f16 = |v: f32| -> u16 {
        let bits = v.clamp(0.0, 65504.0).to_bits();
        let exp = ((bits >> 23) & 0xff) as i32 - 112;
        if exp <= 0 {
            0
        } else if exp >= 31 {
            0x7bff
        } else {
            ((exp as u16) << 10) | ((bits >> 13) as u16 & 0x03ff)
        }
    };
    let one_f16 = to_f16(1.0).to_le_bytes();
    let cell_rows = 240.0f32;
    let d_theta = std::f32::consts::FRAC_PI_2 / cell_rows;
    let star_dim = 1.0 - 0.55 * nightglow;
    data.par_chunks_mut(w * 8).enumerate().for_each(|(j, row)| {
        let v = (j as f32 + 0.5) / h as f32;
        let theta = std::f32::consts::PI * v;
        let sin_el = theta.cos().max(0.0);
        let cos_el = theta.sin();
        let star_vis = ((sin_el - 0.10) / 0.26).clamp(0.0, 1.0) * ((1.0 - sin_el) * 14.0).clamp(0.0, 1.0) * star_dim;
        let row_f = theta / d_theta;
        let cj0 = row_f.floor() as i32;
        for i in 0..w {
            let rel_az = ((i as f32 + 0.5) / w as f32 - 0.5) * 360.0;
            let [mut r, mut g, mut b] = sky_texel(d, sin_el, rel_az, nightglow, if stars { 0.0 } else { glow });
            if stars && star_vis > 0.0 && v < 0.49 {
                let u = (i as f32 + 0.5) / w as f32;
                let phi = std::f32::consts::TAU * u;
                for dj in -1..=1 {
                    let cj = cj0 + dj;
                    if cj < 2 || cj >= cell_rows as i32 {
                        continue;
                    }
                    let cell_theta = (cj as f32 + 0.5) * d_theta;
                    let cols = ((std::f32::consts::TAU * cell_theta.sin() / d_theta).round() as i32).max(12);
                    let d_phi = std::f32::consts::TAU / cols as f32;
                    let ci0 = (phi / d_phi).floor() as i32;
                    for di in -1..=1 {
                        let ci = (ci0 + di).rem_euclid(cols);
                        let h0 = material::noise::hash(ci, cj, 911);
                        if h0 <= 0.978 {
                            continue;
                        }
                        let ox = 0.2 + 0.6 * material::noise::hash(ci, cj, 1741);
                        let oy = 0.2 + 0.6 * material::noise::hash(ci, cj, 2539);
                        let st = (cj as f32 + oy) * d_theta;
                        let sp = (ci as f32 + ox) * d_phi;
                        let mut dp = phi - sp;
                        if dp > std::f32::consts::PI {
                            dp -= std::f32::consts::TAU;
                        } else if dp < -std::f32::consts::PI {
                            dp += std::f32::consts::TAU;
                        }
                        let dt = (theta - st) / d_theta;
                        let da = (dp * cos_el) / d_theta;
                        let d2 = dt * dt + da * da;
                        if d2 < 0.045 {
                            let core = (-d2 * 240.0).exp();
                            let h1 = material::noise::hash(ci, cj, 1307);
                            let rank = (h0 - 0.978) / 0.022;
                            let mag = (0.20 + 4.2 * rank.powf(3.5)) * (0.65 + 0.35 * h1) * star_vis * core;
                            let tint_r = 0.84 + 0.34 * h1;
                            let tint_b = 1.16 - 0.28 * h1;
                            r += mag * tint_r;
                            g += mag;
                            b += mag * tint_b;
                        }
                    }
                }
            }
            let p = i * 8;
            row[p..p + 2].copy_from_slice(&to_f16(r).to_le_bytes());
            row[p + 2..p + 4].copy_from_slice(&to_f16(g).to_le_bytes());
            row[p + 4..p + 6].copy_from_slice(&to_f16(b).to_le_bytes());
            row[p + 6..p + 8].copy_from_slice(&one_f16);
        }
    });
    sky_image(w, h, data, TextureFormat::Rgba16Float)
}

#[allow(clippy::too_many_arguments)]
pub fn spawn(
    mut commands: Commands,
    defs: Res<Defs>,
    map: Res<TheMap>,
    lens: Res<crate::Lens>,
    mut clusters: Option<ResMut<GlobalClusterSettings>>,
    mut media: ResMut<Assets<ScatteringMedium>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let d = &defs.light;
    if let Some(c) = clusters.as_mut() {
        if let Some(gpu) = c.gpu_clustering.as_mut() {
            gpu.initial_z_slice_list_capacity = gpu.initial_z_slice_list_capacity.max(32_768);
            gpu.initial_index_list_capacity = gpu.initial_index_list_capacity.max(262_144);
        }
    }
    let medium = media.add(ScatteringMedium::earth(d.sky.falloff_resolution, d.sky.phase_resolution));
    commands.spawn((Atmosphere::earth(medium), DespawnOnExit(crate::AppState::Playing)));
    commands.spawn((
        DirectionalLight {
            illuminance: d.sun.outside_lux as f32,
            shadow_maps_enabled: true,
            shadow_normal_bias: d.shadows.normal_bias as f32,
            shadow_depth_bias: d.shadows.depth_bias as f32,
            ..default()
        },
        CascadeShadowConfigBuilder {
            num_cascades: d.shadows.cascades,
            first_cascade_far_bound: d.shadows.first_cascade as f32,
            maximum_distance: d.shadows.max_distance as f32,
            ..default()
        }
        .build(),
        Transform::default(),
        Sun,
        DespawnOnExit(crate::AppState::Playing),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 0.0,
            color: Color::linear_rgb(0.86, 0.90, 1.0),
            shadow_maps_enabled: false,
            shadow_normal_bias: d.shadows.normal_bias as f32,
            shadow_depth_bias: d.shadows.depth_bias as f32,
            ..default()
        },
        CascadeShadowConfigBuilder {
            num_cascades: d.shadows.cascades,
            first_cascade_far_bound: d.shadows.first_cascade as f32,
            maximum_distance: d.shadows.max_distance as f32,
            ..default()
        }
        .build(),
        Transform::default(),
        Moon,
        DespawnOnExit(crate::AppState::Playing),
    ));
    rooms::spawn(&mut commands, &map.0);
    let deck = standard.add(StandardMaterial {
        base_color: Color::NONE,
        emissive_texture: None,
        emissive_exposure_weight: 1.0,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        reflectance: 0.0,
        perceptual_roughness: 1.0,
        fog_enabled: false,
        ..default()
    });
    let scale = (1.84 * lens.far.max(defs.camera.top_height * 1.25)) as f32;
    let sphere = meshes.add(Sphere::default().mesh().uv(64, 32));
    let dome_rot = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    commands.spawn((
        Mesh3d(sphere.clone()),
        MeshMaterial3d(deck.clone()),
        Transform::from_rotation(dome_rot).with_scale(Vec3::splat(scale)),
        NotShadowCaster,
        NotShadowReceiver,
        Visibility::Hidden,
        Cloud(deck),
        DespawnOnExit(crate::AppState::Playing),
    ));
    for stars in [true, false] {
        let night = standard.add(StandardMaterial {
            base_color: Color::NONE,
            emissive_texture: None,
            emissive_exposure_weight: 1.0,
            alpha_mode: AlphaMode::Blend,
            cull_mode: None,
            reflectance: 0.0,
            perceptual_roughness: 1.0,
            fog_enabled: false,
            ..default()
        });
        commands.spawn((
            Mesh3d(sphere.clone()),
            MeshMaterial3d(night.clone()),
            Transform::from_rotation(dome_rot).with_scale(Vec3::splat(scale * if stars { 1.02 } else { 1.01 })),
            NotShadowCaster,
            NotShadowReceiver,
            Visibility::Hidden,
            NightSky { material: night, stars, glow_key: None },
            DespawnOnExit(crate::AppState::Playing),
        ));
    }
}

pub fn lighting(c: &Conditions, meta: &map::schema::Meta, d: &LightDef) -> Lighting {
    let s = c.time.sun(meta.lat, meta.lon);
    let day = sky::daylight(s.elevation, c.weather.cloud, d.sun.outside_lux, &d.daylight);
    let moon = moon::at(&c.time, meta.lat, meta.lon, (s.azimuth, s.elevation), &d.moon);
    let metered = sky::metered_lux(s.elevation, &day);
    Lighting { elevation: s.elevation, azimuth: s.azimuth, daylight_lux: day.global, ev100: sky::ev100(metered, &d.exposure) + mood_exposure(d.mood.at(s.elevation).exposure, c.weather.cloud) + low_sun_stops(s.elevation, c.weather.cloud), lamps_on: day.global < d.lamps.switch_lux, moon }
}

const CLOUD_KEEPS: f64 = 0.85;

const CLOUD_LOW_SUN_STOPS: f64 = 2.1;

fn mood_exposure(stops: f64, cloud: f64) -> f64 {
    stops.max(0.0) + stops.min(0.0) * (1.0 - CLOUD_KEEPS * cloud.clamp(0.0, 1.0))
}

fn low_sun_stops(elevation: f64, cloud: f64) -> f64 {
    let ease = |x: f64| x.clamp(0.0, 1.0).powi(2) * (3.0 - 2.0 * x.clamp(0.0, 1.0));
    CLOUD_LOW_SUN_STOPS * cloud.clamp(0.0, 1.0).powi(2) * ease((32.0 - elevation) / 26.0) * ease((elevation + 10.0) / 7.0)
}

pub fn effective_weather(c: &Conditions, map: &map::schema::Map) -> Weather {
    let mut w = c.weather.clone();
    if w.snow <= 0.0 && w.wet <= 0.0 {
        w.snow = season::snow_cover(&c.time, &map.meta, map.season.as_ref());
    }
    w
}

fn sky_ambient(
    day: &sky::Daylight,
    elevation: f64,
    weather: &Weather,
    nl: f64,
    d: &LightDef,
) -> (f64, LinearRgba, LinearRgba, LinearRgba, LinearRgba) {
    let night_share = 1.0 - (day.global / d.lamps.switch_lux).clamp(0.0, 1.0);
    let cloud = weather.cloud.clamp(0.0, 1.0);
    let snow = weather.snow.clamp(0.0, 1.0);
    let twilight_share = (-elevation / 4.0).clamp(0.0, 1.0);
    let ground_albedo = 0.24 + 0.42 * snow;
    let sky_fill_lux = day.sky * (0.42 + 0.28 * cloud + 0.10 * twilight_share);
    let ground_bounce_lux = day.global * ground_albedo * (0.42 - 0.16 * night_share);
    let night_lux = d.sky.night_lux * (0.68 + 1.12 * nl) * night_share;
    let amb_lux = sky_fill_lux + ground_bounce_lux + night_lux;
    let base_nc = LinearRgba::from(Color::srgb_u8(d.sky.night_colour[0], d.sky.night_colour[1], d.sky.night_colour[2]));
    let nc = base_nc.mix(&LinearRgba::rgb(0.24, 0.21, 0.25), (0.38 * nl) as f32);
    let grey = LinearRgba::from(Color::srgb_u8(d.fog.colour[0], d.fog.colour[1], d.fog.colour[2]));
    let storm = LinearRgba::rgb(0.62, 0.69, 0.78);
    let cloud_tint = grey.mix(&storm, (weather.wet * 0.48) as f32);
    let golden_k = (1.0 - (elevation / 15.0).clamp(0.0, 1.0)).powi(2) * (1.0 - night_share);
    let clear_haze = LinearRgba::rgb(0.76, 0.84, 0.94).mix(&LinearRgba::rgb(1.0, 0.78, 0.54), 0.7 * golden_k as f32)
        .mix(&LinearRgba::rgb(0.50, 0.55, 0.80), ((1.0 - elevation) / 4.0).clamp(0.0, 1.0) as f32);
    let sky_tint = clear_haze.mix(&cloud_tint, cloud as f32);
    let night_mix = if amb_lux > 0.0 { (night_lux / amb_lux) as f32 } else { 0.0 };
    let horizon_tint = sky_tint.mix(&nc, night_mix);
    let clear_amb = LinearRgba::rgb(0.66, 0.78, 0.96).mix(&LinearRgba::rgb(0.40, 0.61, 1.0), twilight_share as f32);
    let day_sky_amb = clear_amb.mix(&LinearRgba::WHITE, cloud as f32);
    let ground_tint = if snow > 0.1 {
        horizon_tint.mix(&LinearRgba::rgb(0.92, 0.94, 0.98), (snow * 0.7) as f32)
    } else {
        horizon_tint * 0.88
    };
    let bounce_mix = (ground_bounce_lux / (sky_fill_lux + ground_bounce_lux).max(1e-6)) as f32;
    let day_amb = day_sky_amb.mix(&ground_tint, bounce_mix * 0.55);
    let amb_col = day_amb.mix(&nc, night_mix);
    let bounce_gain = (0.20 + ground_albedo * (day.global / day.sky.max(1.0) - 0.5).max(0.0) * 0.28).clamp(0.20, 0.88) as f32;
    (amb_lux, amb_col, horizon_tint, cloud_tint, ground_tint * bounce_gain)
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn follow(
    mut commands: Commands,
    conditions: Res<Conditions>,
    defs: Res<Defs>,
    map: Res<TheMap>,
    quality: Option<Res<crate::quality::Graphics>>,
    mut cache: Local<FollowCache>,
    mut table: ResMut<Table>,
    models: Option<Res<ModelLibrary>>,
    mut materials: ResMut<Assets<World>>,
    mut now: ResMut<Lighting>,
    mut dir_lights: Query<(Entity, &mut Transform, &mut DirectionalLight, Has<Sun>, Has<Moon>), Or<(With<Sun>, With<Moon>)>>,
    mut cams: Query<(
        Entity,
        &mut Exposure,
        &mut DistanceFog,
        Option<&mut ColorGrading>,
        Option<&mut GeneratedEnvironmentMapLight>,
        Option<&mut EnvironmentMapLight>,
        Option<&crate::ui::minimap::PlanCamera>,
    )>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut images: ResMut<Assets<Image>>,
    mut sky_layers: Query<(&mut Visibility, &mut Transform, Option<&Cloud>, Option<&mut NightSky>), (Or<(With<Cloud>, With<NightSky>)>, Without<DirectionalLight>)>,
    mut standard: ResMut<Assets<StandardMaterial>>,
) {
    let sun_e = dir_lights.iter().find_map(|(e, _, _, is_sun, _)| is_sun.then_some(e));
    let sun_new = sun_e.is_some() && cache.sun_entity != sun_e;
    let q_changed = quality.as_ref().is_some_and(|q| q.is_changed());
    let missing_env = cache.env_img.is_none() && cams.iter().any(|(_, _, _, _, g, b, _)| g.is_some() || b.is_some());
    if cache.sun_entity.is_some() && !conditions.is_changed() && !sun_new && !q_changed && !missing_env {
        return;
    }
    cache.sun_entity = sun_e;
    let d = &defs.light;
    let weather = effective_weather(&conditions, &map.0);
    let l = lighting(&conditions, &map.0.meta, d);
    *now = l;
    let s = conditions.time.sun(map.0.meta.lat, map.0.meta.lon);
    let day = sky::daylight(s.elevation, weather.cloud, d.sun.outside_lux, &d.daylight);
    let (el, az) = (s.elevation.to_radians(), s.azimuth.to_radians());
    let to_sun = to_bevy([az.sin() * el.cos(), az.cos() * el.cos(), el.sin()]).normalize();
    let sun_fade = ((s.elevation + 6.0) / 6.0).clamp(0.0, 1.0).powi(5);
    let sun_k = (2250.0 + 3550.0 * (s.elevation / 26.0).clamp(0.0, 1.0).powf(0.62)).clamp(2250.0, 5800.0);
    let sun_rgb = sky::blackbody(sun_k, &d.planck);
    let m = l.moon;
    let mood = d.mood.at(s.elevation);
    let nl = map_nightlights(&map.0);
    let night_share = 1.0 - (day.global / d.lamps.switch_lux).clamp(0.0, 1.0);
    let night_lux = d.sky.night_lux * (0.68 + 1.12 * nl) * night_share;
    let compass = |az: f64, el: f64| {
        let (a, e) = (az.to_radians(), el.to_radians());
        to_bevy([a.sin() * e.cos(), a.cos() * e.cos(), e.sin()]).normalize()
    };
    let late = ((-s.elevation - 2.5) / 5.0).clamp(0.0, 1.0) as f32;
    let night_from = if m.elevation > 10.0 { compass(m.azimuth, m.elevation) } else { compass(s.azimuth + d.mood.key_night_deg[0], d.mood.key_night_deg[1]) };
    let key_dir = compass(s.azimuth, d.mood.key_dusk_deg).lerp(night_from, late).normalize_or(Vec3::Y);
    let key_rgb = Vec3::from(d.mood.key_dusk).lerp(Vec3::from(d.mood.key_night), late);
    let key_lux = if s.elevation > 0.0 { 0.0 } else { ((day.sky + night_lux) * mood.key + moon::lux(&m, &d.moon) * night_share) * day.direct.max(0.25) };
    let spec = quality.as_deref().copied().unwrap_or_default().spec();
    for (_, mut t, mut light, is_sun, is_moon) in &mut dir_lights {
        if is_sun {
            let want_t = Transform::default().looking_to(-to_sun, Vec3::Y);
            if t.rotation.angle_between(want_t.rotation) > 1e-4 {
                *t = want_t;
            }
            let want_col = Color::linear_rgb(sun_rgb[0], sun_rgb[1], sun_rgb[2]);
            let want_lum = (day.beam * sun_fade) as f32;
            let want_sh = s.elevation > 0.0 && weather.cloud < 0.92;
            if light.color != want_col {
                light.color = want_col;
            }
            if (light.illuminance - want_lum).abs() > 1e-3 {
                light.illuminance = want_lum;
            }
            if light.shadow_maps_enabled != want_sh {
                light.shadow_maps_enabled = want_sh;
            }
        } else if is_moon {
            let want_t = Transform::default().looking_to(-key_dir, Vec3::Y);
            if t.rotation.angle_between(want_t.rotation) > 1e-4 {
                *t = want_t;
            }
            let want_col = Color::linear_rgb(key_rgb.x, key_rgb.y, key_rgb.z);
            if light.color != want_col {
                light.color = want_col;
            }
            let want_lum = key_lux as f32;
            let want_sh = s.elevation <= 0.0 && weather.cloud < 0.92 && key_lux > 0.0;
            if (light.illuminance - want_lum).abs() > 1e-4 {
                light.illuminance = want_lum;
            }
            if light.shadow_maps_enabled != want_sh {
                light.shadow_maps_enabled = want_sh;
            }
        }
        let want_contact = spec.contact_shadows && light.illuminance > 0.0;
        if light.contact_shadows_enabled != want_contact {
            light.contact_shadows_enabled = want_contact;
        }
    }
    let cloud = weather.cloud.clamp(0.0, 1.0);
    let (amb_lux, amb_col, horizon_tint, cloud_tint, ground_env) = sky_ambient(&day, s.elevation, &weather, nl, d);
    ambient.brightness = (amb_lux * mood.ambient / std::f64::consts::PI) as f32;
    ambient.color = Color::LinearRgba(amb_col);
    let base_nc = LinearRgba::from(Color::srgb_u8(d.sky.night_colour[0], d.sky.night_colour[1], d.sky.night_colour[2]));
    let nc = base_nc.mix(&LinearRgba::rgb(0.24, 0.21, 0.25), (0.38 * nl) as f32);
    let night_mix = if amb_lux > 0.0 { (night_lux / amb_lux) as f32 } else { 0.0 };
    let bevy_exposure = 2.0_f64.powf(l.ev100) * 1.2;
    let horizon_lum = ((day.sky + night_lux * 0.45 / d.sky.cloud_zenith_gain.max(f64::EPSILON)) * (3.0 / 7.0) / std::f64::consts::PI) / bevy_exposure;
    let clear_boost = (1.0 + (0.5 + 2.4 * ((s.elevation + 2.0) / 12.0).clamp(0.0, 1.0)) * (1.0 - cloud) * (1.0 - night_share)) as f32;
    let fog_col = horizon_tint * (horizon_lum.clamp(0.0, 1.0) as f32 * clear_boost).clamp(0.0, 1.0);
    let overcast_env = 1.0 - 0.12 * cloud;
    let env_key = [
        (s.elevation / 4.0).round() as i32,
        (s.azimuth / 12.0).round() as i32,
        (cloud * 8.0).round() as i32,
        (night_share * 8.0).round() as i32,
        (weather.snow * 8.0).round() as i32,
    ];
    let mut env_rebuilt = false;
    if cache.env_key != Some(env_key) || cache.env_img.is_none() {
        let day_zenith = LinearRgba::rgb(0.24, 0.44, 0.88).mix(&cloud_tint, cloud as f32);
        let zenith = day_zenith.mix(&nc, night_mix);
        let dusk_glow = if s.elevation <= 0.0 { 0.55 * (s.elevation / 3.5).exp() } else { sun_fade };
        let glow_from = if s.elevation <= 0.0 { compass(s.azimuth, 7.0) } else { to_sun };
        let glow_tint = if s.elevation <= 0.0 { d.mood.key_dusk } else { sun_rgb };
        let cube = sky_env_cubemap(zenith, horizon_tint, ground_env, glow_from, glow_tint, (dusk_glow * (1.0 - cloud)) as f32);
        if let Some(old) = cache.env_img.take() {
            images.remove(&old);
        }
        cache.env_img = Some(images.add(cube));
        cache.env_key = Some(env_key);
        env_rebuilt = true;
    }
    let env_h = cache.env_img.clone();
    let sky_cd_m2 = ((day.sky + night_lux) / std::f64::consts::PI).max(0.02);
    let env_i = (d.sky.env_intensity * mood.sky * overcast_env * sky_cd_m2) as f32;
    for (ce, mut e, mut fog, grade, gen_env, baked_env, is_plan) in &mut cams {
        if is_plan.is_some() {
            *e = Exposure { ev100: (l.ev100 - 1.2 - 1.6 * night_share) as f32 };
            *fog = DistanceFog { color: Color::NONE, ..default() };
        } else {
            *e = Exposure { ev100: l.ev100 as f32 };
            *fog = weather_fog(&weather, fog_col, mood.haze_m);
            if let Some(mut g) = grade {
                *g = grading(mood);
            }
        }
        if let Some(mut env) = gen_env {
            env.intensity = env_i;
            if let Some(ref h) = env_h {
                if env.environment_map != *h {
                    env.environment_map = h.clone();
                }
            }
            if env_rebuilt {
                commands.entity(ce).remove::<EnvironmentMapLight>();
            }
        }
        if let Some(mut env) = baked_env {
            env.intensity = env_i;
        }
    }
    let night_div = spec.night_sky_div;
    let dusk = ((9.0 - s.elevation) / 10.0).clamp(0.0, 1.0);
    let clear_night = (dusk * dusk * (3.0 - 2.0 * dusk) * (1.0 - cloud)) as f32;
    let stars = ((-s.elevation - 5.0) / 2.5).clamp(0.0, 1.0) as f32;
    let glow = twilight_glow(&d.sky, s.elevation, cloud);
    let glow_key = (glow * GLOW_STEPS).round() as i32;
    let dome_turn = Quat::from_rotation_y(glow_dome_yaw(s.azimuth)) * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    for (mut vis, mut tf, cloud_layer, night_layer) in &mut sky_layers {
        if let Some(c) = cloud_layer {
            let show = cloud > 0.0;
            *vis = if show { Visibility::Inherited } else { Visibility::Hidden };
            if let Some(mut m) = standard.get_mut(&c.0) {
                if show && m.emissive_texture.is_none() {
                    m.emissive_texture = Some(images.add(cloud_image(&d.sky)));
                } else if !show {
                    if let Some(h) = m.emissive_texture.take() {
                        images.remove(&h);
                    }
                }
                m.base_color = Color::LinearRgba(LinearRgba::BLACK.with_alpha(cloud as f32));
                let cloud_glow = (day.sky * d.sky.cloud_zenith_gain + night_lux * 0.45) / std::f64::consts::PI;
                m.emissive = horizon_tint * cloud_glow as f32;
            }
        }
        if let Some(mut ns) = night_layer {
            let opacity = clear_night * if ns.stars { (stars * 2.0).min(1.0) } else { ((1.0 - stars) * 2.0).min(1.0) };
            let show = opacity > 0.01;
            *vis = if show { Visibility::Inherited } else { Visibility::Hidden };
            if !ns.stars && tf.rotation.angle_between(dome_turn) > 1e-4 {
                tf.rotation = dome_turn;
            }
            let key = if ns.stars { 0 } else { glow_key };
            if let Some(mut m) = standard.get_mut(&ns.material) {
                if show && (m.emissive_texture.is_none() || ns.glow_key != Some(key)) {
                    if let Some(h) = m.emissive_texture.take() {
                        images.remove(&h);
                    }
                    m.emissive_texture = Some(images.add(night_image(&d.sky, night_div, nl as f32, ns.stars, key as f32 / GLOW_STEPS as f32)));
                    ns.glow_key = Some(key);
                } else if !show {
                    if let Some(h) = m.emissive_texture.take() {
                        images.remove(&h);
                    }
                    ns.glow_key = None;
                }
                m.base_color = Color::LinearRgba(LinearRgba::BLACK.with_alpha(opacity));
                let lum = (d.sky.night_lux * (0.75 + 0.65 * nl) / std::f64::consts::PI * 0.55) as f32 * clear_night;
                let twilight = if ns.stars { 0.0 } else { (day.sky / std::f64::consts::PI) as f32 };
                m.emissive = LinearRgba::rgb(lum + TWILIGHT_TINT[0] * twilight, lum + TWILIGHT_TINT[1] * twilight, lum + TWILIGHT_TINT[2] * twilight);
            }
        }
    }
    let extra = models.as_deref().map_or(&[][..], ModelLibrary::all_materials);
    material::follow(&defs.materials, &weather, &defs.weather, place(&map.0, &l, d), env_vec(&map.0), l.lamps_on, &mut table, extra, &mut materials);
}

pub fn map_nightlights(map: &map::schema::Map) -> f64 {
    map.meta
        .rates
        .get("nightlights_luma")
        .or_else(|| map.meta.rates.get("nightlights_luma_built"))
        .map_or(0.0, |(v, _)| (*v / 255.0).clamp(0.0, 1.0))
}

pub fn map_humidity(map: &map::schema::Map) -> f64 {
    map.meta
        .rates
        .get("climate_humidity_pct")
        .or_else(|| map.meta.rates.get("humidity_pct"))
        .map_or(0.0, |(v, _)| ((*v - 45.0) / 45.0).clamp(0.0, 1.0))
}

pub fn map_soil_rate(map: &map::schema::Map, key: &str, scale: f64) -> f64 {
    map.meta.rates.get(key).map_or(0.0, |(v, _)| (*v / scale).clamp(0.0, 1.0))
}

pub fn env_vec(map: &map::schema::Map) -> Vec4 {
    Vec4::new(
        map_humidity(map) as f32,
        map_nightlights(map) as f32,
        map_soil_rate(map, "soil_cfvo", 350.0) as f32,
        map_soil_rate(map, "soil_soc", 280.0) as f32,
    )
}

pub fn place(map: &map::schema::Map, l: &Lighting, d: &LightDef) -> crate::material::look::Place {
    let months = map::calendar::month_days(1).len() as f64;
    let frost = map.season.as_ref().map_or(0.0, |s| s.freezing_months.len() as f64 / months);
    let (el, az) = (l.elevation.to_radians(), l.azimuth.to_radians());
    let sun_dir = to_bevy([az.sin() * el.cos(), az.cos() * el.cos(), el.sin()]).normalize_or(Vec3::new(0.4, 0.8, 0.4).normalize());
    crate::material::look::Place {
        daylight_lux: l.daylight_lux,
        frost,
        switch_lux: d.lamps.switch_lux,
        sun_dir,
    }
}

pub(crate) fn anchor_pos(play: Option<&crate::play::Play>, map: &map::schema::Map, cam: Vec3) -> (Vec3, bool) {
    if let Some(p) = play.and_then(crate::play::Play::player_at) {
        let gz = map.terrain.as_ref().map_or(0.0, |t| t.at(p));
        let z = if play.is_some_and(crate::play::Play::indoor) {
            play.and_then(crate::play::below::indoor_cut_box).map_or(gz, |(_, ceil_y)| (ceil_y as f64 - 1.4).max(gz))
        } else {
            gz
        };
        (to_bevy([p[0], p[1], z]), true)
    } else {
        (cam, false)
    }
}

fn scent_fog(
    time: Res<Time>,
    conditions: Res<Conditions>,
    map: Res<TheMap>,
    play: Option<Res<crate::play::Play>>,
    mut saved: Local<Option<DistanceFog>>,
    mut cams: Query<&mut DistanceFog, Without<crate::ui::minimap::PlanCamera>>,
) {
    let blend = play.as_deref().map_or(0.0, |p| p.scent_blend);
    let active = blend > 0.005;
    if !active && saved.is_none() {
        return;
    }
    let weather = effective_weather(&conditions, &map.0);
    for mut fog in &mut cams {
        if active {
            if saved.is_none() {
                *saved = Some(fog.clone());
            }
            let shimmer = (time.elapsed_secs() * 2.4).sin() * 0.9 * blend;
            let base_vis = if weather.visibility > 0.0 && weather.visibility < 180.0 {
                weather.visibility as f32
            } else {
                180.0
            };
            let target_vis = (155.0 + shimmer).max(140.0);
            let vis = base_vis + (target_vis - base_vis) * blend;
            let base_col = saved.as_ref().map(|f| LinearRgba::from(f.color)).unwrap_or(LinearRgba::new(0.18, 0.14, 0.12, 1.0));
            let k = 0.25 * blend;
            let haze_col = LinearRgba::new(
                base_col.red + (0.10 - base_col.red) * k,
                base_col.green + (0.11 - base_col.green) * k,
                base_col.blue + (0.15 - base_col.blue) * k,
                1.0,
            );
            *fog = DistanceFog {
                color: Color::LinearRgba(haze_col),
                falloff: FogFalloff::from_visibility(vis),
                ..default()
            };
        } else if let Some(prev) = saved.take() {
            *fog = prev;
        }
    }
}

pub fn weather_fog(w: &Weather, colour: LinearRgba, haze_m: f64) -> DistanceFog {
    let visible = if w.visibility > 0.0 { w.visibility.min(haze_m) } else { haze_m };
    DistanceFog { color: Color::LinearRgba(colour.with_alpha(1.0)), falloff: FogFalloff::from_visibility(visible as f32), ..default() }
}

fn grading(m: Mood) -> ColorGrading {
    let part = ColorGradingSection { gamma: (1.0 / m.contrast) as f32, gain: MID_GREY.powf(1.0 / m.contrast - 1.0) as f32, ..default() };
    ColorGrading {
        global: ColorGradingGlobal { post_saturation: m.saturation as f32, temperature: m.warmth as f32, ..default() },
        shadows: part,
        midtones: part,
        highlights: part,
    }
}

const MID_GREY: f64 = 0.18;
const POOL_FADE_S: f32 = 0.48;

#[derive(Clone, Copy, Debug)]
pub(crate) struct PoolSlot {
    pub entity: Entity,
    pub owner: Option<u64>,
    pub shadow: bool,
    pub fade: f32,
    pub target: Option<PoolCand>,
    pub fading_out: bool,
}

impl PoolSlot {
    pub fn new(entity: Entity) -> Self {
        Self { entity, owner: None, shadow: false, fade: 0.0, target: None, fading_out: false }
    }

    pub fn is_fading(&self) -> bool {
        self.owner.is_some() && (self.fading_out || self.fade < 0.999)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PoolCand {
    pub key: u64,
    pub pos: Vec3,
    pub intensity: f32,
    pub range: f32,
    pub color: Color,
    pub dist: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PoolRule {
    pub active_cap: usize,
    pub enter_m: f32,
    pub keep_m: f32,
    pub hysteresis_m: f32,
    pub shadow_cap: usize,
    pub shadow_enter_m: f32,
    pub shadow_keep_m: f32,
    pub shadow_hysteresis_m: f32,
}

pub(crate) fn select_pool_assignments(
    slots: &[PoolSlot],
    cands: &[PoolCand],
    rule: PoolRule,
) -> (Vec<Option<PoolCand>>, Vec<bool>) {
    let cap = rule.active_cap.min(slots.len());
    let mut eligible: Vec<(f32, PoolCand)> = cands
        .iter()
        .copied()
        .filter_map(|c| {
            let active = slots.iter().take(cap).any(|s| s.owner == Some(c.key));
            let lim = if active { rule.keep_m } else { rule.enter_m };
            (c.dist <= lim).then(|| {
                let eff = if active { (c.dist - rule.hysteresis_m).max(0.0) } else { c.dist };
                (eff, c)
            })
        })
        .collect();
    eligible.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.key.cmp(&b.1.key)));
    eligible.truncate(cap);

    let mut chosen: Vec<Option<PoolCand>> = vec![None; slots.len()];
    let mut placed = vec![false; eligible.len()];
    for (si, slot) in slots.iter().enumerate().take(cap) {
        if let Some(owner) = slot.owner {
            if let Some(wi) = eligible.iter().position(|(_, c)| c.key == owner) {
                chosen[si] = Some(eligible[wi].1);
                placed[wi] = true;
            }
        }
    }
    for (wi, &(_, cand)) in eligible.iter().enumerate() {
        if placed[wi] {
            continue;
        }
        if let Some(empty) = chosen.iter_mut().take(cap).find(|c| c.is_none()) {
            *empty = Some(cand);
        }
    }

    let mut want_shadow = vec![false; slots.len()];
    if rule.shadow_cap > 0 {
        let mut sh_cands: Vec<(f32, u64, usize)> = chosen
            .iter()
            .enumerate()
            .filter_map(|(si, c)| {
                let cand = (*c)?;
                let was_sh = slots[si].shadow && slots[si].owner == Some(cand.key);
                let lim = if was_sh { rule.shadow_keep_m } else { rule.shadow_enter_m };
                (cand.dist <= lim).then(|| {
                    let eff = if was_sh { (cand.dist - rule.shadow_hysteresis_m).max(0.0) } else { cand.dist };
                    (eff, cand.key, si)
                })
            })
            .collect();
        sh_cands.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for &(_, _, si) in sh_cands.iter().take(rule.shadow_cap) {
            want_shadow[si] = true;
        }
    }
    (chosen, want_shadow)
}

#[inline]
fn smooth_fade(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub(crate) trait PoolEmitter: Component<Mutability = bevy::ecs::component::Mutable> {
    fn apply_slot(&mut self, slot: &PoolSlot);
}

macro_rules! pool_emitter {
    ($ty:ty) => {
        impl PoolEmitter for $ty {
            fn apply_slot(&mut self, slot: &PoolSlot) {
                self.shadow_maps_enabled = slot.shadow;
                self.intensity = slot.target.map_or(0.0, |t| t.intensity * smooth_fade(slot.fade));
                if let Some(cand) = slot.target {
                    self.range = cand.range;
                    self.color = cand.color;
                }
            }
        }
    };
}

pool_emitter!(PointLight);
pool_emitter!(SpotLight);

pub(crate) fn step_pool_slots<L: PoolEmitter, F: bevy::ecs::query::QueryFilter>(
    slots: &mut [PoolSlot],
    cands: Option<&[PoolCand]>,
    rule: PoolRule,
    dt: f32,
    instant: bool,
    q: &mut Query<(&mut Transform, &mut L, &mut Visibility), F>,
) -> (usize, bool) {
    let step = if instant || dt <= 0.0 { 1.0 } else { (dt / POOL_FADE_S).clamp(0.001, 1.0) };
    for slot in slots.iter_mut() {
        if slot.owner.is_none() || !slot.fading_out {
            continue;
        }
        slot.fade = (slot.fade - step).max(0.0);
        if slot.fade <= 0.001 {
            *slot = PoolSlot::new(slot.entity);
        }
    }

    if let Some(cands) = cands {
        let (chosen, want_shadow) = select_pool_assignments(slots, cands, rule);
        if instant {
            for (si, slot) in slots.iter_mut().enumerate() {
                *slot = PoolSlot::new(slot.entity);
                if let Some(cand) = chosen[si] {
                    slot.owner = Some(cand.key);
                    slot.shadow = want_shadow[si];
                    slot.fade = 1.0;
                    slot.target = Some(cand);
                }
            }
        } else {
            let mut incoming: Vec<(PoolCand, bool)> = Vec::new();
            for (si, slot) in slots.iter_mut().enumerate() {
                match chosen[si] {
                    Some(cand) if slot.owner == Some(cand.key) => {
                        slot.fading_out = false;
                        slot.target = Some(cand);
                        let sh = want_shadow[si];
                        slot.shadow = sh;
                    }
                    Some(cand) => {
                        if slot.owner.is_some() && !slot.fading_out {
                            slot.fading_out = true;
                            slot.fade = (slot.fade - step).max(0.0);
                        }
                        incoming.push((cand, want_shadow[si]));
                    }
                    None => {
                        if slot.owner.is_some() && !slot.fading_out {
                            slot.fading_out = true;
                            slot.fade = (slot.fade - step).max(0.0);
                        }
                    }
                }
            }
            for (cand, sh) in incoming {
                if slots.iter().any(|s| s.owner == Some(cand.key)) {
                    if let Some(s) = slots.iter_mut().find(|s| s.owner == Some(cand.key)) {
                        s.fading_out = false;
                        s.target = Some(cand);
                        s.shadow = sh;
                    }
                    continue;
                }
                let cap = rule.active_cap.min(slots.len());
                let used_sh = slots.iter().filter(|s| s.owner.is_some() && s.shadow).count();
                let grant_sh = sh && used_sh < rule.shadow_cap;
                if let Some(free) = slots.iter_mut().take(cap).find(|s| s.owner.is_none()) {
                    free.owner = Some(cand.key);
                    free.target = Some(cand);
                    free.fading_out = false;
                    free.fade = 0.0;
                    free.shadow = grant_sh;
                }
            }
        }
    }

    let mut shadows = 0usize;
    let mut pending = false;
    for slot in slots.iter_mut() {
        if slot.owner.is_some() && !slot.fading_out && slot.fade < 1.0 {
            slot.fade = (slot.fade + step).min(1.0);
        }
        if let Ok((mut tr, mut emitter, mut vis)) = q.get_mut(slot.entity) {
            if let Some(t) = slot.target {
                if tr.translation.distance_squared(t.pos) > 1e-6 {
                    tr.translation = t.pos;
                }
            }
            emitter.apply_slot(slot);
            let wanted = if slot.owner.is_some() { Visibility::Inherited } else { Visibility::Hidden };
            if *vis != wanted {
                *vis = wanted;
            }
        }
        if slot.shadow {
            shadows += 1;
        }
        if slot.is_fading() {
            pending = true;
        }
    }
    (shadows, pending)
}

pub fn conditions(d: &Defs, meta: &map::schema::Meta, day: Option<u32>, hour: Option<f64>, when: Option<&str>, weather: Option<&str>) -> Result<Conditions> {
    let t = &d.light.time;
    let time = match when {
        Some(s) => RenderTime::utc(s)?,
        None => RenderTime::solar(t.year, day.unwrap_or(t.day_of_year), hour.unwrap_or(t.hour), meta.lon),
    };
    Ok(Conditions { time, weather: d.weather.get(weather.unwrap_or(&d.weather.default))? })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dome_rgb(d: &SkyDef, elevation: f64, cloud: f64, day_sky: f64, nightglow: f32, view_el_deg: f32, rel_az_deg: f32) -> [f32; 3] {
        let glow = (twilight_glow(d, elevation, cloud) * GLOW_STEPS).round() / GLOW_STEPS;
        let tex = sky_texel(d, view_el_deg.to_radians().sin().max(0.0), rel_az_deg, nightglow, glow as f32);
        let twilight = (day_sky / std::f64::consts::PI) as f32;
        [0, 1, 2].map(|c| tex[c] * TWILIGHT_TINT[c] * twilight)
    }

    fn sky_def() -> SkyDef {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        crate::defs::Defs::load().expect("render defs").light.sky
    }

    fn lum(c: [f32; 3]) -> f32 {
        0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
    }

    #[test]
    fn dusk_sky_glows_toward_the_sun_and_the_glow_is_gone_by_nautical_dusk() {
        let d = sky_def();
        let daylight = crate::defs::Defs::load().expect("render defs").light.daylight;
        let at = |el: f64, cloud: f64, view_el: f32, rel: f32| {
            let day = sky::daylight(el, cloud, 100_000.0, &daylight);
            dome_rgb(&d, el, cloud, day.sky, 0.3, view_el, rel)
        };
        let (sun_side, away, zenith) = (at(-1.86, 0.0, 2.0, 0.0), at(-1.86, 0.0, 2.0, 180.0), at(-1.86, 0.0, 90.0, 0.0));
        assert!(lum(sun_side) >= 2.0 * lum(zenith), "glow {sun_side:?} vs zenith {zenith:?}");
        assert!(lum(sun_side) >= 1.8 * lum(away), "glow {sun_side:?} vs the far side {away:?}");
        assert!(sun_side[0] / sun_side[2] > 2.0 * away[0] / away[2], "the sun side must be warm: {sun_side:?} vs {away:?}");
        let glow_at = |view_el: f32| lum(at(-1.86, 0.0, view_el, 0.0)) - lum(at(-1.86, 0.0, view_el, 180.0));
        assert!(glow_at(40.0) < 0.1 * glow_at(2.0), "the glow stays low over the horizon");
        let overcast = at(-1.86, 1.0, 2.0, 0.0);
        assert!((lum(overcast) - lum(at(-1.86, 1.0, 2.0, 180.0))).abs() < 1e-4, "cloud hides the glow");
        assert!(twilight_glow(&d, -12.0, 0.0) < 0.05 * twilight_glow(&d, -1.86, 0.0));
        assert!(lum(at(-12.0, 0.0, 2.0, 0.0)) - lum(at(-12.0, 0.0, 2.0, 180.0)) < 0.002 * lum(sun_side));
        assert_eq!(twilight_glow(&d, 9.0, 0.0), 0.0);
        assert!(twilight_glow(&d, 4.0, 0.0) < twilight_glow(&d, 1.0, 0.0));
        for k in 0..40 {
            let (a, b) = (-(k as f64) * 0.25, -(k as f64 + 1.0) * 0.25);
            let (ga, gb) = (twilight_glow(&d, a, 0.0), twilight_glow(&d, b, 0.0));
            assert!((ga - gb).abs() <= 0.1 * ga.max(gb), "glow must fade smoothly at {a}");
        }
    }

    #[test]
    fn the_glow_dome_turns_its_lobe_to_the_sun() {
        for az in [0.0, 90.0, 180.0, 274.0] {
            let rot = Quat::from_rotation_y(glow_dome_yaw(az)) * Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
            let lobe_local = Vec3::new(-1.0, 0.0, 0.0);
            let world = crate::camera::from_bevy(rot * lobe_local);
            let r = az.to_radians();
            assert!((world[0] - r.sin()).abs() < 1e-4 && (world[1] - r.cos()).abs() < 1e-4 && world[2].abs() < 1e-4, "lobe {world:?} for sun azimuth {az}");
        }
    }

    #[test]
    fn sky_dome_rotation_aligns_uv_sphere_pole_to_zenith() {
        let rot = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        let zenith = rot * Vec3::Z;
        assert!((zenith - Vec3::Y).length() < 1e-5, "expected +Y zenith, got {zenith:?}");
        assert!((rot * Vec3::X).y.abs() < 1e-5);
    }

    #[test]
    fn clear_air_carries_a_light_haze_and_fog_closes_in() {
        let clear = Weather {
            name: "clear".into(),
            cloud: 0.02,
            visibility: 20000.0,
            wet: 0.0,
            snow: 0.0,
            wind: 1.0,
        };
        let density = |f: DistanceFog| match f.falloff {
            FogFalloff::Exponential { density } => density,
            _ => panic!("haze falls off exponentially"),
        };
        let haze = density(weather_fog(&clear, LinearRgba::WHITE, 4000.0));
        assert!((-haze * 100.0).exp() > 0.9, "a hundred metres of clear air stays clear");

        let misty = Weather {
            name: "fog".into(),
            cloud: 0.9,
            visibility: 400.0,
            wet: 0.4,
            snow: 0.0,
            wind: 1.0,
        };
        let fog = weather_fog(&misty, LinearRgba::new(0.5, 0.6, 0.7, 0.2), 4000.0);
        assert_eq!(fog.color.alpha(), 1.0);
        assert!(density(fog) > 8.0 * haze);
    }

    #[test]
    fn cloud_takes_back_the_sunny_brightening() {
        assert_eq!(mood_exposure(-1.0, 0.0), -1.0);
        assert!(mood_exposure(-1.0, 1.0) > -0.2);
        assert_eq!(mood_exposure(2.0, 1.0), 2.0);
    }

    #[test]
    fn the_mood_moves_smoothly_through_the_day() {
        let _ = sky_def();
        let mood = LightDef::load().expect("light defs").mood;
        let mut last = mood.at(-90.0);
        for k in 1..=1800 {
            let next = mood.at(-90.0 + k as f64 * 0.1);
            assert!((next.exposure - last.exposure).abs() < 0.08);
            assert!((next.contrast - last.contrast).abs() < 0.01);
            last = next;
        }
        assert!(mood.at(-18.0).exposure > mood.at(50.0).exposure + 2.0);
    }

    #[test]
    fn pool_slots_keep_sticky_owners_and_shadow_hysteresis() {
        let mut slots = vec![
            PoolSlot { entity: Entity::PLACEHOLDER, owner: Some(10), shadow: true, fade: 1.0, target: None, fading_out: false },
            PoolSlot { entity: Entity::PLACEHOLDER, owner: Some(20), shadow: false, fade: 1.0, target: None, fading_out: false },
        ];
        let cands = vec![
            PoolCand { key: 10, pos: Vec3::ZERO, intensity: 100.0, range: 10.0, color: Color::WHITE, dist: 15.0 },
            PoolCand { key: 20, pos: Vec3::X, intensity: 100.0, range: 10.0, color: Color::WHITE, dist: 13.5 },
        ];
        let rule = PoolRule {
            active_cap: 2,
            enter_m: 30.0,
            keep_m: 34.0,
            hysteresis_m: 3.5,
            shadow_cap: 1,
            shadow_enter_m: 18.0,
            shadow_keep_m: 22.0,
            shadow_hysteresis_m: 4.0,
        };
        let (chosen, want_sh) = select_pool_assignments(&slots, &cands, rule);
        assert_eq!(chosen[0].map(|c| c.key), Some(10));
        assert_eq!(chosen[1].map(|c| c.key), Some(20));
        assert_eq!(want_sh, vec![true, false]);

        slots[0].shadow = want_sh[0];
        let moved_cands = vec![
            PoolCand { key: 10, pos: Vec3::ZERO, intensity: 100.0, range: 10.0, color: Color::WHITE, dist: 19.0 },
            PoolCand { key: 20, pos: Vec3::X, intensity: 100.0, range: 10.0, color: Color::WHITE, dist: 12.0 },
        ];
        let (_, want_sh2) = select_pool_assignments(&slots, &moved_cands, rule);
        assert_eq!(want_sh2, vec![false, true]);
    }

    #[test]
    fn pool_slots_fade_smoothly_without_instant_swaps_or_shadow_overcap() {
        let mut world = bevy::ecs::world::World::new();
        let e0 = world.spawn((PointLight::default(), Transform::default(), Visibility::Hidden)).id();
        let e1 = world.spawn((PointLight::default(), Transform::default(), Visibility::Hidden)).id();
        let mut slots = vec![PoolSlot::new(e0), PoolSlot::new(e1)];
        let rule = PoolRule {
            active_cap: 1,
            enter_m: 30.0,
            keep_m: 34.0,
            hysteresis_m: 3.5,
            shadow_cap: 1,
            shadow_enter_m: 20.0,
            shadow_keep_m: 24.0,
            shadow_hysteresis_m: 4.0,
        };
        let cand_a = vec![PoolCand { key: 1, pos: Vec3::ZERO, intensity: 1000.0, range: 15.0, color: Color::WHITE, dist: 5.0 }];
        let mut sys = bevy::ecs::system::SystemState::<Query<(&mut Transform, &mut PointLight, &mut Visibility)>>::new(&mut world);
        {
            let mut q = sys.get_mut(&mut world).unwrap();
            let (sh, _) = step_pool_slots(&mut slots, Some(&cand_a), rule, 0.016, true, &mut q);
            assert_eq!(sh, 1);
        }
        assert_eq!(slots[0].owner, Some(1));
        assert_eq!(slots[0].fade, 1.0);
        assert_eq!(world.entity(e0).get::<PointLight>().unwrap().intensity, 1000.0);

        let cand_b = vec![PoolCand { key: 2, pos: Vec3::X * 5.0, intensity: 800.0, range: 15.0, color: Color::WHITE, dist: 4.0 }];
        {
            let mut q = sys.get_mut(&mut world).unwrap();
            let (sh, pending) = step_pool_slots(&mut slots, Some(&cand_b), rule, 0.16, false, &mut q);
            assert_eq!(sh, 1);
            assert!(pending);
        }
        assert_eq!(slots[0].owner, Some(1));
        assert!(slots[0].fading_out);
        let mid_i = world.entity(e0).get::<PointLight>().unwrap().intensity;
        assert!(mid_i > 0.0 && mid_i < 1000.0, "expected partial fade-out intensity, got {mid_i}");

        for _ in 0..4 {
            let mut q = sys.get_mut(&mut world).unwrap();
            step_pool_slots(&mut slots, Some(&cand_b), rule, 0.16, false, &mut q);
        }
        assert_eq!(slots[0].owner, Some(2));
        assert!(!slots[0].fading_out);
        assert!(slots[0].fade > 0.0);
    }

    #[test]
    fn env_signal_helpers_map_rates_cleanly() {
        let mut map = map::schema::Map::default();
        assert_eq!(map_nightlights(&map), 0.0);
        assert_eq!(map_humidity(&map), 0.0);
        map.meta.rates.insert("nightlights_luma".into(), (127.5, "viirs".into()));
        map.meta.rates.insert("climate_humidity_pct".into(), (90.0, "power".into()));
        assert!((map_nightlights(&map) - 0.5).abs() < 1e-6);
        assert!((map_humidity(&map) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn physical_sky_bounce_lifts_daylight_crevices_and_snow_reflection() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let d = LightDef::load().unwrap();
        let day = sky::daylight(55.0, 0.0, d.sun.outside_lux, &d.daylight);
        let clear = Weather { name: "clear".into(), cloud: 0.0, visibility: 28000.0, wet: 0.0, snow: 0.0, wind: 2.5 };
        let snowy = Weather { snow: 0.85, ..clear.clone() };
        let (bare_lux, _, _, _, bare_ground) = sky_ambient(&day, 55.0, &clear, 0.0, &d);
        let (snow_lux, _, _, _, snow_ground) = sky_ambient(&day, 55.0, &snowy, 0.0, &d);
        assert!(bare_lux > day.sky * 0.5, "sky+ground bounce should exceed half sky irradiance: {bare_lux} vs {}", day.sky);
        assert!(snow_lux > bare_lux * 1.4, "snow bounce should brighten ambient: {snow_lux} vs {bare_lux}");
        assert!(snow_ground.luminance() > bare_ground.luminance() * 1.5);
    }
}
