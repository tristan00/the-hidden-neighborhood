//! Lidar published as tiles of cloud-optimised point clouds (COPC), found through a feature index
//! of tile footprints (a WFS answering GeoJSON). Only the part of each tile over the square is read,
//! by range requests, and rasterized by the same runner script as the point tiles (`ept`).

use super::ept::{box_in, rasterize, Grid};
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
    /// GetFeature url answering GeoJSON tile footprints over a lon/lat box: {s} {w} {n} {e}
    index: String,
    /// property of a footprint holding its tile's COPC url
    url_field: String,
    /// property ordering editions of the same tile: the greatest is read
    edition_field: String,
    /// the points' coordinate system (an EPSG code or WKT)
    crs: String,
    cell: f64,
    fill: f64,
    ground: Vec<u8>,
    noise: Vec<u8>,
    above: f64,
    low_min: f64,
    mid: [f64; 2],
    #[serde(default)]
    profile: Vec<f64>,
    /// classification codes of vegetation returns (ASPRS LAS 1.4: 3, 4, 5 low, medium, high vegetation)
    #[serde(default)]
    vegetation: Vec<u8>,
    /// a provider's own or synthetic classes read as standard ones: [from, to] (SRC9)
    #[serde(default)]
    remap: Vec<[u8; 2]>,
    script: String,
    python: String,
    packages: Vec<(String, String)>,
    bands: Vec<String>,
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (s, w, n, e) = proj.bbox(half + crate::buffer_m()?);
    let cache = net::cache_root().join(&m.id);
    let q = p.index.replace("{s}", &s.to_string()).replace("{w}", &w.to_string()).replace("{n}", &n.to_string()).replace("{e}", &e.to_string());
    let (j, _) = net::cached_json_index(&cache.join(format!("index_{}.json", net::hash8(&q))), || net::get_json(&q))?;
    // tile file name -> (edition, url): the newest edition of each tile
    let mut tiles: BTreeMap<String, (String, String)> = BTreeMap::new();
    for f in j["features"].as_array().context("tile index answered without features")? {
        let Some(url) = f["properties"][p.url_field.as_str()].as_str() else { continue };
        let ed = f["properties"][p.edition_field.as_str()].as_str().unwrap_or("").to_string();
        let file = url.rsplit('/').next().unwrap_or(url).to_string();
        if tiles.get(&file).is_none_or(|(e0, _)| ed > *e0) {
            tiles.insert(file, (ed, url.to_string()));
        }
    }
    if tiles.is_empty() {
        return Ok(Got::Nothing("no lidar tile in the index covers the place".into()));
    }
    let g = Grid {
        cell: p.cell,
        fill: p.fill,
        ground: &p.ground,
        noise: &p.noise,
        above: p.above,
        low_min: p.low_min,
        mid: p.mid,
        profile: &p.profile,
        vegetation: &p.vegetation,
        remap: &p.remap,
        script: &p.script,
        python: &p.python,
        packages: &p.packages,
        bands: &p.bands,
        proj_dir: None,
    };
    let b = box_in(&g, &p.crs, (s, w, n, e), &cache)?;
    // whole tiles are downloaded once: reading a box by range requests takes thousands of requests,
    // which national servers refuse (HTTP 429)
    let mut lines = vec![];
    let mut all_hit = true;
    for (file, (_, url)) in &tiles {
        let path = cache.join("tiles").join(file);
        all_hit &= net::download(url, &path)?;
        lines.push(format!("copc\t{}\t{} {} {} {}", path.display(), b[0], b[1], b[2], b[3]));
    }
    let (r, hit, cloud) = rasterize(m, &g, proj, (s, w, n, e), &lines, Some(p.crs.clone()), &cache)?;
    let editions: Vec<&str> = tiles.values().map(|(e, _)| e.as_str()).collect();
    Ok(Got::Raster(r, hit && all_hit, super::ept::with_cloud(format!("{} tiles ({})", tiles.len(), editions.join(", ")), &cloud)))
}
