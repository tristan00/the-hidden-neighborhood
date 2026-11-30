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
}

const fn look(layers: &'static [Paint], size: [f32; 2], wrap: Wrap) -> Look {
    Look { layers, size, wrap, metal: 0.0, joint: 0.45 }
}

const fn metal(mut l: Look, m: f32) -> Look {
    l.metal = m;
    l
}

const fn mortar(mut l: Look, j: f32) -> Look {
    l.joint = j;
    l
}

pub const KINDS: usize = 44;

const LOOKS: [Look; KINDS] = [
    look(&[At(l::plain)], [2.0, 2.0], Wrap::Tri),
    mortar(look(&[At(l::brick), At(l::flemish)], [1.8, 1.8], Wrap::Face), -1.0),
    look(&[At(l::render)], [2.4, 2.4], Wrap::Face),
    look(&[At(l::weatherboard)], [3.6, 1.06], Wrap::Face),
    mortar(look(&[At(l::rubble), At(l::ashlar)], [2.4, 1.8], Wrap::Face), -1.0),
    look(&[At(l::concrete)], [2.6, 2.6], Wrap::Mottled),
    look(&[At(l::shingle)], [1.98, 1.96], Wrap::Face),
    look(&[At(l::slate)], [2.0, 2.0], Wrap::Face),
    look(&[At(l::pantile)], [1.76, 1.98], Wrap::Face),
    metal(look(&[At(l::seamed)], [1.84, 3.0], Wrap::Face), 0.35),
    look(&[At(l::membrane)], [2.0, 2.0], Wrap::Face),
    look(&[At(l::asphalt)], [1.6, 1.6], Wrap::Mottled),
    look(&[At(l::flags)], [2.7, 2.4], Wrap::Ground),
    look(&[At(l::sidewalk)], [3.0, 3.0], Wrap::Ground),
    look(&[At(l::pavers)], [2.4, 2.4], Wrap::Ground),
    look(&[At(l::setts)], [1.8, 1.76], Wrap::Ground),
    look(&[At(l::mosaic)], [1.6, 1.6], Wrap::Ground),
    look(&[At(l::herringbone)], [1.6, 1.6], Wrap::Ground),
    look(&[Draw(l::grass)], [1.6, 1.6], Wrap::Mottled),
    look(&[At(l::soil)], [2.0, 2.0], Wrap::Mottled),
    look(&[At(l::boards)], [1.2, 1.8], Wrap::Face),
    look(&[At(l::gravel)], [1.6, 1.6], Wrap::Mottled),
    look(&[At(l::foliage)], [1.4, 1.4], Wrap::Tri),
    look(&[At(l::bark_ridged), At(l::bark_smooth), At(l::bark_plated), At(l::bark_birch), At(l::bark_plane)], [0.62, 0.8], Wrap::Tri),
    look(&[At(l::granite)], [1.8, 1.8], Wrap::Ground),
    look(&[At(l::floorboards)], [1.54, 1.9], Wrap::Ground),
    look(&[At(l::carpet)], [1.2, 1.2], Wrap::Mottled),
    look(&[At(l::ceramic)], [1.2, 1.2], Wrap::Face),
    look(&[], [2.0, 2.0], Wrap::Tri),
    look(&[], [2.0, 2.0], Wrap::Tri),
    look(&[At(l::timber)], [0.5, 1.6], Wrap::Face),
    look(&[], [2.0, 2.0], Wrap::Tri),
    metal(look(&[], [2.0, 2.0], Wrap::Tri), 1.0),
    metal(look(&[At(l::galvanised)], [0.6, 0.6], Wrap::Tri), 0.75),
    look(&[At(l::rubber)], [0.6, 0.6], Wrap::Tri),
    look(&[], [2.0, 2.0], Wrap::Tri),
    look(&[At(l::fabric)], [0.5, 0.5], Wrap::Tri),
    look(&[Draw(l::chips)], [1.4, 1.4], Wrap::Mottled),
    look(&[At(l::sand)], [2.0, 2.0], Wrap::Mottled),
    look(&[At(l::rubber)], [0.9, 0.9], Wrap::Mottled),
    look(&[Draw(l::litter)], [2.2, 2.2], Wrap::Mottled),
    look(&[], [2.0, 2.0], Wrap::Tri),
    look(&[], [2.0, 2.0], Wrap::Tri),
    look(&[], [2.0, 2.0], Wrap::Tri),
];

pub fn rows() -> [[Vec4; 2]; KINDS] {
    let mut next = 0;
    std::array::from_fn(|i| {
        let k = &LOOKS[i];
        let row = [Vec4::new(if k.layers.is_empty() { 0.0 } else { next as f32 }, k.layers.len().max(1) as f32, k.size[0], k.size[1]), Vec4::new(k.wrap as u8 as f32, k.metal, k.joint, 0.0)];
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

fn hollows(h: &[f32], radius: usize) -> Vec<f32> {
    let pass = |src: &[f32], dx: usize, dy: usize| -> Vec<f32> {
        (0..N * N).map(|i| {
            let (x, y) = (i % N, i / N);
            (0..=2 * radius).map(|k| src[(y + (N + k - radius) * dy) % N * N + (x + (N + k - radius) * dx) % N]).sum::<f32>() / (2 * radius + 1) as f32
        }).collect()
    };
    let soft = pass(&pass(h, 1, 0), 0, 1);
    h.iter().zip(soft).map(|(a, b)| a - b).collect()
}

fn layer(paint: Paint, size: [f32; 2]) -> (Vec<u8>, Vec<u8>) {
    let mut c = Canvas::new(N, size);
    match paint {
        At(f) => c.fill(f),
        Draw(f) => f(&mut c),
    }
    let h: Vec<f32> = c.px.iter().map(|p| p.h).collect();
    let deep = hollows(&h, 9);
    let at = |x: usize, y: usize| h[y % N * N + x % N];
    let (dx, dy) = (size[0] / N as f32 * 2.0, size[1] / N as f32 * 2.0);
    let mean = c.px.iter().map(|p| (p.c[0] + p.c[1] + p.c[2]) / 3.0).sum::<f32>() / (N * N) as f32;
    let tone = c.px.iter().map(|p| [p.c[0] / mean, p.c[1] / mean, p.c[2] / mean, p.j]).collect();
    let detail = (0..N * N).map(|i| {
        let (x, y) = (i % N, i / N);
        let (gx, gy) = ((at(x + 1, y) - at(x + N - 1, y)) / dx, (at(x, y + 1) - at(x, y + N - 1)) / dy);
        let k = 1.0 / (gx * gx + gy * gy + 1.0).sqrt();
        [0.5 - gx * k * 0.5, 0.5 - gy * k * 0.5, c.px[i].r, (1.0 + deep[i] * 90.0).clamp(0.25, 1.0)]
    }).collect();
    (levels(tone, N, |p| [srgb(p[0] * 0.5), srgb(p[1] * 0.5), srgb(p[2] * 0.5), byte(p[3])]), levels(detail, N, |p| p.map(byte)))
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
