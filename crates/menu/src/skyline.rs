//! The title screen's night skyline: towers of drawn widths and heights standing on the image's
//! foot against a sky graded from its top colour to the horizon's, with a share of their windows
//! lit. Drawn once from the seed (defs/menu.toml); decoration, not a place.

use crate::def::MenuDef;
use bevy::asset::RenderAssetUsages;
use bevy::prelude::Image;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use sim::replay::rng::Rng;

/// the skyline's pixels (RGBA, rows from the top): graded night sky, subtle stars and soft moon,
/// distant silhouette layer, and foreground towers with stepped rooftops and warm-varied lit windows
pub fn pixels(d: &MenuDef) -> (u32, u32, Vec<u8>) {
    let [w, h] = d.skyline_px;
    let mut px = vec![u8::MAX; (w * h * 4) as usize];
    let moon_x = w as f64 * 0.78;
    let moon_y = h as f64 * 0.22;
    let moon_r = (h as f64 * 0.042).max(16.0);
    for y in 0..h {
        let t = (y as f64 / h.max(1) as f64).powf(1.25);
        // gentle warm urban skyglow near the horizon
        let glow = ((y as f64 / h.max(1) as f64 - 0.55) / 0.45).clamp(0.0, 1.0).powi(2);
        let base_r = d.sky_top[0] as f64 + (d.sky_horizon[0] as f64 - d.sky_top[0] as f64) * t + glow * 16.0;
        let base_g = d.sky_top[1] as f64 + (d.sky_horizon[1] as f64 - d.sky_top[1] as f64) * t + glow * 10.0;
        let base_b = d.sky_top[2] as f64 + (d.sky_horizon[2] as f64 - d.sky_top[2] as f64) * t + glow * 6.0;
        for x in 0..w {
            let (dx, dy) = (x as f64 - moon_x, y as f64 - moon_y);
            let dist = dx.hypot(dy);
            let halo = (1.0 - (dist / (moon_r * 5.2)).clamp(0.0, 1.0)).powi(3) * 34.0;
            let mut r = base_r + halo * 0.85;
            let mut g = base_g + halo * 0.92;
            let mut b = base_b + halo * 1.15;
            // crisp crescent moon disk (lit disk minus offset shadow disk)
            let shadow_dist = (dx - moon_r * 0.42).hypot(dy + moon_r * 0.14);
            if dist <= moon_r && shadow_dist >= moon_r * 0.92 {
                let edge = ((moon_r - dist).clamp(0.0, 1.5) / 1.5).min(((shadow_dist - moon_r * 0.92).clamp(0.0, 1.5)) / 1.5);
                r += (232.0 - r) * edge;
                g += (236.0 - g) * edge;
                b += (246.0 - b) * edge;
            }
            let c = [r.clamp(0.0, 255.0) as u8, g.clamp(0.0, 255.0) as u8, b.clamp(0.0, 255.0) as u8];
            px[((y * w + x) * 4) as usize..][..3].copy_from_slice(&c);
        }
    }
    let mut rng = Rng::new(d.skyline_seed);
    // subtle stars scattered across the upper night sky (kept clear of the moon)
    for _ in 0..105 {
        let sx = (rng.range(0.0, w as f64) as u32).min(w.saturating_sub(1));
        let sy = (rng.range(0.0, h as f64 * 0.56) as u32).min(h.saturating_sub(1));
        if (sx as f64 - moon_x).hypot(sy as f64 - moon_y) < moon_r * 1.4 {
            continue;
        }
        let b = rng.range(130.0, 225.0) as u8;
        px[((sy * w + sx) * 4) as usize..][..3].copy_from_slice(&[b, b, b.saturating_add(16)]);
    }
    // distant hazy background silhouette row for atmospheric depth
    let far_col: [u8; 3] = std::array::from_fn(|k| ((d.tower[k] as u16 + d.sky_horizon[k] as u16) / 2) as u8);
    let mut fx = 0;
    while fx < w {
        let width = (rng.range(d.tower_width[0] as f64 * 0.8, d.tower_width[1] as f64 * 1.1) as u32).max(1);
        let top = h - (rng.range(d.tower_height[0] * 1.15, d.tower_height[1] * 1.15).min(0.75) * h as f64) as u32;
        for y in top..h {
            for x in fx..(fx + width).min(w) {
                px[((y * w + x) * 4) as usize..][..3].copy_from_slice(&far_col);
            }
        }
        fx += width;
    }
    // warm residential tones: soft tungsten, golden amber, and cool interior white
    let win_tones: [[u8; 3]; 3] = [
        d.lit,
        [d.lit[0], d.lit[1].saturating_sub(26), d.lit[2].saturating_sub(42)],
        [226, 232, 240],
    ];
    let rim_col: [u8; 3] = [d.tower[0].saturating_add(14), d.tower[1].saturating_add(16), d.tower[2].saturating_add(22)];
    let mut x0 = 0;
    while x0 < w {
        let width = (rng.range(d.tower_width[0] as f64, d.tower_width[1] as f64) as u32).max(1);
        let top = h - (rng.range(d.tower_height[0], d.tower_height[1]) * h as f64) as u32;
        // subtle rooftop penthouse crown on wider towers
        if width >= 72 && top > 20 && rng.chance(0.55) {
            let cw = (width / 2).max(14);
            let ch = (rng.range(8.0, 20.0) as u32).min(top);
            let cx0 = x0 + (width - cw) / 2;
            for y in (top - ch)..top {
                for x in cx0..(cx0 + cw).min(w) {
                    px[((y * w + x) * 4) as usize..][..3].copy_from_slice(&d.tower);
                }
            }
        }
        let (wpx, gap) = (d.window_px, d.window_gap);
        let (cols, rows) = ((width / gap[0].max(1)) as usize + 1, ((h - top) / gap[1].max(1)) as usize + 1);
        let lit_cells: Vec<Vec<Option<usize>>> = (0..rows)
            .map(|_| {
                (0..cols)
                    .map(|_| {
                        if rng.chance(d.lit_share) {
                            let u = rng.range(0.0, 1.0);
                            Some(if u < 0.55 { 0 } else if u < 0.85 { 1 } else { 2 })
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .collect();
        for y in top..h {
            for x in x0..(x0 + width).min(w) {
                let (lx, ly) = (x - x0, y - top);
                let margin_x = lx >= 4 && lx + 4 < width;
                let margin_y = ly >= 6;
                let in_window = margin_x && margin_y && lx % gap[0] >= gap[0] - wpx[0] && ly % gap[1] >= gap[1] - wpx[1];
                let cell = ((lx / gap[0]) as usize, (ly / gap[1]) as usize);
                let tone = if in_window {
                    lit_cells.get(cell.1).and_then(|r| r.get(cell.0)).copied().flatten()
                } else {
                    None
                };
                let c = match tone {
                    Some(ti) => win_tones[ti],
                    None if ly == 0 => rim_col,
                    None => d.tower,
                };
                px[((y * w + x) * 4) as usize..][..3].copy_from_slice(&c);
            }
        }
        x0 += width;
    }
    (w, h, px)
}

pub fn image(d: &MenuDef) -> Image {
    let (w, h, px) = pixels(d);
    Image::new(Extent3d { width: w, height: h, depth_or_array_layers: 1 }, TextureDimension::D2, px, TextureFormat::Rgba8UnormSrgb, RenderAssetUsages::default())
}
