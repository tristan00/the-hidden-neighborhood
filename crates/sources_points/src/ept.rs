//! Lidar point clouds published as Entwine Point Tiles (EPT): indexes of datasets with their
//! footprints are searched for those covering the place; of the published ones, the densest over
//! the square (returns per m² counted from the octree nodes over it) is taken, its nodes over the
//! square are fetched, and a runner script reprojects the points from the dataset's own coordinate
//! system and rasterizes them (ground and surface elevation,
//! height above ground, and the share of returns above ground that come from pulses with several
//! returns, which vegetation gives and roofs do not).

use sources_core::Got;
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::{merc, Proj};
use map::raster::{Band, Raster};
use anyhow::{bail, Context, Result};
use geo::Contains;
use sources_core::net::NetMap;
use serde::Deserialize;
use serde_json::Value;

/// an EPT dataset's cube: [xmin, ymin, zmin, xmax, ymax, zmax] (Entwine Point Tile specification,
/// ept.json `bounds`)
type Cube = [f64; 6];
use std::collections::BTreeMap;
use std::process::Command;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// indexes of datasets, all searched
    index: Vec<Index>,
    /// raster cell, metres on the ground
    cell: f64,
    /// a cell no return fell in takes the values of the nearest cell with returns within this
    /// distance (metres): sparse scans leave gaps between scan lines that are not open ground
    fill: f64,
    /// classification codes of ground returns and of noise
    ground: Vec<u8>,
    noise: Vec<u8>,
    /// returns this high above the ground count as above it (metres)
    above: f64,
    /// the `low` band holds the lowest return above this height over the ground (metres)
    low_min: f64,
    /// the `mid` band counts returns between these heights over the ground (metres)
    mid: [f64; 2],
    /// the `prof` bands count returns between successive edges (metres over the ground)
    #[serde(default)]
    profile: Vec<f64>,
    /// classification codes of vegetation returns (ASPRS LAS 1.4: 3, 4, 5 low, medium, high vegetation)
    #[serde(default)]
    vegetation: Vec<u8>,
    /// a provider's own or synthetic classes read as standard ones: [from, to] (SRC9)
    #[serde(default)]
    remap: Vec<[u8; 2]>,
    /// datasets with fewer returns per square metre than this are not used
    min_density: f64,
    script: String,
    python: String,
    packages: Vec<(String, String)>,
    /// band names the script writes, in order
    bands: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
enum Index {
    /// GeoJSON of datasets: footprint geometry, properties `name` and `url` (of ept.json)
    Geojson { url: String },
    /// an ArcGIS feature layer of dataset footprints: those matching `where` over the place; a
    /// dataset's ept.json is at `ept` and its name is `name`, both with {id} replaced by `id_field`
    Arcgis {
        url: String,
        #[serde(rename = "where")]
        where_: String,
        id_field: String,
        ept: String,
        name: String,
    },
    /// a STAC ItemCollection of datasets (a publisher's static copy of its footprints): footprint
    /// geometry, the item's id as its name, its `ept` asset as its ept.json
    StacItems { url: String },
}

/// the parts of a STAC ItemCollection the index reads (the rest, metadata and schemas, is skipped
/// unparsed: NOAA's runs to 190 MB)
#[derive(Deserialize)]
struct StacItems {
    features: Vec<StacItem>,
}
#[derive(Deserialize)]
struct StacItem {
    id: String,
    geometry: Value,
    assets: StacAssets,
}
#[derive(Deserialize)]
struct StacAssets {
    ept: Option<StacHref>,
}
#[derive(Deserialize)]
struct StacHref {
    href: String,
}

/// (name, ept.json url, whether its footprint holds every corner) of datasets whose footprint
/// meets the box: one that holds the whole square is read alone; where none does, those that hold
/// parts of it are read together (SRC2)
fn candidates(idx: &Index, cache: &std::path::Path, bbox: (f64, f64, f64, f64)) -> Result<Vec<(String, String, bool)>> {
    let (s, w, n, e) = bbox;
    let corners = [(w, s), (e, s), (e, n), (w, n)];
    let square = geo::Polygon::new(geo::LineString::from(vec![(w, s), (e, s), (e, n), (w, n), (w, s)]), vec![]);
    // None: misses the square; Some(whole)
    let holds = |g: &Value| -> Option<bool> {
        let g = polys(g);
        if corners.iter().all(|c| g.contains(&geo::Point::new(c.0, c.1))) {
            Some(true)
        } else {
            geo::Intersects::intersects(&g, &square).then_some(false)
        }
    };
    let mut out = vec![];
    match idx {
        Index::Geojson { url } => {
            let (j, _) = net::cached_json_index(&cache.join(format!("index_{}.json", net::hash8(url))), || net::get_json(url))?;
            for f in j["features"].as_array().context("index has no features")? {
                if let (Some(whole), Some(name), Some(url)) = (holds(&f["geometry"]), f["properties"]["name"].as_str(), f["properties"]["url"].as_str()) {
                    out.push((name.to_string(), url.to_string(), whole));
                }
            }
        }
        Index::Arcgis { url, where_, id_field, ept, name } => {
            let q = format!(
                "{url}/query?f=geojson&where={}&geometry={w},{s},{e},{n}&geometryType=esriGeometryEnvelope&inSR=4326&outSR=4326&spatialRel=esriSpatialRelIntersects&outFields={}&returnGeometry=true",
                net::urlenc(where_),
                net::urlenc(id_field)
            );
            let (j, _) = net::cached_json_index(&cache.join(format!("index_{}.json", net::hash8(&q))), || net::get_json(&q))?;
            for f in j["features"].as_array().context("index answer has no features")? {
                let id = match &f["properties"][id_field.as_str()] {
                    Value::Number(x) => x.to_string(),
                    Value::String(x) => x.clone(),
                    _ => continue,
                };
                if let Some(whole) = holds(&f["geometry"]) {
                    out.push((name.replace("{id}", &id), ept.replace("{id}", &id), whole));
                }
            }
        }
        Index::StacItems { url } => {
            let rq = net::Req { answer_s: Some(net::def().download_s), ..Default::default() };
            let (b, _) = net::cached_index(&cache.join(format!("index_{}.json", net::hash8(url))), || net::get_req(url, &rq)?.with_context(|| format!("404 from {url}")))?;
            let items: StacItems = serde_json::from_slice(&b).with_context(|| format!("{url} is not a STAC ItemCollection"))?;
            for it in items.features {
                if let (Some(whole), Some(ept)) = (holds(&it.geometry), it.assets.ept) {
                    out.push((it.id, ept.href, whole));
                }
            }
        }
    }
    Ok(out)
}

/// returns per m² over `bx` from the octree's node counts (each node's points spread over it)
fn density(nodes: &BTreeMap<String, u64>, cube: &Cube, bx: &[f64; 4], unit_m: f64) -> f64 {
    let area = |b: &[f64; 4]| (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0);
    let pts: f64 = nodes
        .iter()
        .filter_map(|(k, &c)| {
            let nb = node_box(cube, k)?;
            let ov = [nb[0].max(bx[0]), nb[1].max(bx[1]), nb[2].min(bx[2]), nb[3].min(bx[3])];
            Some(c as f64 * area(&ov) / area(&nb))
        })
        .sum();
    pts / (area(bx) * unit_m * unit_m)
}

fn ring(v: &Value) -> Option<geo::LineString> {
    Some(geo::LineString::from(v.as_array()?.iter().filter_map(|c| Some((c[0].as_f64()?, c[1].as_f64()?))).collect::<Vec<_>>()))
}

fn polys(g: &Value) -> geo::MultiPolygon {
    let poly = |rings: &Value| -> Option<geo::Polygon> {
        let rs = rings.as_array()?;
        Some(geo::Polygon::new(ring(rs.first()?)?, rs[1..].iter().filter_map(ring).collect()))
    };
    match g["type"].as_str() {
        Some("Polygon") => geo::MultiPolygon(poly(&g["coordinates"]).into_iter().collect()),
        Some("MultiPolygon") => geo::MultiPolygon(g["coordinates"].as_array().map(|a| a.iter().filter_map(poly).collect()).unwrap_or_default()),
        _ => geo::MultiPolygon(vec![]),
    }
}

fn node_box(cube: &Cube, key: &str) -> Option<[f64; 4]> {
    let v: Vec<i64> = key.split('-').filter_map(|x| x.parse().ok()).collect();
    if v.len() != 4 {
        return None;
    }
    let s = (cube[3] - cube[0]) / (1u64 << v[0]) as f64;
    Some([cube[0] + v[1] as f64 * s, cube[1] + v[2] as f64 * s, cube[0] + (v[1] + 1) as f64 * s, cube[1] + (v[2] + 1) as f64 * s])
}

fn overlaps(a: &[f64; 4], b: &[f64; 4]) -> bool {
    a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}

/// the square in the dataset's coordinates (Web Mercator ones as they are; others through the
/// runner script, from the dataset's WKT), and the metres in one of its units
fn native_box(p: &Params, ept: &Value, dcache: &std::path::Path, ll: (f64, f64, f64, f64), mbox: [f64; 4]) -> Result<([f64; 4], f64)> {
    if ept["srs"]["horizontal"].as_str() == Some("3857") {
        // Mercator metres are not ground metres: one unit is cos(lat) m here
        return Ok((mbox, ((ll.0 + ll.2) / 2.0).to_radians().cos()));
    }
    let wkt = ept["srs"]["wkt"].as_str().filter(|w| !w.is_empty()).context("dataset is not in Web Mercator and gives no WKT")?;
    let arg = serde_json::json!({"wkt": wkt, "lonlat": [ll.1, ll.0, ll.3, ll.2]}).to_string();
    let (j, _) = net::cached_json_derived(&dcache.join(format!("box_{}.json", net::hash8(&arg))), || {
        sources_core::python::ensure(&p.python, &p.packages)?;
        let script = map::defs::root().join(&p.script);
        let o = Command::new(&p.python).arg(&script).arg("--box").arg(&arg).output().with_context(|| format!("running {}", script.display()))?;
        if !o.status.success() {
            bail!("{} --box failed: {}", p.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
        }
        Ok(serde_json::from_slice(&o.stdout)?)
    })?;
    let b: Vec<f64> = j["box"].as_array().context("box")?.iter().filter_map(|x| x.as_f64()).collect();
    Ok((b.try_into().map_err(|_| anyhow::anyhow!("box is not 4 numbers"))?, j["unit_m"].as_f64().context("unit_m")?))
}

/// node key -> point count, for the nodes over `bx`, reading only the hierarchy pages that reach it
fn hierarchy(base: &str, cache: &std::path::Path, cube: &Cube, bx: &[f64; 4], key: &str, out: &mut BTreeMap<String, u64>) -> Result<()> {
    let (page, _) = net::cached_json(&cache.join(format!("hier_{key}.json")), || net::get_json(&format!("{base}ept-hierarchy/{key}.json")))?;
    for (k, v) in page.as_object().context("hierarchy page is not an object")? {
        let Some(nb) = node_box(cube, k) else { bail!("bad node key {k}") };
        if !overlaps(&nb, bx) {
            continue;
        }
        match v.as_i64() {
            Some(-1) if k != key => hierarchy(base, cache, cube, bx, k, out)?,
            Some(n) if n > 0 => {
                out.insert(k.clone(), n as u64);
            }
            _ => {}
        }
    }
    Ok(())
}

/// sanitize a dataset name for use as a local cache directory on all platforms (e.g. NOAA STAC
/// item IDs carry `:`, which is invalid in Windows directory names)
fn cache_dir_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') { c } else { '_' }).collect();
    let s = s.trim_matches('.');
    if s.is_empty() { net::hash8(name) } else { s.to_string() }
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (s, w, n, e) = proj.bbox(half + crate::buffer_m()?);
    let cache = net::cache_root().join(&m.id);
    let mut cands = vec![];
    for idx in &p.index {
        cands.extend(candidates(idx, &cache, (s, w, n, e))?);
    }
    if cands.is_empty() {
        return Ok(Got::Nothing("no lidar dataset in the indexes covers the place".into()));
    }
    let (mw, ms) = merc(s, w);
    let (me, mn) = merc(n, e);
    // each published candidate's nodes over the square, in its own coordinates
    let mut seen: Vec<String> = vec![];
    // (density, name, base, ept, nodes, whole) of each published candidate with nodes here
    let mut found: Vec<(f64, String, String, Value, BTreeMap<String, u64>, bool)> = vec![];
    for (name, url, whole) in cands {
        let dcache = cache.join(cache_dir_name(&name));
        let (ept, _) = net::cached_json(&dcache.join("ept.json"), || Ok(net::get_opt(&url)?.map(|b| serde_json::from_slice(&b)).transpose()?.unwrap_or(Value::Null)))?;
        if ept.is_null() {
            seen.push(format!("{name}: not published as point tiles"));
            continue;
        }
        let cube: Vec<f64> = ept["bounds"].as_array().context("ept bounds")?.iter().filter_map(|x| x.as_f64()).collect();
        let cube: Cube = cube.try_into().map_err(|_| anyhow::anyhow!("{name}: bounds are not 6 numbers"))?;
        let (bx, unit) = native_box(&p, &ept, &dcache, (s, w, n, e), [mw, ms, me, mn])?;
        let base = url.trim_end_matches("ept.json").to_string();
        let mut nodes = BTreeMap::new();
        hierarchy(&base, &dcache, &cube, &bx, "0-0-0-0", &mut nodes)?;
        let d = density(&nodes, &cube, &bx, unit);
        seen.push(format!("{name}: {d:.1} returns/m²{}", if whole { "" } else { ", part of the square" }));
        if !nodes.is_empty() && d >= p.min_density {
            found.push((d, name, base, ept, nodes, whole));
        }
    }
    let wkt_of = |ept: &Value| (ept["srs"]["horizontal"].as_str() != Some("3857")).then(|| ept["srs"]["wkt"].as_str().unwrap_or("").to_string());
    // the densest dataset holding the whole square; else the datasets holding parts of it that share
    // one coordinate system (the runner reads one), the system whose datasets have the most nodes
    let chosen: Vec<&(f64, String, String, Value, BTreeMap<String, u64>, bool)> = match found.iter().filter(|f| f.5).max_by(|a, b| a.0.total_cmp(&b.0)) {
        Some(best) => vec![best],
        None => {
            let mut by_srs: BTreeMap<Option<String>, Vec<&(f64, String, String, Value, BTreeMap<String, u64>, bool)>> = BTreeMap::new();
            for f in &found {
                by_srs.entry(wkt_of(&f.3)).or_default().push(f);
            }
            by_srs.into_values().max_by_key(|g| g.iter().map(|f| f.4.len()).sum::<usize>()).unwrap_or_default()
        }
    };
    if chosen.is_empty() {
        return Ok(Got::Nothing(format!("no dataset has {} returns/m² over the place ({})", p.min_density, seen.join("; "))));
    }
    let mut files = vec![];
    let mut all_hit = true;
    for (_, name, base, _, nodes, _) in &chosen {
        let dcache = cache.join(cache_dir_name(name));
        let got: Vec<Result<(std::path::PathBuf, bool)>> = nodes
            .keys()
            .collect::<Vec<_>>()
            .net_map(|key| {
                let path = dcache.join(format!("{key}.laz"));
                let (_, hit) = net::cached_bytes(&path, || net::get(&format!("{base}ept-data/{key}.laz")))?;
                Ok((path, hit))
            });
        for g in got {
            let (pth, hit) = g?;
            all_hit &= hit;
            files.push(pth);
        }
    }
    let lines: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
    let first = chosen[0];
    let dcache = cache.join(cache_dir_name(&first.1));
    let (r, hit, cloud) = rasterize(m, &p.grid(), proj, (s, w, n, e), &lines, wkt_of(&first.3), &dcache)?;
    let what: Vec<String> = chosen.iter().map(|f| format!("{} ({:.1} returns/m², {} nodes)", f.1, f.0, f.4.len())).collect();
    let note = if chosen.len() > 1 { format!("mosaic of datasets each holding part of the square: {}", what.join(", ")) } else { what.join("") };
    Ok(Got::Raster(r, hit && all_hit, with_cloud(note, &cloud)))
}

/// what the runner script needs besides the points
pub(super) struct Grid<'a> {
    pub cell: f64,
    pub fill: f64,
    pub ground: &'a [u8],
    pub noise: &'a [u8],
    pub above: f64,
    pub low_min: f64,
    pub mid: [f64; 2],
    pub profile: &'a [f64],
    pub vegetation: &'a [u8],
    pub remap: &'a [[u8; 2]],
    pub script: &'a str,
    pub python: &'a str,
    pub packages: &'a [(String, String)],
    pub bands: &'a [String],
    /// a folder of PROJ grid files the points' transformation needs (None: none)
    pub proj_dir: Option<String>,
}

impl Params {
    fn grid(&self) -> Grid<'_> {
        Grid { cell: self.cell, fill: self.fill, ground: &self.ground, noise: &self.noise, above: self.above, low_min: self.low_min, mid: self.mid, profile: &self.profile, vegetation: &self.vegetation, remap: &self.remap, script: &self.script, python: &self.python, packages: &self.packages, bands: &self.bands, proj_dir: None }
    }
}

/// rasterize the points the runner script reads from `lines` (paths, or remote COPC boxes) over the
/// square; `wkt` is the points' coordinate system (None for Web Mercator). Returns the raster and
/// whether it came from the cache.
pub(super) fn rasterize(m: &Manifest, g: &Grid, proj: &Proj, (s, w, n, e): (f64, f64, f64, f64), lines: &[String], wkt: Option<String>, dcache: &std::path::Path) -> Result<(Raster, bool, String)> {
    let (mw, ms) = merc(s, w);
    let (me, mn) = merc(n, e);
    // raster size: cells of `cell` metres on the ground, in Mercator metres
    let cm = g.cell / proj.lat0.to_radians().cos();
    let (rw, rh) = (((me - mw) / cm).ceil() as usize, ((mn - ms) / cm).ceil() as usize);
    let merc_box = [mw, ms, mw + rw as f64 * cm, ms + rh as f64 * cm];
    let params = serde_json::json!({"merc": merc_box, "wkt": wkt, "width": rw, "height": rh, "ground": g.ground, "noise": g.noise, "above": g.above, "low_min": g.low_min, "mid": g.mid, "profile": g.profile, "vegetation": g.vegetation, "remap": g.remap, "bands": g.bands, "fill_cells": (g.fill / g.cell).round() as i64, "proj_dir": g.proj_dir});
    // the script's own text is part of the key: a changed script makes a new raster
    let script_text = std::fs::read(map::defs::root().join(g.script)).with_context(|| format!("reading {}", g.script))?;
    let h = net::hash8(&format!("{} {} {}", serde_json::to_string(&params)?, lines.join(","), net::hash_bytes(&script_text)));
    std::fs::create_dir_all(dcache)?;
    let out_path = dcache.join(format!("raster_{h}.bin"));
    let (bytes, hit) = net::cached_derived(&out_path, || {
        sources_core::python::ensure(g.python, g.packages)?;
        let list = dcache.join(format!("list_{h}.txt"));
        std::fs::write(&list, lines.join("\n"))?;
        let tmp = dcache.join(format!("raster_{h}.part"));
        let script = map::defs::root().join(g.script);
        let o = Command::new(g.python).arg(&script).arg(&list).arg(&tmp).arg(serde_json::to_string(&params)?).output().with_context(|| format!("running {}", script.display()))?;
        let _ = std::fs::remove_file(&list);
        if !o.status.success() {
            bail!("{} failed: {}", g.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
        }
        let b = std::fs::read(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(b)
    })?;
    let cloud = cloud_note(&dcache.join(format!("raster_{h}.json")));
    let nb = g.bands.len();
    if bytes.len() != rw * rh * nb * 4 {
        bail!("{}: raster has {} bytes, expected {}", m.id, bytes.len(), rw * rh * nb * 4);
    }
    let data: Vec<Band> = (0..nb)
        .map(|b| Band::F32(bytes[b * rw * rh * 4..(b + 1) * rw * rh * 4].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()))
        .collect();
    Ok((Raster { source: m.raster_name(), bands: g.bands.to_vec(), w: rw, h: rh, data, merc: merc_box, proj: proj.clone(), shift: map::gx::P { x: 0.0, y: 0.0 } }, hit, cloud))
}

/// what the runner script measured about the cloud (defs/raster.toml [cloud], written beside the
/// raster): the flight dates from GPS time (SRC3), the share of above-ground returns classed as
/// vegetation, by which the canopy decides per cloud whether to trust the classes (SRC10), and
/// whether it is a full cloud or a ground-only delivery (SRC11); for the ledger note
fn cloud_note(path: &std::path::Path) -> String {
    let Some(j) = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else {
        return String::new();
    };
    let mut parts = vec![];
    if let Some(d) = j.get("dates").filter(|d| !d.is_null()) {
        parts.push(format!("flown {d}"));
    }
    if let Some(v) = j["vegetation_classified_share"].as_f64() {
        parts.push(format!("vegetation-classed share {v:.2}"));
    }
    if let Some(f) = j["full_cloud"].as_bool() {
        parts.push(format!("{} (non-ground in {:.2} of cells)", if f { "full cloud" } else { "ground-only delivery" }, j["nonground_cell_share"].as_f64().unwrap_or(0.0)));
    }
    if j["ground_estimated"].as_bool() == Some(true) {
        parts.push("ground estimated (no ground class)".into());
    }
    parts.join("; ")
}

/// a note and the cloud's own facts, joined
pub(super) fn with_cloud(note: String, cloud: &str) -> String {
    if cloud.is_empty() { note } else { format!("{note}; {cloud}") }
}

/// the lon/lat box (s, w, n, e) in a coordinate system's own coordinates, through the runner script
pub(super) fn box_in(g: &Grid, crs: &str, ll: (f64, f64, f64, f64), cache: &std::path::Path) -> Result<[f64; 4]> {
    let mut arg = serde_json::json!({"wkt": crs, "lonlat": [ll.1, ll.0, ll.3, ll.2]});
    if let Some(d) = &g.proj_dir {
        arg["proj_dir"] = d.clone().into();
    }
    let arg = arg.to_string();
    let (j, _) = net::cached_json_derived(&cache.join(format!("box_{}.json", net::hash8(&arg))), || {
        sources_core::python::ensure(g.python, g.packages)?;
        let script = map::defs::root().join(g.script);
        let o = Command::new(g.python).arg(&script).arg("--box").arg(&arg).output().with_context(|| format!("running {}", script.display()))?;
        if !o.status.success() {
            bail!("{} --box failed: {}", g.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
        }
        Ok(serde_json::from_slice(&o.stdout)?)
    })?;
    let b: Vec<f64> = j["box"].as_array().context("box")?.iter().filter_map(|x| x.as_f64()).collect();
    b.try_into().map_err(|_| anyhow::anyhow!("box is not 4 numbers"))
}

#[cfg(test)]
mod tests {
    use super::cache_dir_name;

    #[test]
    fn sanitizes_stac_dataset_ids() {
        assert_eq!(cache_dir_name("DigitalCoast_DAV:id_542"), "DigitalCoast_DAV_id_542");
        assert_eq!(cache_dir_name("NJ_SouthernNJ_2018"), "NJ_SouthernNJ_2018");
        assert_eq!(cache_dir_name("a/b\\c:d*e?f"), "a_b_c_d_e_f");
        assert!(!cache_dir_name("...").is_empty());
    }
}
