//! Files GDAL reads (GeoPackage, shapefile, GML, FlatGeobuf), local or remote, read over the
//! place's box by tools/ogr_features.py (pyogrio, pinned in the manifest): a national GeoPackage by
//! HTTP range through its spatial index (`/vsicurl/`), a zipped shapefile or GML member in place
//! (`/vsizip//vsicurl/`). The answer is GeoJSON features in lon/lat, which the features adapter
//! turns into claims by the manifest's rules (protocol "ogr").

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use sources_core::net;
use sources_core::reproject::{self, Runner};
use std::process::Command;

/// a product published as one archive per grid square, listed in a catalogue: the squares the place
/// touches are found in a projected grid (their codes are the manifest's table, as the publisher
/// names them), each square's archive in the catalogue, and in it the members ending as named
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tiles {
    /// EPSG code of the grid and the side of a square (m)
    pub crs: u32,
    pub size_m: f64,
    /// square code by "column,row" (squares counted from the grid's origin)
    pub codes: BTreeMap<String, String>,
    /// the catalogue (JSON array of rows) and the row fields: the square's code, the file's URL, and
    /// fields a row must hold (field -> prefix of its value, e.g. the format)
    pub catalogue: String,
    pub code_field: String,
    pub url_field: String,
    #[serde(default)]
    pub row_starts: BTreeMap<String, String>,
    /// members read, by the end of their path in the archive (one layer each)
    pub members: Vec<String>,
}

/// GDAL virtual path for a member inside a remote zip archive: curly braces delimit the archive
/// path so URLs with query strings or without a `.zip` suffix parse unambiguously (GDAL /vsizip/)
fn vsizip_url(url: &str, member: &str) -> String {
    format!("/vsizip/{{/vsicurl/{url}}}/{member}")
}

/// the GDAL paths (`/vsizip/{/vsicurl/<archive>}/<member>`) of the members over the box (s, w, n, e)
pub fn tile_paths(t: &Tiles, r: &Runner, bbox: (f64, f64, f64, f64), cache: &std::path::Path) -> Result<Vec<String>> {
    let (x0, y0, x1, y1) = reproject::bboxes_to(r, &[bbox], t.crs)?.into_iter().next().context("no box")?;
    let mut codes = vec![];
    for c in (x0 / t.size_m).floor() as i64..=(x1 / t.size_m).floor() as i64 {
        for w in (y0 / t.size_m).floor() as i64..=(y1 / t.size_m).floor() as i64 {
            let code = t.codes.get(&format!("{c},{w}")).with_context(|| format!("square {c},{w} is not in the grid's table"))?;
            codes.push(code.clone());
        }
    }
    let (cat, _) = net::cached_json_index(&cache.join(format!("catalogue_{}.json", net::hash8(&t.catalogue))), || net::get_json(&t.catalogue))?;
    let rows = cat.as_array().context("the catalogue is not a list of rows")?;
    let mut out = vec![];
    for code in codes {
        let row = rows
            .iter()
            .find(|row| row[&t.code_field].as_str() == Some(code.as_str()) && t.row_starts.iter().all(|(f, v)| row[f].as_str().is_some_and(|x| x.starts_with(v.as_str()))))
            .with_context(|| format!("square {code} is not in the catalogue"))?;
        let url = row[&t.url_field].as_str().context("the catalogue row has no URL")?;
        let (names, _) = net::cached_json_index(&cache.join(format!("members_{}.json", net::hash8(url))), || {
            let src = sources_core::zip::remote(url)?;
            Ok(Value::Array(sources_core::zip::members(&src)?.into_iter().map(|m| Value::String(m.name)).collect()))
        })?;
        for want in &t.members {
            let name = names.as_array().into_iter().flatten().filter_map(|n| n.as_str()).find(|n| n.ends_with(want.as_str())).with_context(|| format!("no member ending {want} in {url}"))?;
            out.push(vsizip_url(url, name));
        }
    }
    Ok(out)
}

/// an "ogr" product published as one archive per administrative area (a land registry's index
/// polygons by local authority): the archive named by the place's names (the reverse geocoder's,
/// smallest first), the first that opens
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Areas {
    /// the archive's URL, `{area}` the area's name
    pub url: String,
    /// what spaces in a name become in the URL
    pub space: String,
    /// the member read, by the end of its path in the archive
    pub member: String,
}

/// the GDAL path of the member of the first area's archive that opens, over the point (lat, lon)
pub fn area_path(a: &Areas, lat: f64, lon: f64, cache: &std::path::Path) -> Result<String> {
    let names = sources_core::geocode::place_names(lat, lon)?;
    let mut tried = vec![];
    for n in &names {
        let url = a.url.replace("{area}", &n.replace(' ', &a.space));
        let found = net::cached_json_index(&cache.join(format!("members_{}.json", net::hash8(&url))), || {
            let src = sources_core::zip::remote(&url)?;
            Ok(Value::Array(sources_core::zip::members(&src)?.into_iter().map(|m| Value::String(m.name)).collect()))
        });
        match found {
            Ok((names, _)) => {
                let m = names.as_array().into_iter().flatten().filter_map(|n| n.as_str()).find(|n| n.ends_with(a.member.as_str())).with_context(|| format!("no member ending {} in {url}", a.member))?;
                return Ok(vsizip_url(&url, m));
            }
            Err(e) => tried.push(format!("{n}: {e:#}")),
        }
    }
    bail!("no area archive opens for the place's names: {}", tried.join("; "))
}

/// the features of `path` (its `layer`, or the first) whose bounds meet the box (s, w, n, e)
pub fn features(r: &Runner, path: &str, layer: Option<&str>, (s, w, n, e): (f64, f64, f64, f64), cache: &std::path::Path) -> Result<(Value, bool)> {
    let arg = serde_json::json!({"path": path, "layer": layer, "box": [w, s, e, n]}).to_string();
    let script = map::defs::root().join(&r.script);
    let script_text = std::fs::read(&script).with_context(|| format!("reading {}", r.script))?;
    let key = net::hash8(&format!("{arg} {}", net::hash_bytes(&script_text)));
    net::cached_json(&cache.join(format!("ogr_{key}.json")), || {
        if net::offline() && path.contains("/vsicurl/") {
            bail!("offline (MAPMAKER_OFFLINE=1): {path} is not in the cache");
        }
        sources_core::python::ensure(&r.python, &r.packages)?;
        std::fs::create_dir_all(cache)?;
        let out = cache.join(format!("ogr_{key}.part"));
        let d = net::def();
        let rounds = d.rounds.max(1);
        let mut last_err = None;
        for attempt in 0..rounds {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_secs(d.pause_s.saturating_mul(attempt as u64)));
            }
            let _ = std::fs::remove_file(&out);
            let o = Command::new(&r.python)
                .arg(&script)
                .arg(&arg)
                .arg(&out)
                .env("GDAL_HTTP_CONNECTTIMEOUT", d.connect_s.to_string())
                .env("GDAL_HTTP_TIMEOUT", d.silence_s.to_string())
                .env("GDAL_HTTP_MAX_RETRY", "3")
                .env("GDAL_HTTP_RETRY_DELAY", "2")
                .env("GDAL_HTTP_USERAGENT", &d.user_agent)
                .output()
                .with_context(|| format!("running {}", script.display()))?;
            if !o.status.success() {
                let _ = std::fs::remove_file(&out);
                let tail = String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | ");
                let err = anyhow::anyhow!("{} failed on {path}: {tail}", r.script);
                let transient = ["HTTP", "CURL", "timeout", "timed out", "Connection", "reset", "503", "502", "429"].iter().any(|k| tail.contains(k));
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
        assert_eq!(
            vsizip_url(url, "OS OpenMap Local/data/TQ_Building.shp"),
            format!("/vsizip/{{/vsicurl/{url}}}/OS OpenMap Local/data/TQ_Building.shp")
        );
    }
}
