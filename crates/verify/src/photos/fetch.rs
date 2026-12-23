use map::schema::Map;
use sources::net;
use map::proj::Proj;
use anyhow::{Context, Result};
use rayon::prelude::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use super::{Photo, Service};

pub(super) fn rec(v: &Value, svc: &Service) -> Option<Photo> {
    let s = |k: &str| v.get(k).and_then(|x| x.as_str().map(String::from).or_else(|| x.as_i64().map(|n| n.to_string())));
    let f = |k: &str| s(k).and_then(|x| x.parse::<f64>().ok()).filter(|x| x.is_finite() && *x != 0.0);
    let (lat, lon) = svc.position.iter().find_map(|[a, b]| Some((f(a)?, f(b)?)))?;
    let image = svc.image.as_str();
    Some(Photo {
        id: s("id")?,
        seq: s("sequenceId")?,
        idx: s("sequenceIndex")?.parse().ok()?,
        lat,
        lon,
        time: s("shotDate").unwrap_or_default(),
        url: s(image)?,
        heading: s("heading").and_then(|h| h.parse().ok()),
        fov: v.pointer("/cameraParameters/hFoV").and_then(|x| x.as_f64()).filter(|x| *x > 0.0).or_else(|| f("fieldOfView")).unwrap_or(0.0),
        azimuth: None,
        tilt: None,
    })
}

pub(crate) fn list_panoramax(svc: &Service, lat: f64, lon: f64, half: f64, cache: &Path) -> Result<BTreeMap<String, Vec<Photo>>> {
    let proj = Proj::new(lat, lon);
    let (s, w, n, e) = proj.bbox(half * super::LISTING_WIDEN);
    let first = svc.search.replace("{w}", &w.to_string()).replace("{s}", &s.to_string()).replace("{e}", &e.to_string()).replace("{n}", &n.to_string()).replace("{limit}", &svc.limit.to_string());
    let mut partial: Option<Vec<Value>> = None;
    let res = net::cached_json(&cache.join(format!("list_{}.json", net::hash8(&first))), || {
        let mut all = vec![];
        let mut next = Some(first.clone());
        let mut pages = 0;
        while let Some(u) = next.take() {
            pages += 1;
            if pages > svc.max_pages {
                eprintln!("{}: more than {} pages of pictures over the square; the first {} are kept", svc.id, svc.max_pages, svc.max_pages);
                break;
            }
            let j = match net::get_json_named(&u) {
                Ok(j) => j,
                Err(err) if !all.is_empty() => {
                    partial = Some(all);
                    return Err(err);
                }
                Err(err) => return Err(err),
            };
            let fs = j["features"].as_array().with_context(|| format!("{}: no features in {}", svc.id, net::excerpt(j.to_string().as_bytes())))?;
            for f in fs {
                let pr = &f["properties"];
                let c = &f["geometry"]["coordinates"];
                all.push(json!({
                    "id": f["id"], "seq": f["collection"], "idx": pr["geovisio:rank_in_collection"], "lon": c[0], "lat": c[1],
                    "time": pr["datetime"], "url": f["assets"][&svc.image]["href"], "heading": pr["view:azimuth"],
                    "fov": pr["pers:interior_orientation"]["field_of_view"],
                    "pitch": pr["pers:pitch"], "roll": pr["pers:roll"],
                }));
            }
            next = j["links"].as_array().and_then(|ls| ls.iter().find(|l| l["rel"] == "next")).and_then(|l| l["href"].as_str()).map(String::from);
            if fs.is_empty() {
                next = None;
            }
        }
        Ok(Value::Array(all))
    });
    let v = match res {
        Ok((v, _)) => v,
        Err(_) if partial.is_some() => Value::Array(partial.unwrap()),
        Err(err) => return Err(err),
    };
    let mut res: BTreeMap<String, Vec<Photo>> = BTreeMap::new();
    for p in v.as_array().context("photo list cache")? {
        let id = p["id"].as_str().unwrap_or("");
        if id.is_empty() || !net::is_holdout_photo(id) {
            continue;
        }
        let ph = Photo {
            id: id.into(),
            seq: p["seq"].as_str().unwrap_or("").into(),
            idx: p["idx"].as_i64().unwrap_or(0),
            lat: p["lat"].as_f64().unwrap_or(f64::NAN),
            lon: p["lon"].as_f64().unwrap_or(f64::NAN),
            time: p["time"].as_str().unwrap_or("").into(),
            url: p["url"].as_str().unwrap_or("").into(),
            heading: p["heading"].as_f64(),
            fov: p["fov"].as_f64().unwrap_or(0.0),
            azimuth: p["heading"].as_f64(),
            tilt: p["pitch"].as_f64().map(|pi| [pi, p["roll"].as_f64().unwrap_or(0.0)]),
        };
        res.entry(ph.seq.clone()).or_default().push(ph);
    }
    for ps in res.values_mut() {
        ps.sort_by_key(|p| p.idx);
    }
    Ok(res)
}

pub(crate) fn crop_pano(pano: &image::RgbImage, yaw: f64, tilt: [f64; 2], pitch: f64, hfov: f64, w: u32, h: u32) -> image::RgbImage {
    let (sq, cq) = pitch.to_radians().sin_cos();
    let (sp, cp) = tilt[0].to_radians().sin_cos();
    let (sr, cr) = tilt[1].to_radians().sin_cos();
    let (sy, cy) = yaw.to_radians().sin_cos();
    let (pw, ph) = (pano.width() as f64, pano.height() as f64);
    let f = w as f64 / 2.0 / (hfov.to_radians() / 2.0).tan();
    let px = |x: f64, y: f64| {
        let xi = x.rem_euclid(pw) as u32;
        let yi = y.clamp(0.0, ph - 1.0) as u32;
        pano.get_pixel(xi, yi).0
    };
    image::RgbImage::from_fn(w, h, |i, j| {
        let (x, y) = ((i as f64 + 0.5 - w as f64 / 2.0) / f, -(j as f64 + 0.5 - h as f64 / 2.0) / f);
        let (y, z) = (y * cq + sq, -y * sq + cq);
        let (x, z) = (x * cy + z * sy, -x * sy + z * cy);
        let (y, z) = (y * cp - z * sp, y * sp + z * cp);
        let (x, y) = (x * cr + y * sr, -x * sr + y * cr);
        let lon = x.atan2(z);
        let lat = y.atan2((x * x + z * z).sqrt());
        let u = (lon / (2.0 * std::f64::consts::PI) + 0.5) * pw - 0.5;
        let v = (0.5 - lat / std::f64::consts::PI) * ph - 0.5;
        let (x0, y0) = (u.floor(), v.floor());
        let (fx, fy) = (u - x0, v - y0);
        let (a, b, c, d) = (px(x0, y0), px(x0 + 1.0, y0), px(x0, y0 + 1.0), px(x0 + 1.0, y0 + 1.0));
        let mut o = [0u8; 3];
        for k in 0..3 {
            let t = (a[k] as f64 * (1.0 - fx) + b[k] as f64 * fx) * (1.0 - fy) + (c[k] as f64 * (1.0 - fx) + d[k] as f64 * fx) * fy;
            o[k] = t.round() as u8;
        }
        image::Rgb(o)
    })
}

pub(super) fn data(v: &Value) -> Result<Vec<Value>> {
    v.pointer("/result/data").and_then(|d| d.as_array()).cloned().with_context(|| format!("photo service answered without result.data: {}", net::excerpt(v.to_string().as_bytes())))
}

pub(super) fn list(svc: &Service, map: &Map, cache: &Path) -> Result<BTreeMap<String, Vec<Photo>>> {
    let m = &map.meta;
    let path = cache.join(format!("list_{}_{:.4}_{:.4}_{}.json", net::hash8(&format!("{:?}{}{}{} fov", svc.position, svc.image, svc.window, svc.max_drives)), m.lat, m.lon, m.half_size));
    let (v, _) = net::cached_json(&path, || {
        let radius = m.half_size * super::LISTING_WIDEN;
        let mut seqs: Vec<(String, i64)> = vec![];
        for page in 1..=svc.max_pages {
            if seqs.len() >= svc.max_drives {
                break;
            }
            let u = svc.near.replace("{lat}", &m.lat.to_string()).replace("{lon}", &m.lon.to_string()).replace("{radius}", &format!("{radius:.0}")).replace("{page}", &page.to_string());
            let d = data(&net::get_json(&u)?)?;
            if d.is_empty() {
                break;
            }
            for p in d.iter().filter_map(|p| rec(p, svc)) {
                if !seqs.iter().any(|(q, _)| q == &p.seq) {
                    seqs.push((p.seq, p.idx));
                }
            }
        }
        let left_out = seqs.len().saturating_sub(svc.max_drives);
        seqs.truncate(svc.max_drives);
        if left_out > 0 {
            eprintln!("{}: {} drives near the square beyond the nearest {} left out", svc.id, left_out, svc.max_drives);
        }
        let got: Vec<Result<(String, Vec<Value>)>> = seqs
            .into_par_iter()
            .map(|(s, idx)| -> Result<(String, Vec<Value>)> {
                let mut all = vec![];
                let per = svc.per_page as i64;
                let (first, last) = ((idx - svc.window).max(0) / per + 1, (idx + svc.window) / per + 1);
                for page in first..=last {
                    let u = svc.sequence.replace("{id}", &s).replace("{per_page}", &svc.per_page.to_string()).replace("{page}", &page.to_string());
                    let d = match net::get_json(&u).and_then(|j| data(&j)) {
                        Ok(d) => d,
                        Err(_) if !all.is_empty() => break,
                        Err(e) => return Err(e),
                    };
                    let n = d.len();
                    all.extend(d.iter().filter_map(|p| rec(p, svc)).map(|p| serde_json::to_value(p).unwrap()));
                    if (n as i64) < per {
                        break;
                    }
                }
                Ok((s, all))
            })
            .collect();
        let mut out = serde_json::Map::new();
        let mut first_err = None;
        let mut ok_seqs = 0usize;
        let total_seqs = got.len();
        for r in got {
            match r {
                Ok((s, all)) => {
                    ok_seqs += 1;
                    out.insert(s, Value::Array(all));
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        if total_seqs > 0 && ok_seqs == 0 {
            if let Some(e) = first_err {
                return Err(e);
            }
        }
        Ok(Value::Object(out))
    })?;
    let mut res = BTreeMap::new();
    for (s, ps) in v.as_object().context("photo list cache")? {
        let mut ps: Vec<Photo> = ps
            .as_array()
            .context("photo list cache")?
            .iter()
            .filter_map(|p| {
                let id = p["id"].as_str().unwrap_or("");
                if id.is_empty() || !net::is_holdout_photo(id) {
                    return None;
                }
                Some(Photo {
                    id: id.into(),
                    seq: s.clone(),
                    idx: p["idx"].as_i64().unwrap_or(0),
                    lat: p["lat"].as_f64().unwrap_or(f64::NAN),
                    lon: p["lon"].as_f64().unwrap_or(f64::NAN),
                    time: p["time"].as_str().unwrap_or("").into(),
                    url: p["url"].as_str().unwrap_or("").into(),
                    heading: p["heading"].as_f64(),
                    fov: p["fov"].as_f64().unwrap_or(0.0),
                    azimuth: None,
                    tilt: None,
                })
            })
            .collect();
        if ps.is_empty() {
            continue;
        }
        ps.sort_by_key(|p| p.idx);
        res.insert(s.clone(), ps);
    }
    Ok(res)
}
