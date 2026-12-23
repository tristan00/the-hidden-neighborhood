use map::schema::Map;
use sources::net;
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use super::{Photo, Service};

fn default_max_fetch_s() -> f64 {
    30.0
}

fn default_max_batches() -> usize {
    6
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommonsDef {
    frame_mm: [f64; 2],
    pano_aspect: f64,
    titles_per_request: usize,
    #[serde(default = "default_max_fetch_s")]
    max_fetch_s: f64,
    #[serde(default = "default_max_batches")]
    max_batches: usize,
}

fn exif<'a>(meta: &'a [Value], name: &str) -> Option<&'a Value> {
    meta.iter().find(|m| m["name"] == name).map(|m| &m["value"])
}

fn num(v: &Value) -> Option<f64> {
    if let Some(x) = v.as_f64() {
        return Some(x);
    }
    let s = v.as_str()?;
    match s.split_once('/') {
        Some((a, b)) => Some(a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?),
        None => s.trim().parse().ok(),
    }
}

fn gps_time(meta: &[Value]) -> Option<String> {
    let date = exif(meta, "GPSDateStamp")?.as_str()?.replace(':', "-");
    let t = exif(meta, "GPSTimeStamp")?;
    let parts: Vec<f64> = match t {
        Value::Array(a) => a.iter().filter_map(num).collect(),
        Value::Object(o) => o.values().filter_map(num).collect(),
        Value::String(s) => s.split(['\n', '*']).filter(|x| !x.trim().is_empty()).filter_map(|x| num(&json!(x))).collect(),
        _ => vec![],
    };
    let [h, m, s] = parts[..] else { return None };
    Some(format!("{date} {:02}:{:02}:{:02}", h as u32, m as u32, s as u32))
}

const MAX_INFO_URL_BYTES: usize = 1800;

fn title_batches<'a>(hits: &'a [Value], info_template: &str, width: &str, max_titles: usize) -> Vec<&'a [Value]> {
    let max_titles = max_titles.max(1);
    let mut batches = vec![];
    let mut start = 0;
    while start < hits.len() {
        let mut end = start;
        let mut joined = String::new();
        while end < hits.len() && end - start < max_titles {
            let t = hits[end]["title"].as_str().unwrap_or("");
            let candidate = if joined.is_empty() { t.to_string() } else { format!("{joined}|{t}") };
            let url_len = info_template.replace("{titles}", &net::urlenc(&candidate)).replace("{width}", width).len();
            if end > start && url_len > MAX_INFO_URL_BYTES {
                break;
            }
            joined = candidate;
            end += 1;
        }
        if end == start {
            end = start + 1;
        }
        batches.push(&hits[start..end]);
        start = end;
    }
    batches
}

fn fetch_info_chunk(svc: &Service, chunk: &[Value], out: &mut Vec<Value>) -> Result<()> {
    if chunk.is_empty() {
        return Ok(());
    }
    let titles: Vec<&str> = chunk.iter().filter_map(|h| h["title"].as_str()).collect();
    let u = svc.info.replace("{titles}", &net::urlenc(&titles.join("|"))).replace("{width}", &svc.image);
    match net::get_json_named(&u) {
        Ok(info) => {
            let pages = info.pointer("/query/pages").and_then(|p| p.as_object()).cloned().unwrap_or_default();
            for h in chunk {
                let page = pages.values().find(|p| p["title"] == h["title"]);
                out.push(json!({"hit": h, "info": page.and_then(|p| p["imageinfo"].get(0)).cloned().unwrap_or(Value::Null)}));
            }
            Ok(())
        }
        Err(e) if chunk.len() > 1 && format!("{e:#}").contains("414") => {
            let mid = chunk.len() / 2;
            fetch_info_chunk(svc, &chunk[..mid], out)?;
            fetch_info_chunk(svc, &chunk[mid..], out)
        }
        Err(e) => Err(e),
    }
}

pub(super) fn list(svc: &Service, map: &Map, cache: &Path) -> Result<BTreeMap<String, Vec<Photo>>> {
    let cd: CommonsDef = map::defs::load("photos_commons")?;
    let m = &map.meta;
    let radius = m.half_size * super::LISTING_WIDEN;
    let search = svc.search.replace("{lat}", &m.lat.to_string()).replace("{lon}", &m.lon.to_string()).replace("{radius}", &format!("{radius:.0}")).replace("{limit}", &svc.limit.to_string());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(cd.max_fetch_s.max(1.0));
    let mut partial: Option<Vec<Value>> = None;
    let res = net::cached_json(&cache.join(format!("list_{}.json", net::hash8(&format!("{search} {}", svc.info)))), || {
        let found = net::get_json_named(&search)?;
        let hits = found.pointer("/query/geosearch").and_then(|x| x.as_array()).cloned().with_context(|| format!("{}: no query.geosearch in {}", svc.id, net::excerpt(found.to_string().as_bytes())))?;
        let holdout_hits: Vec<Value> = hits
            .into_iter()
            .filter(|h| h["pageid"].as_i64().is_none_or(|pid| net::is_holdout_photo(&pid.to_string())))
            .collect();
        let mut out = vec![];
        let mut first_err = None;
        let mut ok_batches = 0usize;
        let mut batches = title_batches(&holdout_hits, &svc.info, &svc.image, cd.titles_per_request);
        if cd.max_batches > 0 {
            batches.truncate(cd.max_batches);
        }
        let n_batches = batches.len();
        for batch in batches {
            if std::time::Instant::now() >= deadline {
                if ok_batches > 0 {
                    partial = Some(out);
                    return Err(anyhow::anyhow!("commons fetch budget exceeded"));
                }
                anyhow::bail!("commons fetch budget exceeded");
            }
            if ok_batches > 0 {
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            match fetch_info_chunk(svc, batch, &mut out) {
                Ok(()) => ok_batches += 1,
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                    if net::check_host(&svc.info).is_err() {
                        break;
                    }
                }
            }
        }
        if n_batches > 0 && ok_batches == 0 {
            if let Some(e) = first_err {
                return Err(e);
            }
        }
        if ok_batches > 0 {
            if let Some(e) = first_err {
                partial = Some(out);
                return Err(e);
            }
        }
        Ok(Value::Array(out))
    });
    let v = match res {
        Ok((v, _)) => v,
        Err(_) if partial.is_some() => Value::Array(partial.unwrap()),
        Err(e) => return Err(e),
    };
    let mut res = BTreeMap::new();
    for (k, e) in v.as_array().context("commons list cache")?.iter().enumerate() {
        let (hit, info) = (&e["hit"], &e["info"]);
        let id = format!("commons_{}", hit["pageid"].as_i64().unwrap_or(k as i64));
        if !net::is_holdout_photo(&id) {
            continue;
        }
        let meta: Vec<Value> = info["metadata"].as_array().cloned().unwrap_or_default();
        let (w, h) = (info["width"].as_f64().unwrap_or(0.0), info["height"].as_f64().unwrap_or(0.0));
        let pano = h > 0.0 && w / h >= cd.pano_aspect;
        let across = if w >= h { cd.frame_mm[0] } else { cd.frame_mm[1] };
        let fov = exif(&meta, "FocalLengthIn35mmFilm").and_then(num).filter(|f| *f > 0.0).map(|f| 2.0 * (across / 2.0 / f).atan().to_degrees());
        let title = hit["title"].as_str().unwrap_or("").to_string();
        let ph = Photo {
            id,
            seq: title.clone(),
            idx: 0,
            lat: hit["lat"].as_f64().unwrap_or(f64::NAN),
            lon: hit["lon"].as_f64().unwrap_or(f64::NAN),
            time: gps_time(&meta).unwrap_or_default(),
            url: if pano { String::new() } else { info["thumburl"].as_str().unwrap_or("").to_string() },
            heading: exif(&meta, "GPSImgDirection").and_then(num),
            fov: fov.unwrap_or(0.0),
            azimuth: None,
            tilt: None,
        };
        res.insert(title, vec![ph]);
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_batches_bounds_encoded_url_length() {
        let tpl = "https://commons.wikimedia.org/w/api.php?action=query&prop=imageinfo&iiprop=url%7Csize%7Cmetadata&iiurlwidth={width}&titles={titles}&format=json";
        let hits: Vec<Value> = (0..50)
            .map(|i| json!({"title": format!("File:Dijon_Rue_de_la_Liberte_Immeuble_historique_facade_numero_{i:03}_20240512.jpg")}))
            .collect();
        let batches = title_batches(&hits, tpl, "1280", 50);
        assert!(batches.len() > 1);
        assert_eq!(batches.iter().map(|b| b.len()).sum::<usize>(), 50);
        for b in batches {
            let titles: Vec<&str> = b.iter().filter_map(|h| h["title"].as_str()).collect();
            let u = tpl.replace("{titles}", &net::urlenc(&titles.join("|"))).replace("{width}", "1280");
            assert!(u.len() <= MAX_INFO_URL_BYTES || b.len() == 1);
        }
    }
}
