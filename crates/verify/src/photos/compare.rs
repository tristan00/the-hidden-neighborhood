//! What the map shows against what each photo shows, from the photo-only camera: a confusion
//! between map and photo groups, thin things within the measured heading error, the ground the
//! photos see projected onto a level plane under the camera (and, labelled as using the map's
//! terrain input, onto the map's terrain), the bases of standing things, per-column boundaries
//! within the measured pose error, and cameras that stand inside the map's geometry. Every share is
//! also given per pose source, per band of sun elevation and per month; no score is made of them.

use crate::view::{self, Cam, Scene, UNKNOWN};
use map::schema::Map;
use anyhow::Result;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use super::check::Posed;
use super::pose::{inside_rings, seg_dist, FovFrom};
use super::{quantile, Def, Service, GROUP_IDS};

/// boundaries compared per image column
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BoundaryDef {
    /// the sky group, and groups standing on the ground whose base is a boundary
    sky: String,
    base: Vec<String>,
    /// the top of the road (its far edge in each column)
    road: Vec<String>,
}

/// map label x photo label pixel counts
type Conf = Vec<Vec<u64>>;

fn add(c: &mut Conf, mv: &[u8], ph: &[u8], ignore: &[bool]) {
    for (&m, &p) in mv.iter().zip(ph) {
        if m == UNKNOWN || p == UNKNOWN || ignore[p as usize] {
            continue;
        }
        c[m as usize][p as usize] += 1;
    }
}

fn summary(c: &Conf, groups: &[String]) -> Value {
    let ng = groups.len();
    let mut out = serde_json::Map::new();
    for g in 0..ng {
        let (mp, ph, both) = ((0..ng).map(|j| c[g][j]).sum::<u64>(), (0..ng).map(|j| c[j][g]).sum::<u64>(), c[g][g]);
        if mp + ph == 0 {
            continue;
        }
        let shown_as: BTreeMap<String, u64> = (0..ng).filter(|&j| c[j][g] > 0).map(|j| (groups[j].clone(), c[j][g])).collect();
        out.insert(groups[g].clone(), json!({
            "photo_px": ph, "map_px": mp, "both": both,
            "share_of_photo_the_map_also_shows": if ph > 0 { both as f64 / ph as f64 } else { f64::NAN },
            "share_of_map_the_photo_also_shows": if mp > 0 { both as f64 / mp as f64 } else { f64::NAN },
            "where_the_photo_shows_it_the_map_has": shown_as,
        }));
    }
    Value::Object(out)
}

/// per column, the row (from the top) of a boundary, or None: the first non-sky row below sky at the
/// top (skyline), the lowest row of a standing group with ground under it (base), the topmost road row
fn boundary_rows(lab: &[u8], w: usize, h: usize, sky: u8, base: &[bool], ground: &[bool], road: &[bool]) -> [Vec<Option<usize>>; 3] {
    let mut out = [vec![None; w], vec![None; w], vec![None; w]];
    for u in 0..w {
        let at = |v: usize| lab[v * w + u];
        if at(0) == sky {
            out[0][u] = (1..h).find(|&v| at(v) != sky && at(v) != UNKNOWN);
        }
        out[1][u] = (1..h).rev().find(|&v| at(v) != UNKNOWN && at(v - 1) != UNKNOWN && ground[at(v) as usize] && base[at(v - 1) as usize]).map(|v| v - 1);
        out[2][u] = (0..h).find(|&v| at(v) != UNKNOWN && road[at(v) as usize]);
    }
    out
}

/// columns where `a` has the boundary, and of those, where `b` has it within `dc` columns and `dr` rows
fn matched(a: &[Option<usize>], b: &[Option<usize>], dc: usize, dr: usize) -> (u64, u64) {
    let (mut n, mut hit) = (0, 0);
    for (u, ra) in a.iter().enumerate() {
        let Some(ra) = ra else { continue };
        n += 1;
        let lo = u.saturating_sub(dc);
        let hi = (u + dc + 1).min(b.len());
        hit += b[lo..hi].iter().any(|rb| rb.is_some_and(|rb| rb.abs_diff(*ra) <= dr)) as u64;
    }
    (n, hit)
}

/// where a camera stands inside the map's geometry: inside a building, nearer a wall than the
/// renderer's near plane, inside a barrier's width or a tree's crown (reported, never moved)
fn inside(map: &Map, d: &Def, eye: [f64; 3], ground: f64, near: f64) -> Vec<&'static str> {
    let q = [eye[0], eye[1]];
    let mut why = vec![];
    if map.buildings.iter().any(|b| inside_rings(&b.rings, q)) {
        why.push("inside a building");
    } else if map.buildings.iter().any(|b| b.rings.iter().any(|r| r.iter().zip(r.iter().cycle().skip(1)).any(|(a, c)| seg_dist(q, *a, *c) < near))) {
        why.push("nearer a wall than the near plane");
    }
    if map.barriers.iter().any(|br| {
        let half = d.scene.barrier_width.get(&br.kind).copied().unwrap_or(d.scene.cell) / 2.0;
        eye[2] - ground <= br.height && br.line.windows(2).any(|s| seg_dist(q, s[0], s[1]) < half.max(near))
    }) {
        why.push("inside a barrier");
    }
    if map.trees.iter().any(|t| (t.p[0] - q[0]).hypot(t.p[1] - q[1]) < t.crown / 2.0 && eye[2] - ground >= t.crown_base && eye[2] - ground <= t.height) {
        why.push("inside a tree crown");
    }
    why
}

/// a band label for a value against sorted edges
fn band(v: f64, edges: &[f64]) -> String {
    match edges.iter().position(|&e| v < e) {
        Some(0) => format!("below {}", edges[0]),
        Some(i) => format!("{} to {}", edges[i - 1], edges[i]),
        None => format!("{} and above", edges.last().copied().unwrap_or(f64::NAN)),
    }
}

#[derive(Deserialize)]
struct RenderCamera {
    near: f64,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compare(d: &Def, svc: &Service, map: &Map, scene: &Scene, groups: &[String], class_group: &[u8], names: &[String], posed: &[Posed], out: &Path) -> Result<Value> {
    let ng = groups.len();
    let half = map.meta.half_size;
    let [ow, oh] = d.out_size;
    let gi = |g: &str| groups.iter().position(|x| x == g);
    let mut ignore = vec![false; GROUP_IDS];
    for g in ["ignore", "photo only"] {
        if let Some(i) = gi(g) {
            ignore[i] = true;
        }
    }
    let set = |names: &[String]| -> Vec<bool> { (0..GROUP_IDS).map(|g| g < ng && names.contains(&groups[g])).collect() };
    let ground_g = set(&d.ground.groups);
    let stand_g: Vec<bool> = (0..GROUP_IDS).map(|g| g < ng && d.ground.standing.iter().any(|(x, _)| x == &groups[g])).collect();
    let base_g = set(&d.boundary.base);
    let road_g = set(&d.boundary.road);
    let sky = gi(&d.boundary.sky).map_or(UNKNOWN, |i| i as u8);
    let near = map::defs::load::<RenderCamera>("render/camera")?.near;
    let colour = |g: u8| -> [u8; 3] { if g == UNKNOWN { [0, 0, 0] } else { *d.colour.get(&groups[g as usize]).unwrap_or(&d.unknown_colour) } };
    let new_conf = || vec![vec![0u64; ng]; ng];
    // the confusion at the camera's field of view (at the range's lower end where it is not
    // known) and at the upper end (the same where it is known)
    let (mut conf, mut conf_hi) = (new_conf(), new_conf());
    let mut by: BTreeMap<String, Conf> = BTreeMap::new();
    let mut photo_only = vec![0u64; names.len()];
    let mut thin: BTreeMap<String, [u64; 4]> = BTreeMap::new();
    // per boundary, at the median and the 90th percentile pose error
    let mut bound = [[[0u64; 4]; 3]; 2];
    // ground cells: (photo label counts, map label counts), on the plane and on the map's terrain
    let mut seen: [BTreeMap<(i64, i64), (Vec<u32>, Vec<u32>)>; 2] = [BTreeMap::new(), BTreeMap::new()];
    let mut bases: BTreeMap<u8, BTreeMap<(i64, i64), (u32, f64)>> = BTreeMap::new();
    let mut per_photo = vec![];
    let mut inside_list = vec![];
    let cell = |q: [f64; 2], c: f64| (((q[0] + half) / c) as i64, ((q[1] + half) / c) as i64);
    for s in posed {
        let ground_z = scene.ground_at(s.xy);
        let eye = [s.xy[0], s.xy[1], ground_z + svc.camera_height];
        let cam = |hf: f64| Cam { eye, yaw: s.pose.heading.to_radians(), pitch: s.pose.pitch.to_radians(), hfov: hf.to_radians() };
        let c = cam(s.pose.hfov);
        let mv = view::render(scene, &c, ow, oh);
        add(&mut conf, &mv, &s.full, &ignore);
        let mv_hi = if s.pose.fov_from == FovFrom::Unknown { view::render(scene, &cam(s.pose.hfov_hi), ow, oh) } else { mv.clone() };
        add(&mut conf_hi, &mv_hi, &s.full, &ignore);
        let sun = map::sun::elevation(&s.p.time, s.p.lat, s.p.lon);
        // the month of "YYYY-MM-DD ..." (the services' time stamps)
        let month = s.p.time.split(['-', ' ', 'T']).nth(1).unwrap_or("unknown").to_string();
        for key in [format!("pose heading from {:?}", s.pose.heading_from), format!("pose pitch from {:?}", s.pose.pitch_from), format!("field of view from {:?}", s.pose.fov_from), format!("sun elevation {}", band(sun.unwrap_or(f64::NAN), &d.sun_bands)), format!("month {month}")] {
            add(by.entry(key).or_insert_with(new_conf), &mv, &s.full, &ignore);
        }
        let why = inside(map, d, eye, ground_z, near);
        if !why.is_empty() {
            inside_list.push(json!({"id": s.p.id, "x": eye[0], "y": eye[1], "why": why}));
        }
        // the ground: each pixel both sides call ground, placed on the plan
        for (i, (&m, &p)) in mv.iter().zip(&s.full).enumerate() {
            if m == UNKNOWN || p == UNKNOWN || !ground_g[m as usize] || !ground_g[p as usize] {
                continue;
            }
            let (az, el) = view::ray(&c, ow, oh, (i % ow) as f64 + 0.5, (i / ow) as f64 + 0.5);
            let plane = (el < 0.0).then(|| { let r = svc.camera_height / -el.tan(); [eye[0] + az.sin() * r, eye[1] + az.cos() * r] });
            for (k, q) in [plane, scene.ground_hit(eye, az, el)].into_iter().enumerate() {
                let Some(q) = q else { continue };
                if (q[0] - eye[0]).hypot(q[1] - eye[1]) > d.ground.reach {
                    continue;
                }
                let e = seen[k].entry(cell(q, d.ground.cell)).or_insert_with(|| (vec![0u32; ng], vec![0u32; ng]));
                e.0[p as usize] += 1;
                e.1[m as usize] += 1;
            }
        }
        // where standing things meet the ground in the photo, placed on the level plane
        for u in 0..ow {
            for v in (1..oh).rev() {
                let (below, here) = (s.full[v * ow + u], s.full[(v - 1) * ow + u]);
                if below == UNKNOWN || here == UNKNOWN || !ground_g[below as usize] || !stand_g[here as usize] {
                    continue;
                }
                let (az, el) = view::ray(&c, ow, oh, u as f64 + 0.5, v as f64);
                if el >= 0.0 {
                    continue;
                }
                let dist = svc.camera_height / -el.tan();
                if dist > d.ground.base_reach {
                    continue;
                }
                let q = [eye[0] + az.sin() * dist, eye[1] + az.cos() * dist];
                let e = bases.entry(here).or_default().entry(cell(q, d.ground.cell)).or_insert((0, 0.0));
                e.0 += 1;
                e.1 = e.1.max(dist);
            }
        }
        // tolerances in pixels from the measured pose errors
        let px_deg = ow as f64 / s.pose.hfov;
        let (dc, dr) = ((d.measured.yaw_p90_deg * px_deg).ceil() as usize, (d.measured.pitch_p90_deg * px_deg).ceil() as usize);
        // thin things: found when the other side shows the group within the heading error on the row
        for tg in &d.thin {
            let Some(g) = gi(tg) else { continue };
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
                    let (a, b) = (u.saturating_sub(dc), (u + dc + 1).min(ow));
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
        // per-column boundaries within the pose error
        let bp = boundary_rows(&s.full, ow, oh, sky, &base_g, &ground_g, &road_g);
        let bm = boundary_rows(&mv, ow, oh, sky, &base_g, &ground_g, &road_g);
        let med = ((d.measured.yaw_median_deg * px_deg).ceil() as usize, (d.measured.pitch_median_deg * px_deg).ceil() as usize);
        for (t, (dc, dr)) in [med, (dc, dr)].into_iter().enumerate() {
            for k in 0..3 {
                let (n, h) = matched(&bp[k], &bm[k], dc, dr);
                let (n2, h2) = matched(&bm[k], &bp[k], dc, dr);
                bound[t][k][0] += n;
                bound[t][k][1] += h;
                bound[t][k][2] += n2;
                bound[t][k][3] += h2;
            }
        }
        if let Ok(seg) = std::fs::read(&s.seg) {
            for &c in &seg {
                if (c as usize) < names.len() && groups[class_group[c as usize] as usize] == "photo only" {
                    photo_only[c as usize] += 1;
                }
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
        per_photo.push(json!({"id": s.p.id, "drive": s.p.seq, "time": s.p.time, "x": eye[0], "y": eye[1], "pose": s.pose, "sun_elevation_deg": sun, "across_track_m": s.across, "inside": why, "img": s.img}));
    }
    // the ground as the photos saw it, drawn over the plan where it differs from the map (plane)
    let base = out.join("ground_base.png");
    crate::plan::render(map, &base, None, Some(d.ground.px_per_m))?;
    let mut plan = image::open(&base)?.to_rgb8();
    std::fs::remove_file(&base)?;
    for px in plan.pixels_mut() {
        for c in px.0.iter_mut() {
            *c = (*c as f64 * d.ground.dim) as u8;
        }
    }
    let k = d.ground.px_per_m;
    let put = |plan: &mut image::RgbImage, i: i64, j: i64, ring: bool, c: [u8; 3]| {
        let (x0, y0) = ((i as f64 * d.ground.cell * k) as i64, ((2.0 * half - (j + 1) as f64 * d.ground.cell) * k) as i64);
        let sz = (d.ground.cell * k).ceil() as i64;
        for dy in -1..=sz {
            for dx in -1..=sz {
                let edge = dx == -1 || dy == -1 || dx == sz || dy == sz;
                if ring && !edge {
                    continue;
                }
                let (x, y) = (x0 + dx, y0 + dy);
                if x >= 0 && y >= 0 && (x as u32) < plan.width() && (y as u32) < plan.height() {
                    plan.put_pixel(x as u32, y as u32, image::Rgb(c));
                }
            }
        }
    };
    let mut differ: [BTreeMap<String, BTreeMap<String, u64>>; 2] = [BTreeMap::new(), BTreeMap::new()];
    let mut differ_cells = vec![];
    for (v, s) in seen.iter().enumerate() {
        for ((i, j), (ph, mp)) in s {
            let n: u32 = ph.iter().sum();
            if (n as usize) < d.ground.min_obs {
                continue;
            }
            let (pg, pn) = ph.iter().enumerate().max_by_key(|x| x.1).unwrap_or((0, &0));
            let (mg, _) = mp.iter().enumerate().max_by_key(|x| x.1).unwrap_or((0, &0));
            if pg == mg || (*pn as f64) < d.ground.majority * n as f64 {
                continue;
            }
            *differ[v].entry(groups[mg].clone()).or_default().entry(groups[pg].clone()).or_default() += 1;
            if v == 0 {
                differ_cells.push(json!([(*i as f64 + 0.5) * d.ground.cell - half, (*j as f64 + 0.5) * d.ground.cell - half, groups[mg], groups[pg]]));
                put(&mut plan, *i, *j, false, colour(pg as u8));
            }
        }
    }
    // bases seen in the photos against the map's things of the same group; a base placed from far
    // away is placed loosely: a pitch error moves it by about pitch error * distance^2 / camera height
    let mut base_report = serde_json::Map::new();
    for (g, cells) in &bases {
        let gname = groups[*g as usize].clone();
        let tol = d.ground.standing.iter().find(|(x, _)| *x == gname).map(|x| x.1).unwrap_or(0.0) + d.measured.position_p90_m;
        let lines: Vec<Vec<[f64; 2]>> = match gname.as_str() {
            n if n == d.scene.building => map.buildings.iter().flat_map(|b| b.rings.clone()).collect(),
            _ => map.barriers.iter().filter(|b| crate::view::barrier_group(&d.scene, b) == Some(gname.as_str())).map(|b| b.line.clone()).collect(),
        };
        let (mut n, mut hit) = (0usize, 0usize);
        let mut listed = vec![];
        for ((i, j), (cnt, dist)) in cells {
            if *cnt < d.ground.min_base_px {
                continue;
            }
            let q = [(*i as f64 + 0.5) * d.ground.cell - half, (*j as f64 + 0.5) * d.ground.cell - half];
            let t = tol + d.measured.pitch_p90_deg.to_radians() * dist * dist / svc.camera_height;
            let ok = lines.iter().any(|l| l.windows(2).any(|sg| seg_dist(q, sg[0], sg[1]) <= t));
            n += 1;
            hit += ok as usize;
            listed.push(json!([q[0], q[1], *dist, ok]));
            // drawn as a ring when the map has it, a filled square when it does not
            put(&mut plan, *i, *j, ok, colour(*g));
        }
        base_report.insert(gname, json!({"cells_seen": n, "with_the_map_within_m": tol, "share_the_map_has": if n > 0 { hit as f64 / n as f64 } else { f64::NAN }, "cells_x_y_dist_has": listed}));
    }
    plan.save(out.join("ground_seen.png"))?;
    let thin_report: serde_json::Map<String, Value> = thin
        .iter()
        .map(|(g, st)| (g.clone(), json!({"within_deg": d.measured.yaw_p90_deg, "photo_px": st[0], "share_of_photo_the_map_shows_nearby": st[1] as f64 / st[0].max(1) as f64, "map_px": st[2], "share_of_map_the_photo_shows_nearby": st[3] as f64 / st[2].max(1) as f64})))
        .collect();
    let bnames = ["skyline", "building and barrier bases", "road top"];
    let bound_report: serde_json::Map<String, Value> = (0..3)
        .map(|k| {
            let at = |t: usize| { let b = bound[t][k]; json!({"photo_columns": b[0], "share_the_map_has": b[1] as f64 / b[0].max(1) as f64, "map_columns": b[2], "share_the_photo_has": b[3] as f64 / b[2].max(1) as f64}) };
            (bnames[k].to_string(), json!({"within_the_median_pose_error": at(0), "within_the_p90_pose_error": at(1)}))
        })
        .collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for s in posed {
        for k in [format!("heading from {:?}", s.pose.heading_from), format!("pitch from {:?}", s.pose.pitch_from), format!("field of view from {:?}", s.pose.fov_from)] {
            *counts.entry(k).or_default() += 1;
        }
    }
    let across: Vec<f64> = posed.iter().filter_map(|s| s.across).collect();
    let only: BTreeMap<String, u64> = photo_only.iter().enumerate().filter(|(_, n)| **n > 0).map(|(i, n)| (names[i].clone(), *n)).collect();
    let by_report: serde_json::Map<String, Value> = by.iter().map(|(k, c)| (k.clone(), summary(c, groups))).collect();
    Ok(json!({
        "pose": "from the photo alone (TASKS D9): position from the drive, heading from travel and the road's vanishing direction, pitch from the road's far end or vertical edges, field of view from metadata or the photo; nothing fitted to the map",
        "pose_sources": counts,
        "position_across_drive_m": {"photos": across.len(), "median": quantile(&across, 0.5), "p90": quantile(&across, crate::P90)},
        "tolerances_from_measured_pose_error": {"yaw_median_deg": d.measured.yaw_median_deg, "pitch_median_deg": d.measured.pitch_median_deg, "yaw_p90_deg": d.measured.yaw_p90_deg, "pitch_p90_deg": d.measured.pitch_p90_deg, "position_p90_m": d.measured.position_p90_m},
        "compared": posed.len(),
        "groups": summary(&conf, groups),
        "groups_at_the_upper_field_of_view_where_unknown": summary(&conf_hi, groups),
        "groups_by": by_report,
        "boundaries": bound_report,
        "thin_groups": thin_report,
        "cameras_inside_map_geometry": {"count": inside_list.len(), "photos": inside_list, "near_plane_m": near},
        "photo_classes_the_map_has_no_counterpart_for_px": only,
        "ground_cells_where_photos_differ_from_the_map": differ[0],
        "ground_cells_where_photos_differ_from_the_map_on_the_maps_terrain_input": differ[1],
        "differing_cells_x_y_map_photo": differ_cells, "ground_cell_m": d.ground.cell,
        "standing_things_seen_at_their_base": base_report,
        "photos": per_photo,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries_match_within_tolerance() {
        let a = vec![Some(10), None, Some(12), Some(30)];
        let b = vec![Some(11), Some(12), None, None];
        // columns 0 and 2 find b within one column and two rows; column 3 has nothing near
        assert_eq!(matched(&a, &b, 1, 2), (3, 2));
        assert_eq!(matched(&a, &b, 0, 0), (3, 0));
    }

    #[test]
    fn bands_name_their_edges() {
        let e = [-6.0, 0.0, 6.0];
        assert_eq!(band(-10.0, &e), "below -6");
        assert_eq!(band(3.0, &e), "0 to 6");
        assert_eq!(band(40.0, &e), "6 and above");
    }
}
