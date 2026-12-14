//! Rasters published as cloud-optimised GeoTIFFs (COG), found through a STAC API search, a static
//! STAC catalogue, or their place on a fixed grid, read by HTTP range over the place only (a window
//! of each file, not the file) and reprojected to the map's Web Mercator grid by the runner script
//! (tools/cog_raster.py, GDAL through rasterio). Elevation models (surface and terrain), imagery.
//! Several files over the place make one mosaic, newest first; older ones fill only what newer ones
//! leave empty.

use sources_core::reproject::{self, Runner};
use sources_core::template::fill;
use sources_core::Got;
use map::claims::matches;
use map::gx::P;
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::{merc, Proj};
use map::raster::{Band, Raster};
use anyhow::{bail, Context, Result};
use sources_core::net::NetMap;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::process::Command;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// each layer: files of one product, giving one or more bands
    layers: Vec<Layer>,
    /// a band computed as the difference of two others: [name, a, b] gives name = a - b
    #[serde(default)]
    difference: Option<[String; 3]>,
    /// ground metres per pixel asked for (the product's own resolution)
    pixel_m: f64,
    /// the largest grid side (px) read at once; a larger square is an error, not a silent cut
    max_px: usize,
    /// more no-data in the first band than this share: no coverage here
    max_nodata_share: f64,
    script: String,
    python: String,
    packages: Vec<(String, String)>,
    /// how box corners are reprojected (grid items only)
    #[serde(default)]
    reproject: Option<Runner>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    items: Items,
    /// the item's asset to read: a pattern on asset keys (see `claims::matches`: `*_0.5_2056_5728.tif`)
    #[serde(default)]
    asset: Option<String>,
    /// names of the bands read, in order
    bands: Vec<String>,
    /// the file's band numbers they come from (1-based); 1, 2, ... when absent
    #[serde(default)]
    source_bands: Vec<usize>,
    /// GDAL resampling: bilinear for continuous values (elevation), nearest for classes
    resampling: String,
    /// a value in the file meaning no data, besides the file's own nodata tag
    #[serde(default)]
    nodata: Option<f64>,
    /// files read at most over a place; more is an error
    max_files: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
enum Items {
    /// a STAC API answering items over a lon/lat box: `url` with {s} {w} {n} {e}, followed through
    /// `rel: next` links for at most `max_pages` pages
    Api {
        url: String,
        max_pages: usize,
        /// a tile's identity (template on the item's properties and `id`, see las_tiles `fill`):
        /// editions of one tile share it and only the greatest `edition` is read; absent: every item
        #[serde(default)]
        key: Option<String>,
        /// orders items: the greatest is read first
        edition: String,
    },
    /// a static STAC catalogue: its child collections whose href matches `child`, those whose
    /// spatial extent reaches the place, newest (end of temporal extent) first; their items whose
    /// bbox reaches the place
    Static {
        catalog: String,
        child: String,
        /// item documents fetched at most (each collection's item links are fetched to read their
        /// boxes): more is an error
        max_items: usize,
        /// items named by their map sheet: their boxes come from their names, no item is fetched
        #[serde(default)]
        sheets: Option<Sheets>,
    },
    /// files named by their place on a square grid in EPSG `crs`: `url` with {x} {y}, the cell's
    /// south-west corner (a multiple of `size`), or {xi} {yi}, the same corner counted in cells
    Grid { crs: u32, size: f64, url: String },
    /// a tile catalogue answering GeoJSON features over a lon/lat box (a WFS GetFeature): `url` with
    /// {s} {w} {n} {e}; each feature's `link` property is its file (`prefix` put before a link
    /// written without a scheme), newest `edition` first
    Catalogue { url: String, link: String, #[serde(default)] prefix: String, edition: String },
    /// files listed in a public bucket under prefixes named by the place's UTM cell (listing.rs)
    Listing(crate::listing::Listing),
}

/// A national map-sheet grid as data: sheets `width` x `height` in EPSG `crs`, the first row's top
/// at `top` and column 0's left edge at `left`; a sheet is named by two row letters (from `letters`,
/// counted from `first_row`) and its column number. An item `<sheet>_<scale>_<row><col>` is one cell
/// of the sheet cut into `whole / scale` cells a side, rows and columns counted from 1 (north-west).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sheets {
    crs: u32,
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    letters: String,
    first_row: String,
    whole: f64,
    /// the file beside the item document: the item's href with `.json` replaced by this
    asset_ext: String,
}

impl Sheets {
    /// the item's box [minx, miny, maxx, maxy] in `crs`, from its name
    fn cell(&self, name: &str) -> Option<[f64; 4]> {
        let mut it = name.split('_');
        let (sheet, scale, rc) = (it.next()?, it.next()?.parse::<f64>().ok()?, it.next()?);
        let pos = |c: char| self.letters.find(c);
        let row_of = |t: &str| -> Option<usize> {
            let mut c = t.chars();
            Some(pos(c.next()?)? * self.letters.len() + pos(c.next()?)?)
        };
        let row = row_of(sheet.get(..2)?)?.checked_sub(row_of(&self.first_row)?)?;
        let col: f64 = sheet.get(2..)?.parse().ok()?;
        let n = self.whole / scale;
        let half = rc.len() / 2;
        let (r, c): (f64, f64) = (rc.get(..half)?.parse().ok()?, rc.get(half..)?.parse().ok()?);
        let (cw, ch) = (self.width / n, self.height / n);
        let x0 = self.left + col * self.width + (c - 1.0) * cw;
        let y1 = self.top - row as f64 * self.height - (r - 1.0) * ch;
        Some([x0, y1 - ch, x0 + cw, y1])
    }
}

fn intersects(b: &[f64], (s, w, n, e): (f64, f64, f64, f64)) -> bool {
    b.len() >= 4 && !(b[0] > e || b[2] < w || b[1] > n || b[3] < s)
}

fn bbox_of(v: &Value) -> Vec<f64> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default()
}

/// an href relative to the document it was read from
fn join(base: &str, href: &str) -> String {
    if href.contains("://") {
        return href.to_string();
    }
    let dir = &base[..base.rfind('/').map(|i| i + 1).unwrap_or(0)];
    let mut parts: Vec<&str> = dir.trim_end_matches('/').split('/').collect();
    for seg in href.split('/') {
        match seg {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// the item's asset url for the layer
fn asset(item: &Value, base: &str, pat: &str) -> Result<String> {
    let assets = item["assets"].as_object().context("item without assets")?;
    let (_, a) = assets.iter().find(|(k, _)| matches(Some(k), pat)).with_context(|| format!("item {} has no asset {pat} (has {:?})", item["id"], assets.keys().collect::<Vec<_>>()))?;
    Ok(join(base, a["href"].as_str().context("asset without href")?))
}

/// the files of a layer over the box, in order of preference
fn files(m: &Manifest, p: &Params, l: &Layer, bbox: (f64, f64, f64, f64), cache: &std::path::Path) -> Result<(Vec<String>, String)> {
    let (s, w, n, e) = bbox;
    let pat = || l.asset.as_deref().with_context(|| format!("{}: a STAC layer needs `asset`", m.id));
    match &l.items {
        Items::Api { url, max_pages, key, edition } => {
            let first = url.replace("{s}", &s.to_string()).replace("{w}", &w.to_string()).replace("{n}", &n.to_string()).replace("{e}", &e.to_string());
            let (items, _) = net::cached_json_index(&cache.join(format!("search_{}.json", net::hash8(&first))), || {
                let mut all = vec![];
                let mut next = Some(first.clone());
                let mut pages = 0;
                while let Some(u) = next.take() {
                    pages += 1;
                    if pages > *max_pages {
                        bail!("more than {max_pages} pages of items over the place");
                    }
                    let j = net::get_json_named(&u)?;
                    all.extend(j["features"].as_array().with_context(|| format!("no features in the answer to {u}"))?.iter().cloned());
                    next = j["links"].as_array().and_then(|ls| ls.iter().find(|l| l["rel"] == "next")).and_then(|l| l["href"].as_str()).map(String::from);
                }
                Ok(Value::Array(all))
            })?;
            let get = |it: &Value| {
                let it = it.clone();
                move |k: &str| if k == "id" { Some(it["id"].clone()) } else { it["properties"].get(k).cloned() }
            };
            // (edition, key, url): the greatest edition per key
            let mut best: BTreeMap<String, (String, String)> = BTreeMap::new();
            for (i, it) in items.as_array().cloned().unwrap_or_default().iter().enumerate() {
                let g = get(it);
                let ed = fill(edition, &g)?;
                let k = match key {
                    Some(t) => fill(t, &g)?,
                    None => format!("{i}"),
                };
                let href = asset(it, &first, pat()?)?;
                if best.get(&k).is_none_or(|(e0, _)| cmp_edition(&ed, e0).is_gt()) {
                    best.insert(k, (ed, href));
                }
            }
            let mut v: Vec<(String, String)> = best.into_values().collect();
            v.sort_by(|a, b| cmp_edition(&b.0, &a.0));
            let note = format!("{} item(s)", v.len());
            Ok((v.into_iter().map(|x| x.1).collect(), note))
        }
        Items::Static { catalog, child, max_items, sheets } => {
            let (cat, _) = net::cached_json_index(&cache.join(format!("catalog_{}.json", net::hash8(catalog))), || net::get_json_named(catalog))?;
            let kids: Vec<String> = cat["links"].as_array().context("catalogue without links")?.iter().filter(|x| x["rel"] == "child").filter_map(|x| x["href"].as_str()).filter(|h| matches(Some(h), child)).map(|h| join(catalog, h)).collect();
            let cols: Vec<(String, Value)> = kids
                .net_map(|u| Ok((u.clone(), net::cached_json(&cache.join(format!("col_{}.json", net::hash8(u))), || net::get_json_named(u))?.0)))
                .into_iter()
                .collect::<Result<_>>()?;
            // collections reaching the place, newest first (the end of their temporal extent)
            let mut hits: Vec<(String, String, Vec<String>)> = cols
                .iter()
                .filter(|(_, c)| c["extent"]["spatial"]["bbox"].as_array().is_some_and(|bs| bs.iter().any(|b| intersects(&bbox_of(b), bbox))))
                .map(|(u, c)| {
                    let end = c["extent"]["temporal"]["interval"][0][1].as_str().or_else(|| c["extent"]["temporal"]["interval"][0][0].as_str()).unwrap_or("").to_string();
                    let items = c["links"].as_array().map(|ls| ls.iter().filter(|x| x["rel"] == "item").filter_map(|x| x["href"].as_str()).map(|h| join(u, h)).collect()).unwrap_or_default();
                    (end, u.clone(), items)
                })
                .collect();
            hits.sort_by(|a, b| b.0.cmp(&a.0));
            if let Some(g) = sheets {
                return by_sheet(p, g, &hits, bbox);
            }
            let n_items: usize = hits.iter().map(|h| h.2.len()).sum();
            if n_items > *max_items {
                bail!("{} collections reach the place with {n_items} items, more than {max_items} to read", hits.len());
            }
            let mut out = vec![];
            for (_, _, items) in &hits {
                let docs: Vec<(String, Value)> = items
                    .net_map(|u| Ok((u.clone(), net::cached_json(&cache.join(format!("item_{}.json", net::hash8(u))), || net::get_json_named(u))?.0)))
                    .into_iter()
                    .collect::<Result<_>>()?;
                for (u, it) in docs {
                    if intersects(&bbox_of(&it["bbox"]), bbox) {
                        out.push(asset(&it, &u, pat()?)?);
                    }
                }
            }
            let note = format!("{} collection(s) reach the place: {}", hits.len(), hits.iter().map(|h| h.1.rsplit('/').nth(3).unwrap_or(&h.1).to_string()).collect::<Vec<_>>().join(", "));
            Ok((out, note))
        }
        Items::Grid { crs, size, url } => {
            let r = p.reproject.as_ref().with_context(|| format!("{}: grid items need `reproject`", m.id))?;
            let (x0, y0, x1, y1) = reproject::bboxes_to(r, &[bbox], *crs)?[0];
            let mut out = vec![];
            let mut y = (y0 / size).floor() * size;
            while y < y1 {
                let mut x = (x0 / size).floor() * size;
                while x < x1 {
                    out.push(url.replace("{xi}", &format!("{:.0}", x / size)).replace("{yi}", &format!("{:.0}", y / size)).replace("{x}", &format!("{x:.0}")).replace("{y}", &format!("{y:.0}")));
                    x += size;
                }
                y += size;
            }
            let note = format!("{} grid cell(s)", out.len());
            Ok((out, note))
        }
        Items::Catalogue { url, link, prefix, edition } => {
            let q = url.replace("{s}", &s.to_string()).replace("{w}", &w.to_string()).replace("{n}", &n.to_string()).replace("{e}", &e.to_string());
            let (j, _) = net::cached_json_index(&cache.join(format!("catalogue_{}.json", net::hash8(&q))), || net::get_json_named(&q))?;
            let mut feats: Vec<&Value> = j["features"].as_array().with_context(|| format!("no features in the answer to {q}"))?.iter().collect();
            feats.sort_by(|a, b| b["properties"][edition].to_string().cmp(&a["properties"][edition].to_string()));
            let out: Vec<String> = feats.iter().filter_map(|f| f["properties"][link].as_str()).map(|h| if h.contains("://") { h.to_string() } else { format!("{prefix}{h}") }).collect();
            let note = format!("{} catalogue tile(s)", out.len());
            Ok((out, note))
        }
        Items::Listing(li) => {
            let r = p.reproject.as_ref().with_context(|| format!("{}: listed items need `reproject`", m.id))?;
            crate::listing::files(li, r, pat()?, bbox)
        }
    }
}

/// the files of collections whose items are map-sheet cells: the cells over the place, read from
/// the item names, newest collection first; the note names the collections that gave files and the
/// newest one's end date (flown=, the end of its capture)
fn by_sheet(p: &Params, g: &Sheets, hits: &[(String, String, Vec<String>)], bbox: (f64, f64, f64, f64)) -> Result<(Vec<String>, String)> {
    let r = p.reproject.as_ref().context("sheet items need `reproject`")?;
    let (x0, y0, x1, y1) = reproject::bboxes_to(r, &[bbox], g.crs)?[0];
    let mut out = vec![];
    let mut used = vec![];
    for (end, col, items) in hits {
        let before = out.len();
        for u in items {
            let stem = u.rsplit('/').next().unwrap_or(u).trim_end_matches(".json");
            if g.cell(stem).is_some_and(|b| intersects(&[b[0], b[1], b[2], b[3]], (y0, x0, y1, x1))) {
                out.push(format!("{}{}", u.trim_end_matches(".json"), g.asset_ext));
            }
        }
        if out.len() > before {
            used.push((end.get(..10).unwrap_or(end).to_string(), col.rsplit('/').nth(3).unwrap_or(col).to_string()));
        }
    }
    let flown = used.first().map(|(e, _)| format!("flown={e} (end of the newest collection's capture); ")).unwrap_or_default();
    Ok((out, format!("{flown}{} collection(s) give files: {}", used.len(), used.iter().map(|u| u.1.as_str()).collect::<Vec<_>>().join(", "))))
}

/// editions compare as numbers when both are, else as text (ISO dates order as text)
fn cmp_edition(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<f64>(), b.parse::<f64>()) {
        (Ok(x), Ok(y)) => x.total_cmp(&y),
        _ => a.cmp(b),
    }
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let bbox = proj.bbox(half);
    let (s, w, n, e) = bbox;
    let (mw, ms) = merc(s, w);
    let (me, mn) = merc(n, e);
    // the map's grid, as the wms adapter makes it: Mercator metres per ground metre here
    let k = 1.0 / proj.lat0.to_radians().cos();
    let res = p.pixel_m * k;
    let (pw, ph) = (((me - mw) / res).ceil() as usize, ((mn - ms) / res).ceil() as usize);
    if pw > p.max_px || ph > p.max_px {
        bail!("{}: {pw}x{ph} px exceeds {} px a side", m.id, p.max_px);
    }
    let gbox = [mw, mn - ph as f64 * res, mw + pw as f64 * res, mn];
    let cache = net::cache_root().join(&m.id);
    let mut layers = vec![];
    let mut names: Vec<String> = vec![];
    let mut notes = vec![];
    for l in &p.layers {
        let (urls, note) = files(m, &p, l, bbox, &cache)?;
        if urls.len() > l.max_files {
            bail!("{}: {} files over the place, more than {}", m.id, urls.len(), l.max_files);
        }
        notes.push(note);
        if urls.is_empty() {
            return Ok(Got::Nothing(format!("no files over the place ({})", notes.join("; "))));
        }
        let bands: Vec<usize> = if l.source_bands.is_empty() { (1..=l.bands.len()).collect() } else { l.source_bands.clone() };
        if bands.len() != l.bands.len() {
            bail!("{}: {} band names for {} source bands", m.id, l.bands.len(), bands.len());
        }
        names.extend(l.bands.iter().cloned());
        layers.push(serde_json::json!({"urls": urls, "bands": bands, "resampling": l.resampling, "nodata": l.nodata}));
    }
    let job = serde_json::json!({"merc": gbox, "width": pw, "height": ph, "layers": layers});
    let h = net::hash8(&job.to_string());
    let out_path = cache.join(format!("{h}.f32"));
    let (bytes, hit) = net::cached_derived(&out_path, || {
        if net::offline() {
            bail!("{}: raster not cached and offline", m.id);
        }
        sources_core::python::ensure(&p.python, &p.packages)?;
        std::fs::create_dir_all(&cache)?;
        let job_path = cache.join(format!("{h}.job.json"));
        let tmp = cache.join(format!("{h}.out"));
        std::fs::write(&job_path, job.to_string())?;
        let script = map::defs::root().join(&p.script);
        let o = Command::new(&p.python).arg(&script).arg(&job_path).arg(&tmp).output().with_context(|| format!("running {}", script.display()))?;
        let _ = std::fs::remove_file(&job_path);
        if !o.status.success() {
            bail!("{} failed: {}", p.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
        }
        let b = std::fs::read(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(b)
    })?;
    if bytes.len() != names.len() * pw * ph * 4 {
        bail!("{}: {} bytes from {}, expected {} bands of {pw}x{ph}", m.id, bytes.len(), p.script, names.len());
    }
    let mut data: Vec<Vec<f32>> = bytes.chunks(pw * ph * 4).map(|c| c.chunks(4).map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]])).collect()).collect();
    if let Some([name, a, b]) = &p.difference {
        let ia = names.iter().position(|x| x == a).with_context(|| format!("{}: no band {a}", m.id))?;
        let ib = names.iter().position(|x| x == b).with_context(|| format!("{}: no band {b}", m.id))?;
        let d: Vec<f32> = data[ia].iter().zip(&data[ib]).map(|(x, y)| x - y).collect();
        data.push(d);
        names.push(name.clone());
    }
    let empty = data[0].iter().filter(|x| !x.is_finite()).count();
    if empty as f64 > p.max_nodata_share * (pw * ph) as f64 {
        return Ok(Got::Nothing(format!("{empty} of {} pixels have no data ({})", pw * ph, notes.join("; "))));
    }
    Ok(Got::Raster(
        Raster { source: m.raster_name(), bands: names, w: pw, h: ph, data: data.into_iter().map(Band::F32).collect(), merc: gbox, proj: *proj, shift: P { x: 0.0, y: 0.0 } },
        hit,
        notes.join("; "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relative_hrefs_and_editions() {
        assert_eq!(join("https://b/x/catalog.json", "./a/c/collection.json"), "https://b/x/a/c/collection.json");
        assert_eq!(join("https://b/x/a/c/collection.json", "./T_1.json"), "https://b/x/a/c/T_1.json");
        assert_eq!(join("https://b/x/a/c/collection.json", "../d.json"), "https://b/x/a/d.json");
        assert_eq!(join("https://b/x/i.json", "https://o/f.tif"), "https://o/f.tif");
        assert!(cmp_edition("10", "9").is_gt());
        assert!(cmp_edition("2025-01-01T00:00:00Z", "2019-01-01T00:00:00Z").is_gt());
    }

    #[test]
    fn map_sheet_cells_from_item_names() {
        // the grid of sources/ortho_nz_linz.json; BP32_1000_4921's corners in the LINZ item
        // (nz-imagery wellington/hutt-city_2025_0.075m) reproject to 1765600..1766080 E,
        // 5442720..5443440 N
        let m: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../sources/ortho_nz_linz.json")).unwrap()).unwrap();
        let g: Sheets = serde_json::from_value(m["params"]["layers"][0]["items"]["sheets"].clone()).unwrap();
        let b = g.cell("BP32_1000_4921").unwrap();
        let want = [1_765_600.0, 5_442_720.0, 1_766_080.0, 5_443_440.0];
        assert!(b.iter().zip(want).all(|(a, w)| (a - w).abs() < 1.0), "{b:?}");
        assert!(g.cell("notasheet").is_none());
    }
}
