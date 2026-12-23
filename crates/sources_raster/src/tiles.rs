use sources_core::catalogue::{search_items, Search};
use sources_core::Got;
use map::gx::P;
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::{merc, tile_bbox, tile_of, tiles_covering, Proj};
use map::raster::{Band, Raster};
use anyhow::{bail, Context, Result};
use sources_core::net::NetMap;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    search: Option<Search>,
    #[serde(default)]
    pinned: Vec<String>,
    target_m: f64,
    detail_gain_min: f64,
    probe_spread: u32,
    tile_px: u32,
    origin: [f64; 2],
    wkids: Vec<u64>,
    bands: Vec<String>,
    max_tiles: usize,
    max_zoom: u32,
    origin_tol: f64,
    years: [u32; 2],
    #[serde(default)]
    date_fields: Vec<String>,
    export_max_px: u32,
    coarser_steps: u32,
    #[serde(default)]
    service_not_words: Vec<String>,
}

fn blocked_word(texts: &[&str], words: &[String]) -> Option<String> {
    net::blocked_layer(texts, words)
}

fn push_val_text(out: &mut String, v: &Value) {
    match v {
        Value::String(s) => {
            if !s.is_empty() {
                out.push(' ');
                out.push_str(s);
            }
        }
        Value::Array(a) => {
            for x in a {
                push_val_text(out, x);
            }
        }
        _ => {}
    }
}

fn item_text(it: &Value) -> String {
    let mut s = String::new();
    for k in ["title", "name", "tags"] {
        push_val_text(&mut s, &it[k]);
    }
    s
}

fn svc_text(u: &str, v: &Value, extra: Option<&str>) -> String {
    let mut s = u.to_string();
    if let Some(e) = extra {
        s.push(' ');
        s.push_str(e);
    }
    for k in ["name", "title", "tags"] {
        push_val_text(&mut s, &v[k]);
    }
    if let Some(doc) = v.get("documentInfo") {
        for k in ["title", "Title", "keywords", "Keywords"] {
            push_val_text(&mut s, &doc[k]);
        }
    }
    s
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
    match image::load_from_memory(&b) {
        Ok(img) => Ok(Some(img.to_rgb8())),
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            Err(e).with_context(|| format!("tile {z}/{y}/{x} of {url} is not an image"))
        }
    }
}

fn luma(img: &image::RgbImage) -> Vec<f64> {
    img.pixels().map(|p| (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0).collect()
}

fn std(v: &[f64]) -> f64 {
    let m = v.iter().sum::<f64>() / v.len() as f64;
    (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
}

fn detail_gain(url: &str, z: u32, x: u32, y: u32, n: u32, cache: &std::path::Path) -> Result<Option<f64>> {
    let (Some(t), Some(pa)) = (get_tile(url, z, x, y, cache)?, get_tile(url, z - 1, x / 2, y / 2, cache)?) else { return Ok(None) };
    Ok(gain(&t, &pa, (x % 2) * n / 2, (y % 2) * n / 2, n))
}

fn export(url: &str, b: [f64; 4], n: u32, cache: &std::path::Path) -> Result<Option<image::RgbImage>> {
    let q = format!("{url}/exportImage?bbox={},{},{},{}&bboxSR=3857&imageSR=3857&size={n},{n}&format=jpgpng&f=image", b[0], b[1], b[2], b[3]);
    let path = cache.join("export").join(net::hash8(url)).join(net::hash8(&q));
    let (bytes, _) = net::cached_bytes(&path, || Ok(net::get_opt(&q)?.unwrap_or_default()))?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let img = image::load_from_memory(&bytes).ok().map(|i| i.to_rgb8());
    if img.is_none() {
        let _ = std::fs::remove_file(&path);
    }
    Ok(img)
}

fn export_gain(url: &str, c: (f64, f64), res: f64, n: u32, cache: &std::path::Path) -> Result<Option<f64>> {
    let h = res * n as f64 / 2.0;
    let (Some(t), Some(pa)) = (export(url, [c.0 - h, c.1 - h, c.0 + h, c.1 + h], n, cache)?, export(url, [c.0 - 2.0 * h, c.1 - 2.0 * h, c.0 + 2.0 * h, c.1 + 2.0 * h], n, cache)?) else { return Ok(None) };
    Ok(gain(&t, &pa, n / 4, n / 4, n))
}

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

fn pick_candidate(
    validate_rgb: bool,
    cands: &[(String, u32, String, String)],
    mut fetch_cand: impl FnMut(&str, u32, &str, &str) -> Result<Got>,
    mut evict: impl FnMut(&str),
) -> (Option<usize>, Got, Vec<(String, String)>) {
    let mut rejected = vec![];
    for (idx, (url, step, mode, flown)) in cands.iter().enumerate() {
        match fetch_cand(url, *step, mode, flown) {
            Ok(Got::Raster(r, hit, note)) => {
                if validate_rgb {
                    if let Err(why) = map::raster::validate_rgb_ortho(&r) {
                        evict(url);
                        rejected.push((url.clone(), why));
                        continue;
                    }
                }
                return (Some(idx), Got::Raster(r, hit, note), rejected);
            }
            Ok(Got::Nothing(why)) => {
                rejected.push((url.clone(), why));
            }
            Ok(other) => return (Some(idx), other, rejected),
            Err(e) => {
                rejected.push((url.clone(), format!("{e:#}")));
            }
        }
    }
    let summary = rejected.iter().map(|(u, w)| format!("{u}: {w}")).collect::<Vec<_>>().join("; ");
    (None, Got::Nothing(format!("{} imagery candidate(s) failed validation or fetch: {summary}", rejected.len())), rejected)
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let cache = net::cache_root().join("discover").join(&m.id);
    let k = proj.lat0.to_radians().cos();
    let world = 2.0 * p.origin[1];
    let z = (0..=p.max_zoom).find(|z| world / (p.tile_px as f64 * (1u64 << z) as f64) * k <= p.target_m).context("target resolution")?;
    let filter_hash = net::hash8(&serde_json::to_string(&(&p.service_not_words, &p.pinned))?);
    let choice_path = cache.join(format!("choice_{:.3}_{:.3}_z{z}_g{:.0}_export_steps_{filter_hash}.json", proj.lat0, proj.lon0, (p.detail_gain_min * 100.0).round()));
    let res = p.target_m / k;
    let (mut choice, _) = net::cached_json_index(&choice_path, || {
        let items = match &p.search {
            Some(s) => search_items(s, proj.lat0, proj.lon0, &m.id)?,
            None => vec![],
        };
        let mut svcs: BTreeSet<String> = BTreeSet::new();
        let mut item_meta: std::collections::BTreeMap<String, String> = Default::default();
        for it in &items {
            let u = it["url"].as_str().unwrap_or("").trim_end_matches('/').to_string();
            if !(u.ends_with("MapServer") || u.ends_with("ImageServer")) {
                continue;
            }
            let meta = item_text(it);
            if blocked_word(&[&u, &meta], &p.service_not_words).is_some() {
                continue;
            }
            item_meta.insert(u.replace("http://", "https://"), meta);
            svcs.insert(u);
        }
        let mut dead: Vec<String> = vec![];
        let sib: Vec<Result<Vec<String>>> = svcs.iter().cloned().collect::<Vec<String>>().net_map(|u| siblings(u, &cache));
        for s in sib {
            match s {
                Ok(v) => svcs.extend(v),
                Err(e) => dead.push(format!("{e:#}")),
            }
        }
        for u in &p.pinned {
            svcs.insert(u.trim_end_matches('/').to_string());
        }
        let mut seen = BTreeSet::new();
        let svcs: Vec<String> = svcs
            .into_iter()
            .filter(|u| seen.insert(u.replace("http://", "https://")))
            .filter(|u| {
                let extra = item_meta.get(&u.replace("http://", "https://")).map(String::as_str).unwrap_or("");
                blocked_word(&[u, extra], &p.service_not_words).is_none()
            })
            .collect();
        let (mx, my) = merc(proj.lat0, proj.lon0);
        let probed: Vec<Result<Option<(String, Vec<Option<f64>>, &str, Option<crate::flown::Day>)>>> = svcs
            .net_map(|u| {
                let v = svc_info(u, &cache)?;
                let extra = item_meta.get(&u.replace("http://", "https://")).map(String::as_str);
                if blocked_word(&[&svc_text(u, &v, extra)], &p.service_not_words).is_some() {
                    return Ok(None);
                }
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
                    let Some(zs) = z.checked_sub(step) else {
                        by_step.push(None);
                        continue;
                    };
                    if zs == 0 {
                        by_step.push(None);
                        continue;
                    }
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
            });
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
                for (step, g) in gains.iter().enumerate().filter_map(|(i, g)| g.filter(|g| *g >= p.detail_gain_min).map(|g| (i as u32, g))) {
                    let flown = match date {
                        Some(d) => format!("flown={d} (raster catalogue)"),
                        None => match year(&u, p.years) {
                            0 => "flown=unknown (no catalogue date, no year in the service name)".to_string(),
                            y => format!("flown={y} (the year in the service name)"),
                        },
                    };
                    ok.push((date.map(|d| d.y as u32).unwrap_or_else(|| year(&u, p.years)), step, u.clone(), g, mode, flown));
                }
            }
        }
        ok.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(b.3.total_cmp(&a.3)).then(a.2.cmp(&b.2)));
        let candidates: Vec<Value> = ok.iter().map(|c| json!({"url": c.2, "step": c.1, "mode": c.4, "flown": c.5})).collect();
        Ok(json!({"chosen": ok.first().map(|x| x.2.clone()), "step": ok.first().map(|x| x.1), "mode": ok.first().map(|x| x.4), "flown": ok.first().map(|x| x.5.clone()), "candidates": candidates, "probed": all, "services": svcs.len(), "unreachable": dead}))
    })?;
    let mut cands: Vec<(String, u32, String, String)> = choice["candidates"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    Some((
                        c["url"].as_str()?.to_string(),
                        c["step"].as_u64().unwrap_or(0) as u32,
                        c["mode"].as_str().unwrap_or("tile").to_string(),
                        c["flown"].as_str().unwrap_or("").to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    if cands.is_empty() {
        if let Some(url) = choice["chosen"].as_str() {
            cands.push((
                url.to_string(),
                choice["step"].as_u64().unwrap_or(0) as u32,
                choice["mode"].as_str().unwrap_or("tile").to_string(),
                choice["flown"].as_str().unwrap_or("").to_string(),
            ));
        }
    }
    cands.retain(|(u, _, _, _)| blocked_word(&[u], &p.service_not_words).is_none());
    if cands.is_empty() {
        return Ok(Got::Nothing(format!("{} imagery services found; none with real detail at {} m or up to {} halvings coarser", choice["services"], p.target_m, p.coarser_steps)));
    }
    let bbox = proj.bbox(half);
    let unreachable_n = choice["unreachable"].as_array().map(|a| a.len()).unwrap_or(0);
    let validate_rgb = m.raster_name() == "ortho";
    let (winner, got, rejected) = pick_candidate(
        validate_rgb,
        &cands,
        |url, step, mode, flown| {
            let (zs, r) = (z - step, res * (1u64 << step) as f64);
            if mode == "export" {
                export_area(m, &p, url, proj, bbox, r, &cache, flown, unreachable_n)
            } else {
                mosaic(m, &p.bands, p.tile_px, p.max_tiles, proj, bbox, zs, |x, y| get_tile(url, zs, x, y, &cache), format!("{flown}; {url} at zoom {zs}; {unreachable_n} candidate(s) unreachable"))
            }
        },
        |url| {
            let h = net::hash8(url);
            let _ = std::fs::remove_dir_all(cache.join("tiles").join(&h));
            let _ = std::fs::remove_dir_all(cache.join("export").join(&h));
        },
    );
    if !rejected.is_empty() && !net::offline() {
        if let Some(idx) = winner {
            let (ref win_url, win_step, ref win_mode, ref win_flown) = cands[idx];
            let kept: Vec<Value> = cands[idx..].iter().map(|(u, s, md, fl)| json!({"url": u, "step": s, "mode": md, "flown": fl})).collect();
            choice["chosen"] = json!(win_url);
            choice["step"] = json!(win_step);
            choice["mode"] = json!(win_mode);
            choice["flown"] = json!(win_flown);
            choice["candidates"] = Value::Array(kept);
            let _ = net::write_atomic(&choice_path, &serde_json::to_vec(&choice)?);
        } else {
            let _ = std::fs::remove_file(&choice_path);
        }
    }
    Ok(got)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn mosaic(m: &Manifest, band_names: &[String], tile_px: u32, max_tiles: usize, proj: &Proj, bbox: (f64, f64, f64, f64), z: u32, get: impl Fn(u32, u32) -> Result<Option<image::RgbImage>> + Sync, note: String) -> Result<Got> {
    let tiles = tiles_covering(bbox, z);
    if tiles.len() > max_tiles {
        bail!("{}: {} tiles needed, more than {}", m.id, tiles.len(), max_tiles);
    }
    let (cx, cy) = tile_of(proj.lat0, proj.lon0, z);
    if get(cx, cy)?.is_none() {
        return Ok(Got::Nothing(format!("no tile under the place at zoom {z}")));
    }
    let (mut x0, mut y0) = (tiles.iter().map(|t| t.0).min().unwrap(), tiles.iter().map(|t| t.1).min().unwrap());
    let (mut x1, mut y1) = (tiles.iter().map(|t| t.0).max().unwrap(), tiles.iter().map(|t| t.1).max().unwrap());
    let n = tile_px as usize;
    let got: Vec<Result<((u32, u32), Option<image::RgbImage>)>> = tiles.net_map(|&(x, y)| Ok(((x, y), get(x, y)?)));
    let mut tile_imgs: std::collections::BTreeMap<(u32, u32), image::RgbImage> = Default::default();
    let mut missing = 0usize;
    for g in got {
        let ((x, y), img) = g?;
        let Some(img) = img else {
            missing += 1;
            continue;
        };
        if img.width() as usize != n || img.height() as usize != n {
            bail!("{}: tile {z}/{x}/{y} is {}x{} px, not {n}", m.id, img.width(), img.height());
        }
        tile_imgs.insert((x, y), img);
    }
    if tile_imgs.is_empty() {
        return Ok(Got::Nothing(format!("no tiles over the place at zoom {z}")));
    }
    while let Some((mx, my)) = (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y))).find(|k| !tile_imgs.contains_key(k)) {
        if mx == cx && my == cy {
            bail!("{}: center tile {z}/{cx}/{cy} missing", m.id);
        }
        let cols = (x1 - x0 + 1) as usize;
        let rows = (y1 - y0 + 1) as usize;
        let drop_x = (mx != cx).then(|| (if mx < cx { mx - x0 + 1 } else { x1 - mx + 1 }) as usize * rows);
        let drop_y = (my != cy).then(|| (if my < cy { my - y0 + 1 } else { y1 - my + 1 }) as usize * cols);
        let cut_x = match (drop_x, drop_y) {
            (Some(dx), Some(dy)) => dx <= dy,
            (Some(_), None) => true,
            _ => false,
        };
        if cut_x {
            if mx < cx { x0 = mx + 1; } else { x1 = mx - 1; }
        } else if my < cy {
            y0 = my + 1;
        } else {
            y1 = my - 1;
        }
    }
    let kept = (x1 - x0 + 1) as usize * (y1 - y0 + 1) as usize;
    if kept * 5 < tiles.len() * 4 {
        bail!("{}: {missing} of {} tiles missing over the place", m.id, tiles.len());
    }
    let (w, h) = (((x1 - x0 + 1) as usize) * n, ((y1 - y0 + 1) as usize) * n);
    let mut bands = vec![vec![0u8; w * h]; 3];
    for (&(x, y), img) in &tile_imgs {
        if x < x0 || x > x1 || y < y0 || y > y1 {
            continue;
        }
        let (ox, oy) = (((x - x0) as usize) * n, ((y - y0) as usize) * n);
        for (i, j, px) in img.enumerate_pixels() {
            let o = (oy + j as usize) * w + ox + i as usize;
            for c in 0..3 {
                bands[c][o] = px[c];
            }
        }
    }
    let mut note = note;
    if kept < tiles.len() {
        note.push_str(&format!("; cropped to {kept} of {} tiles", tiles.len()));
    }
    let (s, wl, _, _) = tile_bbox(x0, y1, z);
    let (_, _, nn, e) = tile_bbox(x1, y0, z);
    let (mw, ms) = merc(s, wl);
    let (me, mn) = merc(nn, e);
    Ok(Got::Raster(Raster { source: m.raster_name(), bands: band_names.to_vec(), w, h, data: bands.into_iter().map(Band::U8).collect(), merc: [mw, ms, me, mn], proj: *proj, shift: P { x: 0.0, y: 0.0 } }, true, note))
}

#[allow(clippy::too_many_arguments)]
fn export_area(m: &Manifest, p: &Params, url: &str, proj: &Proj, bbox: (f64, f64, f64, f64), res: f64, cache: &std::path::Path, flown: &str, unreachable_n: usize) -> Result<Got> {
    let (mw, ms) = merc(bbox.0, bbox.1);
    let (me, mn) = merc(bbox.2, bbox.3);
    let n = p.export_max_px as usize;
    let (w, h) = (((me - mw) / res).ceil() as usize, ((mn - ms) / res).ceil() as usize);
    let (cols, rows) = (w.div_ceil(n), h.div_ceil(n));
    let pieces: Vec<(usize, usize)> = (0..rows).flat_map(|j| (0..cols).map(move |i| (i, j))).collect();
    let got: Vec<Result<((usize, usize), Option<image::RgbImage>)>> = pieces
        .net_map(|&(i, j)| {
            let (x0, y1) = (mw + (i * n) as f64 * res, mn - (j * n) as f64 * res);
            Ok(((i, j), export(url, [x0, y1 - n as f64 * res, x0 + n as f64 * res, y1], n as u32, cache)?))
        });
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
        format!("{flown}; {url} rendered at {:.3} m/px; {unreachable_n} candidate(s) unreachable", res * proj.lat0.to_radians().cos()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_ortho(w: usize, h: usize, px: impl Fn(usize, usize) -> [u8; 3]) -> Raster {
        let mut r = Vec::with_capacity(w * h);
        let mut g = Vec::with_capacity(w * h);
        let mut b = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let [rv, gv, bv] = px(x, y);
                r.push(rv);
                g.push(gv);
                b.push(bv);
            }
        }
        Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w,
            h,
            data: vec![Band::U8(r), Band::U8(g), Band::U8(b)],
            merc: [-50.0, -50.0, 50.0, 50.0],
            proj: Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        }
    }

    #[test]
    fn ortho_manifest_parses_service_not_words_and_filters_thematic() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/ortho.json")).unwrap()).unwrap();
        let p: Params = serde_json::from_value(m.params).unwrap();
        assert!(!p.service_not_words.is_empty());
        assert!(blocked_word(&["https://tiles.arcgis.com/tiles/x/arcgis/rest/services/Countywide_Canopy_Change_2006_2023v3/MapServer"], &p.service_not_words).is_some());
        assert!(blocked_word(&["https://cache.gis.lacounty.gov/cache/rest/services/LACounty_Cache/LACounty_Contours/MapServer"], &p.service_not_words).is_some());
        assert!(blocked_word(&["https://cache.gis.lacounty.gov/cache/rest/services/LACounty_Cache/LACounty_Parcel/MapServer"], &p.service_not_words).is_some());
        let doc = json!({"name": "Layer1", "documentInfo": {"Title": "Urban LandCover Classification", "Keywords": "NDVI, Tree Canopy"}});
        assert!(blocked_word(&[&svc_text("https://example.invalid/Svc/MapServer", &doc, None)], &p.service_not_words).is_some());
        assert!(blocked_word(&["https://cache.gis.lacounty.gov/cache/rest/services/LACounty_Cache/LACounty_Aerial_2014/MapServer"], &p.service_not_words).is_none());
        assert!(blocked_word(&["https://vginmaps.vdem.virginia.gov/arcgis/rest/services/VBMP_Imagery/MostRecentImagery_WGS/MapServer"], &p.service_not_words).is_none());
    }

    #[test]
    fn pick_candidate_rejects_bad_ortho_and_falls_through_evicting_cache() {
        let bad_url = "https://example.invalid/Bad_Mask_2023/MapServer";
        let good_url = "https://example.invalid/LACounty_Aerial_2014/MapServer";
        let cands = vec![
            (bad_url.to_string(), 0, "tile".to_string(), "flown=2023".to_string()),
            (good_url.to_string(), 0, "tile".to_string(), "flown=2014".to_string()),
        ];
        let mut evicted = vec![];
        let (winner, got, rejected) = pick_candidate(
            true,
            &cands,
            |url, _, _, _| {
                if url == bad_url {
                    let r = mk_ortho(64, 64, |x, y| if (x + y) % 5 == 0 { [20, 180, 30] } else { [0, 0, 0] });
                    Ok(Got::Raster(r, true, "bad".into()))
                } else {
                    let r = mk_ortho(64, 64, |x, y| [((x * 17 + y * 5) % 210 + 20) as u8, ((y * 23 + x * 3) % 195 + 25) as u8, (((x ^ y) * 19) % 180 + 15) as u8]);
                    Ok(Got::Raster(r, true, "good".into()))
                }
            },
            |u| evicted.push(u.to_string()),
        );
        assert_eq!(winner, Some(1));
        assert_eq!(evicted, vec![bad_url.to_string()]);
        assert_eq!(rejected.len(), 1);
        assert!(matches!(got, Got::Raster(_, _, ref note) if note == "good"));
    }

    #[test]
    fn mosaic_crops_to_covered_tiles_when_edge_tile_missing() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/ortho_fr_irc.json")).unwrap()).unwrap();
        let proj = Proj::new(46.243, 7.074);
        let bbox = proj.bbox(300.0);
        let z = 18;
        let (cx, cy) = tile_of(proj.lat0, proj.lon0, z);
        let tiles = tiles_covering(bbox, z);
        assert!(tiles.len() >= 9);
        let edge = *tiles.iter().find(|&&(x, y)| (x, y) != (cx, cy)).unwrap();
        let bands = vec!["nir".into(), "red".into(), "green".into()];
        let fill = image::RgbImage::from_pixel(256, 256, image::Rgb([100, 120, 80]));
        let got = mosaic(&m, &bands, 256, 256, &proj, bbox, z, |x, y| {
            if (x, y) == edge { Ok(None) } else { Ok(Some(fill.clone())) }
        }, "test".into()).unwrap();
        match got {
            Got::Raster(r, _, note) => {
                assert!(note.contains("cropped to"), "{note}");
                assert!(r.w * r.h < tiles.len() * 256 * 256);
                assert!((0..r.w * r.h).all(|i| r.data[0].get(i) == 100.0));
            }
            _ => panic!("expected cropped mosaic raster"),
        }
    }
}
