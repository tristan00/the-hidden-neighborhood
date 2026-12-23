use anyhow::{bail, Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::{json, Value};
use sources_core::manifest::Manifest;
use sources_core::{net::{self, NetMap}, Got};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

fn default_format() -> String {
    "panoramax".into()
}

fn default_max_fetch_s() -> f64 {
    30.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default = "default_format")]
    format: String,
    search: String,
    limit: usize,
    max_pages: usize,
    image: String,
    outer: f64,
    max_photos: usize,
    #[serde(default = "default_max_fetch_s")]
    max_fetch_s: f64,
}

#[derive(Clone, Deserialize)]
struct Pic {
    id: String,
    drive: String,
    day: String,
    lat: f64,
    lon: f64,
    url: String,
    #[serde(default)]
    heading: Option<f64>,
}

fn num_val(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|x| x.is_finite())
}

fn str_or_num(v: &Value) -> Option<String> {
    v.as_str().map(String::from).or_else(|| v.as_i64().map(|i| i.to_string())).or_else(|| v.as_u64().map(|u| u.to_string()))
}

fn heading_val(v: &Value) -> Option<f64> {
    num_val(v).filter(|h| (0.0..=360.0).contains(h))
}

fn push_kartaview_page(j: &Value, image: &str, all: &mut Vec<Value>) -> bool {
    let Some(fs) = j["result"]["data"].as_array() else { return false };
    for f in fs {
        let (Some(id), Some(lat), Some(lon)) = (str_or_num(&f["id"]), num_val(&f["lat"]), num_val(&f["lng"])) else { continue };
        let non_empty_str = |k: &str| f.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty());
        let url = non_empty_str(image).or_else(|| non_empty_str("fileurlProc")).or_else(|| non_empty_str("fileurlLTh")).or_else(|| non_empty_str("imageLthUrl")).unwrap_or("");
        let day: String = f["shotDate"].as_str().or_else(|| f["dateAdded"].as_str()).unwrap_or("").chars().take(10).collect();
        if day.starts_with("0000") {
            continue;
        }
        let drive = str_or_num(&f["sequenceId"]).unwrap_or_else(|| id.clone());
        let heading = heading_val(&f["heading"]);
        all.push(json!({"id": id, "drive": drive, "day": day, "lat": lat, "lon": lon, "url": url, "heading": heading}));
    }
    !fs.is_empty() && (j["hasMoreData"].as_bool() == Some(true) || j["result"]["hasMoreData"].as_bool() == Some(true))
}

fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

fn is_non_street_wikimedia(pg: &Value, meta: &Value) -> bool {
    let mut combined = String::new();
    for s in [
        pg["title"].as_str(),
        meta["Categories"]["value"].as_str(),
        meta["ImageDescription"]["value"].as_str(),
        meta["ObjectName"]["value"].as_str(),
    ]
    .into_iter()
    .flatten()
    {
        combined.push(' ');
        combined.push_str(&strip_html(s).to_ascii_lowercase());
    }
    const PHRASES: &[&str] = &[
        "interior",
        "indoor",
        "indoors",
        "inside the",
        "inside of",
        "dining room",
        "bar counter",
        "cafe counter",
        "coffee counter",
        "countertop",
        "seating area",
        "table setting",
        "on a table",
        "menu board",
        "chalkboard menu",
        "drink menu",
        "food menu",
        "restaurant menu",
        "pint of",
        "glass of",
        "cup of",
        "mug of",
        "plate of",
        "bowl of",
        "slice of",
        "ice cream",
    ];
    if PHRASES.iter().any(|p| combined.contains(p)) {
        return true;
    }
    const WORDS: &[&str] = &[
        "menu", "kitchen", "dish", "meal", "platter", "breakfast", "brunch", "lunch", "dinner", "appetizer", "entree", "dessert", "salad", "sandwich", "burger", "pizza", "ramen", "taco", "sushi", "pasta", "noodle", "soup", "steak", "fries", "cake", "cupcake", "pastry", "croissant", "donut", "doughnut", "latte", "espresso", "cappuccino", "macchiato", "cocktail", "buffet",
    ];
    combined
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| !w.is_empty() && WORDS.contains(&w))
}

fn push_wikimedia_page(j: &Value, all: &mut Vec<Value>) -> Option<String> {
    let pages = j["query"]["pages"].as_object()?;
    for pg in pages.values() {
        let Some(info) = pg["imageinfo"].as_array().and_then(|a| a.first()) else { continue };
        let Some(url) = info["thumburl"].as_str().or_else(|| info["url"].as_str()) else { continue };
        let low = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
        if [".svg", ".pdf", ".ogg", ".ogv", ".webm", ".djvu", ".mid", ".tif", ".tiff"].iter().any(|ext| low.ends_with(ext)) {
            continue;
        }
        let meta = &info["extmetadata"];
        if is_non_street_wikimedia(pg, meta) {
            continue;
        }
        let lat = pg["coordinates"].get(0).and_then(|c| num_val(&c["lat"])).or_else(|| num_val(&meta["GPSLatitude"]["value"]));
        let lon = pg["coordinates"].get(0).and_then(|c| num_val(&c["lon"])).or_else(|| num_val(&meta["GPSLongitude"]["value"]));
        let (Some(lat), Some(lon)) = (lat, lon) else { continue };
        let day: String = info["timestamp"].as_str().unwrap_or("").chars().take(10).collect();
        let id = str_or_num(&pg["pageid"]).or_else(|| pg["title"].as_str().map(String::from)).unwrap_or_default();
        let drive = meta["Artist"]["value"].as_str().filter(|s| !s.is_empty()).unwrap_or(&id).to_string();
        let heading = heading_val(&meta["GPSImgDirection"]["value"]);
        all.push(json!({"id": id, "drive": drive, "day": day, "lat": lat, "lon": lon, "url": url, "heading": heading}));
    }
    let cont = j["continue"].as_object()?;
    let mut parts: Vec<String> = vec![];
    for (k, v) in cont {
        if let Some(s) = str_or_num(v) {
            parts.push(format!("{}={}", net::urlenc(k), net::urlenc(&s)));
        }
    }
    (!parts.is_empty()).then(|| parts.join("&"))
}

fn train_usable<'a>(pics: &'a [Pic], proj: &Proj) -> Vec<(&'a Pic, [f64; 2])> {
    pics.iter()
        .filter(|p| !p.id.is_empty() && !net::is_holdout_photo(&p.id) && !p.url.is_empty() && !p.day.is_empty())
        .map(|p| {
            let c = proj.fwd(p.lat, p.lon);
            (p, [c.x, c.y])
        })
        .collect()
}

fn count_kept_in_map(all: &[Value], proj: &Proj, half: f64) -> usize {
    let pics: Vec<Pic> = all.iter().filter_map(|r| serde_json::from_value(r.clone()).ok()).collect();
    train_usable(&pics, proj)
        .into_iter()
        .filter(|(_, q)| q[0].abs() <= half && q[1].abs() <= half)
        .count()
}

fn list(p: &Params, proj: &Proj, half: f64, cache: &std::path::Path, deadline: Instant) -> Result<Vec<Pic>> {
    let (s, w, n, e) = proj.bbox(half * p.outer);
    let (lat, lon) = proj.inv(geo::Coord { x: 0.0, y: 0.0 });
    let radius = match p.format.as_str() {
        "wikimedia" => ((half * p.outer).ceil() as u64).clamp(1, 10000),
        "kartaview" => ((half * p.outer).ceil() as u64).clamp(1, 500),
        _ => (half * p.outer).ceil() as u64,
    };
    let first = p
        .search
        .replace("{w}", &w.to_string())
        .replace("{s}", &s.to_string())
        .replace("{e}", &e.to_string())
        .replace("{n}", &n.to_string())
        .replace("{lat}", &format!("{lat:.5}"))
        .replace("{lon}", &format!("{lon:.5}"))
        .replace("{radius}", &radius.to_string())
        .replace("{limit}", &p.limit.to_string());
    let path = cache.join(format!("list_{}.json", net::hash8(&first)));
    let mut partial: Option<Vec<Value>> = None;
    let res = net::cached_json(&path, || {
        let (mut all, mut next, mut pages) = (vec![], Some(first.replace("{page}", "1")), 0);
        while let Some(u) = next.take() {
            pages += 1;
            if pages > p.max_pages {
                eprintln!("{first}: more than {} pages of pictures over the place; the first {} are kept", p.max_pages, p.max_pages);
                break;
            }
            if Instant::now() >= deadline {
                if !all.is_empty() {
                    eprintln!("street_photos: fetch budget ({:.1}s) exceeded on page {pages}; using {} pictures listed so far", p.max_fetch_s, all.len());
                    partial = Some(all);
                    return Err(anyhow::anyhow!("street_photos fetch budget exceeded"));
                }
                if pages > 1 {
                    break;
                }
                bail!("street_photos fetch budget ({:.1}s) exceeded", p.max_fetch_s);
            }
            if pages > 1 && p.format == "wikimedia" {
                std::thread::sleep(Duration::from_millis(250));
            }
            let j = match net::get_json_named(&u) {
                Ok(j) => j,
                Err(err) if !all.is_empty() => {
                    eprintln!("street_photos: page {pages} failed ({err:#}); using {} pictures listed so far", all.len());
                    partial = Some(all);
                    return Err(err);
                }
                Err(err) => return Err(err),
            };
            match p.format.as_str() {
                "panoramax" => {
                    let fs = j["features"].as_array().with_context(|| format!("no features in {}", net::excerpt(j.to_string().as_bytes())))?;
                    for f in fs {
                        let c = &f["geometry"]["coordinates"];
                        let props = &f["properties"];
                        let day: String = props["datetime"].as_str().unwrap_or("").chars().take_while(|c| *c != 'T').collect();
                        let heading = heading_val(&props["view:azimuth"])
                            .or_else(|| heading_val(&props["pers:azimuth"]))
                            .or_else(|| heading_val(&props["exif"]["Exif.GPSInfo.GPSImgDirection"]));
                        all.push(json!({"id": f["id"], "drive": f["collection"], "day": day, "lat": c[1], "lon": c[0], "url": f["assets"][&p.image]["href"], "heading": heading}));
                    }
                    if !fs.is_empty() {
                        next = j["links"].as_array().and_then(|ls| ls.iter().find(|l| l["rel"] == "next")).and_then(|l| l["href"].as_str()).map(String::from);
                    }
                }
                "kartaview" => {
                    if push_kartaview_page(&j, &p.image, &mut all) {
                        let cand = first.replace("{page}", &(pages + 1).to_string());
                        if cand != u {
                            next = Some(cand);
                        }
                    }
                }
                "wikimedia" => {
                    if let Some(qs) = push_wikimedia_page(&j, &mut all) {
                        let sep = if first.contains('?') { '&' } else { '?' };
                        let cand = format!("{first}{sep}{qs}");
                        if cand != u {
                            next = Some(cand);
                        }
                    }
                }
                x => bail!("street_photos format must be panoramax, kartaview or wikimedia, not {x}"),
            }
            if p.max_photos > 0 && count_kept_in_map(&all, proj, half) >= p.max_photos {
                break;
            }
        }
        Ok(Value::Array(all))
    });
    let arr = match res {
        Ok((v, _)) => v.as_array().context("picture list cache")?.clone(),
        Err(_) if partial.is_some() => partial.unwrap(),
        Err(err) => return Err(err),
    };
    Ok(arr.into_iter().filter_map(|r| serde_json::from_value(r).ok()).collect())
}

fn stride_pick(all: Vec<(Pic, [f64; 2])>, max: usize) -> Vec<(Pic, [f64; 2])> {
    if all.len() <= max {
        return all;
    }
    let stride = all.len().div_ceil(max.max(1)).max(1);
    all.into_iter().step_by(stride).take(max).collect()
}

fn keep(pics: Vec<Pic>, proj: &Proj, half: f64, max: usize) -> Vec<(Pic, [f64; 2])> {
    let mut inner_by_drive: BTreeMap<String, Vec<(Pic, [f64; 2])>> = BTreeMap::new();
    let mut outer_by_drive: BTreeMap<String, Vec<(Pic, [f64; 2])>> = BTreeMap::new();
    for (p, q) in train_usable(&pics, proj) {
        if q[0].abs() <= half && q[1].abs() <= half {
            inner_by_drive.entry(p.drive.clone()).or_default().push((p.clone(), q));
        } else {
            outer_by_drive.entry(p.drive.clone()).or_default().push((p.clone(), q));
        }
    }
    let inner_all: Vec<(Pic, [f64; 2])> = inner_by_drive.into_values().flatten().collect();
    if inner_all.len() >= max {
        return stride_pick(inner_all, max);
    }
    let mut kept = inner_all;
    let rem = max.saturating_sub(kept.len());
    if rem > 0 {
        let outer_all: Vec<(Pic, [f64; 2])> = outer_by_drive.into_values().flatten().collect();
        kept.extend(stride_pick(outer_all, rem));
    }
    kept
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{}: params", m.id))?;
    let cache = net::cache_root().join(&m.id);
    std::fs::create_dir_all(&cache)?;
    let deadline = Instant::now() + Duration::from_secs_f64(p.max_fetch_s.max(1.0));
    let kept = keep(list(&p, proj, half, &cache, deadline)?, proj, half, p.max_photos);
    if kept.is_empty() {
        return Ok(Got::Nothing("no train-split street picture in this area".into()));
    }
    let mut to_dl = vec![];
    let mut all_hit = true;
    for (pic, _) in &kept {
        let img = cache.join(format!("{}.jpg", net::hash8(&pic.id)));
        if !net::is_fresh(&img, net::Ttl::Data) {
            all_hit = false;
            to_dl.push((pic.url.clone(), img));
        }
    }
    let mut dl_failed = 0usize;
    let mut first_err = None;
    if !to_dl.is_empty() {
        for res in to_dl.net_map(|(url, img)| {
            if Instant::now() >= deadline {
                anyhow::bail!("photo download budget exceeded");
            }
            net::download(url, img)
        }) {
            if let Err(e) = res {
                dl_failed += 1;
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    let mut claims = vec![];
    for (Pic { id, drive, day, heading, .. }, q) in kept {
        let img = cache.join(format!("{}.jpg", net::hash8(&id)));
        if !img.exists() {
            continue;
        }
        let mut attrs = BTreeMap::new();
        attrs.insert("image_path".into(), json!(img.display().to_string()));
        attrs.insert("photo_id".into(), json!(id));
        attrs.insert("day".into(), json!(day));
        attrs.insert("drive".into(), json!(drive));
        if let Some(h) = heading {
            attrs.insert("heading".into(), json!(h));
        }
        claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: id, kind: "street_photo_raw".into(), geom: Geom::Point(geo::Coord { x: q[0], y: q[1] }), attrs, priority: m.priority, attrs_only: false });
    }
    if claims.is_empty() {
        if let Some(e) = first_err {
            return Err(e);
        }
        return Ok(Got::Nothing("no picture could be downloaded".into()));
    }
    let n = claims.len();
    let note = if dl_failed > 0 {
        format!("{n} train-split pictures fetched ({dl_failed} download(s) skipped)")
    } else {
        format!("{n} train-split pictures fetched")
    };
    Ok(Got::Claims(claims, all_hit, note))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kartaview_and_wikimedia_responses() {
        let kv = json!({
            "result": {
                "data": [{
                    "id": "40523736",
                    "sequenceId": "439578",
                    "shotDate": "2017-06-01 16:24:11.000",
                    "lat": "40.702667",
                    "lng": "-73.950231",
                    "heading": "135.5",
                    "fileurlLTh": "https://storage4.openstreetcam.org/lth.jpg",
                    "imageLthUrl": "https://cdn.kartaview.org/lth.jpg"
                }]
            },
            "hasMoreData": true
        });
        let mut out = vec![];
        assert!(push_kartaview_page(&kv, "imageLthUrl", &mut out));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["day"], "2017-06-01");
        assert_eq!(out[0]["url"], "https://cdn.kartaview.org/lth.jpg");
        assert_eq!(out[0]["heading"], 135.5);

        let wm = json!({
            "query": {
                "pages": {
                    "46527718": {
                        "pageid": 46527718,
                        "title": "File:UCM3.jpg",
                        "imageinfo": [{
                            "timestamp": "2016-01-21T19:13:20Z",
                            "thumburl": "https://upload.wikimedia.org/thumb.jpg",
                            "extmetadata": {
                                "GPSLatitude": {"value": "40.699678"},
                                "GPSLongitude": {"value": "-73.949708"},
                                "Artist": {"value": "User1"}
                            }
                        }]
                    },
                    "46527719": {
                        "pageid": 46527719,
                        "title": "File:Cafe_latte_on_counter.jpg",
                        "imageinfo": [{
                            "timestamp": "2020-05-12T10:00:00Z",
                            "thumburl": "https://upload.wikimedia.org/food.jpg",
                            "extmetadata": {
                                "GPSLatitude": {"value": "45.5593"},
                                "GPSLongitude": {"value": "-122.6423"},
                                "Categories": {"value": "Coffeehouses|Interior views"}
                            }
                        }]
                    },
                    "46527720": {
                        "pageid": 46527720,
                        "title": "File:Chalkboard_menu_at_bakery.jpg",
                        "imageinfo": [{
                            "timestamp": "2020-05-12T10:00:00Z",
                            "thumburl": "https://upload.wikimedia.org/menu.jpg",
                            "extmetadata": {
                                "GPSLatitude": {"value": "45.5594"},
                                "GPSLongitude": {"value": "-122.6424"},
                                "ImageDescription": {"value": "<p>Pastry menu inside the shop</p>"}
                            }
                        }]
                    }
                }
            }
        });
        let mut wm_out = vec![];
        assert!(push_wikimedia_page(&wm, &mut wm_out).is_none());
        assert_eq!(wm_out.len(), 1);
        assert_eq!(wm_out[0]["day"], "2016-01-21");
        assert_eq!(wm_out[0]["url"], "https://upload.wikimedia.org/thumb.jpg");
    }

    #[test]
    fn keep_uses_whole_map_deterministic_train_holdout_split() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let proj = Proj::new(40.0, -83.0);
        let p_in = proj.inv(geo::Coord { x: 10.0, y: 10.0 });
        let p_out = proj.inv(geo::Coord { x: 300.0, y: 0.0 });
        let ids: Vec<String> = (1..=40).map(|i| format!("photo_{i}")).collect();
        let train_ids: Vec<&String> = ids.iter().filter(|id| !net::is_holdout_photo(id)).collect();
        let holdout_ids: Vec<&String> = ids.iter().filter(|id| net::is_holdout_photo(id)).collect();
        assert!(!train_ids.is_empty() && !holdout_ids.is_empty());
        assert_eq!(net::is_holdout_photo("46527718"), net::is_holdout_photo("commons_46527718"));
        let pics: Vec<Value> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let (lat, lon) = if i % 2 == 0 { p_in } else { p_out };
                json!({"id": id, "drive": "d1", "day": "2024-01-01", "lat": lat, "lon": lon, "url": format!("https://x/{id}.jpg")})
            })
            .collect();
        let expected_in_map = pics
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 2 == 0 && !net::is_holdout_photo(&ids[*i]))
            .count();
        assert_eq!(count_kept_in_map(&pics, &proj, 100.0), expected_in_map);
        let typed: Vec<Pic> = pics.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
        let kept = keep(typed, &proj, 100.0, 100);
        assert_eq!(kept.len(), train_ids.len());
        for (p, _) in &kept {
            assert!(!net::is_holdout_photo(&p.id));
        }
    }

    #[test]
    fn street_photos_manifests_parse_budget() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let wm: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/street_photos_wikimedia.json")).unwrap()).unwrap();
        let wp: Params = serde_json::from_value(wm.params).unwrap();
        assert_eq!(wp.limit, 250);
        assert_eq!(wp.max_pages, 3);
        assert!((wp.max_fetch_s - 30.0).abs() < 1e-6);

        let pm: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/street_photos.json")).unwrap()).unwrap();
        let pp: Params = serde_json::from_value(pm.params).unwrap();
        assert!((pp.max_fetch_s - 30.0).abs() < 1e-6);
    }
}
