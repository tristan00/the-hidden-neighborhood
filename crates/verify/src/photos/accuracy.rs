//! How accurate the photo-only pose is, measured on photos whose pose is known: perspective views
//! cut from 360-degree panoramas whose rig states the centre column's compass direction and the
//! camera's tilt (pitch and roll; panoramas stating no tilt are not known to be level and are not used) at a random heading, pitch and field of view drawn from a seeded generator.
//! The estimator sees only the cut view, its drive's positions and, for the first estimate, the
//! field of view as metadata would give it (never the rig's heading); the second estimate gets no
//! field of view. Errors are the estimate against the cut's known pose; the drive's own position
//! noise is the scatter of its positions about its straight runs (no survey truth exists). Nothing
//! here reads a map.
//!
//! Run on development sites (`--site`), the same run measures the road's far-end elevation in a
//! level view, the value `pose.horizon_deg` takes; run on a test place it gives the errors reported
//! there. No value is chosen on a test place's photos.

use map::proj::Proj;
use sources::net;
use anyhow::{Context, Result};
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use super::check::class_groups;
use super::fetch::{crop_pano, list_panoramax};
use super::pose::{across_track, pose, road_ahead, travel_axis, Cues, FovFrom};
use super::sheet::Rng;
use super::{quantile, Def, GROUP_IDS};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AccuracyDef {
    /// the service whose panoramas give known poses
    service: String,
    /// panoramas sampled per place, and the generator's seed
    photos: usize,
    seed: u64,
    /// the cut view's heading is the rig's +- this (degrees), its pitch +- this (degrees); its field
    /// of view anywhere in `pose.hfov_range`
    yaw_offset: f64,
    pitch_offset: f64,
    /// development sites (defs/site_list.toml) whose panoramas set `pose.horizon_deg`
    pub calibration_sites: Vec<String>,
}

struct Case {
    id: String,
    truth_heading: f64,
    truth_pitch: f64,
    truth_hfov: f64,
    rig: f64,
    travel: Option<f64>,
    across: Option<f64>,
    img: PathBuf,
}

/// sample, cut, segment and pose the panoramas of the square at (lat, lon); write
/// `out/pose_accuracy.json` and return it
pub fn measure(lat: f64, lon: f64, half: f64, out: &Path, label: &str) -> Result<Value> {
    let t0 = std::time::Instant::now();
    let d: Def = map::defs::load("photos")?;
    let a = &d.accuracy;
    let svcs = super::load_services(&d)?;
    let svc = svcs.iter().find(|s| s.id == a.service).with_context(|| format!("accuracy service {} is not among defs/photos.toml services", a.service))?;
    let crop = svc.crop.as_ref().with_context(|| format!("{} cuts no views", svc.id))?;
    let cache = net::cache_root().join("photos").join(&svc.id);
    std::fs::create_dir_all(cache.join("img"))?;
    let drives = list_panoramax(svc, lat, lon, half, &cache)?;
    let proj = Proj::new(lat, lon);
    // every panorama inside the square with a stated centre direction, by drive
    let mut by_drive: Vec<Vec<(super::Photo, Option<f64>, Option<f64>)>> = vec![];
    for ps in drives.values() {
        let pos: Vec<[f64; 2]> = ps.iter().map(|p| { let c = proj.fwd(p.lat, p.lon); [c.x, c.y] }).collect();
        let v: Vec<_> = ps
            .iter()
            .enumerate()
            .filter(|(i, p)| p.fov >= d.pano_min_fov && p.azimuth.is_some() && p.tilt.is_some() && !p.url.is_empty() && pos[*i][0].abs() <= half && pos[*i][1].abs() <= half)
            .map(|(i, p)| (p.clone(), travel_axis(&pos, i, &d.track), across_track(&pos, i, &d.track)))
            .collect();
        if !v.is_empty() {
            by_drive.push(v);
        }
    }
    let available: usize = by_drive.iter().map(Vec::len).sum();
    // an even draw across drives: drives in a random order, one random panorama from each in turn
    let mut rng = Rng::new(a.seed);
    for v in by_drive.iter_mut() {
        rng.shuffle(v);
    }
    rng.shuffle(&mut by_drive);
    let mut picked = vec![];
    let mut k = 0;
    while picked.len() < a.photos.min(available) {
        for v in &by_drive {
            if let Some(x) = v.get(k) {
                if picked.len() < a.photos {
                    picked.push(x.clone());
                }
            }
        }
        k += 1;
    }
    let hr = d.pose.hfov_range;
    let draws: Vec<(f64, f64, f64)> = picked.iter().map(|_| (rng.range(-a.yaw_offset, a.yaw_offset), rng.range(-a.pitch_offset, a.pitch_offset), rng.range(hr[0], hr[1]))).collect();
    let cases: Vec<Result<Case>> = picked
        .par_iter()
        .zip(&draws)
        .map(|((p, travel, across), &(dy, dp, hf))| {
            let path = cache.join("img").join(format!("{}.jpg", p.id));
            net::cached_bytes(&path, || net::get(&p.url))?;
            let out = cache.join("img").join(format!("{}_known_{}.jpg", p.id, net::hash8(&format!("{dy} {dp} {hf} {:?} {:?}", p.tilt, crop.size))));
            if !out.exists() {
                let pano = image::open(&path).with_context(|| p.id.clone())?.to_rgb8();
                crop_pano(&pano, dy, p.tilt.unwrap_or_default(), dp, hf, crop.size[0], crop.size[1]).save(&out)?;
            }
            let rig = p.azimuth.unwrap_or(0.0);
            Ok(Case { id: p.id.clone(), truth_heading: (rig + dy).rem_euclid(map::units::DEG_TURN), truth_pitch: dp, truth_hfov: hf, rig, travel: *travel, across: *across, img: out })
        })
        .collect();
    let mut failed = vec![];
    let cases: Vec<Case> = cases.into_iter().filter_map(|c| c.map_err(|e| failed.push(format!("{e:#}"))).ok()).collect();
    let seg_dir = cache.join(format!("seg_{}", net::hash8(&d.model.params.to_string())));
    std::fs::create_dir_all(&seg_dir)?;
    let pairs: Vec<(PathBuf, PathBuf)> = cases.iter().map(|c| (c.img.clone(), seg_dir.join(format!("{}.seg", c.img.file_stem().and_then(|x| x.to_str()).unwrap_or(&c.id))))).collect();
    let names = super::score::segment(&d, &pairs, &seg_dir)?;
    let mut groups: Vec<String> = vec![];
    let class_group = class_groups(&d, &names, &mut groups);
    let road_g: Vec<bool> = (0..GROUP_IDS).map(|g| g < groups.len() && d.pose.road_groups.contains(&groups[g])).collect();
    let rows: Vec<Value> = cases
        .par_iter()
        .zip(&pairs)
        .filter_map(|(c, (_, seg))| {
            let rgb = image::open(&c.img).ok()?.to_rgb8();
            let (w, h) = (rgb.width() as usize, rgb.height() as usize);
            let raw = std::fs::read(seg).ok()?;
            let g: Vec<u8> = raw.iter().map(|&x| *class_group.get(x as usize).unwrap_or(&crate::view::UNKNOWN)).collect();
            let ew = d.pose.edge_width as usize;
            let eh = (h * ew / w).max(1);
            let small = super::score::resize(&g, w, h, ew, eh);
            let road: Vec<bool> = small.iter().map(|&x| x != crate::view::UNKNOWN && road_g[x as usize]).collect();
            let grey = image::imageops::grayscale(&image::imageops::resize(&rgb, ew as u32, eh as u32, image::imageops::FilterType::Triangle));
            let cues = |meta: Option<f64>| Cues { stated: None, travel: c.travel, meta_hfov: meta, level: false, road: &road, grey: &grey, w: ew, h: eh };
            let with = pose(&cues(Some(c.truth_hfov)), &d.pose);
            let without = pose(&cues(None), &d.pose);
            // the road's far end in the level frame: its elevation in the view plus the view's pitch
            let road_end = road_ahead(&road, ew, eh, c.truth_hfov, &d.pose).map(|(_, el)| el + c.truth_pitch);
            Some(json!({
                "id": c.id, "truth": {"heading": c.truth_heading, "pitch": c.truth_pitch, "hfov": c.truth_hfov},
                "rig_azimuth": c.rig, "travel": c.travel, "across_track_m": c.across,
                "travel_vs_rig_deg": c.travel.map(|t| map::units::bearing_gap(t, c.rig)),
                "road_end_level_elevation_deg": road_end,
                "with_metadata_fov": with.map(|p| json!({"pose": p, "heading_error_deg": map::units::bearing_gap(p.heading, c.truth_heading), "pitch_error_deg": p.pitch - c.truth_pitch})),
                "photo_only_fov": without.map(|p| json!({"pose": p, "heading_error_deg": map::units::bearing_gap(p.heading, c.truth_heading), "pitch_error_deg": p.pitch - c.truth_pitch, "hfov_error_deg": (p.fov_from == FovFrom::Photo).then(|| p.hfov - c.truth_hfov)})),
            }))
        })
        .collect();
    let get = |r: &Value, path: &str| r.pointer(path).and_then(Value::as_f64);
    let stats = |v: Vec<f64>| json!({"n": v.len(), "median": quantile(&v, 0.5), "p90": quantile(&v, crate::P90)});
    let abs_of = |path: &str, filt: &dyn Fn(&Value) -> bool| stats(rows.iter().filter(|r| filt(r)).filter_map(|r| get(r, path)).map(f64::abs).collect());
    let all = |_: &Value| true;
    let from = |src: &'static str| move |r: &Value| r.pointer("/with_metadata_fov/pose/heading_from").and_then(Value::as_str) == Some(src);
    let pitch_from = |src: &'static str| move |r: &Value| r.pointer("/with_metadata_fov/pose/pitch_from").and_then(Value::as_str) == Some(src);
    let bias: Vec<f64> = rows.iter().filter_map(|r| get(r, "/with_metadata_fov/pitch_error_deg")).collect();
    let fov_found = rows.iter().filter(|r| r.pointer("/photo_only_fov/hfov_error_deg").is_some_and(|x| !x.is_null())).count();
    let report = json!({
        "place": label, "service": svc.id, "seed": a.seed,
        "panoramas_in_square_stating_tilt": available, "drives": by_drive.len(), "sampled": picked.len(), "failed": failed, "posed_cases": rows.len(),
        "draws": {"heading_offset_deg": a.yaw_offset, "pitch_offset_deg": a.pitch_offset, "hfov_deg": [hr[0], hr[1]]},
        "with_metadata_fov": {
            "posed": rows.iter().filter(|r| !r["with_metadata_fov"].is_null()).count(),
            "heading_error_deg": abs_of("/with_metadata_fov/heading_error_deg", &all),
            "heading_error_deg_by_source": {
                "travel_and_road": abs_of("/with_metadata_fov/heading_error_deg", &from("travel_and_road")),
                "travel_and_lines": abs_of("/with_metadata_fov/heading_error_deg", &from("travel_and_lines")),
                "travel": abs_of("/with_metadata_fov/heading_error_deg", &from("travel")),
                "travel_note": "no road found: the camera is taken to look along the drive, so on these cut views its error is the drawn heading offset itself; how far real cameras look off their drive is not measured here",
            },
            "pitch_abs_error_deg": abs_of("/with_metadata_fov/pitch_error_deg", &all),
            "pitch_abs_error_deg_by_source": {
                "road_vanishing": abs_of("/with_metadata_fov/pitch_error_deg", &pitch_from("road_vanishing")),
                "road_end": abs_of("/with_metadata_fov/pitch_error_deg", &pitch_from("road_end")),
                "verticals": abs_of("/with_metadata_fov/pitch_error_deg", &pitch_from("verticals")),
            },
            "pitch_bias_deg_median": quantile(&bias, 0.5),
        },
        "photo_only_fov": {
            "fov_determined": fov_found,
            "hfov_abs_error_deg": abs_of("/photo_only_fov/hfov_error_deg", &all),
            "heading_error_deg": abs_of("/photo_only_fov/heading_error_deg", &all),
            "pitch_abs_error_deg": abs_of("/photo_only_fov/pitch_error_deg", &all),
        },
        "position_across_drive_m": stats(rows.iter().filter_map(|r| get(r, "/across_track_m")).collect()),
        "travel_vs_rig_azimuth_deg": stats(rows.iter().filter_map(|r| get(r, "/travel_vs_rig_deg")).collect()),
        "road_end_level_elevation_deg": {
            "n": rows.iter().filter(|r| get(r, "/road_end_level_elevation_deg").is_some()).count(),
            "median": quantile(&rows.iter().filter_map(|r| get(r, "/road_end_level_elevation_deg")).collect::<Vec<_>>(), 0.5),
        },
        "cases": rows,
        "seconds": t0.elapsed().as_secs_f64(),
    });
    std::fs::create_dir_all(out)?;
    std::fs::write(out.join("pose_accuracy.json"), serde_json::to_string_pretty(&report)?)?;
    Ok(report)
}

/// the development sites whose panoramas calibrate the pose (defs/photos.toml [accuracy])
pub fn calibration_sites() -> Result<Vec<String>> {
    Ok(map::defs::load::<Def>("photos")?.accuracy.calibration_sites)
}

/// one line of a pose accuracy report
pub fn summary(r: &Value) -> String {
    let f = |p: &str| r.pointer(p).and_then(Value::as_f64).map_or("-".to_string(), |x| format!("{x:.2}"));
    format!(
        "{}: {} cases ({} panoramas, {} drives): heading error median {} p90 {} deg; pitch error median {} p90 {} deg; field of view from the photo in {} cases, error median {} p90 {} deg; across-drive position median {} p90 {} m; road end in a level view {} deg ({:.0}s)",
        r["place"].as_str().unwrap_or(""), r["posed_cases"], r["panoramas_in_square_stating_tilt"], r["drives"],
        f("/with_metadata_fov/heading_error_deg/median"), f("/with_metadata_fov/heading_error_deg/p90"),
        f("/with_metadata_fov/pitch_abs_error_deg/median"), f("/with_metadata_fov/pitch_abs_error_deg/p90"),
        r["photo_only_fov"]["fov_determined"], f("/photo_only_fov/hfov_abs_error_deg/median"), f("/photo_only_fov/hfov_abs_error_deg/p90"),
        f("/position_across_drive_m/median"), f("/position_across_drive_m/p90"), f("/road_end_level_elevation_deg/median"),
        r["seconds"].as_f64().unwrap_or(0.0)
    )
}
