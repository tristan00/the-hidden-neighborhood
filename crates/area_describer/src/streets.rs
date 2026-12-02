use crate::aerial::Aerial;
use crate::authority::{SidewalkClaim, SourceKind};
use crate::scene::{dist_seg, dist_to_way, point_in_polygon, Scene, Vec2, YardKind};

const JUNCTION_M: f32 = 9.0;

const STEP_M: f32 = 4.0;
const REACH_M: f32 = 14.0;
const MIN_PROFILES: usize = 6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum S {
    Asphalt,
    Concrete,
    Veg,
    Other,
}

struct Photo<'a> {
    a: &'a Aerial,
    shift: (f64, f64),
    nir: bool,
}

impl Photo<'_> {
    fn sample(&self, p: Vec2) -> Option<(f32, f32, bool)> {
        let (c, r) = self.a.px(p.x as f64 - self.shift.0, p.y as f64 - self.shift.1)?;
        let [rr, gg, bb] = self.a.rgb_at(c, r);
        let (rf, gf, bf) = (rr as f32, gg as f32, bb as f32);
        let l = 0.299 * rf + 0.587 * gf + 0.114 * bf;
        let mx = rf.max(gf).max(bf);
        let mn = rf.min(gf).min(bf);
        let sat = if mx < 1.0 { 0.0 } else { (mx - mn) / mx };
        let veg = if self.nir {
            let n = self.a.nir[r * self.a.w + c] as f32;
            (n - rf) / (n + rf).max(1.0) > 0.15
        } else {
            gf > rf + 8.0 && gf > bf + 4.0
        };
        if mx < 4.0 {
            return None;
        }
        Some((l, sat, veg))
    }
}

fn profile(ph: &Photo, c: Vec2, n: Vec2, step: f32, asphalt: f32) -> Option<(f32, f32, f32)> {
    let mut v = Vec::new();
    let mut d = 0.0;
    while d <= REACH_M {
        let q = Vec2::new(c.x + n.x * d, c.y + n.y * d);
        let s = match ph.sample(q) {
            None => return None,
            Some((_, _, true)) => S::Veg,
            Some((l, sat, false)) if (l - asphalt).abs() <= 22.0 && sat < 0.25 => S::Asphalt,
            Some((l, sat, false)) if l >= asphalt + 26.0 && sat < 0.2 => S::Concrete,
            _ => S::Other,
        };
        v.push((d, s));
        d += step;
    }
    let lead = v.iter().position(|(_, s)| *s == S::Asphalt).filter(|&k| v[k].0 <= 6.0).unwrap_or(0);
    let v: Vec<(f32, S)> = if lead > 0 && v[..lead].iter().any(|(_, s)| *s == S::Veg) { v[lead..].to_vec() } else { v };
    let first: Vec<&(f32, S)> = v.iter().take_while(|(d, _)| *d <= v[0].0 + 1.5).collect();
    if first.iter().filter(|(_, s)| *s == S::Asphalt).count() * 3 < first.len() * 2 {
        return None;
    }
    let run_n = (0.6 / step).ceil() as usize;
    let mut edge = None;
    let mut i = 0;
    while i < v.len() {
        if v[i].1 == S::Asphalt {
            i += 1;
            continue;
        }
        let j = (i..v.len()).find(|&k| v[k].1 == S::Asphalt).unwrap_or(v.len());
        let gap_m = (j - i) as f32 * step;
        let obstruction = j < v.len() && (v[i..j].iter().all(|(_, s)| *s == S::Other) && gap_m <= 3.0 || v[i..j].iter().all(|(_, s)| matches!(s, S::Other | S::Concrete)) && gap_m <= 1.2);
        if j - i >= run_n && !obstruction {
            edge = Some(v[i].0);
            break;
        }
        i = j;
    }
    let edge = edge?;
    if !(1.8..=12.0).contains(&edge) {
        return None;
    }
    let k0 = v.iter().position(|(d, _)| *d >= edge)?;
    let mut k = k0;
    while k < v.len() && v[k].1 != S::Veg && v[k].0 - edge < 0.4 {
        k += 1;
    }
    let vs = k;
    while k < v.len() && v[k].1 == S::Veg {
        k += 1;
    }
    let verge = if k > vs { v[k - 1].0 - v[vs].0 + step } else { 0.0 };
    let k1 = if k > vs { k } else { k0 };
    let mut k = k1;
    while k < v.len() && v[k].1 != S::Concrete && v[k].0 - v[k1.min(v.len() - 1)].0 < 0.4 {
        k += 1;
    }
    let ws = k;
    while k < v.len() && v[k].1 == S::Concrete {
        k += 1;
    }
    let walk = if k > ws { v[k - 1].0 - v[ws].0 + step } else { 0.0 };
    let walk = if (0.8..=3.5).contains(&walk) { walk } else { 0.0 };
    Some((edge, if verge <= 6.0 { verge } else { 0.0 }, walk))
}

fn median(v: &mut [f32]) -> f32 {
    v.sort_by(|a, b| a.total_cmp(b));
    if v.is_empty() {
        0.0
    } else {
        v[v.len() / 2]
    }
}

pub fn from_osm_sidewalks(m: &mut Scene) {
    let paths = m.paths.clone();
    for (wi, w) in m.roads.clone().iter().enumerate() {
        let (mut hits, mut n) = ([0usize; 2], 0usize);
        for seg in w.points.windows(2) {
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            if len < 2.0 {
                continue;
            }
            let u = Vec2::new((seg[1].x - seg[0].x) / len, (seg[1].y - seg[0].y) / len);
            let nrm = Vec2::new(-u.y, u.x);
            let mut s = 1.0;
            while s < len - 1.0 {
                let c = Vec2::new(seg[0].x + u.x * s, seg[0].y + u.y * s);
                s += STEP_M;
                n += 1;
                for (k, side) in [1.0f32, -1.0].iter().enumerate() {
                    let mut best: Option<f32> = None;
                    for p in &paths {
                        for ps in p.points.windows(2) {
                            let pl = (ps[1].x - ps[0].x).hypot(ps[1].y - ps[0].y);
                            if pl < 1.0 {
                                continue;
                            }
                            let cos = ((ps[1].x - ps[0].x) * u.x + (ps[1].y - ps[0].y) * u.y).abs() / pl;
                            if cos < 0.95 {
                                continue;
                            }
                            let d = dist_seg(c, ps[0], ps[1]);
                            let mid = Vec2::new((ps[0].x + ps[1].x) * 0.5, (ps[0].y + ps[1].y) * 0.5);
                            let on_side = ((mid.x - c.x) * nrm.x + (mid.y - c.y) * nrm.y) * side > 0.0;
                            let beyond = d - w.width * 0.5;
                            if on_side && (1.0..=9.0).contains(&beyond) && best.is_none_or(|b| d < b) {
                                best = Some(d);
                            }
                        }
                    }
                    if best.is_some() {
                        hits[k] += 1;
                    }
                }
            }
        }
        if n < 3 || hits[0] * 2 < n || hits[1] * 2 < n {
            continue;
        }
        m.roads[wi].set_sidewalk(SourceKind::Osm, SidewalkClaim::SeparatePaths);
    }
}

pub fn measure(m: &mut Scene, a: &Aerial, shift: (f64, f64)) {
    let ph = Photo { a, shift, nir: a.has_nir() };
    let step = (a.m_per_px() as f32 * 0.6).clamp(0.08, 0.3);
    let drives: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| y.outline.clone()).collect();
    let roads = m.roads.clone();
    for (wi, w) in roads.iter().enumerate() {
        let mut centre = Vec::new();
        for seg in w.points.windows(2) {
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            let mut s = 1.0;
            while s < len - 1.0 {
                let t = s / len;
                let p = Vec2::new(seg[0].x + (seg[1].x - seg[0].x) * t, seg[0].y + (seg[1].y - seg[0].y) * t);
                if let Some((l, sat, false)) = ph.sample(p) {
                    if sat < 0.25 {
                        centre.push(l);
                    }
                }
                s += 1.0;
            }
        }
        if centre.len() < 10 {
            continue;
        }
        let asphalt = median(&mut centre);
        let (mut edges, mut verges, mut walks) = ([Vec::new(), Vec::new()], Vec::new(), Vec::new());
        let mut side_walks: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
        let mut sides = 0usize;
        for seg in w.points.windows(2) {
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            if len < 3.0 {
                continue;
            }
            let u = Vec2::new((seg[1].x - seg[0].x) / len, (seg[1].y - seg[0].y) / len);
            let n = Vec2::new(-u.y, u.x);
            let mut s = STEP_M * 0.5;
            while s < len {
                let c = Vec2::new(seg[0].x + u.x * s, seg[0].y + u.y * s);
                s += STEP_M;
                let junction = roads.iter().enumerate().any(|(k, o)| k != wi && dist_to_way(c, o) < JUNCTION_M);
                if junction {
                    continue;
                }
                for side in [1.0f32, -1.0] {
                    let nn = Vec2::new(n.x * side, n.y * side);
                    let probe = Vec2::new(c.x + nn.x * (w.width * 0.5 + 2.0), c.y + nn.y * (w.width * 0.5 + 2.0));
                    if drives.iter().any(|d| point_in_polygon(probe, d)) {
                        continue;
                    }
                    if let Some((e, v, k)) = profile(&ph, c, nn, step, asphalt) {
                        edges[(side < 0.0) as usize].push(e);
                        verges.push(v);
                        walks.push(k);
                        side_walks[(side < 0.0) as usize].push(k);
                        sides += 1;
                    }
                }
            }
        }
        if sides < MIN_PROFILES || edges.iter().any(|side| side.len() < 3) {
            continue;
        }
        let measured_width = median(&mut edges[0]) + median(&mut edges[1]);
        let osm = w.width;
        let hi = if osm >= 8.0 {
            (osm * 2.2).min(30.0)
        } else if w.service {
            osm
        } else {
            osm * 1.3
        }
        .max(osm);
        let width = measured_width.clamp((osm * 0.6).max(4.0).min(hi), hi);
        let side_has = |v: &Vec<f32>| v.len() >= 3 && v.iter().filter(|k| **k > 0.0).count() * 5 >= v.len() * 2;
        let side_lacks = |v: &Vec<f32>| v.len() >= 6 && v.iter().filter(|k| **k > 0.0).count() * 100 < v.len() * 15;
        let (left_walk, right_walk) = (side_has(&side_walks[0]), side_has(&side_walks[1]));
        let with_walk = left_walk || right_walk;
        let walk_sides = match (left_walk, right_walk) {
            (true, false) if side_lacks(&side_walks[1]) => crate::scene::WalkSides::Left,
            (false, true) if side_lacks(&side_walks[0]) => crate::scene::WalkSides::Right,
            _ => crate::scene::WalkSides::Both,
        };
        let walk = if with_walk { median(&mut walks.iter().copied().filter(|k| *k > 0.0).collect::<Vec<_>>()).clamp(0.9, 3.0) } else { 0.0 };
        let verge = if with_walk {
            median(&mut verges).clamp(0.0, 4.0)
        } else {
            0.0
        };
        let r = &mut m.roads[wi];
        let lane_floor = w.lanes.map_or_else(|| if w.cycle_lane_sides.is_some() && w.oneway == Some(false) { 5.0 } else { 0.0 }, |n| n as f32 * 2.5);
        let cycle_floor = w.cycle_lane_sides.map_or(0.0, |s| if s == area::Sides::Both { 3.0 } else { 1.5 });
        let rounded_w = ((width.max(lane_floor + cycle_floor)) * 10.0).round() / 10.0;
        let reliable = (rounded_w - measured_width).abs() <= 0.06 && edges.iter().all(|side| {
            let mut values = side.clone();
            let med = median(&mut values);
            let mut deviations: Vec<_> = values.iter().map(|v| (v - med).abs()).collect();
            median(&mut deviations) <= (med * 0.1).max(0.3)
        });
        if reliable {
            r.set_width(SourceKind::AerialHeuristic, rounded_w);
        } else if !r.width_claim.is_known() {
            r.width = rounded_w;
        }
        if walk > 0.0 {
            r.set_sidewalk(SourceKind::AerialHeuristic, SidewalkClaim::Present {
                walk_m: Some((walk * 10.0).round() / 10.0),
                verge_m: Some((verge * 10.0).round() / 10.0),
                sides: walk_sides,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Way;

    #[test]
    fn road_marking_does_not_end_carriageway_profile() {
        let mut rgb = Vec::new();
        for _ in 0..400 {
            for x in 0..400 {
                let d = x as f32 * 0.1 - 20.0;
                rgb.extend(if (2.0..3.0).contains(&d) || (5.0..6.5).contains(&d) { [190, 190, 190] } else if d >= 6.5 { [40, 160, 40] } else { [80, 80, 80] });
            }
        }
        let a = Aerial { w: 400, h: 400, size: 40.0, rgb, nir: vec![0; 160000], date: String::new(), items: String::new() };
        let ph = Photo { a: &a, shift: (0.0, 0.0), nir: false };
        let (edge, _, walk) = profile(&ph, Vec2::new(20.0, 20.0), Vec2::new(1.0, 0.0), 0.1, 80.0).unwrap();
        assert!((edge - 5.0).abs() < 0.2);
        assert!((walk - 1.5).abs() < 0.2);
    }

    #[test]
    fn separate_sidewalk_geometry_does_not_claim_grass() {
        let mut m = Scene::default();
        let mut r = Way::new(vec![Vec2::new(10.0, 20.0), Vec2::new(90.0, 20.0)], 8.0);
        r.set_sidewalk(SourceKind::FineModel, SidewalkClaim::Present { walk_m: Some(1.5), verge_m: Some(0.0), sides: crate::scene::WalkSides::Both });
        m.roads.push(r);
        for y in [10.0, 30.0] { m.paths.push(Way::new(vec![Vec2::new(10.0, y), Vec2::new(90.0, y)], 1.5)); }
        from_osm_sidewalks(&mut m);
        assert_eq!(m.roads[0].export_sidewalk().1, None);
        assert!(!m.roads[0].walk_claim.is_modelled());
    }

    #[test]
    fn a_source_width_and_a_tagged_missing_sidewalk_are_kept() {
        let mut rgb = Vec::new();
        for y in 0..400 {
            let d = ((y as f32 - 200.0) * 0.1).abs();
            for _ in 0..400 {
                rgb.extend(if d < 3.0 { [80, 80, 80] } else if d < 5.0 { [190, 190, 190] } else { [40, 160, 40] });
            }
        }
        let a = Aerial { w: 400, h: 400, size: 40.0, rgb, nir: vec![0; 160000], date: String::new(), items: String::new() };
        let road = Way::new(vec![Vec2::new(2.0, 20.0), Vec2::new(38.0, 20.0)], 5.0);
        let mut m = Scene { width: 40.0, height: 40.0, roads: vec![road.clone()], ..Default::default() };
        measure(&mut m, &a, (0.0, 0.0));
        let w = &m.roads[0];
        assert!(w.width_claim.is_known() && (w.width - 6.0).abs() < 0.5 && (w.walk_m - 2.0).abs() < 0.4, "{w:?}");
        let mut tagged = road;
        tagged.set_width(SourceKind::Osm, 9.0);
        tagged.set_sidewalk(SourceKind::Osm, SidewalkClaim::Absent);
        m.roads[0] = tagged;
        measure(&mut m, &a, (0.0, 0.0));
        let w = &m.roads[0];
        assert!(w.width == 9.0 && w.walk_m == 0.0 && w.walk_claim.value == Some(SidewalkClaim::Absent));
    }
}
