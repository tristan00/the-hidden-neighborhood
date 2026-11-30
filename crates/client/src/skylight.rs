use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::EnvironmentMapLight;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension};

use crate::camera::FollowCamera;
use crate::lighting::{sky, Sky, TimeOfDay, SKY_GAIN};

const SPECULAR: usize = 32;
const DIFFUSE: usize = 8;
const GAIN: f32 = 2300.0;

fn v(c: Color) -> Vec3 {
    c.to_linear().to_vec3()
}

struct Dome {
    zenith: Vec3,
    horizon: Vec3,
    ground: Vec3,
    sun: Vec3,
    glow: Vec3,
}

impl Dome {
    fn of(s: &Sky) -> Dome {
        let (zenith, horizon) = (v(s.zenith) * SKY_GAIN, v(s.clear) * SKY_GAIN);
        let grey = |c: Vec3, k: f32| c.lerp(Vec3::splat(c.dot(Vec3::new(0.2, 0.7, 0.1))), k);
        let up = zenith.lerp(horizon, 0.45);
        let sunlight = v(s.light_colour) * s.illuminance / std::f32::consts::PI / 1000.0 * s.to_light.y.max(0.0);
        let cloudy = Vec3::splat(up.dot(Vec3::new(0.3, 0.6, 0.1)) * 1.5);
        Dome {
            zenith: grey(zenith, 0.5).lerp(cloudy, s.cloud * 0.4),
            horizon: grey(horizon, 0.35),
            ground: Vec3::new(0.2, 0.19, 0.12) * (sunlight * 0.75 + up),
            sun: s.sun_dir,
            glow: v(s.light_colour) * 1.5 * s.daylight * (1.0 - 0.7 * s.cloud),
        }
    }

    fn radiance(&self, d: Vec3) -> Vec3 {
        if d.y < 0.0 {
            return self.horizon.lerp(self.ground, (-d.y * 5.0).min(1.0));
        }
        self.zenith.lerp(self.horizon, 0.25 + 0.75 * (-d.y * 4.0).exp()) + self.glow * d.dot(self.sun).max(0.0).powi(6)
    }

    fn blurred(&self, d: Vec3, spread: f32, taps: u32, cosine: bool) -> Vec3 {
        if taps == 1 {
            return self.radiance(d);
        }
        let side = d.any_orthonormal_vector();
        let up = d.cross(side);
        let mut sum = Vec3::ZERO;
        for k in 0..taps {
            let (a, r) = (k as f32 * 2.399963, ((k as f32 + 0.5) / taps as f32).sqrt());
            let r = if cosine { r } else { r * spread };
            let h = (1.0 - (r * r).min(1.0)).sqrt();
            sum += self.radiance((d * h + (side * a.cos() + up * a.sin()) * r).normalize());
        }
        sum / taps as f32
    }
}

fn direction(face: usize, x: usize, y: usize, n: usize) -> Vec3 {
    let (s, t) = ((x as f32 + 0.5) / n as f32 * 2.0 - 1.0, (y as f32 + 0.5) / n as f32 * 2.0 - 1.0);
    let d = match face {
        0 => Vec3::new(1.0, -t, -s),
        1 => Vec3::new(-1.0, -t, s),
        2 => Vec3::new(s, 1.0, t),
        3 => Vec3::new(s, -1.0, -t),
        4 => Vec3::new(s, -t, 1.0),
        _ => Vec3::new(-s, -t, -1.0),
    };
    Vec3::new(d.x, d.y, -d.z).normalize()
}

fn packed(c: Vec3) -> [u8; 4] {
    let c = c.clamp(Vec3::ZERO, Vec3::splat(60000.0));
    let mut e = (c.max_element().max(1e-6).log2().floor() as i32).max(-16) + 16;
    let mut unit = (2.0f32).powi(e - 24);
    if (c.max_element() / unit + 0.5) as u32 >= 512 {
        e += 1;
        unit *= 2.0;
    }
    let m = |x: f32| (x / unit + 0.5) as u32;
    (m(c.x) | m(c.y) << 9 | m(c.z) << 18 | (e as u32) << 27).to_le_bytes()
}

fn cube(n: usize, levels: usize, f: impl Fn(Vec3, usize) -> Vec3) -> Vec<u8> {
    let mut out = Vec::new();
    for face in 0..6 {
        for level in 0..levels {
            let m = n >> level;
            for i in 0..m * m {
                out.extend(packed(f(direction(face, i % m, i / m, m), level)));
            }
        }
    }
    out
}

fn image(n: usize, levels: usize) -> Image {
    let mut im = Image::new_uninit(Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: 6 }, TextureDimension::D2, TextureFormat::Rgb9e5Ufloat, RenderAssetUsages::all());
    im.texture_descriptor.mip_level_count = levels as u32;
    im.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..default() });
    im.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor { mag_filter: ImageFilterMode::Linear, min_filter: ImageFilterMode::Linear, mipmap_filter: ImageFilterMode::Linear, ..default() });
    im
}

pub fn light_sky(tod: Res<TimeOfDay>, mut images: ResMut<Assets<Image>>, cam: Query<(Entity, Option<&EnvironmentMapLight>), With<FollowCamera>>, mut commands: Commands, mut shown: Local<Option<f32>>) {
    let Ok((camera, env)) = cam.single() else { return };
    if shown.is_some_and(|h| (h - tod.hour).abs() < 0.04) && env.is_some() {
        return;
    }
    *shown = Some(tod.hour);
    let dome = Dome::of(&sky(tod.hour));
    let levels = SPECULAR.ilog2() as usize;
    let (mut diffuse, mut specular) = (image(DIFFUSE, 1), image(SPECULAR, levels));
    diffuse.data = Some(cube(DIFFUSE, 1, |d, _| dome.blurred(d, 1.0, 96, true)));
    specular.data = Some(cube(SPECULAR, levels, |d, l| {
        let rough = l as f32 / (levels - 1) as f32;
        dome.blurred(d, rough * rough, if l == 0 { 1 } else { 24 }, false)
    }));
    commands.entity(camera).insert(EnvironmentMapLight { diffuse_map: images.add(diffuse), specular_map: images.add(specular), intensity: GAIN, ..default() });
}
