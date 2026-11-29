
use crate::build::Projection;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SERVERS: &[&str] = &[
    "https://overpass-api.de/api/interpreter",
    "https://overpass.kumi.systems/api/interpreter",
    "https://overpass.private.coffee/api/interpreter",
];
pub const USER_AGENT: &str = "urban-life-mapgen/0.1";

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

pub fn cache_path_sized(cache_dir: &Path, lat: f64, lon: f64, size: f64) -> PathBuf {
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

pub fn fetch_cached_sized(lat: f64, lon: f64, size: f64, cache_dir: &Path) -> Result<String, String> {
    let path = cache_path_sized(cache_dir, lat, lon, size);
    let bbox = Projection::with_size(lat, lon, size).bbox();
    if let Ok(text) = std::fs::read_to_string(&path) {
        let text = text.trim_start_matches('\u{feff}').to_string();
        if looks_like_overpass_json(&text) {
            if text.contains("converted by mapgen::osmxml") && cache_dir.file_name().is_some_and(|n| n == "cache") {
                let archive = path.with_extension("legacy-osmxml.json");
                let archived = archive.exists() || std::fs::copy(&path, &archive).is_ok();
                match osm_api_map(bbox) {
                    Ok(fresh) => {
                        if archived { cache_response(cache_dir, &path, &fresh); }
                        eprintln!("area_describer: refreshed obsolete OSM XML conversion from source API");
                        return Ok(fresh);
                    }
                    Err(e) => eprintln!("area_describer: OSM conversion refresh: {e}; retaining available legacy observations"),
                }
            }
            return Ok(text);
        }
    }
    if let Some(text) = covering_extract(cache_dir, bbox) {
        return Ok(text);
    }
    download(bbox, &path, cache_dir)
}

fn parse_area_name(name: &str) -> Option<(f64, f64, f64, f64)> {
    let v: Vec<f64> = name.strip_prefix("overpass4_area_")?.strip_suffix(".json")?.split('_').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    (v.len() == 4).then(|| (v[0], v[1], v[2], v[3]))
}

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

fn download(bbox: (f64, f64, f64, f64), path: &Path, cache_dir: &Path) -> Result<String, String> {
    let (text, complete) = download_text(bbox, download_one)?;
    if complete {
        cache_response(cache_dir, path, &text);
    }
    Ok(text)
}

fn cache_response(cache_dir: &Path, path: &Path, text: &str) {
    if let Err(e) = std::fs::create_dir_all(cache_dir).and_then(|_| std::fs::write(path, text)) {
        eprintln!("area_describer: cannot cache {}: {e}; using downloaded data", path.display());
    }
}

fn download_text(bbox: (f64, f64, f64, f64), mut fetch: impl FnMut((f64, f64, f64, f64)) -> Result<String, String>) -> Result<(String, bool), String> {
    let (s, w, n, e) = bbox;
    let metres = (n - s) * 111_195.0;
    let cells = ((metres / 650.0).ceil() as usize).max(1);
    if cells > 1 {
        let (dlat, dlon) = ((n - s) / cells as f64, (e - w) / cells as f64);
        let mut parts = Vec::new();
        for r in 0..cells {
            for c in 0..cells {
                let b = (s + dlat * r as f64, w + dlon * c as f64, s + dlat * (r + 1) as f64, w + dlon * (c + 1) as f64);
                match fetch(b) {
                    Ok(text) => parts.push(text),
                    Err(e) => eprintln!("area_describer: OSM tile {b:?}: {e}; keeping other tiles"),
                }
            }
        }
        return if parts.is_empty() { Err("all OSM tiles failed".into()) } else { Ok((merge_overpass(&parts), parts.len() == cells * cells)) };
    }
    fetch(bbox).map(|text| (text, true))
}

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
                    (false, 0x5c) => esc = true,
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

pub fn query_signage((s, w, n, e): (f64, f64, f64, f64)) -> String {
    let bb = format!("{s:.6},{w:.6},{n:.6},{e:.6}");
    format!("[out:json][timeout:60];(node[\"highway\"~\"^(stop|give_way|traffic_signals|crossing|street_lamp)$\"]({bb});node[\"traffic_sign\"]({bb});node[\"power\"=\"pole\"]({bb});node[\"emergency\"=\"fire_hydrant\"]({bb}););out;")
}

pub fn fetch_signage_cached(lat: f64, lon: f64, size: f64, cache_dir: &Path) -> Result<String, String> {
    let path = cache_dir.join(format!("signage2_{lat:.4}_{lon:.4}_{}.json", size.round() as u32));
    if let Ok(text) = std::fs::read_to_string(&path) {
        if looks_like_overpass_json(&text) {
            return Ok(text);
        }
    }
    let bbox = Projection::with_size(lat, lon, size).bbox();
    let (s, w, n, e) = bbox;
    let url = format!("https://api.openstreetmap.org/api/0.6/map?bbox={w:.6},{s:.6},{e:.6},{n:.6}");
    let text = match crate::net::get(&url, 45).and_then(|b| crate::osmxml::to_poi_json(&String::from_utf8_lossy(&b))) {
        Ok(text) => text,
        Err(error) => {
            eprintln!("area_describer: OSM fixture map query: {error}");
            overpass(&query_signage(bbox))?
        }
    };
    cache_response(cache_dir, &path, &text);
    Ok(text)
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
    match osm_api_map(bbox) {
        Ok(text) => return Ok(text),
        Err(e) => errors.push(format!("OSM API fallback: {e}")),
    }
    Err(format!("all OSM sources failed ({})", errors.join("; ")))
}

fn osm_api_map((s, w, n, e): (f64, f64, f64, f64)) -> Result<String, String> {
    let url = format!("https://api.openstreetmap.org/api/0.6/map?bbox={w:.6},{s:.6},{e:.6},{n:.6}");
    let bytes = crate::net::get(&url, 45)?;
    crate::osmxml::to_overpass_json(&String::from_utf8_lossy(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_tile_keeps_successes_and_attempts_remaining_tiles() {
        let mut calls = 0;
        let (text, complete) = download_text((51.0, 0.0, 51.0072, 0.01), |_| {
            calls += 1;
            if calls == 2 {
                Err("timeout".into())
            } else {
                Ok(format!(r#"{{"elements":[{{"type":"node","id":{calls},"lat":51.0,"lon":0.0,"tags":{{"natural":"tree"}}}}]}}"#))
            }
        }).unwrap();
        assert_eq!(calls, 4);
        assert!(!complete);
        assert_eq!(crate::osm::parse(&text).unwrap().nodes.iter().map(|n| n.id).collect::<Vec<_>>(), vec![1, 3, 4]);
    }

    #[test]
    fn all_failed_tiles_do_not_become_a_successful_empty_download() {
        assert!(download_text((51.0, 0.0, 51.0072, 0.01), |_| Err("timeout".into())).is_err());
    }
}
