//! Street photos as builder input (SRC106): what the photos around a place show that
//! lidar and vector data do not carry (garden barrier forms and colours, the vegetation's kind),
//! from photos the street-level check never compares. The pictures are listed over a square
//! `outer` times the place's half-size; a picture is kept only outside the box the check lists
//! (the place's square widened by `inner`, so the areas differ), and only from a day on which no
//! picture was taken inside that box (so the dates differ); the check drops any of its own photos
//! taken on a day the builder used (verify photos). Kept pictures are thinned by an even stride
//! over the drives to `max_photos`, downloaded, and read by tools/street_read.py: the street model's
//! wall, fence and vegetation columns below the horizon, the colours of the wall and fence pixels,
//! and a zero-shot vegetation class. Each picture is one evidence claim at its position; the
//! barrier and tree concepts read them.

use anyhow::{bail, Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::{json, Value};
use sources_core::manifest::Manifest;
use sources_core::{net::{self, NetMap}, Got};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// one page of the search: {w} {s} {e} {n} (degrees) and {limit}; pages follow the answer's
    /// `next` link
    search: String,
    limit: usize,
    /// pages read at most; more is an error, not a silent cut
    max_pages: usize,
    /// the picture's asset to download
    image: String,
    /// the check's listing box, as a multiple of the place's half-size, and the listed square
    inner: f64,
    outer: f64,
    max_photos: usize,
    /// the reader: its script, interpreter, packages and parameters (passed through as JSON)
    script: String,
    python: String,
    packages: Vec<(String, String)>,
    reader: Value,
}

/// one listed picture
#[derive(Deserialize)]
struct Pic {
    id: String,
    drive: String,
    day: String,
    lat: f64,
    lon: f64,
    url: String,
}

fn list(p: &Params, proj: &Proj, half: f64, cache: &std::path::Path) -> Result<Vec<Pic>> {
    let (s, w, n, e) = proj.bbox(half * p.outer);
    let first = p.search.replace("{w}", &w.to_string()).replace("{s}", &s.to_string()).replace("{e}", &e.to_string()).replace("{n}", &n.to_string()).replace("{limit}", &p.limit.to_string());
    let path = cache.join(format!("list_{}.json", net::hash8(&first)));
    let mut partial: Option<Vec<Value>> = None;
    let res = net::cached_json(&path, || {
        let (mut all, mut next, mut pages) = (vec![], Some(first.clone()), 0);
        while let Some(u) = next.take() {
            pages += 1;
            if pages > p.max_pages {
                eprintln!("{first}: more than {} pages of pictures over the square; the first {} are kept", p.max_pages, p.max_pages);
                break;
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
            let fs = j["features"].as_array().with_context(|| format!("no features in {}", net::excerpt(j.to_string().as_bytes())))?;
            for f in fs {
                let c = &f["geometry"]["coordinates"];
                let day: String = f["properties"]["datetime"].as_str().unwrap_or("").chars().take_while(|c| *c != 'T').collect();
                all.push(json!({"id": f["id"], "drive": f["collection"], "day": day, "lat": c[1], "lon": c[0], "url": f["assets"][&p.image]["href"]}));
            }
            next = j["links"].as_array().and_then(|ls| ls.iter().find(|l| l["rel"] == "next")).and_then(|l| l["href"].as_str()).map(String::from);
            if fs.is_empty() {
                next = None;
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

/// the builder's pictures: outside the check's box, on days no picture inside it was taken, thinned
/// by an even stride over the drives
fn keep(pics: Vec<Pic>, proj: &Proj, inner: f64, max: usize) -> Vec<(Pic, [f64; 2])> {
    let at = |p: &Pic| {
        let c = proj.fwd(p.lat, p.lon);
        [c.x, c.y]
    };
    let inside = |q: [f64; 2]| q[0].abs() <= inner && q[1].abs() <= inner;
    let checked_days: BTreeSet<String> = pics.iter().filter(|p| inside(at(p))).map(|p| p.day.clone()).collect();
    let mut by_drive: BTreeMap<String, Vec<(Pic, [f64; 2])>> = BTreeMap::new();
    for p in pics {
        let q = at(&p);
        if !inside(q) && !p.url.is_empty() && !p.day.is_empty() && !checked_days.contains(&p.day) {
            by_drive.entry(p.drive.clone()).or_default().push((p, q));
        }
    }
    let all: Vec<(Pic, [f64; 2])> = by_drive.into_values().flatten().collect();
    let stride = all.len().div_ceil(max.max(1)).max(1);
    all.into_iter().step_by(stride).collect()
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{}: params", m.id))?;
    let cache = net::cache_root().join(&m.id);
    std::fs::create_dir_all(&cache)?;
    let kept = keep(list(&p, proj, half, &cache)?, proj, half * p.inner, p.max_photos);
    if kept.is_empty() {
        return Ok(Got::Nothing("no picture outside the check's box on a day apart from its photos".into()));
    }
    let mut todo = vec![];
    let mut to_dl = vec![];
    for (pic, _) in kept.iter() {
        let img = cache.join(format!("{}.jpg", net::hash8(&pic.id)));
        let read = cache.join(format!("{}.json", net::hash8(&pic.id)));
        if !read.exists() {
            to_dl.push((pic.url.clone(), img.clone()));
            todo.push((img, read));
        }
    }
    let all_hit = todo.is_empty();
    let mut dl_failed = 0usize;
    let mut first_err = None;
    if !to_dl.is_empty() {
        for res in to_dl.net_map(|(url, img)| net::download(url, img)) {
            if let Err(e) = res {
                dl_failed += 1;
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    todo.retain(|(img, _)| img.exists());
    if !todo.is_empty() {
        sources_core::python::ensure(&p.python, &p.packages)?;
        let list: Vec<[String; 2]> = todo.iter().map(|(i, o)| [i.display().to_string(), o.display().to_string()]).collect();
        let lp = cache.join("todo.json");
        net::write_atomic(&lp, serde_json::to_string(&list)?.as_bytes())?;
        let script = map::defs::root().join(&p.script);
        let o = std::process::Command::new(&p.python).arg(&script).arg(&lp).arg(p.reader.to_string()).env("HF_HOME", net::cache_root().join("hub")).output().with_context(|| format!("running {}", script.display()))?;
        if !o.status.success() {
            bail!("{} failed: {}", p.script, String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""));
        }
    }
    let mut claims = vec![];
    for (Pic { id, drive, day, .. }, q) in kept {
        let rp = cache.join(format!("{}.json", net::hash8(&id)));
        if !rp.exists() {
            continue;
        }
        let r: Value = serde_json::from_slice(&std::fs::read(&rp)?)?;
        let Value::Object(read) = r else { continue };
        let mut attrs: BTreeMap<String, Value> = read.into_iter().collect();
        attrs.insert("day".into(), json!(day));
        attrs.insert("drive".into(), json!(drive));
        claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: id, kind: "street_photo".into(), geom: Geom::Point(geo::Coord { x: q[0], y: q[1] }), attrs, priority: m.priority, attrs_only: false });
    }
    if claims.is_empty() {
        if let Some(e) = first_err {
            return Err(e);
        }
        return Ok(Got::Nothing("no picture could be read".into()));
    }
    let n = claims.len();
    let note = if dl_failed > 0 {
        format!("{n} pictures read outside the check's box, on days apart from its photos ({dl_failed} download(s) skipped)")
    } else {
        format!("{n} pictures read outside the check's box, on days apart from its photos")
    };
    Ok(Got::Claims(claims, all_hit, note))
}
