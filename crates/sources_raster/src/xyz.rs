use crate::flown::Flown;
use sources_core::Got;
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::Proj;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    url: String,
    zoom: u32,
    tile_px: u32,
    bands: Vec<String>,
    max_tiles: usize,
    #[serde(default)]
    flown: Option<Flown>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let cache = net::cache_root().join(&m.id);
    let z = p.zoom;
    let get = |x: u32, y: u32| -> Result<Option<image::RgbImage>> {
        let url = p.url.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string());
        let rq = net::Req { headers: p.headers.clone(), named: true, ..Default::default() };
        let (b, _) = net::cached_bytes(&cache.join(format!("{z}_{x}_{y}")), || Ok(net::get_req(&url, &rq)?.unwrap_or_default()))?;
        if b.is_empty() {
            return Ok(None);
        }
        Ok(Some(image::load_from_memory(&b).with_context(|| format!("{url} is not an image: {}", net::excerpt(&b)))?.to_rgb8()))
    };
    let got = super::tiles::mosaic(m, &p.bands, p.tile_px, p.max_tiles, proj, proj.bbox(half), z, get, format!("zoom {z}"))?;
    super::wms::with_flown(m, proj, got, p.flown.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_xyz_manifests_parse_params() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let ms = sources_core::manifest::load_all(&root.join("sources")).unwrap();
        for m in ms.into_iter().filter(|m| m.adapter == "xyz") {
            let p: Params = serde_json::from_value(m.params.clone()).unwrap_or_else(|e| panic!("{} params: {e}", m.id));
            assert!(!p.url.is_empty(), "{}: empty url", m.id);
        }
    }
}
