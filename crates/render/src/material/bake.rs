//! A painted canvas baked into the engine's textures: tone, a normal map from the relief, and one
//! image holding the occlusion of hollows (red), roughness (green) and metalness (blue), each with
//! its full chain of mip levels. Roughness grows in the smaller levels by how much the normals
//! under a texel disagree (Toksvig 2005; Tokuyoshi & Kaplanyan 2019, the "specular anti-aliasing"
//! of Filament), so bumps too fine to see turn into a rougher surface instead of shimmer.

use super::paint::Canvas;
use bevy::asset::RenderAssetUsages;
use bevy::image::{Image, ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use serde::Deserialize;
use std::f32::consts::TAU;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct BakeDef {
    pub hollow_reach: f32,
    pub hollow_directions: usize,
    pub hollow_steps: usize,
    pub anisotropy: u16,
    /// alpha under which a covered texture's texel is cut away
    pub alpha_cutoff: f32,
}

/// the textures of one material; `tone_scale` brings the stored tone (0-1) back to its value
pub struct Baked {
    pub tone: Image,
    pub normal: Image,
    pub orm: Image,
    pub tone_scale: f32,
    /// the tone's alpha is the coverage: cut the outline at the cutoff
    pub cut: bool,
}

/// one mip level: per texel tone, the mean of the unit normals under it (not renormalised), the
/// roughness and the occlusion
struct Level {
    n: usize,
    tone: Vec<f32>,
    normal: Vec<[f32; 3]>,
    rough: Vec<f32>,
    ao: Vec<f32>,
    cover: Vec<f32>,
}

fn wrap(i: isize, n: usize) -> usize {
    i.rem_euclid(n as isize) as usize
}

/// how much of the sky above a texel its neighbours' relief leaves open (1 open)
fn hollows(c: &Canvas, b: &BakeDef) -> Vec<f32> {
    let n = c.n;
    let texel = c.tile[0] / n as f32;
    let dirs = b.hollow_directions.max(1);
    let steps = b.hollow_steps.max(1);
    let mut out = vec![1.0; n * n];
    for j in 0..n {
        for i in 0..n {
            let h0 = c.height[j * n + i];
            let mut open = 0.0;
            for d in 0..dirs {
                let a = TAU * d as f32 / dirs as f32;
                let mut sin_max: f32 = 0.0;
                for s in 1..=steps {
                    let r = b.hollow_reach * s as f32 / steps as f32;
                    let (x, y) = (i as isize + (a.cos() * r / texel).round() as isize, j as isize + (a.sin() * r / texel).round() as isize);
                    let rise = c.height[wrap(y, n) * n + wrap(x, n)] - h0;
                    sin_max = sin_max.max(rise / rise.hypot(r));
                }
                open += 1.0 - sin_max;
            }
            out[j * n + i] = open / dirs as f32;
        }
    }
    out
}

fn first(c: &Canvas, b: &BakeDef) -> Level {
    let n = c.n;
    let (du, dv) = (c.tile[0] / n as f32, c.tile[1] / n as f32);
    let h = |i: isize, j: isize| c.height[wrap(j, n) * n + wrap(i, n)];
    let mut normal = vec![[0.0; 3]; n * n];
    for j in 0..n as isize {
        for i in 0..n as isize {
            let gx = (h(i + 1, j) - h(i - 1, j)) / (2.0 * du);
            let gy = (h(i, j + 1) - h(i, j - 1)) / (2.0 * dv);
            let l = (gx * gx + gy * gy + 1.0).sqrt();
            normal[j as usize * n + i as usize] = [-gx / l, -gy / l, 1.0 / l];
        }
    }
    Level { n, tone: c.tone.clone(), normal, rough: c.rough.clone(), ao: hollows(c, b), cover: c.cover.clone().unwrap_or_else(|| vec![1.0; n * n]) }
}

fn half(l: &Level) -> Level {
    let n = (l.n / 2).max(1);
    let mut o = Level { n, tone: vec![0.0; n * n], normal: vec![[0.0; 3]; n * n], rough: vec![0.0; n * n], ao: vec![0.0; n * n], cover: vec![0.0; n * n] };
    for j in 0..n {
        for i in 0..n {
            let kids = [(2 * i, 2 * j), (2 * i + 1, 2 * j), (2 * i, 2 * j + 1), (2 * i + 1, 2 * j + 1)].map(|(x, y)| y.min(l.n - 1) * l.n + x.min(l.n - 1));
            let k = kids.len() as f32;
            let at = j * n + i;
            o.tone[at] = kids.iter().map(|&q| l.tone[q]).sum::<f32>() / k;
            o.ao[at] = kids.iter().map(|&q| l.ao[q]).sum::<f32>() / k;
            o.cover[at] = kids.iter().map(|&q| l.cover[q]).sum::<f32>() / k;
            for c in 0..3 {
                o.normal[at][c] = kids.iter().map(|&q| l.normal[q][c]).sum::<f32>() / k;
            }
            // Toksvig: the shorter the mean normal, the wider the lobe
            let len = o.normal[at].iter().map(|v| v * v).sum::<f32>().sqrt().max(f32::EPSILON);
            let variance = (1.0 - len.min(1.0)) / len;
            let alpha = kids.iter().map(|&q| l.rough[q] * l.rough[q]).sum::<f32>() / k;
            o.rough[at] = (alpha * alpha + 2.0 * variance).min(1.0).sqrt().sqrt();
        }
    }
    o
}

fn byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * u8::MAX as f32).round() as u8
}

fn image(levels: &[Level], texel: impl Fn(&Level, usize) -> [f32; 4], b: &BakeDef) -> Image {
    let n = levels[0].n as u32;
    let mut data = vec![];
    for l in levels {
        for at in 0..l.n * l.n {
            data.extend(texel(l, at).map(byte));
        }
    }
    let size = Extent3d { width: n, height: n, depth_or_array_layers: 1 };
    let mut img = Image::new(size, TextureDimension::D2, data[..(n * n) as usize * 4].to_vec(), TextureFormat::Rgba8Unorm, RenderAssetUsages::RENDER_WORLD);
    img.data = Some(data);
    img.texture_descriptor.mip_level_count = levels.len() as u32;
    img.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        anisotropy_clamp: b.anisotropy,
        ..Default::default()
    });
    img
}

/// the share of a level's texels at or over the cutoff
fn kept(l: &Level, cutoff: f32) -> f32 {
    l.cover.iter().filter(|&&a| a >= cutoff).count() as f32 / l.cover.len() as f32
}

/// scales a smaller level's coverage so as many of its texels pass the cutoff as in the largest
/// level: averaged coverage thins cut-out foliage with distance (Castano 2010, "Computing alpha
/// mipmaps"); the scale is found by bisection
fn keep_coverage(l: &mut Level, target: f32, cutoff: f32) {
    let (mut lo, mut hi) = (0.0f32, 1.0 / cutoff.max(f32::EPSILON));
    let raw = l.cover.clone();
    for _ in 0..16 {
        let s = 0.5 * (lo + hi);
        l.cover = raw.iter().map(|a| (a * s).min(1.0)).collect();
        if kept(l, cutoff) < target {
            lo = s;
        } else {
            hi = s;
        }
    }
    l.cover = raw.iter().map(|a| (a * hi).min(1.0)).collect();
}

/// the textures of a painted canvas, for a metallic material or not
pub fn bake(c: &Canvas, metallic: bool, b: &BakeDef) -> Baked {
    let mut levels = vec![first(c, b)];
    while levels.last().is_some_and(|l| l.n > 1) {
        let next = half(levels.last().unwrap());
        levels.push(next);
    }
    let cut = c.cover.is_some();
    if cut {
        let target = kept(&levels[0], b.alpha_cutoff);
        for l in levels.iter_mut().skip(1) {
            keep_coverage(l, target, b.alpha_cutoff);
        }
    }
    let scale = c.tone.iter().copied().fold(f32::EPSILON, f32::max);
    let metal = if metallic { 1.0 } else { 0.0 };
    Baked {
        tone: image(&levels, |l, at| [l.tone[at] / scale, l.tone[at] / scale, l.tone[at] / scale, l.cover[at]], b),
        normal: image(
            &levels,
            |l, at| {
                let v = l.normal[at];
                let len = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(f32::EPSILON);
                [v[0] / len * 0.5 + 0.5, v[1] / len * 0.5 + 0.5, v[2] / len * 0.5 + 0.5, 1.0]
            },
            b,
        ),
        orm: image(&levels, |l, at| [l.ao[at], l.rough[at], metal, 1.0], b),
        tone_scale: scale,
        cut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::paint::{paint, Layer, TextureDef};

    #[test]
    fn bakes_a_full_mip_chain_with_rougher_small_levels() {
        let b = BakeDef { hollow_reach: 0.03, hollow_directions: 8, hollow_steps: 4, anisotropy: 16, alpha_cutoff: 0.5 };
        let t = TextureDef { tile: [1.0, 1.0], pixels: 64, layer: vec![Layer::Noise { size: 0.02, octaves: 2, tone: 0.1, relief: 0.004, rough: 0.0 }], cut: false };
        let c = paint(&t, 0.3);
        let k = bake(&c, false, &b);
        // 64 + 32 + ... + 1 texels of 4 bytes
        let total: usize = (0..=6).map(|i| (64usize >> i).pow(2) * 4).sum();
        assert_eq!(k.orm.data.as_ref().unwrap().len(), total);
        assert_eq!(k.orm.texture_descriptor.mip_level_count, 7);
        let d = k.orm.data.as_ref().unwrap();
        // the last level's roughness (green) is above the first level's
        assert!(d[total - 4 + 1] > d[1], "{} vs {}", d[total - 3], d[1]);
        // bumpy relief leaves some hollows shaded
        assert!(d.chunks(4).take(64 * 64).any(|p| p[0] < u8::MAX));
    }
}
