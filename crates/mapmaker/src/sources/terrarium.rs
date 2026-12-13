//! Elevation published as Web Mercator PNG tiles whose colour channels encode a height (Mapzen's
//! "Terrarium" encoding, served keyless by AWS Terrain Tiles): h = R*r + G*g + B*b + offset, the
//! coefficients from the manifest. A tile that cannot be had fails the source: the encoding covers
//! the whole globe, so no tile is never "not covered here".

use super::Got;
use crate::core::manifest::Manifest;
use crate::core::net;
use crate::core::proj::Proj;
use crate::core::raster::{Band, Raster};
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
    max_tiles: usize,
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
    let h: Vec<f32> = (0..r.w * r.h).map(|i| ((0..3).map(|c| r.data[c].get(i) as f64 * p.rgb_m[c]).sum::<f64>() + p.offset_m) as f32).collect();
    Ok(Got::Raster(Raster { bands: vec![p.band.clone()], data: vec![Band::F32(h)], ..r }, hit, note))
}
