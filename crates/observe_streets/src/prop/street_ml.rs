use super::at;
use map::area::ObservedProp;
use map::gx::{self, P};
use map::schema::Wire;
use observe::world::World;
use anyhow::Result;
use geo::Contains;
use std::collections::{BTreeMap, HashMap};

struct SignCand {
    p: P,
    yaw: Option<f64>,
    kind: String,
    dist: f64,
}

fn photo_headings(w: &World) -> HashMap<String, f64> {
    let mut out = HashMap::new();
    for c in w.evidence.get("street_photo_raw") {
        if let Some(h) = c.f("heading") {
            out.insert(c.fid.clone(), h);
        }
    }
    out
}

fn ray_params(c: &map::claims::Claim, cx: f64) -> (f64, f64) {
    let is_pano = c.attrs.get("is_pano").and_then(|v| v.as_bool()).unwrap_or(false);
    if is_pano {
        ((cx - 0.5) * std::f64::consts::TAU, std::f64::consts::PI)
    } else {
        let aspect = c.f("aspect").unwrap_or(1.5).clamp(0.5, 2.5);
        let hfov = if aspect >= 1.5 { 80.0f64 } else { 68.0f64 }.to_radians();
        let half_t = (hfov * 0.5).tan();
        let delta_az = ((cx - 0.5) * 2.0 * half_t).atan();
        let vfov = 2.0 * (half_t / aspect).atan();
        (delta_az, vfov)
    }
}

fn prop_yaw_along_road(edge_pts: &[P], at_p: P, cam_p: P) -> f64 {
    let (_, _, seg) = gx::line_closest(at_p, edge_pts);
    let u = gx::norm(gx::sub(edge_pts[(seg + 1).min(edge_pts.len() - 1)], edge_pts[seg]));
    let to_cam = gx::sub(cam_p, at_p);
    let dir = if gx::dot(u, to_cam) >= 0.0 { u } else { gx::mul(u, -1.0) };
    dir.x.atan2(dir.y)
}

fn specific_rank(kind: &str) -> u8 {
    if kind == "sign" { 0 } else { 1 }
}

fn view_window(s_cam: f64, forward: bool, is_pano: bool, lo: f64, hi: f64) -> Option<(f64, f64)> {
    let (a, b) = if is_pano {
        (s_cam - 25.0, s_cam + 25.0)
    } else if forward {
        (s_cam + 2.0, s_cam + 35.0)
    } else {
        (s_cam - 35.0, s_cam - 2.0)
    };
    let (a, b) = (a.max(lo), b.min(hi));
    (b - a >= 4.0).then_some((a, b))
}

fn is_near_or_same_road_offset(w: &World, edge_idx: &gx::SegIndex, a: P, a_off: Option<(usize, usize, f64, f64)>, b: P, merge_r: f64) -> bool {
    if gx::dist(a, b) <= merge_r {
        return true;
    }
    match (a_off, super::road_offset(w, edge_idx, b, 16.0)) {
        (Some((ei1, s1, along1, lat1)), Some((ei2, s2, along2, lat2))) => {
            ei1 == ei2 && s1 == s2 && (along1 - along2).abs() <= merge_r && (lat1 - lat2).abs() <= 3.5
        }
        _ => false,
    }
}

enum SideOffset {
    Out(f64),
    In(f64),
    Raw,
}

fn project_to_road_side(
    w: &World,
    edge_idx: &gx::SegIndex,
    bld_boxes: &gx::PolyBoxes,
    cam_origins: &[P],
    min_cam_dist: f64,
    c: &map::claims::Claim,
    cam_p: P,
    hdg_rad: f64,
    item: &serde_json::Value,
    ref_h: f64,
    h_floor: f64,
    dist_bounds: (f64, f64),
    snap_r: f64,
    lat: SideOffset,
    in_carriage: bool,
) -> Option<(P, usize, f64)> {
    let (cx, h) = (item.get("cx").and_then(|v| v.as_f64())?, item.get("h").and_then(|v| v.as_f64())?);
    let (d_az, vfov) = ray_params(c, cx);
    let est_d = (ref_h / (h.max(h_floor) * vfov)).clamp(dist_bounds.0, dist_bounds.1);
    let az = hdg_rad + d_az;
    let ray = P { x: az.sin(), y: az.cos() };
    let q_raw = gx::add(cam_p, gx::mul(ray, est_d));
    let (_, _, ei) = edge_idx.near(q_raw, snap_r)?;
    let e = &w.net.edges[ei];
    let (foot, _, seg) = gx::line_closest(q_raw, &e.pts);
    let u = gx::norm(gx::sub(e.pts[(seg + 1).min(e.pts.len() - 1)], e.pts[seg]));
    let side = if gx::cross(u, gx::sub(q_raw, foot)) >= 0.0 { 0 } else { 1 };
    let n = if side == 0 { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
    let hw_s = e.hw[side].unwrap_or(3.5);
    let mut q = match lat {
        SideOffset::Out(extra) => gx::add(foot, gx::mul(n, hw_s + extra)),
        SideOffset::In(inset) => {
            if hw_s < 1.0 {
                return None;
            }
            gx::add(foot, gx::mul(n, hw_s - inset))
        }
        SideOffset::Raw => q_raw,
    };
    if !in_carriage && matches!(lat, SideOffset::Out(_)) && w.net.carriage.contains(&geo::Point(q)) {
        for step in 1..=6 {
            let cand = gx::add(q, gx::mul(n, 0.5 * step as f64));
            if !w.net.carriage.contains(&geo::Point(cand)) {
                q = cand;
                break;
            }
        }
    }
    let on_road = w.net.carriage.contains(&geo::Point(q));
    let near_cam = min_cam_dist > 0.0 && cam_origins.iter().any(|&cp| gx::dist(q, cp) < min_cam_dist);
    if !w.in_bounds(q) || bld_boxes.contains_pt(q) || (on_road != in_carriage) || near_cam {
        return None;
    }
    Some((q, ei, est_d))
}

fn road_edge_index(w: &World) -> gx::SegIndex {
    let mut edge_idx = gx::SegIndex::new();
    for (ei, e) in w.net.edges.iter().enumerate() {
        if !e.shared && !e.bridge && !w.area.streets[e.street].context {
            edge_idx.add_line(&e.pts, ei);
        }
    }
    edge_idx
}

pub(crate) fn vote_road_sides(w: &mut World) {
    if w.evidence.get("street_photo").is_empty() {
        return;
    }
    let headings = photo_headings(w);
    let edge_idx = road_edge_index(w);
    let mut street_sf: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
    let mut curb_votes: BTreeMap<usize, (usize, usize, usize, usize)> = BTreeMap::new();
    let mut sw_votes: BTreeMap<(usize, usize), (usize, usize, usize, usize)> = BTreeMap::new();
    let mut lane_marks: BTreeMap<usize, (bool, bool)> = BTreeMap::new();
    for c in w.evidence.get("street_photo") {
        let Some(cam_p) = c.point() else { continue };
        let hdg = c.f("heading").or_else(|| headings.get(&c.fid).copied());
        let Some((_, _, ei)) = edge_idx.near(cam_p, 18.0) else { continue };
        let e = &w.net.edges[ei];
        let (_, _, seg) = gx::line_closest(cam_p, &e.pts);
        let st_idx = e.street;
        let entry = street_sf.entry(st_idx).or_default();
        entry.1 += 1;
        let is_sf = c.attrs.get("storefront").and_then(|v| v.as_bool()).unwrap_or(false)
            || c.attrs.get("facade_storefront").and_then(|v| v.as_bool()).unwrap_or(false);
        if is_sf {
            entry.0 += 1;
        }
        let Some(hdg_deg) = hdg else { continue };
        let u = gx::norm(gx::sub(e.pts[(seg + 1).min(e.pts.len() - 1)], e.pts[seg]));
        let cam_dir = P { x: hdg_deg.to_radians().sin(), y: hdg_deg.to_radians().cos() };
        let align = gx::dot(cam_dir, u);
        let road_share = c.f("road_share").unwrap_or(0.0);
        if align.abs() >= 0.45 && road_share >= 0.025 {
            let forward = align >= 0.0;
            if let Some(mc) = c.s("lane_marking_colour") {
                let lm = lane_marks.entry(st_idx).or_default();
                if mc == "yellow" {
                    lm.0 = true;
                } else if mc == "white" {
                    lm.1 = true;
                }
            }
            for side in 0..2 {
                let photo_side = if (side == 0) == forward { "left" } else { "right" };
                let sw = c.f(&format!("sidewalk_{photo_side}"));
                let cb = c.f(&format!("curb_{photo_side}"));
                if let Some(sw_v) = sw {
                    let v = sw_votes.entry((st_idx, side)).or_default();
                    let cb_v = cb.unwrap_or(0.0);
                    if sw_v >= 0.06 || (sw_v >= 0.04 && cb_v >= 0.03) {
                        v.0 += 1;
                        let conf = (0.45 + 1.5 * sw_v + 0.6 * road_share + 1.2 * cb_v).clamp(0.0, 1.0);
                        if conf >= 0.64 || (sw_v >= 0.10 && cb_v >= 0.04) {
                            v.2 += 1;
                        }
                    } else if sw_v <= 0.02 {
                        v.1 += 1;
                        if sw_v <= 0.01 && cb_v <= 0.01 && road_share >= 0.12 {
                            v.3 += 1;
                        }
                    }
                }
                if let Some(cb_v) = cb {
                    let v = curb_votes.entry(st_idx).or_default();
                    if cb_v >= 0.06 || (cb_v >= 0.04 && sw.unwrap_or(0.0) >= 0.15) {
                        v.0 += 1;
                        let conf = (0.45 + 2.5 * cb_v + 0.4 * sw.unwrap_or(0.0)).clamp(0.0, 1.0);
                        if conf >= 0.70 {
                            v.2 += 1;
                        }
                    } else if cb_v <= 0.015 && sw.unwrap_or(0.0) <= 0.02 {
                        v.1 += 1;
                        if cb_v <= 0.01 && sw.unwrap_or(0.0) <= 0.015 && road_share >= 0.12 {
                            v.3 += 1;
                        }
                    }
                }
            }
        }
    }
    for (st_idx, (sf, tot)) in street_sf {
        if tot >= 2 && (sf as f64 / tot as f64) >= 0.35 {
            w.area.streets[st_idx].attrs.insert("storefront_share".into(), format!("{:.2}", sf as f64 / tot as f64));
        }
    }
    let mut curbed_added = 0usize;
    for (st_idx, (yes, no, high_yes, high_no)) in curb_votes {
        let tot = yes + no;
        if tot == 0 || w.area.streets[st_idx].curbed.is_some() {
            continue;
        }
        let vote_yes = (tot >= 2 && (yes as f64 / tot as f64) >= 0.65) || (tot == 1 && high_yes == 1);
        let vote_no = (tot >= 2 && (no as f64 / tot as f64) >= 0.70) || (tot == 1 && high_no == 1);
        if vote_yes {
            w.area.streets[st_idx].curbed = Some(true);
            w.area.streets[st_idx].attr_sources.insert("curbed".into(), "street_read".into());
            curbed_added += 1;
        } else if vote_no {
            w.area.streets[st_idx].curbed = Some(false);
            w.area.streets[st_idx].attr_sources.insert("curbed".into(), "street_read".into());
            curbed_added += 1;
        }
    }
    for e in &mut w.net.edges {
        if e.curbed.is_none() {
            e.curbed = w.area.streets[e.street].curbed;
        }
    }
    w.ledger.observe("streets with curbed state observed in street imagery", curbed_added);

    let mut sw_added = 0usize;
    for ((st_idx, side), (yes, no, high_yes, high_no)) in sw_votes {
        let tot = yes + no;
        if tot == 0 {
            continue;
        }
        let sname = if side == 0 { "left" } else { "right" };
        let existing_pres = w.area.streets[st_idx].sidewalk_present[side];
        let existing_src = w.area.streets[st_idx].attr_sources.get(&format!("sidewalk_{sname}")).map(String::as_str);
        let can_override_aerial = existing_pres == Some(false)
            && matches!(existing_src, Some("imagery" | "seg_ortho" | "continuation"))
            && yes >= 2
            && (yes as f64 / tot as f64) >= 0.75;
        if existing_pres.is_some() && !can_override_aerial {
            continue;
        }
        let no_walk = matches!(
            w.area.streets[st_idx].class.as_str(),
            "motorway" | "motorway_link" | "trunk_link" | "link" | "primary_link" | "secondary_link" | "tertiary_link" | "parking_aisle" | "driveway"
        );
        let vote_yes = !no_walk && ((tot >= 2 && (yes as f64 / tot as f64) >= 0.65) || (tot == 1 && high_yes == 1));
        let vote_no = existing_pres.is_none() && ((tot >= 2 && (no as f64 / tot as f64) >= 0.70) || (tot == 1 && high_no == 1));
        if vote_yes {
            w.area.streets[st_idx].sidewalk_present[side] = Some(true);
            if can_override_aerial && w.area.streets[st_idx].sidewalk[side] == Some(0.0) {
                w.area.streets[st_idx].sidewalk[side] = None;
            }
            w.area.streets[st_idx].attr_sources.insert(format!("sidewalk_{sname}"), "street_read".into());
            sw_added += 1;
        } else if vote_no {
            w.area.streets[st_idx].sidewalk_present[side] = Some(false);
            w.area.streets[st_idx].attr_sources.insert(format!("sidewalk_{sname}"), "street_read".into());
            sw_added += 1;
        }
    }
    w.ledger.observe("street sides with sidewalk presence observed in street imagery", sw_added);

    let mut lanes_added = 0usize;
    for (st_idx, (has_yellow, has_white)) in lane_marks {
        let st = &mut w.area.streets[st_idx];
        if st.lanes.is_some() || st.shared || st.class == "pedestrian" || st.class == "living_street" {
            continue;
        }
        if has_yellow || has_white {
            let n = if st.oneway == Some(true) {
                if has_white && st.half[0].zip(st.half[1]).is_some_and(|(a, b)| a + b >= 5.5) { 2 } else { 1 }
            } else {
                2
            };
            st.lanes = Some(n);
            st.attr_sources.insert("lanes".into(), "street_read".into());
            lanes_added += 1;
        }
    }
    w.ledger.observe("streets given lane count from street imagery markings", lanes_added);
}

pub fn run(w: &mut World, props: &mut Vec<ObservedProp>, wires: &mut Vec<Wire>) -> Result<()> {
    if w.evidence.get("street_photo").is_empty() {
        return Ok(());
    }
    if !w.ledger.observed.contains_key("street sides with sidewalk presence observed in street imagery") {
        vote_road_sides(w);
    }
    let prop_def: super::Def = w.def("prop")?;
    let merge_r = prop_def.merge.default;
    let photos = w.evidence.get("street_photo");
    let headings = photo_headings(w);
    let edge_idx = road_edge_index(w);
    let bld_boxes = gx::PolyBoxes::from_iter(w.bld.iter().flat_map(|b| b.poly.0.iter()));
    let cam_origins: Vec<P> = photos
        .iter()
        .chain(w.evidence.get("street_photo_raw").iter())
        .filter_map(|c| c.point())
        .collect();

    let mut sign_cands: Vec<SignCand> = vec![];
    let mut pole_cands: Vec<(P, String)> = vec![];
    let mut furn_cands: Vec<(P, String)> = vec![];
    let mut drain_cands: Vec<(P, String)> = vec![];
    let mut wire_windows: BTreeMap<usize, Vec<(f64, f64)>> = BTreeMap::new();

    for c in photos {
        let Some(cam_p) = c.point() else { continue };
        let hdg = c.f("heading").or_else(|| headings.get(&c.fid).copied());
        let is_pano = c.attrs.get("is_pano").and_then(|v| v.as_bool()).unwrap_or(false);

        if let Some((_, _, ei)) = edge_idx.near(cam_p, 18.0) {
            let e = &w.net.edges[ei];
            let (_, s_cam, seg) = gx::line_closest(cam_p, &e.pts);
            if c.attrs.get("overhead_wires").and_then(|v| v.as_bool()).unwrap_or(false) {
                let total = gx::length(&e.pts);
                if let Some(hdg_deg) = hdg {
                    let u = gx::norm(gx::sub(e.pts[(seg + 1).min(e.pts.len() - 1)], e.pts[seg]));
                    let cam_dir = P { x: hdg_deg.to_radians().sin(), y: hdg_deg.to_radians().cos() };
                    let forward = gx::dot(cam_dir, u) >= 0.0;
                    if let Some(win) = view_window(s_cam, forward, is_pano, 0.0, total) {
                        wire_windows.entry(ei).or_default().push(win);
                    }
                } else {
                    wire_windows.entry(ei).or_default().push(((s_cam - 25.0).max(0.0), (s_cam + 25.0).min(total)));
                }
            }
        }

        let Some(hdg_deg) = hdg else { continue };
        let hdg_rad = hdg_deg.to_radians();

        if let Some(arr) = c.attrs.get("detected_signs").and_then(|v| v.as_array()) {
            for item in arr {
                let Some((q, ei, est_d)) = project_to_road_side(w, &edge_idx, &bld_boxes, &cam_origins, 3.5, c, cam_p, hdg_rad, item, 0.70, 0.015, (3.0, 32.0), 14.0, SideOffset::Out(0.45), false) else {
                    continue;
                };
                let facing = item.get("facing").and_then(|v| v.as_str()).unwrap_or("front");
                let raw_kind = item.get("kind").and_then(|v| v.as_str()).unwrap_or("sign");
                let mut kind = raw_kind.to_string();
                if kind.is_empty() {
                    kind = "sign".into();
                }
                let yaw = (facing == "front").then(|| prop_yaw_along_road(&w.net.edges[ei].pts, q, cam_p));
                sign_cands.push(SignCand { p: q, yaw, kind, dist: est_d });
            }
        }

        if let Some(arr) = c.attrs.get("detected_poles").and_then(|v| v.as_array()) {
            for item in arr {
                let Some((q, _, _)) = project_to_road_side(w, &edge_idx, &bld_boxes, &cam_origins, 3.5, c, cam_p, hdg_rad, item, 7.5, 0.04, (3.5, 35.0), 14.0, SideOffset::Out(0.5), false) else {
                    continue;
                };
                let kind = item.get("kind").and_then(|v| v.as_str()).unwrap_or("utility_pole");
                pole_cands.push((q, kind.to_string()));
            }
        }

        if let Some(arr) = c.attrs.get("detected_furniture").and_then(|v| v.as_array()) {
            for item in arr {
                let raw_kind = item.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                let (kind, ref_h) = match raw_kind {
                    "bench" => ("bench", 0.85),
                    "trash_can" => ("trash_can", 0.90),
                    "mailbox" => ("mailbox", 1.10),
                    "fire_hydrant" | "hydrant" => ("fire_hydrant", 0.75),
                    "bollard" => ("bollard", 0.95),
                    _ => continue,
                };
                let Some((q, _, _)) = project_to_road_side(w, &edge_idx, &bld_boxes, &cam_origins, 0.0, c, cam_p, hdg_rad, item, ref_h, 0.02, (2.5, 22.0), 12.0, SideOffset::Out(0.65), false) else {
                    continue;
                };
                furn_cands.push((q, kind.to_string()));
            }
        }

        if let Some(arr) = c.attrs.get("detected_drains").and_then(|v| v.as_array()) {
            for item in arr {
                let kind = item.get("kind").and_then(|v| v.as_str()).unwrap_or("storm_inlet");
                let lat = if kind == "storm_inlet" { SideOffset::In(0.3) } else { SideOffset::Raw };
                let Some((q, _, _)) = project_to_road_side(w, &edge_idx, &bld_boxes, &cam_origins, 0.0, c, cam_p, hdg_rad, item, 0.45, 0.015, (2.5, 16.0), 10.0, lat, true) else {
                    continue;
                };
                drain_cands.push((q, kind.to_string()));
            }
        }
    }

    sign_cands.sort_by(|a, b| specific_rank(&b.kind).cmp(&specific_rank(&a.kind)).then(a.dist.total_cmp(&b.dist)));
    let mut signs_added = 0usize;
    let is_sign_prop = |k: &str| k == "sign" || k.ends_with("_sign");
    for cand in sign_cands {
        let c_off = super::road_offset(w, &edge_idx, cand.p, 16.0);
        if props.iter().any(|p| is_sign_prop(&p.kind) && is_near_or_same_road_offset(w, &edge_idx, cand.p, c_off, at(p), merge_r.max(2.5))) {
            continue;
        }
        props.push(ObservedProp {
            kind: cand.kind,
            p: gx::round_pt(cand.p),
            yaw: cand.yaw,
            height: None,
            text: None,
            source: "street_read".into(),
            attrs: BTreeMap::new(),
        });
        signs_added += 1;
    }
    w.ledger.observe("signs detected in street-level imagery", signs_added);

    let is_pole_prop = |k: &str| matches!(k, "utility_pole" | "street_lamp" | "traffic_signal" | "pole" | "power_tower");
    let mut poles_added = 0usize;
    for (q, kind) in pole_cands {
        let q_off = super::road_offset(w, &edge_idx, q, 16.0);
        if props.iter().any(|p| is_pole_prop(&p.kind) && is_near_or_same_road_offset(w, &edge_idx, q, q_off, at(p), merge_r.max(4.0))) {
            continue;
        }
        props.push(ObservedProp {
            kind,
            p: gx::round_pt(q),
            yaw: None,
            height: None,
            text: None,
            source: "street_read".into(),
            attrs: BTreeMap::new(),
        });
        poles_added += 1;
    }
    w.ledger.observe("poles detected in street-level imagery", poles_added);

    let mut furn_added = 0usize;
    for (q, kind) in furn_cands {
        let q_off = super::road_offset(w, &edge_idx, q, 16.0);
        if props.iter().any(|p| p.kind == kind && is_near_or_same_road_offset(w, &edge_idx, q, q_off, at(p), merge_r)) {
            continue;
        }
        props.push(ObservedProp {
            kind,
            p: gx::round_pt(q),
            yaw: None,
            height: None,
            text: None,
            source: "street_read".into(),
            attrs: BTreeMap::new(),
        });
        furn_added += 1;
    }
    w.ledger.observe("street furniture detected in street-level imagery", furn_added);

    let mut drains_added = 0usize;
    for (q, kind) in drain_cands {
        let q_off = super::road_offset(w, &edge_idx, q, 16.0);
        if props.iter().any(|p| (p.kind == "storm_inlet" || p.kind == "manhole") && is_near_or_same_road_offset(w, &edge_idx, q, q_off, at(p), merge_r.max(3.0))) {
            continue;
        }
        props.push(ObservedProp {
            kind,
            p: gx::round_pt(q),
            yaw: None,
            height: None,
            text: None,
            source: "street_read".into(),
            attrs: BTreeMap::new(),
        });
        drains_added += 1;
    }
    w.ledger.observe("drains and manholes detected in street-level imagery", drains_added);

    let mut wires_added = 0usize;
    for (ei, wins) in wire_windows {
        let e = &w.net.edges[ei];
        let reach = e.hw[0].unwrap_or(3.5).max(e.hw[1].unwrap_or(3.5)) + e.verge[0].unwrap_or(0.0).max(e.verge[1].unwrap_or(0.0)) + e.walk[0].unwrap_or(0.0).max(e.walk[1].unwrap_or(0.0)) + 2.5;
        let mut along_poles: Vec<(f64, P, f64)> = props
            .iter()
            .filter(|p| matches!(p.kind.as_str(), "utility_pole" | "pole"))
            .filter_map(|p| {
                let h = p.height.unwrap_or(8.0);
                let qp = at(p);
                let (foot, s, _) = gx::line_closest(qp, &e.pts);
                (gx::dist(qp, foot) <= reach).then_some((s, qp, h))
            })
            .collect();
        along_poles.sort_by(|a, b| a.0.total_cmp(&b.0));
        for pair in along_poles.windows(2) {
            let (sa, a, ha) = pair[0];
            let (sb, b, hb) = pair[1];
            if !wins.iter().any(|&(w0, w1)| sa >= w0 && sb <= w1) {
                continue;
            }
            let len = gx::dist(a, b);
            if !(12.0..=55.0).contains(&len) {
                continue;
            }
            let mid = gx::lerp(a, b, 0.5);
            if wires.iter().any(|wr| wr.line.windows(2).any(|s| gx::seg_dist(mid, P { x: s[0][0], y: s[0][1] }, P { x: s[1][0], y: s[1][1] }) <= 4.0)) {
                continue;
            }
            let steps = ((len / 2.0).ceil() as usize).max(2);
            if (0..=steps).any(|k| bld_boxes.contains_pt(gx::lerp(a, b, k as f64 / steps as f64))) {
                continue;
            }
            wires.push(Wire {
                kind: "power_line".into(),
                line: gx::line_of(&[a, b]),
                height: (ha.min(hb) - 0.5).max(4.0),
                heights: vec![],
                source: "street_read".into(),
                filled_by: String::new(),
            });
            wires_added += 1;
        }
    }
    w.ledger.observe("overhead wires linked between poles from street imagery", wires_added);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::ObservedStreet;
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use observe::world::{Edge, Place};
    use serde_json::json;

    #[test]
    fn street_ml_geolocates_signs_poles_and_wires_without_guardrails() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 100.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        let pts = vec![P { x: 0.0, y: -60.0 }, P { x: 0.0, y: 60.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "primary".into(), line: gx::line_of(&pts), half: [Some(4.0), Some(4.0)], ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: pts.clone(), hw: [Some(4.0), Some(4.0)], verge: [Some(1.0), Some(1.0)], walk: [Some(0.0), Some(0.0)], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.carriage = gx::strip(&pts, 4.0, 4.0);
        w.evidence = ByKind::new(vec![
            Claim {
                source: "street_photos".into(),
                unit: String::new(),
                fid: "p1".into(),
                kind: "street_photo".into(),
                geom: Geom::Point(P { x: 2.0, y: -25.0 }),
                attrs: [
                    ("heading".into(), json!(0.0)),
                    ("aspect".into(), json!(1.5)),
                    ("overhead_wires".into(), json!(true)),
                    ("storefront".into(), json!(true)),
                    ("detected_signs".into(), json!([{"cx": 0.72, "cy": 0.45, "w": 0.05, "h": 0.07, "facing": "front", "kind": "speed_limit_sign"}])),
                    ("detected_poles".into(), json!([
                        {"cx": 0.58, "cy": 0.4, "h": 0.35, "kind": "utility_pole"}
                    ])),
                ].into(),
                priority: 0,
                attrs_only: false,
            },
            Claim {
                source: "street_photos".into(),
                unit: String::new(),
                fid: "p2".into(),
                kind: "street_photo".into(),
                geom: Geom::Point(P { x: 2.0, y: 15.0 }),
                attrs: [
                    ("heading".into(), json!(0.0)),
                    ("storefront".into(), json!(true)),
                ].into(),
                priority: 0,
                attrs_only: false,
            },
            Claim {
                source: "street_photos".into(),
                unit: String::new(),
                fid: "p_cam_block".into(),
                kind: "street_photo".into(),
                geom: Geom::Point(P { x: 3.8, y: -15.3 }),
                attrs: [
                    ("heading".into(), json!(0.0)),
                ].into(),
                priority: 0,
                attrs_only: false,
            },
        ]);
        let mut props = vec![
            ObservedProp { kind: "utility_pole".into(), p: [4.5, -20.0], yaw: None, height: Some(9.0), text: None, source: "lidar".into(), attrs: BTreeMap::new() },
            ObservedProp { kind: "utility_pole".into(), p: [4.5, 5.0], yaw: None, height: Some(9.0), text: None, source: "lidar".into(), attrs: BTreeMap::new() },
        ];
        let mut wires = vec![];
        run(&mut w, &mut props, &mut wires).unwrap();
        assert!(!props.iter().any(|p| p.kind == "speed_limit_sign" && p.source == "street_read"));
        assert!(props.iter().any(|p| p.kind == "utility_pole" && p.source == "street_read" && p.height.is_none()));
        assert!(!wires.is_empty());
        assert!(w.area.barriers.iter().all(|b| b.kind != "guard_rail"));
        assert_eq!(w.area.streets[0].attrs.get("storefront_share").map(String::as_str), Some("0.67"));
    }

    #[test]
    fn street_ml_wires_curbed_and_sidewalk_present_without_overwriting() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 100.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        let pts = vec![P { x: 0.0, y: -60.0 }, P { x: 0.0, y: 60.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "residential".into(), line: gx::line_of(&pts), half: [Some(3.5), Some(3.5)], sidewalk_present: [Some(false), None], ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: pts.clone(), hw: [Some(3.5), Some(3.5)], verge: [Some(0.5), Some(0.5)], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.carriage = gx::strip(&pts, 3.5, 3.5);
        w.evidence = ByKind::new(vec![
            Claim {
                source: "street_photos".into(),
                unit: String::new(),
                fid: "c1".into(),
                kind: "street_photo".into(),
                geom: Geom::Point(P { x: 1.5, y: -20.0 }),
                attrs: [
                    ("heading".into(), json!(0.0)),
                    ("road_share".into(), json!(0.30)),
                    ("sidewalk_left".into(), json!(0.40)),
                    ("sidewalk_right".into(), json!(0.35)),
                    ("curb_left".into(), json!(0.18)),
                    ("curb_right".into(), json!(0.20)),
                ].into(),
                priority: 0,
                attrs_only: false,
            },
            Claim {
                source: "street_photos".into(),
                unit: String::new(),
                fid: "c2".into(),
                kind: "street_photo".into(),
                geom: Geom::Point(P { x: 1.5, y: 0.0 }),
                attrs: [
                    ("heading".into(), json!(0.0)),
                    ("road_share".into(), json!(0.28)),
                    ("sidewalk_left".into(), json!(0.32)),
                    ("sidewalk_right".into(), json!(0.42)),
                    ("curb_left".into(), json!(0.14)),
                    ("curb_right".into(), json!(0.16)),
                    ("detected_furniture".into(), json!([
                        {"cx": 0.72, "cy": 0.65, "h": 0.08, "kind": "bench"},
                        {"cx": 0.28, "cy": 0.66, "h": 0.09, "kind": "trash_can"},
                        {"cx": 0.76, "cy": 0.68, "h": 0.07, "kind": "fire_hydrant"}
                    ])),
                ].into(),
                priority: 0,
                attrs_only: false,
            },
        ]);
        let mut props = vec![];
        let mut wires = vec![];
        run(&mut w, &mut props, &mut wires).unwrap();
        assert_eq!(w.area.streets[0].curbed, Some(true));
        assert_eq!(w.area.streets[0].sidewalk_present[0], Some(false));
        assert_eq!(w.area.streets[0].sidewalk_present[1], Some(true));
        assert_eq!(w.area.streets[0].attr_sources.get("curbed").map(String::as_str), Some("street_read"));
        assert_eq!(w.area.streets[0].attr_sources.get("sidewalk_right").map(String::as_str), Some("street_read"));
        assert!(props.iter().any(|p| p.kind == "bench" && p.source == "street_read"));
        assert!(props.iter().any(|p| p.kind == "trash_can" && p.source == "street_read"));
        assert!(props.iter().any(|p| p.kind == "fire_hydrant" && p.source == "street_read"));
    }

    #[test]
    fn street_ml_single_frame_high_conf_voting_and_road_offset_dedup() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 100.0, label: "t2".into() }, ByKind::default(), vec![], Ledger::default());
        let pts = vec![P { x: 0.0, y: -60.0 }, P { x: 0.0, y: 60.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "secondary".into(), line: gx::line_of(&pts), half: [Some(4.0), Some(4.0)], ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: pts.clone(), hw: [Some(4.0), Some(4.0)], verge: [Some(1.0), Some(1.0)], walk: [Some(1.5), Some(1.5)], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.carriage = gx::strip(&pts, 4.0, 4.0);
        w.evidence = ByKind::new(vec![
            Claim {
                source: "street_photos".into(),
                unit: String::new(),
                fid: "s1".into(),
                kind: "street_photo".into(),
                geom: Geom::Point(P { x: 1.5, y: -20.0 }),
                attrs: [
                    ("heading".into(), json!(60.0)),
                    ("aspect".into(), json!(1.5)),
                    ("road_share".into(), json!(0.18)),
                    ("lane_marking_colour".into(), json!("yellow")),
                    ("sidewalk_right".into(), json!(0.30)),
                    ("curb_right".into(), json!(0.14)),
                    ("detected_furniture".into(), json!([
                        {"cx": 0.72, "cy": 0.65, "h": 0.08, "kind": "bench"},
                        {"cx": 0.78, "cy": 0.65, "h": 0.09, "kind": "bollard"}
                    ])),
                ].into(),
                priority: 0,
                attrs_only: false,
            },
        ]);
        let mut props = vec![
            ObservedProp { kind: "bench".into(), p: [7.0, -17.0], yaw: None, height: Some(0.85), text: None, source: "municipal".into(), attrs: BTreeMap::new() },
            ObservedProp { kind: "bench".into(), p: [7.0, -12.0], yaw: None, height: Some(0.85), text: None, source: "municipal".into(), attrs: BTreeMap::new() },
        ];
        let mut wires = vec![];
        run(&mut w, &mut props, &mut wires).unwrap();
        assert_eq!(w.area.streets[0].curbed, Some(true));
        assert_eq!(w.area.streets[0].sidewalk_present[1], Some(true));
        assert_eq!(w.area.streets[0].lanes, Some(2));
        assert_eq!(props.iter().filter(|p| p.kind == "bench").count(), 2);
        assert_eq!(props.iter().filter(|p| p.kind == "bollard").count(), 1);
    }

    #[test]
    fn street_ml_steps_clear_of_wide_carriage_and_overrides_occluded_imagery_sidewalk() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 100.0, label: "t3".into() }, ByKind::default(), vec![], Ledger::default());
        let pts = vec![P { x: 0.0, y: -60.0 }, P { x: 0.0, y: 60.0 }];
        let mut st = ObservedStreet { id: 0, class: "residential".into(), line: gx::line_of(&pts), half: [Some(3.5), Some(3.5)], sidewalk_present: [Some(false), Some(false)], sidewalk: [Some(0.0), Some(0.0)], ..Default::default() };
        st.attr_sources.insert("sidewalk_left".into(), "osm".into());
        st.attr_sources.insert("sidewalk_right".into(), "imagery".into());
        w.area.streets.push(st);
        w.net.edges.push(Edge { street: 0, pts: pts.clone(), hw: [Some(3.5), Some(3.5)], verge: [None, None], walk: [Some(0.0), Some(0.0)], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.carriage = gx::strip(&pts, 4.5, 4.5);
        w.evidence = ByKind::new(vec![
            Claim {
                source: "street_photos".into(),
                unit: String::new(),
                fid: "p1".into(),
                kind: "street_photo".into(),
                geom: Geom::Point(P { x: 1.5, y: -20.0 }),
                attrs: [
                    ("heading".into(), json!(0.0)),
                    ("aspect".into(), json!(1.5)),
                    ("road_share".into(), json!(0.22)),
                    ("sidewalk_left".into(), json!(0.25)),
                    ("sidewalk_right".into(), json!(0.22)),
                    ("curb_right".into(), json!(0.10)),
                    ("detected_signs".into(), json!([{"cx": 0.72, "cy": 0.45, "w": 0.05, "h": 0.07, "facing": "front", "kind": "street_name_sign"}])),
                ].into(),
                priority: 0,
                attrs_only: false,
            },
            Claim {
                source: "street_photos".into(),
                unit: String::new(),
                fid: "p2".into(),
                kind: "street_photo".into(),
                geom: Geom::Point(P { x: 1.5, y: 0.0 }),
                attrs: [
                    ("heading".into(), json!(0.0)),
                    ("aspect".into(), json!(1.5)),
                    ("road_share".into(), json!(0.20)),
                    ("sidewalk_left".into(), json!(0.24)),
                    ("sidewalk_right".into(), json!(0.20)),
                    ("curb_right".into(), json!(0.08)),
                ].into(),
                priority: 0,
                attrs_only: false,
            },
        ]);
        let mut props = vec![];
        let mut wires = vec![];
        run(&mut w, &mut props, &mut wires).unwrap();
        assert_eq!(w.area.streets[0].sidewalk_present[0], Some(false));
        assert_eq!(w.area.streets[0].sidewalk_present[1], Some(true));
        assert_eq!(w.area.streets[0].sidewalk[1], None);
        assert_eq!(w.area.streets[0].attr_sources.get("sidewalk_right").map(String::as_str), Some("street_read"));
        let sign = props.iter().find(|p| p.kind == "street_name_sign").expect("street_name_sign preserved and placed clear of wide carriage");
        assert!(sign.p[0].abs() >= 4.5);
        assert_eq!(sign.height, None);
    }
}
