//! The title screen's night skyline: towers of drawn widths and heights standing on the image's
//! foot against a sky graded from its top colour to the horizon's, with a share of their windows
//! lit. Drawn once from the seed (defs/menu.toml); decoration, not a place.

use crate::def::MenuDef;
use bevy::asset::RenderAssetUsages;
use bevy::prelude::Image;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use sim::replay::rng::Rng;

/// the skyline's pixels (RGBA, rows from the top): graded night sky, subtle stars, distant
/// silhouette layer, and foreground towers with warm lit windows
pub fn pixels(d: &MenuDef) -> (u32, u32, Vec<u8>) {
    let [w, h] = d.skyline_px;
    let mut px = vec![u8::MAX; (w * h * 4) as usize];
    for y in 0..h {
        let t = (y as f64 / h.max(1) as f64).powf(1.25);
        let c: [u8; 3] = std::array::from_fn(|k| (d.sky_top[k] as f64 + (d.sky_horizon[k] as f64 - d.sky_top[k] as f64) * t) as u8);
        for x in 0..w {
            px[((y * w + x) * 4) as usize..][..3].copy_from_slice(&c);
        }
    }
    let mut rng = Rng::new(d.skyline_seed);
    // subtle stars scattered across the upper night sky
    for _ in 0..90 {
        let sx = (rng.range(0.0, w as f64) as u32).min(w.saturating_sub(1));
        let sy = (rng.range(0.0, h as f64 * 0.58) as u32).min(h.saturating_sub(1));
        let b = rng.range(135.0, 220.0) as u8;
        px[((sy * w + sx) * 4) as usize..][..3].copy_from_slice(&[b, b, b.saturating_add(15)]);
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
    let mut x0 = 0;
    while x0 < w {
        let width = (rng.range(d.tower_width[0] as f64, d.tower_width[1] as f64) as u32).max(1);
        let top = h - (rng.range(d.tower_height[0], d.tower_height[1]) * h as f64) as u32;
        let (wpx, gap) = (d.window_px, d.window_gap);
        let (cols, rows) = ((width / gap[0].max(1)) as usize + 1, ((h - top) / gap[1].max(1)) as usize + 1);
        let lit_cells: Vec<Vec<bool>> = (0..rows).map(|_| (0..cols).map(|_| rng.chance(d.lit_share)).collect()).collect();
        for y in top..h {
            for x in x0..(x0 + width).min(w) {
                let (lx, ly) = (x - x0, y - top);
                let in_window = lx % gap[0] >= gap[0] - wpx[0] && ly % gap[1] >= gap[1] - wpx[1];
                // a window is lit or not as a whole: its cell's own draw
                let cell = ((lx / gap[0]) as usize, (ly / gap[1]) as usize);
                let lit = in_window && lit_cells.get(cell.1).and_then(|r: &Vec<bool>| r.get(cell.0)).copied().unwrap_or(false);
                let c = if lit { d.lit } else { d.tower };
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
