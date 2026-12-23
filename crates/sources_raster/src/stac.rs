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
    layers: Vec<Layer>,
    #[serde(default)]
    difference: Option<[String; 3]>,
    pixel_m: f64,
    max_px: usize,
    max_nodata_share: f64,
    script: String,
    python: String,
    packages: Vec<(String, String)>,
    #[serde(default)]
    reproject: Option<Runner>,
    #[serde(default)]
    legend: Option<crate::classes::Legend>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    items: Items,
    #[serde(default)]
    asset: Option<String>,
    bands: Vec<String>,
    #[serde(default)]
    source_bands: Vec<usize>,
    resampling: String,
    #[serde(default)]
    nodata: Option<f64>,
    max_files: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "kind", rename_all = "snake_case")]
enum Items {
    Api {
        url: String,
        max_pages: usize,
        #[serde(default)]
        key: Option<String>,
        edition: String,
    },
    Static {
        catalog: String,
        child: String,
        max_items: usize,
        #[serde(default)]
        sheets: Option<Sheets>,
    },
    Grid { crs: u32, size: f64, url: String },
    Catalogue { url: String, link: String, #[serde(default)] prefix: String, edition: String },
    Listing(crate::listing::Listing),
}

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
    asset_ext: String,
}

impl Sheets {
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

fn asset(item: &Value, base: &str, pat: &str) -> Result<String> {
    let assets = item["assets"].as_object().context("item without assets")?;
    let (_, a) = assets.iter().find(|(k, _)| matches(Some(k), pat)).with_context(|| format!("item {} has no asset {pat} (has {:?})", item["id"], assets.keys().collect::<Vec<_>>()))?;
    Ok(join(base, a["href"].as_str().context("asset without href")?))
}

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
                        eprintln!("{first}: more than {max_pages} pages of items over the place; the first {max_pages} are kept");
                        break;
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
            let mut n_items = 0;
            let n_all: usize = hits.iter().map(|h| h.2.len()).sum();
            hits.retain(|h| {
                n_items += h.2.len();
                n_items - h.2.len() == 0 || n_items <= *max_items
            });
            if n_all > *max_items {
                eprintln!("{} collection(s) reach the place with {n_all} items, more than {max_items}: the newest {} are read", hits.len(), hits.len());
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
            let (x0, y0, x1, y1) = if *crs == 4326 {
                (w, s, e, n)
            } else {
                let r = p.reproject.as_ref().with_context(|| format!("{}: grid items need `reproject`", m.id))?;
                reproject::bboxes_to(r, &[bbox], *crs)?[0]
            };
            let mut out = vec![];
            let mut y = (y0 / size).floor() * size;
            while y < y1 {
                let mut x = (x0 / size).floor() * size;
                while x < x1 {
                    let (ix, iy) = (x.round() as i64, y.round() as i64);
                    let ns = if iy >= 0 { "N" } else { "S" };
                    let ew = if ix >= 0 { "E" } else { "W" };
                    let u = url
                        .replace("{xi}", &format!("{:.0}", x / size))
                        .replace("{yi}", &format!("{:.0}", y / size))
                        .replace("{x}", &format!("{x:.0}"))
                        .replace("{y}", &format!("{y:.0}"))
                        .replace("{ns}", ns)
                        .replace("{ew}", ew)
                        .replace("{lat02}", &format!("{:02}", iy.abs()))
                        .replace("{lon03}", &format!("{:03}", ix.abs()));
                    out.push(u);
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
    let k = 1.0 / proj.lat0.to_radians().cos();
    let res = (p.pixel_m * k).max((me - mw).max(mn - ms) / p.max_px as f64);
    let (pw, ph) = (((me - mw) / res).ceil() as usize, ((mn - ms) / res).ceil() as usize);
    let gbox = [mw, mn - ph as f64 * res, mw + pw as f64 * res, mn];
    let cache = net::cache_root().join(&m.id);
    let mut layers = vec![];
    let mut names: Vec<String> = vec![];
    let mut notes = vec![];
    for l in &p.layers {
        let (urls, note) = files(m, &p, l, bbox, &cache)?;
        let urls: Vec<String> = if urls.len() > l.max_files {
            eprintln!("{}: {} files over the place, more than {}: the first {} are read", m.id, urls.len(), l.max_files, l.max_files);
            urls.into_iter().take(l.max_files).collect()
        } else {
            urls
        };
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
        let mut cmd = Command::new(&p.python);
        cmd.arg(&script).arg(&job_path).arg(&tmp);
        let o = match sources_core::python::run_command_timeout(&mut cmd, std::time::Duration::from_secs(net::def().core_timeout_s), &p.script) {
            Ok(o) => o,
            Err(e) => {
                let _ = std::fs::remove_file(&job_path);
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        };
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
    let band_data: Vec<Band> = if let Some(leg) = &p.legend {
        let (cls, unread) = crate::classes::decode(&m.id, leg, &data)?;
        notes.push(format!("{unread} of {} pixels match no legend entry", pw * ph));
        names = vec!["class".into()];
        vec![Band::F32(cls)]
    } else {
        data.into_iter().map(Band::F32).collect()
    };
    Ok(Got::Raster(
        Raster { source: m.raster_name(), bands: names, w: pw, h: ph, data: band_data, merc: gbox, proj: *proj, shift: P { x: 0.0, y: 0.0 } },
        hit,
        notes.join("; "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worldcover_and_copernicus_manifests_format_grid_cells_and_legends() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let wc: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/land_cover_esa_worldcover.json")).unwrap()).unwrap();
        let wc_p: Params = serde_json::from_value(wc.params.clone()).unwrap();
        let cache = std::env::temp_dir();
        let (urls, _) = files(&wc, &wc_p, &wc_p.layers[0], (-33.87, 151.20, -33.86, 151.21), &cache).unwrap();
        assert_eq!(urls, vec!["https://esa-worldcover.s3.eu-central-1.amazonaws.com/v200/2021/map/ESA_WorldCover_10m_2021_v200_S36E150_Map.tif"]);
        let (urls_tx, _) = files(&wc, &wc_p, &wc_p.layers[0], (33.19, -96.62, 33.20, -96.61), &cache).unwrap();
        assert_eq!(urls_tx, vec!["https://esa-worldcover.s3.eu-central-1.amazonaws.com/v200/2021/map/ESA_WorldCover_10m_2021_v200_N33W099_Map.tif"]);
        assert!(wc_p.legend.is_some());
    }
}
