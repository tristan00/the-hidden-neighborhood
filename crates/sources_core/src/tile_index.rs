//! Tiles found through an index of their footprints answering GeoJSON over a lon/lat box (OGC API
//! Features, STAC, WFS, ArcGIS): the newest edition of each tile over the place, with the url to
//! fetch it and the zip member to read. Lidar tiles (sources_points las_tiles) and zipped image
//! tiles (sources_raster ecw) are found this way.

use crate::net;
use crate::template::fill;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;

/// the lon/lat box of a GeoJSON geometry
fn geom_box(g: &Value) -> Option<[f64; 4]> {
    fn walk(v: &Value, b: &mut [f64; 4]) {
        match v.as_array() {
            Some(a) if a.len() >= 2 && a[0].is_number() => {
                let (x, y) = (a[0].as_f64().unwrap_or(f64::NAN), a[1].as_f64().unwrap_or(f64::NAN));
                *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
            Some(a) => a.iter().for_each(|c| walk(c, b)),
            None => {}
        }
    }
    let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    walk(&g["coordinates"], &mut b);
    b[0].is_finite().then_some(b)
}

fn greater(a: &str, b: &str) -> bool {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x > y,
        _ => a > b,
    }
}

/// one tile to read: its url, the zip member (empty: all), the edition it comes from
pub struct Tile {
    pub url: String,
    pub member: String,
    pub edition: String,
}

#[allow(clippy::too_many_arguments)]
pub fn from_features(cache: &std::path::Path, url: &str, max_pages: usize, key: &str, edition: &str, href: &Option<String>, asset_suffix: &Option<String>, member: &Option<String>, (s, w, n, e): (f64, f64, f64, f64)) -> Result<BTreeMap<String, Tile>> {
    let bx = |k: &str| -> Option<Value> {
        Some(match k {
            "s" => s.into(),
            "w" => w.into(),
            "n" => n.into(),
            "e" => e.into(),
            _ => return None,
        })
    };
    let mut next = Some(fill(url, &bx)?);
    let mut tiles: BTreeMap<String, Tile> = BTreeMap::new();
    let mut pages = 0;
    while let Some(q) = next.take() {
        if pages == max_pages {
            eprintln!("{url}: the tile index has more than {max_pages} pages over the place; the first {max_pages} are kept");
            break;
        }
        pages += 1;
        let (j, _) = net::cached_json_index(&cache.join(format!("index_{}.json", net::hash8(&q))), || net::get_json_named(&q))?;
        let feats = j["features"].as_array().with_context(|| format!("tile index answered without features: {}", net::excerpt(j.to_string().as_bytes())))?;
        for f in feats {
            // footprints that only touch the place hold none of it
            match geom_box(&f["geometry"]) {
                Some(b) if b[0] < e && b[2] > w && b[1] < n && b[3] > s => {}
                _ => continue,
            }
            let get = |k: &str| -> Option<Value> {
                if k == "id" {
                    return f.get("id").cloned();
                }
                f["properties"].get(k).filter(|v| !v.is_null()).cloned()
            };
            let k = fill(key, &get)?;
            let ed = fill(edition, &get)?;
            if tiles.get(&k).is_some_and(|t| !greater(&ed, &t.edition)) {
                continue;
            }
            let url = match (href, asset_suffix) {
                (Some(h), None) => fill(h, &get)?,
                (None, Some(sfx)) => {
                    let assets = f["assets"].as_object().context("index item has no assets")?;
                    let Some(h) = assets.values().filter_map(|a| a["href"].as_str()).find(|h| h.ends_with(sfx.as_str())) else { continue };
                    h.to_string()
                }
                _ => bail!("the tile index names one of href and asset_suffix"),
            };
            let member = member.as_ref().map(|m| fill(m, &get)).transpose()?.unwrap_or_default();
            tiles.insert(k, Tile { url, member, edition: ed });
        }
        if !feats.is_empty() {
            next = j["links"].as_array().and_then(|ls| ls.iter().find(|l| l["rel"] == "next")).and_then(|l| l["href"].as_str()).map(str::to_string);
        }
    }
    Ok(tiles)
}
