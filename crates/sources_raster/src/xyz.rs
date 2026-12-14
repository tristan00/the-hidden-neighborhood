//! Orthophotos published as Web Mercator tiles under a fixed template (WMTS in the "PM"/GoogleMaps
//! matrix set, or XYZ): national mapping agencies serve their aerial imagery this way. The bands
//! are named by the manifest in the order the tiles hold them (nir, red, green for colour
//! infrared); the flight date comes from the metadata the manifest names (`flown`).

use crate::flown::Flown;
use sources_core::Got;
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::Proj;
use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// one tile: {z} {x} {y}
    url: String,
    /// the zoom read (the finest the service serves over its coverage)
    zoom: u32,
    tile_px: u32,
    bands: Vec<String>,
    max_tiles: usize,
    /// where the flight date is read
    #[serde(default)]
    flown: Option<Flown>,
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let cache = net::cache_root().join(&m.id);
    let z = p.zoom;
    let get = |x: u32, y: u32| -> Result<Option<image::RgbImage>> {
        let url = p.url.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string());
        let (b, _) = net::cached_bytes(&cache.join(format!("{z}_{x}_{y}")), || Ok(net::get_opt_named(&url)?.unwrap_or_default()))?;
        if b.is_empty() {
            return Ok(None);
        }
        Ok(Some(image::load_from_memory(&b).with_context(|| format!("{url} is not an image: {}", net::excerpt(&b)))?.to_rgb8()))
    };
    let got = super::tiles::mosaic(m, &p.bands, p.tile_px, p.max_tiles, proj, proj.bbox(half), z, get, format!("zoom {z}"))?;
    super::wms::with_flown(m, proj, got, p.flown.as_ref())
}
