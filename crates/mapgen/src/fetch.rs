//! Overpass fetch with a disk cache. HTTP is done by the system `curl` binary so the crate
//! stays dependency-free. One request per place: a cached file is always reused.

use crate::build::Projection;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SERVERS: &[&str] = &[
    "https://overpass-api.de/api/interpreter",
    "https://overpass.kumi.systems/api/interpreter",
    "https://overpass.private.coffee/api/interpreter",
];
pub const USER_AGENT: &str = "pest-heist-mapgen/0.1";

/// The Overpass QL query for the ~600 m square around a place.
pub fn query(lat: f64, lon: f64) -> String {
    query_sized(lat, lon, crate::SIZE_M)
}

/// As [`query`] for a square of `size` metres a side.
pub fn query_sized(lat: f64, lon: f64, size: f64) -> String {
    let (s, w, n, e) = Projection::with_size(lat, lon, size).bbox();
    let bb = format!("{s:.6},{w:.6},{n:.6},{e:.6}");
    format!(
        "[out:json][timeout:90];(way[\"building\"]({bb});way[\"highway\"]({bb});way[\"railway\"]({bb});\
way[\"natural\"=\"water\"]({bb});way[\"waterway\"]({bb});way[\"leisure\"]({bb});\
way[\"landuse\"~\"grass|recreation_ground|village_green|meadow|cemetery|forest\"]({bb});\
relation[\"building\"]({bb});relation[\"natural\"=\"water\"]({bb});\
relation[\"leisure\"~\"park|garden|common\"]({bb}););out geom tags;"
    )
}

/// Cache file for a place (coordinates rounded to ~11 m so near-identical requests share it).
pub fn cache_path(cache_dir: &Path, lat: f64, lon: f64) -> PathBuf {
    cache_path_sized(cache_dir, lat, lon, crate::SIZE_M)
}

/// As [`cache_path`] for a square of `size` metres a side (the file name ends in the size).
pub fn cache_path_sized(cache_dir: &Path, lat: f64, lon: f64, size: f64) -> PathBuf {
    cache_dir.join(format!("overpass_{lat:.4}_{lon:.4}_{}.json", size.round() as u32))
}

fn looks_like_overpass_json(s: &str) -> bool {
    s.trim_start().starts_with('{') && s.contains("\"elements\"")
}

/// Return the Overpass JSON for a place, from cache or the network (then cached).
pub fn fetch_cached(lat: f64, lon: f64, cache_dir: &Path) -> Result<String, String> {
    fetch_cached_sized(lat, lon, crate::SIZE_M, cache_dir)
}

/// As [`fetch_cached`] for a square of `size` metres a side.
pub fn fetch_cached_sized(lat: f64, lon: f64, size: f64, cache_dir: &Path) -> Result<String, String> {
    let path = cache_path_sized(cache_dir, lat, lon, size);
    if let Ok(text) = std::fs::read_to_string(&path) {
        if looks_like_overpass_json(&text) {
            return Ok(text);
        }
    }
    let q = query_sized(lat, lon, size);
    let mut errors = Vec::new();
    for server in SERVERS {
        let out = Command::new("curl")
            .args(["-s", "-f", "--connect-timeout", "8", "-m", "100", "-A", USER_AGENT, "--data-urlencode"])
            .arg(format!("data={q}"))
            .arg(server)
            .output()
            .map_err(|e| format!("cannot run curl: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if out.status.success() && looks_like_overpass_json(&text) {
            std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
            std::fs::write(&path, &text).map_err(|e| e.to_string())?;
            return Ok(text);
        }
        errors.push(format!("{server}: {}", out.status));
    }
    // Fallback: the OSM API map call (small bbox), converted to the same JSON shape.
    let (s, w, n, e) = Projection::with_size(lat, lon, size).bbox();
    let url = format!("https://api.openstreetmap.org/api/0.6/map?bbox={w:.6},{s:.6},{e:.6},{n:.6}");
    let out = Command::new("curl")
        .args(["-s", "-f", "-m", "120", "-A", USER_AGENT])
        .arg(&url)
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if out.status.success() {
        if let Ok(text) = crate::osmxml::to_overpass_json(&String::from_utf8_lossy(&out.stdout)) {
            std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
            std::fs::write(&path, &text).map_err(|e| e.to_string())?;
            return Ok(text);
        }
    }
    errors.push(format!("OSM API fallback: {}", out.status));
    Err(format!("all OSM sources failed ({})", errors.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_hit_needs_no_network() {
        let dir = std::env::temp_dir().join("mapgen-cache-test");
        std::fs::create_dir_all(&dir).unwrap();
        let p = cache_path(&dir, 1.23456, 2.34567);
        std::fs::write(&p, "{\"elements\":[]}").unwrap();
        assert_eq!(fetch_cached(1.23456, 2.34567, &dir).unwrap(), "{\"elements\":[]}");
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn query_mentions_bbox_and_geom() {
        let q = query(43.67, -79.4);
        assert!(q.contains("out geom tags") && q.contains("43.667"));
    }
}
