//! Aerial photographs: NAIP (USDA, public domain; 0.3-0.6 m, red, green, blue and near-infrared,
//! summer leaf-on) through Microsoft Planetary Computer's keyless STAC search and crop service.
//!
//! The crop service returns JPEGs of exactly the map square in lat/lon, so pixel columns and rows map
//! linearly onto the map's equirectangular metres. Two requests per tile: RGB, and near-infrared alone.
//! Where the square straddles two NAIP tiles of the same year, the crops are laid over each other
//! (black is "no data").

use crate::json::{self, Json};
use crate::net;
use sim::map::Vec2;
use std::path::{Path, PathBuf};

pub const STAC: &str = "https://planetarycomputer.microsoft.com/api/stac/v1/search";
pub const CROP: &str = "https://planetarycomputer.microsoft.com/api/data/v1/item/bbox";
/// Largest crop side the service is asked for, pixels.
pub const MAX_PX: usize = 2400;

/// An aerial photo of the map square. Row 0 is the north edge.
#[derive(Clone, Debug)]
pub struct Aerial {
    pub w: usize,
    pub h: usize,
    /// Map side in metres (the square the photo covers).
    pub size: f64,
    /// 3 bytes per pixel.
    pub rgb: Vec<u8>,
    /// 1 byte per pixel; all zero when the source has no near-infrared band.
    pub nir: Vec<u8>,
    /// Acquisition date (YYYY-MM-DD) and source item ids.
    pub date: String,
    pub items: String,
}

impl Aerial {
    pub fn m_per_px(&self) -> f64 {
        self.size / self.w as f64
    }
    /// Pixel (column, row) under a map point, if inside.
    pub fn px(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let (c, r) = (x / self.size * self.w as f64, (1.0 - y / self.size) * self.h as f64);
        (c >= 0.0 && r >= 0.0 && (c as usize) < self.w && (r as usize) < self.h).then(|| (c as usize, r as usize))
    }
    /// Map point at the centre of a pixel.
    pub fn at(&self, c: usize, r: usize) -> Vec2 {
        Vec2::new(((c as f64 + 0.5) / self.w as f64 * self.size) as f32, ((1.0 - (r as f64 + 0.5) / self.h as f64) * self.size) as f32)
    }
    pub fn rgb_at(&self, c: usize, r: usize) -> [u8; 3] {
        let i = (r * self.w + c) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
    pub fn has_nir(&self) -> bool {
        self.nir.iter().any(|&v| v != 0)
    }

    /// Decode from the two cached JPEGs.
    pub fn from_jpegs(size: f64, rgb_jpg: &[u8], nir_jpg: Option<&[u8]>, date: &str, items: &str) -> Result<Aerial, String> {
        let (w, h, rgb) = decode(rgb_jpg, 3)?;
        let nir = match nir_jpg {
            Some(b) => {
                let (nw, nh, n) = decode(b, 1)?;
                if (nw, nh) != (w, h) {
                    return Err(format!("near-infrared crop is {nw}x{nh}, colour is {w}x{h}"));
                }
                n
            }
            None => vec![0; w * h],
        };
        Ok(Aerial { w, h, size, rgb, nir, date: date.into(), items: items.into() })
    }
}

/// Decode a JPEG to `channels` bytes per pixel (3 = RGB, 1 = grey).
pub(crate) fn decode(bytes: &[u8], channels: usize) -> Result<(usize, usize, Vec<u8>), String> {
    let mut d = jpeg_decoder::Decoder::new(bytes);
    let px = d.decode().map_err(|e| format!("jpeg: {e}"))?;
    let info = d.info().ok_or("jpeg: no header")?;
    let (w, h) = (info.width as usize, info.height as usize);
    let have = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => 1,
        jpeg_decoder::PixelFormat::RGB24 => 3,
        f => return Err(format!("jpeg: unsupported pixel format {f:?}")),
    };
    let out = match (have, channels) {
        (a, b) if a == b => px,
        (3, 1) => px.chunks_exact(3).map(|p| p[0]).collect(),
        (1, 3) => px.iter().flat_map(|&v| [v, v, v]).collect(),
        _ => unreachable!(),
    };
    Ok((w, h, out))
}

/// A NAIP item from the STAC search.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub date: String,
    pub gsd: f64,
}

/// NAIP items over `bbox` (south, west, north, east), newest first.
pub fn search(bbox: (f64, f64, f64, f64)) -> Result<Vec<Item>, String> {
    let (s, w, n, e) = bbox;
    let url = format!("{STAC}?collections=naip&bbox={w:.6},{s:.6},{e:.6},{n:.6}&limit=100");
    let body = net::get_retry(&url, 60, 3)?;
    parse_search(&String::from_utf8_lossy(&body))
}

pub fn parse_search(text: &str) -> Result<Vec<Item>, String> {
    let j = json::parse(text)?;
    let mut v: Vec<Item> = j
        .get("features")
        .and_then(Json::as_arr)
        .unwrap_or(&[])
        .iter()
        .filter_map(|f| {
            let p = f.get("properties")?;
            Some(Item {
                id: f.get("id")?.as_str()?.to_string(),
                date: p.get("datetime")?.as_str()?.chars().take(10).collect(),
                gsd: p.get("gsd").and_then(Json::as_f64).unwrap_or(0.6),
            })
        })
        .collect();
    v.sort_by(|a, b| b.date.cmp(&a.date).then(a.id.cmp(&b.id)));
    Ok(v)
}

fn crop_url(item: &str, (s, w, n, e): (f64, f64, f64, f64), px: usize, bands: &str) -> String {
    format!(
        "{CROP}/{w:.7},{s:.7},{e:.7},{n:.7}/{px}x{px}.jpg?collection=naip&item={}&assets=image&asset_bidx={}",
        net::enc(item),
        net::enc(&format!("image|{bands}"))
    )
}

/// Cache files (RGB jpeg, NIR jpeg, a note with the date and items) for a square.
pub fn cache_paths(cache_dir: &Path, (s, w, n, e): (f64, f64, f64, f64)) -> (PathBuf, PathBuf, PathBuf) {
    let stem = format!("aerial_naip_{s:.5}_{w:.5}_{n:.5}_{e:.5}");
    (cache_dir.join(format!("{stem}_rgb.jpg")), cache_dir.join(format!("{stem}_nir.jpg")), cache_dir.join(format!("{stem}.txt")))
}

/// Load from the cache, or fetch (newest NAIP year whose tiles cover the square) and cache.
pub fn fetch_cached(bbox: (f64, f64, f64, f64), size: f64, cache_dir: &Path) -> Result<Aerial, String> {
    let (rgb_p, nir_p, note_p) = cache_paths(cache_dir, bbox);
    if let (Ok(rgb), Ok(nir), Ok(note)) = (std::fs::read(&rgb_p), std::fs::read(&nir_p), std::fs::read_to_string(&note_p)) {
        let mut l = note.lines();
        let (date, items) = (l.next().unwrap_or(""), l.next().unwrap_or(""));
        return Aerial::from_jpegs(size, &rgb, Some(&nir), date, items);
    }
    let items = search(bbox)?;
    let newest = items.first().ok_or("no NAIP imagery covers this place")?;
    let year = &newest.date[..4];
    let same_year: Vec<&Item> = items.iter().filter(|i| i.date.starts_with(year)).collect();
    let gsd = same_year.iter().map(|i| i.gsd).fold(f64::MAX, f64::min);
    let px = ((size / gsd).round() as usize).clamp(64, MAX_PX);
    let mut out: Option<Aerial> = None;
    let mut used = Vec::new();
    for it in &same_year {
        let rgb = net::get_retry(&crop_url(&it.id, bbox, px, "1,2,3"), 120, 3)?;
        let nir = net::get_retry(&crop_url(&it.id, bbox, px, "4"), 120, 3)?;
        let a = Aerial::from_jpegs(size, &rgb, Some(&nir), &it.date, &it.id)?;
        used.push((it.id.clone(), rgb, nir));
        out = Some(match out {
            None => a,
            Some(mut base) => {
                overlay(&mut base, &a);
                base
            }
        });
        if out.as_ref().is_some_and(|o| nodata_share(o) < 0.001) {
            break;
        }
    }
    let a = out.ok_or("no NAIP crop")?;
    // Cache what was decoded: re-encoding would need an encoder, so a mosaic of several tiles keeps the
    // first tile's files when it alone covers the square, and otherwise is not cached.
    if used.len() == 1 {
        std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
        std::fs::write(&rgb_p, &used[0].1).map_err(|e| e.to_string())?;
        std::fs::write(&nir_p, &used[0].2).map_err(|e| e.to_string())?;
        std::fs::write(&note_p, format!("{}\n{}\n", a.date, a.items)).map_err(|e| e.to_string())?;
    }
    Ok(Aerial { items: used.iter().map(|u| u.0.as_str()).collect::<Vec<_>>().join(","), ..a })
}

/// Share of pixels that are black in all three colours (outside the tile).
pub fn nodata_share(a: &Aerial) -> f64 {
    a.rgb.chunks_exact(3).filter(|p| p[0] < 3 && p[1] < 3 && p[2] < 3).count() as f64 / (a.w * a.h).max(1) as f64
}

fn overlay(base: &mut Aerial, top: &Aerial) {
    if (base.w, base.h) != (top.w, top.h) {
        return;
    }
    for i in 0..base.w * base.h {
        let b = &base.rgb[i * 3..i * 3 + 3];
        if b.iter().all(|&v| v < 3) {
            base.rgb[i * 3..i * 3 + 3].copy_from_slice(&top.rgb[i * 3..i * 3 + 3]);
            base.nir[i] = top.nir[i];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_answer_sorts_newest_first() {
        let t = r#"{"features":[{"id":"a_2018","properties":{"datetime":"2018-10-16T00:00:00Z","gsd":0.6}},
            {"id":"a_2023","properties":{"datetime":"2023-07-07T16:00:00Z","gsd":0.3}}]}"#;
        let v = parse_search(t).unwrap();
        assert_eq!(v[0], Item { id: "a_2023".into(), date: "2023-07-07".into(), gsd: 0.3 });
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn pixels_and_map_points_agree() {
        let a = Aerial { w: 100, h: 100, size: 300.0, rgb: vec![0; 30000], nir: vec![0; 10000], date: String::new(), items: String::new() };
        let p = a.at(10, 90);
        assert_eq!(a.px(p.x as f64, p.y as f64), Some((10, 90)));
        assert!(p.y < 50.0, "row 90 is near the south edge");
        assert!(a.px(-1.0, 5.0).is_none());
    }

    #[test]
    fn crop_url_is_encoded() {
        let u = crop_url("ma_m_1", (42.0, -71.0, 42.1, -70.9), 1000, "1,2,3");
        assert!(u.contains("/-71.0000000,42.0000000,-70.9000000,42.1000000/1000x1000.jpg"), "{u}");
        assert!(u.contains("asset_bidx=image%7C1%2C2%2C3"), "{u}");
    }
}
