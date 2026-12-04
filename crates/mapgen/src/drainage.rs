use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::fixtures;
use area::{Area, FixtureKind, WatercourseKind};
use sim::map::{
    dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, Area as MapArea, AreaKind, DrainNode, DrainNodeKind, DrainPipe, DrainPipeKind, MapData, Underpass, Vec2, Way, WayKind, YardKind,
};

const GUTTER_M: f32 = 0.16;
const FAR_M: f32 = 68.0;
const BRIDGE_M: f32 = 1.2;
const TRUNK_COVER_M: f32 = 1.05;
const INLET_DROP_M: f32 = 0.74;
const MIN_SLOPE: f32 = 0.008;
const LATERAL_SLOPE: f32 = 0.025;
const LATERAL_R: f32 = 0.25;
const TRUNK_R: f32 = 0.40;
const CURB_W_CM: f32 = 85.0;
const CURB_H_CM: f32 = 13.5;
const GRATE_W_CM: f32 = 6.5;
const GRATE_H_CM: f32 = 38.0;

struct Kerb {
    line: Vec<Vec2>,
    out: Vec<Vec2>,
    kerb_m: f32,
}

pub fn watercourses(m: &mut MapData, a: &Area) {
    for w in a.watercourses.iter().filter(|w| !w.culvert) {
        let half = w.width_m.unwrap_or(match w.kind {
            WatercourseKind::River => 6.0,
            WatercourseKind::Canal => 8.0,
            WatercourseKind::Stream => 2.0,
            WatercourseKind::Ditch => 1.2,
        }) * 0.5;
        let (mut runs, mut run): (Vec<Vec<(Vec2, Vec2)>>, Vec<(Vec2, Vec2)>) = (Vec::new(), Vec::new());
        for s in w.line.windows(2) {
            let l = s[0].dist(s[1]);
            let n = (l / 2.0).ceil().max(1.0) as usize;
            let u = (s[1] - s[0]) / l.max(1e-3);
            for k in 0..=n {
                let p = s[0].lerp(s[1], k as f32 / n as f32);
                let banked = [1.0, -1.0].iter().all(|&k| m.in_bounds(p + u.perp() * (half * k)));
                let crossed = m.roads.iter().chain(&m.alleys).chain(&m.paths).any(|o| !o.is_bridge() && dist_to_way(p, o) < o.outer_half() + half + BRIDGE_M);
                let wet = m.areas.iter().any(|a| a.kind == AreaKind::Water && a.contains(p));
                if !banked || crossed || wet || m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, p) < half) {
                    runs.push(std::mem::take(&mut run));
                } else {
                    run.push((p, u));
                }
            }
        }
        runs.push(run);
        for r in runs.into_iter().filter(|r| r.len() > 2) {
            let side = |k: f32| r.iter().map(move |&(p, u)| p + u.perp() * (half * k));
            let mut polygon: Vec<Vec2> = side(1.0).collect();
            polygon.extend(side(-1.0).collect::<Vec<_>>().into_iter().rev());
            let mut area = MapArea::new(AreaKind::Water, polygon);
            area.name = w.name.clone();
            m.areas.push(area);
        }
    }
}

fn kerbs(m: &MapData) -> Vec<Kerb> {
    let mut out = Vec::new();
    for w in m.roads.iter().filter(|w| w.drawn && !w.is_bridge() && !w.unpaved) {
        let total = w.along_to(w.points.len() - 1);
        for (left, sign) in [(true, 1.0), (false, -1.0)] {
            let kerb_m = w.edge(left).kerb_m;
            if kerb_m <= 0.0 && w.service {
                continue;
            }
            let spots: Vec<(Vec2, Vec2)> = (0..=(total as usize))
                .map(|s| w.at(s as f32))
                .map(|(p, u)| {
                    let o = u.perp() * sign;
                    (p + o * (w.width * 0.5 - GUTTER_M), o)
                })
                .collect();
            let raised = kerb_m > 0.0
                || m.kerbs.iter().any(|k| {
                    matches!(k.kind, None | Some(area::KerbKind::Raised))
                        && spots.iter().any(|(p, _)| k.points.windows(2).any(|e| dist_seg(*p, e[0], e[1]) < 1.2))
                });
            let km = if kerb_m > 0.0 { kerb_m } else if raised { m.kerb_m.max(0.10) } else { 0.0 };
            out.push(Kerb { line: spots.iter().map(|s| s.0).collect(), out: spots.iter().map(|s| s.1).collect(), kerb_m: km });
        }
    }
    for a in m.areas.iter().filter(|a| a.kind.carriage()) {
        for ring in a.holes.iter().chain([&a.polygon]) {
            let mut k = Kerb { line: Vec::new(), out: Vec::new(), kerb_m: m.kerb_m };
            for i in 0..ring.len() {
                let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                let l = p.dist(q);
                if l < 0.5 {
                    continue;
                }
                let n = -((q - p) / l).perp();
                let o = if a.contains(p.lerp(q, 0.5) + n * 0.1) { -n } else { n };
                for s in 0..(l as usize) {
                    let c = p.lerp(q, s as f32 / l);
                    if m.footing(c + o * 0.3).cover.carriageway() {
                        continue;
                    }
                    k.line.push(c - o * GUTTER_M);
                    k.out.push(o);
                }
            }
            out.push(k);
        }
    }
    out
}

fn spacing(m: &MapData, a: &Area) -> (f32, f32) {
    let mut slopes: Vec<f32> = m
        .roads
        .iter()
        .filter(|w| w.drawn && !w.is_bridge() && w.kerbed())
        .flat_map(|w| w.points.windows(2))
        .filter_map(|s| {
            let l = s[0].dist(s[1]);
            (l > 2.0).then(|| (m.ground_height(s[1]) - m.ground_height(s[0])).abs() / l)
        })
        .collect();
    slopes.sort_by(f32::total_cmp);
    let med_slope = slopes.get(slopes.len() / 2).copied().unwrap_or(0.01);
    let precip = a.climate.as_ref().map_or(850.0, |c| c.precip_mm_yr).clamp(250.0, 2200.0);
    let hydro = (48.0 * (850.0 / precip).sqrt() / (1.0 + 3.0 * med_slope.min(0.15))).clamp(22.0, 60.0);
    let gap = a.drainage.as_ref().and_then(|d| d.drain_spacing_m).filter(|v| v.is_finite() && (12.0..=120.0).contains(v)).unwrap_or(hydro);
    (gap, (gap * 1.2).clamp(24.0, 56.0))
}

fn in_building(m: &MapData, p: Vec2, pad: f32) -> bool {
    m.buildings.iter().any(|b| b.contains(p) || dist_to_boundary(&b.footprint, p) < pad)
}

fn seg_hits_building(m: &MapData, a: Vec2, b: Vec2) -> bool {
    let n = (a.dist(b) / 2.0).ceil().max(1.0) as usize;
    (1..n).any(|k| in_building(m, a.lerp(b, k as f32 / n as f32), 0.1))
}

fn clear_inlet(m: &MapData, p: Vec2, facing: Vec2) -> bool {
    let outer = p + facing * 0.45;
    let inner = p - facing * 1.05;
    m.in_bounds(p)
        && m.in_bounds(outer)
        && m.in_bounds(inner)
        && m.footing(p).cover.carriageway()
        && m.footing(outer).cover.carriageway()
        && m.kerb_edge(p) > -0.5
        && !m.crossings.iter().any(|c| c.at.dist(p) < 2.4)
        && !m.yard_objects.iter().any(|y| {
            matches!(y.kind, YardKind::Driveway | YardKind::Car)
                && (point_in_polygon(p, &y.outline) || point_in_polygon(outer, &y.outline) || dist_to_boundary(&y.outline, p) < 0.7)
        })
}

fn unit_or(v: Vec2, fallback: Vec2) -> Vec2 {
    let l = v.len();
    if l > 1e-4 { v / l } else { fallback }
}

fn clamp_in(m: &MapData, p: Vec2, pad: f32) -> Vec2 {
    Vec2::new(p.x.clamp(pad, (m.width - pad).max(pad)), p.y.clamp(pad, (m.height - pad).max(pad)))
}

struct InletSeed {
    pos: Vec2,
    facing: Vec2,
    kind: DrainNodeKind,
    recorded: bool,
}

fn collect_inlets(m: &MapData, a: &Area, observed: &[Vec2], gap: f32) -> Vec<InletSeed> {
    let known = a.known.fixtures.contains(&FixtureKind::Drain);
    let mut seeds: Vec<InletSeed> = Vec::new();
    let kerb_list = kerbs(m);
    for &op in observed {
        if !m.in_bounds(op) {
            continue;
        }
        let nearest_kerb = kerb_list
            .iter()
            .flat_map(|k| k.line.iter().zip(&k.out).map(move |(&p, &o)| (p.dist(op), p, -o, k.kerb_m)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, kp, facing, km)) = nearest_kerb.filter(|x| x.0 < 3.0) {
            let inner = kp - facing * 0.72;
            let kind = if km >= 0.06 && m.in_bounds(inner) && !in_building(m, inner, 0.2) {
                DrainNodeKind::CurbInlet
            } else {
                DrainNodeKind::GrateInlet
            };
            seeds.push(InletSeed { pos: kp, facing, kind, recorded: true });
        } else {
            let dir = m.nearest_road_segment(op).map_or(Vec2::new(1.0, 0.0), |(_, _, _, u)| u);
            seeds.push(InletSeed { pos: op, facing: dir, kind: DrainNodeKind::GrateInlet, recorded: true });
        }
    }
    let min_sep = if known { gap } else { gap * 0.42 };
    let mut placed_idx = 0usize;
    let mut try_add = |seeds: &mut Vec<InletSeed>, p: Vec2, out: Vec2, kerb_m: f32| {
        let facing = unit_or(-out, Vec2::new(0.0, 1.0));
        if !clear_inlet(m, p, facing) {
            return;
        }
        if seeds.iter().any(|s| {
            let d = s.pos.dist(p);
            d < 3.0 || (s.facing.dot(facing) > 0.35 && d < if s.recorded { min_sep } else { gap * 0.42 })
        }) {
            return;
        }
        let inner = p - facing * 0.72;
        let can_curb = kerb_m >= 0.06 && !in_building(m, inner, 0.25);
        let kind = if can_curb && (placed_idx % 4 != 3) { DrainNodeKind::CurbInlet } else { DrainNodeKind::GrateInlet };
        placed_idx += 1;
        seeds.push(InletSeed { pos: p, facing, kind, recorded: false });
    };
    for k in &kerb_list {
        if k.line.len() < 4 {
            continue;
        }
        let z: Vec<f32> = k.line.iter().map(|&p| m.ground_height(p)).collect();
        let mut spots: Vec<usize> = (3..z.len().saturating_sub(3))
            .filter(|&i| (i - 3..=i + 3).all(|j| z[j] >= z[i]) && z[i.saturating_sub(10)].min(z[(i + 10).min(z.len() - 1)]) > z[i] + 0.025)
            .collect();
        for c in &m.crossings {
            if let Some((ci, d)) = k.line.iter().enumerate().map(|(i, p)| (i, p.dist(c.at))).min_by(|a, b| a.1.total_cmp(&b.1)) {
                if d < 6.0 {
                    let prev = ci.saturating_sub(4);
                    let next = (ci + 4).min(k.line.len() - 1);
                    spots.push(if z[prev] >= z[next] { prev } else { next });
                }
            }
        }
        let step = (gap as usize).max(12);
        spots.extend((0..z.len()).skip((step * 2 / 5).max(3)).step_by(step));
        for i in spots {
            let Some(j) = (0..18).flat_map(|d| [i + d, i.saturating_sub(d)]).find(|&j| j < k.line.len() && clear_inlet(m, k.line[j], unit_or(-k.out[j], Vec2::new(0.0, 1.0)))) else {
                continue;
            };
            try_add(&mut seeds, k.line[j], k.out[j], k.kerb_m);
        }
    }
    for w in m.roads.iter().filter(|w| w.drawn && !w.service && w.kerbed() && !w.is_bridge()) {
        let total = w.along_to(w.points.len() - 1);
        let mut s = 8.0;
        while s < total - 8.0 {
            let (q, _) = w.at(s);
            s += 18.0;
            if seeds.iter().any(|i| i.pos.dist(q) < FAR_M) || crate::streets::at_edge(m, q) {
                continue;
            }
            let spot = (0..48)
                .flat_map(|d| [s - 18.0 + d as f32, s - 18.0 - d as f32])
                .filter(|s| (2.0..total - 2.0).contains(s))
                .flat_map(|s| {
                    let (q, u) = w.at(s);
                    [(true, 1.0), (false, -1.0)].map(|(left, k)| (q + u.perp() * (k * (w.width * 0.5 - GUTTER_M)), u.perp() * k, w.edge(left).kerb_m))
                })
                .find(|&(p, o, km)| km > 0.0 && clear_inlet(m, p, -o));
            if let Some((p, o, km)) = spot {
                let facing = unit_or(-o, Vec2::new(0.0, 1.0));
                let inner = p - facing * 0.72;
                let kind = if km >= 0.06 && !in_building(m, inner, 0.25) { DrainNodeKind::CurbInlet } else { DrainNodeKind::GrateInlet };
                seeds.push(InletSeed { pos: p, facing, kind, recorded: false });
            }
        }
    }
    seeds
}

fn collect_junctions(m: &MapData, mh_gap: f32) -> (Vec<Vec2>, Vec<(usize, usize)>) {
    let mut pts: Vec<Vec2> = Vec::new();
    let mut edges: Vec<(usize, usize)> = Vec::new();
    let merge = |pts: &mut Vec<Vec2>, q: Vec2, r: f32| -> usize {
        if let Some(i) = pts.iter().position(|p| p.dist(q) < r) {
            i
        } else {
            pts.push(q);
            pts.len() - 1
        }
    };
    let roads: Vec<&Way> = m.roads.iter().filter(|w| w.drawn && !w.is_bridge() && !w.unpaved && (!w.service || w.kerbed())).collect();
    for w in &roads {
        let total = w.along_to(w.points.len() - 1);
        if total < 4.0 {
            continue;
        }
        let n = (total / mh_gap).ceil().max(1.0) as usize;
        let mut prev: Option<usize> = None;
        for k in 0..=n {
            let s = (total * k as f32 / n as f32).clamp(1.5, (total - 1.5).max(1.5));
            let (p, u) = w.at(s);
            let q = p + u.perp() * (w.width * 0.1);
            if !m.in_bounds(q) || in_building(m, q, 0.2) {
                prev = None;
                continue;
            }
            let idx = merge(&mut pts, q, 6.0);
            if let Some(pr) = prev.filter(|&pr| pr != idx && !seg_hits_building(m, pts[pr], pts[idx])) {
                edges.push((pr, idx));
            }
            prev = Some(idx);
        }
    }
    for i in 0..pts.len() {
        for j in (i + 1)..pts.len() {
            let d = pts[i].dist(pts[j]);
            if d > 1.0 && d <= 14.0 && !edges.iter().any(|&(a, b)| (a == i && b == j) || (a == j && b == i)) && !seg_hits_building(m, pts[i], pts[j]) {
                edges.push((i, j));
            }
        }
    }
    (pts, edges)
}

fn outfall_spot(m: &MapData, sink: Vec2, sink_z: f32) -> Option<(Vec2, Vec2)> {
    let mut best: Option<(f32, Vec2, Vec2)> = None;
    for k in 0..16 {
        let a = k as f32 * std::f32::consts::TAU / 16.0;
        let dir = Vec2::new(a.cos(), a.sin());
        for dist in [8.0f32, 12.0, 16.0, 22.0] {
            let p = sink + dir * dist;
            let apron_end = p + dir * 2.0;
            if !m.in_bounds(p) || !m.in_bounds(apron_end) || in_building(m, p, 1.0) || in_building(m, apron_end, 0.6) || seg_hits_building(m, sink, p) {
                continue;
            }
            let cov = m.footing(p).cover;
            if cov.carriageway() || cov.walkway() || m.water_at(p).is_some() || m.water_at(apron_end).is_some() {
                continue;
            }
            let gz = m.ground_height(p);
            let az = m.ground_height(apron_end);
            let proj_inv = sink_z - MIN_SLOPE * dist;
            let cover = (gz - proj_inv).max(0.0);
            if cover > 1.8 {
                continue;
            }
            let bank_drop = (gz - az).clamp(-0.6, 1.5);
            let near_water = m.areas.iter().any(|ar| ar.kind == AreaKind::Water && ar.edge_distance(p) < 5.0);
            let green = m.areas.iter().any(|ar| ar.kind.green() && ar.contains(p));
            let score = gz + cover * 1.4 - bank_drop * 2.6 - if near_water { 2.8 } else if green { 1.0 } else { 0.0 } + dist * 0.03;
            if best.is_none_or(|b| score < b.0) {
                best = Some((score, p, dir));
            }
        }
    }
    best.map(|(_, p, d)| (p, d))
}

fn near_water_level(m: &MapData, p: Vec2) -> Option<f32> {
    m.areas
        .iter()
        .filter(|ar| ar.kind == AreaKind::Water && !m.is_pool(&ar.polygon))
        .filter(|ar| ar.contains(p) || dist_to_boundary(&ar.polygon, p) < 4.0)
        .map(|ar| m.water_level(&ar.polygon, p))
        .fold(None::<f32>, |a, b| Some(a.map_or(b, |x| x.max(b))))
}

fn recess_culvert_approach(m: &mut MapData, portal: Vec2, out: Vec2, half_w: f32, drop: f32) {
    if drop <= 0.02 {
        return;
    }
    let Some(t) = m.terrain.as_mut() else { return };
    let (w, h) = (t.width as usize, t.height as usize);
    let perp = out.perp();
    let max_lat = half_w + 2.4;
    let p_end = portal + out * 15.0;
    let lo_x = (portal.x.min(p_end.x) - max_lat).max(t.origin.x);
    let hi_x = (portal.x.max(p_end.x) + max_lat).min(t.origin.x + (w - 1) as f32 * t.spacing_m);
    let lo_y = (portal.y.min(p_end.y) - max_lat).max(t.origin.y);
    let hi_y = (portal.y.max(p_end.y) + max_lat).min(t.origin.y + (h - 1) as f32 * t.spacing_m);
    let ix0 = (((lo_x - t.origin.x) / t.spacing_m).floor().max(0.0) as usize).min(w - 1);
    let ix1 = (((hi_x - t.origin.x) / t.spacing_m).ceil().max(0.0) as usize).min(w - 1);
    let iy0 = (((lo_y - t.origin.y) / t.spacing_m).floor().max(0.0) as usize).min(h - 1);
    let iy1 = (((hi_y - t.origin.y) / t.spacing_m).ceil().max(0.0) as usize).min(h - 1);
    let smooth = |x: f32| {
        let c = x.clamp(0.0, 1.0);
        c * c * (3.0 - 2.0 * c)
    };
    for iy in iy0..=iy1 {
        for ix in ix0..=ix1 {
            let q = Vec2::new(t.origin.x + ix as f32 * t.spacing_m, t.origin.y + iy as f32 * t.spacing_m);
            let rel = q - portal;
            let (s, lat) = (rel.dot(out), rel.dot(perp).abs());
            if s < -1.5 || s > 15.0 || lat > max_lat {
                continue;
            }
            if m.roads.iter().chain(&m.alleys).any(|o| !o.is_bridge() && dist_to_way(q, o) < o.outer_half() + 0.6) {
                continue;
            }
            if m.buildings.iter().any(|b| b.contains(q) || dist_to_boundary(&b.footprint, q) < 2.5) {
                continue;
            }
            let along_w = if s < 0.0 {
                smooth((s + 1.5) / 1.5)
            } else if s <= 9.5 {
                1.0
            } else {
                smooth((15.0 - s) / 5.5)
            };
            let lat_w = if lat <= half_w { 1.0 } else { smooth((max_lat - lat) / (max_lat - half_w)) };
            let dz = drop * along_w * lat_w;
            if let Some(v) = t.elevations_m[iy * w + ix].as_mut() {
                *v -= dz;
            }
        }
    }
}

fn add_culverts(m: &mut MapData, a: &Area) {
    let mut spans: Vec<(Vec2, Vec2, f32, bool)> = Vec::new();
    for w in a.watercourses.iter().filter(|w| w.culvert && w.line.len() >= 2) {
        let p0 = clamp_in(m, w.line[0], 1.5);
        let p1 = clamp_in(m, w.line[w.line.len() - 1], 1.5);
        if p0.dist(p1) >= 2.0 {
            let r = (w.width_m.unwrap_or(1.4) * 0.35).clamp(0.35, 0.72);
            spans.push((p0, p1, r, true));
        }
    }
    for w in a.watercourses.iter().filter(|w| !w.culvert && w.line.len() >= 2) {
        let half = w.width_m.unwrap_or(1.6) * 0.5;
        let r = (half * 0.55).clamp(0.35, 0.65);
        let mut pts: Vec<(Vec2, bool)> = Vec::new();
        for s in w.line.windows(2) {
            let l = s[0].dist(s[1]);
            let n = (l / 1.5).ceil().max(1.0) as usize;
            for k in 0..n {
                let p = s[0].lerp(s[1], k as f32 / n as f32);
                if !m.in_bounds(p) {
                    continue;
                }
                let crossed = m.roads.iter().chain(&m.alleys).any(|o| !o.is_bridge() && dist_to_way(p, o) < o.outer_half() + half + 0.8);
                pts.push((p, crossed));
            }
        }
        let mut i = 0;
        while i < pts.len() {
            if !pts[i].1 {
                i += 1;
                continue;
            }
            let start = i;
            while i < pts.len() && pts[i].1 {
                i += 1;
            }
            let a_pt = pts[start.saturating_sub(1)].0;
            let b_pt = pts[i.min(pts.len() - 1)].0;
            if a_pt.dist(b_pt) >= 3.0 && !spans.iter().any(|s| s.0.dist(a_pt) < 4.0 && s.1.dist(b_pt) < 4.0) {
                spans.push((a_pt, b_pt, r, false));
            }
        }
    }
    for (p0, p1, r, recorded) in spans {
        if in_building(m, p0, 0.4) || in_building(m, p1, 0.4) {
            continue;
        }
        let (z0, z1) = (m.ground_height(p0), m.ground_height(p1));
        let (hi, lo, _, _) = if z0 >= z1 { (p0, p1, z0, z1) } else { (p1, p0, z1, z0) };
        let len = hi.dist(lo);
        if len < 2.0 {
            continue;
        }
        let u = (lo - hi) / len;
        let samples = (len / 1.5).ceil().max(4.0) as usize;
        let road_surf = (1..samples)
            .map(|k| hi.lerp(lo, k as f32 / samples as f32))
            .filter(|&q| m.water_at(q).is_none() && m.roads.iter().chain(&m.alleys).any(|o| !o.is_bridge() && dist_to_way(q, o) <= o.outer_half() + 0.6))
            .map(|q| m.ground_height(q))
            .fold(f32::INFINITY, f32::min);
        let dry_surf = (1..samples)
            .map(|k| hi.lerp(lo, k as f32 / samples as f32))
            .filter(|&q| m.water_at(q).is_none())
            .map(|q| m.ground_height(q))
            .fold(f32::INFINITY, f32::min);
        let deck_surf = if road_surf.is_finite() {
            road_surf
        } else if dry_surf.is_finite() {
            dry_surf
        } else {
            z0.max(z1)
        };
        let crown_hi = deck_surf - 0.10;
        let crown_lo = crown_hi - MIN_SLOPE * len;
        for (portal, out, crown) in [(hi, -u, crown_hi), (lo, u, crown_lo)] {
            if let Some(wl) = near_water_level(m, portal) {
                let drop = (wl + 0.45 - crown).clamp(0.0, 0.75);
                recess_culvert_approach(m, portal, out, r + 0.9, drop);
            }
        }
        let (z_hi, z_lo) = (m.ground_height(hi), m.ground_height(lo));
        let top_cap = deck_surf - 2.0 * r - 0.10;
        let end_drop = if recorded && near_water_level(m, hi).is_none() && near_water_level(m, lo).is_none() { 0.45 } else { 0.15 };
        let inv_hi = (z_hi - end_drop).min(top_cap);
        let inv_lo = (z_lo - end_drop).min(top_cap).min(inv_hi - MIN_SLOPE * len);
        let ap = r * 200.0;
        let i0 = m.drain_nodes.len() as u32;
        m.drain_nodes.push(DrainNode { kind: DrainNodeKind::CulvertPortal, pos: hi, facing: -u, surface_z: z_hi, invert_z: inv_hi, radius_m: r, aperture_w_cm: ap, aperture_h_cm: ap, recorded });
        let i1 = m.drain_nodes.len() as u32;
        m.drain_nodes.push(DrainNode { kind: DrainNodeKind::CulvertPortal, pos: lo, facing: u, surface_z: z_lo, invert_z: inv_lo, radius_m: r, aperture_w_cm: ap, aperture_h_cm: ap, recorded });
        m.drain_pipes.push(DrainPipe { kind: DrainPipeKind::Culvert, from: i0, to: i1, radius_m: r, from_z: inv_hi, to_z: inv_lo });
    }
}

fn build_underpasses(m: &mut MapData) {
    let ref_z = m.terrain.as_ref().map_or(0.0, |t| t.reference_m);
    let water_areas: Vec<Vec<Vec2>> = m.areas.iter().filter(|a| a.kind == AreaKind::Water).map(|a| a.polygon.clone()).collect();
    let other_ways: Vec<(Vec<Vec2>, f32)> = m
        .roads
        .iter()
        .chain(&m.alleys)
        .chain(&m.paths)
        .filter(|w| !w.is_bridge() && w.points.len() >= 2)
        .map(|w| (w.points.clone(), w.outer_half()))
        .collect();
    let mut specs: Vec<(WayKind, usize, f32, Vec2, Vec2, f32, f32, f32)> = Vec::new();
    for kind in [WayKind::Road, WayKind::Alley, WayKind::Path, WayKind::Rail] {
        for (wi, w) in m.ways(kind).iter().enumerate().filter(|(_, w)| w.is_bridge() && w.points.len() >= 2) {
            let total = w.along_to(w.points.len() - 1);
            if total < 5.0 {
                continue;
            }
            let reach = w.width * 0.5 + 1.2;
            let steps = (total / 1.0).ceil().max(4.0) as usize;
            let dry = |p: Vec2| m.in_bounds(p) && !in_building(m, p, 0.5) && m.water_at(p).is_none();
            let water_near_level = |p: Vec2| -> Option<(f32, f32)> {
                water_areas
                    .iter()
                    .map(|poly| (sim::map::dist_to_boundary(poly, p), m.water_level(poly, p)))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
            };
            let mut best: Option<(f32, f32, Vec2, Vec2, f32)> = None;
            for k in 1..steps {
                let s = total * k as f32 / steps as f32;
                if s < 2.2 || s > total - 2.2 {
                    continue;
                }
                let (mid, u) = w.at(s);
                let perp = u.perp();
                let (pa, pb) = (mid - perp * reach, mid + perp * reach);
                let (appr_a, appr_b) = (pa - perp * 1.2, pb + perp * 1.2);
                if !dry(mid) || !dry(pa) || !dry(pb) || !dry(appr_a) || !dry(appr_b) {
                    continue;
                }
                let lower_way = other_ways
                    .iter()
                    .filter(|(pts, _)| pts.windows(2).any(|e| dist_seg(mid, e[0], e[1]) < 2.2))
                    .map(|(_, oh)| *oh)
                    .fold(None::<f32>, |a, b| Some(a.map_or(b, |x| x.max(b))));
                let near_water = water_near_level(mid);
                let hw = match lower_way {
                    Some(oh) => (oh + 0.4).clamp(1.2, 6.5),
                    None => (total * 0.14).clamp(1.1, 2.2),
                };
                let (e_lo, e_hi) = (mid - u * hw, mid + u * hw);
                if !dry(e_lo) || !dry(e_hi) || !dry(pa - u * hw) || !dry(pa + u * hw) || !dry(pb - u * hw) || !dry(pb + u * hw) {
                    continue;
                }
                let (fa, fb) = (m.ground_height(pa), m.ground_height(pb));
                if let Some((wd, wl)) = near_water {
                    if wd < 5.0 && fa.min(fb) < wl - 0.05 {
                        continue;
                    }
                }
                let edge_pen = ((s - total * 0.5) / total).abs();
                let score = edge_pen
                    - if lower_way.is_some() {
                        3.0
                    } else if near_water.is_some_and(|(wd, _)| wd < 6.0) {
                        1.5
                    } else {
                        0.0
                    };
                if best.is_none_or(|b| score < b.0) {
                    best = Some((score, s, pa, pb, hw));
                }
            }
            if let Some((_, s, pa, pb, hw)) = best {
                let (mut fa, mut fb) = (m.ground_height(pa), m.ground_height(pb));
                if let Some((wd, wl)) = water_near_level(pa.lerp(pb, 0.5)) {
                    if wd < 5.0 {
                        fa = fa.max(wl + 0.12);
                        fb = fb.max(wl + 0.12);
                    }
                }
                specs.push((kind, wi, s, pa, pb, hw, fa, fb));
            }
        }
    }
    let mut made: Vec<Underpass> = Vec::new();
    for (kind, wi, s, pa, pb, hw, fa, fb) in specs {
        let floor_hi = fa.max(fb);
        let min_deck = |m: &MapData| {
            let w = &m.ways(kind)[wi];
            let total = w.along_to(w.points.len() - 1);
            m.bridge_height(w, (s - hw).max(0.0))
                .min(m.bridge_height(w, s))
                .min(m.bridge_height(w, (s + hw).min(total)))
        };
        let mut deck = min_deck(m);
        if m.ways(kind)[wi].deck_elevation_m.is_none() && deck - 0.25 - floor_hi < 1.35 {
            for boost in [2.15f32, 2.75] {
                m.ways_mut(kind)[wi].deck_elevation_m = Some(floor_hi + boost + ref_z);
                deck = min_deck(m);
                if deck - 0.25 - floor_hi >= 1.35 {
                    break;
                }
            }
        }
        let clear_h_m = deck - 0.24 - floor_hi;
        if clear_h_m >= 0.45 {
            made.push(Underpass { a: pa, b: pb, half_width_m: hw, floor_a_z: fa, floor_b_z: fb, clear_h_m });
        }
    }
    m.underpasses.extend(made);
}

pub fn drains(m: &mut MapData, a: &Area) {
    m.build_index();
    m.drain_nodes.clear();
    m.drain_pipes.clear();
    m.underpasses.clear();
    let mut observed: Vec<Vec2> = Vec::new();
    for f in a.fixtures.iter().filter(|f| f.kind == FixtureKind::Drain) {
        let mut p = f.position;
        if let Some(b) = m.buildings.iter().find(|b| point_in_polygon(p, &b.footprint)) {
            let (q, _) = sim::map::nearest_on_boundary(&b.footprint, p);
            p = q + (q - p) / q.dist(p).max(1e-3) * 0.3;
        }
        if !m.footing(p).cover.carriageway() {
            p = area::geom::ring_offsets(3.0, 0.25, 16).map(|o| p + o).find(|q| m.kerb_edge(*q) < -0.25).unwrap_or(p);
        }
        if m.in_bounds(p) && !observed.iter().any(|q| q.dist(p) < 0.3) {
            observed.push(p);
        }
    }
    let (gap, mh_gap) = spacing(m, a);
    let mut seeds = collect_inlets(m, a, &observed, gap);
    let (mut j_pts, mut j_edges) = collect_junctions(m, mh_gap);
    for s in &seeds {
        let near = j_pts.iter().any(|p| p.dist(s.pos) < gap.max(30.0));
        if !near {
            let center = s.pos + s.facing * 2.4;
            let jp = if m.in_bounds(center) && !in_building(m, center, 0.3) { center } else { s.pos };
            let idx = j_pts.len();
            j_pts.push(jp);
            if let Some((oi, _)) = j_pts[..idx].iter().enumerate().filter(|(_, p)| p.dist(jp) < gap * 1.4 && !seg_hits_building(m, **p, jp)).min_by(|x, y| x.1.dist(jp).total_cmp(&y.1.dist(jp))) {
                j_edges.push((oi, idx));
            }
        }
    }
    let nj = j_pts.len();
    if nj > 0 && !seeds.is_empty() {
        let mut adj: Vec<Vec<(usize, f32)>> = vec![Vec::new(); nj];
        for &(u, v) in &j_edges {
            let d = j_pts[u].dist(j_pts[v]);
            if d >= 0.5 {
                adj[u].push((v, d));
                adj[v].push((u, d));
            }
        }
        let j_surf: Vec<f32> = j_pts.iter().map(|&p| m.ground_height(p)).collect();
        let mut j_inv: Vec<f32> = j_surf.iter().map(|&z| z - TRUNK_COVER_M).collect();
        let mut parent: Vec<Option<usize>> = vec![None; nj];
        let mut comp: Vec<Option<usize>> = vec![None; nj];
        let mut sinks: Vec<usize> = Vec::new();
        for start in 0..nj {
            if comp[start].is_some() {
                continue;
            }
            let cid = sinks.len();
            let mut members = Vec::new();
            let mut stack = vec![start];
            comp[start] = Some(cid);
            while let Some(u) = stack.pop() {
                members.push(u);
                for &(v, _) in &adj[u] {
                    if comp[v].is_none() {
                        comp[v] = Some(cid);
                        stack.push(v);
                    }
                }
            }
            let sink = *members
                .iter()
                .min_by(|&&x, &&y| {
                    let score = |i: usize| {
                        let p = j_pts[i];
                        let near_water = m.areas.iter().any(|ar| ar.kind == AreaKind::Water && ar.edge_distance(p) < 25.0);
                        let edge = p.x.min(m.width - p.x).min(p.y).min(m.height - p.y) < 16.0;
                        j_surf[i] - if near_water { 2.0 } else if edge { 0.8 } else { 0.0 }
                    };
                    score(x).total_cmp(&score(y))
                })
                .unwrap();
            sinks.push(sink);
            let mut dist = vec![f32::INFINITY; nj];
            let mut order = Vec::new();
            let mut heap: BinaryHeap<Reverse<(i64, usize)>> = BinaryHeap::new();
            dist[sink] = 0.0;
            heap.push(Reverse((0, sink)));
            while let Some(Reverse((d_mm, u))) = heap.pop() {
                if d_mm as f32 * 1e-3 > dist[u] + 1e-2 {
                    continue;
                }
                order.push(u);
                for &(v, w) in &adj[u] {
                    let nd = dist[u] + w;
                    if nd < dist[v] {
                        dist[v] = nd;
                        parent[v] = Some(u);
                        heap.push(Reverse(((nd * 1000.0) as i64, v)));
                    }
                }
            }
            for &u in order.iter().rev() {
                if let Some(p) = parent[u] {
                    let d = j_pts[u].dist(j_pts[p]);
                    j_inv[p] = j_inv[p].min(j_inv[u] - MIN_SLOPE * d);
                }
            }
        }
        let mut inlet_j: Vec<Option<usize>> = Vec::with_capacity(seeds.len());
        let mut comp_entries = vec![0usize; sinks.len()];
        for s in &seeds {
            let ch = s.pos - s.facing * if s.kind == DrainNodeKind::CurbInlet { 1.0 } else { 0.55 };
            let cost = |j: usize| {
                let d = j_pts[j].dist(ch);
                let align = unit_or(j_pts[j] - ch, s.facing).dot(s.facing);
                d + if align > 0.85 { 12.0 * (align - 0.85) / 0.15 } else { 0.0 }
            };
            let best = (0..nj)
                .filter(|&j| j_pts[j].dist(ch) >= 0.4 && j_pts[j].dist(s.pos) <= gap.max(45.0) && !seg_hits_building(m, ch, j_pts[j]))
                .min_by(|&a, &b| cost(a).total_cmp(&cost(b)));
            inlet_j.push(best);
            if let Some(j) = best {
                comp_entries[comp[j].unwrap()] += 1;
            }
        }
        for cid in 0..sinks.len() {
            if comp_entries[cid] == 1 {
                let s_idx = inlet_j.iter().position(|oj| oj.is_some_and(|j| comp[j] == Some(cid))).unwrap();
                let seed = &seeds[s_idx];
                let j = inlet_j[s_idx].unwrap();
                let opp_pos = j_pts[j] + (j_pts[j] - seed.pos);
                let opp_face = -seed.facing;
                if clear_inlet(m, opp_pos, opp_face) && opp_pos.dist(seed.pos) >= 3.0 {
                    let inner = opp_pos - opp_face * 1.05;
                    let kind = if !in_building(m, inner, 0.25) { DrainNodeKind::CurbInlet } else { DrainNodeKind::GrateInlet };
                    seeds.push(InletSeed { pos: opp_pos, facing: opp_face, kind, recorded: false });
                    inlet_j.push(Some(j));
                    comp_entries[cid] += 1;
                }
            }
        }
        let mut outfalls: Vec<Option<(Vec2, Vec2)>> = vec![None; sinks.len()];
        for (cid, &sink) in sinks.iter().enumerate() {
            if comp_entries[cid] == 0 {
                continue;
            }
            if let Some((op, od)) = outfall_spot(m, j_pts[sink], j_inv[sink]) {
                outfalls[cid] = Some((op, od));
                comp_entries[cid] += 1;
            }
        }
        let mut j_node: Vec<Option<u32>> = vec![None; nj];
        let known_mh = a.known.fixtures.contains(&FixtureKind::Manhole);
        let mut mh_placed: Vec<Vec2> = m.props.iter().filter(|p| p.kind.fixture() == Some(FixtureKind::Manhole)).map(|p| p.pos).collect();
        let mut inlet_inv: Vec<f32> = vec![0.0; seeds.len()];
        for (si, s) in seeds.iter().enumerate() {
            let Some(j) = inlet_j[si] else { continue };
            let cid = comp[j].unwrap();
            if comp_entries[cid] < 2 {
                continue;
            }
            let surf = m.ground_height(s.pos);
            let chamber = s.pos - s.facing * if s.kind == DrainNodeKind::CurbInlet { 1.0 } else { 0.55 };
            let d = chamber.dist(j_pts[j]).max(0.5);
            let mut iz = (j_inv[j] + LATERAL_SLOPE * d).min(surf - INLET_DROP_M);
            if iz < j_inv[j] + 0.04 {
                j_inv[j] = iz - 0.05;
                let mut cur = j;
                while let Some(p) = parent[cur] {
                    let dd = j_pts[cur].dist(j_pts[p]);
                    j_inv[p] = j_inv[p].min(j_inv[cur] - MIN_SLOPE * dd);
                    cur = p;
                }
            }
            iz = iz.max(j_inv[j] + 0.04).min(surf - 0.55);
            inlet_inv[si] = iz;
        }
        for j in 0..nj {
            let cid = comp[j].unwrap();
            if comp_entries[cid] < 2 {
                continue;
            }
            let dir = parent[j].map_or(Vec2::new(1.0, 0.0), |p| unit_or(j_pts[p] - j_pts[j], Vec2::new(1.0, 0.0)));
            let nid = m.drain_nodes.len() as u32;
            m.drain_nodes.push(DrainNode {
                kind: DrainNodeKind::Junction,
                pos: j_pts[j],
                facing: dir,
                surface_z: j_surf[j],
                invert_z: j_inv[j],
                radius_m: 0.52,
                aperture_w_cm: 0.0,
                aperture_h_cm: 0.0,
                recorded: false,
            });
            j_node[j] = Some(nid);
            if !known_mh && m.footing(j_pts[j]).cover.carriageway() && mh_placed.iter().all(|h| h.dist(j_pts[j]) > 12.0) {
                mh_placed.push(j_pts[j]);
                fixtures::place(m, FixtureKind::Manhole, j_pts[j], Vec2::new(0.0, 1.0), None, None);
            }
        }
        for j in 0..nj {
            let (Some(u), Some(p)) = (j_node[j], parent[j].and_then(|p| j_node[p])) else { continue };
            let (uz, pz) = (m.drain_nodes[u as usize].invert_z, m.drain_nodes[p as usize].invert_z);
            if m.drain_nodes[u as usize].pos.dist(m.drain_nodes[p as usize].pos) >= 0.4 {
                m.drain_pipes.push(DrainPipe { kind: DrainPipeKind::Trunk, from: u, to: p, radius_m: TRUNK_R, from_z: uz, to_z: pz });
            }
        }
        for (si, s) in seeds.iter().enumerate() {
            let Some(j) = inlet_j[si] else { continue };
            let Some(jn) = j_node[j] else { continue };
            let surf = m.ground_height(s.pos);
            let (aw, ah, rad) = match s.kind {
                DrainNodeKind::CurbInlet => (CURB_W_CM, CURB_H_CM, 0.44),
                _ => (GRATE_W_CM, GRATE_H_CM, 0.40),
            };
            let iz = inlet_inv[si].min(surf - 0.5).max(m.drain_nodes[jn as usize].invert_z + 0.02);
            let node = DrainNode {
                kind: s.kind,
                pos: s.pos,
                facing: s.facing,
                surface_z: surf,
                invert_z: iz,
                radius_m: rad,
                aperture_w_cm: aw,
                aperture_h_cm: ah,
                recorded: s.recorded,
            };
            if node.chamber_pos().dist(m.drain_nodes[jn as usize].pos) < 0.3 {
                continue;
            }
            let nid = m.drain_nodes.len() as u32;
            m.drain_nodes.push(node);
            let jz = m.drain_nodes[jn as usize].invert_z;
            m.drain_pipes.push(DrainPipe { kind: DrainPipeKind::Lateral, from: nid, to: jn, radius_m: LATERAL_R, from_z: iz, to_z: jz });
        }
        for (cid, &sink) in sinks.iter().enumerate() {
            let (Some(sn), Some((op, od))) = (j_node[sink], outfalls[cid]) else { continue };
            let sz = m.drain_nodes[sn as usize].invert_z;
            let d = m.drain_nodes[sn as usize].pos.dist(op);
            if d < 0.5 {
                continue;
            }
            let osurf = m.ground_height(op);
            let oinv = (sz - MIN_SLOPE * d).min(osurf - 0.35);
            let r = TRUNK_R + 0.02;
            let ap = r * 200.0;
            let on = m.drain_nodes.len() as u32;
            m.drain_nodes.push(DrainNode {
                kind: DrainNodeKind::Outfall,
                pos: op,
                facing: od,
                surface_z: osurf,
                invert_z: oinv,
                radius_m: r,
                aperture_w_cm: ap,
                aperture_h_cm: ap,
                recorded: false,
            });
            m.drain_pipes.push(DrainPipe { kind: DrainPipeKind::Trunk, from: sn, to: on, radius_m: r, from_z: sz, to_z: oinv });
        }
    }
    add_culverts(m, a);
    build_underpasses(m);
    m.build_index();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sloped_terrain_builds_downhill_network_culvert_and_underpass() {
        let mut a = Area::default();
        a.place.size_m = 120.0;
        let (gw, gh, step) = (13u32, 13u32, 10.0f32);
        let elevs = (0..gh)
            .flat_map(|y| (0..gw).map(move |x| Some(12.0 - x as f32 * 0.45 - y as f32 * 0.1)))
            .collect();
        a.terrain = Some(area::Terrain { origin: Vec2::ZERO, spacing_m: step, width: gw, height: gh, elevations_m: elevs, reference_m: 0.0 });
        a.drainage = Some(area::Drainage { drain_spacing_m: Some(26.0), ..Default::default() });
        a.streets.push(area::Street {
            kind: area::StreetKind::Road,
            line: vec![Vec2::new(6.0, 50.0), Vec2::new(114.0, 50.0)],
            width_m: Some(8.0),
            paved: true,
            class: Some(area::StreetClass::Residential),
            ..Default::default()
        });
        a.streets.push(area::Street {
            kind: area::StreetKind::Road,
            line: vec![Vec2::new(60.0, 6.0), Vec2::new(60.0, 114.0)],
            width_m: Some(7.0),
            paved: true,
            class: Some(area::StreetClass::Residential),
            ..Default::default()
        });
        a.streets.push(area::Street {
            kind: area::StreetKind::Path,
            line: vec![Vec2::new(14.0, 92.0), Vec2::new(46.0, 92.0)],
            width_m: Some(2.4),
            paved: true,
            bridge: true,
            ..Default::default()
        });
        a.streets.push(area::Street {
            kind: area::StreetKind::Path,
            line: vec![Vec2::new(44.0, 28.0), Vec2::new(76.0, 28.0)],
            width_m: Some(2.4),
            paved: true,
            bridge: true,
            ..Default::default()
        });
        a.kerbs.push(area::Kerb { line: vec![Vec2::new(6.0, 46.0), Vec2::new(114.0, 46.0)], kind: Some(area::KerbKind::Raised) });
        a.kerbs.push(area::Kerb { line: vec![Vec2::new(6.0, 54.0), Vec2::new(114.0, 54.0)], kind: Some(area::KerbKind::Raised) });
        a.watercourses.push(area::Watercourse {
            kind: area::WatercourseKind::Stream,
            line: vec![Vec2::new(30.0, 76.0), Vec2::new(30.0, 112.0)],
            width_m: Some(2.4),
            culvert: false,
            name: Some("Brook".into()),
        });
        a.watercourses.push(area::Watercourse {
            kind: area::WatercourseKind::Stream,
            line: vec![Vec2::new(88.0, 20.0), Vec2::new(88.0, 80.0)],
            width_m: Some(2.0),
            culvert: false,
            name: Some("Run".into()),
        });

        let mut m = crate::gamify_area(&a, crate::DEFAULT_SEED).expect("map builds");
        assert!(m.validate().is_ok(), "validate failed: {:?}", m.validate());
        let entries = m.drain_nodes.iter().filter(|n| n.kind.is_entry()).count();
        let junctions = m.drain_nodes.iter().filter(|n| n.kind == DrainNodeKind::Junction).count();
        assert!(entries >= 4, "multi-inlet network expected, got {entries}");
        assert!(junctions >= 2, "junction spine expected, got {junctions}");
        assert!(m.drain_pipes.iter().all(|p| p.from_z >= p.to_z - 1e-3), "every pipe must slope downhill");
        assert!(m.drain_pipes.iter().any(|p| p.kind == DrainPipeKind::Lateral));
        assert!(m.drain_pipes.iter().any(|p| p.kind == DrainPipeKind::Trunk));
        assert!(m.drain_pipes.iter().any(|p| p.kind == DrainPipeKind::Culvert), "road-crossed stream builds culvert");
        for n in m.drain_nodes.iter().filter(|n| n.kind == DrainNodeKind::CulvertPortal) {
            if let Some(wl) = near_water_level(&m, n.pos) {
                let crown = n.invert_z + 2.0 * n.radius_m;
                assert!(crown > wl + 0.25, "culvert arch must daylight above water: crown={crown:.2} water={wl:.2} pos={:?}", n.pos);
            }
        }
        for i in 0..m.drain_nodes.len() {
            assert!(m.drain_pipes.iter().any(|p| p.from as usize == i || p.to as usize == i), "no orphan drain node {i}");
        }
        assert!(m.underpasses.len() >= 2, "stream and road bridges build enterable underpasses");
        for u in &m.underpasses {
            assert!(m.water_at(u.a).is_none() && m.water_at(u.b).is_none(), "underpass portals must be dry: {u:?}");
        }
        let road_oh = m.roads[1].outer_half();
        assert!(m.underpasses.iter().any(|u| u.half_width_m >= road_oh), "road underpass clears lower road outer_half {road_oh}");
        let h0 = m.content_hash();
        m.drain_nodes[0].invert_z -= 0.05;
        let h1 = m.content_hash();
        assert_ne!(h0, h1, "content_hash tracks drain_nodes");
        m.underpasses[0].clear_h_m += 0.1;
        let h2 = m.content_hash();
        assert_ne!(h1, h2, "content_hash tracks underpasses");
    }

    #[test]
    fn non_road_culvert_uses_dry_surface_elevation() {
        let mut a = area::Area::default();
        a.place.size_m = 100.0;
        a.watercourses.push(area::Watercourse {
            kind: area::WatercourseKind::Ditch,
            line: vec![Vec2::new(20.0, 50.0), Vec2::new(40.0, 50.0)],
            width_m: Some(1.6),
            culvert: true,
            name: None,
        });
        let m = crate::gamify_area(&a, crate::DEFAULT_SEED).expect("map builds");
        let portals: Vec<_> = m.drain_nodes.iter().filter(|n| n.kind == DrainNodeKind::CulvertPortal).collect();
        assert_eq!(portals.len(), 2);
        for n in portals {
            let crown = n.invert_z + 2.0 * n.radius_m;
            assert!(crown <= n.surface_z - 0.09, "non-road culvert crown must stay buried under dry ground: crown={crown:.2} surf={:.2}", n.surface_z);
        }
    }
}
