//! Street furniture a city records: street lights and fire hydrants from keyless municipal ArcGIS point layers.
//! Where a layer covers the place, its points stand in for the generated ones of that kind (the generator only
//! guesses spacing; the city knows where each one is).

use crate::json::{self, Json};
use crate::net;
use crate::osm::LatLon;
use crate::scene::PropKind;
use std::path::Path;

pub struct PointLayer {
    pub id: &'static str,
    pub title: &'static str,
    /// (south, west, north, east) the city covers.
    pub covers: (f64, f64, f64, f64),
    /// FeatureServer or MapServer layer URL (without `/query`), or an Opendatasoft dataset URL (without `/records`).
    pub url: &'static str,
    pub kind: PropKind,
    /// An Opendatasoft dataset (Explore API v2.1) with its point field, instead of an ArcGIS layer.
    pub ods_point_field: Option<&'static str>,
}

pub const LAYERS: &[PointLayer] = &[
    PointLayer {
        id: "fresno_lights",
        title: "City of Fresno street lights",
        covers: (36.65, -119.95, 36.92, -119.64),
        url: "https://services2.arcgis.com/WkBUojyNPhsWOk1W/arcgis/rest/services/DPW_STREETLIGHTS_5G/FeatureServer/19",
        kind: PropKind::Streetlamp,
        ods_point_field: None,
    },
    PointLayer {
        id: "bordeaux_lights",
        title: "Bordeaux Metropole street lights",
        covers: (44.70, -0.80, 45.00, -0.40),
        url: "https://opendata.bordeaux-metropole.fr/api/explore/v2.1/catalog/datasets/bor_ptlum",
        kind: PropKind::Streetlamp,
        ods_point_field: Some("geometrie"),
    },
    PointLayer {
        id: "fresno_hydrants",
        title: "City of Fresno fire hydrants",
        covers: (36.65, -119.95, 36.92, -119.64),
        url: "https://services2.arcgis.com/WkBUojyNPhsWOk1W/arcgis/rest/services/Fire_Hydrants_by_Zone/FeatureServer/18",
        kind: PropKind::Hydrant,
        ods_point_field: None,
    },
];

pub fn layers_for(lat: f64, lon: f64) -> Vec<&'static PointLayer> {
    LAYERS.iter().filter(|l| (l.covers.0..=l.covers.2).contains(&lat) && (l.covers.1..=l.covers.3).contains(&lon)).collect()
}

/// The layer's points inside `bbox` (south, west, north, east). Cached; only geometry is asked for.
pub fn fetch_cached(l: &PointLayer, (s, w, n, e): (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<LatLon>, String> {
    let path = cache_dir.join(format!("points_{}_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json", l.id));
    if let Some(field) = l.ods_point_field {
        return fetch_ods(l, field, (s, w, n, e), &path);
    }
    let url = format!(
        "{}/query?geometry={w},{s},{e},{n}&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects&outFields=OBJECTID&returnGeometry=true&outSR=4326&resultRecordCount=2000&f=geojson",
        l.url
    );
    let bytes = net::cached(&path, || net::get_retry(&url, 60, 2))?;
    let text = String::from_utf8_lossy(&bytes);
    let j = json::parse(&text)?;
    let feats = j.get("features").and_then(Json::as_arr).ok_or_else(|| format!("{}: no features in the answer", l.id))?;
    Ok(feats
        .iter()
        .filter_map(|f| {
            let c = f.get("geometry")?.get("coordinates")?.as_arr()?;
            Some((c.get(1)?.as_f64()?, c.first()?.as_f64()?))
        })
        .collect())
}

/// An Opendatasoft dataset's points in the box: pages of 100, saved as one JSON array of [lat, lon].
fn fetch_ods(l: &PointLayer, field: &str, (s, w, n, e): (f64, f64, f64, f64), path: &Path) -> Result<Vec<LatLon>, String> {
    let bytes = net::cached(path, || {
        let mut pts: Vec<String> = Vec::new();
        let mut offset = 0;
        loop {
            let url = format!("{}/records?limit=100&offset={offset}&where=in_bbox({field},{s},{w},{n},{e})", l.url);
            let body = net::get_retry(&url, 60, 2)?;
            let j = json::parse(&String::from_utf8_lossy(&body))?;
            let rows = j.get("results").and_then(Json::as_arr).ok_or_else(|| format!("{}: no results in the answer", l.id))?;
            for r in rows {
                if let Some(g) = r.get(field) {
                    if let (Some(la), Some(lo)) = (g.get("lat").and_then(Json::as_f64), g.get("lon").and_then(Json::as_f64)) {
                        pts.push(format!("[{la},{lo}]"));
                    }
                }
            }
            offset += rows.len();
            if rows.len() < 100 || offset >= 2000 {
                break;
            }
        }
        Ok(format!("[{}]", pts.join(",")).into_bytes())
    })?;
    let j = json::parse(&String::from_utf8_lossy(&bytes))?;
    Ok(j.as_arr().map_or(Vec::new(), |a| a.iter().filter_map(|p| Some((p.as_arr()?.first()?.as_f64()?, p.as_arr()?.get(1)?.as_f64()?))).collect()))
}
