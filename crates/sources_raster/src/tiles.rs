//! High-resolution orthophotos by discovery: imagery services found in the ArcGIS catalogue (and
//! their siblings in the publisher's folder: other years), either tiled in Web Mercator or image
//! services that render any window on request. A service's stated resolution says nothing about its
//! real detail, so each is probed: an image at the target resolution has real detail when the part
//! of it the image at half that resolution cannot explain is a large enough share of its own
//! variation. The newest flight with real detail at the target resolution is used. Hosts named in
//! the manifest (commercial imagery resold through proxies, reference basemaps) are never used.
//! A flight's date is read from an image service's raster catalogue where it has a date field the
//! manifest names; else the year in the service's name stands for it, and the note says so.

use sources_core::catalogue::{search_items, Search};
use sources_core::Got;
use map::gx::P;
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::{merc, tile_bbox, tile_of, tiles_covering, Proj};
use map::raster::{Band, Raster};
use anyhow::{bail, Context, Result};
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    search: Search,
    /// finest ground resolution needed, metres per pixel
    target_m: f64,
    /// share of a level's variation its parent must not explain for it to count as real detail
    detail_gain_min: f64,
    /// tiles probed around the centre (offset in tiles, along both diagonals)
    probe_spread: u32,
    tile_px: u32,
    /// Web Mercator origin of the standard tiling scheme
    origin: [f64; 2],
    /// spatial references accepted as Web Mercator
    wkids: Vec<u64>,
    bands: Vec<String>,
    max_tiles: usize,
    /// the deepest zoom considered
    max_zoom: u32,
    /// metres an origin may differ from the standard one
    origin_tol: f64,
    /// a 4-digit number in this range in a service's name is its flight year, where no catalogue
    /// date field says when it was flown
    years: [u32; 2],
    /// date fields of image service raster catalogues that hold when each raster was flown
    #[serde(default)]
    date_fields: Vec<String>,
    /// services on these hosts are never used
    not_hosts: Vec<String>,
    /// largest image (px a side) asked of an image service at once
    export_max_px: u32,
    /// when no service has real detail at the target resolution, halvings of it also tried
    coarser_steps: u32,
}

fn svc_info(url: &str, cache: &std::path::Path) -> Result<Value> {
    let path = cache.join("svc").join(format!("{}.json", net::hash8(url)));
    Ok(net::cached_json(&path, || {
        let v = net::get_json(&format!("{url}?f=json")).with_context(|| format!("reading imagery service {url}"))?;
        if v.get("error").is_some() {
            bail!("{url}: {}", v["error"]);
        }
        Ok(v)
    })?
    .0)
}

/// the services in the same folder of the same server (other years of the same imagery)
fn siblings(url: &str, cache: &std::path::Path) -> Result<Vec<String>> {
    let Some(i) = url.find("/rest/services/") else { return Ok(vec![]) };
    let base = &url[..i + "/rest/services/".len()];
    let rest = &url[base.len()..];
    let parts: Vec<&str> = rest.split('/').collect();
    let folder = if parts.len() >= 3 { parts[0] } else { "" };
    let list_url = format!("{base}{folder}");
    let path = cache.join("folders").join(format!("{}.json", net::hash8(&list_url)));
    let (v, _) = net::cached_json(&path, || net::get_json(&format!("{list_url}?f=json")).with_context(|| format!("listing folder {list_url}")))?;
    Ok(v["services"]
        .as_array()
        .map(|a| a.iter().filter_map(|s| Some(format!("{base}{}/{}", s["name"].as_str()?, s["type"].as_str()?))).filter(|u| u.ends_with("MapServer") || u.ends_with("ImageServer")).collect())
        .unwrap_or_default())
}

fn get_tile(url: &str, z: u32, x: u32, y: u32, cache: &std::path::Path) -> Result<Option<image::RgbImage>> {
    let path = cache.join("tiles").join(net::hash8(url)).join(format!("{z}_{x}_{y}"));
    let (b, _) = net::cached_bytes(&path, || Ok(net::get_opt(&format!("{url}/tile/{z}/{y}/{x}"))?.unwrap_or_default()))?;
    if b.is_empty() {
        return Ok(None);
    }
    Ok(Some(image::load_from_memory(&b).with_context(|| format!("tile {z}/{y}/{x} of {url} is not an image"))?.to_rgb8()))
}

fn luma(img: &image::RgbImage) -> Vec<f64> {
    img.pixels().map(|p| (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0).collect()
}

fn std(v: &[f64]) -> f64 {
    let m = v.iter().sum::<f64>() / v.len() as f64;
    (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
}

/// share of a tile's variation not explained by its parent upsampled
fn detail_gain(url: &str, z: u32, x: u32, y: u32, n: u32, cache: &std::path::Path) -> Result<Option<f64>> {
    let (Some(t), Some(pa)) = (get_tile(url, z, x, y, cache)?, get_tile(url, z - 1, x / 2, y / 2, cache)?) else { return Ok(None) };
    Ok(gain(&t, &pa, (x % 2) * n / 2, (y % 2) * n / 2, n))
}

/// an image service's picture of a Web Mercator window [w, s, e, n], n x n px
fn export(url: &str, b: [f64; 4], n: u32, cache: &std::path::Path) -> Result<Option<image::RgbImage>> {
    let q = format!("{url}/exportImage?bbox={},{},{},{}&bboxSR=3857&imageSR=3857&size={n},{n}&format=jpgpng&f=image", b[0], b[1], b[2], b[3]);
    let path = cache.join("export").join(net::hash8(url)).join(net::hash8(&q));
    let (bytes, _) = net::cached_bytes(&path, || Ok(net::get_opt(&q)?.unwrap_or_default()))?;
    if bytes.is_empty() {
        return Ok(None);
    }
    Ok(image::load_from_memory(&bytes).ok().map(|i| i.to_rgb8()))
}

/// detail of an image service around a Web Mercator point: the n px window at `res` (Mercator m/px)
/// against the window twice as wide at half the resolution
fn export_gain(url: &str, c: (f64, f64), res: f64, n: u32, cache: &std::path::Path) -> Result<Option<f64>> {
    let h = res * n as f64 / 2.0;
    let (Some(t), Some(pa)) = (export(url, [c.0 - h, c.1 - h, c.0 + h, c.1 + h], n, cache)?, export(url, [c.0 - 2.0 * h, c.1 - 2.0 * h, c.0 + 2.0 * h, c.1 + 2.0 * h], n, cache)?) else { return Ok(None) };
    Ok(gain(&t, &pa, n / 4, n / 4, n))
}

/// the share of an image's variation not explained by its parent (the same ground at half the
/// resolution, the image's quarter starting at (ox, oy) of it)
fn gain(t: &image::RgbImage, pa: &image::RgbImage, ox: u32, oy: u32, n: u32) -> Option<f64> {
    if t.width() != n || pa.width() != n || t.height() != n || pa.height() != n {
        return None;
    }
    let (lt, lp) = (luma(t), luma(pa));
    let mut diff = Vec::with_capacity(lt.len());
    for j in 0..n {
        for i in 0..n {
            let fx = ox as f64 + (i as f64 + 0.5) / 2.0 - 0.5;
            let fy = oy as f64 + (j as f64 + 0.5) / 2.0 - 0.5;
            let (x0, y0) = (fx.floor().max(0.0) as u32, fy.floor().max(0.0) as u32);
            let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
            let (ax, ay) = (fx - x0 as f64, fy - y0 as f64);
            let g = |x: u32, y: u32| lp[(y * n + x) as usize];
            let up = g(x0, y0) * (1.0 - ax) * (1.0 - ay) + g(x1, y0) * ax * (1.0 - ay) + g(x0, y1) * (1.0 - ax) * ay + g(x1, y1) * ax * ay;
            diff.push(lt[(j * n + i) as usize] - up);
        }
    }
    let s = std(&lt);
    (s > 0.0).then(|| std(&diff) / s)
}

/// when an image service's rasters at a Web Mercator point were flown: the newest date in the
/// first of `fields` its raster catalogue has as a date field
fn catalogue_date(url: &str, info: &Value, fields: &[String], at: (f64, f64), cache: &std::path::Path) -> Result<Option<crate::flown::Day>> {
    let has = |f: &str| info["fields"].as_array().is_some_and(|a| a.iter().any(|x| x["name"].as_str() == Some(f) && x["type"].as_str() == Some("esriFieldTypeDate")));
    let Some(f) = fields.iter().find(|f| has(f)) else { return Ok(None) };
    let q = format!("{url}/query?geometry={:.2},{:.2}&geometryType=esriGeometryPoint&inSR=3857&spatialRel=esriSpatialRelIntersects&outFields={f}&returnGeometry=false&f=json", at.0, at.1);
    let path = cache.join("dates").join(format!("{}.json", net::hash8(&q)));
    let (v, _) = net::cached_json(&path, || net::get_json(&q).with_context(|| format!("raster catalogue of {url}")))?;
    Ok(v["features"].as_array().into_iter().flatten().filter_map(|x| crate::flown::parse(&x["attributes"][f.as_str()], "epoch_ms")).max())
}

fn year(s: &str, range: [u32; 2]) -> u32 {
    let b = s.as_bytes();
    (0..b.len().saturating_sub(3)).filter_map(|i| {
        let w = &s[i..i + 4];
        let ok = w.chars().all(|c| c.is_ascii_digit()) && (i == 0 || !b[i - 1].is_ascii_digit()) && (i + 4 >= b.len() || !b[i + 4].is_ascii_digit());
        ok.then(|| w.parse::<u32>().ok()).flatten()
    })
    .filter(|y| (range[0]..=range[1]).contains(y))
    .max()
    .unwrap_or(0)
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let cache = net::cache_root().join("discover").join(&m.id);
    let k = proj.lat0.to_radians().cos();
    let world = 2.0 * p.origin[1];
    // the coarsest zoom whose ground resolution reaches the target
    let z = (0..=p.max_zoom).find(|z| world / (p.tile_px as f64 * (1u64 << z) as f64) * k <= p.target_m).context("target resolution")?;
    let choice_path = cache.join(format!("choice_{:.3}_{:.3}_z{z}_export_steps.json", proj.lat0, proj.lon0));
    // Mercator metres per pixel at the target ground resolution
    let res = p.target_m / k;
    let banned = |u: &str| p.not_hosts.iter().any(|h| u.split('/').nth(2).is_some_and(|host| host == h || host.ends_with(&format!(".{h}"))));
    let (choice, _) = net::cached_json_index(&choice_path, || {
        let items = search_items(&p.search, proj.lat0, proj.lon0, &m.id)?;
        let mut svcs: BTreeSet<String> = BTreeSet::new();
        for it in &items {
            let u = it["url"].as_str().unwrap_or("").trim_end_matches('/').to_string();
            if u.ends_with("MapServer") || u.ends_with("ImageServer") {
                svcs.insert(u);
            }
        }
        let mut dead: Vec<String> = vec![];
        let sib: Vec<Result<Vec<String>>> = svcs.par_iter().map(|u| siblings(u, &cache)).collect();
        for s in sib {
            match s {
                Ok(v) => svcs.extend(v),
                Err(e) => dead.push(format!("{e:#}")),
            }
        }
        let mut seen = BTreeSet::new();
        let svcs: Vec<String> = svcs.into_iter().filter(|u| seen.insert(u.replace("http://", "https://")) && !banned(u)).collect();
        let (mx, my) = merc(proj.lat0, proj.lon0);
        // per service: the median detail gain at the target resolution and at each coarser step
        let probed: Vec<Result<Option<(String, Vec<Option<f64>>, &str, Option<crate::flown::Day>)>>> = svcs
            .par_iter()
            .map(|u| {
                let v = svc_info(u, &cache)?;
                // an image service without a Web Mercator tile cache renders the window asked for;
                // only a picture (three or more 8-bit bands) is imagery, not an elevation or index
                if u.ends_with("ImageServer") && v["tileInfo"]["lods"].as_array().map_or(true, |l| l.is_empty()) {
                    if v["bandCount"].as_u64().unwrap_or(0) < 3 || v["pixelType"].as_str() != Some("U8") {
                        return Ok(None);
                    }
                    let mut by_step = vec![];
                    for step in 0..=p.coarser_steps {
                        let r = res * (1u64 << step) as f64;
                        let sp = p.probe_spread as f64 * p.tile_px as f64 * r;
                        let mut gains = vec![];
                        for (dx, dy) in [(0.0, 0.0), (sp, sp), (-sp, -sp), (sp, -sp), (-sp, sp)] {
                            match export_gain(u, (mx + dx, my + dy), r, p.tile_px, &cache)? {
                                Some(g) => gains.push(g),
                                None if dx == 0.0 => return Ok(None),
                                None => {}
                            }
                        }
                        gains.sort_by(|a, b| a.total_cmp(b));
                        by_step.push(Some(gains[gains.len() / 2]));
                    }
                    let date = catalogue_date(u, &v, &p.date_fields, (mx, my), &cache)?;
                    return Ok(Some((u.clone(), by_step, "export", date)));
                }
                let ti = &v["tileInfo"];
                let wkid = ti["spatialReference"]["latestWkid"].as_u64().or(ti["spatialReference"]["wkid"].as_u64()).unwrap_or(0);
                if !p.wkids.contains(&wkid) || ti["rows"].as_u64() != Some(p.tile_px as u64) {
                    return Ok(None);
                }
                let ox = ti["origin"]["x"].as_f64().unwrap_or(0.0);
                let oy = ti["origin"]["y"].as_f64().unwrap_or(0.0);
                if (ox - p.origin[0]).abs() > p.origin_tol || (oy - p.origin[1]).abs() > p.origin_tol {
                    return Ok(None);
                }
                let ext = &v["fullExtent"];
                let inside = ext["xmin"].as_f64().is_some_and(|a| a <= mx) && ext["xmax"].as_f64().is_some_and(|a| a >= mx) && ext["ymin"].as_f64().is_some_and(|a| a <= my) && ext["ymax"].as_f64().is_some_and(|a| a >= my);
                if !inside {
                    return Ok(None);
                }
                let mut by_step = vec![];
                for step in 0..=p.coarser_steps {
                    let zs = z - step;
                    let has_z = ti["lods"].as_array().is_some_and(|l| l.iter().any(|x| x["level"].as_u64() == Some(zs as u64)));
                    if !has_z {
                        by_step.push(None);
                        continue;
                    }
                    let (cx, cy) = tile_of(proj.lat0, proj.lon0, zs);
                    let sp = p.probe_spread as i64;
                    let mut gains = vec![];
                    for (dx, dy) in [(0i64, 0i64), (sp, sp), (-sp, -sp), (sp, -sp), (-sp, sp)] {
                        if let Some(g) = detail_gain(u, zs, (cx as i64 + dx) as u32, (cy as i64 + dy) as u32, p.tile_px, &cache)? {
                            gains.push(g);
                        }
                    }
                    gains.sort_by(|a, b| a.total_cmp(b));
                    by_step.push(gains.get(gains.len() / 2).copied());
                }
                Ok(by_step.iter().any(|g| g.is_some()).then(|| (u.clone(), by_step, "tile", None)))
            })
            .collect();
        let mut ok = vec![];
        let mut all = vec![];
        for r in probed {
            let r = match r {
                Ok(r) => r,
                Err(e) => {
                    dead.push(format!("{e:#}"));
                    continue;
                }
            };
            if let Some((u, gains, mode, date)) = r {
                all.push(json!({"url": u, "gain_by_step": gains, "mode": mode, "flown": date.map(|d| d.to_string())}));
                // the finest resolution with real detail
                if let Some((step, g)) = gains.iter().enumerate().find_map(|(i, g)| g.filter(|g| *g >= p.detail_gain_min).map(|g| (i as u32, g))) {
                    // the flight: the catalogue's date, else the year in the name
                    let flown = match date {
                        Some(d) => format!("flown={d} (raster catalogue)"),
                        None => match year(&u, p.years) {
                            0 => "flown=unknown (no catalogue date, no year in the service name)".to_string(),
                            y => format!("flown={y} (the year in the service name)"),
                        },
                    };
                    ok.push((date.map(|d| d.y as u32).unwrap_or_else(|| year(&u, p.years)), step, u, g, mode, flown));
                }
            }
        }
        ok.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(b.3.total_cmp(&a.3)).then(a.2.cmp(&b.2)));
        Ok(json!({"chosen": ok.first().map(|x| x.2.clone()), "step": ok.first().map(|x| x.1), "mode": ok.first().map(|x| x.4), "flown": ok.first().map(|x| x.5.clone()), "probed": all, "services": svcs.len(), "unreachable": dead}))
    })?;
    let Some(url) = choice["chosen"].as_str().map(String::from) else {
        return Ok(Got::Nothing(format!("{} imagery services found; none with real detail at {} m or up to {} halvings coarser", choice["services"], p.target_m, p.coarser_steps)));
    };
    let step = choice["step"].as_u64().unwrap_or(0) as u32;
    let (z, res) = (z - step, res * (1u64 << step) as f64);
    let bbox = proj.bbox(half);
    if choice["mode"].as_str() == Some("export") {
        return export_area(m, &p, &url, proj, bbox, res, &cache, &choice);
    }
    mosaic(m, &p.bands, p.tile_px, p.max_tiles, proj, bbox, z, |x, y| get_tile(&url, z, x, y, &cache), format!("{}; {url} at zoom {z}; {} candidate(s) unreachable", choice["flown"].as_str().unwrap_or(""), choice["unreachable"].as_array().map(|a| a.len()).unwrap_or(0)))
}

/// the Web Mercator tiles over a box at zoom z, joined into one raster; a missing tile fails
#[allow(clippy::too_many_arguments)]
pub(super) fn mosaic(m: &Manifest, band_names: &[String], tile_px: u32, max_tiles: usize, proj: &Proj, bbox: (f64, f64, f64, f64), z: u32, get: impl Fn(u32, u32) -> Result<Option<image::RgbImage>> + Sync, note: String) -> Result<Got> {
    let tiles = tiles_covering(bbox, z);
    if tiles.len() > max_tiles {
        bail!("{}: {} tiles needed, more than {}", m.id, tiles.len(), max_tiles);
    }
    // the tile under the place first: none there, the service does not cover this place, and the
    // rest is not asked for
    let (cx, cy) = tile_of(proj.lat0, proj.lon0, z);
    if get(cx, cy)?.is_none() {
        return Ok(Got::Nothing(format!("no tile under the place at zoom {z}")));
    }
    let (x0, y0) = (tiles.iter().map(|t| t.0).min().unwrap(), tiles.iter().map(|t| t.1).min().unwrap());
    let (x1, y1) = (tiles.iter().map(|t| t.0).max().unwrap(), tiles.iter().map(|t| t.1).max().unwrap());
    let n = tile_px as usize;
    let (w, h) = (((x1 - x0 + 1) as usize) * n, ((y1 - y0 + 1) as usize) * n);
    let got: Vec<Result<((u32, u32), Option<image::RgbImage>)>> = tiles.par_iter().map(|&(x, y)| Ok(((x, y), get(x, y)?))).collect();
    let mut bands = vec![vec![0u8; w * h]; 3];
    let mut missing = 0;
    for g in got {
        let ((x, y), img) = g?;
        let Some(img) = img else {
            missing += 1;
            continue;
        };
        if img.width() as usize != n || img.height() as usize != n {
            bail!("{}: tile {z}/{x}/{y} is {}x{} px, not {n}", m.id, img.width(), img.height());
        }
        let (ox, oy) = (((x - x0) as usize) * n, ((y - y0) as usize) * n);
        for (i, j, px) in img.enumerate_pixels() {
            let o = (oy + j as usize) * w + ox + i as usize;
            for c in 0..3 {
                bands[c][o] = px[c];
            }
        }
    }
    // no tile at all: the service does not cover this place (a coverage box is coarser than a
    // country's border); some tiles only: a gap in the mosaic, which is an error
    if missing == tiles.len() {
        return Ok(Got::Nothing(format!("no tiles over the place at zoom {z}")));
    }
    if missing > 0 {
        bail!("{}: {missing} of {} tiles missing over the place", m.id, tiles.len());
    }
    let (s, wl, _, _) = tile_bbox(x0, y1, z);
    let (_, _, nn, e) = tile_bbox(x1, y0, z);
    let (mw, ms) = merc(s, wl);
    let (me, mn) = merc(nn, e);
    Ok(Got::Raster(Raster { source: m.raster_name(), bands: band_names.to_vec(), w, h, data: bands.into_iter().map(Band::U8).collect(), merc: [mw, ms, me, mn], proj: *proj, shift: P { x: 0.0, y: 0.0 } }, true, note))
}

/// the place from an image service: the Mercator window over it at the target resolution, asked
/// for in pieces no larger than the service is asked to render at once
#[allow(clippy::too_many_arguments)]
fn export_area(m: &Manifest, p: &Params, url: &str, proj: &Proj, bbox: (f64, f64, f64, f64), res: f64, cache: &std::path::Path, choice: &Value) -> Result<Got> {
    let (mw, ms) = merc(bbox.0, bbox.1);
    let (me, mn) = merc(bbox.2, bbox.3);
    let n = p.export_max_px as usize;
    let (w, h) = (((me - mw) / res).ceil() as usize, ((mn - ms) / res).ceil() as usize);
    let (cols, rows) = (w.div_ceil(n), h.div_ceil(n));
    let pieces: Vec<(usize, usize)> = (0..rows).flat_map(|j| (0..cols).map(move |i| (i, j))).collect();
    let got: Vec<Result<((usize, usize), Option<image::RgbImage>)>> = pieces
        .par_iter()
        .map(|&(i, j)| {
            let (x0, y1) = (mw + (i * n) as f64 * res, mn - (j * n) as f64 * res);
            Ok(((i, j), export(url, [x0, y1 - n as f64 * res, x0 + n as f64 * res, y1], n as u32, cache)?))
        })
        .collect();
    let (wf, hf) = (cols * n, rows * n);
    let mut bands = vec![vec![0u8; wf * hf]; 3];
    for g in got {
        let ((i, j), img) = g?;
        let img = img.with_context(|| format!("{}: piece {i},{j} of {url} is missing", m.id))?;
        if img.width() as usize != n || img.height() as usize != n {
            bail!("{}: piece {i},{j} of {url} came back {}x{}, not {n}x{n}", m.id, img.width(), img.height());
        }
        for (x, y, px) in img.enumerate_pixels() {
            let o = (j * n + y as usize) * wf + i * n + x as usize;
            for c in 0..3 {
                bands[c][o] = px[c];
            }
        }
    }
    let merc_box = [mw, mn - (hf as f64) * res, mw + (wf as f64) * res, mn];
    Ok(Got::Raster(
        Raster { source: m.raster_name(), bands: p.bands.clone(), w: wf, h: hf, data: bands.into_iter().map(Band::U8).collect(), merc: merc_box, proj: *proj, shift: P { x: 0.0, y: 0.0 } },
        true,
        format!("{}; {url} rendered at {:.3} m/px; {} candidate(s) unreachable", choice["flown"].as_str().unwrap_or(""), res * proj.lat0.to_radians().cos(), choice["unreachable"].as_array().map(|a| a.len()).unwrap_or(0)),
    ))
}
