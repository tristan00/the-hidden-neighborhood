use bevy::asset::{embedded_asset, embedded_path, AssetPath};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

/// What a surface is made of. The world shader (`surface.wesl`) draws each one's pattern in world space over the
/// vertex colour: the colour says which brick or which slate (from the data where the data has it), the surface
/// says how it is laid. The numbers are the shader's; keep the two in step.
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
    /// Paving flags, 600 x 900 mm (Britain, Ireland, Australia).
    Flags = 12,
    /// Poured concrete sidewalk scored in 1.5 m squares (North America).
    Sidewalk = 13,
    /// 300 mm concrete tiles (the Netherlands, much of Europe).
    Tiles = 14,
    /// Granite setts.
    Setts = 15,
    /// Small granite mosaic paving (Berlin, Lisbon).
    Mosaic = 16,
    /// Clay brick paving (Dutch klinkers).
    BrickPaving = 17,
    Grass = 18,
    Soil = 19,
    Boards = 20,
    Gravel = 21,
    Foliage = 22,
    Bark = 23,
    Kerb = 24,
}

/// The ground surfaces' variant is the direction their joints run (0..1 = 0..180 degrees), so slabs and setts
/// line up with the street they pave.
pub fn along(dx: f32, dy: f32) -> f32 {
    (dy.atan2(dx).rem_euclid(std::f32::consts::PI)) / std::f32::consts::PI
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct SurfaceExt {
    #[uniform(100)]
    pub weather: Vec4,
}

impl MaterialExtension for SurfaceExt {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("surface.wesl")).with_source("embedded"))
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
        extension: SurfaceExt { weather: Vec4::new(crate::season::now().snow, 0.0, 0.0, 0.0) },
    }
}
