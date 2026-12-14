//! Facades read in the street photos (EVL-021, EVL-022), an independent check of what the map
//! draws on a wall: for each compared photo, the building both the photo and the map show, found
//! by the map's ray cast along the middle of the shared building pixels, is cut out of the photo
//! and read by tools/facade_read.py: a facade parser counts its windows, doors and balconies and
//! where the windows stand across the crop, and a zero-shot image-text model weighs its wall and
//! roof material among the label groups of defs/photos.toml [facade]. Beside them: the map's
//! openings on the walls facing the camera within the crop's bearings and the building's wall and
//! roof material, each labelled observed, filled or unstated. Reported only (photos/<service>/
//! facade.json); the builder never reads it, and no fill rate or render is ever tuned on it.

use super::check::Posed;
use super::pose::inside_rings;
use super::{quantile, Def, Service};
use crate::view::{self, Cam, Scene};
use anyhow::{bail, Context, Result};
use map::schema::{Building, Map};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct FacadeDef {
    script: String,
    python: String,
    packages: Vec<(String, String)>,
    /// the facade parser and the image-text model (Hugging Face hub ids), the parser's class names
    /// counted as windows, doors and balconies, the smallest blob counted (px)
    parser: String,
    clip: String,
    classes: BTreeMap<String, Vec<String>>,
    min_blob_px: usize,
    /// the label group a building is, the fewest shared building pixels a photo is read with
    building: String,
    min_px: usize,
    /// the ray along the building's middle: steps (m) out to `reach` (m)
    step: f64,
    reach: f64,
    /// zero-shot labels: group (wall, roof) -> label -> its text and the map materials it stands for
    labels: BTreeMap<String, BTreeMap<String, Label>>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Label {
    text: String,
    map: Vec<String>,
}

/// the building hit along a bearing from the eye
fn hit(map: &Map, eye: [f64; 2], az: f64, d: &FacadeDef) -> Option<usize> {
    let mut t = 0.0;
    while t <= d.reach {
        let q = [eye[0] + az.sin() * t, eye[1] + az.cos() * t];
        if let Some(b) = map.buildings.iter().position(|b| inside_rings(&b.rings, q)) {
            return Some(b);
        }
        t += d.step;
    }
    None
}

/// where an attribute of a building came from
fn from(b: &Building, attr: &str, value: &str) -> &'static str {
    if value.is_empty() {
        "unstated"
    } else if b.filled.iter().any(|f| f == attr) {
        "filled"
    } else if b.inferred.iter().any(|f| f == attr) {
        "inferred"
    } else {
        "observed"
    }
}

/// the compass bearing (radians) from the eye to a point, and the difference of two bearings
fn bearing(eye: [f64; 2], p: [f64; 2]) -> f64 {
    (p[0] - eye[0]).atan2(p[1] - eye[1])
}
fn turn(a: f64, b: f64) -> f64 {
    (a - b + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}

/// the map's openings of a kind on the walls of `b` facing the eye, within the bearings [a0, a1]:
/// their bearings, and whether any was filled
fn openings(b: &Building, kind: &str, eye: [f64; 2], a0: f64, a1: f64) -> (Vec<f64>, usize) {
    let (mut out, mut filled) = (vec![], 0);
    let n = b.rings.first().map_or(1, |r| r.len().max(1)) as f64;
    let c = b.rings.first().map_or([0.0, 0.0], |r| r.iter().fold([0.0, 0.0], |s, q| [s[0] + q[0] / n, s[1] + q[1] / n]));
    for o in b.openings.iter().filter(|o| o.kind == kind) {
        let rings = match o.part {
            Some(pi) => b.parts.get(pi).map(|p| &p.rings),
            None => Some(&b.rings),
        };
        let Some(r) = rings.and_then(|r| r.get(o.ring)) else { continue };
        let (Some(a), Some(e)) = (r.get(o.edge), r.get((o.edge + 1) % r.len())) else { continue };
        let l = (e[0] - a[0]).hypot(e[1] - a[1]);
        if l <= 0.0 {
            continue;
        }
        let u = [(e[0] - a[0]) / l, (e[1] - a[1]) / l];
        let p = [a[0] + u[0] * o.along, a[1] + u[1] * o.along];
        // the wall's outward normal: away from the outline's centre
        let mut nn = [u[1], -u[0]];
        if nn[0] * (p[0] - c[0]) + nn[1] * (p[1] - c[1]) < 0.0 {
            nn = [-nn[0], -nn[1]];
        }
        if nn[0] * (eye[0] - p[0]) + nn[1] * (eye[1] - p[1]) <= 0.0 {
            continue;
        }
        let az = bearing(eye, p);
        if turn(az, a0) >= 0.0 && turn(a1, az) >= 0.0 {
            out.push(az);
            filled += !o.filled_by.is_empty() as usize;
        }
    }
    (out, filled)
}

/// the median gap (degrees) between neighbouring bearings
fn spacing(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(|a, b| a.total_cmp(b));
    let gaps: Vec<f64> = v.windows(2).map(|w| (w[1] - w[0]).to_degrees()).collect();
    quantile(&gaps, 0.5)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run(d: &Def, svc: &Service, map: &Map, scene: &Scene, groups: &[String], posed: &[Posed], out: &Path) -> Result<Value> {
    let f = &d.facade;
    let Some(bg) = groups.iter().position(|g| *g == f.building).map(|g| g as u8) else { return Ok(json!({"reason": "no building group"})) };
    let [ow, oh] = d.out_size;
    let dir = out.join("facade");
    std::fs::create_dir_all(&dir)?;
    // (photo, building, bearings, crop path)
    let mut crops = vec![];
    for s in posed {
        let ground_z = scene.ground_at(s.xy);
        let eye = [s.xy[0], s.xy[1], ground_z + svc.camera_height];
        let c = Cam { eye, yaw: s.pose.heading.to_radians(), pitch: s.pose.pitch.to_radians(), hfov: s.pose.hfov.to_radians() };
        let mv = view::render(scene, &c, ow, oh);
        let both: Vec<usize> = (0..ow * oh).filter(|&i| mv[i] == bg && s.full[i] == bg).collect();
        if both.len() < f.min_px {
            continue;
        }
        let (u0, u1) = both.iter().fold((usize::MAX, 0), |(a, b), &i| (a.min(i % ow), b.max(i % ow)));
        let (v0, v1) = both.iter().fold((usize::MAX, 0), |(a, b), &i| (a.min(i / ow), b.max(i / ow)));
        let uc = both.iter().map(|i| (i % ow) as f64).sum::<f64>() / both.len() as f64;
        let mid = (v0 + v1) as f64 / 2.0;
        let (az, _) = view::ray(&c, ow, oh, uc, mid);
        let Some(b) = hit(map, s.xy, az, f) else { continue };
        let (a0, _) = view::ray(&c, ow, oh, u0 as f64, mid);
        let (a1, _) = view::ray(&c, ow, oh, u1 as f64 + 1.0, mid);
        // the crop at the photo's own size
        let img = image::open(&s.img).with_context(|| s.img.display().to_string())?.to_rgb8();
        let (sx, sy) = (img.width() as f64 / ow as f64, img.height() as f64 / oh as f64);
        let (x, y) = ((u0 as f64 * sx) as u32, (v0 as f64 * sy) as u32);
        let (w, h) = ((((u1 + 1 - u0) as f64) * sx) as u32, (((v1 + 1 - v0) as f64) * sy) as u32);
        let crop = image::imageops::crop_imm(&img, x, y, w.max(1), h.max(1)).to_image();
        let path = dir.join(format!("{}.png", s.p.id));
        crop.save(&path)?;
        crops.push((s, b, a0, a1, path));
    }
    if crops.is_empty() {
        return Ok(json!({"read": 0, "reason": "no compared photo shows a building the map also shows"}));
    }
    // read every crop at once
    sources::model::ensure(&f.python, &f.packages)?;
    let list: Vec<String> = crops.iter().map(|c| c.4.display().to_string()).collect();
    let lp = dir.join("list.json");
    std::fs::write(&lp, serde_json::to_string(&list)?)?;
    let texts: BTreeMap<&String, Vec<&String>> = f.labels.iter().map(|(g, ls)| (g, ls.values().map(|l| &l.text).collect())).collect();
    let cfg = json!({"parser": f.parser, "clip": f.clip, "classes": f.classes, "min_blob_px": f.min_blob_px, "texts": texts});
    let script = map::defs::root().join(&f.script);
    let o = std::process::Command::new(&f.python).arg(&script).arg(&lp).arg(cfg.to_string()).env("HF_HOME", sources::net::cache_root().join("hub")).output().with_context(|| format!("running {}", script.display()))?;
    if !o.status.success() {
        bail!("{} failed: {}", f.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(d.error_lines).collect::<Vec<_>>().join(" | "));
    }
    let read: Vec<Value> = serde_json::from_str(String::from_utf8_lossy(&o.stdout).lines().last().context("facade reader printed nothing")?)?;
    let mut rows = vec![];
    // agreement of material by where the map's value came from: group -> from -> [agree, compared]
    let mut agree: BTreeMap<String, BTreeMap<&str, [usize; 2]>> = BTreeMap::new();
    let mut window_diff: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for ((s, bi, a0, a1, _), r) in crops.iter().zip(&read) {
        let b = &map.buildings[*bi];
        let eye = s.xy;
        let (wins, wf) = openings(b, "window", eye, *a0, *a1);
        let (doors, df) = openings(b, "door", eye, *a0, *a1);
        let mut materials = serde_json::Map::new();
        for (group, attr, value) in [("wall", "wall_material", &b.wall_material), ("roof", "roof_material", &b.roof_material)] {
            let Some(ls) = f.labels.get(group) else { continue };
            let top = r[group].as_array().and_then(|p| p.iter().enumerate().filter_map(|(i, x)| x.as_f64().map(|x| (i, x))).max_by(|a, b| a.1.total_cmp(&b.1)));
            let Some((k, p)) = top else { continue };
            let (name, label) = ls.iter().nth(k).context("label index")?;
            let src = from(b, attr, value);
            let same = label.map.iter().any(|m| m == value);
            if src != "unstated" {
                let e = agree.entry(group.to_string()).or_default().entry(src).or_insert([0, 0]);
                e[0] += same as usize;
                e[1] += 1;
            }
            materials.insert(group.into(), json!({"photo": name, "p": p, "map": value, "map_from": src, "agree": same}));
        }
        let photo_windows = r["windows"].as_u64().unwrap_or(0) as f64;
        let wsrc = if wins.is_empty() { "none drawn" } else if wf == wins.len() { "filled" } else if wf == 0 { "observed" } else { "mixed" };
        window_diff.entry(wsrc).or_default().push(photo_windows - wins.len() as f64);
        rows.push(json!({
            "id": s.p.id, "building": bi, "materials": materials,
            "windows": {"photo": r["windows"], "map": wins.len(), "map_filled": wf, "photo_spacing_deg": r["window_spacing"].as_f64().map(|x| x * turn(*a1, *a0).to_degrees()), "map_spacing_deg": spacing(wins)},
            "doors": {"photo": r["doors"], "map": doors.len(), "map_filled": df}, "balconies_photo": r["balconies"],
        }));
    }
    let report = json!({
        "read": rows.len(),
        "how": "the building both the photo and the map show, cut out of the photo and read by a facade parser and a zero-shot material model; beside it the map's openings facing the camera within the crop's bearings and its materials, labelled observed, inferred, filled or unstated; a check only, never read by the builder or used to tune fill",
        "material_agreement": agree,
        "window_count_photo_minus_map_median": window_diff.iter().map(|(k, v)| (k.to_string(), quantile(v, 0.5))).collect::<BTreeMap<_, _>>(),
        "rows": rows,
    });
    std::fs::write(out.join("facade.json"), serde_json::to_string_pretty(&report)?)?;
    Ok(json!({"read": report["read"], "material_agreement": report["material_agreement"], "window_count_photo_minus_map_median": report["window_count_photo_minus_map_median"]}))
}
