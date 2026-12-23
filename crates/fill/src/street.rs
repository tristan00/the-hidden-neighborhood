use crate::anchor::{self, Args};
use crate::check::Check;
use crate::common::{self, line, Cited, Dist, Quota};
use crate::lot::Crowns;
use crate::Ctx;
use anyhow::Result;
use map::defs;
use map::gx::{self, P};
use map::schema::{Barrier, Curb, Marking, SideParking};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    sample: f64,
    paint_unseen_if_gap: Vec<String>,
    #[serde(default)]
    marked_classes: Vec<String>,
    #[serde(default)]
    centre_default: Vec<Cited>,
    #[serde(default)]
    centre_yellow: Vec<Cited>,
    #[serde(default)]
    lane_default: Vec<Cited>,
    #[serde(default)]
    edge_default: Vec<Cited>,
    lines: BTreeMap<String, String>,
    min_streets: usize,
    parking_bins: Vec<f64>,
    min_parking: usize,
    ramp_reach: f64,
    min_corners: usize,
    ramp_share: Vec<Cited>,
    ramp_length: Vec<Cited>,
    bay_kinds: Vec<String>,
    stall_width: Vec<Cited>,
    stall_line_width: Vec<Cited>,
    barrier: Vec<RoadBarrier>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoadBarrier {
    classes: Vec<String>,
    kind: String,
    form: String,
    material: String,
    height: Vec<Cited>,
    offset: f64,
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: Def = defs::load("fill/street")?;
    paint(c, &d);
    junction_bars(c, &d);
    parking(c, &d);
    ramps(c, &d)?;
    stalls(c, &d);
    barriers(c, &d);
    Ok(())
}

fn walk(l: &[P], step: f64) -> Vec<(P, P)> {
    let len = gx::length(l);
    let n = (len / step.max(gx::gd().eps_len)).ceil().max(1.0) as usize;
    (0..=n).map(|k| gx::along(l, len * k as f64 / n as f64)).collect()
}

fn hidden_samples(c: &Ctx, d: &Def) -> (bool, Vec<Vec<(P, P, bool)>>) {
    let unseen = d.paint_unseen_if_gap.iter().any(|g| c.ledger.gaps.contains_key(g));
    let crowns = Crowns::new(c.map);
    let samples = c.map
        .streets
        .iter()
        .map(|s| {
            let l = line(&s.line);
            walk(&l, d.sample).into_iter().map(|(q, u)| (q, u, unseen || crowns.hides(q))).collect()
        })
        .collect();
    (unseen, samples)
}

fn lane_divider_offsets(s: &map::schema::Street) -> Vec<f64> {
    let total_w = s.half[0] + s.half[1];
    let n_lanes = if s.lanes > 0 {
        s.lanes
    } else if s.oneway && total_w >= 6.4 {
        (total_w / 3.4).round() as u32
    } else if !s.oneway && total_w >= 12.0 {
        ((total_w / 3.4).round() as u32).max(4)
    } else {
        0
    };
    let mut out = vec![];
    if s.oneway && n_lanes >= 2 {
        let lw = total_w / n_lanes as f64;
        if (2.4..=5.5).contains(&lw) {
            for idx in 1..n_lanes {
                let o = -s.half[1] + idx as f64 * lw;
                if o > -s.half[1] + 1.1 && o < s.half[0] - 1.1 {
                    out.push(o);
                }
            }
        }
    } else if !s.oneway && n_lanes >= 4 {
        let n_each = n_lanes / 2;
        let lw0 = s.half[0] / n_each as f64;
        if (2.4..=5.5).contains(&lw0) {
            for idx in 1..n_each {
                let o = idx as f64 * lw0;
                if o < s.half[0] - 1.1 {
                    out.push(o);
                }
            }
        }
        let lw1 = s.half[1] / n_each as f64;
        if (2.4..=5.5).contains(&lw1) {
            for idx in 1..n_each {
                let o = -(idx as f64 * lw1);
                if o > -s.half[1] + 1.1 {
                    out.push(o);
                }
            }
        }
    }
    out
}

fn paint(c: &mut Ctx, d: &Def) {
    let (unseen_area, hidden) = hidden_samples(c, d);
    let mut on: BTreeMap<(usize, String), usize> = BTreeMap::new();
    let mut lane_offs: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    let mut style: BTreeMap<String, Dist> = BTreeMap::new();
    let mut setin: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut idx = gx::SegIndex::new();
    for (i, s) in c.map.streets.iter().enumerate() {
        idx.add_line(&line(&s.line), i);
    }
    let reach = c.map.streets.iter().map(|s| s.half[0].max(s.half[1])).fold(0.0, f64::max);
    for mk in c.map.markings.iter().filter(|mk| mk.filled_by.is_empty() && d.lines.contains_key(&mk.kind)) {
        let Some(mid) = mk.line.get(mk.line.len() / 2) else { continue };
        let q = common::p(*mid);
        if let Some((foot, dd, si)) = idx.near(q, reach) {
            *on.entry((si, mk.kind.clone())).or_default() += 1;
            let l = line(&c.map.streets[si].line);
            let (_, _, k) = gx::line_closest(foot, &l);
            let sign = if gx::cross(gx::sub(l[k + 1], l[k]), gx::sub(q, l[k])) > 0.0 { 1.0 } else { -1.0 };
            let side = if sign > 0.0 { 0 } else { 1 };
            if mk.kind == "lane" {
                lane_offs.entry(si).or_default().push(sign * dd);
            }
            setin.entry(mk.kind.clone()).or_default().push(c.map.streets[si].half[side] - dd);
            style.entry(mk.kind.clone()).or_default().add(&format!("{}|{}|{}|{}", mk.width, mk.dash[0], mk.dash[1], mk.color));
        }
    }
    let juncs = anchor::street::junctions(c.map);
    let mut q: BTreeMap<(String, String), Quota> = BTreeMap::new();
    let mut added = 0;
    let half_lim = c.map.meta.half_size;
    let yellow_centre = c.map.meta.fabric.marking_convention.as_deref() == Some("yellow_centre");
    let marked_indices: Vec<usize> = c
        .map
        .streets
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.context && !s.bridge && d.marked_classes.contains(&s.class))
        .map(|(i, _)| i)
        .collect();
    for (kind, at) in &d.lines {
        let marked_covered = marked_indices.iter().filter(|&&i| on.contains_key(&(i, kind.clone()))).count();
        let sparse_kind = unseen_area
            || (marked_indices.len() >= 1 && (marked_covered * 4 < marked_indices.len() || marked_covered < d.min_streets.min(marked_indices.len())));
        let (style_key, use_default) = match style.get_mut(kind).filter(|st| st.n() >= 3 || !sparse_kind) {
            Some(st) => (st.draw().unwrap_or_default(), false),
            None => {
                let def_list = match at.as_str() {
                    "centre" if yellow_centre && !d.centre_yellow.is_empty() => &d.centre_yellow,
                    "centre" => &d.centre_default,
                    "lane" => &d.lane_default,
                    _ => &d.edge_default,
                };
                let Some(s) = common::cited(c, def_list).and_then(|x| x.value.as_str()).map(String::from) else {
                    c.ledger.gap(&format!("fill/street {kind} paint"), "no observed paint of the kind gives its style");
                    continue;
                };
                (s, true)
            }
        };
        let mut share: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for (i, s) in c.map.streets.iter().enumerate() {
            if hidden[i].iter().all(|x| !x.2) {
                let e = share.entry(s.class.clone()).or_default();
                e.1 += 1;
                e.0 += usize::from(on.contains_key(&(i, kind.clone())));
            }
        }
        let parts: Vec<f64> = style_key.split('|').take(3).filter_map(|x| x.parse().ok()).collect();
        let colour = style_key.split('|').nth(3).unwrap_or("").to_string();
        for i in 0..c.map.streets.len() {
            let s = &c.map.streets[i];
            if s.context || s.bridge {
                continue;
            }
            if at == "centre" && s.oneway {
                continue;
            }
            let already_on = on.contains_key(&(i, kind.clone()));
            let want_lanes: Vec<f64> = if at == "lane" {
                if !d.marked_classes.contains(&s.class) {
                    continue;
                }
                let existing_lanes = lane_offs.get(&i);
                lane_divider_offsets(s)
                    .into_iter()
                    .filter(|&o| !existing_lanes.is_some_and(|v| v.iter().any(|xo| (*xo - o).abs() <= 1.2)))
                    .collect()
            } else {
                vec![]
            };
            if at == "lane" && want_lanes.is_empty() {
                continue;
            }
            let complete_full = unseen_area || (sparse_kind && (!already_on || at == "lane"));
            let runs: Vec<Vec<(P, P)>> = if complete_full {
                let pts: Vec<(P, P)> = hidden[i].iter().map(|x| (x.0, x.1)).collect();
                if pts.len() >= 2 { vec![pts] } else { vec![] }
            } else {
                hidden[i].split(|x| !x.2).filter(|r| r.len() >= 2).map(|r| r.iter().map(|x| (x.0, x.1)).collect()).collect()
            };
            if runs.is_empty() {
                continue;
            }
            let painted = if at == "lane" {
                true
            } else if use_default || sparse_kind {
                let width = s.half[0] + s.half[1];
                let min_w = if at == "centre" { 5.8 } else { 6.4 };
                already_on || (d.marked_classes.contains(&s.class) && width >= min_w)
            } else {
                already_on || {
                    let (k, n) = share.get(&s.class).copied().unwrap_or((0, 0));
                    n >= d.min_streets && q.entry((kind.clone(), s.class.clone())).or_default().yes(k as f64 / n as f64)
                }
            };
            if !painted {
                continue;
            }
            let offs: Vec<(f64, usize)> = if at == "centre" {
                vec![(0.0, 0)]
            } else if at == "lane" {
                want_lanes.into_iter().map(|o| (o, 0)).collect()
            } else {
                let si = if use_default {
                    0.25
                } else {
                    setin.get(kind).and_then(|v| {
                        let mut s = v.clone();
                        map::median(&mut s)
                    }).unwrap_or(0.0).max(0.0)
                };
                [0, 1].iter().map(|&side| (s.half[side] - si, side)).collect()
            };
            for run in &runs {
                let trim = if use_default && run.len() >= 4 { 1 } else { 0 };
                let seg = &run[trim..run.len() - trim];
                if seg.len() < 2 {
                    continue;
                }
                for &(off, side) in &offs {
                    let mut chunk: Vec<[f64; 2]> = Vec::new();
                    let flush = |chunk: &mut Vec<[f64; 2]>, markings: &mut Vec<Marking>, added: &mut usize| {
                        if chunk.len() >= 2 {
                            markings.push(Marking {
                                kind: kind.clone(),
                                line: std::mem::take(chunk),
                                width: parts.first().copied().unwrap_or(0.0),
                                dash: [parts.get(1).copied().unwrap_or(0.0), parts.get(2).copied().unwrap_or(0.0)],
                                color: colour.clone(),
                                inferred: false,
                                filled_by: "street".into(),
                                attrs: Default::default(),
                            });
                            *added += 1;
                        } else {
                            chunk.clear();
                        }
                    };
                    for &(q, u) in seg {
                        let n = if side == 0 { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
                        let p = gx::add(q, gx::mul(n, off));
                        let out_of_bounds = half_lim > 0.0 && (p.x.abs() > half_lim || p.y.abs() > half_lim);
                        let in_mouth = match at.as_str() {
                            "edge" => juncs.iter().any(|(jv, arms)| {
                                gx::dist(*jv, q) < off + 4.5
                                    && arms.iter().any(|(si, au, _)| *si != i && gx::dot(*au, n) > 0.25)
                            }),
                            "lane" => juncs.iter().any(|(jv, arms)| {
                                gx::dist(*jv, q) < s.half[0].max(s.half[1]) + 3.5
                                    && arms.iter().any(|(si, _, _)| *si != i)
                            }),
                            _ => false,
                        };
                        if out_of_bounds || in_mouth {
                            flush(&mut chunk, &mut c.map.markings, &mut added);
                        } else {
                            chunk.push(common::pt(p));
                        }
                    }
                    flush(&mut chunk, &mut c.map.markings, &mut added);
                }
            }
        }
    }
    c.ledger.infer("fill/street: paint under crowns that hid it from the imagery (observed style)", added);
}

fn class_rank(cls: &str) -> u8 {
    match cls {
        "motorway" | "trunk" => 5,
        "primary" => 4,
        "secondary" => 3,
        "tertiary" => 2,
        "unclassified" | "residential" | "living_street" => 1,
        _ => 0,
    }
}

fn junction_bars(c: &mut Ctx, d: &Def) {
    let unseen = d.paint_unseen_if_gap.iter().any(|g| c.ledger.gaps.contains_key(g));
    let existing: Vec<P> = c
        .map
        .markings
        .iter()
        .filter(|m| matches!(m.kind.as_str(), "stop_line" | "give_way" | "yield_line"))
        .filter_map(|m| m.line.first().map(|q| common::p(*q)))
        .collect();
    if !unseen && existing.len() >= d.min_corners {
        return;
    }
    let juncs = anchor::street::junctions(c.map);
    let keep_right = c.map.meta.driving_side != "left";
    let is_yellow = c.map.meta.fabric.marking_convention.as_deref() == Some("yellow_centre")
        || c.map.markings.iter().any(|m| m.kind == "centre" && m.color == "yellow");
    let mut added = 0;
    for (v, arms) in juncs {
        let max_rank = arms.iter().map(|(si, _, _)| class_rank(&c.map.streets[*si].class)).max().unwrap_or(0);
        if max_rank < 2 {
            continue;
        }
        let major_half = arms
            .iter()
            .filter(|(si, _, _)| class_rank(&c.map.streets[*si].class) == max_rank)
            .map(|(si, _, _)| c.map.streets[*si].half[0].max(c.map.streets[*si].half[1]))
            .fold(0.0f64, f64::max);
        for (si, u, _) in arms {
            let st = &c.map.streets[si];
            if st.context || st.bridge || st.lanes == 0 || class_rank(&st.class) >= max_rank {
                continue;
            }
            let l = line(&st.line);
            if gx::length(&l) < major_half + 4.0 {
                continue;
            }
            let back = major_half + 0.7;
            let base = gx::add(v, gx::mul(u, back));
            if existing.iter().any(|e| gx::dist(*e, base) < 5.0) {
                continue;
            }
            let n_left = gx::perp(u);
            let n_in = if keep_right { gx::mul(n_left, -1.0) } else { n_left };
            let side_idx = if keep_right { 1 } else { 0 };
            let lane_w = (st.half[side_idx] - 0.35).max(0.0);
            if lane_w < 1.2 {
                continue;
            }
            let p0 = gx::add(base, gx::mul(n_in, 0.25));
            let p1 = gx::add(base, gx::mul(n_in, lane_w));
            let (kind, width, dash) = if is_yellow {
                ("stop_line", 0.35, [0.0, 0.0])
            } else {
                ("give_way", 0.24, [0.55, 0.30])
            };
            c.map.markings.push(Marking {
                kind: kind.into(),
                line: vec![common::pt(p0), common::pt(p1)],
                width,
                dash,
                color: "white".into(),
                inferred: false,
                filled_by: "street".into(),
                attrs: Default::default(),
            });
            added += 1;
        }
    }
    c.ledger.infer("fill/street: junction stop and give-way bars on minor arms", added);
}

fn parking(c: &mut Ctx, d: &Def) {
    let bin = |w: f64| d.parking_bins.iter().filter(|e| w >= **e).count();
    let mut seen: BTreeMap<(String, usize), Dist> = BTreeMap::new();
    let mut by_key: BTreeMap<String, SideParking> = BTreeMap::new();
    for s in &c.map.streets {
        let b = bin(s.half[0] + s.half[1]);
        for p in s.parking.iter().filter(|p| !p.position.is_empty()) {
            let key = format!("{}|{}|{}", p.position, p.orientation, p.depth);
            seen.entry((s.class.clone(), b)).or_default().add(&key);
            by_key.insert(key, p.clone());
        }
    }
    let n: usize = seen.values().map(Dist::n).sum();
    if n < d.min_parking {
        c.ledger.gap("fill/street parking", format!("{n} street sides state their parking (fewer than {})", d.min_parking));
        return;
    }
    c.ledger.param("fill/street parking/stated_sides", serde_json::json!(n), true, n);
    let mut demand_pts: Vec<(P, f64)> = vec![];
    for l in &c.map.lots {
        let off_street = l.driveway || l.house.and_then(|id| c.map.buildings.iter().find(|b| b.id == id)).is_some_and(|b| b.doors.iter().any(|dr| dr.kind == "garage"));
        if !off_street && (l.house.is_some() || l.land_use == "residential") {
            if let Some(r) = l.rings.first().filter(|r| !r.is_empty()) {
                demand_pts.push((common::centroid(&line(r)), 1.0));
            }
        }
    }
    for b in &c.map.buildings {
        if b.shop || !b.business.is_empty() || matches!(b.class.as_str(), "commercial" | "retail" | "supermarket") {
            if let Some(r) = b.rings.first().filter(|r| !r.is_empty()) {
                demand_pts.push((common::centroid(&line(r)), 1.5));
            }
        }
    }
    let sigs = crate::signals::EnvSignals::from_ctx(c);
    let car_scale = sigs.car_density_scale();
    let mut dq = Quota::default();
    let mut added = 0;
    for s in c.map.streets.iter_mut() {
        let b = bin(s.half[0] + s.half[1]);
        let Some(dist) = seen.get_mut(&(s.class.clone(), b)).filter(|x| x.n() >= d.min_parking) else { continue };
        let mid = s.line.get(s.line.len() / 2).map(|q| common::p(*q)).unwrap_or(P { x: 0.0, y: 0.0 });
        let demand: f64 = demand_pts.iter().filter(|(q, _)| gx::dist(*q, mid) <= 45.0).map(|x| x.1).sum();
        let prob = ((0.35 + 0.14 * demand) * car_scale).clamp(0.15, 1.0);
        let mut any = false;
        for side in 0..2 {
            if s.parking[side].position.is_empty() {
                if let Some(p) = dist.draw().and_then(|k| by_key.get(&k).cloned()) {
                    if p.position != "no" && demand > 0.0 && !dq.yes(prob) {
                        continue;
                    }
                    if p.position == "no" && demand >= 2.5 && dq.yes(0.55) {
                        continue;
                    }
                    s.parking[side] = p;
                    any = true;
                    added += 1;
                }
            }
        }
        if any {
            s.filled.push("parking".into());
        }
    }
    c.ledger.infer("fill/street: kerbside parking drawn from streets of the class and width that state it", added);
    crate::signals::record_provenance(c.ledger, "street", "parking", crate::signals::Tier::SiteObservedDist, added);
}

fn ramps(c: &mut Ctx, d: &Def) -> Result<()> {
    let opt = toml::Table::new();
    let corners = anchor::sites(c.map, &Args { name: "corner", step: 0.0, offset: 0.0, opt: &opt, when: None, need_tags: true })?;
    let corners: Vec<_> = corners.list.into_iter().filter(|s| s.tags.get("walk").is_some_and(|w| w == "yes")).collect();
    let lowered: Vec<(Vec<P>, f64)> = c.map.curbs.iter().filter(|k| k.lowered && k.filled_by.is_empty()).map(|k| (line(&k.line), gx::length(&line(&k.line)))).collect();
    let has = |q: P| lowered.iter().any(|(l, _)| gx::line_dist(q, l) <= d.ramp_reach);
    let n = corners.len();
    let k = corners.iter().filter(|s| has(s.p)).count();
    let share = common::measured_or(c, "fill/street ramps/share", (n > 0).then(|| k as f64 / n as f64), n, d.min_corners, &d.ramp_share);
    let mut at_corner: Vec<f64> = lowered.iter().filter(|(l, _)| corners.iter().any(|s| gx::line_dist(s.p, l) <= d.ramp_reach)).map(|x| x.1).collect();
    let len = common::measured_or(c, "fill/street ramps/length", map::median(&mut at_corner), at_corner.len(), d.min_corners, &d.ramp_length);
    let (Some(share), Some(len)) = (share, len) else {
        c.ledger.gap("fill/street kerb ramps", "no measured or cited share and length");
        return Ok(());
    };
    let free = n - k;
    let rate = if free > 0 { ((share * n as f64 - k as f64) / free as f64).clamp(0.0, 1.0) } else { 0.0 };
    let mut q = Quota::default();
    let mut added = 0;
    for s in corners.iter().filter(|s| !has(s.p)) {
        if !q.yes(rate) {
            continue;
        }
        let along = gx::mul(gx::perp(s.dir), len * 0.5);
        c.map.curbs.push(Curb { line: vec![common::pt(gx::sub(s.p, along)), common::pt(gx::add(s.p, along))], height: 0.0, lowered: true, inferred: false, filled_by: "street".into() });
        added += 1;
    }
    c.ledger.infer("fill/street: kerb ramps at walked corners (share of corners with a lowered kerb)", added);
    Ok(())
}

fn stalls(c: &mut Ctx, d: &Def) {
    let (Some(w), Some(lw)) = (common::cited(c, &d.stall_width).and_then(|x| common::num(&x.value)), common::cited(c, &d.stall_line_width).and_then(|x| common::num(&x.value))) else {
        c.ledger.gap("fill/street parking stalls", "no stall width whose source covers the place");
        return;
    };
    let half = c.map.meta.half_size;
    let in_bounds = |q: P| half <= 0.0 || (q.x.abs() <= half && q.y.abs() <= half);
    let bounds = (half > 0.0).then(|| gx::mp(gx::rect_poly(-half, -half, half, half)));
    let painted: Vec<P> = c.map.markings.iter().filter(|m| m.kind == "parking").filter_map(|m| m.line.first().map(|q| common::p(*q))).collect();
    let mut added = 0;
    let mut bays: Vec<(geo::Polygon, P, P, f64, f64)> = vec![];
    for s in c.map.surfaces.iter().filter(|s| d.bay_kinds.contains(&s.kind)) {
        let poly = match &bounds {
            Some(b) => gx::inter(&gx::poly_of(&s.rings), b),
            None => gx::poly_of(&s.rings),
        };
        for pg in poly.0 {
            if painted.iter().any(|q| geo::Contains::contains(&pg, &geo::Point(*q))) {
                continue;
            }
            let mp = geo::MultiPolygon(vec![pg.clone()]);
            let Some((ctr, u, hl, hw)) = gx::obb(&mp) else { continue };
            if hw * 2.0 > 7.2 || hl < w {
                continue;
            }
            bays.push((pg, ctr, u, hl, hw));
        }
    }
    for (pg, ctr, u, hl, hw) in bays {
        let n = (hl * 2.0 / w).floor() as usize;
        let v = gx::perp(u);
        for k in 0..=n {
            let a = gx::add(ctr, gx::mul(u, -hl + k as f64 * w));
            let p0 = gx::sub(a, gx::mul(v, hw * 0.92));
            let p1 = gx::add(a, gx::mul(v, hw * 0.92));
            if in_bounds(a)
                && in_bounds(p0)
                && in_bounds(p1)
                && geo::Contains::contains(&pg, &geo::Point(a))
                && geo::Contains::contains(&pg, &geo::Point(p0))
                && geo::Contains::contains(&pg, &geo::Point(p1))
            {
                c.map.markings.push(Marking { kind: "parking".into(), line: vec![common::pt(p0), common::pt(p1)], width: lw, dash: [0.0, 0.0], color: "white".into(), inferred: false, filled_by: "street".into(), attrs: Default::default() });
                added += 1;
            }
        }
    }
    c.ledger.infer("fill/street: stall lines in parking bays with no paint read", added);
    crate::signals::record_provenance(c.ledger, "street", "stalls", crate::signals::Tier::SiteObservedDist, added);
}

fn barriers(c: &mut Ctx, d: &Def) {
    let check = Check::new(c.map);
    let half = c.map.meta.half_size;
    let in_bounds = |q: P| half <= 0.0 || (q.x.abs() <= half && q.y.abs() <= half);
    let mut existing_bars = gx::SegIndex::new();
    for (i, b) in c.map.barriers.iter().enumerate() {
        if b.line.len() >= 2 {
            existing_bars.add_line(&line(&b.line), i);
        }
    }
    let mut added = 0;
    for rb in &d.barrier {
        let Some(h) = common::cited(c, &rb.height).and_then(|x| common::num(&x.value)) else { continue };
        for i in 0..c.map.streets.len() {
            let s = &c.map.streets[i];
            if s.context || s.bridge || !rb.classes.contains(&s.class) {
                continue;
            }
            let l = line(&s.line);
            for side in [0, 1] {
                let off = s.half[side] + rb.offset;
                let mut run: Vec<P> = vec![];
                let flush = |run: &mut Vec<P>, barriers: &mut Vec<Barrier>, added: &mut usize| {
                    if run.len() >= 2 && gx::length(run) >= 4.0 {
                        let pts = std::mem::take(run);
                        barriers.push(Barrier {
                            kind: rb.kind.clone(),
                            material: rb.material.clone(),
                            line: pts.iter().map(|q| common::pt(*q)).collect(),
                            height: h,
                            gates: vec![],
                            lot: None,
                            inferred: false,
                            source: "fill".into(),
                            form: rb.form.clone(),
                            base: None,
                            thickness: None,
                            see_through: None,
                            attr_src: Default::default(),
                            filled_by: "street".into(),
                            ..Default::default()
                        });
                        *added += 1;
                    } else {
                        run.clear();
                    }
                };
                for (q, u) in walk(&l, d.sample) {
                    let n = if side == 0 { gx::perp(u) } else { gx::mul(gx::perp(u), -1.0) };
                    let pt = gx::add(q, gx::mul(n, off));
                    let ok = in_bounds(pt)
                        && !check.in_building(pt, 0.25)
                        && existing_bars.near(pt, 1.8).is_none();
                    if ok {
                        run.push(pt);
                    } else {
                        flush(&mut run, &mut c.map.barriers, &mut added);
                    }
                }
                flush(&mut run, &mut c.map.barriers, &mut added);
            }
        }
    }
    c.ledger.infer("fill/street: highway and trunk guardrails alongside observed barriers", added);
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::ledger::Ledger;
    use map::schema::{Map, Street};

    #[test]
    fn road_markings_complete_on_collectors_even_without_gap_when_area_lacks_markings() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mk_street = |name: &str, class: &str, line: Vec<[f64; 2]>| Street {
            name: name.into(),
            class: class.into(),
            line,
            half: [3.5, 3.5],
            lanes: 2,
            ..Default::default()
        };
        let mut map = Map {
            streets: vec![
                mk_street("Main", "secondary", vec![[-40.0, 0.0], [0.0, 0.0], [40.0, 0.0]]),
                mk_street("Side", "residential", vec![[0.0, 0.0], [0.0, 35.0]]),
            ],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut map, area: None, ledger: &mut ledger, country: Some("FRA".into()) };
        run(&mut ctx).expect("street fill succeeds");
        assert!(map.markings.iter().any(|m| m.kind == "centre"), "expected centre markings without gap");
        assert!(map.markings.iter().any(|m| m.kind == "edge"), "expected edge markings without gap");
        assert!(map.markings.iter().any(|m| matches!(m.kind.as_str(), "stop_line" | "give_way")), "expected junction bar on minor arm");
    }

    #[test]
    fn multilane_dividers_convention_stalls_bounds_and_guardrails_work_without_country_gates() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut map = Map {
            meta: map::schema::Meta {
                half_size: 120.0,
                fabric: map::schema::Fabric {
                    marking_convention: Some("yellow_centre".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
            streets: vec![
                Street {
                    name: "Blvd".into(),
                    class: "primary".into(),
                    line: vec![[-100.0, 0.0], [0.0, 0.0], [100.0, 0.0]],
                    half: [7.0, 7.0],
                    lanes: 4,
                    ..Default::default()
                },
                Street {
                    name: "Hwy".into(),
                    class: "trunk".into(),
                    line: vec![[-100.0, 40.0], [100.0, 40.0]],
                    half: [5.5, 5.5],
                    lanes: 3,
                    oneway: true,
                    ..Default::default()
                },
                Street {
                    name: "Side".into(),
                    class: "residential".into(),
                    line: vec![[0.0, 0.0], [0.0, -35.0]],
                    half: [3.2, 3.2],
                    lanes: 2,
                    ..Default::default()
                },
            ],
            surfaces: vec![map::schema::Surface {
                kind: "parking_bay".into(),
                rings: vec![vec![[-650.0, -20.0], [-50.0, -20.0], [-50.0, -15.0], [-650.0, -15.0], [-650.0, -20.0]]],
                ..Default::default()
            }],
            barriers: vec![Barrier {
                kind: "guard_rail".into(),
                form: "guard_rail".into(),
                material: "metal".into(),
                line: vec![[-100.0, 46.1], [0.0, 46.1]],
                height: 0.79,
                source: "lidar".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut map, area: None, ledger: &mut ledger, country: Some("AUS".into()) };
        run(&mut ctx).expect("street fill succeeds");

        let lane_marks: Vec<_> = map.markings.iter().filter(|m| m.kind == "lane").collect();
        assert!(lane_marks.len() >= 4, "expected dashed lane dividers on 4-lane two-way and 3-lane oneway, got {}", lane_marks.len());
        assert!(lane_marks.iter().all(|m| m.color == "white" && m.dash[0] > 0.0 && m.dash[1] > 0.0));
        assert!(map.markings.iter().any(|m| m.kind == "centre" && m.color == "yellow"));
        assert!(map.markings.iter().any(|m| m.kind == "stop_line"));

        let stall_marks: Vec<_> = map.markings.iter().filter(|m| m.kind == "parking").collect();
        assert!(!stall_marks.is_empty());
        assert!(stall_marks.iter().all(|m| m.line.iter().all(|q| q[0].abs() <= 120.0 && q[1].abs() <= 120.0)));

        let filled_rails: Vec<_> = map.barriers.iter().filter(|b| b.kind == "guard_rail" && b.filled_by == "street").collect();
        assert!(!filled_rails.is_empty(), "expected trunk guardrails to fill even without lidar gap");
    }
}
