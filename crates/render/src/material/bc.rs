//! Block compression of the baked textures (VIS-111): each 4 x 4 texel block of every mip level
//! in 16 bytes (BC3, also called DXT5): the alpha as two end values and eight steps between them,
//! the colour as two end colours on the block's principal axis and four steps along it (the
//! principal axis by power iteration on the block's colour covariance). A quarter of the memory of
//! RGBA8. Used where the GPU reads BC textures (desktop GPUs do); elsewhere the textures stay RGBA8.

use bevy::image::Image;
use bevy::render::render_resource::TextureFormat;

/// power iterations for the principal axis: enough for a 3 x 3 covariance to settle
const ITERATIONS: usize = 8;

fn to565(c: [f32; 3]) -> u16 {
    let q = |v: f32, bits: u32| (v.clamp(0.0, 255.0) / 255.0 * ((1 << bits) - 1) as f32).round() as u16;
    (q(c[0], 5) << 11) | (q(c[1], 6) << 5) | q(c[2], 5)
}

fn from565(c: u16) -> [f32; 3] {
    let e = |v: u16, bits: u32| v as f32 / ((1 << bits) - 1) as f32 * 255.0;
    [e(c >> 11, 5), e((c >> 5) & 0x3f, 6), e(c & 0x1f, 5)]
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum()
}

/// the colour half of a block: two 565 end colours and a 2-bit index a texel
fn colour_block(px: &[[u8; 4]; 16]) -> [u8; 8] {
    let c: Vec<[f32; 3]> = px.iter().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
    let mean = [0, 1, 2].map(|k| c.iter().map(|v| v[k]).sum::<f32>() / 16.0);
    let mut cov = [[0.0f32; 3]; 3];
    for v in &c {
        let d = [v[0] - mean[0], v[1] - mean[1], v[2] - mean[2]];
        for i in 0..3 {
            for j in 0..3 {
                cov[i][j] += d[i] * d[j];
            }
        }
    }
    let mut axis = [1.0f32, 1.0, 1.0];
    for _ in 0..ITERATIONS {
        let n = [0, 1, 2].map(|i| (0..3).map(|j| cov[i][j] * axis[j]).sum::<f32>());
        let len = n.iter().map(|x| x * x).sum::<f32>().sqrt();
        if len < f32::EPSILON {
            break;
        }
        axis = n.map(|x| x / len);
    }
    let along = |v: &[f32; 3]| (0..3).map(|k| (v[k] - mean[k]) * axis[k]).sum::<f32>();
    let (lo, hi) = c.iter().map(along).fold((f32::MAX, f32::MIN), |(a, b), t| (a.min(t), b.max(t)));
    let end = |t: f32| [0, 1, 2].map(|k| mean[k] + axis[k] * t);
    let (mut a, mut b) = (to565(end(hi)), to565(end(lo)));
    if a < b {
        std::mem::swap(&mut a, &mut b);
    }
    let (ca, cb) = (from565(a), from565(b));
    // a > b: four colours, a, b and the two thirds between
    let pal = [ca, cb, [0, 1, 2].map(|k| (2.0 * ca[k] + cb[k]) / 3.0), [0, 1, 2].map(|k| (ca[k] + 2.0 * cb[k]) / 3.0)];
    let mut bits = 0u32;
    for (i, v) in c.iter().enumerate() {
        let best = if a == b { 0 } else { (0..4).min_by(|&x, &y| dist2(*v, pal[x]).total_cmp(&dist2(*v, pal[y]))).unwrap_or(0) };
        bits |= (best as u32) << (2 * i);
    }
    let mut out = [0u8; 8];
    out[0..2].copy_from_slice(&a.to_le_bytes());
    out[2..4].copy_from_slice(&b.to_le_bytes());
    out[4..8].copy_from_slice(&bits.to_le_bytes());
    out
}

/// the alpha half of a block: two end values and a 3-bit index a texel
fn alpha_block(px: &[[u8; 4]; 16]) -> [u8; 8] {
    let (lo, hi) = px.iter().fold((u8::MAX, u8::MIN), |(a, b), p| (a.min(p[3]), b.max(p[3])));
    let (a0, a1) = (hi, lo);
    // a0 > a1: eight values, a0, a1 and six steps between
    let val = |k: u64| -> f32 {
        match k {
            0 => a0 as f32,
            1 => a1 as f32,
            _ => ((8 - k) as f32 * a0 as f32 + (k - 1) as f32 * a1 as f32) / 7.0,
        }
    };
    let mut bits = 0u64;
    for (i, p) in px.iter().enumerate() {
        let best = if a0 == a1 { 0 } else { (0..8u64).min_by(|&x, &y| (val(x) - p[3] as f32).abs().total_cmp(&(val(y) - p[3] as f32).abs())).unwrap_or(0) };
        bits |= best << (3 * i);
    }
    let mut out = [0u8; 8];
    out[0] = a0;
    out[1] = a1;
    out[2..8].copy_from_slice(&bits.to_le_bytes()[0..6]);
    out
}

/// one mip level (w x h RGBA8 texels) as BC3 blocks; a level smaller than a block repeats its edge
fn level(data: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let mut out = Vec::with_capacity(bw * bh * 16);
    for by in 0..bh {
        for bx in 0..bw {
            let mut px = [[0u8; 4]; 16];
            for j in 0..4 {
                for i in 0..4 {
                    let (x, y) = ((bx * 4 + i).min(w - 1), (by * 4 + j).min(h - 1));
                    let at = (y * w + x) * 4;
                    px[j * 4 + i] = [data[at], data[at + 1], data[at + 2], data[at + 3]];
                }
            }
            out.extend(alpha_block(&px));
            out.extend(colour_block(&px));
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
    let Some(data) = img.data.as_ref() else { return };
    let (mut w, mut h) = (img.texture_descriptor.size.width as usize, img.texture_descriptor.size.height as usize);
    // the largest level must be whole blocks
    if w % 4 != 0 || h % 4 != 0 {
        return;
    }
    let mut at = 0;
    let mut out = vec![];
    for _ in 0..img.texture_descriptor.mip_level_count {
        let n = w * h * 4;
        if at + n > data.len() {
            return;
        }
        out.extend(level(&data[at..at + n], w, h));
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
        let px = [[200u8, 100, 50, 255]; 16];
        let c = colour_block(&px);
        let a = u16::from_le_bytes([c[0], c[1]]);
        let back = from565(a);
        assert!((back[0] - 200.0).abs() < 5.0 && (back[1] - 100.0).abs() < 3.0 && (back[2] - 50.0).abs() < 5.0);
        assert_eq!(alpha_block(&px)[0], 255);
        assert_eq!(level(&[0u8; 4], 1, 1).len(), 16, "a 1 x 1 level is one block");
    }
}
