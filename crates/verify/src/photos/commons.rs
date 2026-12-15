use map::schema::Map;
use sources::net;
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use super::{Photo, Service};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommonsDef {
    frame_mm: [f64; 2],
    pano_aspect: f64,
    titles_per_request: usize,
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

pub(super) fn list(svc: &Service, map: &Map, cache: &Path) -> Result<BTreeMap<String, Vec<Photo>>> {
    let cd: CommonsDef = map::defs::load("photos_commons")?;
    let m = &map.meta;
    let radius = m.half_size * super::LISTING_WIDEN;
    let search = svc.search.replace("{lat}", &m.lat.to_string()).replace("{lon}", &m.lon.to_string()).replace("{radius}", &format!("{radius:.0}")).replace("{limit}", &svc.limit.to_string());
    let (v, _) = net::cached_json(&cache.join(format!("list_{}.json", net::hash8(&format!("{search} {}", svc.info)))), || {
        let found = net::get_json_named(&search)?;
        let hits = found.pointer("/query/geosearch").and_then(|x| x.as_array()).cloned().with_context(|| format!("{}: no query.geosearch in {}", svc.id, net::excerpt(found.to_string().as_bytes())))?;
        let mut out = vec![];
        for chunk in hits.chunks(cd.titles_per_request) {
            let titles: Vec<&str> = chunk.iter().filter_map(|h| h["title"].as_str()).collect();
            let u = svc.info.replace("{titles}", &net::urlenc(&titles.join("|"))).replace("{width}", &svc.image);
            let info = net::get_json_named(&u)?;
            let pages = info.pointer("/query/pages").and_then(|p| p.as_object()).cloned().unwrap_or_default();
            for h in chunk {
                let page = pages.values().find(|p| p["title"] == h["title"]);
                out.push(json!({"hit": h, "info": page.and_then(|p| p["imageinfo"].get(0)).cloned().unwrap_or(Value::Null)}));
            }
        }
        Ok(Value::Array(out))
    })?;
    let mut res = BTreeMap::new();
    for (k, e) in v.as_array().context("commons list cache")?.iter().enumerate() {
        let (hit, info) = (&e["hit"], &e["info"]);
        let meta: Vec<Value> = info["metadata"].as_array().cloned().unwrap_or_default();
        let (w, h) = (info["width"].as_f64().unwrap_or(0.0), info["height"].as_f64().unwrap_or(0.0));
        let pano = h > 0.0 && w / h >= cd.pano_aspect;
        let across = if w >= h { cd.frame_mm[0] } else { cd.frame_mm[1] };
        let fov = exif(&meta, "FocalLengthIn35mmFilm").and_then(num).filter(|f| *f > 0.0).map(|f| 2.0 * (across / 2.0 / f).atan().to_degrees());
        let title = hit["title"].as_str().unwrap_or("").to_string();
        let ph = Photo {
            id: format!("commons_{}", hit["pageid"].as_i64().unwrap_or(k as i64)),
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
