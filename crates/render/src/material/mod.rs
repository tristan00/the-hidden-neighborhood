//! The material table (defs/render/materials.toml): for every key a piece can name, how its surface
//! answers light, the procedural texture that varies it (painted and baked once at start, in
//! parallel), whether rain and snow change it, whether it is solid, and the light it gives off once
//! the lamps are on. Every key has its own row ("wall/brick": a role and the map's material name);
//! a key without one is an error.

mod bake;
mod bc;
pub mod look;
pub(crate) mod noise;
pub mod paint;

use crate::light::weather::{Weather, WeatherDef};
use anyhow::{bail, Result};
use bake::BakeDef;
use bevy::asset::{embedded_asset, embedded_path, AssetPath};
use bevy::math::Affine2;
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use paint::TextureDef;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::BTreeMap;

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
    /// luminance (cd/m2) given off while the lamps are on
    #[serde(default)]
    pub glow: f32,
    /// what the shader does beyond the standard material ([`look::Look`])
    #[serde(default)]
    pub look: look::Look,
    /// opacity under one: drawn blended over what is behind (clear glazing)
    #[serde(default)]
    pub alpha: Option<f32>,
    /// whether the weather's fog covers it (the sky's own surfaces are not fogged)
    #[serde(default = "yes")]
    pub fog: bool,
    /// an irregular ground texture: laid from three sides by the normal (no stretching on steep
    /// slopes) and its repeat broken by a second, shifted sample
    #[serde(default)]
    pub triplanar: bool,
    /// whether chunk meshes in this row cast shadows (false for flat ground sheets, markings, water)
    #[serde(default = "yes")]
    pub cast_shadows: bool,
    /// whether rain pools standing puddles on flat surfaces of this row (impervious paving/roofs only)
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
    /// the row a piece's key is drawn with ("wall/brick", "roof/unknown", "asphalt"); a key the
    /// table lacks is drawn with its group's unknown row ("roof/x" as "roof/unknown"), reported once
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

    /// every row names a texture that exists
    pub fn check(&self) -> Result<()> {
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

/// what rain and snow do to a surface, in the shader's uniform
#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default)]
pub struct SurfaceUniform {
    pub weather: Vec4,
    pub answer: Vec4,
    pub snow: Vec4,
    /// the cutaway: the walker's eye and the radius (0 off); the camera and whether solid
    pub cut: Vec4,
    pub cut_from: Vec4,
    /// x: the luminance (cd/m2) of the surroundings, lighting what sees no sky
    pub bounce: Vec4,
    /// the look (look.rs `uniform` fills them; world.wesl says what each holds)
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
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct Surface {
    #[uniform(100)]
    pub u: SurfaceUniform,
    /// the windows lit now (look::lit_image), shared by every row
    #[texture(101, sample_type = "float", filterable = false)]
    pub lit: Handle<Image>,
}

impl MaterialExtension for Surface {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("world.wesl")).with_source("embedded"))
    }

    fn prepass_fragment_shader() -> ShaderRef {
        Self::fragment_shader()
    }

    /// leaves and blades sway in both the main pass and the depth/normal/motion/shadow prepass
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("sway.wesl")).with_source("embedded"))
    }

    fn prepass_vertex_shader() -> ShaderRef {
        Self::vertex_shader()
    }
}

pub type World = ExtendedMaterial<StandardMaterial, Surface>;

struct Uploaded {
    tone: Handle<Image>,
    normal: Handle<Image>,
    orm: Handle<Image>,
    tone_scale: f32,
    cut: bool,
}

struct BakeCtx {
    weather: Weather,
    place: look::Place,
    compress: bool,
    lamps_on: bool,
    surround: f64,
    textures: BTreeMap<(String, u32, bool), Uploaded>,
}

/// the engine's material for each row, by row key, and the lit windows' texture they share;
/// rows not needed at startup are painted, baked, and uploaded lazily on first use
#[derive(Resource, Default)]
pub struct Table {
    pub handles: BTreeMap<String, Handle<World>>,
    pub lit: Handle<Image>,
    ctx: Option<BakeCtx>,
}

impl Table {
    /// ensure every row key in `rows` is baked and present in `self.handles` (no-op when already loaded);
    /// paints and bakes missing textures in bounded parallel batches to keep peak commit/RSS low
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
        let mut missing_tex: Vec<(String, u32, bool)> = Vec::new();
        for &k in &missing_rows {
            if let Some(t) = &defs.material[k].texture {
                let r = &defs.material[k];
                let tkey = (t.clone(), r.roughness.to_bits(), r.metallic > 0.0);
                if !ctx.textures.contains_key(&tkey) && !missing_tex.contains(&tkey) {
                    missing_tex.push(tkey);
                }
            }
        }
        // bake in bounded parallel batches so CPU Canvas + mip-chain intermediates are freed after each batch
        const BAKE_BATCH: usize = 8;
        let compress = ctx.compress;
        for chunk in missing_tex.chunks(BAKE_BATCH) {
            let baked: Vec<((String, u32, bool), bake::Baked)> = chunk
                .par_iter()
                .map(|(t, rough_bits, metallic)| {
                    let canvas = paint::paint(&defs.texture[t.as_str()], f32::from_bits(*rough_bits));
                    let mut b = bake::bake(canvas, *metallic, &defs.bake);
                    if compress {
                        // compress grayscale tone + leaf coverage; keep normal maps and ORM uncompressed
                        // so 5-bit BC3 RGB quantization never wipes out fine relief or couples AO/roughness
                        bc::compress(&mut b.tone);
                    }
                    ((t.clone(), *rough_bits, *metallic), b)
                })
                .collect();
            for (tkey, b) in baked {
                ctx.textures.insert(
                    tkey,
                    Uploaded {
                        tone: images.add(b.tone),
                        normal: images.add(b.normal),
                        orm: images.add(b.orm),
                        tone_scale: b.tone_scale,
                        cut: b.cut,
                    },
                );
            }
        }
        for k in missing_rows {
            let row = &defs.material[k];
            let mut base = StandardMaterial {
                base_color: Color::WHITE,
                perceptual_roughness: row.roughness,
                metallic: row.metallic,
                reflectance: row.reflectance,
                double_sided: true,
                cull_mode: None,
                fog_enabled: row.fog,
                unlit: row.look == look::Look::Unlit,
                ..default()
            };
            if let Some(a) = row.alpha {
                // premultiplied alpha so specular Fresnel reflections on clear glazing are not
                // crushed by low transmittance alpha
                base.alpha_mode = AlphaMode::Premultiplied;
                base.base_color = base.base_color.with_alpha(a);
            }
            if row.look == look::Look::Foliage {
                base.diffuse_transmission = defs.look.foliage.diffuse_transmission;
            }
            if let Some(t) = &row.texture {
                let u = &ctx.textures[&(t.clone(), row.roughness.to_bits(), row.metallic > 0.0)];
                let tile = defs.texture[t.as_str()].tile;
                base.base_color = Color::LinearRgba(LinearRgba::rgb(u.tone_scale, u.tone_scale, u.tone_scale));
                base.base_color_texture = Some(u.tone.clone());
                base.normal_map_texture = Some(u.normal.clone());
                base.metallic_roughness_texture = Some(u.orm.clone());
                base.occlusion_texture = Some(u.orm.clone());
                // the texture's roughness is absolute: the factor is one
                base.perceptual_roughness = 1.0;
                base.metallic = if row.metallic > 0.0 { row.metallic } else { 0.0 };
                base.uv_transform = Affine2::from_scale(Vec2::new(1.0 / tile[0], 1.0 / tile[1]));
                // a leaf texture's coverage cuts the card's outline
                if u.cut && row.alpha.is_none() {
                    base.alpha_mode = AlphaMode::Mask(defs.bake.alpha_cutoff);
                }
            }
            let glow = if ctx.lamps_on { row.glow } else { 0.0 };
            base.emissive = LinearRgba::rgb(glow, glow, glow);
            let mut u = uniform(row, &ctx.weather, wd, &defs.look, ctx.place);
            let indoor = k.starts_with("inner_wall") || k.starts_with("floor") || k == "stair";
            u.bounce.x = (ctx.surround * if indoor { 0.08 } else { 1.0 }) as f32;
            let h = materials.add(World { base, extension: Surface { u, lit: self.lit.clone() } });
            self.handles.insert(k.to_string(), h);
        }
    }
}

pub fn plugin(app: &mut App) {
    embedded_asset!(app, "world.wesl");
    embedded_asset!(app, "sway.wesl");
    app.add_plugins(MaterialPlugin::<World>::default()).init_resource::<Table>();
}

fn uniform(row: &Row, w: &Weather, d: &WeatherDef, l: &look::LookDef, place: look::Place) -> SurfaceUniform {
    let flag = |b: bool| if b { 1.0 } else { 0.0 };
    let s = LinearRgba::from(Color::srgb_u8(d.surface.snow_colour[0], d.surface.snow_colour[1], d.surface.snow_colour[2]));
    let mut u = SurfaceUniform {
        weather: Vec4::new(w.wet as f32, w.snow as f32, d.surface.snow_up as f32, d.surface.wet_albedo as f32),
        answer: Vec4::new(flag(row.wet), flag(row.snow), d.surface.wet_roughness as f32, d.surface.snow_roughness as f32),
        snow: Vec4::new(s.red, s.green, s.blue, 1.0),
        cut: Vec4::ZERO,
        cut_from: Vec4::new(0.0, 0.0, 0.0, flag(row.solid)),
        bounce: Vec4::ZERO,
        ..default()
    };
    look::uniform(&mut u, look::RowLook { look: row.look, textured: row.texture.is_some(), triplanar: row.triplanar, puddles: row.puddles }, l, w, place);
    u
}

/// builds the material table, painting and baking only the initial used rows (additional rows
/// are baked lazily via `Table::ensure` if streamed in later during live play)
#[allow(clippy::too_many_arguments)]
pub fn build(
    defs: &MaterialsDef,
    weather: &Weather,
    wd: &WeatherDef,
    place: look::Place,
    compress: bool,
    only: &std::collections::BTreeSet<&str>,
    images: &mut Assets<Image>,
    materials: &mut Assets<World>,
) -> Table {
    let mut table = Table {
        handles: BTreeMap::new(),
        lit: images.add(look::lit_image(&[])),
        ctx: Some(BakeCtx { weather: weather.clone(), place, compress, lamps_on: false, surround: 0.0, textures: BTreeMap::new() }),
    };
    table.ensure(only.iter().copied(), defs, wd, images, materials);
    table
}

/// the weather or the lamps changed: every material follows
#[allow(clippy::too_many_arguments)]
pub fn follow(defs: &MaterialsDef, weather: &Weather, wd: &WeatherDef, place: look::Place, lamps_on: bool, surround: f64, table: &mut Table, materials: &mut Assets<World>) {
    if let Some(ctx) = table.ctx.as_mut() {
        ctx.weather = weather.clone();
        ctx.place = place;
        ctx.lamps_on = lamps_on;
        ctx.surround = surround;
    }
    for (key, h) in &table.handles {
        let (Some(mut m), Some(row)) = (materials.get_mut(h), defs.material.get(key)) else { continue };
        let cut = (m.extension.u.cut, m.extension.u.cut_from);
        m.extension.u = uniform(row, weather, wd, &defs.look, place);
        (m.extension.u.cut, m.extension.u.cut_from) = (cut.0, cut.1.truncate().extend(m.extension.u.cut_from.w));
        // exterior street-canyon bounce lights shaded alcoves; interior-only room materials stay
        // dark from outside in daylight (~8% indirect bounce) while window/room lights illuminate indoors
        let indoor = key.starts_with("inner_wall") || key.starts_with("floor") || key == "stair";
        m.extension.u.bounce.x = (surround * if indoor { 0.08 } else { 1.0 }) as f32;
        let glow = if lamps_on { row.glow } else { 0.0 };
        m.base.emissive = LinearRgba::rgb(glow, glow, glow);
    }
}

/// the cutaway: solid surfaces within `radius` of the line from `camera` to `walker` (engine
/// coordinates) are cut; a radius of 0 cuts nothing. Only mutates solid materials when changed.
pub fn cut(table: &Table, materials: &mut Assets<World>, walker: Vec3, camera: Vec3, radius: f32) {
    let want_cut = walker.extend(radius);
    for h in table.handles.values() {
        let Some(cur) = materials.get(h) else { continue };
        let solid = cur.extension.u.cut_from.w;
        if solid <= 0.0 {
            continue;
        }
        let want_from = camera.extend(solid);
        if cur.extension.u.cut == want_cut && cur.extension.u.cut_from == want_from {
            continue;
        }
        if let Some(mut m) = materials.get_mut(h) {
            m.extension.u.cut = want_cut;
            m.extension.u.cut_from = want_from;
        }
    }
}

/// a white-noise value 0..1 at an integer lattice point (the painter's hash), for the sound synth
pub fn noise_sample(x: i32, y: i32) -> f32 {
    noise::hash(x, y, 0)
}
