pub mod frame;
pub mod look;
pub(crate) mod noise;
mod road;

use crate::assets;
use crate::light::weather::{Weather, WeatherDef};
use anyhow::{bail, Result};
use bevy::asset::{embedded_asset, embedded_path, AssetPath};
use bevy::math::Affine2;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BakeDef {
    pub anisotropy: u16,
    pub alpha_cutoff: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TextureDef {
    pub tile: [f32; 2],
    #[serde(default)]
    pub file: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub roughness: f32,
    pub metallic: f32,
    pub reflectance: f32,
    #[serde(default)]
    pub texture: Option<String>,
    pub wet: bool,
    pub snow: bool,
    pub solid: bool,
    #[serde(default)]
    pub glow: f32,
    #[serde(default)]
    pub look: look::Look,
    #[serde(default)]
    pub alpha: Option<f32>,
    #[serde(default = "yes")]
    pub fog: bool,
    #[serde(default)]
    pub triplanar: bool,
    #[serde(default)]
    pub anti_tile: bool,
    #[serde(default = "yes")]
    pub cast_shadows: bool,
    #[serde(default)]
    pub puddles: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct MaterialsDef {
    pub material: BTreeMap<String, Row>,
    pub bake: BakeDef,
    pub sheet: crate::shots::sheet::SheetDef,
    pub texture: BTreeMap<String, TextureDef>,
    pub look: look::LookDef,
}

impl MaterialsDef {
    pub fn row(&self, key: &str) -> Result<(&str, &Row)> {
        if let Some((k, r)) = self.material.get_key_value(key) {
            return Ok((k, r));
        }
        let unknown = key.split_once('/').map(|(g, _)| format!("{g}/unknown"));
        match unknown.as_deref().and_then(|u| self.material.get_key_value(u)) {
            Some((k, r)) => {
                static SAID: std::sync::OnceLock<std::sync::Mutex<std::collections::BTreeSet<String>>> = std::sync::OnceLock::new();
                if SAID.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner()).insert(key.to_string()) {
                    eprintln!("material {key} is not in defs/render/materials.toml: drawn as {k}");
                }
                Ok((k, r))
            }
            None => bail!("material {key} is not in defs/render/materials.toml, nor its group's unknown row"),
        }
    }

    pub fn check(&self) -> Result<()> {
        if self.bake.anisotropy == 0 {
            bail!("bake.anisotropy must be >= 1 in defs/render/materials.toml");
        }
        for (k, r) in &self.material {
            if let Some(t) = &r.texture {
                if !self.texture.contains_key(t) {
                    bail!("material {k}: no texture {t} in defs/render/materials.toml");
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DrainWell {
    pub center: Vec3,
    pub axis: Vec2,
    pub half_w: f32,
    pub half_d: f32,
    pub half_h: f32,
}

#[derive(ShaderType, Reflect, Debug, Clone, Copy)]
pub struct SurfaceUniform {
    pub weather: Vec4,
    pub answer: Vec4,
    pub snow: Vec4,
    pub cut: Vec4,
    pub cut_from: Vec4,
    pub bounce: Vec4,
    pub look: Vec4,
    pub tex: Vec4,
    pub rooms: Vec4,
    pub rooms_light: Vec4,
    pub lamp: Vec4,
    pub water: Vec4,
    pub waves: [Vec4; 3],
    pub ripples: Vec4,
    pub wind: Vec4,
    pub shiver: Vec4,
    pub wear: Vec4,
    pub damp: Vec4,
    pub grime: Vec4,
    pub place: Vec4,
    pub sun_dir: Vec4,
    pub env: Vec4,
    pub indoor_cut: Vec4,
    pub indoor_meta: Vec4,
    pub drain_wells: [Vec4; 32],
    pub road: Vec4,
    pub terrain: Vec4,
}

impl Default for SurfaceUniform {
    fn default() -> Self {
        Self {
            weather: Vec4::ZERO,
            answer: Vec4::ZERO,
            snow: Vec4::ZERO,
            cut: Vec4::ZERO,
            cut_from: Vec4::ZERO,
            bounce: Vec4::ZERO,
            look: Vec4::ZERO,
            tex: Vec4::ZERO,
            rooms: Vec4::ZERO,
            rooms_light: Vec4::ZERO,
            lamp: Vec4::ZERO,
            water: Vec4::ZERO,
            waves: [Vec4::ZERO; 3],
            ripples: Vec4::ZERO,
            wind: Vec4::ZERO,
            shiver: Vec4::ZERO,
            wear: Vec4::ZERO,
            damp: Vec4::ZERO,
            grime: Vec4::ZERO,
            place: Vec4::ZERO,
            sun_dir: Vec4::new(0.4, 0.8, 0.4, 0.0),
            env: Vec4::ZERO,
            indoor_cut: Vec4::ZERO,
            indoor_meta: Vec4::new(-1.0e6, 0.0, 0.0, 0.0),
            drain_wells: [Vec4::ZERO; 32],
            road: Vec4::ZERO,
            terrain: Vec4::ZERO,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct SurfaceKey {
    pub cut_active: bool,
    pub alpha_mask: bool,
    pub sways: bool,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
#[bind_group_data(SurfaceKey)]
#[data(50, SurfaceUniform, binding_array(101))]
#[bindless(index_table(range(50..55), binding(100)))]
pub struct Surface {
    pub u: SurfaceUniform,
    #[texture(51)]
    pub lit: Handle<Image>,
    #[texture(52)]
    #[sampler(53)]
    pub pavement: Option<Handle<Image>>,
    #[texture(54)]
    pub frame: Handle<Image>,
    pub alpha_mask: bool,
}

impl From<&Surface> for SurfaceUniform {
    fn from(s: &Surface) -> Self {
        s.u
    }
}

impl From<&Surface> for SurfaceKey {
    fn from(s: &Surface) -> Self {
        let u = &s.u;
        let cut_active = (u.indoor_meta.y > 0.5 && u.indoor_meta.x > -1.0e4)
            || (u.indoor_meta.z > 0.5 && u.indoor_meta.w > 0.5)
            || (u.cut.w > 0.0 && u.cut_from.w > 0.0);
        Self { cut_active, alpha_mask: s.alpha_mask, sways: u.look.y >= 0.5 }
    }
}

impl MaterialExtension for Surface {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("world.wesl")).with_source("embedded"))
    }

    fn prepass_fragment_shader() -> ShaderRef {
        Self::fragment_shader()
    }

    fn vertex_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("sway.wesl")).with_source("embedded"))
    }

    fn prepass_vertex_shader() -> ShaderRef {
        Self::vertex_shader()
    }

    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> std::result::Result<(), SpecializedMeshPipelineError> {
        if key.bind_group_data.cut_active {
            if let Some(frag) = descriptor.fragment.as_mut() {
                frag.shader_defs.push("SURFACE_CUT_AWAY".into());
            }
        }
        if key.bind_group_data.alpha_mask {
            if let Some(frag) = descriptor.fragment.as_mut() {
                frag.shader_defs.push("SURFACE_ALPHA_MASK".into());
            }
        }
        if key.bind_group_data.sways {
            descriptor.vertex.shader_defs.push("SURFACE_SWAY".into());
        }
        Ok(())
    }
}

pub type World = ExtendedMaterial<StandardMaterial, Surface>;

struct Uploaded {
    albedo: Handle<Image>,
    normal: Handle<Image>,
    orm: Handle<Image>,
}

struct TexCtx {
    root: PathBuf,
    weather: Weather,
    place: look::Place,
    lamps_on: bool,
    max_texture_dim: u32,
    anisotropy: u16,
    textures: BTreeMap<String, Uploaded>,
    pavement: Option<(Handle<Image>, f32)>,
    drain_wells: Vec<DrainWell>,
    indoor_cut: Option<([f32; 4], f32)>,
    env: Vec4,
}

#[derive(Resource, Default)]
pub struct Table {
    pub handles: BTreeMap<String, Handle<World>>,
    pub lit: Handle<Image>,
    ctx: Option<TexCtx>,
}

fn is_excavatable(key: &str) -> bool {
    matches!(
        key,
        "ground" | "asphalt" | "curb" | "paving" | "concrete" | "sidewalk" | "sett" | "gravel" | "soil" | "mulch" | "litter" | "grass" | "ballast" | "marking"
    )
}

fn is_indoor_cuttable(key: &str) -> bool {
    key.starts_with("wall")
        || key.starts_with("roof")
        || key.starts_with("floor")
        || key.starts_with("inner_wall")
        || key.starts_with("glass")
        || matches!(key, "door" | "window" | "frame" | "trim" | "plinth" | "stair" | "deck" | "fabric")
}

fn pack_wells(u: &mut SurfaceUniform, wells: &[DrainWell]) {
    let n = wells.len().min(16);
    u.indoor_meta.w = n as f32;
    for i in 0..n {
        let w = wells[i];
        u.drain_wells[2 * i] = Vec4::new(w.center.x, w.center.y, w.center.z, w.half_w);
        u.drain_wells[2 * i + 1] = Vec4::new(w.axis.x, w.axis.y, w.half_d, w.half_h);
    }
    for i in n..16 {
        u.drain_wells[2 * i] = Vec4::ZERO;
        u.drain_wells[2 * i + 1] = Vec4::ZERO;
    }
}

fn apply_indoor(u: &mut SurfaceUniform, cut: Option<([f32; 4], f32)>) {
    match cut {
        Some((bb, ceil_y)) => {
            u.indoor_cut = Vec4::new(bb[0], bb[1], bb[2], bb[3]);
            u.indoor_meta.x = ceil_y;
        }
        None => {
            u.indoor_cut = Vec4::ZERO;
            u.indoor_meta.x = -1.0e6;
        }
    }
}

impl Table {
    pub fn ensure<'a>(
        &mut self,
        rows: impl IntoIterator<Item = &'a str>,
        defs: &MaterialsDef,
        wd: &WeatherDef,
        images: &mut Assets<Image>,
        materials: &mut Assets<World>,
    ) {
        let Some(ctx) = self.ctx.as_mut() else { return };
        let mut missing_rows: Vec<&'a str> = Vec::new();
        for k in rows {
            if !self.handles.contains_key(k) && defs.material.contains_key(k) && !missing_rows.contains(&k) {
                missing_rows.push(k);
            }
        }
        if missing_rows.is_empty() {
            return;
        }
        let tex_dir = ctx.root.join("assets").join("textures").join("world");
        let aniso = ctx.anisotropy.max(1);
        let max_dim = ctx.max_texture_dim.max(64);
        let mut stems: Vec<String> = Vec::new();
        for &k in &missing_rows {
            if let Some(t) = &defs.material[k].texture {
                let stem = defs.texture[t.as_str()].file.as_deref().unwrap_or(t.as_str());
                if !ctx.textures.contains_key(stem) && !stems.iter().any(|s| s == stem) {
                    stems.push(stem.to_string());
                }
            }
        }
        if !stems.is_empty() {
            use rayon::prelude::*;
            let jobs: Vec<(&str, &str, bool, bool)> = stems
                .iter()
                .flat_map(|s| [
                    (s.as_str(), "_albedo.png", true, false),
                    (s.as_str(), "_normal.png", false, true),
                    (s.as_str(), "_orm.png", false, false),
                ])
                .collect();
            let decoded: Vec<(&str, &str, Image)> = jobs
                .into_par_iter()
                .map(|(stem, suf, srgb, normal)| {
                    let path = tex_dir.join(format!("{stem}{suf}"));
                    let img = assets::load_png_image(&path, srgb, normal, true, aniso, max_dim)
                        .unwrap_or_else(|e| panic!("missing or invalid world texture {}: {e:#}", path.display()));
                    (stem, suf, img)
                })
                .collect();
            let mut by_stem: BTreeMap<&str, [Option<Image>; 3]> = BTreeMap::new();
            for (stem, suf, img) in decoded {
                let slot = match suf {
                    "_albedo.png" => 0,
                    "_normal.png" => 1,
                    _ => 2,
                };
                by_stem.entry(stem).or_default()[slot] = Some(img);
            }
            for (stem, [alb, nrm, orm]) in by_stem {
                ctx.textures.insert(
                    stem.to_string(),
                    Uploaded {
                        albedo: images.add(alb.unwrap()),
                        normal: images.add(nrm.unwrap()),
                        orm: images.add(orm.unwrap()),
                    },
                );
            }
        }
        for k in missing_rows {
            let row = &defs.material[k];
            let double_sided = row.alpha.is_some()
                || matches!(row.look, look::Look::Foliage | look::Look::Water | look::Look::ClearWater | look::Look::StreamWater | look::Look::Unlit);
            let mut base = StandardMaterial {
                base_color: Color::WHITE,
                perceptual_roughness: row.roughness,
                metallic: row.metallic,
                reflectance: row.reflectance,
                double_sided,
                cull_mode: if double_sided { None } else { Some(Face::Back) },
                fog_enabled: row.fog,
                unlit: row.look == look::Look::Unlit,
                ..default()
            };
            if let Some(a) = row.alpha {
                base.alpha_mode = AlphaMode::Premultiplied;
                base.base_color = base.base_color.with_alpha(a);
            }
            if row.look == look::Look::Foliage {
                base.diffuse_transmission = defs.look.foliage.diffuse_transmission;
            }
            let mut has_tex = false;
            if let Some(t) = &row.texture {
                let td = &defs.texture[t.as_str()];
                let stem = td.file.as_deref().unwrap_or(t.as_str());
                if let Some(u) = ctx.textures.get(stem) {
                    base.base_color_texture = Some(u.albedo.clone());
                    base.normal_map_texture = Some(u.normal.clone());
                    base.metallic_roughness_texture = Some(u.orm.clone());
                    base.occlusion_texture = Some(u.orm.clone());
                    base.uv_transform = Affine2::from_scale(Vec2::new(1.0 / td.tile[0], 1.0 / td.tile[1]));
                    has_tex = true;
                }
            }
            let glow = if ctx.lamps_on { row.glow } else { 0.0 };
            base.emissive = LinearRgba::rgb(glow, glow, glow);
            let mut u = uniform(row, has_tex, k, &ctx.weather, wd, &defs.look, ctx.place);
            u.env = ctx.env;
            apply_indoor(&mut u, ctx.indoor_cut);
            pack_wells(&mut u, &ctx.drain_wells);
            let pavement = ctx.pavement.as_ref().filter(|_| matches!(k, "asphalt" | "sidewalk" | "paving" | "sett" | "curb")).map(|(image, scale)| {
                u.road = Vec4::new(*scale, if k == "asphalt" { 1.0 } else { 0.0 }, if k == "curb" { 1.0 } else { 0.0 }, if k == "sidewalk" { 1.0 } else { 0.0 });
                image.clone()
            });
            let alpha_mask = matches!(base.alpha_mode, AlphaMode::Mask(_));
            let h = materials.add(World { base, extension: Surface { u, lit: self.lit.clone(), pavement, frame: frame::IMAGE, alpha_mask } });
            self.handles.insert(k.to_string(), h);
        }
    }
}

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "world.wesl");
    embedded_asset!(app, "sway.wesl");
    app.add_plugins(MaterialPlugin::<World>::default()).init_resource::<Table>();
    frame::plugin(app);
    if let Some(render) = app.get_sub_app_mut(bevy::render::RenderApp) {
        use bevy::render::batching::gpu_preprocessing::{GpuPreprocessingMode, GpuPreprocessingSupport};
        render.add_systems(bevy::render::RenderStartup, |mut support: ResMut<GpuPreprocessingSupport>| {
            support.max_supported_mode = GpuPreprocessingMode::None;
        });
    }
}

fn anti_tile_mode(row: &Row, textured: bool) -> u8 {
    if !textured || !(row.anti_tile || row.triplanar) {
        return 0;
    }
    match row.texture.as_deref() {
        Some("brick" | "siding" | "roof_tile" | "roof_slate" | "paving") => 1,
        _ => 2,
    }
}

#[allow(clippy::too_many_arguments)]
fn uniform(row: &Row, textured: bool, key: &str, w: &Weather, d: &WeatherDef, l: &look::LookDef, place: look::Place) -> SurfaceUniform {
    let flag = |b: bool| if b { 1.0 } else { 0.0 };
    let s = LinearRgba::from(Color::srgb_u8(d.surface.snow_colour[0], d.surface.snow_colour[1], d.surface.snow_colour[2]));
    let mut u = SurfaceUniform {
        weather: Vec4::new(w.wet as f32, w.snow as f32, d.surface.snow_up as f32, d.surface.wet_albedo as f32),
        answer: Vec4::new(flag(row.wet), flag(row.snow), d.surface.wet_roughness as f32, d.surface.snow_roughness as f32),
        snow: Vec4::new(s.red, s.green, s.blue, 1.0),
        cut: Vec4::ZERO,
        cut_from: Vec4::new(0.0, 0.0, 0.0, if row.look == look::Look::Foliage && key != "sward" { FOLIAGE_CUT } else { flag(row.solid || is_excavatable(key) || key == "sward") }),
        indoor_meta: Vec4::new(-1.0e6, flag(is_indoor_cuttable(key)), flag(is_excavatable(key)), 0.0),
        ..default()
    };
    look::uniform(
        &mut u,
        look::RowLook {
            look: row.look,
            textured,
            triplanar: row.triplanar,
            anti_tile: anti_tile_mode(row, textured),
            puddles: row.puddles,
        },
        l,
        w,
        place,
    );
    if key == "sward" {
        u.look.y = 2.0;
    }
    u.terrain = match key {
        "ground" | "grass" => Vec4::new(1.0, 0.85, 0.065, 0.16),
        "soil" => Vec4::new(1.0, 0.0, 0.105, 0.21),
        "litter" => Vec4::new(1.0, -1.0, 0.12, 0.28),
        "mulch" => Vec4::new(1.0, -0.65, 0.085, 0.24),
        "gravel" | "ballast" => Vec4::new(0.62, 0.0, 0.085, 0.10),
        _ => Vec4::ZERO,
    };
    if !textured {
        let untextured_macro = if row.metallic > 0.25 || row.alpha.is_some() || row.look != look::Look::Plain { 0.0 } else { 0.40 };
        u.tex.z = l.macro_tone * untextured_macro;
        u.tex.w = l.macro_rough * untextured_macro;
    }
    u
}

#[allow(clippy::too_many_arguments)]
pub fn surface_for_glb(
    is_foliage: bool,
    cuttable: bool,
    outdoor_weather: bool,
    macro_strength: f32,
    w: &Weather,
    d: &WeatherDef,
    l: &look::LookDef,
    place: look::Place,
) -> SurfaceUniform {
    let flag = |b: bool| if b { 1.0 } else { 0.0 };
    let s = LinearRgba::from(Color::srgb_u8(d.surface.snow_colour[0], d.surface.snow_colour[1], d.surface.snow_colour[2]));
    let mut u = SurfaceUniform {
        weather: Vec4::new(w.wet as f32, w.snow as f32, d.surface.snow_up as f32, d.surface.wet_albedo as f32),
        answer: Vec4::new(flag(outdoor_weather && !is_foliage), flag(outdoor_weather), d.surface.wet_roughness as f32, d.surface.snow_roughness as f32),
        snow: Vec4::new(s.red, s.green, s.blue, 1.0),
        cut: Vec4::ZERO,
        cut_from: Vec4::new(0.0, 0.0, 0.0, if is_foliage { FOLIAGE_CUT } else { 1.0 }),
        indoor_meta: Vec4::new(-1.0e6, flag(cuttable), 0.0, 0.0),
        ..default()
    };
    look::uniform(
        &mut u,
        look::RowLook {
            look: if is_foliage { look::Look::Foliage } else { look::Look::Plain },
            textured: false,
            triplanar: false,
            anti_tile: 0,
            puddles: false,
        },
        l,
        w,
        place,
    );
    let m = macro_strength.max(0.0);
    u.tex.z = l.macro_tone * m;
    u.tex.w = l.macro_rough * m;
    u
}

#[allow(clippy::too_many_arguments)]
pub fn build_with_limits(
    root: PathBuf,
    defs: &MaterialsDef,
    weather: &Weather,
    wd: &WeatherDef,
    place: look::Place,
    only: &std::collections::BTreeSet<&str>,
    max_texture_dim: u32,
    anisotropy: u16,
    map: Option<&map::schema::Map>,
    images: &mut Assets<Image>,
    materials: &mut Assets<World>,
) -> Table {
    let mut table = Table {
        handles: BTreeMap::new(),
        lit: images.add(look::lit_image(&[])),
        ctx: Some(TexCtx {
            root,
            weather: weather.clone(),
            place,
            lamps_on: false,
            max_texture_dim: max_texture_dim.max(64),
            anisotropy: anisotropy.max(1),
            textures: BTreeMap::new(),
            pavement: map.and_then(|m| road::bake(m, max_texture_dim)).map(|(image, scale)| (images.add(image), scale)),
            drain_wells: Vec::new(),
            indoor_cut: None,
            env: Vec4::ZERO,
        }),
    };
    table.ensure(only.iter().copied(), defs, wd, images, materials);
    table
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn build(
    root: PathBuf,
    defs: &MaterialsDef,
    weather: &Weather,
    wd: &WeatherDef,
    place: look::Place,
    only: &std::collections::BTreeSet<&str>,
    images: &mut Assets<Image>,
    materials: &mut Assets<World>,
) -> Table {
    build_with_limits(root, defs, weather, wd, place, only, 2048, defs.bake.anisotropy, None, images, materials)
}

#[allow(clippy::too_many_arguments)]
pub fn follow(
    defs: &MaterialsDef,
    weather: &Weather,
    wd: &WeatherDef,
    place: look::Place,
    env: Vec4,
    lamps_on: bool,
    table: &mut Table,
    extra: &[Handle<World>],
    materials: &mut Assets<World>,
) {
    if let Some(ctx) = table.ctx.as_mut() {
        ctx.weather = weather.clone();
        ctx.place = place;
        ctx.env = env;
        ctx.lamps_on = lamps_on;
    }
    for (key, h) in &table.handles {
        let (Some(mut m), Some(row)) = (materials.get_mut(h), defs.material.get(key)) else { continue };
        let cut = (m.extension.u.cut, m.extension.u.cut_from);
        let indoor_cut = m.extension.u.indoor_cut;
        let indoor_meta = m.extension.u.indoor_meta;
        let drain_wells = m.extension.u.drain_wells;
        let road = m.extension.u.road;
        let textured = m.base.base_color_texture.is_some();
        m.extension.u = uniform(row, textured, key, weather, wd, &defs.look, place);
        m.extension.u.env = env;
        (m.extension.u.cut, m.extension.u.cut_from) = (cut.0, cut.1.truncate().extend(m.extension.u.cut_from.w));
        m.extension.u.indoor_cut = indoor_cut;
        m.extension.u.indoor_meta = indoor_meta;
        m.extension.u.drain_wells = drain_wells;
        m.extension.u.road = road;
        let glow = if lamps_on { row.glow } else { 0.0 };
        m.base.emissive = LinearRgba::rgb(glow, glow, glow);
    }
    let sd = place.sun_dir.normalize_or(Vec3::new(0.4, 0.8, 0.4).normalize());
    for h in extra {
        let Some(mut m) = materials.get_mut(h) else { continue };
        m.extension.u.weather.x = weather.wet as f32;
        m.extension.u.weather.y = weather.snow as f32;
        m.extension.u.wind.x = weather.wind as f32;
        m.extension.u.place.x = place.daylight_lux as f32;
        m.extension.u.place.y = place.frost as f32;
        m.extension.u.place.w = place.switch_lux as f32;
        m.extension.u.sun_dir = Vec4::new(sd.x, sd.y, sd.z, m.extension.u.sun_dir.w);
        m.extension.u.env = env;
    }
}

pub const FOLIAGE_CUT: f32 = 2.0;

pub fn cut(table: &Table, extra: &[Handle<World>], materials: &mut Assets<World>, frame: &mut frame::Frame, walker: Vec3, camera: Vec3, solid_r: Option<f32>, foliage: Option<(f32, f32)>) {
    frame.walker = walker;
    frame.camera = camera;
    if let Some(r) = solid_r {
        frame.solid_r = r;
    }
    if let Some((r, _)) = foliage {
        frame.foliage_r = r;
    }
    let live = (frame.solid_r > 0.0, frame.foliage_r > 0.0);
    if frame.cutting == Some((live, extra.len())) {
        return;
    }
    frame.cutting = Some((live, extra.len()));
    for h in table.handles.values().chain(extra.iter()) {
        let Some(cur) = materials.get(h) else { continue };
        let flag = cur.extension.u.cut_from.w;
        if flag <= 0.0 {
            continue;
        }
        let on = if flag >= FOLIAGE_CUT - 0.5 { live.1 } else { live.0 };
        let want = if on { 1.0 } else { 0.0 };
        if cur.extension.u.cut.w == want {
            continue;
        }
        if let Some(mut m) = materials.get_mut(h) {
            m.extension.u.cut.w = want;
        }
    }
}

pub fn set_indoor_cut(table: &mut Table, extra: &[Handle<World>], materials: &mut Assets<World>, cut: Option<([f32; 4], f32)>) {
    if let Some(ctx) = table.ctx.as_mut() {
        if ctx.indoor_cut == cut {
            return;
        }
        ctx.indoor_cut = cut;
    }
    for h in table.handles.values().chain(extra.iter()) {
        let Some(cur) = materials.get(h) else { continue };
        if cur.extension.u.indoor_meta.y <= 0.5 {
            continue;
        }
        if let Some(mut m) = materials.get_mut(h) {
            apply_indoor(&mut m.extension.u, cut);
        }
    }
}

pub fn set_drain_wells(table: &mut Table, materials: &mut Assets<World>, wells: &[DrainWell]) {
    let sliced = &wells[..wells.len().min(16)];
    if let Some(ctx) = table.ctx.as_mut() {
        if ctx.drain_wells.as_slice() == sliced {
            return;
        }
        ctx.drain_wells = sliced.to_vec();
    }
    for h in table.handles.values() {
        let Some(cur) = materials.get(h) else { continue };
        if cur.extension.u.indoor_meta.z <= 0.5 {
            continue;
        }
        if let Some(mut m) = materials.get_mut(h) {
            pack_wells(&mut m.extension.u, sliced);
        }
    }
}

pub fn noise_sample(x: i32, y: i32) -> f32 {
    noise::hash(x, y, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_world_pbr_textures_exist_and_decode() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let defs: MaterialsDef = map::defs::load("render/materials").expect("materials.toml");
        defs.check().expect("materials check");
        let tex_dir = root.join("assets").join("textures").join("world");
        for (name, td) in &defs.texture {
            let stem = td.file.as_deref().unwrap_or(name.as_str());
            for suf in ["_albedo.png", "_normal.png", "_orm.png"] {
                let p = tex_dir.join(format!("{stem}{suf}"));
                assert!(p.is_file(), "missing texture file {}", p.display());
            }
        }
    }
}
