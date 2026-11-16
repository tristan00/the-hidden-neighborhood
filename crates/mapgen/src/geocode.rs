//! Place-name search through Nominatim (OpenStreetMap's geocoder), used by the new-run menu.
//!
//! Nominatim's usage policy: at most one request per second, an identifying User-Agent, and
//! cache results. So every answer is cached on disk (a repeated search never touches the network)
//! and live requests are spaced at least [`MIN_INTERVAL`] apart, across runs of the program too
//! (the time of the last request is kept in the cache directory).

use crate::json::{self, Json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const ENDPOINT: &str = "https://nominatim.openstreetmap.org/search";
pub const USER_AGENT: &str = "pest-heist-mapgen/0.1";
pub const MIN_INTERVAL: Duration = Duration::from_millis(1100);

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

/// Lower-case, trimmed, single-spaced: the form searches are cached under.
pub fn normalise(query: &str) -> String {
    query.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

pub fn cache_path(cache_dir: &Path, query: &str) -> PathBuf {
    cache_dir.join(format!("nominatim_{:016x}.json", fnv(&normalise(query))))
}

fn url_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// Parse a Nominatim `format=jsonv2` answer. Rows without usable coordinates are skipped.
pub fn parse_hits(text: &str) -> Result<Vec<Hit>, String> {
    let j = json::parse(text)?;
    let rows = j.as_arr().ok_or("expected a JSON array")?;
    let num = |r: &Json, k: &str| r.get(k).and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
    let mut out = Vec::new();
    for r in rows {
        let (Some(lat), Some(lon)) = (num(r, "lat"), num(r, "lon")) else { continue };
        if !(lat.is_finite() && lon.is_finite() && (-85.0..=85.0).contains(&lat) && (-180.0..=180.0).contains(&lon)) {
            continue;
        }
        let name = r.get("display_name").and_then(|v| v.as_str()).unwrap_or("unnamed place").to_string();
        out.push(Hit { name, lat, lon });
    }
    Ok(out)
}

fn now_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// Block until at least [`MIN_INTERVAL`] has passed since the last live request, then stamp now.
fn wait_for_turn(cache_dir: &Path) {
    let stamp = cache_dir.join("nominatim_last_request");
    if let Some(last) = std::fs::read_to_string(&stamp).ok().and_then(|t| t.trim().parse::<u128>().ok()) {
        let due = last + MIN_INTERVAL.as_millis();
        let now = now_ms();
        if due > now && due - now <= 5_000 {
            std::thread::sleep(Duration::from_millis((due - now) as u64));
        }
    }
    let _ = std::fs::write(&stamp, now_ms().to_string());
}

/// Search for a place by name. Cached answers (including "nothing found") are free.
/// Returns the hits and whether the answer came from the cache.
pub fn search(query: &str, cache_dir: &Path) -> Result<(Vec<Hit>, bool), String> {
    let q = normalise(query);
    if q.len() < 2 {
        return Err("type at least two letters".into());
    }
    let path = cache_path(cache_dir, &q);
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(hits) = parse_hits(&text) {
            return Ok((hits, true));
        }
    }
    std::fs::create_dir_all(cache_dir).map_err(|e| e.to_string())?;
    wait_for_turn(cache_dir);
    let url = format!("{ENDPOINT}?format=jsonv2&limit=6&q={}", url_encode(&q));
    let out = Command::new("curl")
        .args(["-s", "-f", "--connect-timeout", "8", "-m", "20", "-A", USER_AGENT])
        .arg(&url)
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("the place search could not be reached ({}). Presets and lat/lon still work offline.", out.status));
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let hits = parse_hits(&text)?;
    std::fs::write(&path, &text).map_err(|e| e.to_string())?;
    Ok((hits, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[{"place_id":1,"lat":"43.6532","lon":"-79.3832","display_name":"Toronto, Ontario, Canada"},
        {"lat":"x","lon":"1","display_name":"bad"},{"lat":"95","lon":"1","display_name":"pole"}]"#;

    #[test]
    fn parses_and_skips_bad_rows() {
        let h = parse_hits(SAMPLE).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].name, "Toronto, Ontario, Canada");
        assert!((h[0].lat - 43.6532).abs() < 1e-9);
        assert!(parse_hits("{}").is_err());
    }

    #[test]
    fn cached_search_needs_no_network_and_ignores_case_and_spacing() {
        let dir = std::env::temp_dir().join("mapgen-geocode-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(cache_path(&dir, "toronto  annex"), SAMPLE).unwrap();
        let (hits, cached) = search("  Toronto Annex ", &dir).unwrap();
        assert!(cached && hits.len() == 1);
        assert!(search("x", &dir).is_err());
    }

    #[test]
    fn encodes_queries() {
        assert_eq!(url_encode("a b,c"), "a%20b%2Cc");
    }
}
