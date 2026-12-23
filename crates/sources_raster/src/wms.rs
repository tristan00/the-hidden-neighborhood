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
    #[serde(default)]
    url: String,
    #[serde(default)]
    urls: Vec<String>,
    #[serde(default)]
    difference: Option<[String; 3]>,
    format: String,
    bands: Vec<String>,
    pixel_m: f64,
    max_px: usize,
    #[serde(default)]
    nodata: Option<f64>,
    max_nodata_share: f64,
    #[serde(default)]
    fill_nearest: Vec<String>,
    #[serde(default)]
    fill_max_m: f64,
    #[serde(default)]
    legend: Option<Legend>,
    #[serde(default)]
    flown: Option<Flown>,
    #[serde(default)]
    crop_m: Option<f64>,
    #[serde(default)]
    answer_s: Option<u64>,
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    ask(m, proj, half, p, None)
}

pub fn crop(m: &Manifest, proj: &Proj, at: [f64; 2], half_m: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let fine = p.crop_m.with_context(|| format!("{}: no crop_m: the service gives no finer crops", m.id))?;
    let (lat, lon) = proj.inv(geo::Coord { x: at[0], y: at[1] });
    ask(m, &Proj::new(lat, lon), half_m, p, Some(fine))
}

fn ask(m: &Manifest, proj: &Proj, half: f64, p: Params, pixel_m: Option<f64>) -> Result<Got> {
    let rgb = match p.format.as_str() {
        "rgb" => true,
        "tiff" => false,
        f => bail!("{}: format must be rgb or tiff, not {f}", m.id),
    };
    let nb = if rgb { 3 } else { p.bands.len() };
    let requests: Vec<(String, usize, usize)> = if p.urls.is_empty() { vec![(p.url.clone(), 0, nb)] } else { p.urls.iter().enumerate().map(|(i, u)| (u.clone(), i, 1)).collect() };
    if !p.urls.is_empty() && p.urls.len() != p.bands.len() {
        bail!("{}: {} urls for {} bands", m.id, p.urls.len(), p.bands.len());
    }
    let ask = Ask { requests, rgb, bands: p.bands, pixel_m: pixel_m.unwrap_or(p.pixel_m), max_px: p.max_px, nodata: p.nodata, max_nodata_share: p.max_nodata_share, fill_nearest: p.fill_nearest, fill_max_m: p.fill_max_m, difference: p.difference, legend: p.legend };
    with_flown(m, proj, window::fetch_with(m, proj, half, &ask, p.answer_s)?, p.flown.as_ref())
}

pub fn with_flown(m: &Manifest, proj: &Proj, got: Got, f: Option<&Flown>) -> Result<Got> {
    Ok(match (got, f) {
        (Got::Raster(r, hit, note), Some(f)) => Got::Raster(r, hit, format!("{}; {note}", flown::read(m, f, proj)?)),
        (g, _) => g,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_wms_manifests_parse_params() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let ms = sources_core::manifest::load_all(&root.join("sources")).unwrap();
        for m in ms.into_iter().filter(|m| m.adapter == "wms") {
            let p: Params = serde_json::from_value(m.params.clone()).unwrap_or_else(|e| panic!("{} params: {e}", m.id));
            assert!(matches!(p.format.as_str(), "rgb" | "tiff"), "{}: bad format {}", m.id, p.format);
            assert!(!p.url.is_empty() || !p.urls.is_empty(), "{}: empty url/urls", m.id);
        }
    }
}
