use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use sources_core::net;
use sources_core::reproject::{self, Runner};
use std::process::Command;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tiles {
    pub crs: u32,
    pub size_m: f64,
    pub codes: BTreeMap<String, String>,
    pub catalogue: String,
    pub code_field: String,
    pub url_field: String,
    #[serde(default)]
    pub row_starts: BTreeMap<String, String>,
    pub members: Vec<String>,
}

fn vsizip_url(url: &str, member: &str) -> String {
    format!("/vsizip/{{/vsicurl/{url}}}/{member}")
}

pub fn tile_paths(t: &Tiles, r: &Runner, bbox: (f64, f64, f64, f64), cache: &std::path::Path) -> Result<Vec<String>> {
    let (x0, y0, x1, y1) = reproject::bboxes_to(r, &[bbox], t.crs)?.into_iter().next().context("no box")?;
    let mut codes = vec![];
    for c in (x0 / t.size_m).floor() as i64..=(x1 / t.size_m).floor() as i64 {
        for w in (y0 / t.size_m).floor() as i64..=(y1 / t.size_m).floor() as i64 {
            if let Some(code) = t.codes.get(&format!("{c},{w}")) {
                codes.push(code.clone());
            }
        }
    }
    if codes.is_empty() {
        return Ok(vec![]);
    }
    let (cat, _) = net::cached_json_index(&cache.join(format!("catalogue_{}.json", net::hash8(&t.catalogue))), || net::get_json(&t.catalogue))?;
    let rows = cat.as_array().context("the catalogue is not a list of rows")?;
    let mut out = vec![];
    for code in codes {
        let Some(row) = rows
            .iter()
            .find(|row| row[&t.code_field].as_str() == Some(code.as_str()) && t.row_starts.iter().all(|(f, v)| row[f].as_str().is_some_and(|x| x.starts_with(v.as_str()))))
        else {
            continue;
        };
        let Some(url) = row[&t.url_field].as_str() else { continue };
        let Ok((names, _)) = net::cached_json_index(&cache.join(format!("members_{}.json", net::hash8(url))), || {
            let src = sources_core::zip::remote(url)?;
            Ok(Value::Array(sources_core::zip::members(&src)?.into_iter().map(|m| Value::String(m.name)).collect()))
        }) else {
            continue;
        };
        for want in &t.members {
            if let Some(name) = names.as_array().into_iter().flatten().filter_map(|n| n.as_str()).find(|n| n.ends_with(want.as_str())) {
                out.push(vsizip_url(url, name));
            }
        }
    }
    if out.is_empty() {
        bail!("no member matching {:?} in {}", t.members, t.catalogue);
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Areas {
    pub url: String,
    pub space: String,
    pub member: String,
    #[serde(default)]
    pub lookup_url: Option<String>,
    #[serde(default)]
    pub lookup_field: Option<String>,
    #[serde(default)]
    pub variants: Vec<String>,
    #[serde(default)]
    pub local_cache: bool,
}

fn lookup_names(a: &Areas, lat: f64, lon: f64, cache: &std::path::Path) -> Vec<String> {
    let (Some(tpl), Some(field)) = (&a.lookup_url, &a.lookup_field) else {
        return vec![];
    };
    let u = tpl.replace("{lat}", &format!("{lat:.5}")).replace("{lon}", &format!("{lon:.5}"));
    let path = cache.join(format!("lookup_{}.json", net::hash8(&u)));
    let Ok((v, _)) = net::cached_json_index(&path, || net::get_json(&u)) else {
        return vec![];
    };
    let mut out = vec![];
    if let Some(fs) = v["features"].as_array() {
        for f in fs {
            if let Some(s) = f["attributes"][field].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                if !out.iter().any(|x| x == s) {
                    out.push(s.to_string());
                }
            }
        }
    }
    out
}

pub fn area_path(a: &Areas, lat: f64, lon: f64, cache: &std::path::Path) -> Result<String> {
    let mut names = lookup_names(a, lat, lon, cache);
    if let Ok(geo_names) = sources_core::geocode::place_names(lat, lon) {
        for n in geo_names {
            if !names.iter().any(|x| x == &n) {
                names.push(n);
            }
        }
    }
    let variants: Vec<&str> = if a.variants.is_empty() {
        vec!["{area}"]
    } else {
        a.variants.iter().map(String::as_str).collect()
    };
    let mut tried = vec![];
    for n in &names {
        let slug = n.replace(' ', &a.space);
        for v in &variants {
            let area = v.replace("{area}", &slug);
            let url = a.url.replace("{area}", &area);
            let found = net::cached_json_index(&cache.join(format!("members_{}.json", net::hash8(&url))), || {
                let src = sources_core::zip::remote(&url)?;
                Ok(Value::Array(sources_core::zip::members(&src)?.into_iter().map(|m| Value::String(m.name)).collect()))
            });
            match found {
                Ok((mems, _)) => {
                    let m = mems.as_array().into_iter().flatten().filter_map(|x| x.as_str()).find(|x| x.ends_with(a.member.as_str())).with_context(|| format!("no member ending {} in {url}", a.member))?;
                    if a.local_cache {
                        let zip_path = cache.join(format!("area_{}.zip", net::hash8(&url)));
                        net::download(&url, &zip_path)?;
                        return Ok(format!("/vsizip/{}/{}", zip_path.display().to_string().replace('\\', "/"), m.trim_start_matches('/')));
                    }
                    return Ok(vsizip_url(&url, m));
                }
                Err(e) => tried.push(format!("{area}: {e:#}")),
            }
        }
    }
    bail!("no area archive opens for the place's names: {}", tried.join("; "))
}

fn remote_url(path: &str) -> Option<&str> {
    if let Some(idx) = path.find("/vsicurl/") {
        return path[idx + "/vsicurl/".len()..].split('}').next().filter(|s| !s.is_empty());
    }
    (path.starts_with("http://") || path.starts_with("https://")).then_some(path)
}

fn is_timeout_output(tail: &str) -> bool {
    let low = tail.to_ascii_lowercase();
    ["timeout", "timed out", "could not resolve", "failed to connect", "connection refused", "curle_operation_timedout", "operation too slow", "low speed"]
        .iter()
        .any(|k| low.contains(k))
}

fn is_vsicurl_stall(tail: &str) -> bool {
    let low = tail.to_ascii_lowercase();
    [
        "database disk image is malformed",
        "http error 429",
        "http error 502",
        "http error 503",
        "http error 504",
        "429 too many",
        "502 proxy error",
        "503 service",
        "504 gateway",
    ]
    .iter()
    .any(|k| low.contains(k))
}

fn clean_stale_parts(cache: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(cache) else { return };
    let stale = std::time::Duration::from_secs(600);
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if s.starts_with("ogr_") && s.ends_with(".part") {
            if let Ok(meta) = entry.metadata() {
                if meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age > stale) {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }
}

fn part_path(cache: &std::path::Path, key: &str) -> std::path::PathBuf {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    cache.join(format!("ogr_{key}_{}_{seq}.part", std::process::id()))
}

fn preflight_bytes(path: &str, url: &str, b: &[u8]) -> Result<()> {
    if let Some(why) = net::soft_error(b, false) {
        bail!("{path}: remote {url} returned {why}, not vector data");
    }
    let clean = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    if path.starts_with("/vsizip/") && b.len() >= 2 && !b.starts_with(b"PK") {
        bail!("{path}: remote {url} is not a ZIP archive");
    }
    if clean.ends_with(".gpkg") && !path.starts_with("/vsizip/") && b.len() >= 16 && !b.starts_with(b"SQLite format 3") {
        bail!("{path}: remote {url} is not a GeoPackage");
    }
    Ok(())
}

fn preflight_remote(path: &str, url: &str, cache: &std::path::Path) -> Result<()> {
    let p = cache.join(format!("preflight_{}.json", net::hash8(url)));
    let rq = net::Req {
        range: Some((0, 512)),
        headers: [("Accept-Encoding".into(), "identity".into())].into_iter().collect(),
        ..Default::default()
    };
    let (v, _) = net::cached_json_index(&p, || match net::get_req(url, &rq) {
        Ok(Some(b)) => match preflight_bytes(path, url, &b) {
            Ok(()) => Ok(serde_json::json!({"ok": true})),
            Err(e) => Ok(serde_json::json!({"err": format!("{e:#}")})),
        },
        Ok(None) => Ok(serde_json::json!({"err": format!("404 from {url}")})),
        Err(e) => {
            let s = format!("{e:#}");
            if s.contains("ignored the byte range") {
                Ok(serde_json::json!({"ok": true}))
            } else {
                Ok(serde_json::json!({"err": s}))
            }
        }
    })?;
    if let Some(err) = v["err"].as_str() {
        bail!("{err}");
    }
    Ok(())
}

pub fn features(r: &Runner, path: &str, layer: Option<&str>, (s, w, n, e): (f64, f64, f64, f64), cache: &std::path::Path, timeout_s: u64) -> Result<(Value, bool)> {
    let arg = serde_json::json!({"path": path, "layer": layer, "box": [w, s, e, n]}).to_string();
    let script = map::defs::root().join(&r.script);
    let script_text = std::fs::read(&script).with_context(|| format!("reading {}", r.script))?;
    let key = net::hash8(&format!("{arg} {}", net::hash_bytes(&script_text)));
    net::cached_json(&cache.join(format!("ogr_{key}.json")), || {
        let remote = remote_url(path);
        if net::offline() && remote.is_some() {
            bail!("offline (MAPMAKER_OFFLINE=1): {path} is not in the cache");
        }
        if let Some(url) = remote {
            net::check_host(url)?;
            preflight_remote(path, url, cache)?;
        }
        sources_core::python::ensure(&r.python, &r.packages)?;
        std::fs::create_dir_all(cache)?;
        clean_stale_parts(cache);
        let out = part_path(cache, &key);
        let d = net::def();
        let bounded_s = if remote.is_some() { timeout_s.clamp(1, 25) } else { timeout_s.max(1) };
        let rounds = if remote.is_some() { 1 } else { d.rounds.max(1) };
        let timeout = std::time::Duration::from_secs(bounded_s);
        let deadline = std::time::Instant::now() + timeout;
        let mut last_err = None;
        for attempt in 0..rounds {
            let mut left = deadline.saturating_duration_since(std::time::Instant::now());
            if left < std::time::Duration::from_secs(2) {
                break;
            }
            if attempt > 0 {
                let pause = std::time::Duration::from_secs(d.pause_s.saturating_mul(attempt as u64)).min(left.saturating_sub(std::time::Duration::from_secs(2)));
                if !pause.is_zero() {
                    std::thread::sleep(pause);
                }
                left = deadline.saturating_duration_since(std::time::Instant::now());
            }
            let _ = std::fs::remove_file(&out);
            let left_s = left.as_secs().max(1);
            let connect_s = left_s.min(5).max(1);
            let http_s = if remote.is_some() { left_s.min(12).max(1) } else { d.silence_s.min(left_s).max(1) };
            let mut cmd = Command::new(&r.python);
            cmd.arg(&script)
                .arg(&arg)
                .arg(&out)
                .env("GDAL_HTTP_CONNECTTIMEOUT", connect_s.to_string())
                .env("GDAL_HTTP_TIMEOUT", http_s.to_string())
                .env("GDAL_HTTP_LOW_SPEED_LIMIT", "1024")
                .env("GDAL_HTTP_LOW_SPEED_TIME", "4")
                .env("CPL_VSIL_CURL_CHUNK_SIZE", "32768")
                .env("OGR_TIMEOUT_S", left_s.to_string())
                .env("GDAL_HTTP_MAX_RETRY", "0")
                .env("GDAL_HTTP_RETRY_DELAY", "1")
                .env("GDAL_HTTP_USERAGENT", &d.user_agent);
            if path.starts_with("/vsicurl/") {
                cmd.env("CPL_VSIL_CURL_ALLOWED_EXTENSIONS", ".gpkg,.fgb,.parquet");
            }
            let o = match sources_core::python::run_command_timeout(&mut cmd, left, &format!("{} ({path})", r.script)) {
                Ok(o) => o,
                Err(err) => {
                    let _ = std::fs::remove_file(&out);
                    return Err(err);
                }
            };
            if !o.status.success() {
                let _ = std::fs::remove_file(&out);
                let tail = String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | ");
                let err = anyhow::anyhow!("{} failed on {path}: {tail}", r.script);
                if is_timeout_output(&tail) || (remote.is_some() && is_vsicurl_stall(&tail)) {
                    return Err(err);
                }
                let transient = ["HTTP", "CURL", "Connection", "reset", "503", "502", "429"].iter().any(|k| tail.contains(k));
                if transient && attempt + 1 < rounds {
                    last_err = Some(err);
                    continue;
                }
                return Err(err);
            }
            let raw = std::fs::read(&out).with_context(|| format!("reading {} output {}", r.script, out.display()))?;
            let _ = std::fs::remove_file(&out);
            match serde_json::from_slice::<Value>(&raw) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    let tail = String::from_utf8_lossy(&raw[raw.len().saturating_sub(120)..]);
                    let err = anyhow::anyhow!("invalid JSON from {} on {path} ({} bytes, tail {:?}): {e}", r.script, raw.len(), tail);
                    if attempt + 1 < rounds {
                        last_err = Some(err);
                        continue;
                    }
                    return Err(err);
                }
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("{} failed on {path}", r.script)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vsizip_url_wraps_remote_archive_with_braces() {
        let url = "https://api.os.uk/downloads/v1/products/OpenMapLocal/downloads?area=TQ&format=ESRI%C2%AE+Shapefile&redirect";
        let wrapped = vsizip_url(url, "OS OpenMap Local/data/TQ_Building.shp");
        assert_eq!(wrapped, format!("/vsizip/{{/vsicurl/{url}}}/OS OpenMap Local/data/TQ_Building.shp"));
        assert_eq!(remote_url(&wrapped), Some(url));
        assert!(is_timeout_output("ERROR 1: CURL error: Operation timed out after 30000 milliseconds"));
        assert!(is_timeout_output("Operation too slow. Less than 1024 bytes/sec transferred the last 4 seconds"));
        assert!(is_vsicurl_stall("pyogrio.errors.FeatureError: In GetNextRawFeature(): sqlite3_step() : database disk image is malformed"));
        assert!(is_vsicurl_stall("ERROR 1: HTTP error 503 Service Unavailable"));
        let dir = std::env::temp_dir().join(format!("hk_ogr_part_test_{}", std::process::id()));
        let p1 = part_path(&dir, "abc");
        let p2 = part_path(&dir, "abc");
        assert_ne!(p1, p2);
        let n1 = p1.file_name().unwrap().to_str().unwrap();
        assert!(n1.starts_with(&format!("ogr_abc_{}_", std::process::id())) && n1.ends_with(".part"));
        assert!(preflight_bytes("/vsicurl/https://example.invalid/a.gpkg", "https://example.invalid/a.gpkg", b"<!DOCTYPE html><html>").is_err());
        assert!(preflight_bytes("/vsicurl/https://example.invalid/a.gpkg", "https://example.invalid/a.gpkg", b"SQLite format 3\0").is_ok());
        assert!(preflight_bytes("/vsizip/{/vsicurl/https://example.invalid/a.zip}/x.shp", "https://example.invalid/a.zip", b"<!DOCTYPE html>").is_err());
        assert!(preflight_bytes("/vsizip/{/vsicurl/https://example.invalid/a.zip}/x.shp", "https://example.invalid/a.zip", b"PK\x03\x04").is_ok());
    }
}
