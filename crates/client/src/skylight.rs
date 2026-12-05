use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::light::EnvironmentMapLight;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension};

use crate::camera::FollowCamera;
use crate::geom::smooth;
use crate::lighting::{day_of_year, sky, Sky, TimeOfDay, SKY_GAIN};

const SPECULAR: usize = 64;
const DIFFUSE: usize = 8;
const GAIN: f32 = 2300.0;

fn v(c: Color) -> Vec3 {
    c.to_linear().to_vec3()
}

fn hash2(x: i32, y: i32) -> f32 {
    let mut h = (x.wrapping_add(65536) as u32).wrapping_mul(1597334677) ^ (y.wrapping_add(65536) as u32).wrapping_mul(3812015801);
    h = (h ^ (h >> 15)).wrapping_mul(2246822519);
    h ^= h >> 13;
    h as f32 / u32::MAX as f32
}

fn vnoise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - ix as f32, y - iy as f32);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = hash2(ix, iy) + (hash2(ix + 1, iy) - hash2(ix, iy)) * ux;
    let b = hash2(ix, iy + 1) + (hash2(ix + 1, iy + 1) - hash2(ix, iy + 1)) * ux;
    a + (b - a) * uy
}

fn fbm(mut x: f32, mut y: f32) -> f32 {
    let (mut s, mut a) = (0.0, 0.5);
    for _ in 0..4 {
        s += vnoise(x, y) * a;
        x = x * 2.07 + 13.1;
        y = y * 2.07 + 7.7;
        a *= 0.5;
    }
    s / 0.9375
}

struct Dome {
    zenith: Vec3,
    horizon: Vec3,
    ground: Vec3,
    sun: Vec3,
    glow: Vec3,
    cloud_col: Vec3,
    cloud: f32,
    drift: Vec2,
}

impl Dome {
    fn of(s: &Sky, hour: f32) -> Dome {
        let (zenith, horizon) = (v(s.zenith) * SKY_GAIN, v(s.clear) * SKY_GAIN);
        let grey = |c: Vec3, k: f32| c.lerp(Vec3::splat(c.dot(Vec3::new(0.2, 0.7, 0.1))), k);
        let up = zenith.lerp(horizon, 0.45);
        let sunlight = v(s.light_colour) * (s.illuminance / 68_000.0) * 4.8 * s.to_light.y.max(0.0);
        let cloudy = Vec3::splat(up.dot(Vec3::new(0.3, 0.6, 0.1)) * 1.45);
        let cloud_col = v(crate::paint::mix(Color::srgb(0.96, 0.97, 0.99), s.light_colour, 0.28)) * SKY_GAIN * (0.25 + 0.75 * s.daylight) * 1.25;
        let drift = Vec2::new((day_of_year() * 3.7) % 40.0 + hour * 0.21, (crate::season::latitude() * 1.3) % 40.0 + hour * 0.13);
        Dome {
            zenith: grey(zenith, 0.35).lerp(cloudy, s.cloud * 0.38),
            horizon: grey(horizon, 0.25),
            ground: Vec3::new(0.2, 0.19, 0.14) * (sunlight * 0.7 + up),
            sun: s.sun_dir,
            glow: v(s.light_colour) * 1.8 * s.daylight * (1.0 - 0.72 * smooth(0.6, 1.0, s.cloud)),
            cloud_col,
            cloud: s.cloud,
            drift,
        }
    }

    fn cloud_field(&self, uv: Vec2) -> f32 {
        let wx = fbm(uv.x * 0.85 + 3.1, uv.y * 0.85 + 1.7) - 0.5;
        let wy = fbm(uv.x * 0.85 + 8.3, uv.y * 0.85 + 5.9) - 0.5;
        fbm(uv.x * 0.55 + wx * 0.5, uv.y * 0.55 + wy * 0.5) * 0.72 + fbm(uv.x * 2.1 + wx, uv.y * 2.1 + wy) * 0.28
    }

    fn radiance(&self, d: Vec3) -> Vec3 {
        if d.y < 0.0 {
            return self.horizon.lerp(self.ground, (-d.y * 5.0).min(1.0));
        }
        let haze = (-d.y * 5.2).exp();
        let rayleigh = 0.24 * (-d.y * 1.5).exp() + 0.76 * haze;
        let mu = d.dot(self.sun).max(0.0);
        let g = 0.76_f32;
        let mie = (1.0 - g * g) / (4.0 * std::f32::consts::PI * (1.0 + g * g - 2.0 * g * mu).max(0.02).powf(1.5));
        let mut c = self.zenith.lerp(self.horizon, rayleigh) + self.glow * (mie * 0.22 + mu.powi(6) * 0.12 + mu.powi(48) * 0.4);
        if d.y > 0.01 && self.cloud > 0.02 {
            let uv = Vec2::new(d.x, d.z) / (d.y + 0.1) * 1.15 + self.drift;
            let n = self.cloud_field(uv);
            let edge = 0.60 - 0.40 * smooth(0.0, 1.0, self.cloud);
            let dens = smooth(edge, edge + 0.14 + self.cloud * 0.1, n) * smooth(0.01, 0.16, d.y);
            let thick = smooth(edge, edge + 0.30, n);
            let step = Vec2::new(self.sun.x, self.sun.z).normalize_or(Vec2::X) * 0.12;
            let lit = (0.72 + (n - self.cloud_field(uv + step)) * 3.0 - thick * 0.24).clamp(0.42, 1.15);
            let cc = self.cloud_col * Vec3::new(0.68, 0.74, 0.84).lerp(Vec3::ONE, lit) * lit * (1.0 - 0.14 * smooth(0.6, 1.0, self.cloud))
                + self.glow * mu.powi(10) * (1.0 - thick) * 0.4;
            c = c.lerp(cc.lerp(self.horizon, 0.52 * haze), dens * 0.94);
        }
        c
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
    let s = sky(tod.hour);
    let dome = Dome::of(&s, tod.hour);
    let levels = SPECULAR.ilog2() as usize;
    let (mut diffuse, mut specular) = (image(DIFFUSE, 1), image(SPECULAR, levels));
    diffuse.data = Some(cube(DIFFUSE, 1, |d, _| dome.blurred(d, 1.0, 96, true)));
    specular.data = Some(cube(SPECULAR, levels, |d, l| {
        let rough = l as f32 / (levels - 1) as f32;
        dome.blurred(d, rough * rough, if l == 0 { 1 } else { 16 }, false)
    }));
    let intensity = GAIN * (1.0 + 1.85 * s.daylight * (1.0 + 0.40 * smooth(0.7, 1.0, s.cloud)));
    commands.entity(camera).insert(EnvironmentMapLight { diffuse_map: images.add(diffuse), specular_map: images.add(specular), intensity, ..default() });
}
