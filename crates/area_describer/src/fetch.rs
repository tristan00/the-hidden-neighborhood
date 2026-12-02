use crate::{build::Projection, net};
use std::path::Path;

const SERVERS: &[&str] = &["https://maps.mail.ru/osm/tools/overpass/api/interpreter", "https://overpass.private.coffee/api/interpreter"];

fn query((s, w, n, e): (f64, f64, f64, f64)) -> String {
    let bb = format!("{s:.6},{w:.6},{n:.6},{e:.6}");
    format!("[out:json][timeout:90];(node({bb})(if:count_tags()>0);way({bb});relation[\"type\"~\"^(multipolygon|building)$\"]({bb}););out geom;")
}

fn readable(text: &str) -> bool {
    text.trim_start().starts_with('{') && text.contains("\"elements\"")
}

pub fn fetch_cached(lat: f64, lon: f64, size: f64, cache_dir: &Path) -> Result<String, String> {
    let path = cache_dir.join(format!("osm_{lat:.4}_{lon:.4}_{}.json", size.round() as u32));
    if let Ok(text) = std::fs::read_to_string(&path) {
        if readable(&text) {
            return Ok(text);
        }
    }
    let text = download(Projection::with_size(lat, lon, size).bbox())?;
    if let Err(e) = std::fs::create_dir_all(cache_dir).and_then(|_| std::fs::write(&path, &text)) {
        eprintln!("area_describer: cannot cache {}: {e}; using downloaded data", path.display());
    }
    Ok(text)
}

fn download(bbox: (f64, f64, f64, f64)) -> Result<String, String> {
    let data = format!("data={}", query(bbox));
    let mut errors = Vec::new();
    for server in SERVERS {
        match net::get_with(&["--compressed", "-m", "100", "--data-urlencode", &data], server) {
            Ok(body) => {
                let text = String::from_utf8_lossy(&body).into_owned();
                if readable(&text) {
                    return Ok(text);
                }
                errors.push(format!("{server}: no elements in the answer"));
            }
            Err(e) => errors.push(e),
        }
    }
    let (s, w, n, e) = bbox;
    let url = format!("https://api.openstreetmap.org/api/0.6/map?bbox={w:.6},{s:.6},{e:.6},{n:.6}");
    net::get(&url, 45).and_then(|b| crate::osmxml::to_overpass_json(&String::from_utf8_lossy(&b))).map_err(|e| format!("{}; {e}", errors.join("; ")))
}
