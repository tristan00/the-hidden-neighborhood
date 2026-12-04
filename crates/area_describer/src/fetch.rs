use crate::build::Projection;
use crate::net::HttpClient;

const SERVERS: &[&str] = &["https://maps.mail.ru/osm/tools/overpass/api/interpreter", "https://overpass.private.coffee/api/interpreter"];

fn query((s, w, n, e): (f64, f64, f64, f64)) -> String {
    let bb = format!("{s:.6},{w:.6},{n:.6},{e:.6}");
    format!("[out:json][timeout:90];(node({bb})(if:count_tags()>0);way({bb});relation[\"type\"~\"^(multipolygon|building)$\"]({bb}););out geom;")
}

fn readable(text: &str) -> bool {
    text.trim_start().starts_with('{') && text.contains("\"elements\"") && !crate::net::has_json_remark(text.as_bytes())
}

pub fn fetch(http: &HttpClient, lat: f64, lon: f64, size: f64) -> Result<String, String> {
    download(http, Projection::with_size(lat, lon, size).bbox())
}

fn download(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<String, String> {
    let q = query(bbox);
    let mut errors = Vec::new();
    for server in SERVERS {
        match http.post_form(server, &[("data", &q)], 100) {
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
    http.get(&url, 45).and_then(|b| crate::osmxml::to_overpass_json(&String::from_utf8_lossy(&b))).map_err(|e| format!("{}; {e}", errors.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_rejects_trailing_overpass_remark_and_allows_tag_remark() {
        let pad = " ".repeat(1024);
        let bad = format!("{{\"elements\":[{pad}],\"remark\":\"runtime error: Query timed out\"}}");
        assert!(!readable(&bad));
        let ok = "{\"elements\":[{\"type\":\"node\",\"id\":1,\"tags\":{\"remark\":\"ok\"}}]}";
        assert!(readable(ok));
    }
}
