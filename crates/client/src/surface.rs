use bevy::asset::{embedded_asset, embedded_path, AssetPath};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
}

pub fn along(dx: f32, dy: f32) -> f32 {
    (dy.atan2(dx).rem_euclid(std::f32::consts::PI)) / std::f32::consts::PI
}

pub const LAMPS: usize = 32;

#[derive(ShaderType, Reflect, Debug, Clone, Copy, Default)]
pub struct Lamp {
    pub at: Vec4,
    pub colour: Vec4,
    pub room: Vec4,
    pub doors: [Vec4; 3],
    pub beyond: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct SurfaceExt {
    #[uniform(100)]
    pub weather: Vec4,
    #[uniform(101)]
    pub lamps: [Lamp; LAMPS],
    #[uniform(102)]
    pub well: [Vec4; 2],
}

impl MaterialExtension for SurfaceExt {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("surface.wesl")).with_source("embedded"))
    }

    fn prepass_fragment_shader() -> ShaderRef {
        Self::fragment_shader()
    }
}

pub type SurfaceMaterial = ExtendedMaterial<StandardMaterial, SurfaceExt>;

pub struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "surface.wesl");
        app.add_plugins(MaterialPlugin::<SurfaceMaterial>::default());
    }
}

pub fn world_material(roughness: f32) -> SurfaceMaterial {
    ExtendedMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: roughness, reflectance: 0.35, ..default() },
        extension: SurfaceExt { weather: Vec4::new(crate::season::now().snow, 0.0, 0.0, 0.0), ..default() },
    }
}

pub fn indoor_material() -> SurfaceMaterial {
    ExtendedMaterial { extension: SurfaceExt { weather: Vec4::new(0.0, INDOOR_SHADE, 0.0, 1.0), ..default() }, ..world_material(0.8) }
}

const INDOOR_SHADE: f32 = 0.7;
