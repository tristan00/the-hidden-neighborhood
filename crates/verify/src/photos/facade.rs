use super::check::Posed;
use super::pose::{inside_rings, seg_dist};
use super::scene3d::Scene3D;
use super::{quantile, Def, Service};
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
    parser: String,
    clip: String,
    classes: BTreeMap<String, Vec<String>>,
    min_blob_px: usize,
    building: String,
    min_px: usize,
    step: f64,
    reach: f64,
    labels: BTreeMap<String, BTreeMap<String, Label>>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Label {
    text: String,
    map: Vec<String>,
}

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

fn bearing(eye: [f64; 2], p: [f64; 2]) -> f64 {
    (p[0] - eye[0]).atan2(p[1] - eye[1])
}
fn turn(a: f64, b: f64) -> f64 {
    (a - b + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}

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

fn spacing(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(|a, b| a.total_cmp(b));
    let gaps: Vec<f64> = v.windows(2).map(|w| (w[1] - w[0]).to_degrees()).collect();
    quantile(&gaps, 0.5)
}

fn ray_az(yaw: f64, pitch: f64, hfov: f64, w: usize, h: usize, u: f64, v: f64) -> f64 {
    let f = (w as f64 / 2.0) / (hfov / 2.0).tan();
    let dx = u - w as f64 / 2.0;
    let dy = h as f64 / 2.0 - v;
    let x = f * pitch.cos() - dy * pitch.sin();
    yaw + dx.atan2(x)
}

#[derive(Deserialize)]
struct RenderCamera {
    near: f64,
}

fn hit_at_depth(map: &Map, eye: [f64; 2], az: f64, depth: f32, f: &FacadeDef) -> Option<usize> {
    if depth.is_finite() {
        let q = [eye[0] + az.sin() * depth as f64, eye[1] + az.cos() * depth as f64];
        if let Some(b) = map.buildings.iter().position(|b| {
            inside_rings(&b.rings, q) || b.rings.iter().any(|r| r.iter().zip(r.iter().cycle().skip(1)).any(|(a, c)| seg_dist(q, *a, *c) <= 1.0))
        }) {
            return Some(b);
        }
    }
    hit(map, eye, az, f)
}

pub(super) fn run(d: &Def, svc: &Service, map: &Map, scene: &Scene3D, groups: &[String], posed: &[Posed], out: &Path) -> Result<Value> {
    let f = &d.facade;
    let Some(bg) = groups.iter().position(|g| *g == f.building).map(|g| g as u8) else { return Ok(json!({"reason": "no building group"})) };
    let near = map::defs::load::<RenderCamera>("render/camera")?.near;
    let [ow, oh] = d.out_size;
    let dir = out.join("facade");
    std::fs::create_dir_all(&dir)?;
    let mut per_bld: BTreeMap<usize, Vec<(&Posed, usize, f64, f64, [usize; 4], usize)>> = BTreeMap::new();
    for s in posed {
        let ground_z = scene.ground_or_deck_at(map, s.xy);
        let eye = [s.xy[0], s.xy[1], ground_z + svc.camera_height];
        let buf = scene.render(eye, s.pose.heading, s.pose.pitch, s.pose.roll, s.pose.hfov, near, ow, oh);
        let both: Vec<usize> = (0..ow * oh).filter(|&i| buf.group[i] == bg && s.full[i] == bg).collect();
        if both.len() < f.min_px {
            continue;
        }
        let (u0, u1) = both.iter().fold((usize::MAX, 0), |(a, b), &i| (a.min(i % ow), b.max(i % ow)));
        let (v0, v1) = both.iter().fold((usize::MAX, 0), |(a, b), &i| (a.min(i / ow), b.max(i / ow)));
        let uc = both.iter().map(|i| (i % ow) as f64).sum::<f64>() / both.len() as f64;
        let mid = (v0 + v1) as f64 / 2.0;
        let (yaw, pitch, hfov) = (s.pose.heading.to_radians(), s.pose.pitch.to_radians(), s.pose.hfov.to_radians());
        let az = ray_az(yaw, pitch, hfov, ow, oh, uc, mid);
        let idx = (mid.round() as usize).min(oh - 1) * ow + (uc.round() as usize).min(ow - 1);
        let Some(b) = hit_at_depth(map, s.xy, az, buf.depth[idx], f) else { continue };
        let a0 = ray_az(yaw, pitch, hfov, ow, oh, u0 as f64, mid);
        let a1 = ray_az(yaw, pitch, hfov, ow, oh, u1 as f64 + 1.0, mid);
        per_bld.entry(b).or_default().push((s, b, a0, a1, [u0, u1, v0, v1], both.len()));
    }
    let mut crops = vec![];
    for (_, mut list) in per_bld {
        list.sort_by(|x, y| y.5.cmp(&x.5));
        let mut chosen = Vec::with_capacity(4);
        let mut bins = Vec::with_capacity(4);
        for item in &list {
            if chosen.len() >= 4 {
                break;
            }
            let az = (item.2 + item.3) * 0.5;
            let bin = (az.rem_euclid(std::f64::consts::TAU).to_degrees() / 45.0).floor() as i32;
            if !bins.contains(&bin) {
                bins.push(bin);
                chosen.push(*item);
            }
        }
        for item in list {
            if chosen.len() >= 4 {
                break;
            }
            if !chosen.iter().any(|c| c.0.p.id == item.0.p.id) {
                chosen.push(item);
            }
        }
        for (s, b, a0, a1, [u0, u1, v0, v1], _) in chosen {
            let img = image::open(&s.img).with_context(|| s.img.display().to_string())?.to_rgb8();
            let (sx, sy) = (img.width() as f64 / ow as f64, img.height() as f64 / oh as f64);
            let (x, y) = ((u0 as f64 * sx) as u32, (v0 as f64 * sy) as u32);
            let (w, h) = ((((u1 + 1 - u0) as f64) * sx) as u32, (((v1 + 1 - v0) as f64) * sy) as u32);
            let crop = image::imageops::crop_imm(&img, x, y, w.max(1), h.max(1)).to_image();
            let path = dir.join(format!("{}.png", s.p.id));
            crop.save(&path)?;
            crops.push((s, b, a0, a1, path));
        }
    }
    if crops.is_empty() {
        return Ok(json!({"read": 0, "reason": "no compared photo shows a building the map also shows"}));
    }
    sources::model::ensure(&f.python, &f.packages)?;
    let list: Vec<String> = crops.iter().map(|c| c.4.display().to_string()).collect();
    let lp = dir.join("list.json");
    std::fs::write(&lp, serde_json::to_string(&list)?)?;
    let texts: BTreeMap<&String, Vec<&String>> = f.labels.iter().map(|(g, ls)| (g, ls.values().map(|l| &l.text).collect())).collect();
    let cfg = json!({"parser": f.parser, "clip": f.clip, "classes": f.classes, "min_blob_px": f.min_blob_px, "texts": texts});
    let script = map::defs::root().join(&f.script);
    let mut cmd = std::process::Command::new(&f.python);
    cmd.arg(&script)
        .arg(&lp)
        .arg(cfg.to_string())
        .env("HF_HOME", sources::net::cache_root().join("hub"));
    let o = sources_core::python::run_command_timeout(
        &mut cmd,
        std::time::Duration::from_secs(300),
        &script.display().to_string(),
    )?;
    if !o.status.success() {
        bail!("{} failed: {}", f.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(d.error_lines).collect::<Vec<_>>().join(" | "));
    }
    let read: Vec<Value> = serde_json::from_str(String::from_utf8_lossy(&o.stdout).lines().last().context("facade reader printed nothing")?)?;
    let mut rows = vec![];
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
            "wall_colour": r["wall_colour"], "door_cxs": r["door_cxs"],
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
