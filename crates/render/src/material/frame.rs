use bevy::asset::{uuid_handle, RenderAssetUsages};
use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{Extent3d, TexelCopyBufferLayout, TextureDimension, TextureFormat, TextureUsages};
use bevy::render::renderer::RenderQueue;
use bevy::render::texture::GpuImage;
use bevy::render::{Render, RenderApp, RenderSystems};

pub const IMAGE: Handle<Image> = uuid_handle!("5b0f7c0e-6a0c-4b36-9d1a-7f1f2f6f3c11");
const TEXELS: u32 = 16;
const ACTORS: usize = 6;

#[derive(Resource, Clone, Default, ExtractResource)]
#[extract_app(RenderApp)]
pub struct Frame {
    pub walker: Vec3,
    pub camera: Vec3,
    pub solid_r: f32,
    pub foliage_r: f32,
    pub shelter: f32,
    pub contact: Vec4,
    footsteps: [Vec4; ACTORS],
    previous: [Vec4; ACTORS],
    pub cutting: Option<((bool, bool), usize)>,
}

impl Frame {
    pub fn grass(&mut self, positions: &[[f64; 2]], d: &crate::flora::grass::GrassDef) {
        self.previous = self.footsteps;
        self.footsteps = [Vec4::ZERO; ACTORS];
        for (dst, &[x, y]) in self.footsteps.iter_mut().zip(positions) {
            *dst = Vec4::new(x as f32, -y as f32, d.trample as f32, d.push as f32);
        }
    }

    pub(crate) fn texels(&self) -> [Vec4; TEXELS as usize] {
        let mut data = [Vec4::ZERO; TEXELS as usize];
        data[0] = self.walker.extend(self.solid_r);
        data[1] = self.camera.extend(0.0);
        data[2] = Vec4::new(self.foliage_r, self.shelter, 0.0, 0.0);
        data[3] = self.contact;
        data[4..10].copy_from_slice(&self.footsteps);
        data[10..].copy_from_slice(&self.previous);
        data
    }
}

fn upload(frame: Option<Res<Frame>>, images: Res<RenderAssets<GpuImage>>, queue: Res<RenderQueue>) {
    let (Some(frame), Some(image)) = (frame, images.get(&IMAGE)) else { return };
    let bytes: Vec<u8> = frame.texels().iter().flat_map(|t| t.to_array()).flat_map(f32::to_le_bytes).collect();
    queue.write_texture(
        image.texture.as_image_copy(),
        &bytes,
        TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(TEXELS * 16), rows_per_image: None },
        Extent3d { width: TEXELS, height: 1, depth_or_array_layers: 1 },
    );
}

pub fn plugin(app: &mut App) {
    let mut image = Image::new_fill(
        Extent3d { width: TEXELS, height: 1, depth_or_array_layers: 1 },
        TextureDimension::D2,
        &[0; 16],
        TextureFormat::Rgba32Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_descriptor.usage |= TextureUsages::COPY_DST;
    let _ = app.world_mut().resource_mut::<Assets<Image>>().insert(&IMAGE, image);
    app.init_resource::<Frame>().add_plugins(ExtractResourcePlugin::<Frame>::default());
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(Render, upload.in_set(RenderSystems::PrepareResources));
    }
}
