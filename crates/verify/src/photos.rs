//! Street-level check: open street photos inside the map square (service in `verify/*.json`,
//! settings in `defs/photos.toml`) are segmented by a street-scene model, and the map is ray cast
//! from each photo's position. The builder never reads the photos.
//!
//! Photo positions are the phone's own (never the service's position matched to a road line: those
//! lines are the map's own street input), and the camera's direction is its stated heading, or the
//! direction of travel along the drive where the stated one disagrees. Photos taken with the sun
//! below `min_sun_elev_deg` (from their UTC time and position) are left out and counted. Every
//! photo with a pose is compared; none is dropped for disagreeing with the map.
//!
//! What the photo's own data leave open, a pitch and a field of view per drive, is fitted on the
//! pose groups (road and buildings), which are therefore reported as "used for pose". With
//! `--fitted` the old per-photo fit (a yaw refinement and a sideways shift chosen by agreement with
//! the map) is run instead and written to `photos_fitted/`, labelled, for comparison only: it moves
//! each camera toward the map and so is not evidence about it. Every group is compared pixel by
//! pixel, as a confusion between what the map shows and what the photo shows, and per-group shares;
//! no score is made of them.

use super::view::{self, Cam, Pano, Scene, SceneDef, UNKNOWN};
use map::claims::matches;
use map::defs;
use map::schema::Map;
use sources::net;
use map::proj::Proj;
use anyhow::{bail, Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    id: String,
    /// "kartaview" (phone photos listed per drive) or "panoramax" (STAC search over a box)
    kind: String,
    #[serde(default)]
    #[allow(dead_code)]
    notes: Vec<String>,
    /// camera height above the ground, metres
    camera_height: f64,
    /// kartaview: photos near a point (one per drive), paged: {lat} {lon} {radius} {page}
    #[serde(default)]
    near: String,
    /// kartaview: every photo of a drive, paged: {id} {per_page} {page}
    #[serde(default)]
    sequence: String,
    #[serde(default)]
    per_page: usize,
    max_pages: usize,
    /// kartaview: drives fetched whole, nearest first (the near endpoint orders by distance);
    /// the rest are counted as left out
    #[serde(default)]
    max_drives: usize,
    /// kartaview: photos fetched each side of a drive's nearest photo (pages are in drive order):
    /// enough to cross the square, instead of the whole drive
    #[serde(default)]
    window: i64,
    /// most photos this service compares per run, where its images are slower than the defs' cap allows
    #[serde(default)]
    max_photos: Option<usize>,
    /// kartaview: field of a photo record holding the image url; panoramax: the asset key
    image: String,
    /// kartaview: fields of the position, best first (the phone's own: never one matched to a road line)
    #[serde(default)]
    position: Vec<[String; 2]>,
    /// panoramax: pictures over a box: {w} {s} {e} {n} {limit}; paged by the next link
    #[serde(default)]
    search: String,
    #[serde(default)]
    limit: usize,
    /// a 360-degree photo is cut to a perspective view this wide (degrees) and this size (px),
    /// looking along the drive: its camera is then known exactly (no pitch or field of view to fit)
    #[serde(default)]
    crop: Option<Crop>,
    attribution: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Crop {
    hfov: f64,
    size: [u32; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    script: String,
    python: String,
    packages: Vec<(String, String)>,
    params: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// photo services, each checked on its own (verify/*.json)
    services: Vec<String>,
    model: Model,
    /// photos kept along a drive are at least this far apart, metres
    spacing: f64,
    /// most photos one service compares per run; more are thinned by an even stride
    max_photos: usize,
    /// seconds a run spends starting image downloads; photos not yet fetched then wait for the next
    /// run (images are cached, so each run adds to what the last fetched)
    fetch_budget_s: f64,
    /// photos taken with the sun lower than this (degrees above the horizon) are left out
    min_sun_elev_deg: f64,
    pano_deg: f64,
    pano_elev: [f64; 2],
    fit_size: [usize; 2],
    out_size: [usize; 2],
    /// sideways shifts of the stated position tried per photo: lo, hi, step (metres; GPS error)
    lateral: [f64; 3],
    /// rounds of (per-drive pitch and field of view, then per-photo yaw and shift)
    fit_rounds: usize,
    /// pitch: lo, hi, step (degrees)
    pitch: [f64; 3],
    /// horizontal field of view: lo, hi, step (degrees)
    hfov: [f64; 3],
    /// thin groups and the tolerance (degrees across) within which the other side must show them
    thin: Vec<(String, f64)>,
    /// a stated heading further than this from the direction of travel (degrees) is replaced by it
    heading_agree: f64,
    /// the direction of travel, from the drive's own positions
    track: Track,
    /// per-photo yaw around the stated heading: +- range, step (degrees)
    yaw_refine: [f64; 2],
    /// the parts the pose is fitted on (the mean of their agreements), each a set of groups taken
    /// as one (paint lies on the road)
    pose_groups: Vec<Vec<String>>,
    /// photo classes (patterns over the model's class names) -> group; "ignore" = never compared
    /// (cars, people: they hide what is behind them); a class matching nothing is "photo only"
    photo: Vec<(String, String)>,
    scene: SceneDef,
    ground: Ground,
    colour: BTreeMap<String, [u8; 3]>,
    /// the colour of a group with none in `colour`
    unknown_colour: [u8; 3],
    /// a photo whose field of view is at least this (degrees) is a panorama
    pano_min_fov: f64,
    /// lines of the street model's error output quoted when it fails
    error_lines: usize,
}

/// group ids are bytes: a table over every group id has this many entries
const GROUP_IDS: usize = u8::MAX as usize + 1;

/// the direction of travel at a photo: the main axis of the drive's positions around it
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    /// photos taken on each side of the photo, at most
    photos: usize,
    /// and no farther from it than this (m)
    radius: f64,
    /// a bend: the spread across the axis is more than this share of the spread along it
    bend: f64,
    /// the photos taken must span at least this along the axis (m)
    min_span: f64,
}

/// compass direction of travel at photo `i` of a drive (positions in drive order), or None where
/// the drive bends there or barely moves
fn travel_axis(pos: &[[f64; 2]], i: usize, t: &Track) -> Option<f64> {
    let near: Vec<[f64; 2]> = (i.saturating_sub(t.photos)..(i + t.photos + 1).min(pos.len()))
        .map(|j| pos[j])
        .filter(|q| (q[0] - pos[i][0]).hypot(q[1] - pos[i][1]) <= t.radius)
        .collect();
    let n = near.len() as f64;
    let m = near.iter().fold([0.0, 0.0], |a, q| [a[0] + q[0] / n, a[1] + q[1] / n]);
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for q in &near {
        let (dx, dy) = (q[0] - m[0], q[1] - m[1]);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    // principal axis of the 2x2 scatter, and its two eigenvalues
    let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (tr, det) = (sxx + syy, sxx * syy - sxy * sxy);
    let disc = (tr * tr / 4.0 - det).max(0.0).sqrt();
    let (l1, l2) = (tr / 2.0 + disc, (tr / 2.0 - disc).max(0.0));
    if l1 <= 0.0 || (l2 / l1).sqrt() > t.bend {
        return None;
    }
    let axis = [theta.cos(), theta.sin()];
    let along: Vec<f64> = near.iter().map(|q| (q[0] - m[0]) * axis[0] + (q[1] - m[1]) * axis[1]).collect();
    let span = along.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - along.iter().cloned().fold(f64::INFINITY, f64::min);
    if span < t.min_span {
        return None;
    }
    // the drive's order says which way along the axis it went
    let sign = (along.last()? - along.first()?).signum();
    Some((sign * axis[0]).atan2(sign * axis[1]).to_degrees().rem_euclid(map::units::DEG_TURN))
}

/// the ground seen in the photos, projected onto the plan
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ground {
    /// groups that lie on the ground
    groups: Vec<String>,
    cell: f64,
    /// farther than this from the camera a pixel covers too much ground to place
    reach: f64,
    /// a cell is drawn when this many pixels saw it and this share of them agree
    min_obs: usize,
    majority: f64,
    px_per_m: f64,
    /// the plan under the drawing is darkened to this share
    dim: f64,
    /// standing groups whose bases are placed on the plan, and how near the map's own must be (m)
    standing: Vec<(String, f64)>,
    /// a base cell counts when this many photo pixels put a base there
    min_base_px: u32,
    /// bases are placed only this close to the camera
    base_reach: f64,
    /// how far off the fitted pitch may be (degrees), for the tolerance of far bases
    pitch_error: f64,
}

#[derive(Clone, Debug, Serialize)]
struct Photo {
    id: String,
    seq: String,
    idx: i64,
    lat: f64,
    lon: f64,
    time: String,
    url: String,
    /// the camera's compass direction as the service states it
    heading: Option<f64>,
    /// the photo's field of view as the service states it (360: a panorama); 0 when not stated
    fov: f64,
    /// a panorama: the compass direction of its centre column
    azimuth: Option<f64>,
    /// a panorama: the camera's tilt as the service states it (degrees; pitch up, roll right)
    tilt: [f64; 2],
}

fn rec(v: &Value, svc: &Service) -> Option<Photo> {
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
        fov: 0.0,
        azimuth: None,
        tilt: [0.0; 2],
    })
}

/// panoramax: every picture over the square (with a margin for the drive's track), grouped by
/// collection (one drive), in the collection's order
fn list_panoramax(svc: &Service, map: &Map, cache: &Path) -> Result<BTreeMap<String, Vec<Photo>>> {
    let m = &map.meta;
    let proj = Proj::new(m.lat, m.lon);
    let (s, w, n, e) = proj.bbox(m.half_size * std::f64::consts::SQRT_2);
    let first = svc.search.replace("{w}", &w.to_string()).replace("{s}", &s.to_string()).replace("{e}", &e.to_string()).replace("{n}", &n.to_string()).replace("{limit}", &svc.limit.to_string());
    let (v, _) = net::cached_json(&cache.join(format!("list_{}.json", net::hash8(&first))), || {
        let mut all = vec![];
        let mut next = Some(first.clone());
        let mut pages = 0;
        while let Some(u) = next.take() {
            pages += 1;
            if pages > svc.max_pages {
                bail!("{}: more than {} pages of pictures over the square", svc.id, svc.max_pages);
            }
            let j = net::get_json_named(&u)?;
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
    })?;
    let mut res: BTreeMap<String, Vec<Photo>> = BTreeMap::new();
    for p in v.as_array().context("photo list cache")? {
        let ph = Photo {
            id: p["id"].as_str().unwrap_or("").into(),
            seq: p["seq"].as_str().unwrap_or("").into(),
            idx: p["idx"].as_i64().unwrap_or(0),
            lat: p["lat"].as_f64().unwrap_or(f64::NAN),
            lon: p["lon"].as_f64().unwrap_or(f64::NAN),
            time: p["time"].as_str().unwrap_or("").into(),
            url: p["url"].as_str().unwrap_or("").into(),
            heading: p["heading"].as_f64(),
            fov: p["fov"].as_f64().unwrap_or(0.0),
            azimuth: p["heading"].as_f64(),
            tilt: [p["pitch"].as_f64().unwrap_or(0.0), p["roll"].as_f64().unwrap_or(0.0)],
        };
        res.entry(ph.seq.clone()).or_default().push(ph);
    }
    for ps in res.values_mut() {
        ps.sort_by_key(|p| p.idx);
    }
    Ok(res)
}

/// a perspective view cut from an equirectangular panorama: `yaw` degrees clockwise from the
/// panorama's centre column, level (the camera's stated `tilt` [pitch up, roll right] undone),
/// `hfov` wide; bilinear
fn crop_pano(pano: &image::RgbImage, yaw: f64, tilt: [f64; 2], hfov: f64, w: u32, h: u32) -> image::RgbImage {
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
        // the direction in a level frame (x right, y up, z along the centre column)...
        let (x, y) = ((i as f64 + 0.5 - w as f64 / 2.0) / f, -(j as f64 + 0.5 - h as f64 / 2.0) / f);
        let (x, z) = (x * cy + sy, -x * sy + cy);
        // ...in the tilted camera's frame: pitch undone about x, then roll about z (sign checked on
        // a GoPro Max panorama stated pitch 15.6, roll -10.4: the street's horizon comes level)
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

fn data(v: &Value) -> Result<Vec<Value>> {
    v.pointer("/result/data").and_then(|d| d.as_array()).cloned().with_context(|| format!("photo service answered without result.data: {}", net::excerpt(v.to_string().as_bytes())))
}

/// every drive near the map and all of each drive's photos
fn list(svc: &Service, map: &Map, cache: &Path) -> Result<BTreeMap<String, Vec<Photo>>> {
    let m = &map.meta;
    let path = cache.join(format!("list_{}_{:.4}_{:.4}_{}.json", net::hash8(&format!("{:?}{}{}{}", svc.position, svc.image, svc.window, svc.max_drives)), m.lat, m.lon, m.half_size));
    let (v, _) = net::cached_json(&path, || {
        let radius = m.half_size * std::f64::consts::SQRT_2;
        // each drive once, with the index of its photo nearest the place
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
        // drives fetched in parallel (the per-host gate in net keeps the service's load polite)
        let got: Vec<(String, Vec<Value>)> = seqs
            .into_par_iter()
            .map(|(s, idx)| -> Result<(String, Vec<Value>)> {
                let mut all = vec![];
                let per = svc.per_page as i64;
                let (first, last) = ((idx - svc.window).max(0) / per + 1, (idx + svc.window) / per + 1);
                for page in first..=last {
                    let u = svc.sequence.replace("{id}", &s).replace("{per_page}", &svc.per_page.to_string()).replace("{page}", &page.to_string());
                    let d = data(&net::get_json(&u)?)?;
                    let n = d.len();
                    all.extend(d.iter().filter_map(|p| rec(p, svc)).map(|p| serde_json::to_value(p).unwrap()));
                    if (n as i64) < per {
                        break;
                    }
                }
                Ok((s, all))
            })
            .collect::<Result<_>>()?;
        let mut out = serde_json::Map::new();
        for (s, all) in got {
            out.insert(s, Value::Array(all));
        }
        Ok(Value::Object(out))
    })?;
    let mut res = BTreeMap::new();
    for (s, ps) in v.as_object().context("photo list cache")? {
        let mut ps: Vec<Photo> = ps
            .as_array()
            .context("photo list cache")?
            .iter()
            .map(|p| Photo {
                id: p["id"].as_str().unwrap_or("").into(),
                seq: s.clone(),
                idx: p["idx"].as_i64().unwrap_or(0),
                lat: p["lat"].as_f64().unwrap_or(f64::NAN),
                lon: p["lon"].as_f64().unwrap_or(f64::NAN),
                time: p["time"].as_str().unwrap_or("").into(),
                url: p["url"].as_str().unwrap_or("").into(),
                heading: p["heading"].as_f64(),
                fov: 0.0,
                azimuth: None,
                tilt: [0.0; 2],
            })
            .collect();
        ps.sort_by_key(|p| p.idx);
        res.insert(s.clone(), ps);
    }
    Ok(res)
}


/// segment the photos that have no cached result; returns the model's class names
fn segment(d: &Def, imgs: &[(PathBuf, PathBuf)], dir: &Path) -> Result<Vec<String>> {
    let names_path = dir.join("names.json");
    let todo: Vec<&(PathBuf, PathBuf)> = imgs.iter().filter(|(_, o)| !o.exists()).collect();
    if todo.is_empty() && names_path.exists() {
        return Ok(serde_json::from_slice(&std::fs::read(&names_path)?)?);
    }
    sources::model::ensure(&d.model.python, &d.model.packages)?;
    let list: Vec<[String; 2]> = todo.iter().map(|(i, o)| [i.display().to_string(), o.display().to_string()]).collect();
    let lp = dir.join("todo.json");
    net::write_atomic(&lp, serde_json::to_string(&list)?.as_bytes())?;
    let script = defs::root().join(&d.model.script);
    let o = Command::new(&d.model.python)
        .arg(&script)
        .arg(&lp)
        .arg(d.model.params.to_string())
        .env("HF_HOME", net::cache_root().join("hub"))
        .output()
        .with_context(|| format!("running {}", script.display()))?;
    if !o.status.success() {
        bail!("{} failed: {}", d.model.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(d.error_lines).collect::<Vec<_>>().join(" | "));
    }
    let out = String::from_utf8_lossy(&o.stdout);
    let names: Vec<String> = serde_json::from_str(out.lines().last().context("street model printed no class names")?)?;
    net::write_atomic(&names_path, serde_json::to_string(&names)?.as_bytes())?;
    Ok(names)
}

/// nearest-neighbour resize of a label image
fn resize(v: &[u8], w: usize, h: usize, nw: usize, nh: usize) -> Vec<u8> {
    (0..nw * nh).map(|i| v[((i / nw) * h / nh) * w + (i % nw) * w / nw]).collect()
}

struct Shot {
    p: Photo,
    eye: [f64; 3],
    heading: f64,
    /// views from the stated position shifted sideways
    panos: Vec<(f64, Pano)>,
    /// photo groups at the fit size and at the output size
    fit: Vec<u8>,
    full: Vec<u8>,
    rgb: image::RgbImage,
    seg: PathBuf,
}

/// agreement on the pose groups: per group, intersection and union over pixels both sides can speak for
fn iou_parts(map: &[u8], photo: &[u8], gs: &[Vec<u8>], ignore: &[bool]) -> Vec<(u64, u64)> {
    let mut out = vec![(0u64, 0u64); gs.len()];
    for (&m, &p) in map.iter().zip(photo) {
        if m == UNKNOWN || ignore[p as usize] {
            continue;
        }
        for (k, g) in gs.iter().enumerate() {
            let (a, b) = (g.contains(&m), g.contains(&p));
            out[k].0 += (a && b) as u64;
            out[k].1 += (a || b) as u64;
        }
    }
    out
}

/// mean agreement over the pose groups present
fn mean_iou(parts: &[(u64, u64)]) -> f64 {
    let v: Vec<f64> = parts.iter().filter(|(_, u)| *u > 0).map(|(i, u)| *i as f64 / *u as f64).collect();
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

fn add_parts(a: &mut [(u64, u64)], b: &[(u64, u64)]) {
    for (x, y) in a.iter_mut().zip(b) {
        x.0 += y.0;
        x.1 += y.1;
    }
}

/// the eye of a photo's `li`-th sideways-shifted view, the camera's height over the ground there
fn pano_eye(s: &Shot, li: usize, cam_h: f64, sc: &Scene) -> [f64; 3] {
    let l = s.panos[li].0;
    let h = s.heading.to_radians();
    let p = [s.eye[0] + h.cos() * l, s.eye[1] - h.sin() * l];
    [p[0], p[1], sc.ground_at(p) + cam_h]
}

/// the q-quantile (nearest rank), None when empty
fn quantile(v: &[f64], q: f64) -> Option<f64> {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    (!v.is_empty()).then(|| v[((v.len() - 1) as f64 * q).round() as usize])
}

fn range(r: [f64; 3]) -> Vec<f64> {
    let n = ((r[1] - r[0]) / r[2]).round() as i64;
    (0..=n).map(|k| r[0] + k as f64 * r[2]).collect()
}

/// `fitted`: run the per-photo pose fit against the map (for comparison with the stated pose).
/// Each service is checked on its own (photos/<service>/); a service with no photos in the square
/// is reported, not a failure.
pub fn run(map_dir: &Path, fitted: bool) -> Result<()> {
    let d: Def = defs::load("photos")?;
    let map: Map = serde_json::from_slice(&std::fs::read(map_dir.join("map.json")).context("map.json")?)?;
    let svcs: Vec<Service> = d.services.iter().map(|path| Ok(serde_json::from_slice(&std::fs::read(defs::root().join(path)).with_context(|| path.clone())?)?)).collect::<Result<_>>()?;
    // the services are independent: each is checked at the same time as the others, so a slow one
    // does not hold the rest back
    let results: Vec<Result<Option<String>>> = std::thread::scope(|sc| {
        let hs: Vec<_> = svcs.iter().map(|svc| sc.spawn(|| run_service(map_dir, fitted, &d, svc, &map))).collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("photo service thread panicked")))).collect()
    });
    let mut first_err = None;
    for (svc, r) in svcs.iter().zip(results) {
        match r {
            Ok(Some(line)) => println!("{line}"),
            Ok(None) => println!("{}: no daylight photos with a heading inside this square fetched in this run", svc.id),
            Err(e) => {
                println!("{}: {e:#}", svc.id);
                first_err.get_or_insert(e);
            }
        }
    }
    first_err.map_or(Ok(()), Err)
}

/// distance from p to the segment a-b
fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx * dx + dy * dy;
    let t = if l > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

/// whether a point is inside a polygon's rings (even-odd over all rings: holes excluded)
fn inside_rings(rings: &[Vec<[f64; 2]>], p: [f64; 2]) -> bool {
    let mut inside = false;
    for r in rings {
        for (a, b) in r.iter().zip(r.iter().cycle().skip(1)) {
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                inside = !inside;
            }
        }
    }
    inside
}

fn run_service(map_dir: &Path, fitted: bool, d: &Def, svc: &Service, map: &Map) -> Result<Option<String>> {
    let t0 = std::time::Instant::now();
    let cache = net::cache_root().join("photos").join(&svc.id);
    std::fs::create_dir_all(cache.join("img"))?;
    let drives = match svc.kind.as_str() {
        "kartaview" => list(svc, map, &cache)?,
        "panoramax" => list_panoramax(svc, map, &cache)?,
        k => bail!("{}: kind must be kartaview or panoramax, not {k}", svc.id),
    };
    eprintln!("{}: {} drives listed ({:.1}s)", svc.id, drives.len(), t0.elapsed().as_secs_f64());
    let proj = Proj::new(map.meta.lat, map.meta.lon);
    let half = map.meta.half_size;
    // photos inside the square with a stated heading, at least `spacing` apart along each drive
    let mut chosen: Vec<(Photo, [f64; 2])> = vec![];
    let mut no_heading = 0;
    let mut from_travel = 0;
    let (mut night, mut no_time) = (0usize, 0usize);
    let mut on_bridge = 0usize;
    // how far stated headings sit from the drive's direction of travel (degrees), with no map involved
    let mut stated_off: Vec<f64> = vec![];
    let mut no_track = 0usize;
    // a drive that gives every photo the same heading (KartaView writes 0 where the phone gave none) states none
    let mut constant_heading_drives = 0usize;
    for ps in drives.values() {
        let constant = ps.len() > 1 && ps.iter().all(|p| p.heading == ps[0].heading);
        constant_heading_drives += constant as usize;
        let mut last: Option<[f64; 2]> = None;
        let pos: Vec<[f64; 2]> = ps.iter().map(|p| { let c = proj.fwd(p.lat, p.lon); [c.x, c.y] }).collect();
        for (i, p) in ps.iter().enumerate() {
            let q = pos[i];
            // the direction of travel along the drive; a stated heading far from it (a missing one
            // is often given as 0) is replaced
            let travel = travel_axis(&pos, i, &d.track);
            let mut p = p.clone();
            if constant {
                p.heading = None;
            }
            let mut replaced = false;
            let inside = q[0].abs() <= half && q[1].abs() <= half;
            if inside {
                match (travel, p.heading) {
                    (Some(t), Some(h)) => stated_off.push(map::units::bearing_gap(h, t)),
                    (None, _) => no_track += 1,
                    _ => {}
                }
            }
            if let Some(t) = travel {
                let off = p.heading.map(|h| map::units::bearing_gap(h, t));
                if off.is_none_or(|o| o > d.heading_agree) {
                    p.heading = Some(t);
                    replaced = true;
                }
            }
            let p = &p;
            if q[0].abs() > half || q[1].abs() > half || p.url.is_empty() {
                continue;
            }
            // a photo taken on a bridge deck looks from the deck, whose height the map does not
            // give: the scene would put the camera under it. On a deck: inside a mapped bridge, or
            // the street nearest the photo (the one driven) is a bridge
            let nearest = map.streets.iter().map(|st| (st.line.windows(2).map(|w| seg_dist(q, w[0], w[1])).fold(f64::INFINITY, f64::min), st.bridge)).min_by(|a, b| a.0.total_cmp(&b.0));
            if map.bridges.iter().any(|b| inside_rings(&b.rings, q)) || nearest.is_some_and(|(_, br)| br) {
                on_bridge += 1;
                continue;
            }
            match map::sun::elevation(&p.time, p.lat, p.lon) {
                None => {
                    no_time += 1;
                    continue;
                }
                Some(e) if e < d.min_sun_elev_deg => {
                    night += 1;
                    continue;
                }
                Some(_) => {}
            }
            if last.is_some_and(|l| (l[0] - q[0]).hypot(l[1] - q[1]) < d.spacing) {
                continue;
            }
            if p.heading.is_none() {
                no_heading += 1;
                continue;
            }
            from_travel += replaced as usize;
            chosen.push((p.clone(), q));
            last = Some(q);
        }
    }
    if chosen.is_empty() {
        return Ok(None);
    }
    let at_spacing = chosen.len();
    let cap = svc.max_photos.unwrap_or(d.max_photos);
    let at_kept = at_spacing.min(cap);
    if chosen.len() > cap {
        let stride = chosen.len() as f64 / cap as f64;
        chosen = (0..cap).map(|i| chosen[(i as f64 * stride) as usize].clone()).collect();
        eprintln!("{}: {} photos at spacing, every {:.2}th kept ({})", svc.id, at_spacing, stride, cap);
    }
    // images: one the service lists but does not deliver is left out, and reported; one not started
    // within the fetch budget waits for the next run
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(d.fetch_budget_s);
    let deferred = std::sync::atomic::AtomicUsize::new(0);
    // the service's own pool, as many threads as requests one host takes at once: none waits for a
    // slot past the budget, and a slow service does not hold the threads of another
    let pool = rayon::ThreadPoolBuilder::new().num_threads(net::def().per_host).build()?;
    let got: Vec<std::result::Result<PathBuf, String>> = pool.install(|| chosen
        .par_iter()
        .map(|(p, _)| {
            let path = cache.join("img").join(format!("{}.jpg", p.id));
            if !path.exists() && std::time::Instant::now() > deadline {
                deferred.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return Err(String::new());
            }
            let got = net::cached_bytes(&path, || net::get(&p.url)).map(|_| path.clone()).map_err(|e| format!("{}: {:#}", p.id, e))?;
            // a panorama is cut to the view along the photo's heading (its centre column looks
            // along the stated azimuth)
            match (&svc.crop, p.fov >= d.pano_min_fov) {
                (Some(c), true) => {
                    let out = cache.join("img").join(format!("{}_crop_{}.jpg", p.id, net::hash8(&format!("{} {:?} {:?} {:?}", c.hfov, c.size, p.heading, p.tilt))));
                    if !out.exists() {
                        let pano = image::open(&got).map_err(|e| format!("{}: {e}", p.id))?.to_rgb8();
                        let yaw = p.heading.unwrap_or(0.0) - p.azimuth.unwrap_or(0.0);
                        crop_pano(&pano, yaw, p.tilt, c.hfov, c.size[0], c.size[1]).save(&out).map_err(|e| format!("{}: {e}", p.id))?;
                    }
                    Ok(out)
                }
                (None, true) => Err(format!("{}: a panorama and the service gives no crop", p.id)),
                _ => Ok(got),
            }
        })
        .collect());
    let deferred = deferred.into_inner();
    let not_served: Vec<String> = got.iter().filter_map(|g| g.as_ref().err().filter(|e| !e.is_empty()).cloned()).collect();
    if deferred > 0 {
        eprintln!("{}: {} photos not fetched within the {} s budget: run again to add them", svc.id, deferred, d.fetch_budget_s);
    }
    if got.iter().all(|g| g.is_err()) && deferred > 0 && not_served.is_empty() {
        return Ok(None);
    }
    let (chosen, img_paths): (Vec<(Photo, [f64; 2])>, Vec<PathBuf>) = chosen.into_iter().zip(got).filter_map(|(c, g)| g.ok().map(|p| (c, p))).unzip();
    if chosen.is_empty() {
        bail!("{} served none of the photos inside this map square: {}", svc.id, not_served.join("; "));
    }
    // photos whose camera is known (cut from a panorama): level, at the crop's width
    let known_cam = |p: &Photo| -> Option<f64> { svc.crop.as_ref().filter(|_| p.fov >= d.pano_min_fov).map(|c| c.hfov) };
    let seg_dir = cache.join(format!("seg_{}", net::hash8(&d.model.params.to_string())));
    std::fs::create_dir_all(&seg_dir)?;
    let pairs: Vec<(PathBuf, PathBuf)> = chosen.iter().zip(&img_paths).map(|((p, _), i)| (i.clone(), seg_dir.join(format!("{}.seg", i.file_stem().and_then(|x| x.to_str()).unwrap_or(&p.id))))).collect();
    eprintln!("{}: {} photos served ({:.1}s)", svc.id, pairs.len(), t0.elapsed().as_secs_f64());
    let names = segment(&d, &pairs, &seg_dir)?;
    eprintln!("{}: segmented ({:.1}s)", svc.id, t0.elapsed().as_secs_f64());
    // groups: the map's, then the photo's
    let mut groups: Vec<String> = vec![];
    let scene = Scene::new(&map, &d.scene, &mut groups)?;
    let mut class_group: Vec<u8> = vec![];
    let ignore_g = "ignore";
    for n in &names {
        let g = d.photo.iter().find(|(pat, _)| matches(Some(n), pat)).map(|(_, g)| g.as_str()).unwrap_or("photo only");
        let id = match groups.iter().position(|x| x == g) {
            Some(i) => i,
            None => {
                groups.push(g.into());
                groups.len() - 1
            }
        } as u8;
        class_group.push(id);
    }
    let gi = |g: &str| groups.iter().position(|x| x == g).map(|i| i as u8);
    let mut ignore = vec![false; GROUP_IDS];
    for g in [ignore_g, "photo only"] {
        if let Some(i) = gi(g) {
            ignore[i as usize] = true;
        }
    }
    let pose_g: Vec<Vec<u8>> = d.pose_groups.iter().map(|part| part.iter().map(|g| gi(g).with_context(|| format!("pose group {g} is in neither the map nor the photo classes"))).collect::<Result<Vec<u8>>>()).collect::<Result<_>>()?;
    let [fw, fh] = d.fit_size;
    let [ow, oh] = d.out_size;
    let laterals = if fitted { range(d.lateral) } else { vec![0.0] };
    let yaw_range = if fitted { d.yaw_refine[0] } else { 0.0 };
    let shots: Vec<Shot> = chosen
        .iter()
        .zip(&pairs)
        .filter_map(|((p, q), (img, seg))| {
            let rgb = image::open(img).ok()?.to_rgb8();
            let (w, h) = (rgb.width() as usize, rgb.height() as usize);
            let raw = std::fs::read(seg).ok()?;
            if raw.len() != w * h {
                return None;
            }
            let g: Vec<u8> = raw.iter().map(|&c| *class_group.get(c as usize).unwrap_or(&UNKNOWN)).collect();
            let eye = [q[0], q[1], svc.camera_height];
            let heading = p.heading?;
            // the window of directions any fitted camera can see
            let span = d.hfov[1] + 2.0 * yaw_range;
            let right = [heading.to_radians().cos(), -heading.to_radians().sin()];
            let panos = laterals
                .iter()
                .copied()
                .map(|l| {
                    let p = [eye[0] + right[0] * l, eye[1] + right[1] * l];
                    (l, Pano::new(&scene, [p[0], p[1], scene.ground_at(p) + svc.camera_height], d.pano_deg, heading - span / 2.0, span, d.pano_elev[0], d.pano_elev[1]))
                })
                .collect();
            Some(Shot {
                p: p.clone(),
                eye,
                heading,
                panos,
                fit: resize(&g, w, h, fw, fh),
                full: resize(&g, w, h, ow, oh),
                rgb: image::imageops::resize(&rgb, ow as u32, oh as u32, image::imageops::FilterType::Triangle),
                seg: seg.clone(),
            })
        })
        .collect();
    if shots.len() != chosen.len() {
        bail!("{} photos could not be read or their segmentation does not match their size", chosen.len() - shots.len());
    }
    // per drive: pitch and field of view; per photo: yaw around the stated heading and a sideways shift
    let mut by_seq: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, s) in shots.iter().enumerate() {
        by_seq.entry(s.p.seq.clone()).or_default().push(i);
    }
    let view_of = |s: &Shot, li: usize, dyaw: f64, pitch: f64, hfov: f64| -> Vec<(u64, u64)> {
        let (_, pano) = &s.panos[li];
        let cam = Cam { eye: pano_eye(s, li, svc.camera_height, &scene), yaw: (s.heading + dyaw).to_radians(), pitch: pitch.to_radians(), hfov: hfov.to_radians() };
        iou_parts(&pano.view(&cam, fw, fh), &s.fit, &pose_g, &ignore)
    };
    let zero_l = shots.first().map(|s| s.panos.iter().enumerate().min_by(|a, b| a.1 .0.abs().total_cmp(&b.1 .0.abs())).map(|x| x.0).unwrap_or(0)).unwrap_or(0);
    // per photo: (lateral index, yaw offset)
    let mut per: Vec<(usize, f64)> = vec![(zero_l, 0.0); shots.len()];
    let mut drive_cam: BTreeMap<String, (f64, f64, f64)> = BTreeMap::new();
    let mid = ((d.pitch[0] + d.pitch[1]) / 2.0, (d.hfov[0] + d.hfov[1]) / 2.0);
    let yaws = if fitted { range([-d.yaw_refine[0], d.yaw_refine[0], d.yaw_refine[1]]) } else { vec![0.0] };
    for _round in 0..if fitted { d.fit_rounds } else { 1 } {
        for (seq, ids) in &by_seq {
            let combos: Vec<(f64, f64)> = match known_cam(&shots[ids[0]].p) {
                Some(f) => vec![(0.0, f)],
                None => range(d.pitch).into_iter().flat_map(|p| range(d.hfov).into_iter().map(move |f| (p, f))).collect(),
            };
            let best = combos
                .par_iter()
                .map(|&(p, f)| {
                    let mut acc = vec![(0, 0); pose_g.len()];
                    for &k in ids {
                        add_parts(&mut acc, &view_of(&shots[k], per[k].0, per[k].1, p, f));
                    }
                    (mean_iou(&acc), p, f)
                })
                .reduce(|| (f64::NEG_INFINITY, mid.0, mid.1), |a, b| if b.0 > a.0 { b } else { a });
            drive_cam.insert(seq.clone(), best);
        }
        let new: Vec<(usize, f64)> = (0..shots.len())
            .into_par_iter()
            .map(|k| {
                let (_, p, f) = drive_cam[&shots[k].p.seq];
                let mut b = (f64::NEG_INFINITY, per[k]);
                for li in 0..shots[k].panos.len() {
                    for &dy in &yaws {
                        let v = mean_iou(&view_of(&shots[k], li, dy, p, f));
                        if v > b.0 {
                            b = (v, (li, dy));
                        }
                    }
                }
                b.1
            })
            .collect();
        per = new;
    }
    let mut cams: Vec<Option<(Cam, f64, f64)>> = vec![None; shots.len()];
    eprintln!("{}: poses fitted ({:.1}s)", svc.id, t0.elapsed().as_secs_f64());
    let mut drive_fit = serde_json::Map::new();
    for (seq, ids) in &by_seq {
        let (v, p, f) = drive_cam[seq];
        drive_fit.insert(seq.clone(), json!({"photos": ids.len(), "pitch_deg": p, "hfov_deg": f, "pose_agreement": v}));
        for &k in ids {
            let s = &shots[k];
            let (li, dy) = per[k];
            let v = mean_iou(&view_of(s, li, dy, p, f));
            let cam = Cam { eye: pano_eye(s, li, svc.camera_height, &scene), yaw: (s.heading + dy).to_radians(), pitch: p.to_radians(), hfov: f.to_radians() };
            cams[k] = Some((cam, v, s.panos[li].0));
        }
    }
    // compare at the output size
    let out = map_dir.join(if fitted { "photos_fitted" } else { "photos" }).join(&svc.id);
    std::fs::create_dir_all(&out)?;
    let ng = groups.len();
    let mut conf = vec![vec![0u64; ng]; ng];
    let mut photo_only = vec![0u64; names.len()];
    let mut per_photo = vec![];
    let mut thin: BTreeMap<String, [u64; 4]> = BTreeMap::new();
    // ground cells seen in photos: (photo label counts, map label counts)
    let ground_g: Vec<bool> = (0..GROUP_IDS).map(|g| g < ng && d.ground.groups.contains(&groups[g])).collect();
    let mut seen: BTreeMap<(i64, i64), (Vec<u32>, Vec<u32>)> = BTreeMap::new();
    let stand_g: Vec<bool> = (0..GROUP_IDS).map(|g| g < ng && d.ground.standing.iter().any(|(x, _)| x == &groups[g])).collect();
    // per standing group, per cell: pixels placing a base there, and the farthest camera distance
    let mut bases: BTreeMap<u8, BTreeMap<(i64, i64), (u32, f64)>> = BTreeMap::new();
    let colour = |g: u8| -> [u8; 3] {
        if g == UNKNOWN {
            return [0, 0, 0];
        }
        *d.colour.get(&groups[g as usize]).unwrap_or(&d.unknown_colour)
    };
    for (k, s) in shots.iter().enumerate() {
        let Some((cam, fit, shift)) = cams[k] else { continue };
        let mv = view::render(&scene, &cam, ow, oh);
        let mut pc = vec![vec![0u64; ng]; ng];
        let seg = std::fs::read(&s.seg)?;
        for (i, (&m, &p)) in mv.iter().zip(&s.full).enumerate() {
            if m == UNKNOWN || p == UNKNOWN || ignore[p as usize] {
                continue;
            }
            pc[m as usize][p as usize] += 1;
            conf[m as usize][p as usize] += 1;
            // where on the ground the map shows ground: the photo's label there
            if ground_g[m as usize] && ground_g[p as usize] {
                let (az, el) = view::ray(&cam, ow, oh, (i % ow) as f64 + 0.5, (i / ow) as f64 + 0.5);
                if let Some(q) = scene.ground_hit(cam.eye, az, el) {
                    if (q[0] - cam.eye[0]).hypot(q[1] - cam.eye[1]) <= d.ground.reach {
                        let key = (((q[0] + half) / d.ground.cell) as i64, ((q[1] + half) / d.ground.cell) as i64);
                        let e = seen.entry(key).or_insert_with(|| (vec![0u32; ng], vec![0u32; ng]));
                        e.0[p as usize] += 1;
                        e.1[m as usize] += 1;
                    }
                }
            }
        }
        // where standing things meet the ground in the photo: the lowest pixel of each run of a
        // standing group in a column, just above ground
        for u in 0..ow {
            for v in (1..oh).rev() {
                let (below, here) = (s.full[v * ow + u], s.full[(v - 1) * ow + u]);
                if below == UNKNOWN || here == UNKNOWN || !ground_g[below as usize] || !stand_g[here as usize] {
                    continue;
                }
                let (az, el) = view::ray(&cam, ow, oh, u as f64 + 0.5, v as f64);
                let Some(q) = scene.ground_hit(cam.eye, az, el) else { continue };
                let dist = (q[0] - cam.eye[0]).hypot(q[1] - cam.eye[1]);
                if dist > d.ground.base_reach {
                    continue;
                }
                let key = (((q[0] + half) / d.ground.cell) as i64, ((q[1] + half) / d.ground.cell) as i64);
                let e = bases.entry(here).or_default().entry(key).or_insert((0, 0.0));
                e.0 += 1;
                e.1 = e.1.max(dist);
            }
        }
        // thin things (poles, signs): found when the other side shows the same group within a few
        // degrees along the same row, since a 30 cm pole a pose error of half a metre misses
        for (tg, tol) in &d.thin {
            let Some(g) = groups.iter().position(|x| x == tg) else { continue };
            let tp = (tol.to_radians() / cam.hfov * ow as f64).ceil() as usize;
            let st = thin.entry(tg.clone()).or_insert([0u64; 4]);
            for v in 0..oh {
                let row = v * ow;
                let known = |i: usize| mv[i] != UNKNOWN && s.full[i] != UNKNOWN && !ignore[s.full[i] as usize];
                let mut pm = vec![0usize; ow + 1];
                let mut pp = vec![0usize; ow + 1];
                for u in 0..ow {
                    pm[u + 1] = pm[u] + (mv[row + u] as usize == g) as usize;
                    pp[u + 1] = pp[u] + (s.full[row + u] as usize == g) as usize;
                }
                for u in 0..ow {
                    let i = row + u;
                    if !known(i) {
                        continue;
                    }
                    let (a, b) = (u.saturating_sub(tp), (u + tp + 1).min(ow));
                    if s.full[i] as usize == g {
                        st[0] += 1;
                        st[1] += (pm[b] > pm[a]) as u64;
                    }
                    if mv[i] as usize == g {
                        st[2] += 1;
                        st[3] += (pp[b] > pp[a]) as u64;
                    }
                }
            }
        }
        for &c in &seg {
            if (c as usize) < names.len() && groups[class_group[c as usize] as usize] == "photo only" {
                photo_only[c as usize] += 1;
            }
        }
        // three panels: photo, what the photo shows, what the map shows
        let mut img = image::RgbImage::new(ow as u32, 3 * oh as u32);
        image::imageops::replace(&mut img, &s.rgb, 0, 0);
        for i in 0..ow * oh {
            let (x, y) = ((i % ow) as u32, (i / ow) as u32);
            img.put_pixel(x, y + oh as u32, image::Rgb(colour(s.full[i])));
            img.put_pixel(x, y + 2 * oh as u32, image::Rgb(colour(mv[i])));
        }
        img.save(out.join(format!("{}.png", s.p.id)))?;
        let mut shares = serde_json::Map::new();
        for g in 0..ng {
            let (mp, ph, both) = ((0..ng).map(|j| pc[g][j]).sum::<u64>(), (0..ng).map(|j| pc[j][g]).sum::<u64>(), pc[g][g]);
            if mp + ph > 0 {
                shares.insert(groups[g].clone(), json!({"map_px": mp, "photo_px": ph, "both": both}));
            }
        }
        per_photo.push(json!({"id": s.p.id, "drive": s.p.seq, "time": s.p.time, "x": s.eye[0], "y": s.eye[1], "stated_heading_deg": s.heading, "yaw_deg": cam.yaw.to_degrees().rem_euclid(map::units::DEG_TURN), "sideways_shift_m": shift, "pitch_deg": cam.pitch.to_degrees(), "hfov_deg": cam.hfov.to_degrees(), "sun_elevation_deg": map::sun::elevation(&s.p.time, s.p.lat, s.p.lon), "pose_agreement": fit, "groups": shares}));
    }
    let thin_report: serde_json::Map<String, Value> = thin
        .iter()
        .map(|(g, st)| {
            let tol = d.thin.iter().find(|(x, _)| x == g).map(|x| x.1).unwrap_or(0.0);
            (g.clone(), json!({"within_deg": tol, "photo_px": st[0], "share_of_photo_the_map_shows_nearby": if st[0] > 0 { st[1] as f64 / st[0] as f64 } else { f64::NAN }, "map_px": st[2], "share_of_map_the_photo_shows_nearby": if st[2] > 0 { st[3] as f64 / st[2] as f64 } else { f64::NAN }}))
        })
        .collect();
    let mut summary = serde_json::Map::new();
    for g in 0..ng {
        let (mp, ph, both) = ((0..ng).map(|j| conf[g][j]).sum::<u64>(), (0..ng).map(|j| conf[j][g]).sum::<u64>(), conf[g][g]);
        if mp + ph == 0 {
            continue;
        }
        let shown_as: BTreeMap<String, u64> = (0..ng).filter(|&j| conf[j][g] > 0).map(|j| (groups[j].clone(), conf[j][g])).collect();
        summary.insert(
            groups[g].clone(),
            json!({
                "used_for_pose": pose_g.iter().any(|part| part.contains(&(g as u8))),
                "photo_px": ph, "map_px": mp, "both": both,
                "share_of_photo_the_map_also_shows": if ph > 0 { both as f64 / ph as f64 } else { f64::NAN },
                "share_of_map_the_photo_also_shows": if mp > 0 { both as f64 / mp as f64 } else { f64::NAN },
                "where_the_photo_shows_it_the_map_has": shown_as,
            }),
        );
    }
    // the ground as the photos saw it, drawn over the plan where it differs from the map
    let base = out.join("ground_base.png");
    crate::plan::render(&map, &base, None, Some(d.ground.px_per_m))?;
    let mut plan = image::open(&base)?.to_rgb8();
    std::fs::remove_file(&base)?;
    for px in plan.pixels_mut() {
        for c in px.0.iter_mut() {
            *c = (*c as f64 * d.ground.dim) as u8;
        }
    }
    let k = d.ground.px_per_m;
    let mut differ: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    let mut differ_cells = vec![];
    for ((i, j), (ph, mp)) in &seen {
        let n: u32 = ph.iter().sum();
        if (n as usize) < d.ground.min_obs {
            continue;
        }
        let (pg, pn) = ph.iter().enumerate().max_by_key(|x| x.1).unwrap();
        let (mg, _) = mp.iter().enumerate().max_by_key(|x| x.1).unwrap();
        if pg == mg || (*pn as f64) < d.ground.majority * n as f64 {
            continue;
        }
        *differ.entry(groups[mg].clone()).or_default().entry(groups[pg].clone()).or_default() += 1;
        differ_cells.push(json!([(*i as f64 + 0.5) * d.ground.cell - half, (*j as f64 + 0.5) * d.ground.cell - half, groups[mg], groups[pg]]));
        let c = colour(pg as u8);
        let (x0, y0) = (*i as f64 * d.ground.cell * k, (2.0 * half - (*j + 1) as f64 * d.ground.cell) * k);
        let sz = (d.ground.cell * k).ceil() as u32;
        for dy in 0..sz {
            for dx in 0..sz {
                let (x, y) = (x0 as u32 + dx, y0 as u32 + dy);
                if x < plan.width() && y < plan.height() {
                    plan.put_pixel(x, y, image::Rgb(c));
                }
            }
        }
    }
    // bases seen in the photos against the map's things of the same group
    let mut base_report = serde_json::Map::new();
    for (g, cells) in &bases {
        let gname = groups[*g as usize].clone();
        let tol = d.ground.standing.iter().find(|(x, _)| *x == gname).map(|x| x.1).unwrap_or(0.0);
        let lines: Vec<Vec<[f64; 2]>> = match gname.as_str() {
            "building" => map.buildings.iter().flat_map(|b| b.rings.clone()).collect(),
            _ => map.barriers.iter().filter(|b| d.scene.barrier.get(&b.kind) == Some(&gname)).map(|b| b.line.clone()).collect(),
        };
        // a base placed from far away is placed loosely: a pitch error moves it by about
        // pitch_error * distance^2 / camera height
        let near = |q: [f64; 2], dist: f64| -> bool {
            let t = tol + d.ground.pitch_error.to_radians() * dist * dist / svc.camera_height;
            lines.iter().any(|l| l.windows(2).any(|sg| map::gx::seg_dist(map::gx::P { x: q[0], y: q[1] }, map::gx::P { x: sg[0][0], y: sg[0][1] }, map::gx::P { x: sg[1][0], y: sg[1][1] }) <= t))
        };
        let (mut n, mut hit) = (0usize, 0usize);
        let mut listed = vec![];
        let c = colour(*g);
        for ((i, j), (cnt, dist)) in cells {
            if *cnt < d.ground.min_base_px {
                continue;
            }
            let q = [(*i as f64 + 0.5) * d.ground.cell - half, (*j as f64 + 0.5) * d.ground.cell - half];
            n += 1;
            let ok = near(q, *dist);
            hit += ok as usize;
            listed.push(json!([q[0], q[1], *dist, ok]));
            // drawn as a ring when the map has it, a filled square when it does not
            let (x0, y0) = ((*i as f64 * d.ground.cell * k) as i64, ((2.0 * half - (*j + 1) as f64 * d.ground.cell) * k) as i64);
            let sz = (d.ground.cell * k).ceil() as i64 + 2;
            for dy in -1..sz {
                for dx in -1..sz {
                    let edge = dx == -1 || dy == -1 || dx == sz - 1 || dy == sz - 1;
                    if ok && !edge {
                        continue;
                    }
                    let (x, y) = (x0 + dx, y0 + dy);
                    if x >= 0 && y >= 0 && (x as u32) < plan.width() && (y as u32) < plan.height() {
                        plan.put_pixel(x as u32, y as u32, image::Rgb(c));
                    }
                }
            }
        }
        base_report.insert(gname, json!({"cells_seen": n, "with_the_map_within_m": tol, "share_the_map_has": if n > 0 { hit as f64 / n as f64 } else { f64::NAN }, "cells_x_y_dist_has": listed}));
    }
    plan.save(out.join("ground_seen.png"))?;
    let total: u64 = photo_only.iter().sum();
    let only: BTreeMap<String, u64> = photo_only.iter().enumerate().filter(|(_, n)| **n > 0).map(|(i, n)| (names[i].clone(), *n)).collect();
    let report = json!({
        "service": svc.id, "attribution": svc.attribution,
        "pose_note": if svc.crop.is_some() { "panoramas: cut level at the crop's field of view along the stated heading, so no pitch or field of view is fitted for them" } else { "" },
        "pose": if fitted { "per photo: yaw and sideways shift fitted to the map (comparison only, not evidence); per drive: pitch and field of view fitted" } else { "per photo: the phone's position and stated heading (travel direction where they disagree); per drive: pitch and field of view fitted" },
        "drives_near": drives.len(), "night_by_sun_elevation": night, "without_a_readable_time": no_time, "min_sun_elev_deg": d.min_sun_elev_deg,
        "stated_heading_vs_travel_deg": {
            "photos_inside": stated_off.len(), "drive_bends_or_stands_there": no_track, "drives_stating_one_heading_for_all_photos": constant_heading_drives,
            "median": quantile(&stated_off, 0.5), "p90": quantile(&stated_off, crate::P90),
            "within_heading_agree": stated_off.iter().filter(|o| **o <= d.heading_agree).count(),
        },
        "photos_inside_at_spacing": at_spacing, "photos_kept": at_kept, "on_a_bridge_deck_the_map_gives_no_height_for": on_bridge, "photos_deferred_to_next_run": deferred, "without_heading": no_heading, "headings_taken_from_travel": from_travel, "not_served": not_served,
        "compared": per_photo.len(),
        "drives": drive_fit, "groups": summary,
        "photo_classes_the_map_has_no_counterpart_for_px": only, "photo_only_px_total": total,
        "ground_cells_where_photos_differ_from_the_map": differ, "differing_cells_x_y_map_photo": differ_cells, "thin_groups": thin_report, "standing_things_seen_at_their_base": base_report, "ground_cell_m": d.ground.cell,
        "photos": per_photo, "seconds": t0.elapsed().as_secs_f64(),
    });
    std::fs::write(out.join("report.json"), serde_json::to_string_pretty(&report)?)?;
    Ok(Some(format!("{} photos ({} pose): {} night by sun elevation, {} without a time, {} inside and served ({} not served), {} compared in {:.1}s -> {}", svc.id, if fitted { "fitted" } else { "stated" }, night, no_time, chosen.len(), not_served.len(), report["compared"], t0.elapsed().as_secs_f64(), out.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travel_axis_follows_the_drive() {
        let t = Track { photos: 12, radius: 30.0, bend: 0.2, min_span: 10.0 };
        // driving south along x = 5, one photo every 3 m
        let south: Vec<[f64; 2]> = (0..20).map(|k| [5.0, 40.0 - 3.0 * k as f64]).collect();
        let h = travel_axis(&south, 10, &t).unwrap();
        assert!((h - 180.0).abs() < 1e-6, "{h}");
        // driving east
        let east: Vec<[f64; 2]> = (0..20).map(|k| [3.0 * k as f64, 0.0]).collect();
        assert!((travel_axis(&east, 3, &t).unwrap() - 90.0).abs() < 1e-6);
        // a right-angle corner is a bend; standing still spans nothing
        let corner: Vec<[f64; 2]> = (0..10).map(|k| [3.0 * k as f64, 0.0]).chain((1..10).map(|k| [27.0, -3.0 * k as f64])).collect();
        assert!(travel_axis(&corner, 9, &t).is_none());
        let still: Vec<[f64; 2]> = (0..20).map(|k| [0.1 * k as f64, 0.0]).collect();
        assert!(travel_axis(&still, 10, &t).is_none());
    }
}
