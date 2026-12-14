//! Photos left out on what the photo itself shows, before anything is compared: too small for the
//! comparison's size, mostly clipped to black or white, or too blurred for the street model to
//! label stably. Each reason is counted in the report; nothing here looks at the map.

use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct QualityDef {
    /// the photo's short side must reach the comparison's short side (px)
    pub min_side: u32,
    /// a pixel at or below `black` or at or above `white` (luma) is clipped; a photo with more than
    /// `max_clipped` of its pixels clipped shows too little to label
    pub black: u8,
    pub white: u8,
    pub max_clipped: f64,
    /// variance of the 4-neighbour Laplacian of the luma at `sharp_width` px wide below which the
    /// street model's labels stop being stable
    pub min_sharpness: f64,
    pub sharp_width: u32,
}

/// variance of the 4-neighbour Laplacian of a grey image
pub(crate) fn sharpness(g: &image::GrayImage) -> f64 {
    let (w, h) = (g.width() as i64, g.height() as i64);
    let p = |x: i64, y: i64| g.get_pixel(x as u32, y as u32).0[0] as f64;
    let (mut s, mut ss, mut n) = (0.0, 0.0, 0.0);
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let c = p(x, y);
            let l = (p(x - 1, y) - c) + (p(x + 1, y) - c) + (p(x, y - 1) - c) + (p(x, y + 1) - c);
            s += l;
            ss += l * l;
            n += 1.0;
        }
    }
    if n == 0.0 { 0.0 } else { ss / n - (s / n).powi(2) }
}

/// the luma image at the width sharpness is read at
pub(crate) fn grey_at(rgb: &image::RgbImage, width: u32) -> image::GrayImage {
    let h = (rgb.height() as u64 * width as u64 / rgb.width().max(1) as u64).max(1) as u32;
    image::imageops::grayscale(&image::imageops::resize(rgb, width, h, image::imageops::FilterType::Triangle))
}

/// Ok, or why the photo is left out
pub(super) fn gate(q: &QualityDef, path: &Path) -> Result<(), String> {
    let rgb = image::open(path).map_err(|_| "unreadable".to_string())?.to_rgb8();
    if rgb.width().min(rgb.height()) < q.min_side {
        return Err("smaller than the comparison".into());
    }
    let grey = image::imageops::grayscale(&rgb);
    let clipped = grey.pixels().filter(|p| p.0[0] <= q.black || p.0[0] >= q.white).count();
    if clipped as f64 > q.max_clipped * grey.pixels().len() as f64 {
        return Err("mostly clipped to black or white".into());
    }
    if sharpness(&grey_at(&rgb, q.sharp_width)) < q.min_sharpness {
        return Err("too blurred for stable labels".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_image_has_no_sharpness_and_edges_do() {
        let flat = image::GrayImage::from_pixel(32, 32, image::Luma([128]));
        assert_eq!(sharpness(&flat), 0.0);
        let stripes = image::GrayImage::from_fn(32, 32, |x, _| image::Luma([if x % 2 == 0 { 0 } else { 255 }]));
        assert!(sharpness(&stripes) > sharpness(&flat));
    }
}
