//! One service's check: its photos inside the map square, chosen on the photo's own grounds,
//! posed from the photo alone, segmented, and compared with the map ray cast from each camera.

use crate::view::{Scene, UNKNOWN};
use map::claims::matches;
use map::schema::Map;
use sources::net;
use map::proj::Proj;
use anyhow::{bail, Result};
use rayon::prelude::*;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use super::{quantile, Def, Photo, Service, GROUP_IDS};
use super::fetch::{crop_pano, list, list_panoramax};
use super::pose::{across_track, inside_rings, seg_dist, travel_axis, Cues, Pose};
use super::score::{resize, segment};

/// a photo with its camera from the photo alone, ready to compare
pub(super) struct Posed {
    pub p: Photo,
    pub xy: [f64; 2],
    pub pose: Pose,
    /// photo groups and pixels at the output size
    pub full: Vec<u8>,
    pub rgb: image::RgbImage,
    pub seg: PathBuf,
    pub img: PathBuf,
    /// the photo's position across its drive's local axis (m), where the drive runs straight there
    pub across: Option<f64>,
}

/// photos of a service inside the square, before images: (photo, plan position, travel, across)
pub(super) struct Chosen {
    pub photos: Vec<(Photo, [f64; 2], Option<f64>, Option<f64>)>,
    pub funnel: serde_json::Map<String, Value>,
    pub stated_off: Vec<f64>,
}

/// every photo inside the square that the photo's own data let in: daylight (sun elevation at its
/// time and place), a readable time, off bridge decks the map gives no height for, `spacing` apart
/// along its drive; then an even stride down to the service's cap (no photo is chosen by content)
pub(super) fn choose(d: &Def, svc: &Service, map: &Map, drives: &BTreeMap<String, Vec<Photo>>) -> Chosen {
    let proj = Proj::new(map.meta.lat, map.meta.lon);
    let half = map.meta.half_size;
    let mut chosen = vec![];
    let (mut night, mut no_time, mut on_bridge, mut outside, mut no_url) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let mut stated_off: Vec<f64> = vec![];
    let mut constant_heading_drives = 0usize;
    for ps in drives.values() {
        // a drive that gives every photo the same heading (KartaView writes 0 where the phone gave none) states none
        let constant = ps.len() > 1 && ps.iter().all(|p| p.heading == ps[0].heading);
        constant_heading_drives += constant as usize;
        let mut last: Option<[f64; 2]> = None;
        let pos: Vec<[f64; 2]> = ps.iter().map(|p| { let c = proj.fwd(p.lat, p.lon); [c.x, c.y] }).collect();
        for (i, p) in ps.iter().enumerate() {
            let q = pos[i];
            if q[0].abs() > half || q[1].abs() > half {
                outside += 1;
                continue;
            }
            if p.url.is_empty() {
                no_url += 1;
                continue;
            }
            let travel = travel_axis(&pos, i, &d.track);
            let mut p = p.clone();
            if constant {
                p.heading = None;
            }
            if let (Some(t), Some(h)) = (travel, p.heading) {
                stated_off.push(map::units::bearing_gap(h, t));
            }
            // a photo taken on a bridge deck looks from the deck, whose height the map does not give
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
            chosen.push((p, q, travel, across_track(&pos, i, &d.track)));
            last = Some(q);
        }
    }
    let at_spacing = chosen.len();
    let cap = svc.max_photos.unwrap_or(d.max_photos);
    if chosen.len() > cap {
        let stride = chosen.len() as f64 / cap as f64;
        chosen = (0..cap).map(|i| chosen[(i as f64 * stride) as usize].clone()).collect();
    }
    let funnel = json!({
        "drives_listed": drives.len(), "photos_listed": drives.values().map(Vec::len).sum::<usize>(),
        "outside_the_square": outside, "without_an_image": no_url, "on_a_bridge_deck_the_map_gives_no_height_for": on_bridge,
        "night_by_sun_elevation": night, "without_a_readable_time": no_time, "min_sun_elev_deg": d.min_sun_elev_deg,
        "drives_stating_one_heading_for_all_photos": constant_heading_drives,
        "at_spacing": at_spacing, "kept_by_even_stride": chosen.len(),
    });
    Chosen { photos: chosen, funnel: funnel.as_object().cloned().unwrap_or_default(), stated_off }
}

/// fetch the chosen photos' images (cached) and cut panoramas level along the drive; returns the
/// image path per photo, or why it has none (empty: deferred to the next run by the fetch budget)
pub(super) fn fetch(d: &Def, svc: &Service, cache: &Path, chosen: &[(Photo, [f64; 2], Option<f64>, Option<f64>)]) -> Result<Vec<std::result::Result<PathBuf, String>>> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs_f64(d.fetch_budget_s);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(net::def().per_host).build()?;
    Ok(pool.install(|| {
        chosen
            .par_iter()
            .map(|(p, _, travel, _)| {
                let path = cache.join("img").join(format!("{}.jpg", p.id));
                if !path.exists() && std::time::Instant::now() > deadline {
                    return Err(String::new());
                }
                let got = net::cached_bytes(&path, || net::get(&p.url)).map(|_| path.clone()).map_err(|e| format!("{}: {:#}", p.id, e))?;
                match (&svc.crop, p.fov >= d.pano_min_fov) {
                    (Some(c), true) => {
                        // along the stated heading, else along the drive, with the stated tilt
                        // undone (none stated: the view is as tilted as the rig, and the pose reads
                        // its pitch from the photo); the pose then reads the road in the view
                        let look = p.heading.or(*travel).unwrap_or(p.azimuth.unwrap_or(0.0));
                        let out = cache.join("img").join(format!("{}_crop_{}.jpg", p.id, net::hash8(&format!("{} {:?} {} {:?}", c.hfov, c.size, look, p.tilt))));
                        if !out.exists() {
                            let pano = image::open(&got).map_err(|e| format!("{}: {e}", p.id))?.to_rgb8();
                            let yaw = look - p.azimuth.unwrap_or(0.0);
                            crop_pano(&pano, yaw, p.tilt.unwrap_or_default(), 0.0, c.hfov, c.size[0], c.size[1]).save(&out).map_err(|e| format!("{}: {e}", p.id))?;
                        }
                        Ok(out)
                    }
                    (None, true) => Err(format!("{}: a panorama and the service gives no crop", p.id)),
                    _ => Ok(got),
                }
            })
            .collect()
    }))
}

/// photo class id -> group id, adding photo groups after the map's
pub(super) fn class_groups(d: &Def, names: &[String], groups: &mut Vec<String>) -> Vec<u8> {
    names
        .iter()
        .map(|n| {
            let g = d.photo.iter().find(|(pat, _)| matches(Some(n), pat)).map(|(_, g)| g.as_str()).unwrap_or("photo only");
            (match groups.iter().position(|x| x == g) {
                Some(i) => i,
                None => {
                    groups.push(g.into());
                    groups.len() - 1
                }
            }) as u8
        })
        .collect()
}

/// the photo-only pose of one photo from its image, its labels (group ids) and its drive
pub(super) fn pose_of(d: &Def, svc: &Service, p: &Photo, travel: Option<f64>, rgb: &image::RgbImage, g: &[u8], road_g: &[bool]) -> Option<Pose> {
    let (w, h) = (rgb.width() as usize, rgb.height() as usize);
    let ew = d.pose.edge_width as usize;
    let eh = (h * ew / w).max(1);
    let small = resize(g, w, h, ew, eh);
    let road: Vec<bool> = small.iter().map(|&x| x != UNKNOWN && road_g[x as usize]).collect();
    let grey = image::imageops::grayscale(&image::imageops::resize(rgb, ew as u32, eh as u32, image::imageops::FilterType::Triangle));
    let pano = p.fov >= d.pano_min_fov;
    let meta_hfov = match (&svc.crop, pano) {
        (Some(c), true) => Some(c.hfov),
        _ => (p.fov > 0.0 && !pano).then_some(p.fov),
    };
    let cues = Cues { stated: p.heading, travel, meta_hfov, level: pano && svc.crop.is_some() && p.tilt.is_some(), road: &road, grey: &grey, w: ew, h: eh };
    super::pose::pose(&cues, &d.pose)
}

pub(super) fn run_service(map_dir: &Path, d: &Def, svc: &Service, map: &Map) -> Result<Option<String>> {
    let t0 = std::time::Instant::now();
    let cache = net::cache_root().join("photos").join(&svc.id);
    std::fs::create_dir_all(cache.join("img"))?;
    let m = &map.meta;
    let drives = match svc.kind.as_str() {
        "kartaview" => list(svc, map, &cache)?,
        "panoramax" => list_panoramax(svc, m.lat, m.lon, m.half_size, &cache)?,
        "commons" => super::commons::list(svc, map, &cache)?,
        k => bail!("{}: kind must be kartaview, panoramax or commons, not {k}", svc.id),
    };
    // no photo from a day the builder read street photos on (the ledger's
    // barrier_photos days; sources/street_photos.json keeps the builder's out of this square)
    let builder_days: std::collections::BTreeSet<String> = std::fs::read(map_dir.join("ledger.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|l| l["output"]["barrier_photos"]["days"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())).unwrap_or_default();
    let day = |p: &Photo| p.time.chars().take_while(|c| *c != 'T').collect::<String>();
    let before: usize = drives.values().map(Vec::len).sum();
    let drives: BTreeMap<String, Vec<Photo>> = drives.into_iter().map(|(k, v)| (k, v.into_iter().filter(|p| !builder_days.contains(&day(p))).collect::<Vec<_>>())).filter(|(_, v)| !v.is_empty()).collect();
    let on_builder_days = before - drives.values().map(Vec::len).sum::<usize>();
    let mut ch = choose(d, svc, map, &drives);
    ch.funnel.insert("dropped_on_builder_photo_days".into(), json!(on_builder_days));
    let out = map_dir.join("photos").join(&svc.id);
    std::fs::create_dir_all(&out)?;
    // nothing to compare: the report says why, so the place's report can tell it from a dropped check
    let none = |why: &str, funnel: &serde_json::Map<String, Value>| -> Result<Option<String>> {
        std::fs::write(out.join("report.json"), serde_json::to_string_pretty(&json!({"service": svc.id, "compared": 0, "reason": why, "funnel": funnel}))?)?;
        Ok(None)
    };
    if ch.photos.is_empty() {
        return none("no daylight photos inside the square", &ch.funnel);
    }
    let got = fetch(d, svc, &cache, &ch.photos)?;
    let deferred = got.iter().filter(|g| g.as_ref().is_err_and(|e| e.is_empty())).count();
    let not_served: Vec<String> = got.iter().filter_map(|g| g.as_ref().err().filter(|e| !e.is_empty()).cloned()).collect();
    let mut kept = vec![];
    let mut quality_out: BTreeMap<String, usize> = BTreeMap::new();
    for (c, g) in ch.photos.into_iter().zip(got) {
        let Ok(path) = g else { continue };
        match super::quality::gate(&d.quality, &path) {
            Ok(()) => kept.push((c, path)),
            Err(why) => *quality_out.entry(why).or_default() += 1,
        }
    }
    if kept.is_empty() {
        if deferred > 0 && not_served.is_empty() {
            return none("every image is still to be fetched: run again", &ch.funnel);
        }
        return none(&format!("none of the photos inside this map square was served and readable: {}", not_served.join("; ")), &ch.funnel);
    }
    let seg_dir = cache.join(format!("seg_{}", net::hash8(&d.model.params.to_string())));
    std::fs::create_dir_all(&seg_dir)?;
    let pairs: Vec<(PathBuf, PathBuf)> = kept.iter().map(|((p, ..), i)| (i.clone(), seg_dir.join(format!("{}.seg", i.file_stem().and_then(|x| x.to_str()).unwrap_or(&p.id))))).collect();
    let names = segment(d, &pairs, &seg_dir)?;
    let mut groups: Vec<String> = vec![];
    let scene = Scene::new(map, &d.scene, &mut groups)?;
    let class_group = class_groups(d, &names, &mut groups);
    let road_g: Vec<bool> = (0..GROUP_IDS).map(|g| g < groups.len() && d.pose.road_groups.contains(&groups[g])).collect();
    let [ow, oh] = d.out_size;
    let posed: Vec<std::result::Result<Posed, &'static str>> = kept
        .par_iter()
        .zip(&pairs)
        .map(|(((p, xy, travel, across), img), (_, seg))| {
            let rgb = image::open(img).map_err(|_| "unreadable")?.to_rgb8();
            let (w, h) = (rgb.width() as usize, rgb.height() as usize);
            let raw = std::fs::read(seg).map_err(|_| "no segmentation")?;
            if raw.len() != w * h {
                return Err("segmentation does not match the photo's size");
            }
            let g: Vec<u8> = raw.iter().map(|&c| *class_group.get(c as usize).unwrap_or(&UNKNOWN)).collect();
            let pose = pose_of(d, svc, p, *travel, &rgb, &g, &road_g).ok_or("no heading from the photo or its drive")?;
            Ok(Posed {
                p: p.clone(),
                xy: *xy,
                pose,
                full: resize(&g, w, h, ow, oh),
                rgb: image::imageops::resize(&rgb, ow as u32, oh as u32, image::imageops::FilterType::Triangle),
                seg: seg.clone(),
                img: img.clone(),
                across: *across,
            })
        })
        .collect();
    let mut no_pose: BTreeMap<&str, usize> = BTreeMap::new();
    let posed: Vec<Posed> = posed.into_iter().filter_map(|r| r.map_err(|e| *no_pose.entry(e).or_default() += 1).ok()).collect();
    let mut funnel = ch.funnel;
    funnel.insert("served".into(), json!(kept.len() + quality_out.values().sum::<usize>()));
    funnel.insert("deferred_to_next_run".into(), json!(deferred));
    funnel.insert("not_served".into(), json!(not_served));
    funnel.insert("left_out_by_photo_quality".into(), json!(quality_out));
    funnel.insert("without_a_photo_only_pose".into(), json!(no_pose));
    funnel.insert("posed".into(), json!(posed.len()));
    let mut report = super::compare::compare(d, svc, map, &scene, &groups, &class_group, &names, &posed, &out)?;
    // facades read in the photos beside the map's (photos/facade.rs); a failed reader is a reason
    report["facade"] = super::facade::run(d, svc, map, &scene, &groups, &posed, &out).unwrap_or_else(|e| json!({"read": 0, "reason": format!("{e:#}")}));
    let stated = json!({
        "photos": ch.stated_off.len(), "median": quantile(&ch.stated_off, 0.5), "p90": quantile(&ch.stated_off, crate::P90),
        "within_heading_agree": ch.stated_off.iter().filter(|o| **o <= d.pose.heading_agree).count(),
    });
    if let Value::Object(r) = &mut report {
        r.insert("service".into(), json!(svc.id));
        r.insert("attribution".into(), json!(svc.attribution));
        r.insert("funnel".into(), Value::Object(funnel));
        r.insert("stated_heading_vs_travel_deg".into(), stated);
        r.insert("seconds".into(), json!(t0.elapsed().as_secs_f64()));
    }
    std::fs::write(out.join("report.json"), serde_json::to_string_pretty(&report)?)?;
    Ok(Some(format!("{}: {} posed from the photo alone, {} compared in {:.1}s -> {}", svc.id, posed.len(), report["compared"], t0.elapsed().as_secs_f64(), out.display())))
}
