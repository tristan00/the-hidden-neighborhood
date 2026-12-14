//! Block compression of the baked textures (VIS-111): each block of texels of every mip level in
//! BC3 (also called DXT5): the alpha as two end values and steps between them, the colour as two
//! end colours on the block's principal axis and steps along it (the principal axis by power
//! iteration on the block's colour covariance). A quarter of the memory of RGBA8. Used where the GPU
//! reads BC textures (desktop GPUs do); elsewhere the textures stay RGBA8. The format's layout is in
//! defs/render/bc.toml.

use bevy::image::Image;
use bevy::render::render_resource::TextureFormat;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    block: usize,
    half_bytes: usize,
    rgb_bits: [u32; 3],
    colour_index_bits: u32,
    colour_steps: usize,
    alpha_index_bits: u32,
    alpha_steps: usize,
    iterations: usize,
}

static D: OnceLock<Def> = OnceLock::new();

fn def() -> &'static Def {
    map::defs::once(&D, "render/bc")
}

/// the largest value of a channel of `bits` bits
fn top(bits: u32) -> f32 {
    ((1u32 << bits) - 1) as f32
}

/// a colour packed in the end-colour bits (red highest)
fn pack(c: [f32; 3], d: &Def) -> u16 {
    let byte = f32::from(u8::MAX);
    let [r, g, b] = d.rgb_bits;
    let q = |v: f32, bits: u32| (v.clamp(0.0, byte) / byte * top(bits)).round() as u16;
    (q(c[0], r) << (g + b)) | (q(c[1], g) << b) | q(c[2], b)
}

fn unpack(c: u16, d: &Def) -> [f32; 3] {
    let byte = f32::from(u8::MAX);
    let [r, g, b] = d.rgb_bits;
    let e = |v: u16, bits: u32| f32::from(v & ((1u16 << bits) - 1)) / top(bits) * byte;
    [e(c >> (g + b), r), e(c >> b, g), e(c, b)]
}

/// entry k of a palette of `steps` between ends a and b: the ends first, then the mixes from a
/// towards b in equal steps (the BC3 order)
fn step(a: f32, b: f32, k: usize, steps: usize) -> f32 {
    match k {
        0 => a,
        1 => b,
        _ => ((steps - k) as f32 * a + (k - 1) as f32 * b) / (steps - 1) as f32,
    }
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum()
}

/// the colour half of a block: two end colours and an index a texel
fn colour_block(px: &[[u8; 4]], d: &Def) -> Vec<u8> {
    let c: Vec<[f32; 3]> = px.iter().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
    let n = c.len() as f32;
    let mean = [0, 1, 2].map(|k| c.iter().map(|v| v[k]).sum::<f32>() / n);
    let mut cov = [[0.0f32; 3]; 3];
    for v in &c {
        let dv = [v[0] - mean[0], v[1] - mean[1], v[2] - mean[2]];
        for i in 0..3 {
            for j in 0..3 {
                cov[i][j] += dv[i] * dv[j];
            }
        }
    }
    let mut axis = [1.0f32, 1.0, 1.0];
    for _ in 0..d.iterations {
        let nx = [0, 1, 2].map(|i| (0..3).map(|j| cov[i][j] * axis[j]).sum::<f32>());
        let len = nx.iter().map(|x| x * x).sum::<f32>().sqrt();
        if len < f32::EPSILON {
            break;
        }
        axis = nx.map(|x| x / len);
    }
    let along = |v: &[f32; 3]| (0..3).map(|k| (v[k] - mean[k]) * axis[k]).sum::<f32>();
    let (lo, hi) = c.iter().map(along).fold((f32::MAX, f32::MIN), |(a, b), t| (a.min(t), b.max(t)));
    let end = |t: f32| [0, 1, 2].map(|k| mean[k] + axis[k] * t);
    let (mut a, mut b) = (pack(end(hi), d), pack(end(lo), d));
    if a < b {
        std::mem::swap(&mut a, &mut b);
    }
    let (ca, cb) = (unpack(a, d), unpack(b, d));
    // a > b: the ends and the mixes between
    let pal: Vec<[f32; 3]> = (0..d.colour_steps).map(|s| [0, 1, 2].map(|k| step(ca[k], cb[k], s, d.colour_steps))).collect();
    let mut bits = 0u64;
    for (i, v) in c.iter().enumerate() {
        let best = if a == b { 0 } else { (0..pal.len()).min_by(|&x, &y| dist2(*v, pal[x]).total_cmp(&dist2(*v, pal[y]))).unwrap_or(0) };
        bits |= (best as u64) << (d.colour_index_bits as usize * i);
    }
    let mut out = vec![];
    out.extend(a.to_le_bytes());
    out.extend(b.to_le_bytes());
    out.extend(&bits.to_le_bytes()[..d.half_bytes - out.len()]);
    out
}

/// the alpha half of a block: two end values and an index a texel
fn alpha_block(px: &[[u8; 4]], d: &Def) -> Vec<u8> {
    let (lo, hi) = px.iter().fold((u8::MAX, u8::MIN), |(a, b), p| (a.min(p[3]), b.max(p[3])));
    let (a0, a1) = (hi, lo);
    // a0 > a1: the ends and the mixes between
    let val = |k: usize| step(f32::from(a0), f32::from(a1), k, d.alpha_steps);
    let mut bits = 0u64;
    for (i, p) in px.iter().enumerate() {
        let best = if a0 == a1 { 0 } else { (0..d.alpha_steps).min_by(|&x, &y| (val(x) - f32::from(p[3])).abs().total_cmp(&(val(y) - f32::from(p[3])).abs())).unwrap_or(0) };
        bits |= (best as u64) << (d.alpha_index_bits as usize * i);
    }
    let mut out = vec![a0, a1];
    out.extend(&bits.to_le_bytes()[..d.half_bytes - out.len()]);
    out
}

/// one mip level (w x h RGBA8 texels) as BC3 blocks; a level smaller than a block repeats its edge
fn level(data: &[u8], w: usize, h: usize, d: &Def) -> Vec<u8> {
    let s = d.block;
    let (bw, bh) = (w.div_ceil(s), h.div_ceil(s));
    let rgba = std::mem::size_of::<[u8; 4]>();
    let mut out = Vec::with_capacity(bw * bh * 2 * d.half_bytes);
    let mut px = vec![[0u8; 4]; s * s];
    for by in 0..bh {
        for bx in 0..bw {
            for j in 0..s {
                for i in 0..s {
                    let (x, y) = ((bx * s + i).min(w - 1), (by * s + j).min(h - 1));
                    let at = (y * w + x) * rgba;
                    px[j * s + i] = [data[at], data[at + 1], data[at + 2], data[at + 3]];
                }
            }
            out.extend(alpha_block(&px, d));
            out.extend(colour_block(&px, d));
        }
    }
    out
}

/// an RGBA8 image with its full mip chain made BC3, in place; an image of another format or without
/// its data is left as it is
pub fn compress(img: &mut Image) {
    if img.texture_descriptor.format != TextureFormat::Rgba8Unorm {
        return;
    }
    let d = def();
    let Some(data) = img.data.as_ref() else { return };
    let (mut w, mut h) = (img.texture_descriptor.size.width as usize, img.texture_descriptor.size.height as usize);
    // the largest level must be whole blocks
    if w % d.block != 0 || h % d.block != 0 {
        return;
    }
    let rgba = std::mem::size_of::<[u8; 4]>();
    let mut at = 0;
    let mut out = vec![];
    for _ in 0..img.texture_descriptor.mip_level_count {
        let n = w * h * rgba;
        if at + n > data.len() {
            return;
        }
        out.extend(level(&data[at..at + n], w, h, d));
        at += n;
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    img.data = Some(out);
    img.texture_descriptor.format = TextureFormat::Bc3RgbaUnorm;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_block_comes_back_flat() {
        map::defs::init(&map::defs::test_root());
        let d = def();
        let px = vec![[200u8, 100, 50, 255]; 16];
        let c = colour_block(&px, d);
        let a = u16::from_le_bytes([c[0], c[1]]);
        let back = unpack(a, d);
        assert!((back[0] - 200.0).abs() < 5.0 && (back[1] - 100.0).abs() < 3.0 && (back[2] - 50.0).abs() < 5.0);
        assert_eq!(alpha_block(&px, d)[0], 255);
        assert_eq!(level(&[0u8; 4], 1, 1, d).len(), 16, "a 1 x 1 level is one block");
    }
}
