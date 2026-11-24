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
pub const USER_AGENT: &str = "urban-life-mapgen/0.1";

/// The Overpass QL query for the ~600 m square around a place.
pub fn query(lat: f64, lon: f64) -> String {
    query_sized(lat, lon, crate::SIZE_M)
}

/// As [`query`] for a square of `size` metres a side.
pub fn query_sized(lat: f64, lon: f64, size: f64) -> String {
    query_bbox(Projection::with_size(lat, lon, size).bbox())
}

/// The Overpass QL query for a bounding box (south, west, north, east) in degrees.
pub fn query_bbox((s, w, n, e): (f64, f64, f64, f64)) -> String {
    let bb = format!("{s:.6},{w:.6},{n:.6},{e:.6}");
    format!(
        "[out:json][timeout:90];(way[\"building\"]({bb});way[\"highway\"]({bb});way[\"railway\"]({bb});\
way[\"natural\"=\"water\"]({bb});way[\"waterway\"]({bb});way[\"leisure\"]({bb});\
way[\"landuse\"~\"grass|recreation_ground|village_green|meadow|cemetery|forest|allotments|orchard|vineyard|farmland|plant_nursery\"]({bb});\
way[\"natural\"~\"^(wood|scrub|grassland|heath)$\"]({bb});\
way[\"landuse\"~\"^(residential|industrial|commercial|retail|railway)$\"]({bb});\
relation[\"landuse\"~\"orchard|vineyard|farmland|forest|residential|industrial|commercial|retail\"]({bb});\
relation[\"natural\"~\"^(wood|scrub)$\"]({bb});\
way[\"amenity\"=\"parking\"]({bb});relation[\"amenity\"=\"parking\"]({bb});\
way[\"barrier\"~\"^(fence|wall|hedge|retaining_wall|city_wall|guard_rail)$\"]({bb});\
node[\"natural\"=\"tree\"]({bb});way[\"natural\"=\"tree_row\"]({bb});\
relation[\"building\"]({bb});relation[\"natural\"=\"water\"]({bb});\
relation[\"leisure\"~\"park|garden|common\"]({bb}););out geom;"
    )
}

/// Cache file for a place (coordinates rounded to ~11 m so near-identical requests share it).
pub fn cache_path(cache_dir: &Path, lat: f64, lon: f64) -> PathBuf {
    cache_path_sized(cache_dir, lat, lon, crate::SIZE_M)
}

/// As [`cache_path`] for a square of `size` metres a side (the file name ends in the size).
pub fn cache_path_sized(cache_dir: &Path, lat: f64, lon: f64, size: f64) -> PathBuf {
    // `overpass4_`: the answer carries relation members (`out geom`; `out geom tags` drops them, so every multipolygon
    // forest, park and building came without an outline: Duesseldorf audit) and land use (2026-11). Answers cached
    // before lack them, so the live cache fetches again. A frozen extract elsewhere (test fixtures, bundled places)
    // keeps its older file.
    let name = |v: &str| cache_dir.join(format!("{v}_{lat:.4}_{lon:.4}_{}.json", size.round() as u32));
    let v4 = name("overpass4");
    let live = cache_dir.file_name().is_some_and(|n| n == "cache");
    if !v4.exists() && !live {
        if let Some(old) = ["overpass3", "overpass"].iter().map(|v| name(v)).find(|p| p.exists()) {
            return old;
        }
    }
    v4
}

fn looks_like_overpass_json(s: &str) -> bool {
    s.trim_start().starts_with('{') && s.contains("\"elements\"")
}

/// Return the Overpass JSON for a place, from cache or the network (then cached).
pub fn fetch_cached(lat: f64, lon: f64, cache_dir: &Path) -> Result<String, String> {
    fetch_cached_sized(lat, lon, crate::SIZE_M, cache_dir)
}

/// As [`fetch_cached`] for a square of `size` metres a side. Order: the exact cache file, then any saved
/// area extract ([`area_cache_path`]) that covers the square, then the network.
pub fn fetch_cached_sized(lat: f64, lon: f64, size: f64, cache_dir: &Path) -> Result<String, String> {
    let path = cache_path_sized(cache_dir, lat, lon, size);
    if let Ok(text) = std::fs::read_to_string(&path) {
        if looks_like_overpass_json(&text) {
            return Ok(text);
        }
    }
    let bbox = Projection::with_size(lat, lon, size).bbox();
    if let Some(text) = covering_extract(cache_dir, bbox) {
        return Ok(text);
    }
    download(bbox, &path, cache_dir)
}

/// Cache file of an extract for a whole area (south, west, north, east): the menu's city view saves one
/// so that any box inside it can be built later without the network.
pub fn area_cache_path(cache_dir: &Path, (s, w, n, e): (f64, f64, f64, f64)) -> PathBuf {
    cache_dir.join(format!("overpass4_area_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json"))
}

/// The bounding box in an `overpass4_area_S_W_N_E.json` file name.
fn parse_area_name(name: &str) -> Option<(f64, f64, f64, f64)> {
    let v: Vec<f64> = name.strip_prefix("overpass4_area_")?.strip_suffix(".json")?.split('_').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    (v.len() == 4).then(|| (v[0], v[1], v[2], v[3]))
}

/// A saved area extract in `cache_dir` that contains `bbox` (to within a metre), if any.
pub fn covering_extract(cache_dir: &Path, bbox: (f64, f64, f64, f64)) -> Option<String> {
    const SLACK: f64 = 1e-5;
    let mut names: Vec<_> = std::fs::read_dir(cache_dir).ok()?.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    for name in names {
        let Some((s, w, n, e)) = parse_area_name(&name) else { continue };
        if s <= bbox.0 + SLACK && w <= bbox.1 + SLACK && n >= bbox.2 - SLACK && e >= bbox.3 - SLACK {
            if let Ok(text) = std::fs::read_to_string(cache_dir.join(&name)) {
                if looks_like_overpass_json(&text) {
                    return Some(text);
                }
            }
        }
    }
    None
}

/// Download (and save) the extract for a whole area, or read it if it is already saved.
pub fn fetch_area(bbox: (f64, f64, f64, f64), cache_dir: &Path) -> Result<String, String> {
    let path = area_cache_path(cache_dir, bbox);
    if let Ok(text) = std::fs::read_to_string(&path) {
        if looks_like_overpass_json(&text) {
            return Ok(text);
        }
    }
    download(bbox, &path, cache_dir)
}

/// Ask Overpass (three servers, then the OSM API) for `bbox` and save the answer at `path`.
fn download(bbox: (f64, f64, f64, f64), path: &Path, cache_dir: &Path) -> Result<String, String> {
    let text = download_text(bbox)?;
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    std::fs::write(path, &text).map_err(|e| e.to_string())?;
    Ok(text)
}

/// The Overpass answer for `bbox`. A box much larger than the usual 800 m is asked for in pieces of
/// about 600 m (the public servers time out on one big query) and the pieces are merged.
fn download_text(bbox: (f64, f64, f64, f64)) -> Result<String, String> {
    let (s, w, n, e) = bbox;
    let metres = (n - s) * 111_195.0;
    let cells = ((metres / 650.0).ceil() as usize).max(1);
    if cells > 1 {
        let (dlat, dlon) = ((n - s) / cells as f64, (e - w) / cells as f64);
        let mut parts = Vec::new();
        for r in 0..cells {
            for c in 0..cells {
                let b = (s + dlat * r as f64, w + dlon * c as f64, s + dlat * (r + 1) as f64, w + dlon * (c + 1) as f64);
                parts.push(download_one(b)?);
            }
        }
        return Ok(merge_overpass(&parts));
    }
    download_one(bbox)
}

/// Join several Overpass JSON answers into one, keeping each element (by type and id) once.
pub fn merge_overpass(parts: &[String]) -> String {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for text in parts {
        let Some(at) = text.find("\"elements\"") else { continue };
        let Some(open) = text[at..].find('[').map(|i| at + i) else { continue };
        let bytes = text.as_bytes();
        let (mut depth, mut in_str, mut esc, mut start) = (0i32, false, false, 0usize);
        for (i, &b) in bytes.iter().enumerate().skip(open + 1) {
            if in_str {
                match (esc, b) {
                    (true, _) => esc = false,
                    (false, 0x5c) => esc = true, // backslash
                    (false, b'"') => in_str = false,
                    _ => {}
                }
                continue;
            }
            match b {
                b'"' => in_str = true,
                b'{' => {
                    if depth == 0 {
                        start = i;
                    }
                    depth += 1;
                }
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        let el = &text[start..=i];
                        // identity: everything up to the end of the "id" value
                        let key = el.find("\"id\"").map_or(el, |k| &el[..el[k..].find(',').map_or(el.len(), |c| k + c)]);
                        if seen.insert(key.to_string()) {
                            out.push(el.to_string());
                        }
                    }
                }
                b']' if depth == 0 => break,
                _ => {}
            }
        }
    }
    format!("{{\"version\":0.6,\"generator\":\"merged Overpass answers\",\"elements\":[{}]}}", out.join(","))
}

/// Run any Overpass QL query against the public servers in turn; the answer if one gives valid JSON.
pub fn overpass(q: &str) -> Result<String, String> {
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
            return Ok(text);
        }
        errors.push(format!("{server}: {}", out.status));
    }
    Err(errors.join("; "))
}

fn download_one(bbox: (f64, f64, f64, f64)) -> Result<String, String> {
    let q = query_bbox(bbox);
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
            return Ok(text);
        }
        errors.push(format!("{server}: {}", out.status));
    }
    // Fallback: the OSM API map call (small bbox), converted to the same JSON shape.
    let (s, w, n, e) = bbox;
    let url = format!("https://api.openstreetmap.org/api/0.6/map?bbox={w:.6},{s:.6},{e:.6},{n:.6}");
    let out = Command::new("curl")
        .args(["-s", "-f", "-m", "120", "-A", USER_AGENT])
        .arg(&url)
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if out.status.success() {
        if let Ok(text) = crate::osmxml::to_overpass_json(&String::from_utf8_lossy(&out.stdout)) {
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
    fn a_saved_area_serves_any_box_inside_it() {
        let dir = std::env::temp_dir().join("mapgen-area-test");
        std::fs::create_dir_all(&dir).unwrap();
        let big = Projection::with_size(10.0, 20.0, 800.0).bbox();
        std::fs::write(area_cache_path(&dir, big), "{\"elements\":[1]}").unwrap();
        // a 200 m box 100 m north-east of the centre is inside; one 600 m away is not
        assert_eq!(fetch_cached_sized(10.0009, 20.0009, 200.0, &dir).unwrap(), "{\"elements\":[1]}");
        assert!(covering_extract(&dir, Projection::with_size(10.0054, 20.0, 200.0).bbox()).is_none());
        let name = area_cache_path(&dir, big).file_name().unwrap().to_string_lossy().into_owned();
        let back = parse_area_name(&name).unwrap();
        assert!((back.0 - big.0).abs() < 1e-5 && (back.3 - big.3).abs() < 1e-5);
    }

    #[test]
    fn merging_keeps_each_element_once() {
        let a = r#"{"elements":[{"type":"way","id":1,"tags":{"name":"a,]}\"x"}},{"type":"node","id":2,"lat":1}]}"#.to_string();
        let b = r#"{"elements":[{"type":"way","id":1,"tags":{"name":"a,]}\"x"}},{"type":"way","id":3}]}"#.to_string();
        let m = merge_overpass(&[a, b]);
        assert_eq!(m.matches("\"type\"").count(), 3, "{m}");
        assert!(crate::json::parse(&m).is_ok());
    }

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
        assert!(q.ends_with("out geom;") && q.contains("43.667"));
    }
}
