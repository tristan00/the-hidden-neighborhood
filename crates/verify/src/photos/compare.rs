use map::schema::Map;
use anyhow::Result;
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use super::check::Posed;
use super::pose::{inside_rings, seg_dist, FovFrom};
use super::scene3d::{Scene3D, ORIGIN_FILLED, ORIGIN_OBSERVED, ORIGIN_SKY};
use super::{quantile, Def, Service, GROUP_IDS, UNKNOWN};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BoundaryDef {
    sky: String,
    base: Vec<String>,
    road: Vec<String>,
}

type Conf = Vec<Vec<u64>>;

fn add(c: &mut Conf, mv: &[u8], ph: &[u8], ignore: &[bool]) {
    for (&m, &p) in mv.iter().zip(ph) {
        if m == UNKNOWN || p == UNKNOWN || ignore[p as usize] {
            continue;
        }
        c[m as usize][p as usize] += 1;
    }
}

fn add_origin(c: &mut Conf, mv: &[u8], ph: &[u8], org: &[u8], target: u8, ignore: &[bool]) {
    for ((&m, &p), &o) in mv.iter().zip(ph).zip(org) {
        if o != target || m == UNKNOWN || p == UNKNOWN || ignore[p as usize] {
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
        out.insert(
            groups[g].clone(),
            json!({
                "photo_px": ph,
                "map_px": mp,
                "both": both,
                "share_of_photo_the_map_also_shows": if ph > 0 { both as f64 / ph as f64 } else { f64::NAN },
                "share_of_map_the_photo_also_shows": if mp > 0 { both as f64 / mp as f64 } else { f64::NAN },
                "where_the_photo_shows_it_the_map_has": shown_as,
            }),
        );
    }
    Value::Object(out)
}

fn totals(c: &Conf) -> (u64, u64) {
    let mut total = 0u64;
    let mut matched = 0u64;
    for (i, row) in c.iter().enumerate() {
        for (j, &v) in row.iter().enumerate() {
            total += v;
            if i == j {
                matched += v;
            }
        }
    }
    (total, matched)
}

fn boundary_rows(lab: &[u8], w: usize, h: usize, sky: u8, base: &[bool], ground: &[bool], road: &[bool]) -> [Vec<Option<usize>>; 3] {
    let mut out = [vec![None; w], vec![None; w], vec![None; w]];
    for u in 0..w {
        let at = |v: usize| lab[v * w + u];
        if sky != UNKNOWN && at(0) == sky {
            out[0][u] = (1..h).find(|&v| at(v) != sky && at(v) != UNKNOWN);
        }
        out[1][u] = (1..h)
            .rev()
            .find(|&v| at(v) != UNKNOWN && at(v - 1) != UNKNOWN && ground[at(v) as usize] && base[at(v - 1) as usize])
            .map(|v| v - 1);
        out[2][u] = (0..h).find(|&v| at(v) != UNKNOWN && road[at(v) as usize]);
    }
    out
}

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

fn ray(yaw: f64, pitch: f64, hfov: f64, w: usize, h: usize, u: f64, v: f64) -> (f64, f64) {
    let f = (w as f64 / 2.0) / (hfov / 2.0).tan();
    let dx = u - w as f64 / 2.0;
    let dy = h as f64 / 2.0 - v;
    let x = f * pitch.cos() - dy * pitch.sin();
    let z = f * pitch.sin() + dy * pitch.cos();
    let az = yaw + dx.atan2(x);
    let el = z.atan2(x.hypot(dx));
    (az, el)
}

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
pub(super) fn compare(
    d: &Def,
    svc: &Service,
    map: &Map,
    scene: &Scene3D,
    groups: &[String],
    class_group: &[u8],
    names: &[String],
    posed: &[Posed],
    out: &Path,
) -> Result<Value> {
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
    let set = |list: &[String]| -> Vec<bool> { (0..GROUP_IDS).map(|g| g < ng && list.contains(&groups[g])).collect() };
    let ground_g = set(&d.ground.groups);
    let stand_g: Vec<bool> = (0..GROUP_IDS).map(|g| g < ng && d.ground.standing.iter().any(|(x, _)| x == &groups[g])).collect();
    let base_g = set(&d.boundary.base);
    let road_g = set(&d.boundary.road);
    let sky_g = gi(&d.boundary.sky).unwrap_or(UNKNOWN as usize) as u8;
    let colour = |g: u8| -> image::Rgb<u8> {
        let c = if g == UNKNOWN {
            d.unknown_colour
        } else {
            d.colour.get(&groups[g as usize]).copied().unwrap_or(d.unknown_colour)
        };
        image::Rgb(c)
    };
    let near = map::defs::load::<RenderCamera>("render/camera")?.near;

    let rendered: Vec<_> = posed
        .par_iter()
        .map(|s| {
            let ground_z = scene.ground_or_deck_at(map, s.xy);
            let eye = [s.xy[0], s.xy[1], ground_z + svc.camera_height];
            let buf = scene.render(eye, s.pose.heading, s.pose.pitch, s.pose.roll, s.pose.hfov, near, ow, oh);
            let buf_hi = (s.pose.fov_from == FovFrom::Unknown)
                .then(|| scene.render(eye, s.pose.heading, s.pose.pitch, s.pose.roll, s.pose.hfov_hi, near, ow, oh));
            (ground_z, eye, buf, buf_hi)
        })
        .collect();

    let mut conf: Conf = vec![vec![0; ng]; ng];
    let mut conf_hi: Conf = vec![vec![0; ng]; ng];
    let mut conf_obs: Conf = vec![vec![0; ng]; ng];
    let mut conf_fill: Conf = vec![vec![0; ng]; ng];
    let mut sky_miss_px = 0u64;
    let mut by: BTreeMap<String, Conf> = BTreeMap::new();
    let mut thin: BTreeMap<String, [u64; 4]> = d.thin.iter().map(|g| (g.clone(), [0; 4])).collect();
    let mut bound = [[[0u64; 4]; 3]; 2];
    let mut cells: BTreeMap<(i64, i64), [Vec<u32>; 2]> = BTreeMap::new();
    let mut bases: BTreeMap<u8, BTreeMap<(i64, i64), (u32, f64)>> = BTreeMap::new();
    let mut photo_only = vec![0u64; names.len()];
    let mut per_photo = vec![];
    let mut inside_list = vec![];
    let mut bridge_count = 0usize;
    let cell = |q: [f64; 2], c: f64| (((q[0] + half) / c) as i64, ((q[1] + half) / c) as i64);

    for (s, (ground_z, eye, buf, buf_hi)) in posed.iter().zip(&rendered) {
        bridge_count += s.on_bridge as usize;
        add(&mut conf, &buf.group, &s.full, &ignore);
        add_origin(&mut conf_obs, &buf.group, &s.full, &buf.origin, ORIGIN_OBSERVED, &ignore);
        add_origin(&mut conf_fill, &buf.group, &s.full, &buf.origin, ORIGIN_FILLED, &ignore);
        for (&o, &p) in buf.origin.iter().zip(&s.full) {
            if o == ORIGIN_SKY && p != UNKNOWN && !ignore[p as usize] && p != sky_g {
                sky_miss_px += 1;
            }
        }
        let hi_group = buf_hi.as_ref().map_or(&buf.group, |b| &b.group);
        add(&mut conf_hi, hi_group, &s.full, &ignore);
        if let Some(el) = map::sun::elevation(&s.p.time, s.p.lat, s.p.lon) {
            let entry = by.entry(format!("sun_elevation_deg {}", band(el, &d.sun_bands))).or_insert_with(|| vec![vec![0; ng]; ng]);
            add(entry, &buf.group, &s.full, &ignore);
        }

        let px_per_deg = ow as f64 / s.pose.hfov;
        let dc_thin = (d.measured.yaw_p90_deg * px_per_deg).round() as usize;
        for (tg, st) in &mut thin {
            let Some(g) = gi(tg).map(|x| x as u8) else { continue };
            let mut mcol = vec![false; ow];
            let mut pcol = vec![false; ow];
            for u in 0..ow {
                for v in 0..oh {
                    let i = v * ow + u;
                    mcol[u] |= buf.group[i] == g;
                    pcol[u] |= s.full[i] == g;
                }
            }
            for u in 0..ow {
                let lo = u.saturating_sub(dc_thin);
                let hi = (u + dc_thin + 1).min(ow);
                for v in 0..oh {
                    let i = v * ow + u;
                    if s.full[i] == g {
                        st[0] += 1;
                        st[1] += mcol[lo..hi].iter().any(|x| *x) as u64;
                    }
                    if buf.group[i] == g {
                        st[2] += 1;
                        st[3] += pcol[lo..hi].iter().any(|x| *x) as u64;
                    }
                }
            }
        }

        let pb = boundary_rows(&s.full, ow, oh, sky_g, &base_g, &ground_g, &road_g);
        let mb = boundary_rows(&buf.group, ow, oh, sky_g, &base_g, &ground_g, &road_g);
        for (ti, (dy, dp)) in [(d.measured.yaw_median_deg, d.measured.pitch_median_deg), (d.measured.yaw_p90_deg, d.measured.pitch_p90_deg)].into_iter().enumerate() {
            let (dc, dr) = ((dy * px_per_deg).round() as usize, (dp * px_per_deg).round() as usize);
            for k in 0..3 {
                let (pn, ph) = matched(&pb[k], &mb[k], dc, dr);
                let (mn, mh) = matched(&mb[k], &pb[k], dc, dr);
                bound[ti][k][0] += pn;
                bound[ti][k][1] += ph;
                bound[ti][k][2] += mn;
                bound[ti][k][3] += mh;
            }
        }

        let why = inside(map, d, *eye, *ground_z, near);
        if !why.is_empty() {
            inside_list.push(json!({"id": s.p.id, "x": eye[0], "y": eye[1], "why": why}));
        }

        let (yaw, pitch, hfov) = (s.pose.heading.to_radians(), s.pose.pitch.to_radians(), s.pose.hfov.to_radians());
        for u in 0..ow {
            for v in (1..oh).rev() {
                let idx = v * ow + u;
                let (below, here) = (s.full[idx], s.full[(v - 1) * ow + u]);
                if below != UNKNOWN && ground_g[below as usize] {
                    let (az, el) = ray(yaw, pitch, hfov, ow, oh, u as f64 + 0.5, v as f64 + 0.5);
                    if el < 0.0 {
                        let dist = svc.camera_height / -el.tan();
                        if dist <= d.ground.reach {
                            let q = [eye[0] + az.sin() * dist, eye[1] + az.cos() * dist];
                            if q[0].abs() <= half && q[1].abs() <= half {
                                let e = cells.entry(cell(q, d.ground.cell)).or_insert_with(|| [vec![0; ng], vec![0; ng]]);
                                e[0][below as usize] += 1;
                                let mg = buf.group[idx];
                                if mg != UNKNOWN && (mg as usize) < ng {
                                    e[1][mg as usize] += 1;
                                }
                            }
                        }
                    }
                }
                if below == UNKNOWN || here == UNKNOWN || !ground_g[below as usize] || !stand_g[here as usize] {
                    continue;
                }
                let (az, el) = ray(yaw, pitch, hfov, ow, oh, u as f64 + 0.5, v as f64);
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

        let mut panel = image::RgbImage::new(ow as u32, (oh * 3) as u32);
        image::imageops::replace(&mut panel, &s.rgb, 0, 0);
        for v in 0..oh {
            for u in 0..ow {
                let i = v * ow + u;
                panel.put_pixel(u as u32, (oh + v) as u32, colour(s.full[i]));
                panel.put_pixel(u as u32, (2 * oh + v) as u32, colour(buf.group[i]));
            }
        }
        panel.save(out.join(format!("{}.png", s.p.id)))?;

        if let Ok(seg) = std::fs::read(&s.seg) {
            for &c in &seg {
                if (c as usize) < names.len() && groups[class_group[c as usize] as usize] == "photo only" {
                    photo_only[c as usize] += 1;
                }
            }
        }
        per_photo.push(json!({
            "id": s.p.id,
            "drive": s.p.seq,
            "time": s.p.time,
            "x": eye[0],
            "y": eye[1],
            "z": eye[2],
            "on_bridge": s.on_bridge,
            "pose": s.pose,
            "across_track_m": s.across,
            "inside": why,
            "img": s.img,
        }));
    }

    let side = ((2.0 * half) * d.ground.px_per_m).round() as u32;
    let mut plan = image::RgbImage::new(side, side);
    for px in plan.pixels_mut() {
        *px = image::Rgb([32, 32, 32]);
    }
    let put = |img: &mut image::RgbImage, i: i64, j: i64, same: bool, c: image::Rgb<u8>| {
        let scale = (d.ground.cell * d.ground.px_per_m).round().max(1.0) as u32;
        let x0 = (i.max(0) as u32) * scale;
        let y0 = side.saturating_sub(((j.max(0) as u32) + 1) * scale);
        let c = if same { image::Rgb(c.0.map(|v| (v as f64 * d.ground.dim) as u8)) } else { c };
        for dy in 0..scale {
            for dx in 0..scale {
                let (x, y) = (x0 + dx, y0 + dy);
                if x < img.width() && y < img.height() {
                    img.put_pixel(x, y, c);
                }
            }
        }
    };
    let mut differ: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    let mut differ_cells = vec![];
    for ((i, j), [ph_cnt, mp_cnt]) in &cells {
        let sum_p: u32 = ph_cnt.iter().sum();
        let sum_m: u32 = mp_cnt.iter().sum();
        if sum_p < d.ground.min_obs as u32 || sum_m == 0 {
            continue;
        }
        let (pg, pn) = ph_cnt.iter().enumerate().max_by_key(|x| x.1).unwrap_or((0, &0));
        let (mg, _) = mp_cnt.iter().enumerate().max_by_key(|x| x.1).unwrap_or((0, &0));
        if (*pn as f64) < d.ground.majority * sum_p as f64 {
            continue;
        }
        let same = pg == mg;
        put(&mut plan, *i, *j, same, colour(pg as u8));
        if !same {
            *differ.entry(groups[mg].clone()).or_default().entry(groups[pg].clone()).or_default() += 1;
            differ_cells.push(json!([(*i as f64 + 0.5) * d.ground.cell - half, (*j as f64 + 0.5) * d.ground.cell - half, groups[mg], groups[pg]]));
        }
    }

    let mut base_report = serde_json::Map::new();
    for (g, bcells) in &bases {
        let gname = groups[*g as usize].clone();
        let tol = d.ground.standing.iter().find(|(x, _)| *x == gname).map(|x| x.1).unwrap_or(0.0) + d.measured.position_p90_m;
        let lines: Vec<Vec<[f64; 2]>> = match gname.as_str() {
            n if n == d.scene.building => map.buildings.iter().flat_map(|b| b.rings.clone()).collect(),
            _ => map.barriers.iter().filter(|b| super::barrier_group(&d.scene, b) == Some(gname.as_str())).map(|b| b.line.clone()).collect(),
        };
        let (mut n, mut hit) = (0usize, 0usize);
        let mut listed = vec![];
        for ((i, j), (cnt, dist)) in bcells {
            if *cnt < d.ground.min_base_px {
                continue;
            }
            let q = [(*i as f64 + 0.5) * d.ground.cell - half, (*j as f64 + 0.5) * d.ground.cell - half];
            let t = tol + d.measured.pitch_p90_deg.to_radians() * dist * dist / svc.camera_height;
            let ok = lines.iter().any(|l| l.windows(2).any(|sg| seg_dist(q, sg[0], sg[1]) <= t));
            n += 1;
            hit += ok as usize;
            listed.push(json!([q[0], q[1], *dist, ok]));
            put(&mut plan, *i, *j, ok, colour(*g));
        }
        base_report.insert(gname, json!({"cells_seen": n, "with_the_map_within_m": tol, "share_the_map_has": if n > 0 { hit as f64 / n as f64 } else { f64::NAN }, "cells_x_y_dist_has": listed}));
    }
    plan.save(out.join("ground_seen.png"))?;

    let thin_report: serde_json::Map<String, Value> = thin
        .iter()
        .map(|(g, st)| {
            (
                g.clone(),
                json!({"within_deg": d.measured.yaw_p90_deg, "photo_px": st[0], "share_of_photo_the_map_shows_nearby": st[1] as f64 / st[0].max(1) as f64, "map_px": st[2], "share_of_map_the_photo_shows_nearby": st[3] as f64 / st[2].max(1) as f64}),
            )
        })
        .collect();
    let bnames = ["skyline", "building and barrier bases", "road top"];
    let bound_report: serde_json::Map<String, Value> = (0..3)
        .map(|k| {
            let at = |t: usize| {
                let b = bound[t][k];
                json!({"photo_columns": b[0], "share_the_map_has": b[1] as f64 / b[0].max(1) as f64, "map_columns": b[2], "share_the_photo_has": b[3] as f64 / b[2].max(1) as f64})
            };
            (bnames[k].to_string(), json!({"within_the_median_pose_error": at(0), "within_the_p90_pose_error": at(1)}))
        })
        .collect();

    let (obs_tot, obs_hit) = totals(&conf_obs);
    let (fill_tot, fill_hit) = totals(&conf_fill);
    let error_breakdown = json!({
        "observed_in_area": {
            "px": obs_tot,
            "matched_px": obs_hit,
            "mismatched_px": obs_tot - obs_hit,
            "accuracy": if obs_tot > 0 { obs_hit as f64 / obs_tot as f64 } else { f64::NAN },
            "groups": summary(&conf_obs, groups),
        },
        "synthesized_in_fill": {
            "px": fill_tot,
            "matched_px": fill_hit,
            "mismatched_px": fill_tot - fill_hit,
            "accuracy": if fill_tot > 0 { fill_hit as f64 / fill_tot as f64 } else { f64::NAN },
            "groups": summary(&conf_fill, groups),
        },
        "sky_in_map_non_sky_in_photo_px": sky_miss_px,
        "bridges_compared": bridge_count,
    });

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
        "pose": "from the photo alone: position from the drive, heading from travel and the road's vanishing direction, pitch from the road's far end or vertical edges, field of view from metadata or the photo; nothing fitted to the map",
        "pose_sources": counts,
        "position_across_drive_m": {"photos": across.len(), "median": quantile(&across, 0.5), "p90": quantile(&across, crate::P90)},
        "tolerances_from_measured_pose_error": {"yaw_median_deg": d.measured.yaw_median_deg, "pitch_median_deg": d.measured.pitch_median_deg, "yaw_p90_deg": d.measured.yaw_p90_deg, "pitch_p90_deg": d.measured.pitch_p90_deg, "position_p90_m": d.measured.position_p90_m},
        "compared": posed.len(),
        "groups": summary(&conf, groups),
        "groups_at_the_upper_field_of_view_where_unknown": summary(&conf_hi, groups),
        "error_breakdown": error_breakdown,
        "groups_by": by_report,
        "boundaries": bound_report,
        "thin_groups": thin_report,
        "cameras_inside_map_geometry": {"count": inside_list.len(), "photos": inside_list, "near_plane_m": near},
        "photo_classes_the_map_has_no_counterpart_for_px": only,
        "ground_cells_where_photos_differ_from_the_map": differ,
        "differing_cells_x_y_map_photo": differ_cells,
        "ground_cell_m": d.ground.cell,
        "standing_things_seen_at_their_base": base_report,
        "photos": per_photo,
    }))
}
