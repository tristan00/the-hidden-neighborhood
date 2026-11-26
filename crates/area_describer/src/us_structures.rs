//! FEMA / ORNL USA Structures: every US building over about 40 m2 as a footprint, with its occupancy (single family,
//! multi-family, commercial ...), an outbuilding flag and a height from LiDAR or imagery. Public domain, keyless.
//! The footprints are offered to the build with Overture's: one is added only where no other source has a building
//! (Atlanta audit: a house in the city footprints, NSI and FEMA, missing from OSM and Overture).

use crate::json::{self, Json};
use crate::net;
use crate::overture::Footprint;
use std::path::Path;

const LAYER: &str = "https://services2.arcgis.com/FiaPA4ga0iQKduv3/arcgis/rest/services/USA_Structures_View/FeatureServer/0";

pub fn fetch_cached((s, w, n, e): (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<Footprint>, String> {
    let path = cache_dir.join(format!("fema_structures_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json"));
    let bytes = net::cached(&path, || {
        let mut feats: Vec<String> = Vec::new();
        let mut offset = 0;
        loop {
            let url = format!(
                "{LAYER}/query?where=1%3D1&geometry={w:.6}%2C{s:.6}%2C{e:.6}%2C{n:.6}&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects&outFields=OCC_CLS%2CPRIM_OCC%2CHEIGHT%2COUTBLDG&returnGeometry=true&outSR=4326&resultOffset={offset}&resultRecordCount=1000&f=geojson"
            );
            let body = net::get_retry(&url, 120, 3)?;
            let text = String::from_utf8_lossy(&body).into_owned();
            let j = json::parse(&text)?;
            if let Some(err) = j.get("error") {
                return Err(format!("FEMA USA Structures: {err:?}"));
            }
            let arr = j.get("features").and_then(Json::as_arr).map(|a| a.len()).unwrap_or(0);
            // Keep the page's features text as is: one FeatureCollection is written at the end.
            if let (Some(a), Some(b)) = (text.find("\"features\":["), text.rfind(']')) {
                let inner = &text[a + 12..b];
                if !inner.trim().is_empty() {
                    feats.push(inner.to_string());
                }
            }
            let more = j.get("exceededTransferLimit").or_else(|| j.get("properties").and_then(|p| p.get("exceededTransferLimit")));
            if arr == 0 || !matches!(more, Some(Json::Bool(true))) {
                break;
            }
            offset += arr;
        }
        Ok(format!("{{\"type\":\"FeatureCollection\",\"features\":[{}]}}", feats.join(",")).into_bytes())
    })?;
    let j = json::parse(&String::from_utf8_lossy(&bytes))?;
    let feats = j.get("features").and_then(Json::as_arr).ok_or("FEMA USA Structures: no features")?;
    let mut out = Vec::new();
    for f in feats {
        let Some(ring) = f.get("geometry").and_then(|g| g.get("coordinates")).and_then(Json::as_arr).and_then(|c| c.first()).and_then(Json::as_arr) else { continue };
        let mut ring: Vec<(f64, f64)> = ring.iter().filter_map(|p| Some((p.as_arr()?.get(1)?.as_f64()?, p.as_arr()?.first()?.as_f64()?))).collect();
        if ring.len() >= 2 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() < 3 {
            continue;
        }
        let p = f.get("properties");
        let s = |k: &str| p.and_then(|p| p.get(k)).and_then(Json::as_str).unwrap_or("").to_string();
        let prim = s("PRIM_OCC");
        let outbuilding = !s("OUTBLDG").is_empty();
        let class = if outbuilding {
            "shed"
        } else if prim.starts_with("Single Family") || prim.starts_with("Manufactured") {
            "house"
        } else if prim.starts_with("Multi") {
            "apartments"
        } else {
            "yes"
        };
        out.push(Footprint {
            ring,
            height_m: p.and_then(|p| p.get("HEIGHT")).and_then(Json::as_f64).filter(|h| *h > 0.0),
            class: class.to_string(),
            source: "FEMA USA Structures".into(),
            subtype: s("OCC_CLS").to_lowercase(),
            ..Default::default()
        });
    }
    Ok(out)
}
