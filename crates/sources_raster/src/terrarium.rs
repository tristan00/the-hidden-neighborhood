//! Elevation published as Web Mercator PNG tiles whose colour channels encode a height (Mapzen's
//! "Terrarium" encoding, served keyless by AWS Terrain Tiles): h = R*r + G*g + B*b + offset, the
//! coefficients from the manifest. A tile that cannot be had fails the source: the encoding covers
//! the whole globe, so no tile is never "not covered here".

use sources_core::Got;
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::Proj;
use map::raster::{Band, Raster};
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// one tile: {z} {x} {y}
    url: String,
    /// the zoom read (the deepest the service serves)
    zoom: u32,
    tile_px: u32,
    /// the band the decoded elevation is given as
    band: String,
    /// metres per unit of the red, green and blue channel
    rgb_m: [f64; 3],
    /// metres added after the channels are summed
    offset_m: f64,
    /// RGB triple marking nodata (e.g. [128, 0, 0] for GSI DEM PNG, where values >= 2^23 are negative)
    #[serde(default)]
    nodata_rgb: Option<[u8; 3]>,
    max_tiles: usize,
}

fn decode_pixel(r: f64, g: f64, b: f64, rgb_m: [f64; 3], offset_m: f64, nodata_rgb: Option<[u8; 3]>) -> f32 {
    if let Some([nr, ng, nb]) = nodata_rgb {
        let (ru, gu, bu) = (r.round() as u8, g.round() as u8, b.round() as u8);
        if ru == nr && gu == ng && bu == nb {
            return f32::NAN;
        }
        // GSI 24-bit signed DEM PNG: values above 2^23 wrap to negative elevations
        if [nr, ng, nb] == [128, 0, 0] && ru >= 128 {
            return ((r * rgb_m[0] + g * rgb_m[1] + b * rgb_m[2] - 256.0 * rgb_m[0]) + offset_m) as f32;
        }
    }
    (r * rgb_m[0] + g * rgb_m[1] + b * rgb_m[2] + offset_m) as f32
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let cache = net::cache_root().join(&m.id);
    let z = p.zoom;
    let get = |x: u32, y: u32| -> Result<Option<image::RgbImage>> {
        let url = p.url.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string());
        let (b, _) = net::cached_bytes(&cache.join(format!("{z}_{x}_{y}")), || net::get_opt_named(&url)?.ok_or_else(|| anyhow!("404 from {url}")))?;
        Ok(Some(image::load_from_memory(&b).with_context(|| format!("{url} is not an image: {}", net::excerpt(&b)))?.to_rgb8()))
    };
    let rgb: Vec<String> = ["r", "g", "b"].iter().map(|s| s.to_string()).collect();
    let got = super::tiles::mosaic(m, &rgb, p.tile_px, p.max_tiles, proj, proj.bbox(half), z, get, format!("zoom {z}"))?;
    let Got::Raster(r, hit, note) = got else { bail!("{}: no tiles over the place at zoom {z}", m.id) };
    let h: Vec<f32> = (0..r.w * r.h)
        .map(|i| decode_pixel(r.data[0].get(i) as f64, r.data[1].get(i) as f64, r.data[2].get(i) as f64, p.rgb_m, p.offset_m, p.nodata_rgb))
        .collect();
    Ok(Got::Raster(Raster { bands: vec![p.band.clone()], data: vec![Band::F32(h)], ..r }, hit, note))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gsi_dem_png_decodes_positive_negative_and_nodata() {
        let rgb_m = [655.36, 2.56, 0.01];
        let nd = Some([128, 0, 0]);
        assert!(decode_pixel(128.0, 0.0, 0.0, rgb_m, 0.0, nd).is_nan());
        assert!((decode_pixel(0.0, 10.0, 50.0, rgb_m, 0.0, nd) - 26.10).abs() < 1e-4);
        assert!((decode_pixel(255.0, 255.0, 156.0, rgb_m, 0.0, nd) - (-1.00)).abs() < 1e-4);
    }
}
