//! Light (defs/render/light.toml, defs/render/weather.toml): the sun where it stands at the render
//! time over the map's place (map::sun), drawn through the engine's physical atmosphere (sky,
//! aerial perspective, and the sky's light on the scene from an environment map it renders), a
//! fixed exposure from the clear-sky daylight model, cascaded and contact shadows, screen-space
//! and baked sky occlusion, fog from the weather's visibility, wet and snowy surfaces, and lamp
//! light at night. Everything follows the render time and the weather; nothing follows the camera.

pub mod lamps;
pub mod moon;
pub mod season;
pub mod occlusion;
pub mod rooms;
pub mod sky;
pub mod weather;

use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::material::{self, Table, World};
use crate::TheMap;
use anyhow::Result;
use bevy::anti_alias::taa::TemporalAntiAliasing;
use bevy::camera::{Exposure, Hdr, ShadowLodOrigin};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::{Atmosphere, AtmosphereEnvironmentMapLight, NotShadowCaster, NotShadowReceiver, CascadeShadowConfigBuilder, DirectionalLightShadowMap, GlobalAmbientLight, ShadowFilteringMethod};
use bevy::light::atmosphere::ScatteringMedium;
use bevy::light::cluster::GlobalClusterSettings;
use bevy::pbr::{AtmosphereSettings, ContactShadows, DistanceFog, FogFalloff, ScreenSpaceAmbientOcclusion};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::view::Msaa;
use lamps::{Lamp, LampsDef};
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
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct ShadowsDef {
    pub map: u32,
    pub cascades: usize,
    pub first_cascade: f64,
    pub max_distance: f64,
    pub normal_bias: f64,
    pub contact_steps: u32,
    pub contact_thickness: f64,
    pub contact_length: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct FogDef {
    pub colour: [u8; 3],
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BounceDef {
    pub surround_albedo: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct LightDef {
    pub time: TimeDef,
    pub sun: SunDef,
    pub daylight: DaylightDef,
    pub exposure: ExposureDef,
    pub sky: SkyDef,
    pub shadows: ShadowsDef,
    pub occlusion: OcclusionDef,
    pub bounce: BounceDef,
    pub moon: moon::MoonDef,
    pub season: season::SeasonDef,
    pub fog: FogDef,
    pub lamps: LampsDef,
    pub rooms: rooms::RoomsDef,
    pub planck: PlanckDef,
}

impl LightDef {
    pub fn load() -> Result<LightDef> {
        map::defs::load("render/light")
    }
}

/// the conditions a frame is rendered in: when, and in what weather
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Conditions {
    pub time: RenderTime,
    pub weather: Weather,
}

/// what the conditions give, for the readout and the reports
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

/// the moon: a second light of the atmosphere, without shadow maps (one shadowing light)
#[derive(Component)]
pub struct Moon;

/// the cloud deck: a dome over everything, as opaque as the cloud cover, glowing with the
/// overcast sky's luminance (a uniform sky: luminance = diffuse illuminance / pi); the engine's
/// atmosphere only knows a clear sky lit by the sun
#[derive(Component)]
pub struct Cloud(Handle<StandardMaterial>);

/// the clear night sky dome: deep navy zenith fading to cool urban horizon skyglow with faint
/// stars, visible only as daylight fades so roofs and trees keep crisp silhouettes against the sky
#[derive(Component)]
pub struct NightSky(Handle<StandardMaterial>);

pub fn plugin(app: &mut App, d: &LightDef) {
    app.insert_resource(DirectionalLightShadowMap { size: d.shadows.map as usize })
        // the clear sky's light comes from the atmosphere's environment map; a flat term only for cloud (follow)
        .insert_resource(GlobalAmbientLight { brightness: 0.0, ..default() })
        .insert_resource(ClearColor(Color::BLACK))
        .init_resource::<Lighting>()
        .add_systems(Startup, spawn)
        .add_systems(PostUpdate, (follow.run_if(resource_exists_and_changed::<Conditions>), rooms::update.after(follow)));
}

/// the camera's light handling, the same for every view: HDR with AgX tone mapping, the exposure
/// set by `follow`, temporal anti-aliasing (no multisampling: the screen-space passes need a
/// single-sampled depth), screen-space ambient occlusion, contact shadows, the atmosphere and its
/// environment light, fog, and the engine's natural bloom
pub fn camera(d: &LightDef) -> impl Bundle {
    (
        (Hdr, Tonemapping::AgX, Exposure::default(), ShadowLodOrigin, Msaa::Off, TemporalAntiAliasing::default(), ShadowFilteringMethod::Temporal),
        ScreenSpaceAmbientOcclusion { constant_object_thickness: d.occlusion.ssao_thickness as f32, ..default() },
        ContactShadows { linear_steps: d.shadows.contact_steps, thickness: d.shadows.contact_thickness as f32, length: d.shadows.contact_length as f32 },
        (AtmosphereSettings::default(), AtmosphereEnvironmentMapLight { intensity: d.sky.env_intensity as f32, ..default() }),
        DistanceFog { color: Color::NONE, ..default() },
        Bloom::NATURAL,
    )
}

/// lighter camera lighting for the one-shot orthographic minimap: shares exposure, tone mapping,
/// sky environment light and fog without TAA, SSAO, contact shadows, bloom or shadow LOD origin
pub fn plan_camera(d: &LightDef) -> impl Bundle {
    (
        Hdr,
        Tonemapping::AgX,
        Exposure::default(),
        Msaa::Off,
        AtmosphereEnvironmentMapLight { intensity: d.sky.env_intensity as f32, ..default() },
        DistanceFog { color: Color::NONE, ..default() },
    )
}

/// wraps equirectangular sky pixels with seamless horizontal repeat and clamped poles
fn sky_image(w: usize, h: usize, data: Vec<u8>, format: TextureFormat) -> Image {
    let mut img = Image::new(Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 }, TextureDimension::D2, data, format, bevy::asset::RenderAssetUsages::RENDER_WORLD);
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::ClampToEdge,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..Default::default()
    });
    img
}

/// CIE Standard Overcast Sky luminance distribution (L(el) = 3/7 * (1 + 2 sin(el)) of mean
/// luminance, normalized by `cloud_zenith_gain`) with perspective-projected domain-warped cloud
/// billows (sampled on the horizontal cloud plane so there is no polar pinching or vertical seam),
/// mapped onto the UV sky dome (v = 0 zenith, v = 0.5 horizon)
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
        // CIE Standard Overcast Sky: 3:1 zenith-to-horizon luminance ratio
        let cie = (3.0 / 7.0) * (1.0 + 2.0 * sin_el);
        // perspective projection onto an overhead cloud deck, keeping rolling cloud structure visible
        // down toward low street elevations before dissolving smoothly into horizon mist
        let inv_h = 1.0 / (sin_el + 0.18);
        let horizon_fade = ((sin_el - 0.01) / 0.12).clamp(0.0, 1.0);
        for i in 0..w {
            let u = (i as f32 + 0.5) / w as f32;
            let phi = std::f32::consts::TAU * u;
            let px = cos_el * phi.cos() * inv_h * 0.13;
            let pz = cos_el * phi.sin() * inv_h * 0.13;
            let wrap = |x: f32| x.rem_euclid(1.0);
            let wx = (material::noise::fbm(wrap(px), wrap(pz), 4, 4, 3, 29) - 0.5) * 0.16;
            let wz = (material::noise::fbm(wrap(px + 0.37), wrap(pz + 0.61), 4, 4, 3, 53) - 0.5) * 0.16;
            let macro_c = material::noise::fbm(wrap(px + wx), wrap(pz + wz), 5, 5, 4, 17);
            let mid_c = material::noise::fbm(wrap(px * 2.1 + wz), wrap(pz * 2.1 - wx), 7, 7, 3, 71);
            let fine_c = material::noise::fbm(wrap(px * 4.5 - wx * 0.7), wrap(pz * 4.5 + wz * 0.7), 9, 9, 2, 103);
            let billow = macro_c * 0.54 + mid_c * 0.30 + fine_c * 0.16;
            // S-curve cloud layering gives brighter silver breaks and deeper brooding rain bases
            let shaped = (billow - 0.5) * 2.35;
            let l = (cie * (1.0 + shaped * d.cloud_contrast as f32 * horizon_fade) / gain).clamp(0.0, 1.0);
            // cool slate-blue shadow under thicker cloud bases, warm silver glow in thinner breaks
            let cool = (1.0 - billow).clamp(0.0, 1.0) * 0.22 * horizon_fade;
            let r = ((l * (1.0 - cool * 0.80)) * u8::MAX as f32).clamp(0.0, 255.0).round() as u8;
            let g = ((l * (1.0 - cool * 0.25)) * u8::MAX as f32).clamp(0.0, 255.0).round() as u8;
            let b = ((l * (1.0 + cool * 0.48)) * u8::MAX as f32).clamp(0.0, 255.0).round() as u8;
            let p = i * 4;
            row[p..p + 4].copy_from_slice(&[r, g, b, u8::MAX]);
        }
    });
    sky_image(w, h, data, TextureFormat::Rgba8Unorm)
}

/// clear night sky gradient: deep midnight indigo zenith rising smoothly to cool urban horizon
/// skyglow with crisp isotropic circular HDR stars in the upper sky (equirectangular Rgba16Float,
/// v = 0 zenith, v = 0.5 horizon)
fn night_image(d: &SkyDef) -> Image {
    use rayon::prelude::*;
    let [w, h] = [(d.cloud_pixels[0] * 6).max(3072), (d.cloud_pixels[1] * 6).max(1536)];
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
    // fine uniform-area angular star cell grid (~0.375 deg per cell) so stars stay crisp pinpoints
    let cell_rows = 240.0f32;
    let d_theta = std::f32::consts::FRAC_PI_2 / cell_rows;
    data.par_chunks_mut(w * 8).enumerate().for_each(|(j, row)| {
        let v = (j as f32 + 0.5) / h as f32;
        let theta = std::f32::consts::PI * v;
        let sin_el = theta.cos().max(0.0);
        let cos_el = theta.sin();
        // deep midnight indigo zenith fading to restrained cool urban horizon skyglow
        let horizon = (1.0 - sin_el).powf(3.0);
        let base_r = 0.018 + 0.13 * horizon;
        let base_g = 0.032 + 0.20 * horizon;
        let base_b = 0.084 + 0.36 * horizon;
        // stars fade out gently into urban horizon haze and away from the zenith pole
        let star_vis = ((sin_el - 0.10) / 0.26).clamp(0.0, 1.0) * ((1.0 - sin_el) * 14.0).clamp(0.0, 1.0);
        let row_f = theta / d_theta;
        let cj0 = row_f.floor() as i32;
        for i in 0..w {
            let mut r = base_r;
            let mut g = base_g;
            let mut b = base_b;
            if star_vis > 0.0 && v < 0.49 {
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
                            // crisp pinpoint circular stars with realistic magnitude distribution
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
fn spawn(mut commands: Commands, defs: Res<Defs>, map: Res<TheMap>, lens: Res<crate::Lens>, mut clusters: Option<ResMut<GlobalClusterSettings>>, mut media: ResMut<Assets<ScatteringMedium>>, mut meshes: ResMut<Assets<Mesh>>, mut standard: ResMut<Assets<StandardMaterial>>) {
    let d = &defs.light;
    if let Some(c) = clusters.as_mut() {
        if let Some(gpu) = c.gpu_clustering.as_mut() {
            gpu.initial_z_slice_list_capacity = gpu.initial_z_slice_list_capacity.max(16_384);
            gpu.initial_index_list_capacity = gpu.initial_index_list_capacity.max(131_072);
        }
    }
    let medium = media.add(ScatteringMedium::earth(d.sky.falloff_resolution, d.sky.phase_resolution));
    commands.spawn(Atmosphere::earth(medium));
    commands.spawn((
        DirectionalLight { illuminance: d.sun.outside_lux as f32, shadow_maps_enabled: true, shadow_normal_bias: d.shadows.normal_bias as f32, ..default() },
        CascadeShadowConfigBuilder { num_cascades: d.shadows.cascades, first_cascade_far_bound: d.shadows.first_cascade as f32, maximum_distance: d.shadows.max_distance as f32, ..default() }.build(),
        Transform::default(),
        Sun,
    ));
    commands.spawn((DirectionalLight { illuminance: 0.0, shadow_maps_enabled: false, ..default() }, Transform::default(), Moon));
    lamps::spawn(&mut commands, &map.0, &d.lamps, &d.planck);
    rooms::spawn(&mut commands, &map.0, &d.rooms, &d.planck);
    // sky domes start hidden with textures generated lazily on first use in `follow` (clear
    // daylight never pays for procedural overcast cloud or 3072x1536 HDR starfield synthesis)
    let deck = standard.add(StandardMaterial { base_color: Color::NONE, emissive_texture: None, emissive_exposure_weight: 1.0, alpha_mode: AlphaMode::Blend, cull_mode: None, reflectance: 0.0, perceptual_roughness: 1.0, fog_enabled: false, ..default() });
    // beyond everything the map draws and always enclosing top_height (Sphere radius 0.5 -> world radius 0.92 * far);
    // Bevy's UV sphere places its v=0 pole on +Z, so rotate -90 deg around X to put v=0 at +Y (zenith) and v=0.5 on the horizon
    let scale = (1.84 * lens.far.max(defs.camera.top_height * 1.25)) as f32;
    let sphere = meshes.add(Sphere::default().mesh().uv(64, 32));
    let dome_rot = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    commands.spawn((Mesh3d(sphere.clone()), MeshMaterial3d(deck.clone()), Transform::from_rotation(dome_rot).with_scale(Vec3::splat(scale)), NotShadowCaster, NotShadowReceiver, Visibility::Hidden, Cloud(deck)));
    let night = standard.add(StandardMaterial { base_color: Color::NONE, emissive_texture: None, emissive_exposure_weight: 1.0, alpha_mode: AlphaMode::Blend, cull_mode: None, reflectance: 0.0, perceptual_roughness: 1.0, fog_enabled: false, ..default() });
    commands.spawn((Mesh3d(sphere), MeshMaterial3d(night.clone()), Transform::from_rotation(dome_rot).with_scale(Vec3::splat(scale * 1.02)), NotShadowCaster, NotShadowReceiver, Visibility::Hidden, NightSky(night)));
}

/// where the sun is, how bright the day is and what the exposure is, at the conditions over a map
pub fn lighting(c: &Conditions, meta: &map::schema::Meta, d: &LightDef) -> Lighting {
    let s = c.time.sun(meta.lat, meta.lon);
    let day = sky::daylight(s.elevation, c.weather.cloud, d.sun.outside_lux, &d.daylight);
    let moon = moon::at(&c.time, meta.lat, meta.lon, (s.azimuth, s.elevation), &d.moon);
    let metered = sky::metered_lux(s.elevation, &day);
    Lighting { elevation: s.elevation, azimuth: s.azimuth, daylight_lux: day.global, ev100: sky::ev100(metered, &d.exposure), lamps_on: day.global < d.lamps.switch_lux, moon }
}

#[allow(clippy::too_many_arguments)]
fn follow(
    conditions: Res<Conditions>,
    defs: Res<Defs>,
    map: Res<TheMap>,
    mut table: ResMut<Table>,
    mut materials: ResMut<Assets<World>>,
    mut now: ResMut<Lighting>,
    mut sun: Query<(&mut Transform, &mut DirectionalLight), (With<Sun>, Without<Moon>)>,
    mut moon_light: Query<(&mut Transform, &mut DirectionalLight), (With<Moon>, Without<Sun>)>,
    mut lamps: Query<&mut Visibility, With<Lamp>>,
    mut cams: Query<(&mut Exposure, &mut DistanceFog, &mut AtmosphereEnvironmentMapLight, Option<&crate::ui::minimap::PlanCamera>)>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut images: ResMut<Assets<Image>>,
    mut standard: ResMut<Assets<StandardMaterial>>,
    mut deck: Query<(&Cloud, &mut Visibility), (Without<Lamp>, Without<Sun>, Without<Moon>, Without<NightSky>)>,
    mut night_sky: Query<(&NightSky, &mut Visibility), (Without<Lamp>, Without<Sun>, Without<Moon>, Without<Cloud>)>,
) {
    let d = &defs.light;
    let l = lighting(&conditions, &map.0.meta, d);
    *now = l;
    let s = conditions.time.sun(map.0.meta.lat, map.0.meta.lon);
    let day = sky::daylight(s.elevation, conditions.weather.cloud, d.sun.outside_lux, &d.daylight);
    let (el, az) = (s.elevation.to_radians(), s.azimuth.to_radians());
    let to_sun = to_bevy([az.sin() * el.cos(), az.cos() * el.cos(), el.sin()]).normalize();
    // fade sun smoothly out through civil twilight (-6..0 deg) so the atmosphere does not cast
    // pink residual scatter from an underground sun at midnight
    let sun_fade = ((s.elevation + 6.0) / 6.0).clamp(0.0, 1.0).powi(2);
    for (mut t, mut light) in &mut sun {
        *t = Transform::default().looking_to(-to_sun, Vec3::Y);
        light.illuminance = (d.sun.outside_lux * day.direct * sun_fade) as f32;
        light.shadow_maps_enabled = s.elevation > 0.0;
    }
    let m = l.moon;
    let (mel, maz) = (m.elevation.to_radians(), m.azimuth.to_radians());
    let to_moon = to_bevy([maz.sin() * mel.cos(), maz.cos() * mel.cos(), mel.sin()]).normalize();
    for (mut t, mut light) in &mut moon_light {
        *t = Transform::default().looking_to(-to_moon, Vec3::Y);
        light.illuminance = (moon::lux(&m, &d.moon) * day.direct) as f32;
    }
    for mut v in &mut lamps {
        *v = if l.lamps_on { Visibility::Inherited } else { Visibility::Hidden };
    }
    let night_share = 1.0 - (day.global / d.lamps.switch_lux).clamp(0.0, 1.0);
    // the atmosphere's sky light dims with the sun it is lit by; the cloud's light makes up the
    // rest of the day's diffuse light, and after dark a gentle cool urban skyglow keeps silhouettes
    // readable while staying shaded under eaves by the baked sky occlusion
    let cloud = conditions.weather.cloud.clamp(0.0, 1.0);
    let clear = sky::daylight(s.elevation, 0.0, d.sun.outside_lux, &d.daylight);
    let cloud_lux = (day.sky - clear.sky * (1.0 - cloud)).max(0.0);
    let night_lux = d.sky.night_lux * night_share;
    let amb_lux = cloud_lux + night_lux;
    ambient.brightness = (amb_lux / std::f64::consts::PI) as f32;
    let nc = LinearRgba::from(Color::srgb_u8(d.sky.night_colour[0], d.sky.night_colour[1], d.sky.night_colour[2]));
    let night_mix = if amb_lux > 0.0 { (night_lux / amb_lux) as f32 } else { 0.0 };
    ambient.color = Color::LinearRgba(LinearRgba::WHITE.mix(&nc, night_mix));
    let grey = LinearRgba::from(Color::srgb_u8(d.fog.colour[0], d.fog.colour[1], d.fog.colour[2]));
    let storm = LinearRgba::rgb(0.68, 0.72, 0.78);
    let cloud_tint = grey.mix(&storm, (conditions.weather.wet * 0.45) as f32);
    let horizon_tint = cloud_tint.mix(&nc, night_mix);
    // exposed CIE overcast horizon luminance (sin_el = 0 -> 3/7 of mean sky / exposure) so weather
    // fog dissolves distant hills seamlessly into the sky dome at every hour and weather
    let bevy_exposure = 2.0_f64.powf(l.ev100) * 1.2;
    let horizon_lum = ((day.sky + night_lux * 0.45 / d.sky.cloud_zenith_gain.max(f64::EPSILON)) * (3.0 / 7.0) / std::f64::consts::PI) / bevy_exposure;
    let fog_col = horizon_tint * horizon_lum.clamp(0.0, 1.0) as f32;
    let overcast_env = 1.0 - 0.75 * cloud;
    for (mut e, mut fog, mut env, is_plan) in &mut cams {
        if is_plan.is_some() {
            // keep the orthographic minimap/big-map crisp in fog and gently lifted after dark
            // so nocturnal wildlife players can read streets, alleys, and yards clearly
            *e = Exposure { ev100: (l.ev100 - 1.5 * night_share) as f32 };
            *fog = DistanceFog { color: Color::NONE, ..default() };
            env.intensity = (d.sky.env_intensity * overcast_env * (0.22 + 0.78 * (1.0 - night_share))) as f32;
        } else {
            *e = Exposure { ev100: l.ev100 as f32 };
            *fog = weather_fog(&conditions.weather, fog_col);
            env.intensity = (d.sky.env_intensity * overcast_env * (0.08 + 0.92 * (1.0 - night_share))) as f32;
        }
    }
    for (c, mut vis) in &mut deck {
        let show = cloud > 0.0;
        *vis = if show { Visibility::Inherited } else { Visibility::Hidden };
        if let Some(mut m) = standard.get_mut(&c.0) {
            if show && m.emissive_texture.is_none() {
                m.emissive_texture = Some(images.add(cloud_image(&d.sky)));
            }
            m.base_color = Color::LinearRgba(LinearRgba::BLACK.with_alpha(cloud as f32));
            let cloud_glow = (day.sky * d.sky.cloud_zenith_gain + night_lux * 0.45) / std::f64::consts::PI;
            m.emissive = horizon_tint * cloud_glow as f32;
        }
    }
    // clear night skyglow dome: smooth navy-to-horizon glow and subtle stars once daylight fades
    let clear_night = (night_share * (1.0 - cloud)) as f32;
    for (ns, mut vis) in &mut night_sky {
        let show = clear_night > 0.01;
        *vis = if show { Visibility::Inherited } else { Visibility::Hidden };
        if let Some(mut m) = standard.get_mut(&ns.0) {
            if show && m.emissive_texture.is_none() {
                m.emissive_texture = Some(images.add(night_image(&d.sky)));
            }
            m.base_color = Color::LinearRgba(LinearRgba::BLACK.with_alpha(clear_night));
            let lum = (d.sky.night_lux / std::f64::consts::PI * 0.55) as f32 * clear_night;
            m.emissive = LinearRgba::rgb(lum, lum, lum);
        }
    }
    let around = sky::surround(s.elevation, &day, d.bounce.surround_albedo) + night_lux * d.bounce.surround_albedo / std::f64::consts::PI * 0.45;
    material::follow(&defs.materials, &conditions.weather, &defs.weather, place(&map.0, &l, d), l.lamps_on, around, &mut table, &mut materials);
}

/// what the materials' looks read from the map and the light: the daylight now, the share of the
/// year's months that freeze (none without the climate normals) and the night switch threshold
pub fn place(map: &map::schema::Map, l: &Lighting, d: &LightDef) -> crate::material::look::Place {
    let months = map::calendar::month_days(1).len() as f64;
    let frost = map.season.as_ref().map_or(0.0, |s| s.freezing_months.len() as f64 / months);
    crate::material::look::Place { daylight_lux: l.daylight_lux, frost, switch_lux: d.lamps.switch_lux }
}

/// the weather's fog: the extinction of its visibility (none when it states none), tinted and
/// exposed to match the horizon sky dome so distant terrain dissolves seamlessly into mist
pub fn weather_fog(w: &Weather, colour: LinearRgba) -> DistanceFog {
    if w.visibility <= 0.0 {
        return DistanceFog { color: Color::NONE, ..default() };
    }
    DistanceFog { color: Color::LinearRgba(colour.with_alpha(1.0)), falloff: FogFalloff::from_visibility(w.visibility as f32), ..default() }
}

/// a frame's conditions from the defaults, and what overrides them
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

    #[test]
    fn sky_dome_rotation_aligns_uv_sphere_pole_to_zenith() {
        let rot = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
        // Bevy's Sphere::uv puts v=0 at +Z; after rotating, it must point to +Y (zenith)
        let zenith = rot * Vec3::Z;
        assert!((zenith - Vec3::Y).length() < 1e-5, "expected +Y zenith, got {zenith:?}");
        // equator point (+X, 0, 0) stays on horizon (y = 0)
        assert!((rot * Vec3::X).y.abs() < 1e-5);
    }
}
