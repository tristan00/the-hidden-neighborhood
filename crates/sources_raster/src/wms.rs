//! Images over a Web Mercator box from a fixed request template: OGC WMS GetMap (EPSG:3857), or
//! a WCS or image service that takes a 3857 box. Orthophotos (RGB or colour-infrared, PNG/JPEG),
//! land-cover layers in a published palette, and elevation or height models (TIFF). The window
//! itself is asked for and read by `window`; the flight date comes from the metadata the manifest
//! names (`flown`).

use crate::classes::Legend;
use crate::flown::{self, Flown};
use crate::window::{self, Ask};
use anyhow::{bail, Context, Result};
use map::proj::Proj;
use serde::Deserialize;
use sources_core::manifest::Manifest;
use sources_core::Got;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// one image: {minx} {miny} {maxx} {maxy} (EPSG:3857 metres), or the same box as {west} {south}
    /// {east} {north} (degrees, for services subset in longitude and latitude), {width} {height} (px)
    #[serde(default)]
    url: String,
    /// or one single-band TIFF request per band, in the order of `bands` (elevation services
    /// publish the surface and the terrain as separate coverages)
    #[serde(default)]
    urls: Vec<String>,
    /// a band computed as the difference of two others: [name, a, b] gives name = a - b
    /// (height above ground = surface - terrain)
    #[serde(default)]
    difference: Option<[String; 3]>,
    /// "rgb" (PNG/JPEG, three 8-bit bands) or "tiff" (as many float bands as `bands` names)
    format: String,
    /// the bands' names in the order the service gives them: red, green, blue for an orthophoto;
    /// nir, red, green for a colour-infrared image (near infrared shown as red)
    bands: Vec<String>,
    /// ground metres per pixel asked for (the source's own resolution)
    pixel_m: f64,
    /// largest piece (px a side) asked for at once (the service's limit)
    max_px: usize,
    /// a pixel equal to this is no data (tiff)
    #[serde(default)]
    nodata: Option<f64>,
    /// more no-data (tiff) or pure white/black (rgb) than this share: no coverage here
    max_nodata_share: f64,
    /// bands whose no-data pixels take the value of the nearest pixel with data (tiff): a terrain
    /// model has no ground under buildings and water, which the lidar rasters fill from the nearest
    /// ground cell too (tools/ept_raster.py); an input band is filled before `difference`, the
    /// difference's own band after it. The count filled is in the ledger note.
    #[serde(default)]
    fill_nearest: Vec<String>,
    /// ... only within this distance (m) of a pixel with data: holes under buildings and water
    /// are filled, a service's edge inside the square is not extended
    #[serde(default)]
    fill_max_m: f64,
    /// a land-cover layer: its published legend, decoded to one band "class"
    #[serde(default)]
    legend: Option<Legend>,
    /// where the flight date is read
    #[serde(default)]
    flown: Option<Flown>,
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let rgb = match p.format.as_str() {
        "rgb" => true,
        "tiff" => false,
        f => bail!("{}: format must be rgb or tiff, not {f}", m.id),
    };
    let nb = if rgb { 3 } else { p.bands.len() };
    // (template, first band it fills, bands it holds)
    let requests: Vec<(String, usize, usize)> = if p.urls.is_empty() { vec![(p.url.clone(), 0, nb)] } else { p.urls.iter().enumerate().map(|(i, u)| (u.clone(), i, 1)).collect() };
    if !p.urls.is_empty() && p.urls.len() != p.bands.len() {
        bail!("{}: {} urls for {} bands", m.id, p.urls.len(), p.bands.len());
    }
    let ask = Ask { requests, rgb, bands: p.bands, pixel_m: p.pixel_m, max_px: p.max_px, nodata: p.nodata, max_nodata_share: p.max_nodata_share, fill_nearest: p.fill_nearest, fill_max_m: p.fill_max_m, difference: p.difference, legend: p.legend };
    with_flown(m, proj, window::fetch(m, proj, half, &ask)?, p.flown.as_ref())
}

/// a raster's ledger note with its flight date added, when the manifest says where it is read
pub fn with_flown(m: &Manifest, proj: &Proj, got: Got, f: Option<&Flown>) -> Result<Got> {
    Ok(match (got, f) {
        (Got::Raster(r, hit, note), Some(f)) => Got::Raster(r, hit, format!("{}; {note}", flown::read(m, f, proj)?)),
        (g, _) => g,
    })
}
