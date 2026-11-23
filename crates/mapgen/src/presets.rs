//! Preset places. Their extracts (the raw Overpass answer for the bundled square, and its businesses) live in the
//! data folder (`<data_dir>/presets/<name>.json` and `presets/pois/<name>.json`, see [`crate::data_dir`]), never in
//! the repository: the first load fetches and saves them, later loads work offline. See `docs/maps/PROVENANCE.md`.

use crate::{brands, build::Projection, fetch, MapgenError, BUNDLED_SIZE_M};
use std::path::PathBuf;

pub struct Preset {
    /// Stable name, also the `MapData::name` and the data file stem.
    pub name: &'static str,
    pub title: &'static str,
    pub lat: f64,
    pub lon: f64,
}

pub const PRESETS: &[Preset] = &[
    Preset { name: "toronto-annex", title: "The Annex, Toronto", lat: 43.6700, lon: -79.4000 },
    Preset { name: "london-hackney", title: "Hackney, London", lat: 51.5450, lon: -0.0553 },
    Preset { name: "melbourne-fitzroy", title: "Fitzroy, Melbourne", lat: -37.7985, lon: 144.9780 },
    Preset { name: "newyork-parkslope", title: "Park Slope, New York", lat: 40.6710, lon: -73.9780 },
    Preset { name: "berlin-prenzlauerberg", title: "Prenzlauer Berg, Berlin", lat: 52.5400, lon: 13.4150 },
    Preset { name: "amsterdam-jordaan", title: "Jordaan, Amsterdam", lat: 52.3750, lon: 4.8830 },
];

pub fn find(name: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.name == name)
}

pub fn osm_path(p: &Preset) -> PathBuf {
    crate::data_dir().join("presets").join(format!("{}.json", p.name))
}

pub fn pois_path(p: &Preset) -> PathBuf {
    crate::data_dir().join("presets").join("pois").join(format!("{}.json", p.name))
}

/// The preset's Overpass extract ([`BUNDLED_SIZE_M`] square): from the data folder, else fetched and saved there.
pub fn osm_json(p: &Preset) -> Result<String, MapgenError> {
    let path = osm_path(p);
    if let Ok(t) = std::fs::read_to_string(&path) {
        return Ok(t);
    }
    let dir = crate::cache_dir();
    let t = fetch::fetch_cached_sized(p.lat, p.lon, BUNDLED_SIZE_M, &dir).map_err(MapgenError::Fetch)?;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, &t);
    Ok(t)
}

/// The preset's businesses: from the data folder, else fetched and saved there; `None` when that fails.
pub fn pois_json(p: &Preset) -> Option<String> {
    let path = pois_path(p);
    if let Ok(t) = std::fs::read_to_string(&path) {
        return Some(t);
    }
    let bbox = Projection::with_size(p.lat, p.lon, BUNDLED_SIZE_M).bbox();
    let t = brands::fetch_pois_cached(bbox, &crate::cache_dir()).map_err(|e| eprintln!("mapgen: {}: no businesses ({e})", p.name)).ok()?;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&path, &t);
    Some(t)
}
