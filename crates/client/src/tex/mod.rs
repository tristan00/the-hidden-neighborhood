pub mod canvas;
mod layers;
pub mod noise;

use std::sync::OnceLock;

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension};

use canvas::{Canvas, Px};
use layers as l;

pub const N: usize = 1024;

#[derive(Clone, Copy)]
enum Paint {
    At(fn(f32, f32) -> Px),
    Draw(fn(&mut Canvas)),
}

use Paint::{At, Draw};

#[derive(Clone, Copy)]
pub enum Wrap {
    Face = 0,
    Ground = 1,
    Tri = 2,
    Mottled = 3,
}

pub struct Look {
    layers: &'static [Paint],
    size: [f32; 2],
    wrap: Wrap,
    metal: f32,
    joint: f32,
    reflectance: f32,
}

const fn look(layers: &'static [Paint], size: [f32; 2], wrap: Wrap) -> Look {
    Look { layers, size, wrap, metal: 0.0, joint: 0.45, reflectance: 0.20 }
}

const fn metal(mut l: Look, m: f32) -> Look {
    l.metal = m;
    l.reflectance = 0.48;
    l
}

const fn mortar(mut l: Look, j: f32) -> Look {
    l.joint = j;
    l
}

const fn reflect(mut l: Look, r: f32) -> Look {
    l.reflectance = r;
    l
}

pub const KINDS: usize = 44;

const LOOKS: [Look; KINDS] = [
    reflect(look(&[At(l::plain)], [2.0, 2.0], Wrap::Mottled), 0.24),
    mortar(look(&[At(l::brick), At(l::flemish)], [1.8, 1.8], Wrap::Face), -1.0),
    look(&[At(l::render)], [2.4, 2.4], Wrap::Mottled),
    reflect(look(&[At(l::weatherboard)], [3.6, 1.06], Wrap::Face), 0.48),
    mortar(look(&[At(l::rubble), At(l::ashlar)], [2.4, 1.8], Wrap::Face), -1.0),
    look(&[At(l::concrete)], [2.6, 2.6], Wrap::Mottled),
    look(&[At(l::shingle)], [1.98, 1.96], Wrap::Face),
    reflect(look(&[At(l::slate)], [2.0, 2.0], Wrap::Face), 0.44),
    reflect(look(&[At(l::pantile)], [1.76, 1.98], Wrap::Face), 0.24),
    metal(look(&[At(l::seamed)], [1.84, 3.0], Wrap::Face), 0.35),
    reflect(look(&[At(l::membrane)], [2.0, 2.0], Wrap::Face), 0.22),
    look(&[At(l::asphalt)], [1.6, 1.6], Wrap::Mottled),
    look(&[At(l::flags)], [2.7, 2.4], Wrap::Ground),
    look(&[At(l::sidewalk)], [3.0, 3.0], Wrap::Ground),
    reflect(look(&[At(l::pavers)], [2.4, 2.4], Wrap::Ground), 0.24),
    reflect(look(&[At(l::setts)], [1.8, 1.76], Wrap::Ground), 0.22),
    reflect(look(&[At(l::mosaic)], [1.6, 1.6], Wrap::Ground), 0.24),
    look(&[At(l::herringbone)], [1.6, 1.6], Wrap::Ground),
    reflect(look(&[Draw(l::grass)], [1.6, 1.6], Wrap::Mottled), 0.18),
    reflect(look(&[At(l::soil)], [2.0, 2.0], Wrap::Mottled), 0.18),
    reflect(look(&[At(l::boards)], [1.2, 1.8], Wrap::Face), 0.48),
    look(&[At(l::gravel)], [1.6, 1.6], Wrap::Mottled),
    reflect(look(&[At(l::foliage)], [1.4, 1.4], Wrap::Tri), 0.18),
    look(&[At(l::bark_ridged), At(l::bark_smooth), At(l::bark_plated), At(l::bark_birch), At(l::bark_plane)], [0.62, 0.8], Wrap::Tri),
    reflect(look(&[At(l::granite)], [1.8, 1.8], Wrap::Ground), 0.22),
    reflect(look(&[At(l::floorboards)], [1.54, 1.9], Wrap::Ground), 0.48),
    reflect(look(&[At(l::carpet)], [1.2, 1.2], Wrap::Mottled), 0.18),
    reflect(look(&[At(l::ceramic)], [1.2, 1.2], Wrap::Face), 0.48),
    reflect(look(&[], [2.0, 2.0], Wrap::Tri), 0.40),
    reflect(look(&[], [2.0, 2.0], Wrap::Tri), 0.40),
    reflect(look(&[At(l::timber)], [0.5, 1.6], Wrap::Face), 0.48),
    reflect(look(&[At(l::paint)], [1.4, 1.4], Wrap::Mottled), 0.48),
    metal(look(&[], [2.0, 2.0], Wrap::Tri), 1.0),
    metal(look(&[At(l::galvanised)], [0.6, 0.6], Wrap::Tri), 0.75),
    reflect(look(&[At(l::rubber)], [0.6, 0.6], Wrap::Tri), 0.36),
    reflect(look(&[], [2.0, 2.0], Wrap::Tri), 0.48),
    reflect(look(&[At(l::fabric)], [0.5, 0.5], Wrap::Tri), 0.18),
    reflect(look(&[Draw(l::chips)], [1.4, 1.4], Wrap::Mottled), 0.18),
    look(&[At(l::sand)], [2.0, 2.0], Wrap::Mottled),
    reflect(look(&[At(l::rubber)], [0.9, 0.9], Wrap::Mottled), 0.34),
    reflect(look(&[Draw(l::litter)], [2.2, 2.2], Wrap::Mottled), 0.18),
    reflect(look(&[], [2.0, 2.0], Wrap::Tri), 0.75),
    reflect(look(&[], [2.0, 2.0], Wrap::Tri), 0.28),
    reflect(look(&[], [2.0, 2.0], Wrap::Tri), 0.48),
];

pub fn rows() -> [[Vec4; 2]; KINDS] {
    let mut next = 0;
    std::array::from_fn(|i| {
        let k = &LOOKS[i];
        let row = [Vec4::new(if k.layers.is_empty() { 0.0 } else { next as f32 }, k.layers.len().max(1) as f32, k.size[0], k.size[1]), Vec4::new(k.wrap as u8 as f32, k.metal, k.joint, k.reflectance)];
        next += k.layers.len();
        row
    })
}

pub fn srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    ((if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) * 255.0 + 0.5) as u8
}

pub fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn halve(src: &[[f32; 4]], n: usize) -> Vec<[f32; 4]> {
    let m = n / 2;
    (0..m * m).map(|i| {
        let (x, y) = (i % m * 2, i / m * 2);
        let p = [src[y * n + x], src[y * n + x + 1], src[(y + 1) * n + x], src[(y + 1) * n + x + 1]];
        std::array::from_fn(|k| (p[0][k] + p[1][k] + p[2][k] + p[3][k]) * 0.25)
    }).collect()
}

pub fn levels(mut level: Vec<[f32; 4]>, mut n: usize, put: impl Fn([f32; 4]) -> [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        out.extend(level.iter().flat_map(|p| put(*p)));
        if n == 1 {
            return out;
        }
        level = halve(&level, n);
        n /= 2;
    }
}

#[derive(Clone, Copy)]
struct DetailSample {
    n: Vec3,
    r: f32,
    ao: f32,
}

fn detail_levels(mut level: Vec<DetailSample>, mut n: usize) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        out.extend(level.iter().flat_map(|p| {
            let len = p.n.length().clamp(1e-4, 1.0);
            let dir = p.n / len;
            let alpha = p.r * p.r;
            let var = ((1.0 - len) / len.max(0.25)).min(1.0);
            let rough = (alpha * alpha + var).min(1.0).powf(0.25).clamp(0.04, 1.0);
            [byte(0.5 + dir.x * 0.5), byte(0.5 + dir.y * 0.5), byte(rough), byte(p.ao)]
        }));
        if n == 1 {
            return out;
        }
        let m = n / 2;
        level = (0..m * m).map(|i| {
            let (x, y) = (i % m * 2, i / m * 2);
            let p = [level[y * n + x], level[y * n + x + 1], level[(y + 1) * n + x], level[(y + 1) * n + x + 1]];
            DetailSample {
                n: (p[0].n + p[1].n + p[2].n + p[3].n) * 0.25,
                r: (p[0].r + p[1].r + p[2].r + p[3].r) * 0.25,
                ao: (p[0].ao + p[1].ao + p[2].ao + p[3].ao) * 0.25,
            }
        }).collect();
        n = m;
    }
}

fn hollows(h: &[f32], radius: usize) -> Vec<f32> {
    let w = (2 * radius + 1) as f64;
    let mut tmp = vec![0.0_f32; N * N];
    for y in 0..N {
        let row = &h[y * N..(y + 1) * N];
        let mut sum = (0..=2 * radius).map(|k| row[(N + k - radius) % N] as f64).sum::<f64>();
        for x in 0..N {
            tmp[y * N + x] = (sum / w) as f32;
            sum += row[(x + radius + 1) % N] as f64 - row[(x + N - radius) % N] as f64;
        }
    }
    let mut out = vec![0.0_f32; N * N];
    for x in 0..N {
        let mut sum = (0..=2 * radius).map(|k| tmp[(N + k - radius) % N * N + x] as f64).sum::<f64>();
        for y in 0..N {
            out[y * N + x] = h[y * N + x] - (sum / w) as f32;
            sum += tmp[(y + radius + 1) % N * N + x] as f64 - tmp[(y + N - radius) % N * N + x] as f64;
        }
    }
    out
}

fn layer(paint: Paint, size: [f32; 2]) -> (Vec<u8>, Vec<u8>) {
    let mut c = Canvas::new(N, size);
    match paint {
        At(f) => c.fill(f),
        Draw(f) => f(&mut c),
    }
    let h: Vec<f32> = c.px.iter().map(|p| p.h).collect();
    let micro = hollows(&h, 4);
    let coarse = hollows(&h, 24);
    let at = |x: usize, y: usize| h[y % N * N + x % N];
    let (dx, dy) = (size[0] / N as f32 * 2.0, size[1] / N as f32 * 2.0);
    let mean = c.px.iter().map(|p| (p.c[0] + p.c[1] + p.c[2]) / 3.0).sum::<f32>() / (N * N) as f32;
    let tone = c.px.iter().map(|p| [p.c[0] / mean, p.c[1] / mean, p.c[2] / mean, p.j]).collect();
    let detail = (0..N * N).map(|i| {
        let (x, y) = (i % N, i / N);
        let (gx, gy) = ((at(x + 1, y) - at(x + N - 1, y)) / dx, (at(x, y + 1) - at(x, y + N - 1)) / dy);
        let k = 1.0 / (gx * gx + gy * gy + 1.0).sqrt();
        let ao = ((1.0 + micro[i] * 48.0).clamp(0.32, 1.0) * (1.0 + coarse[i] * 36.0).clamp(0.46, 1.0)).clamp(0.22, 1.0);
        DetailSample { n: Vec3::new(-gx * k, -gy * k, k), r: c.px[i].r, ao }
    }).collect();
    (levels(tone, N, |p| [srgb(p[0] * 0.5), srgb(p[1] * 0.5), srgb(p[2] * 0.5), byte(p[3])]), detail_levels(detail, N))
}

pub fn painted() -> &'static (Vec<u8>, Vec<u8>) {
    static DONE: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
    DONE.get_or_init(|| {
        let jobs: Vec<(Paint, [f32; 2])> = LOOKS.iter().flat_map(|k| k.layers.iter().map(|p| (*p, k.size))).collect();
        let done = std::thread::scope(|s| {
            let runs: Vec<_> = jobs.iter().map(|&(p, size)| s.spawn(move || layer(p, size))).collect();
            runs.into_iter().map(|r| r.join().expect("a texture layer")).collect::<Vec<_>>()
        });
        let (mut tone, mut detail) = (Vec::new(), Vec::new());
        for (a, b) in done {
            tone.extend(a);
            detail.extend(b);
        }
        (tone, detail)
    })
}

pub fn array(n: usize, data: Vec<u8>, layers: usize, format: TextureFormat) -> Image {
    let mut im = Image::new_uninit(Extent3d { width: n as u32, height: n as u32, depth_or_array_layers: layers as u32 }, TextureDimension::D2, format, RenderAssetUsages::RENDER_WORLD);
    im.texture_descriptor.mip_level_count = n.ilog2() + 1;
    im.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() });
    im.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: 16,
        ..default()
    });
    im.data = Some(data);
    im
}

#[derive(Resource, Clone)]
pub struct Textures {
    pub tone: Handle<Image>,
    pub detail: Handle<Image>,
}

impl FromWorld for Textures {
    fn from_world(world: &mut World) -> Textures {
        let began = std::time::Instant::now();
        let (tone, detail) = painted().clone();
        let count = LOOKS.iter().map(|k| k.layers.len()).sum();
        let mut images = world.resource_mut::<Assets<Image>>();
        let t = Textures { tone: images.add(array(N, tone, count, TextureFormat::Rgba8UnormSrgb)), detail: images.add(array(N, detail, count, TextureFormat::Rgba8Unorm)) };
        println!("textures: {count} layers in {:.2} s", began.elapsed().as_secs_f32());
        t
    }
}
