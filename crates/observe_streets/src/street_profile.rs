use map::claims::matches;
use map::gx::{self, P};
use observe::cover::Cover;
use observe::world::World;
use anyhow::Result;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::BTreeMap;

fn default_sample_step() -> f64 { 0.5 }
fn default_max_stations() -> usize { 24 }
fn default_min_edge() -> f64 { 4.0 }
fn default_verge_min() -> f64 { 0.8 }
fn default_kerb_step() -> [f64; 2] { [0.06, 0.30] }

#[derive(Deserialize)]
struct Def {
    paved: Vec<String>,
    brightness: String,
    min_step: f64,
    carriage_class: String,
    walk_class: String,
    open: Vec<String>,
    hiding: Vec<String>,
    step: f64,
    end_skip: f64,
    max_out: f64,
    half_valid: [f64; 2],
    walk_valid: [f64; 2],
    absent_reach: f64,
    min_stations: usize,
    decide_share: f64,
    conflict_m: f64,
    max_extra: f64,
    #[serde(default = "default_sample_step")]
    sample_step: f64,
    #[serde(default = "default_max_stations")]
    max_stations: usize,
    #[serde(default = "default_min_edge")]
    min_edge: f64,
    #[serde(default = "default_verge_min")]
    verge_min: f64,
    #[serde(default = "default_kerb_step")]
    kerb_step: [f64; 2],
    kerb: Kerb,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kerb {
    lines: String,
    area_kind: String,
    carriage_types: String,
    walk_types: String,
    parallel_cos: f64,
    agree_share: f64,
    agree_min: f64,
    walk_gap: f64,
}

fn no_sidewalk_class(class: &str) -> bool {
    class.starts_with("motorway")
        || class == "trunk"
        || class == "link"
        || class.ends_with("_link")
        || class == "parking_aisle"
        || class == "driveway"
}

fn kerb_stations_for(total: f64, d: &Def) -> Vec<f64> {
    let end_skip = 10.0f64.min(total * 0.15);
    let step = 3.0f64;
    if total < 2.0 * end_skip + step {
        return stations_for(total, d);
    }
    let mut out = vec![];
    let mut s = end_skip;
    while s <= total - end_skip {
        out.push(s);
        s += step;
    }
    out
}

fn stations_for(total: f64, d: &Def) -> Vec<f64> {
    if total <= d.min_edge {
        return vec![];
    }
    let end_skip = d.end_skip.min(total * 0.15);
    let usable = (total - 2.0 * end_skip).max(0.0);
    let max_st = d.max_stations.max(1);
    let step_along = (usable / (max_st - 1).max(1) as f64).max(d.step);
    if usable >= step_along {
        let n = (usable / step_along).floor() as usize;
        (0..=n).take(max_st).map(|k| end_skip + k as f64 * step_along).collect()
    } else if usable >= 2.0 {
        vec![end_skip, total - end_skip]
    } else {
        vec![total * 0.5]
    }
}

fn min_stations_for(total: f64) -> usize {
    if total >= 10.0 {
        2
    } else {
        1
    }
}

fn max_half_for(st: &map::area::ObservedStreet, d: &Def, widths: &map::street::StreetWidths) -> f64 {
    let by_class = widths.max_half(&st.class).unwrap_or(d.half_valid[1]);
    let by_lanes = st.lanes.map(|n| ((n as f64 * 0.5) * 4.2 + 2.5).clamp(d.half_valid[0], d.half_valid[1]));
    by_lanes.map_or(by_class, |l| l.min(by_class)).clamp(d.half_valid[0], d.half_valid[1])
}

fn clamp_building_clearance(w: &mut World, d: &Def) {
    if w.bld.is_empty() {
        return;
    }
    let bld_boxes = gx::PolyBoxes::from_iter(w.bld.iter().flat_map(|b| b.poly.0.iter()));
    let mut bld_idx = gx::SegIndex::new();
    for (bi, b) in w.bld.iter().enumerate() {
        bld_idx.add_mp(&b.poly, bi);
    }
    let reach = d.half_valid[1] + d.walk_valid[1] + 5.0;
    for ei in 0..w.net.edges.len() {
        let e = &w.net.edges[ei];
        if e.bridge {
            continue;
        }
        let total = gx::length(&e.pts);
        if total <= gx::gd().eps_len {
            continue;
        }
        let n_st = ((total / d.step).ceil() as usize).clamp(2, d.max_stations.max(2));
        let mut hits: [Vec<f64>; 2] = [vec![], vec![]];
        for i in 0..=n_st {
            let s = total * i as f64 / n_st as f64;
            let (p, t) = gx::along(&e.pts, s);
            if bld_boxes.contains_pt(p) {
                continue;
            }
            for (k, h) in hits.iter_mut().enumerate() {
                let n = if k == 0 { gx::perp(t) } else { gx::mul(gx::perp(t), -1.0) };
                if let Some((dist, _)) = bld_idx.ray(p, n, reach) {
                    h.push(dist);
                }
            }
        }
        let st = &mut w.area.streets[e.street];
        let e = &mut w.net.edges[ei];
        for (k, h) in hits.iter_mut().enumerate() {
            if h.len() < 2 {
                continue;
            }
            h.sort_by(|a, b| a.total_cmp(b));
            let clear = h[h.len() / 5];
            let Some(mut hw_k) = e.hw[k] else { continue };
            if hw_k > clear {
                hw_k = clear.max(1.0);
                e.hw[k] = Some(hw_k);
                st.attr_sources.insert(format!("half_{}", if k == 0 { "left" } else { "right" }), "building_clamp".into());
            }
            let avail = (clear - hw_k).max(0.0);
            if e.verge[k].unwrap_or(0.0) + e.walk[k].unwrap_or(0.0) > avail {
                let wk = e.walk[k].unwrap_or(0.0);
                if wk > 0.0 {
                    let side_name = if k == 0 { "left" } else { "right" };
                    let is_stated = st.attr_sources.get(&format!("sidewalk_{side_name}")).is_some_and(|s| s == "osm" || s == "sidewalk_area");
                    if !is_stated {
                        let vg = e.verge[k].unwrap_or(0.0);
                        let new_vg = vg.min((avail - d.walk_valid[0]).max(0.0));
                        let rem = (avail - new_vg).max(0.0);
                        e.verge[k] = Some(new_vg);
                        if rem >= d.walk_valid[0] {
                            e.walk[k] = Some(rem.min(wk));
                        } else {
                            e.walk[k] = Some(0.0);
                            e.verge[k] = Some(0.0);
                            st.sidewalk_present[k] = Some(false);
                        }
                    }
                } else {
                    e.verge[k] = Some(avail);
                }
            }
        }
        st.half = e.hw;
        st.verge = e.verge;
        st.sidewalk = e.walk;
        e.curbed = st.curbed;
    }
}

fn first_cross(p: P, n: P, t: P, max: f64, cos: f64, segs: &[(P, P, usize)], from: f64) -> Option<(f64, usize)> {
    let q = gx::add(p, gx::mul(n, max));
    segs.iter()
        .filter(|(a, b, _)| gx::dot(gx::norm(gx::sub(*b, *a)), t).abs() >= cos)
        .filter_map(|(a, b, tag)| gx::seg_cross(p, q, *a, *b).map(|(u, _)| (u * max, *tag)))
        .filter(|x| x.0 > from)
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

fn agreed(v: &mut Vec<f64>, d: &Def, min_st: usize) -> Option<f64> {
    if v.len() < min_st {
        return None;
    }
    let m = map::median(v).unwrap_or(0.0);
    let ok = v.iter().filter(|x| (**x - m).abs() <= (m * d.kerb.agree_share).max(d.kerb.agree_min)).count();
    (ok as f64 >= d.decide_share * v.len() as f64).then_some(m)
}

fn from_kerbs(w: &mut World, d: &Def) -> (Vec<[bool; 2]>, Vec<[bool; 2]>) {
    let ne = w.net.edges.len();
    let (mut got_w, mut got_p) = (vec![[false; 2]; ne], vec![[false; 2]; ne]);
    let mut segs: Vec<(P, P, usize)> = vec![];
    let mut walk_areas: Vec<geo::MultiPolygon> = vec![];
    let push_ring = |segs: &mut Vec<(P, P, usize)>, r: &geo::LineString, tag: usize| {
        for s in r.0.windows(2) {
            segs.push((s[0], s[1], tag));
        }
    };
    let (mut kerb_lines, mut carriage_areas) = (0, 0);
    for c in w.facts.get("barrier") {
        if matches(c.s("type"), &d.kerb.lines) {
            if let Some(l) = c.line() {
                kerb_lines += 1;
                for s in l.windows(2) {
                    segs.push((s[0], s[1], 0));
                }
            }
        }
    }
    for c in w.facts.get(&d.kerb.area_kind) {
        let Some(a) = c.area() else { continue };
        let carriage = matches(c.s("type"), &d.kerb.carriage_types);
        let walk = matches(c.s("type"), &d.kerb.walk_types);
        if !carriage && !walk {
            continue;
        }
        carriage_areas += carriage as usize;
        if walk {
            walk_areas.push(a.clone());
        }
        for p in &a.0 {
            for r in std::iter::once(p.exterior()).chain(p.interiors()) {
                push_ring(&mut segs, r, if carriage { 0 } else { 1 });
            }
        }
    }
    w.ledger.observe("kerb lines mapped", kerb_lines);
    w.ledger.observe("carriageway areas mapped (area:highway)", carriage_areas);
    w.ledger.observe("sidewalk areas mapped (area:highway)", walk_areas.len());
    if segs.is_empty() {
        return (got_w, got_p);
    }
    let walks = gx::union_all(&walk_areas);
    let (mut widths, mut walks_n, mut conflicts) = (0, 0, 0);
    for ei in 0..ne {
        let e = &w.net.edges[ei];
        let total = gx::length(&e.pts);
        let stations = kerb_stations_for(total, d);
        if stations.is_empty() {
            continue;
        }
        let min_st = if total >= 23.0 { d.min_stations.max(4) } else { min_stations_for(total).max(2) };
        let reach = d.half_valid[1];
        let (lo, hi) = e.pts.iter().fold((P { x: f64::MAX, y: f64::MAX }, P { x: f64::MIN, y: f64::MIN }), |(lo, hi), p| {
            (P { x: lo.x.min(p.x), y: lo.y.min(p.y) }, P { x: hi.x.max(p.x), y: hi.y.max(p.y) })
        });
        let far = reach + d.max_out;
        let mine: Vec<(P, P, usize)> = segs
            .iter()
            .filter(|(a, b, _)| a.x.max(b.x) >= lo.x - far && a.x.min(b.x) <= hi.x + far && a.y.max(b.y) >= lo.y - far && a.y.min(b.y) <= hi.y + far)
            .copied()
            .collect();
        if !mine.iter().any(|s| s.2 == 0) {
            continue;
        }
        let kerbs: Vec<_> = mine.iter().filter(|s| s.2 == 0).copied().collect();
        let walk_segs: Vec<_> = mine.iter().filter(|s| s.2 == 1).copied().collect();
        let mut half: [Vec<f64>; 2] = [vec![], vec![]];
        let mut walk: [Vec<(f64, f64)>; 2] = [vec![], vec![]];
        for &s in &stations {
            let (p, t) = gx::along(&e.pts, s);
            for k in 0..2 {
                let n = if k == 0 { gx::perp(t) } else { gx::mul(gx::perp(t), -1.0) };
                let Some((h, _)) = first_cross(p, n, t, reach, d.kerb.parallel_cos, &kerbs, 0.0) else { continue };
                half[k].push(h);
                if let Some((a, _)) = first_cross(p, n, t, h + d.kerb.walk_gap, d.kerb.parallel_cos, &walk_segs, h - d.kerb.walk_gap) {
                    let inside = geo::Contains::contains(&walks, &geo::Point(gx::add(p, gx::mul(n, a + gx::gd().eps_len.sqrt()))));
                    if inside {
                        if let Some((b, _)) = first_cross(p, n, t, a + d.walk_valid[1] + d.step, d.kerb.parallel_cos, &walk_segs, a + gx::gd().eps_len.sqrt()) {
                            walk[k].push(((a - h).max(0.0), b - a));
                        }
                    }
                }
            }
        }
        let st = &mut w.area.streets[e.street];
        let e = &mut w.net.edges[ei];
        for k in 0..2 {
            let name = if k == 0 { "left" } else { "right" };
            if let Some(h) = agreed(&mut half[k], d, min_st).filter(|h| *h >= d.half_valid[0] && *h <= d.half_valid[1]) {
                if let Some(prev) = e.hw[k] {
                    if (prev - h).abs() > d.conflict_m {
                        w.ledger.conflicts.push(format!("street {} ({}) {name}: stated half-width {:.1} m, mapped kerb {:.1} m; the kerb is kept", st.id, st.name.as_deref().unwrap_or(""), prev, h));
                        conflicts += 1;
                    }
                }
                e.hw[k] = Some(h);
                e.kerb_seen[k] = true;
                st.attr_sources.insert(format!("half_{name}"), "kerb".into());
                got_w[ei][k] = true;
                widths += 1;
            }
            let no_walk = no_sidewalk_class(&st.class);
            let mut ws: Vec<f64> = walk[k].iter().map(|x| x.1).collect();
            if !no_walk {
                if let Some(wk) = agreed(&mut ws, d, min_st).filter(|x| *x >= d.walk_valid[0] && *x <= d.walk_valid[1]) {
                    let mut vs: Vec<f64> = walk[k].iter().map(|x| x.0).collect();
                    e.walk[k] = Some(wk);
                    e.verge[k] = Some(map::median(&mut vs).unwrap_or(0.0));
                    st.sidewalk_present[k] = Some(true);
                    st.attr_sources.insert(format!("sidewalk_{name}"), "sidewalk_area".into());
                    got_p[ei][k] = true;
                    walks_n += 1;
                }
            }
        }
        if e.kerb_seen[0] || e.kerb_seen[1] {
            if st.curbed.is_none() {
                st.curbed = Some(true);
                st.attr_sources.insert("curbed".into(), "kerb".into());
            }
            e.curbed = st.curbed;
        }
        st.half = e.hw;
        st.verge = e.verge;
        st.sidewalk = e.walk;
        e.curbed = st.curbed;
    }
    w.ledger.observe("street sides whose carriageway edge is a mapped kerb or carriageway area", widths);
    w.ledger.observe("street sides whose sidewalk is a mapped sidewalk area", walks_n);
    w.ledger.observe("stated street widths a mapped kerb disagrees with (the kerb kept)", conflicts);
    (got_w, got_p)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BinCls {
    Paved,
    WalkSurf,
    Verge,
    Building,
    Apron,
    Occluded,
    Other,
}

impl BinCls {
    fn is_hard(self) -> bool {
        matches!(self, BinCls::Paved | BinCls::WalkSurf)
    }
}

#[derive(Default)]
struct Side {
    half: Vec<f64>,
    walk: Vec<(f64, f64)>,
    verge_only: Vec<f64>,
    none: usize,
    read: usize,
    kerb_yes: usize,
    kerb_no: usize,
    kerb_tot: usize,
}

fn cover_eff_at<'a>(cov: &'a Cover, p: P) -> (Option<&'a str>, Option<&'a str>) {
    let i = ((p.x - cov.x0) / cov.cell).floor();
    let j = ((p.y - cov.y0) / cov.cell).floor();
    if i < 0.0 || j < 0.0 || (i as usize) >= cov.nx || (j as usize) >= cov.ny {
        return (None, None);
    }
    let idx = j as usize * cov.nx + i as usize;
    let raw = cov.names[cov.class[idx] as usize].as_str();
    let under = if raw == "tree" {
        let u = cov.names[cov.under[idx] as usize].as_str();
        if u != "unknown" && u != "tree" { u } else { raw }
    } else {
        raw
    };
    (Some(raw), Some(under))
}

fn step_split(lum: &[Option<f64>], cls: &[BinCls], dr: f64, d: &Def) -> Option<(usize, usize)> {
    let k0 = ((d.half_valid[0] / dr).ceil() as usize).max(1);
    let (wmin, wmax) = ((d.walk_valid[0] / dr).ceil() as usize, (d.walk_valid[1] / dr).floor() as usize);
    let mut sum = 0.0;
    for k in 0..lum.len() {
        let v = lum[k]?;
        if k >= k0 {
            let inner = sum / k as f64;
            let run = lum[k..]
                .iter()
                .zip(cls[k..].iter())
                .take_while(|(x, c)| c.is_hard() && x.is_some_and(|x| x >= inner + d.min_step / 2.0))
                .count();
            if run >= wmin && run <= wmax {
                let mb = lum[k..k + run].iter().map(|x| x.unwrap()).sum::<f64>() / run as f64;
                if mb - inner >= d.min_step {
                    return Some((k, run));
                }
            }
        }
        sum += v;
    }
    None
}

fn class_split(cls: &[BinCls], dr: f64, d: &Def) -> Option<(usize, usize, bool)> {
    let k0 = ((d.half_valid[0] / dr).ceil() as usize).max(1);
    let (wmin, wmax) = ((d.walk_valid[0] / dr).ceil() as usize, (d.walk_valid[1] / dr).floor() as usize);
    for k in k0..cls.len() {
        if cls[k] != BinCls::WalkSurf {
            continue;
        }
        let paved_in = cls[..k].iter().filter(|c| **c == BinCls::Paved).count();
        if paved_in * 2 < k {
            return None;
        }
        let run = cls[k..].iter().take_while(|c| **c == BinCls::WalkSurf).count();
        if run >= wmin {
            return Some((k, run, run <= wmax));
        }
    }
    None
}

fn detect_kerb_step(z: &[Option<f64>], k: usize, dr: f64, range: [f64; 2]) -> Option<f64> {
    if k < 2 || k + 2 >= z.len() {
        return None;
    }
    let inner_pts: Vec<(usize, f64)> = (0..=k).filter_map(|i| z[i].map(|v| (i, v))).collect();
    if inner_pts.len() < 3 {
        return None;
    }
    let first = inner_pts[0];
    let last = inner_pts[inner_pts.len() - 1];
    let span = ((last.0 - first.0) as f64 * dr).max(dr);
    let slope = ((last.1 - first.1) / span).clamp(-0.12, 0.12);
    let pre: Vec<(usize, f64)> = (k.saturating_sub(2)..=k).filter_map(|i| z[i].map(|v| (i, v))).collect();
    let post: Vec<(usize, f64)> = (k + 1..=(k + 3).min(z.len() - 1)).filter_map(|i| z[i].map(|v| (i, v))).collect();
    if pre.len() < 2 || post.len() < 2 {
        return None;
    }
    let pre_max_step = pre.windows(2).map(|w| (w[1].1 - w[0].1 - slope * (w[1].0 - w[0].0) as f64 * dr).abs()).fold(0.0f64, f64::max);
    let post_max_step = post.windows(2).map(|w| (w[1].1 - w[0].1 - slope * (w[1].0 - w[0].0) as f64 * dr).abs()).fold(0.0f64, f64::max);
    if pre_max_step > 0.06 || post_max_step > 0.08 {
        return None;
    }
    let ref_x = k as f64 + 0.5;
    let z_in = pre.iter().map(|&(i, v)| v + slope * (ref_x - i as f64) * dr).sum::<f64>() / pre.len() as f64;
    let z_out = post.iter().map(|&(i, v)| v - slope * (i as f64 - ref_x) * dr).sum::<f64>() / post.len() as f64;
    let dz = z_out - z_in;
    (dz >= range[0] && dz <= range[1]).then_some(dz)
}

fn lidar_split(z_dtm: &[Option<f64>], h_lid: &[Option<f64>], cls: &[BinCls], dr: f64, d: &Def, reach: f64) -> Option<(usize, usize)> {
    let k0 = ((d.half_valid[0] / dr).ceil() as usize).max(2);
    let (wmin, wmax) = ((d.walk_valid[0] / dr).ceil() as usize, (d.walk_valid[1] / dr).floor() as usize);
    let mut best: Option<(f64, usize, usize)> = None;
    for k in k0..cls.len().saturating_sub(2) {
        if (k as f64 + 0.5) * dr > reach {
            break;
        }
        if !cls[..=k].iter().any(|c| c.is_hard()) {
            continue;
        }
        let dz = detect_kerb_step(z_dtm, k, dr, d.kerb_step).or_else(|| {
            let pre_h = z_level(h_lid, k.saturating_sub(2), k)?;
            let post_h = z_level(h_lid, k + 1, (k + 2).min(h_lid.len() - 1))?;
            let dh = post_h - pre_h;
            (pre_h < 0.06 && dh >= d.kerb_step[0] && dh <= d.kerb_step[1]).then_some(dh)
        });
        let Some(step_dz) = dz else { continue };
        let run = cls[k + 1..].iter().take_while(|c| c.is_hard()).count();
        if run >= wmin && run <= wmax && (k + 1 + run == cls.len() || !cls[k + 1 + run].is_hard()) {
            if best.is_none_or(|b| step_dz > b.0) {
                best = Some((step_dz, k, run));
            }
        }
    }
    best.map(|(_, k, run)| (k, run))
}

fn z_level(v: &[Option<f64>], a: usize, b: usize) -> Option<f64> {
    let vals: Vec<f64> = (a..=b).filter_map(|i| *v.get(i)?).collect();
    (!vals.is_empty()).then(|| vals.iter().sum::<f64>() / vals.len() as f64)
}

fn continues(a: &[P], b: &[P], snap: f64, min_cos: f64) -> bool {
    if a.len() < 2 || b.len() < 2 {
        return false;
    }
    let ends = |pts: &[P]| [(pts[0], gx::norm(gx::sub(pts[0], pts[1]))), (pts[pts.len() - 1], gx::norm(gx::sub(pts[pts.len() - 1], pts[pts.len() - 2])))];
    for (pa, da) in ends(a) {
        for (pb, db) in ends(b) {
            if gx::dist(pa, pb) <= snap && -(da.x * db.x + da.y * db.y) >= min_cos {
                return true;
            }
        }
    }
    false
}

fn propagate_continuations(w: &mut World) -> (usize, usize) {
    let ne = w.net.edges.len();
    let mut adj: Vec<Vec<usize>> = vec![vec![]; ne];
    for i in 0..ne {
        if w.net.edges[i].bridge || w.area.streets[w.net.edges[i].street].context {
            continue;
        }
        for j in (i + 1)..ne {
            if w.net.edges[j].bridge || w.area.streets[w.net.edges[j].street].context {
                continue;
            }
            let si = &w.area.streets[w.net.edges[i].street];
            let sj = &w.area.streets[w.net.edges[j].street];
            if si.class != sj.class || si.oneway != sj.oneway || si.lanes.zip(sj.lanes).is_some_and(|(a, b)| a != b) {
                continue;
            }
            let same_name = match (&si.name, &sj.name) {
                (Some(a), Some(b)) => a == b,
                (None, None) => matches!(si.class.as_str(), "residential" | "unclassified" | "tertiary" | "service"),
                _ => false,
            };
            if same_name && continues(&w.net.edges[i].pts, &w.net.edges[j].pts, 1.0, 0.85) {
                adj[i].push(j);
                adj[j].push(i);
            }
        }
    }
    let (mut copied_w, mut copied_p) = (0usize, 0usize);
    for pass in 0..2 {
        let can_src_w: Vec<[bool; 2]> = w.net.edges.iter().map(|e| {
            let st = &w.area.streets[e.street];
            [
                e.hw[0].is_some() && (pass > 0 || !st.attr_sources.get("half_left").is_some_and(|s| s == "continuation")),
                e.hw[1].is_some() && (pass > 0 || !st.attr_sources.get("half_right").is_some_and(|s| s == "continuation")),
            ]
        }).collect();
        let can_src_p: Vec<[bool; 2]> = w.net.edges.iter().map(|e| {
            let st = &w.area.streets[e.street];
            [
                st.sidewalk_present[0].is_some() && (pass > 0 || !st.attr_sources.get("sidewalk_left").is_some_and(|s| s == "continuation")),
                st.sidewalk_present[1].is_some() && (pass > 0 || !st.attr_sources.get("sidewalk_right").is_some_and(|s| s == "continuation")),
            ]
        }).collect();
        for ei in 0..ne {
            if adj[ei].is_empty() {
                continue;
            }
            let no_walk = no_sidewalk_class(&w.area.streets[w.net.edges[ei].street].class);
            let mut add_hw = [None; 2];
            let mut add_walk = [None; 2];
            let mut add_verge = [None; 2];
            let mut add_pres = [None; 2];
            for k in 0..2 {
                if w.net.edges[ei].hw[k].is_none() {
                    let mut hs: Vec<f64> = adj[ei].iter().filter(|&&nb| can_src_w[nb][k]).filter_map(|&nb| w.net.edges[nb].hw[k]).collect();
                    if !hs.is_empty() {
                        let m = map::median(&mut hs).unwrap_or(0.0);
                        let other_ok = w.net.edges[ei].hw[1 - k].is_none_or(|o| (o - m).abs() <= 2.5);
                        if other_ok {
                            add_hw[k] = Some(m);
                        }
                    }
                }
                if !no_walk && w.area.streets[w.net.edges[ei].street].sidewalk_present[k].is_none() {
                    let pres_vals: Vec<bool> = adj[ei].iter().filter(|&&nb| can_src_p[nb][k]).filter_map(|&nb| w.area.streets[w.net.edges[nb].street].sidewalk_present[k]).collect();
                    if !pres_vals.is_empty() && pres_vals.iter().all(|&b| b == pres_vals[0]) {
                        add_pres[k] = Some(pres_vals[0]);
                        if pres_vals[0] {
                            let mut ws: Vec<f64> = adj[ei].iter().filter(|&&nb| can_src_p[nb][k]).filter_map(|&nb| w.net.edges[nb].walk[k].filter(|x| *x > 0.0)).collect();
                            let mut vs: Vec<f64> = adj[ei].iter().filter(|&&nb| can_src_p[nb][k]).filter_map(|&nb| w.net.edges[nb].verge[k]).collect();
                            if !ws.is_empty() {
                                add_walk[k] = map::median(&mut ws);
                            }
                            if !vs.is_empty() {
                                add_verge[k] = map::median(&mut vs);
                            }
                        } else {
                            add_walk[k] = Some(0.0);
                            add_verge[k] = Some(0.0);
                        }
                    }
                }
            }
            let st_idx = w.net.edges[ei].street;
            for k in 0..2 {
                let name = if k == 0 { "left" } else { "right" };
                if let Some(h) = add_hw[k] {
                    w.net.edges[ei].hw[k] = Some(h);
                    w.area.streets[st_idx].half[k] = Some(h);
                    w.area.streets[st_idx].attr_sources.insert(format!("half_{name}"), "continuation".into());
                    copied_w += 1;
                }
                if let Some(p) = add_pres[k] {
                    w.area.streets[st_idx].sidewalk_present[k] = Some(p);
                    w.area.streets[st_idx].attr_sources.insert(format!("sidewalk_{name}"), "continuation".into());
                    if let Some(wk) = add_walk[k] {
                        w.net.edges[ei].walk[k] = Some(wk);
                        w.area.streets[st_idx].sidewalk[k] = Some(wk);
                    }
                    if let Some(vg) = add_verge[k] {
                        w.net.edges[ei].verge[k] = Some(vg);
                        w.area.streets[st_idx].verge[k] = Some(vg);
                    }
                    copied_p += 1;
                }
            }
        }
    }
    (copied_w, copied_p)
}

fn luma_at_pt(cov: Option<&Cover>, ortho_rgb: Option<(&map::raster::Raster, usize, usize, usize)>, brightness: &str, q: P) -> Option<f64> {
    if let Some(c) = cov {
        if let Some(v) = c.layer(brightness, q) {
            return Some(v as f64);
        }
    }
    ortho_rgb.and_then(|(r, ri, gi, bi)| {
        Some((r.at(ri, q)? as f64 + r.at(gi, q)? as f64 + r.at(bi, q)? as f64) / 3.0)
    })
}

fn detect_centre_markings(w: &mut World, d: &Def) {
    let ortho_rgb = w.raster("ortho").and_then(|r| Some((r, r.band("red")?, r.band("green")?, r.band("blue")?)));
    let cov_ref = w.cover.as_ref();
    let luma_at = |q: P| luma_at_pt(cov_ref, ortho_rgb, &d.brightness, q);
    let mut centre_mark_st: BTreeMap<usize, bool> = BTreeMap::new();
    for (ei, e) in w.net.edges.iter().enumerate() {
        let st_ref = &w.area.streets[e.street];
        if e.shared
            || e.bridge
            || st_ref.context
            || st_ref.oneway.is_some()
            || matches!(st_ref.class.as_str(), "motorway" | "link" | "parking_aisle" | "driveway" | "alley" | "pedestrian" | "living_street")
        {
            continue;
        }
        let total = gx::length(&e.pts);
        let sts = stations_for(total, d);
        if sts.len() < 2 {
            continue;
        }
        let is_dual_pair = w.net.edges.iter().enumerate().any(|(ej, o)| {
            let os = &w.area.streets[o.street];
            ej != ei
                && o.street != e.street
                && !os.context
                && os.class == st_ref.class
                && matches!(st_ref.class.as_str(), "primary" | "trunk" | "motorway" | "secondary")
                && os.name.is_some()
                && os.name == st_ref.name
                && gx::line_dist(gx::along(&e.pts, total * 0.5).0, &o.pts) <= 28.0
        });
        if is_dual_pair {
            continue;
        }
        let (mut hits, mut valid) = (0usize, 0usize);
        for &s in &sts {
            let (p, t) = gx::along(&e.pts, s);
            if !w.in_bounds(p) {
                continue;
            }
            let n = gx::perp(t);
            let mut ref_l = vec![];
            let mut ref_y = vec![];
            for dx in [-2.0, -1.5, 1.5, 2.0] {
                let q = gx::add(p, gx::mul(n, dx));
                if let Some(lm) = luma_at(q) {
                    ref_l.push(lm);
                }
                if let Some((r, ri, gi, bi)) = ortho_rgb {
                    if let (Some(rv), Some(gv), Some(bv)) = (r.at(ri, q), r.at(gi, q), r.at(bi, q)) {
                        ref_y.push((rv as f64 + gv as f64) * 0.5 - bv as f64);
                    }
                }
            }
            if ref_l.len() < 2 {
                continue;
            }
            valid += 1;
            let rl = map::median(&mut ref_l).unwrap_or(0.0);
            let ry = if ref_y.len() >= 2 { map::median(&mut ref_y) } else { None };
            let hit = [-0.4, -0.2, 0.0, 0.2, 0.4].iter().any(|&dx| {
                let q = gx::add(p, gx::mul(n, dx));
                let lum_ok = luma_at(q).is_some_and(|lm| lm >= rl + 16.0);
                let yel_ok = ry.is_some_and(|base_y| {
                    ortho_rgb.is_some_and(|(r, ri, gi, bi)| {
                        r.at(ri, q).zip(r.at(gi, q)).zip(r.at(bi, q)).is_some_and(|((rv, gv), bv)| ((rv as f64 + gv as f64) * 0.5 - bv as f64) >= base_y + 14.0)
                    })
                });
                lum_ok || yel_ok
            });
            if hit {
                hits += 1;
            }
        }
        if valid >= 2 && hits >= 2 && hits * 2 >= valid {
            centre_mark_st.insert(e.street, true);
        }
    }
    let mut oneway_mark = 0usize;
    for st in &mut w.area.streets {
        if st.context
            || st.shared
            || st.oneway.is_some()
            || matches!(st.class.as_str(), "motorway" | "link" | "parking_aisle" | "driveway" | "alley" | "pedestrian" | "living_street")
        {
            continue;
        }
        let ortho_c = centre_mark_st.get(&st.id).copied() == Some(true) && st.lanes.unwrap_or(2) <= 4;
        if ortho_c {
            st.oneway = Some(false);
            st.attr_sources.insert("oneway".into(), "markings".into());
            oneway_mark += 1;
        }
    }
    w.ledger.observe("undivided streets inferred two-way from centreline markings", oneway_mark);
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("street_profile")?;
    let (kerb_w, kerb_p) = from_kerbs(w, &d);
    crate::prop::street_ml::vote_road_sides(w);
    let cov = w.cover.clone();
    let seg_r = w.raster("seg_ortho").and_then(|r| Some((r, r.band("class")?)));
    let lidar_r = w.raster("lidar").and_then(|r| {
        let hb = r.band("height");
        let db = r.band("dtm");
        (hb.is_some() || db.is_some()).then_some((r, hb, db))
    });
    if cov.is_none() && seg_r.is_none() && lidar_r.is_none() {
        clamp_building_clearance(w, &d);
        w.ledger.gap("street cross-sections from imagery", "no aerial cover, seg_ortho, or lidar here");
        return Ok(());
    }
    let bld_boxes = gx::PolyBoxes::from_iter(w.bld.iter().flat_map(|b| b.poly.0.iter()));
    let park_boxes: Vec<(geo::Rect, &geo::MultiPolygon)> = ["parking", "parking_space"]
        .iter()
        .flat_map(|k| w.facts.get(k).iter())
        .filter_map(|c| {
            let a = c.area()?;
            Some((geo::BoundingRect::bounding_rect(a)?, a))
        })
        .collect();
    let mut bound_idx = gx::SegIndex::new();
    for (i, c) in w.facts.get("parcel").iter().enumerate() {
        if let Some(a) = c.area() {
            bound_idx.add_mp(a, i);
        }
    }
    for (i, c) in w.facts.get("barrier").iter().enumerate() {
        if let Some(l) = c.line() {
            bound_idx.add_line(l, 1_000_000 + i);
        }
    }
    let ortho_rgb = w.raster("ortho").and_then(|r| Some((r, r.band("red")?, r.band("green")?, r.band("blue")?)));
    let luma_at = |q: P| luma_at_pt(cov.as_ref(), ortho_rgb, &d.brightness, q);
    let is_walk_name = |name: &str| d.walk_class.split('|').any(|k| k == name);
    let is_carriage_name = |name: &str| d.carriage_class.split('|').any(|k| k == name);
    let is_paved_name = |name: &str| d.paved.iter().any(|k| k == name);
    let is_open_name = |name: &str| d.open.iter().any(|k| k == name);
    let is_hiding_name = |name: &str| d.hiding.iter().any(|k| k == name);
    let dr = cov.as_ref().map_or(d.sample_step, |c| c.cell.clamp(0.25, d.sample_step)).max(0.25);
    let class_defs = map::street::StreetWidths::load()?;

    let edge_sides: Vec<Option<[Side; 2]>> = (0..w.net.edges.len())
        .into_par_iter()
        .map(|ei| {
            let e = &w.net.edges[ei];
            let total = gx::length(&e.pts);
            let stations = stations_for(total, &d);
            if stations.is_empty() {
                return None;
            }
            let st_ref = &w.area.streets[e.street];
            let no_walk = no_sidewalk_class(&st_ref.class);
            let class_reach = max_half_for(st_ref, &d, &class_defs);
            let reach = e.hw[0].or(e.hw[1]).map(|h| (h + d.max_extra).min(d.half_valid[1])).unwrap_or(class_reach);
            let scan_lim = (reach + 6.0).min(d.max_out);
            let (lo, hi) = e.pts.iter().fold((P { x: f64::MAX, y: f64::MAX }, P { x: f64::MIN, y: f64::MIN }), |(lo, hi), p| {
                (P { x: lo.x.min(p.x), y: lo.y.min(p.y) }, P { x: hi.x.max(p.x), y: hi.y.max(p.y) })
            });
            let local_parks: Vec<(geo::Rect, &geo::MultiPolygon)> = park_boxes
                .iter()
                .filter(|(bb, _)| bb.max().x >= lo.x - scan_lim && bb.min().x <= hi.x + scan_lim && bb.max().y >= lo.y - scan_lim && bb.min().y <= hi.y + scan_lim)
                .copied()
                .collect();
            let in_offstreet_parking = |p: P, q: P| -> bool {
                let gp = geo::Point(p);
                let gq = geo::Point(q);
                local_parks.iter().any(|(bb, a)| {
                    q.x >= bb.min().x
                        && q.x <= bb.max().x
                        && q.y >= bb.min().y
                        && q.y <= bb.max().y
                        && geo::Contains::contains(*a, &gq)
                        && !(p.x >= bb.min().x && p.x <= bb.max().x && p.y >= bb.min().y && p.y <= bb.max().y && geo::Contains::contains(*a, &gp))
                })
            };
            let classify = |p: P, q: P, x: f64| -> (BinCls, Option<f64>, Option<f64>, Option<f64>, Option<&str>) {
                let seg_c = seg_r.and_then(|(r, b)| r.at(b, q).map(|v| v.round() as u8));
                let lid_h = lidar_r.and_then(|(r, hb, _)| hb.and_then(|b| r.at(b, q)).map(|v| v as f64)).filter(|v| v.is_finite());
                let lid_z = lidar_r.and_then(|(r, _, db)| db.and_then(|b| r.at(b, q)).map(|v| v as f64)).filter(|v| v.is_finite());
                let lum = luma_at(q);
                if !e.bridge && bld_boxes.contains_pt(q) {
                    return (BinCls::Building, lum, lid_z, lid_h, None);
                }
                if seg_c == Some(1) && lid_h.unwrap_or(0.0) >= 2.2 {
                    return (BinCls::Building, lum, lid_z, lid_h, None);
                }
                let (cov_raw, cov_eff) = cov.as_ref().map_or((None, None), |c| cover_eff_at(c, q));
                if x >= d.half_valid[0] && (in_offstreet_parking(p, q) || cov_eff.is_some_and(|c| matches!(c, "parking" | "driveway"))) {
                    return (BinCls::Apron, lum, lid_z, lid_h, cov_raw);
                }
                let cls = if cov_eff.is_some_and(is_walk_name) {
                    BinCls::WalkSurf
                } else if cov_eff.is_some_and(is_carriage_name) || cov_eff.is_some_and(is_paved_name) {
                    BinCls::Paved
                } else if cov_eff.is_some_and(is_open_name) {
                    BinCls::Verge
                } else if cov_eff.is_some_and(|c| !matches!(c, "unknown" | "shadow" | "tree")) {
                    BinCls::Other
                } else if cov_raw != Some("tree")
                    && (matches!(seg_c, Some(0) | Some(4))
                        || (cov_raw == Some("shadow") && (x < d.half_valid[0] || lid_h.is_some_and(|h| h < 1.5 && cov.is_some() && seg_c.is_none()))))
                {
                    BinCls::Paved
                } else if seg_c == Some(2) {
                    BinCls::Verge
                } else if cov_raw.is_some_and(is_hiding_name) || cov_raw == Some("shadow") || seg_c == Some(3) {
                    BinCls::Occluded
                } else {
                    BinCls::Other
                };
                (cls, lum, lid_z, lid_h, cov_raw)
            };
            let refine_half = |p: P, n: P, raw_x: f64| -> f64 {
                if raw_x < 0.5 || dr <= 0.35 {
                    return raw_x;
                }
                let q_mid = gx::add(p, gx::mul(n, raw_x - 0.5 * dr));
                let (c_mid, _, _, _, _) = classify(p, q_mid, raw_x - 0.5 * dr);
                if c_mid.is_hard() {
                    raw_x - 0.25 * dr
                } else {
                    raw_x - 0.5 * dr
                }
            };
            let m = (scan_lim / dr).ceil() as usize + 1;
            let known_hw = [
                kerb_w[ei][0] || st_ref.attr_sources.get("half_left").is_some_and(|s| s == "osm"),
                kerb_w[ei][1] || st_ref.attr_sources.get("half_right").is_some_and(|s| s == "osm"),
            ];
            let mut sides = [Side::default(), Side::default()];
            for &s in &stations {
                let (p, t) = gx::along(&e.pts, s);
                if !w.in_bounds(p) || (!e.bridge && bld_boxes.contains_pt(p)) {
                    continue;
                }
                let (c0, _, _, _, _) = classify(p, p, 0.0);
                if !c0.is_hard() {
                    continue;
                }
                for (k, side) in sides.iter_mut().enumerate() {
                    let n = if k == 0 { gx::perp(t) } else { gx::mul(gx::perp(t), -1.0) };
                    let at = |x: f64| gx::add(p, gx::mul(n, x));
                    let mut bins = Vec::with_capacity(m);
                    let mut lums = Vec::with_capacity(m);
                    let mut zs = Vec::with_capacity(m);
                    let mut hs = Vec::with_capacity(m);
                    let mut raws = Vec::with_capacity(m);
                    for j in 0..m {
                        let x = j as f64 * dr;
                        let (c, lm, lz, lh, rw) = classify(p, at(x), x);
                        bins.push(c);
                        lums.push(lm);
                        zs.push(lz);
                        hs.push(lh);
                        raws.push(rw);
                    }
                    let mut j = 0usize;
                    while j < m {
                        if bins[j].is_hard() {
                            j += 1;
                        } else if bins[j] == BinCls::Occluded && j + 1 < m && bins[j + 1].is_hard() {
                            j += 1;
                        } else {
                            break;
                        }
                    }
                    let carr_end = j;
                    let def_half = e.hw[k].unwrap_or_else(|| class_defs.half_and_verge(&st_ref.class, None, st_ref.lanes.map(|l| l as f64)).0.clamp(d.half_valid[0], d.half_valid[1]));
                    let fallback_ek = ((def_half / dr).round() as usize).clamp(2, m.saturating_sub(3));
                    let lidar_curb_at = |side: &mut Side, ek: usize, walk_hint: bool, verge_ahead: bool, wide_scan: bool| {
                        let Some((r, _, _)) = lidar_r else { return };
                        if ek < 2 || ek + 2 >= m {
                            return;
                        }
                        let (lo_k, hi_k) = if wide_scan {
                            (ek.saturating_sub(2).max(2), (ek + 2).min(m.saturating_sub(3)))
                        } else {
                            (ek.saturating_sub(1).max(2), ek.min(m.saturating_sub(3)))
                        };
                        let step_k = (lo_k..=hi_k).find(|&kk| {
                            detect_kerb_step(&zs, kk, dr, d.kerb_step).is_some()
                                || z_level(&hs, kk.saturating_sub(2), kk).zip(z_level(&hs, kk + 1, (kk + 2).min(m - 1))).is_some_and(|(ha, hb)| {
                                    let dh = hb - ha;
                                    ha < 0.06 && dh >= d.kerb_step[0] && dh <= d.kerb_step[1]
                                })
                        });
                        if let Some(sk) = step_k {
                            side.kerb_tot += 1;
                            let flank = walk_hint
                                || st_ref.sidewalk_present[k] == Some(true)
                                || (sk + 1..m.min(sk + 1 + (3.5 / dr) as usize)).any(|idx| bins[idx].is_hard());
                            if flank || !matches!(bins.get(sk).copied(), Some(BinCls::Apron)) {
                                side.kerb_yes += 1;
                            }
                        } else if r.pixel_m() <= 1.2 {
                            if let (Some(za), Some(zb)) = (
                                z_level(&zs, ek.saturating_sub(2), ek.saturating_sub(1)),
                                z_level(&zs, ek + 1, (ek + 3).min(m - 1)),
                            ) {
                                side.kerb_tot += 1;
                                let dz = zb - za;
                                let v_bins = (ek..m).take_while(|&idx| bins[idx] == BinCls::Verge).count() as f64 * dr;
                                let is_verge_shoulder = (verge_ahead
                                    || v_bins >= 1.5
                                    || bins.get(ek + 1).copied() == Some(BinCls::Verge)
                                    || bins.get(ek + 2).copied() == Some(BinCls::Verge))
                                    && !walk_hint
                                    && st_ref.sidewalk_present[k] != Some(true);
                                if is_verge_shoulder && (dz.abs() < 0.05 || (dz <= -0.03 && dz >= -0.80)) {
                                    side.kerb_no += 1;
                                }
                            }
                        }
                    };
                    if e.shared {
                        if carr_end < m && bins[carr_end] != BinCls::Occluded {
                            let half = refine_half(p, n, carr_end as f64 * dr);
                            if half <= reach {
                                side.read += 1;
                                side.half.push(half);
                            }
                        }
                        continue;
                    }
                    if let Some((sk, run)) = lidar_split(&zs, &hs, &bins[..carr_end], dr, &d, reach) {
                        let half = (sk as f64 + 0.5) * dr;
                        if half <= reach {
                            side.read += 1;
                            side.half.push(half);
                            side.kerb_yes += 1;
                            side.kerb_tot += 1;
                            if !no_walk {
                                side.walk.push((0.0, run as f64 * dr));
                            }
                            continue;
                        }
                    }
                    if let Some((sk, run)) = step_split(&lums[..carr_end], &bins[..carr_end], dr, &d) {
                        let half = sk as f64 * dr;
                        if half <= reach {
                            side.read += 1;
                            side.half.push(half);
                            if !no_walk {
                                side.walk.push((0.0, run as f64 * dr));
                            }
                            lidar_curb_at(side, sk, true, false, false);
                            continue;
                        }
                    }
                    if let Some((sk, run, walk_ok)) = class_split(&bins[..carr_end], dr, &d) {
                        let half = sk as f64 * dr;
                        if half <= reach {
                            side.read += 1;
                            side.half.push(half);
                            if !no_walk && walk_ok {
                                side.walk.push((0.0, run as f64 * dr));
                            }
                            lidar_curb_at(side, sk, walk_ok, false, false);
                            continue;
                        }
                    }
                    if known_hw[k] && !no_walk {
                        if let Some(hk) = e.hw[k] {
                            let kj = ((hk / dr).round() as usize).min(m);
                            if kj < m {
                                let mut vj = kj;
                                let mut hidden_k = false;
                                while vj < m && (vj - kj) as f64 * dr <= 1.0 && (bins[vj] == BinCls::Verge || bins[vj] == BinCls::Occluded) {
                                    hidden_k |= bins[vj] == BinCls::Occluded;
                                    vj += 1;
                                }
                                let gap_w = (vj - kj) as f64 * dr;
                                if vj < m && bins[vj].is_hard() {
                                    let mut wj = vj;
                                    while wj < m && bins[wj].is_hard() && !in_offstreet_parking(p, at(wj as f64 * dr)) {
                                        wj += 1;
                                    }
                                    let wk = (wj - vj) as f64 * dr;
                                    let bounded = wj < m && matches!(bins[wj], BinCls::Verge | BinCls::Building);
                                    if wk >= 1.0 && wk <= 3.5 && (bins[vj] == BinCls::WalkSurf || bounded) {
                                        side.walk.push((if gap_w >= d.verge_min { gap_w } else { 0.0 }, wk));
                                        lidar_curb_at(side, kj, true, false, false);
                                        continue;
                                    }
                                } else if !hidden_k {
                                    let mut vj2 = kj;
                                    while vj2 < m && bins[vj2] == BinCls::Verge {
                                        vj2 += 1;
                                    }
                                    if (vj2 - kj) as f64 * dr >= d.absent_reach {
                                        side.none += 1;
                                        lidar_curb_at(side, kj, false, true, false);
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    if carr_end >= m {
                        lidar_curb_at(side, fallback_ek, false, false, true);
                        continue;
                    }
                    let end_cls = bins[carr_end];
                    let end_x = carr_end as f64 * dr;
                    let k0_half = ((d.half_valid[0] / dr).ceil() as usize).max(1);
                    let cov_only_end = cov.as_ref().and_then(|_| {
                        (k0_half..carr_end).find(|&idx| raws[idx].is_some_and(is_open_name))
                    });
                    if let Some(cj) = cov_only_end {
                        if end_x - (cj as f64 * dr) > 0.75
                            && detect_kerb_step(&zs, carr_end.saturating_sub(1), dr, d.kerb_step).is_none()
                            && detect_kerb_step(&zs, carr_end, dr, d.kerb_step).is_none()
                        {
                            lidar_curb_at(side, fallback_ek, false, false, true);
                            continue;
                        }
                    }
                    let is_gravel_shoulder = raws.get(carr_end).copied().flatten() == Some("gravel")
                        && !matches!(st_ref.surface.as_deref(), Some("gravel" | "unpaved" | "dirt"));
                    if !matches!(end_cls, BinCls::Verge | BinCls::Apron | BinCls::Building) && !is_gravel_shoulder {
                        lidar_curb_at(side, fallback_ek, false, false, true);
                        continue;
                    }
                    let half = refine_half(p, n, end_x);
                    if half > reach {
                        lidar_curb_at(side, fallback_ek, false, false, true);
                        continue;
                    }
                    if e.hw[k].is_some()
                        && raws.get(carr_end).copied().flatten() == Some("tree")
                        && detect_kerb_step(&zs, carr_end.saturating_sub(1), dr, d.kerb_step).is_none()
                        && (0..carr_end).filter(|&idx| raws[idx] == Some("tree")).count() * 2 > carr_end
                    {
                        lidar_curb_at(side, fallback_ek, false, false, true);
                        continue;
                    }
                    side.read += 1;
                    side.half.push(half);
                    let mut vj = carr_end;
                    let mut hidden = false;
                    if end_cls == BinCls::Verge {
                        while vj < m {
                            if bins[vj] == BinCls::Verge {
                                vj += 1;
                            } else if bins[vj] == BinCls::Occluded && vj + 1 < m && bins[vj + 1] == BinCls::Verge {
                                hidden = true;
                                vj += 1;
                            } else {
                                break;
                            }
                        }
                    }
                    let verge_end = vj as f64 * dr;
                    let verge_w = if end_cls == BinCls::Verge { (verge_end - half).max(0.0) } else { 0.0 };
                    let has_walk_ahead = !no_walk
                        && (st_ref.sidewalk_present[k] == Some(true)
                            || (end_cls == BinCls::Verge && verge_w < d.absent_reach && vj < m && bins[vj].is_hard()));
                    lidar_curb_at(side, carr_end, has_walk_ahead, end_cls == BinCls::Verge && verge_w >= 1.5, false);
                    if matches!(end_cls, BinCls::Apron | BinCls::Building) || is_gravel_shoulder || no_walk {
                        if no_walk && matches!(end_cls, BinCls::Apron | BinCls::Verge) {
                            side.none += 1;
                        }
                        continue;
                    }
                    if verge_w >= d.absent_reach {
                        if !hidden {
                            side.none += 1;
                            if let Some((dist, _)) = bound_idx.ray(at(half), n, d.absent_reach) {
                                if dist >= d.verge_min && dist <= d.absent_reach {
                                    side.verge_only.push(dist);
                                }
                            }
                        }
                        continue;
                    }
                    if vj >= m || !bins[vj].is_hard() {
                        continue;
                    }
                    let mut wj = vj;
                    while wj < m && bins[wj].is_hard() && !in_offstreet_parking(p, at(wj as f64 * dr)) {
                        wj += 1;
                    }
                    let walk_w = wj as f64 * dr - verge_end;
                    let is_clean_paved_walk = bins[vj] == BinCls::WalkSurf
                        || (verge_w <= 3.5
                            && walk_w >= 1.0
                            && walk_w <= 3.0
                            && !matches!(st_ref.class.as_str(), "alley" | "service")
                            && wj < m
                            && matches!(bins[wj], BinCls::Verge | BinCls::Building));
                    if is_clean_paved_walk && walk_w >= d.walk_valid[0] && walk_w <= d.walk_valid[1] {
                        let vg = if verge_w >= d.verge_min { verge_w } else { 0.0 };
                        side.walk.push((vg, walk_w));
                    }
                }
            }
            Some(sides)
        })
        .collect();

    let (mut widths, mut walks, mut nones, mut conflicts, mut capped, mut rejected, mut moved, mut curbed_lidar) = (0, 0, 0, 0, 0, 0, 0, 0);
    let half_src = if cov.is_some() { "imagery" } else { "seg_ortho" };
    for (ei, opt_sides) in edge_sides.into_iter().enumerate() {
        let Some(mut sides) = opt_sides else { continue };
        let total = gx::length(&w.net.edges[ei].pts);
        let min_st = min_stations_for(total);
        let st = &mut w.area.streets[w.net.edges[ei].street];
        let e = &mut w.net.edges[ei];
        let no_walk = no_sidewalk_class(&st.class);
        let mut meas = [None, None];
        for (k, side) in sides.iter_mut().enumerate() {
            if side.read < min_st {
                continue;
            }
            let mut half = map::median(&mut side.half).unwrap_or(0.0);
            if e.hw[k].is_none() {
                let agree = side.half.iter().filter(|x| (**x - half).abs() <= 1.25).count();
                if agree * 2 < side.half.len() {
                    rejected += 1;
                    continue;
                }
            }
            if half < d.half_valid[0] || half > d.half_valid[1] {
                rejected += 1;
                continue;
            }
            if let Some(o) = e.walk_line[k] {
                if let Some(wk) = e.walk[k] {
                    let inner = o - wk / 2.0;
                    if half > inner && inner >= d.half_valid[0] {
                        half = inner;
                        capped += 1;
                    }
                }
            }
            meas[k] = Some(half);
        }
        if let [Some(a), Some(b)] = meas {
            if !kerb_w[ei][0] && !kerb_w[ei][1] {
                if b > (a * 1.45).max(a + 3.0) && st.parking[1].is_none() && e.hw[1].is_none() {
                    meas[1] = Some((a + 2.0).min(b));
                } else if a > (b * 1.45).max(b + 3.0) && st.parking[0].is_none() && e.hw[0].is_none() {
                    meas[0] = Some((b + 2.0).min(a));
                }
            }
        }
        let placed = e.hw[0].zip(e.hw[1]).is_some()
            && !kerb_w[ei][0]
            && !kerb_w[ei][1]
            && !st.attr_sources.get("half_left").is_some_and(|s| s == "osm")
            && !st.attr_sources.get("half_right").is_some_and(|s| s == "osm")
            && matches!(meas, [Some(a), Some(b)] if ((a + b) - (e.hw[0].unwrap_or(0.0) + e.hw[1].unwrap_or(0.0))).abs() <= d.conflict_m);
        for (k, side) in sides.iter_mut().enumerate() {
            let name = if k == 0 { "left" } else { "right" };
            if side.read >= min_st {
                if let Some(half) = meas[k].filter(|_| !kerb_w[ei][k]) {
                    if e.hw[k].is_none() || placed {
                        if let Some(prev) = e.hw[k] {
                            if placed && (prev - half).abs() > d.conflict_m {
                                moved += 1;
                            }
                        }
                        e.hw[k] = Some(half);
                        st.attr_sources.insert(format!("half_{name}"), half_src.into());
                        widths += 1;
                    } else if let Some(prev) = e.hw[k] {
                        if (prev - half).abs() > d.conflict_m {
                            w.ledger.conflicts.push(format!("street {} ({}) {name}: stated half-width {:.1} m, imagery {:.1} m; the stated value is kept", st.id, st.name.as_deref().unwrap_or(""), prev, half));
                            conflicts += 1;
                        }
                    }
                }
            }
            if kerb_p[ei][k] {
                continue;
            }
            let min_sw_votes = if total >= 24.0 { d.min_stations } else { min_st.max(2) };
            let votes = side.walk.len() + side.none;
            let share_yes = if votes >= min_sw_votes { side.walk.len() as f64 / votes as f64 } else { 0.0 };
            let share_no = if votes >= min_sw_votes { side.none as f64 / votes as f64 } else { 0.0 };
            if !no_walk && share_yes >= d.decide_share {
                let mut vs: Vec<f64> = side.walk.iter().map(|x| x.0).collect();
                let mut ws: Vec<f64> = side.walk.iter().map(|x| x.1).collect();
                if st.sidewalk_present[k].is_none() {
                    e.walk[k] = map::median(&mut ws);
                    e.verge[k] = map::median(&mut vs);
                    st.sidewalk_present[k] = Some(true);
                    st.attr_sources.insert(format!("sidewalk_{name}"), half_src.into());
                    walks += 1;
                } else if st.sidewalk_present[k] == Some(true) {
                    if e.walk[k].is_none() {
                        e.walk[k] = map::median(&mut ws);
                        walks += 1;
                    }
                    if e.verge[k].is_none() {
                        e.verge[k] = if let (Some(o), Some(wk), Some(hw_k)) = (e.walk_line[k], e.walk[k], e.hw[k]) {
                            Some((o - wk / 2.0 - hw_k).max(0.0))
                        } else {
                            map::median(&mut vs)
                        };
                    }
                }
            } else if share_no >= d.decide_share {
                if st.sidewalk_present[k].is_none() {
                    e.walk[k] = Some(0.0);
                    e.verge[k] = Some(if side.verge_only.len() >= min_st { map::median(&mut side.verge_only).unwrap_or(0.0) } else { 0.0 });
                    st.sidewalk_present[k] = Some(false);
                    st.attr_sources.insert(format!("sidewalk_{name}"), half_src.into());
                    nones += 1;
                } else if st.sidewalk_present[k] == Some(false) {
                    if e.walk[k].is_none() {
                        e.walk[k] = Some(0.0);
                    }
                    if e.verge[k].is_none() {
                        e.verge[k] = Some(if side.verge_only.len() >= min_st { map::median(&mut side.verge_only).unwrap_or(0.0) } else { 0.0 });
                    }
                }
            } else if !no_walk {
                if st.sidewalk_present[k] == Some(true) && !side.walk.is_empty() && e.walk[k].is_none() {
                    let mut ws: Vec<f64> = side.walk.iter().map(|x| x.1).collect();
                    e.walk[k] = map::median(&mut ws);
                    if e.verge[k].is_none() {
                        let mut vs: Vec<f64> = side.walk.iter().map(|x| x.0).collect();
                        e.verge[k] = map::median(&mut vs);
                    }
                    walks += 1;
                }
                if let (Some(o), Some(wk), Some(hw_k)) = (e.walk_line[k], e.walk[k], e.hw[k]) {
                    e.verge[k] = Some((o - wk / 2.0 - hw_k).max(0.0));
                }
            }
        }
        if st.curbed.is_none() {
            let k_yes = sides[0].kerb_yes + sides[1].kerb_yes;
            let k_no = sides[0].kerb_no + sides[1].kerb_no;
            let k_tot = (sides[0].kerb_tot + sides[1].kerb_tot).max(k_yes + k_no);
            if (k_yes >= 2 && k_yes * 5 >= k_tot * 2) || (total < 16.0 && k_yes >= 1 && k_no == 0) {
                st.curbed = Some(true);
                e.curbed = Some(true);
                st.attr_sources.insert("curbed".into(), "lidar".into());
                curbed_lidar += 1;
            } else if k_tot >= 2
                && (k_no >= 2 || (total < 16.0 && k_no >= 1))
                && k_no * 5 >= k_tot * 3
                && k_yes * 5 < k_tot * 2
                && st.sidewalk_present[0] != Some(true)
                && st.sidewalk_present[1] != Some(true)
            {
                st.curbed = Some(false);
                e.curbed = Some(false);
                st.attr_sources.insert("curbed".into(), "lidar_profile".into());
                curbed_lidar += 1;
            }
        }
        st.half = e.hw;
        st.verge = e.verge;
        st.sidewalk = e.walk;
        e.curbed = st.curbed;
    }
    let (copied_w, copied_p) = propagate_continuations(w);
    clamp_building_clearance(w, &d);
    detect_centre_markings(w, &d);
    w.ledger.observe("streets with curbed state from lidar kerb step", curbed_lidar);
    w.ledger.infer("street sides given the measured width of the street they continue", copied_w);
    w.ledger.infer("street sides given the measured sidewalk and verge of the street they continue", copied_p);
    w.ledger.observe("street sides whose measured carriageway width was outside the plausible range (guess kept)", rejected);
    w.ledger.observe("street sides whose carriageway width was measured in the imagery", widths);
    w.ledger.observe("street sides with a sidewalk seen in the imagery", walks);
    w.ledger.observe("street sides seen in the imagery to have no sidewalk", nones);
    w.ledger.observe("stated street widths the imagery disagrees with", conflicts);
    w.ledger.observe("street sides of a stated width the imagery moves by more than the conflict margin", moved);
    w.ledger.observe("street sides whose imagery width was cut back to a mapped sidewalk line", capped);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::{ObservedBuilding, ObservedStreet};
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use map::proj::Proj;
    use map::raster::{Band, Raster};
    use observe::world::{Bld, Edge, Place};

    #[test]
    fn motorway_and_link_excluded_and_apron_and_building_clamped() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 60.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        assert!(no_sidewalk_class("motorway"));
        assert!(no_sidewalk_class("motorway_link"));
        assert!(no_sidewalk_class("link"));
        assert!(no_sidewalk_class("trunk_link"));
        assert!(!no_sidewalk_class("residential"));

        let pts = vec![P { x: 0.0, y: -50.0 }, P { x: 0.0, y: 50.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "residential".into(), lanes: Some(2), line: gx::line_of(&pts), half: [Some(8.0), Some(8.0)], sidewalk: [Some(2.0), Some(2.0)], sidewalk_present: [Some(true), Some(true)], ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: pts.clone(), hw: [Some(8.0), Some(8.0)], verge: [Some(0.0), Some(0.0)], walk: [Some(2.0), Some(2.0)], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        let bpoly = gx::mp(gx::rect_poly(-10.0, -30.0, -5.0, 30.0));
        w.bld.push(Bld { b: ObservedBuilding::default(), poly: bpoly, claim: Claim { source: "osm".into(), unit: String::new(), fid: "b1".into(), kind: "building".into(), geom: Geom::Point(P { x: -7.5, y: 0.0 }), attrs: Default::default(), priority: 0, attrs_only: false } });
        let d: Def = w.def("street_profile").unwrap();
        clamp_building_clearance(&mut w, &d);
        assert!(w.net.edges[0].hw[0].unwrap() <= 5.05);
        assert_eq!(w.net.edges[0].walk[0], Some(0.0));

        let mut w2 = World::new(Place { lat: 0.0, lon: 0.0, half: 60.0, label: "t2".into() }, ByKind::default(), vec![], Ledger::default());
        w2.area.streets.push(ObservedStreet { id: 0, class: "secondary".into(), lanes: Some(2), line: gx::line_of(&pts), ..Default::default() });
        w2.net.edges.push(Edge { street: 0, pts, hw: [None, None], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w2.facts = ByKind::new(vec![Claim { source: "osm".into(), unit: String::new(), fid: "pk".into(), kind: "parking".into(), geom: Geom::Area(gx::mp(gx::rect_poly(5.0, -45.0, 22.0, 45.0))), attrs: Default::default(), priority: 0, attrs_only: false }]);
        let nx = 240;
        let ny = 240;
        let mut cls = vec![0u8; nx * ny];
        for y in 0..ny {
            for x in 0..nx {
                let wx = -60.0 + (x as f64 + 0.5) * 0.5;
                if wx < -5.0 || wx > 22.0 {
                    cls[y * nx + x] = 1;
                }
            }
        }
        w2.cover = Some(Cover {
            cell: 0.5,
            x0: -60.0,
            y0: -60.0,
            nx,
            ny,
            names: vec!["paved".into(), "vegetation".into()],
            class: cls,
            layers: Default::default(),
            under: Default::default(),
        });
        run(&mut w2).unwrap();
        assert!(w2.net.edges[0].hw[1].unwrap() <= 5.5);
    }

    #[test]
    fn lidar_kerb_step_verge_sidewalk_curbed_and_lanes_infer_cleanly() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 60.0, label: "t3".into() }, ByKind::default(), vec![], Ledger::default());
        let pts_curb = vec![P { x: -20.0, y: -50.0 }, P { x: -20.0, y: 50.0 }];
        let pts_verge = vec![P { x: 20.0, y: -50.0 }, P { x: 20.0, y: 50.0 }];
        let pts_stub = vec![P { x: 0.0, y: 0.0 }, P { x: 3.5, y: 0.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "tertiary".into(), line: gx::line_of(&pts_curb), ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 1, class: "residential".into(), line: gx::line_of(&pts_verge), sidewalk_present: [Some(true), Some(true)], ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 2, class: "service".into(), line: gx::line_of(&pts_stub), ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: pts_curb, hw: [None, None], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.edges.push(Edge { street: 1, pts: pts_verge, hw: [None, None], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.edges.push(Edge { street: 2, pts: pts_stub, hw: [None, None], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });

        let (nx, ny) = (240usize, 240usize);
        let mut cls = vec![1u8; nx * ny];
        let mut dtm = vec![10.0f32; nx * ny];
        let height = vec![0.0f32; nx * ny];
        for y in 0..ny {
            for x in 0..nx {
                let wx = -60.0 + (x as f64 + 0.5) * 0.5;
                let k = y * nx + x;
                if (wx - (-20.0)).abs() <= 5.5 {
                    cls[k] = 0;
                    if (wx - (-20.0)).abs() >= 3.5 {
                        dtm[k] = 10.16;
                    }
                } else if (wx - 20.0).abs() <= 3.5 {
                    cls[k] = 0;
                } else if ((wx - 20.0).abs() >= 5.0) && ((wx - 20.0).abs() <= 6.5) {
                    cls[k] = 0;
                }
            }
        }
        let proj = Proj::new(0.0, 0.0);
        let (mx, my) = map::proj::merc(0.0, 0.0);
        w.cover = Some(Cover {
            cell: 0.5,
            x0: -60.0,
            y0: -60.0,
            nx,
            ny,
            names: vec!["paved".into(), "vegetation".into()],
            class: cls,
            under: vec![1; nx * ny],
            layers: Default::default(),
        });
        w.rasters.push(Raster {
            source: "lidar".into(),
            bands: vec!["dtm".into(), "height".into()],
            w: nx,
            h: ny,
            data: vec![Band::F32(dtm), Band::F32(height)],
            merc: [mx - 60.0, my - 60.0, mx + 60.0, my + 60.0],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        });
        run(&mut w).unwrap();

        let s0 = &w.area.streets[0];
        assert!(s0.half[0].is_some() && (s0.half[0].unwrap() - 3.5).abs() <= 0.6, "s0 half[0]={:?}", s0.half[0]);
        assert_eq!(s0.curbed, Some(true));
        assert_eq!(s0.sidewalk_present, [Some(true), Some(true)]);
        assert!(s0.sidewalk[0].is_some_and(|v| v >= 1.5 && v <= 2.5));
        assert_eq!(s0.lanes, None);

        let s1 = &w.area.streets[1];
        assert!(s1.half[0].is_some() && (s1.half[0].unwrap() - 3.5).abs() <= 0.5);
        assert!(s1.verge[0].is_some_and(|v| v >= 1.0 && v <= 2.0), "s1 verge={:?}", s1.verge);
        assert!(s1.sidewalk[0].is_some_and(|v| v >= 1.0 && v <= 2.0), "s1 sidewalk={:?}", s1.sidewalk);
        assert_eq!(s1.lanes, None);

        let s2 = &w.area.streets[2];
        assert_eq!(s2.half, [None, None]);
    }

    #[test]
    fn cover_precedence_continuation_bounds_and_quantile_lanes() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 60.0, label: "t4".into() }, ByKind::default(), vec![], Ledger::default());
        let p_a = vec![P { x: -20.0, y: -50.0 }, P { x: -20.0, y: 0.0 }];
        let p_b = vec![P { x: -20.0, y: 0.0 }, P { x: -20.0, y: 50.0 }];
        let p_c = vec![P { x: 20.0, y: -50.0 }, P { x: 20.0, y: 0.0 }];
        let p_d = vec![P { x: 20.0, y: 0.0 }, P { x: 20.0, y: 50.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "alley".into(), line: gx::line_of(&p_a), ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 1, class: "alley".into(), line: gx::line_of(&p_b), ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 2, class: "residential".into(), name: Some("Oak".into()), lanes: Some(2), line: gx::line_of(&p_c), ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 3, class: "residential".into(), name: Some("Elm".into()), line: gx::line_of(&p_d), ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 4, class: "residential".into(), name: Some("Pine".into()), half: [Some(3.5), Some(3.5)], line: gx::line_of(&p_d), ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: p_a, hw: [None, None], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.edges.push(Edge { street: 1, pts: p_b, hw: [None, None], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.edges.push(Edge { street: 2, pts: p_c, hw: [None, None], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.edges.push(Edge { street: 3, pts: p_d.clone(), hw: [None, None], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });

        let (nx, ny) = (240usize, 240usize);
        let mut cls = vec![1u8; nx * ny];
        let mut seg = vec![0u8; nx * ny];
        for y in 0..ny {
            for x in 0..nx {
                let wx = -60.0 + (x as f64 + 0.5) * 0.5;
                let wy = -60.0 + (y as f64 + 0.5) * 0.5;
                let k = y * nx + x;
                if wy < 0.0 && (wx - (-20.0)).abs() <= 2.5 {
                    cls[k] = 0;
                }
                if (wx - (-20.0)).abs() <= 4.5 {
                    seg[k] = 0;
                } else {
                    seg[k] = 2;
                }
                if wy < 0.0 && (wx - 20.0).abs() <= 3.5 {
                    cls[k] = 0;
                }
            }
        }
        let proj = Proj::new(0.0, 0.0);
        let (mx, my) = map::proj::merc(0.0, 0.0);
        w.cover = Some(Cover {
            cell: 0.5,
            x0: -60.0,
            y0: -60.0,
            nx,
            ny,
            names: vec!["paved".into(), "vegetation".into()],
            class: cls,
            under: vec![1; nx * ny],
            layers: Default::default(),
        });
        w.rasters.push(Raster {
            source: "seg_ortho".into(),
            bands: vec!["class".into()],
            w: nx,
            h: ny,
            data: vec![Band::U8(seg)],
            merc: [mx - 60.0, my - 60.0, mx + 60.0, my + 60.0],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        });
        run(&mut w).unwrap();

        assert!(w.area.streets[0].half[0].is_some_and(|h| (h - 2.5).abs() <= 0.3), "s0 half={:?}", w.area.streets[0].half);
        assert_eq!(w.area.streets[1].half, [None, None]);
        assert_eq!(w.area.streets[3].lanes, None);
        assert_eq!(w.area.streets[3].attr_sources.get("lanes"), None);

        let mut w_bld = World::new(Place { lat: 0.0, lon: 0.0, half: 60.0, label: "t5".into() }, ByKind::default(), vec![], Ledger::default());
        let p_s = vec![P { x: 0.0, y: -40.0 }, P { x: 0.0, y: 40.0 }];
        let mut st_bld = ObservedStreet { id: 0, class: "residential".into(), line: gx::line_of(&p_s), half: [Some(6.0), Some(6.0)], sidewalk: [Some(1.5), Some(1.5)], sidewalk_present: [Some(true), Some(true)], ..Default::default() };
        st_bld.attr_sources.insert("sidewalk_left".into(), "osm".into());
        w_bld.area.streets.push(st_bld);
        w_bld.net.edges.push(Edge { street: 0, pts: p_s, hw: [Some(6.0), Some(6.0)], verge: [Some(0.0), Some(0.0)], walk: [Some(1.5), Some(1.5)], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w_bld.bld.push(Bld { b: ObservedBuilding::default(), poly: gx::mp(gx::rect_poly(-10.0, -30.0, -5.0, 30.0)), claim: Claim { source: "osm".into(), unit: String::new(), fid: "b1".into(), kind: "building".into(), geom: Geom::Point(P { x: -7.5, y: 0.0 }), attrs: Default::default(), priority: 0, attrs_only: false } });
        let d: Def = w_bld.def("street_profile").unwrap();
        clamp_building_clearance(&mut w_bld, &d);
        assert_eq!(w_bld.area.streets[0].sidewalk_present[0], Some(true));
    }

    #[test]
    fn swale_shoulder_uncurbed_and_centre_markings_two_way() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 60.0, label: "t6".into() }, ByKind::default(), vec![], Ledger::default());
        let p_road = vec![P { x: 0.0, y: -45.0 }, P { x: 0.0, y: 45.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "tertiary".into(), line: gx::line_of(&p_road), ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: p_road, hw: [None, None], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        let (nx, ny) = (240usize, 240usize);
        let mut cls = vec![1u8; nx * ny];
        let mut dtm = vec![10.0f32; nx * ny];
        let height = vec![0.0f32; nx * ny];
        let mut red = vec![50u8; nx * ny];
        let mut green = vec![50u8; nx * ny];
        let mut blue = vec![50u8; nx * ny];
        for y in 0..ny {
            for x in 0..nx {
                let wx = -60.0 + (x as f64 + 0.5) * 0.5;
                let k = y * nx + x;
                if wx.abs() <= 3.5 {
                    cls[k] = 0;
                    if wx.abs() <= 0.3 {
                        red[k] = 220;
                        green[k] = 210;
                        blue[k] = 60;
                    }
                } else {
                    dtm[k] = 9.85;
                }
            }
        }
        let proj = Proj::new(0.0, 0.0);
        let (mx, my) = map::proj::merc(0.0, 0.0);
        w.cover = Some(Cover {
            cell: 0.5,
            x0: -60.0,
            y0: -60.0,
            nx,
            ny,
            names: vec!["paved".into(), "vegetation".into()],
            class: cls,
            under: vec![1; nx * ny],
            layers: Default::default(),
        });
        w.rasters.push(Raster {
            source: "lidar".into(),
            bands: vec!["dtm".into(), "height".into()],
            w: nx,
            h: ny,
            data: vec![Band::F32(dtm), Band::F32(height)],
            merc: [mx - 60.0, my - 60.0, mx + 60.0, my + 60.0],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        });
        w.rasters.push(Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: nx,
            h: ny,
            data: vec![Band::U8(red), Band::U8(green), Band::U8(blue)],
            merc: [mx - 60.0, my - 60.0, mx + 60.0, my + 60.0],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        });
        run(&mut w).unwrap();
        let st = &w.area.streets[0];
        assert!(st.half[0].is_some_and(|h| (h - 3.5).abs() <= 0.3), "half={:?}", st.half);
        assert_eq!(st.curbed, Some(false));
        assert_eq!(st.attr_sources.get("curbed").map(String::as_str), Some("lidar_profile"));
        assert_eq!(st.oneway, Some(false));
        assert_eq!(st.attr_sources.get("oneway").map(String::as_str), Some("markings"));
    }

    #[test]
    fn street_photo_sidewalk_votes_flow_through_profile_zone_and_surface() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 60.0, label: "sw_pipe".into() }, ByKind::default(), vec![], Ledger::default());
        let pts = vec![P { x: 0.0, y: -45.0 }, P { x: 0.0, y: 45.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "residential".into(), line: gx::line_of(&pts), ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: pts.clone(), hw: [Some(3.5), Some(3.5)], verge: [None, None], walk: [None, None], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.evidence = ByKind::new(vec![
            Claim {
                source: "street_photos".into(),
                unit: String::new(),
                fid: "sp1".into(),
                kind: "street_photo".into(),
                geom: Geom::Point(P { x: 1.5, y: -15.0 }),
                attrs: [
                    ("heading".into(), serde_json::json!(0.0)),
                    ("road_share".into(), serde_json::json!(0.25)),
                    ("sidewalk_right".into(), serde_json::json!(0.30)),
                    ("curb_right".into(), serde_json::json!(0.15)),
                ].into(),
                priority: 0,
                attrs_only: false,
            },
            Claim {
                source: "street_photos".into(),
                unit: String::new(),
                fid: "sp2".into(),
                kind: "street_photo".into(),
                geom: Geom::Point(P { x: 1.5, y: 10.0 }),
                attrs: [
                    ("heading".into(), serde_json::json!(0.0)),
                    ("road_share".into(), serde_json::json!(0.24)),
                    ("sidewalk_right".into(), serde_json::json!(0.28)),
                    ("curb_right".into(), serde_json::json!(0.14)),
                ].into(),
                priority: 0,
                attrs_only: false,
            },
        ]);
        let (nx, ny) = (240usize, 240usize);
        let mut cls = vec![1u8; nx * ny];
        for y in 0..ny {
            for x in 0..nx {
                let wx = -60.0 + (x as f64 + 0.5) * 0.5;
                let k = y * nx + x;
                if wx.abs() <= 3.5 {
                    cls[k] = 0;
                } else if wx > 3.5 && wx <= 5.5 {
                    cls[k] = 2;
                }
            }
        }
        w.cover = Some(Cover {
            cell: 0.5,
            x0: -60.0,
            y0: -60.0,
            nx,
            ny,
            names: vec!["paved".into(), "vegetation".into(), "sidewalk".into()],
            class: cls,
            under: vec![1; nx * ny],
            layers: Default::default(),
        });
        run(&mut w).unwrap();
        assert_eq!(w.area.streets[0].sidewalk_present[1], Some(true));
        assert_eq!(w.area.streets[0].attr_sources.get("sidewalk_right").map(String::as_str), Some("street_read"));
        assert!(w.net.edges[0].walk[1].is_some_and(|wk| wk > 0.0));
        crate::street_zone::run(&mut w).unwrap();
        crate::street_surface::run(&mut w).unwrap();
        assert!(w.area.surfaces.iter().any(|s| s.kind == "concrete" && s.source == "street"));
        crate::prop::run(&mut w).unwrap();
        assert_eq!(w.area.streets[0].attr_sources.get("sidewalk_right").map(String::as_str), Some("street_read"));
    }
}
