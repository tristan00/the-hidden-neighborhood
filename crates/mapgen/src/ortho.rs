//! MassGIS high-resolution orthophotos (Massachusetts only): spring 2025, 15 cm, leaf-off, natural colour
//! plus a colour-infrared layer, published by MassGIS as keyless ArcGIS Online tile caches.
//!
//! MassGIS publishes the 2025 imagery only as tile layers (Web Mercator, 256 px JPEG tiles; there is no
//! `exportImage` service) or as 1.5 km JPEG 2000 downloads. The tiles are the cheap route: for a 300 m
//! square that is about 170 colour tiles at level 20 (0.11 m on the ground at 42° N) and about 50
//! colour-infrared tiles at level 19 (its deepest, 0.22 m). They are mosaicked and resampled (bilinear)
//! onto the same grid [`Aerial`] uses for NAIP: exactly the map square, row 0 the north edge, columns
//! and rows linear in longitude and latitude, here at [`TARGET_MPP`] (2000 x 2000 px for 300 m).
//! The result is cached as two JPEGs (colour, near-infrared) and a note, like the NAIP crop.
//!
//! Leaf-off spring imagery shows the ground under deciduous trees (beds, play sets, woodpiles) that the
//! summer NAIP photo hides, but lawns are only starting to green and pools are often still covered. It
//! complements NAIP rather than replacing it; see `detect_fine::merge`.

use crate::aerial::{self, Aerial};
use crate::net;
use std::path::{Path, PathBuf};

pub const RGB_SERVICE: &str = "https://tiles.arcgis.com/tiles/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Aerial_Imagery_2025/MapServer";
pub const CIR_SERVICE: &str = "https://tiles.arcgis.com/tiles/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Aerial_Imagery_2025_CIR/MapServer";
/// Deepest tile level of each layer (the services' `maxLOD`).
pub const RGB_LEVEL: u32 = 20;
pub const CIR_LEVEL: u32 = 19;
/// Output grid, metres per pixel (the imagery's own resolution).
pub const TARGET_MPP: f64 = 0.15;
/// Flight dates of the 2025 imagery (MassGIS metadata; no per-tile date is published).
pub const DATE: &str = "2025-03-18/2025-04-23";
pub const SOURCE: &str = "MassGIS 2025 aerial imagery (15 cm, leaf-off): Massachusetts_Aerial_Imagery_2025 (RGB, level 20) + Massachusetts_Aerial_Imagery_2025_CIR (near-infrared, level 19)";
pub const ATTRIBUTION: &str = "Aerial imagery: MassGIS (Bureau of Geographic Information), Commonwealth of Massachusetts EOTSS, 2025";
/// (south, west, north, east) of Massachusetts; outside it there is no imagery.
pub const COVERS: (f64, f64, f64, f64) = (41.18, -73.51, 42.89, -69.85);
/// JPEG quality of the cached colour and near-infrared files.
pub const RGB_QUALITY: u8 = 90;
pub const NIR_QUALITY: u8 = 85;
/// Parallel tile requests.
const WORKERS: usize = 6;

pub fn covers(lat: f64, lon: f64) -> bool {
    let (s, w, n, e) = COVERS;
    (s..=n).contains(&lat) && (w..=e).contains(&lon)
}

pub fn tile_url(service: &str, z: u32, x: u32, y: u32) -> String {
    format!("{service}/tile/{z}/{y}/{x}")
}

/// Global Web Mercator pixel coordinates of (lat, lon) at level `z` (256 px tiles).
pub fn merc_px(lat: f64, lon: f64, z: u32) -> (f64, f64) {
    let n = 256.0 * (1u64 << z) as f64;
    let x = (lon + 180.0) / 360.0 * n;
    let y = (1.0 - lat.to_radians().tan().asinh() / std::f64::consts::PI) / 2.0 * n;
    (x, y)
}

/// Cache files (colour JPEG, near-infrared JPEG, note with date and source) for a square.
pub fn cache_paths(cache_dir: &Path, (s, w, n, e): (f64, f64, f64, f64)) -> (PathBuf, PathBuf, PathBuf) {
    let stem = format!("ortho_massgis2025_{s:.5}_{w:.5}_{n:.5}_{e:.5}");
    (cache_dir.join(format!("{stem}_rgb.jpg")), cache_dir.join(format!("{stem}_nir.jpg")), cache_dir.join(format!("{stem}.txt")))
}

/// Output side in pixels for a square of `size` metres.
pub fn grid_px(size: f64) -> usize {
    (size / TARGET_MPP).round() as usize
}

/// Load from the cache, or fetch, resample and cache. `bbox` is (south, west, north, east) of a square
/// `size` metres a side (as `build::Projection::bbox`).
pub fn fetch_cached(bbox: (f64, f64, f64, f64), size: f64, cache_dir: &Path) -> Result<Aerial, String> {
    let (rgb_p, nir_p, note_p) = cache_paths(cache_dir, bbox);
    if let (Ok(rgb), Ok(note)) = (std::fs::read(&rgb_p), std::fs::read_to_string(&note_p)) {
        let nir = std::fs::read(&nir_p).ok();
        let mut l = note.lines();
        let (date, items) = (l.next().unwrap_or(""), l.next().unwrap_or(""));
        return Aerial::from_jpegs(size, &rgb, nir.as_deref(), date, items);
    }
    let (s, w, n, e) = bbox;
    if !covers((s + n) / 2.0, (w + e) / 2.0) {
        return Err("the MassGIS orthophotos cover Massachusetts only".into());
    }
    let px = grid_px(size);
    let rgb_m = Mosaic::fetch(RGB_SERVICE, RGB_LEVEL, bbox, 3)?;
    let rgb = rgb_m.resample(bbox, px);
    // The colour-infrared layer is (near-infrared, red, green) in (R, G, B): the near-infrared band is its red.
    let nir = match Mosaic::fetch(CIR_SERVICE, CIR_LEVEL, bbox, 1) {
        Ok(m) => Some(m.resample(bbox, px)),
        Err(e) => {
            eprintln!("ortho: no colour-infrared ({e}); near-infrared left empty");
            None
        }
    };
    let rgb_jpg = encode_jpeg(px, px, &rgb, 3, RGB_QUALITY)?;
    let nir_jpg = match &nir {
        Some(v) => Some(encode_jpeg(px, px, v, 1, NIR_QUALITY)?),
        None => None,
    };
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    std::fs::write(&rgb_p, &rgb_jpg).map_err(|e| e.to_string())?;
    if let Some(j) = &nir_jpg {
        std::fs::write(&nir_p, j).map_err(|e| e.to_string())?;
    }
    std::fs::write(&note_p, format!("{DATE}\n{SOURCE}\n")).map_err(|e| e.to_string())?;
    // Decode what was saved, so a fresh fetch and a cache hit give the same pixels.
    Aerial::from_jpegs(size, &rgb_jpg, nir_jpg.as_deref(), DATE, SOURCE)
}

/// Tiles of one layer laid side by side.
struct Mosaic {
    z: u32,
    /// Tile column and row of the top-left tile.
    tx0: u32,
    ty0: u32,
    /// Size in pixels.
    w: usize,
    h: usize,
    ch: usize,
    px: Vec<u8>,
}

impl Mosaic {
    /// Every tile touching the box (plus one pixel of margin for the bilinear sampling).
    fn fetch(service: &str, z: u32, (s, w, n, e): (f64, f64, f64, f64), ch: usize) -> Result<Mosaic, String> {
        let (x0, y0) = merc_px(n, w, z);
        let (x1, y1) = merc_px(s, e, z);
        let (tx0, ty0) = (((x0 - 1.0) / 256.0).floor() as u32, ((y0 - 1.0) / 256.0).floor() as u32);
        let (tx1, ty1) = (((x1 + 1.0) / 256.0).floor() as u32, ((y1 + 1.0) / 256.0).floor() as u32);
        let (nx, ny) = ((tx1 - tx0 + 1) as usize, (ty1 - ty0 + 1) as usize);
        let tiles: Vec<(u32, u32)> = (0..ny).flat_map(|j| (0..nx).map(move |i| (tx0 + i as u32, ty0 + j as u32))).collect();
        let got = fetch_tiles(service, z, &tiles);
        let mut m = Mosaic { z, tx0, ty0, w: nx * 256, h: ny * 256, ch, px: vec![0; nx * 256 * ny * 256 * ch] };
        let mut missing = 0;
        for ((tx, ty), res) in tiles.iter().zip(got) {
            let decoded = res.and_then(|b| {
                if b.starts_with(b"\x89PNG") {
                    // "Mixed" caches store edge tiles (with transparency) as PNG; there is no PNG decoder here.
                    return Err("PNG tile".to_string());
                }
                aerial::decode(&b, ch)
            });
            match decoded {
                Ok((tw, th, data)) if tw == 256 && th == 256 => {
                    let (ox, oy) = ((tx - tx0) as usize * 256, (ty - ty0) as usize * 256);
                    for r in 0..256 {
                        let dst = ((oy + r) * m.w + ox) * ch;
                        m.px[dst..dst + 256 * ch].copy_from_slice(&data[r * 256 * ch..(r + 1) * 256 * ch]);
                    }
                }
                _ => missing += 1,
            }
        }
        if missing == tiles.len() {
            return Err(format!("{service}: none of {} tiles at level {z} could be fetched", tiles.len()));
        }
        if missing > 0 {
            eprintln!("ortho: {missing} of {} tiles missing at level {z} (left black)", tiles.len());
        }
        Ok(m)
    }

    /// Bilinear resample onto the `px` x `px` equirectangular grid of the box.
    fn resample(&self, (s, w, n, e): (f64, f64, f64, f64), px: usize) -> Vec<u8> {
        let ch = self.ch;
        let mut out = vec![0u8; px * px * ch];
        let (ox, oy) = (self.tx0 as f64 * 256.0, self.ty0 as f64 * 256.0);
        // Mercator x is linear in longitude: one column mapping. y depends only on the row's latitude.
        let cols: Vec<f64> = (0..px).map(|c| merc_px(n, w + (c as f64 + 0.5) / px as f64 * (e - w), self.z).0 - ox - 0.5).collect();
        for r in 0..px {
            let lat = n - (r as f64 + 0.5) / px as f64 * (n - s);
            let y = merc_px(lat, w, self.z).1 - oy - 0.5;
            let (y0, fy) = (y.floor().max(0.0) as usize, (y - y.floor()) as f32);
            let y1 = (y0 + 1).min(self.h - 1);
            for (c, &x) in cols.iter().enumerate() {
                let (x0, fx) = (x.floor().max(0.0) as usize, (x - x.floor()) as f32);
                let x1 = (x0 + 1).min(self.w - 1);
                for k in 0..ch {
                    let p = |xx: usize, yy: usize| self.px[(yy * self.w + xx) * ch + k] as f32;
                    let top = p(x0, y0) * (1.0 - fx) + p(x1, y0) * fx;
                    let bot = p(x0, y1) * (1.0 - fx) + p(x1, y1) * fx;
                    out[(r * px + c) * ch + k] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        out
    }
}

/// Fetch tiles in parallel; results in the order asked.
fn fetch_tiles(service: &str, z: u32, tiles: &[(u32, u32)]) -> Vec<Result<Vec<u8>, String>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<Result<Vec<u8>, String>>>> = Mutex::new(vec![None; tiles.len()]);
    std::thread::scope(|sc| {
        for _ in 0..WORKERS {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= tiles.len() {
                    break;
                }
                let (x, y) = tiles[i];
                let r = net::get_retry(&tile_url(service, z, x, y), 60, 3);
                out.lock().unwrap()[i] = Some(r);
            });
        }
    });
    out.into_inner().unwrap().into_iter().map(|r| r.unwrap_or_else(|| Err("not fetched".into()))).collect()
}

/// Baseline JPEG of `channels` (1 = grey, 3 = RGB) bytes per pixel.
pub fn encode_jpeg(w: usize, h: usize, px: &[u8], channels: usize, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut out, quality);
    let ct = if channels == 1 { jpeg_encoder::ColorType::Luma } else { jpeg_encoder::ColorType::Rgb };
    enc.encode(px, w as u16, h as u16, ct).map_err(|e| format!("jpeg encode: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_maths_matches_the_service_grid() {
        // Level 0 is one 256 px tile for the world; the equator and Greenwich are its middle.
        let (x, y) = merc_px(0.0, 0.0, 0);
        assert!((x - 128.0).abs() < 1e-9 && (y - 128.0).abs() < 1e-9);
        // Arlington at level 20: tile column 317010, row 387626 (the live service answers that tile with
        // the photo of this street corner).
        let (x, y) = merc_px(42.4127, -71.1630, 20);
        assert_eq!(((x / 256.0) as u32, (y / 256.0) as u32), (317_010, 387_626));
        assert_eq!(tile_url(RGB_SERVICE, 20, 1, 2), format!("{RGB_SERVICE}/tile/20/2/1"));
    }

    #[test]
    fn covers_only_massachusetts() {
        assert!(covers(42.4127, -71.1630));
        assert!(!covers(42.9930, -87.8960));
    }

    #[test]
    fn jpeg_round_trip_keeps_the_picture() {
        let (w, h) = (40, 24);
        let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 6) as u8, (i / w * 10) as u8, 128]).collect();
        let j = encode_jpeg(w, h, &px, 3, 90).unwrap();
        let a = Aerial::from_jpegs(10.0, &j, None, "d", "i").unwrap();
        assert_eq!((a.w, a.h), (w, h));
        let err = a.rgb.iter().zip(&px).map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
        assert!(err < 20, "max error {err}");
    }

    #[test]
    fn resampling_follows_latitude_and_longitude() {
        // A one-tile mosaic at level 0 whose pixel value is its column: resampling a box gives columns
        // increasing west to east.
        let m = Mosaic { z: 0, tx0: 0, ty0: 0, w: 256, h: 256, ch: 1, px: (0..256 * 256).map(|i| (i % 256) as u8).collect() };
        let out = m.resample((-10.0, -90.0, 10.0, 90.0), 4);
        assert_eq!(&out[0..4], &[80, 112, 144, 176]);
    }
}
