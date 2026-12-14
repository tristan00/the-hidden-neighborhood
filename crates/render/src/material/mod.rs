//! The material table (defs/render/materials.toml): for every key a piece can name, how its surface
//! answers light, the procedural texture that varies it (painted and baked once at start, in
//! parallel), whether rain and snow change it, whether it is solid, and the light it gives off once
//! the lamps are on. Every key has its own row ("wall/brick": a role and the map's material name);
//! a key without one is an error.

mod bake;
mod bc;
pub mod look;
mod noise;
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
    /// the row a piece's key is drawn with: every key the area crates draw with has its own row
    /// ("wall/brick", "roof/unknown", "asphalt"), so a material name the map gains and the table
    /// lacks is an error, never a silent stand-in
    pub fn row(&self, key: &str) -> Result<(&str, &Row)> {
        match self.material.get_key_value(key) {
            Some((k, r)) => Ok((k, r)),
            None => bail!("material {key} is not in defs/render/materials.toml"),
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

    /// leaves and blades sway in the main pass (their shadows keep the rest pose)
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("sway.wesl")).with_source("embedded"))
    }
}

pub type World = ExtendedMaterial<StandardMaterial, Surface>;

/// the engine's material for each row, by row key, and the lit windows' texture they share
#[derive(Resource, Default)]
pub struct Table {
    pub handles: BTreeMap<String, Handle<World>>,
    pub lit: Handle<Image>,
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
    look::uniform(&mut u, look::RowLook { look: row.look, textured: row.texture.is_some(), triplanar: row.triplanar }, l, w, place);
    u
}

/// paints and bakes every texture the table uses, then makes one engine material per row
/// (`compress`: the GPU reads block-compressed textures, bc.rs)
pub fn build(defs: &MaterialsDef, weather: &Weather, wd: &WeatherDef, place: look::Place, compress: bool, images: &mut Assets<Image>, materials: &mut Assets<World>) -> Table {
    let used: Vec<(&String, &Row)> = defs.material.iter().collect();
    let baked: Vec<Option<bake::Baked>> = used
        .par_iter()
        .map(|(_, r)| r.texture.as_ref().map(|t| bake::bake(&paint::paint(&defs.texture[t], r.roughness), r.metallic > 0.0, &defs.bake)))
        .collect();
    let mut table = Table { lit: images.add(look::lit_image(&[])), ..default() };
    for ((key, row), baked) in used.into_iter().zip(baked) {
        let mut base = StandardMaterial { base_color: Color::WHITE, perceptual_roughness: row.roughness, metallic: row.metallic, reflectance: row.reflectance, double_sided: true, cull_mode: None, fog_enabled: row.fog, unlit: row.look == look::Look::Unlit, ..default() };
        if let Some(a) = row.alpha {
            base.alpha_mode = AlphaMode::Blend;
            base.base_color = base.base_color.with_alpha(a);
        }
        if row.look == look::Look::Foliage {
            base.diffuse_transmission = defs.look.foliage.diffuse_transmission;
        }
        if let (Some(mut b), Some(t)) = (baked, &row.texture) {
            if compress {
                for img in [&mut b.tone, &mut b.normal, &mut b.orm] {
                    bc::compress(img);
                }
            }
            let tile = defs.texture[t].tile;
            base.base_color = Color::LinearRgba(LinearRgba::rgb(b.tone_scale, b.tone_scale, b.tone_scale));
            base.base_color_texture = Some(images.add(b.tone));
            base.normal_map_texture = Some(images.add(b.normal));
            let orm = images.add(b.orm);
            base.metallic_roughness_texture = Some(orm.clone());
            base.occlusion_texture = Some(orm);
            // the texture's roughness is absolute: the factor is one
            base.perceptual_roughness = 1.0;
            base.metallic = if row.metallic > 0.0 { row.metallic } else { 0.0 };
            base.uv_transform = Affine2::from_scale(Vec2::new(1.0 / tile[0], 1.0 / tile[1]));
            // a leaf texture's coverage cuts the card's outline
            if b.cut && row.alpha.is_none() {
                base.alpha_mode = AlphaMode::Mask(defs.bake.alpha_cutoff);
            }
        }
        let h = materials.add(World { base, extension: Surface { u: uniform(row, weather, wd, &defs.look, place), lit: table.lit.clone() } });
        table.handles.insert(key.clone(), h);
    }
    table
}

/// the weather or the lamps changed: every material follows
#[allow(clippy::too_many_arguments)]
pub fn follow(defs: &MaterialsDef, weather: &Weather, wd: &WeatherDef, place: look::Place, lamps_on: bool, surround: f64, table: &Table, materials: &mut Assets<World>) {
    for (key, h) in &table.handles {
        let (Some(mut m), Some(row)) = (materials.get_mut(h), defs.material.get(key)) else { continue };
        let cut = (m.extension.u.cut, m.extension.u.cut_from);
        m.extension.u = uniform(row, weather, wd, &defs.look, place);
        (m.extension.u.cut, m.extension.u.cut_from) = (cut.0, cut.1.truncate().extend(m.extension.u.cut_from.w));
        m.extension.u.bounce = Vec4::new(surround as f32, 0.0, 0.0, 0.0);
        let glow = if lamps_on { row.glow } else { 0.0 };
        m.base.emissive = LinearRgba::rgb(glow, glow, glow);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_its_own_row() {
        map::defs::init(&map::defs::test_root());
        let d: MaterialsDef = map::defs::typed(map::defs::raw("render/materials").unwrap(), "render/materials").unwrap();
        d.check().unwrap();
        assert_eq!(d.row("wall/brick").unwrap().0, "wall/brick");
        assert!(d.row("wall/adobe").is_err());
        // every wall and roof material the buildings are coloured by has its own row
        let colours = |f: &str| -> Vec<String> {
            let v: toml::Value = toml::from_str(&std::fs::read_to_string(map::defs::root().join("defs").join(f)).unwrap()).unwrap();
            v["colour"].as_table().unwrap().keys().cloned().collect()
        };
        for (role, f) in [("wall", "render/walls.toml"), ("roof", "render/roofs.toml")] {
            for m in colours(f) {
                assert!(d.row(&format!("{role}/{m}")).is_ok(), "{role}/{m}");
            }
        }
        // every texture paints and bakes
        for (k, t) in &d.texture {
            let small = TextureDef { pixels: 16, ..t.clone() };
            let c = paint::paint(&small, 0.5);
            assert!(c.tone.iter().all(|v| v.is_finite() && *v > 0.0), "{k}");
        }
    }
}

/// the cutaway: solid surfaces within `radius` of the line from `camera` to `walker` (engine
/// coordinates) are cut; a radius of 0 cuts nothing
pub fn cut(table: &Table, materials: &mut Assets<World>, walker: Vec3, camera: Vec3, radius: f32) {
    for h in table.handles.values() {
        let Some(mut m) = materials.get_mut(h) else { continue };
        let solid = m.extension.u.cut_from.w;
        m.extension.u.cut = walker.extend(radius);
        m.extension.u.cut_from = camera.extend(solid);
    }
}

/// a white-noise value 0..1 at an integer lattice point (the painter's hash), for the sound synth
pub fn noise_sample(x: i32, y: i32) -> f32 {
    noise::hash(x, y, 0)
}
