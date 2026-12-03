
use crate::aerial::{self, Aerial};
use crate::net::HttpClient;
use rayon::prelude::*;

pub const RGB_SERVICE: &str = "https://tiles.arcgis.com/tiles/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Aerial_Imagery_2025/MapServer";
pub const CIR_SERVICE: &str = "https://tiles.arcgis.com/tiles/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Aerial_Imagery_2025_CIR/MapServer";
pub const RGB_LEVEL: u32 = 20;
pub const CIR_LEVEL: u32 = 19;
pub const TARGET_MPP: f64 = 0.15;
pub const DATE: &str = "2025-03-18/2025-04-23";
pub const SOURCE: &str = "MassGIS 2025 aerial imagery (15 cm, leaf-off): Massachusetts_Aerial_Imagery_2025 (RGB, level 20) + Massachusetts_Aerial_Imagery_2025_CIR (near-infrared, level 19)";
pub const COVERS: (f64, f64, f64, f64) = (41.18, -73.51, 42.89, -69.85);

pub fn covers(lat: f64, lon: f64) -> bool {
    let (s, w, n, e) = COVERS;
    (s..=n).contains(&lat) && (w..=e).contains(&lon) && (lat > 42.03 || lon > -71.39)
}

pub fn tile_url(service: &str, z: u32, x: u32, y: u32) -> String {
    format!("{service}/tile/{z}/{y}/{x}")
}

pub fn grid_px(size: f64) -> usize {
    (size / TARGET_MPP).round() as usize
}

pub fn fetch(http: &HttpClient, bbox: (f64, f64, f64, f64), size: f64) -> Result<Aerial, String> {
    let (s, w, n, e) = bbox;
    if !covers((s + n) / 2.0, (w + e) / 2.0) {
        return Err("the MassGIS orthophotos cover Massachusetts only".into());
    }
    let px = grid_px(size);
    let rgb = Mosaic::fetch(http, RGB_SERVICE, RGB_LEVEL, bbox, 3)?.resample(bbox, px);
    let nir = match Mosaic::fetch(http, CIR_SERVICE, CIR_LEVEL, bbox, 1) {
        Ok(m) => m.resample(bbox, px),
        Err(e) => {
            eprintln!("ortho: no colour-infrared ({e}); near-infrared left empty");
            vec![0; px * px]
        }
    };
    Ok(Aerial { w: px, h: px, size, rgb, nir, date: DATE.into(), items: SOURCE.into() })
}

pub fn square(http: &HttpClient, service: &str, z: u32, bbox: (f64, f64, f64, f64), px: usize) -> Result<Vec<u8>, String> {
    Ok(Mosaic::fetch(http, service, z, bbox, 3)?.resample(bbox, px))
}

struct Mosaic {
    z: u32,
    tx0: u32,
    ty0: u32,
    w: usize,
    h: usize,
    ch: usize,
    px: Vec<u8>,
}

impl Mosaic {
    fn fetch(http: &HttpClient, service: &str, z: u32, (s, w, n, e): (f64, f64, f64, f64), ch: usize) -> Result<Mosaic, String> {
        let (x0, y0) = crate::tiles::world_px(n, w, z);
        let (x1, y1) = crate::tiles::world_px(s, e, z);
        let (tx0, ty0) = (((x0 - 1.0) / 256.0).floor() as u32, ((y0 - 1.0) / 256.0).floor() as u32);
        let (tx1, ty1) = (((x1 + 1.0) / 256.0).floor() as u32, ((y1 + 1.0) / 256.0).floor() as u32);
        let (nx, ny) = ((tx1 - tx0 + 1) as usize, (ty1 - ty0 + 1) as usize);
        let tiles: Vec<(u32, u32)> = (0..ny).flat_map(|j| (0..nx).map(move |i| (tx0 + i as u32, ty0 + j as u32))).collect();
        let got = fetch_tiles(http, service, z, &tiles);
        let mut m = Mosaic { z, tx0, ty0, w: nx * 256, h: ny * 256, ch, px: vec![0; nx * 256 * ny * 256 * ch] };
        let mut missing = 0;
        for ((tx, ty), res) in tiles.iter().zip(got) {
            let decoded = res.and_then(|b| {
                if b.starts_with(b"\x89PNG") {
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

    fn resample(&self, (s, w, n, e): (f64, f64, f64, f64), px: usize) -> Vec<u8> {
        let ch = self.ch;
        let mut out = vec![0u8; px * px * ch];
        let (ox, oy) = (self.tx0 as f64 * 256.0, self.ty0 as f64 * 256.0);
        let cols: Vec<f64> = (0..px).map(|c| crate::tiles::world_px(n, w + (c as f64 + 0.5) / px as f64 * (e - w), self.z).0 - ox - 0.5).collect();
        out.par_chunks_mut(px * ch).enumerate().for_each(|(r, dst_row)| {
            let lat = n - (r as f64 + 0.5) / px as f64 * (n - s);
            let y = crate::tiles::world_px(lat, w, self.z).1 - oy - 0.5;
            for (c, &x) in cols.iter().enumerate() {
                crate::raster::sample_u8(&self.px, self.w, self.h, ch, x, y, &mut dst_row[c * ch..(c + 1) * ch]);
            }
        });
        out
    }
}

fn fetch_tiles(http: &HttpClient, service: &str, z: u32, tiles: &[(u32, u32)]) -> Vec<Result<Vec<u8>, String>> {
    tiles.par_iter().map(|&(x, y)| http.get_retry(&tile_url(service, z, x, y), 60, 3)).collect()
}
