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

#[inline]
fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (d0, d1, d2) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    d0 * d0 + d1 * d1 + d2 * d2
}

/// the colour half of a block: two end colours and an index a texel, appended into `out`
fn colour_block(px: &[[u8; 4]], d: &Def, c: &mut [[f32; 3]], pal: &mut [[f32; 3]], out: &mut Vec<u8>) {
    let inv_n = 1.0 / px.len() as f32;
    let (mut m0, mut m1, mut m2) = (0.0f32, 0.0f32, 0.0f32);
    for (dst, p) in c.iter_mut().zip(px) {
        let v = [p[0] as f32, p[1] as f32, p[2] as f32];
        *dst = v;
        m0 += v[0];
        m1 += v[1];
        m2 += v[2];
    }
    let mean = [m0 * inv_n, m1 * inv_n, m2 * inv_n];
    let mut cov = [[0.0f32; 3]; 3];
    for v in c.iter() {
        let dv = [v[0] - mean[0], v[1] - mean[1], v[2] - mean[2]];
        cov[0][0] += dv[0] * dv[0];
        cov[0][1] += dv[0] * dv[1];
        cov[0][2] += dv[0] * dv[2];
        cov[1][1] += dv[1] * dv[1];
        cov[1][2] += dv[1] * dv[2];
        cov[2][2] += dv[2] * dv[2];
    }
    cov[1][0] = cov[0][1];
    cov[2][0] = cov[0][2];
    cov[2][1] = cov[1][2];
    let mut axis = [1.0f32, 1.0, 1.0];
    for _ in 0..d.iterations {
        let nx = [
            cov[0][0] * axis[0] + cov[0][1] * axis[1] + cov[0][2] * axis[2],
            cov[1][0] * axis[0] + cov[1][1] * axis[1] + cov[1][2] * axis[2],
            cov[2][0] * axis[0] + cov[2][1] * axis[1] + cov[2][2] * axis[2],
        ];
        let len = (nx[0] * nx[0] + nx[1] * nx[1] + nx[2] * nx[2]).sqrt();
        if len < f32::EPSILON {
            break;
        }
        let inv = 1.0 / len;
        axis = [nx[0] * inv, nx[1] * inv, nx[2] * inv];
    }
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for v in c.iter() {
        let t = (v[0] - mean[0]) * axis[0] + (v[1] - mean[1]) * axis[1] + (v[2] - mean[2]) * axis[2];
        if t < lo {
            lo = t;
        }
        if t > hi {
            hi = t;
        }
    }
    let end = |t: f32| [mean[0] + axis[0] * t, mean[1] + axis[1] * t, mean[2] + axis[2] * t];
    let (mut a, mut b) = (pack(end(hi), d), pack(end(lo), d));
    if a < b {
        std::mem::swap(&mut a, &mut b);
    }
    let mut bits = 0u64;
    if a != b {
        let (ca, cb) = (unpack(a, d), unpack(b, d));
        // a > b: the ends and the mixes between
        for (s, dst) in pal.iter_mut().enumerate() {
            *dst = [step(ca[0], cb[0], s, d.colour_steps), step(ca[1], cb[1], s, d.colour_steps), step(ca[2], cb[2], s, d.colour_steps)];
        }
        let shift_step = d.colour_index_bits as usize;
        for (i, v) in c.iter().enumerate() {
            let mut best = 0usize;
            let mut best_d = dist2(*v, pal[0]);
            for (s, p) in pal.iter().enumerate().skip(1) {
                let d2 = dist2(*v, *p);
                if d2 < best_d {
                    best_d = d2;
                    best = s;
                }
            }
            bits |= (best as u64) << (shift_step * i);
        }
    }
    out.extend_from_slice(&a.to_le_bytes());
    out.extend_from_slice(&b.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes()[..d.half_bytes - 4]);
}

/// the alpha half of a block: two end values and an index a texel, appended into `out`
fn alpha_block(px: &[[u8; 4]], d: &Def, a_pal: &mut [f32], out: &mut Vec<u8>) {
    let (mut lo, mut hi) = (u8::MAX, u8::MIN);
    for p in px {
        let a = p[3];
        if a < lo {
            lo = a;
        }
        if a > hi {
            hi = a;
        }
    }
    let (a0, a1) = (hi, lo);
    let mut bits = 0u64;
    if a0 != a1 {
        // a0 > a1: the ends and the mixes between
        let (f0, f1) = (f32::from(a0), f32::from(a1));
        for (k, dst) in a_pal.iter_mut().enumerate() {
            *dst = step(f0, f1, k, d.alpha_steps);
        }
        let shift_step = d.alpha_index_bits as usize;
        for (i, p) in px.iter().enumerate() {
            let pa = f32::from(p[3]);
            let mut best = 0usize;
            let mut best_d = (a_pal[0] - pa).abs();
            for (k, &v) in a_pal.iter().enumerate().skip(1) {
                let d1 = (v - pa).abs();
                if d1 < best_d {
                    best_d = d1;
                    best = k;
                }
            }
            bits |= (best as u64) << (shift_step * i);
        }
    }
    out.push(a0);
    out.push(a1);
    out.extend_from_slice(&bits.to_le_bytes()[..d.half_bytes - 2]);
}

/// one mip level (w x h RGBA8 texels) as BC3 blocks; a level smaller than a block repeats its edge
fn level(data: &[u8], w: usize, h: usize, d: &Def, out: &mut Vec<u8>) {
    let s = d.block;
    let (bw, bh) = (w.div_ceil(s), h.div_ceil(s));
    let rgba = std::mem::size_of::<[u8; 4]>();
    out.reserve(bw * bh * 2 * d.half_bytes);
    let mut px = vec![[0u8; 4]; s * s];
    let mut c = vec![[0.0f32; 3]; s * s];
    let mut pal = vec![[0.0f32; 3]; d.colour_steps];
    let mut a_pal = vec![0.0f32; d.alpha_steps];
    for by in 0..bh {
        for bx in 0..bw {
            for j in 0..s {
                let y = (by * s + j).min(h - 1);
                let row = y * w;
                for i in 0..s {
                    let x = (bx * s + i).min(w - 1);
                    let at = (row + x) * rgba;
                    px[j * s + i] = [data[at], data[at + 1], data[at + 2], data[at + 3]];
                }
            }
            alpha_block(&px, d, &mut a_pal, out);
            colour_block(&px, d, &mut c, &mut pal, out);
        }
    }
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
    let mut out = Vec::with_capacity(data.len() / 4);
    for _ in 0..img.texture_descriptor.mip_level_count {
        let n = w * h * rgba;
        if at + n > data.len() {
            return;
        }
        level(&data[at..at + n], w, h, d, &mut out);
        at += n;
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
    }
    img.data = Some(out);
    img.texture_descriptor.format = TextureFormat::Bc3RgbaUnorm;
}
