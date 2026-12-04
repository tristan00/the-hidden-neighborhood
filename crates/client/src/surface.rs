use bevy::asset::{embedded_asset, embedded_path, AssetPath};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use serde::Deserialize;

use crate::tex::{rows, Textures, KINDS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[repr(u8)]
#[allow(dead_code)]
pub enum Surface {
    Plain = 0,
    Brick = 1,
    Render = 2,
    Weatherboard = 3,
    Stone = 4,
    Concrete = 5,
    Shingle = 6,
    Slate = 7,
    ClayTile = 8,
    Metal = 9,
    Membrane = 10,
    Asphalt = 11,
    Flags = 12,
    Sidewalk = 13,
    Tiles = 14,
    Setts = 15,
    Mosaic = 16,
    BrickPaving = 17,
    Grass = 18,
    Soil = 19,
    Boards = 20,
    Gravel = 21,
    Foliage = 22,
    Bark = 23,
    Kerb = 24,
    Floorboards = 25,
    Carpet = 26,
    Ceramic = 27,
    Glow = 28,
    Sky = 29,
    Timber = 30,
    Paint = 31,
    Chrome = 32,
    Galvanised = 33,
    Rubber = 34,
    Plastic = 35,
    Fabric = 36,
    Chips = 37,
    Sand = 38,
    Safety = 39,
    Litter = 40,
    Glass = 41,
    Petal = 42,
    Enamel = 43,
}

pub fn along(dx: f32, dy: f32) -> f32 {
    (dy.atan2(dx).rem_euclid(std::f32::consts::PI)) / std::f32::consts::PI
}

pub const LAMPS: usize = 32;
pub const DRAIN_WELLS: usize = 16;

#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default)]
pub struct Lamp {
    pub at: Vec4,
    pub colour: Vec4,
    pub room: Vec4,
    pub doors: [Vec4; 3],
    pub beyond: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
pub struct SurfaceExt {
    #[uniform(100)]
    pub weather: Vec4,
    #[uniform(101)]
    pub lamps: [Lamp; LAMPS],
    #[uniform(102)]
    pub well: [Vec4; 2],
    #[uniform(103)]
    pub cut: Vec4,
    #[uniform(104)]
    pub kinds: [[Vec4; 2]; KINDS],
    #[texture(105, dimension = "2d_array")]
    #[sampler(106)]
    pub tone: Handle<Image>,
    #[texture(107, dimension = "2d_array")]
    pub detail: Handle<Image>,
    #[uniform(108)]
    pub drain_cut: Vec4,
    #[uniform(109)]
    pub drain_wells: [[Vec4; 2]; DRAIN_WELLS],
}

impl MaterialExtension for SurfaceExt {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("surface.wesl")).with_source("embedded"))
    }

    fn prepass_fragment_shader() -> ShaderRef {
        Self::fragment_shader()
    }
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct WaterExt {}

impl MaterialExtension for WaterExt {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("water.wesl")).with_source("embedded"))
    }
}

pub type WaterMaterial = ExtendedMaterial<StandardMaterial, WaterExt>;

pub type SurfaceMaterial = ExtendedMaterial<StandardMaterial, SurfaceExt>;

pub struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "surface.wesl");
        embedded_asset!(app, "water.wesl");
        app.add_plugins((MaterialPlugin::<SurfaceMaterial>::default(), MaterialPlugin::<WaterMaterial>::default())).init_resource::<Textures>().add_plugins((crate::flora::leaves::LeafPlugin, crate::flora::grass::GrassPlugin));
    }
}

pub fn world_material(textures: &Textures) -> SurfaceMaterial {
    ExtendedMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.9, reflectance: 0.4, ..default() },
        extension: SurfaceExt { weather: Vec4::new(crate::season::now().snow, 0.0, 0.0, crate::season::now().wet()), lamps: default(), well: default(), cut: Vec4::ZERO, kinds: rows(), tone: textures.tone.clone(), detail: textures.detail.clone(), drain_cut: Vec4::ZERO, drain_wells: default() },
    }
}

pub fn indoor_material(textures: &Textures) -> SurfaceMaterial {
    let mut m = world_material(textures);
    m.extension.weather = Vec4::new(0.0, INDOOR_SHADE, 0.0, 1.0);
    m
}

const INDOOR_SHADE: f32 = 0.7;
