//! Streets as the photo shows them: the carriageway's real width (kerb to kerb), the grass verge between kerb and
//! sidewalk, and the sidewalk's width (or that there is none).
//!
//! Every road is crossed by profiles every [`STEP_M`]: from the centreline outward on each side the photo is read
//! (registered like the yard detection) and each sample is asphalt (as grey as the road's own middle), concrete
//! (clearly lighter and as grey), vegetation (near-infrared, or green) or other (a car, a shadow, a driveway's
//! paving). The carriageway ends where asphalt stops for good (a parked car is stepped over); the verge is the
//! vegetation after it; the sidewalk the concrete after that. Profiles hidden under trees or crossing a junction or
//! a driveway are dropped; a road needs [`MIN_PROFILES`] good ones to be measured, and then takes their medians.
//! Where nothing could be measured, the road keeps its OSM or default width and its sidewalk stays unknown.

use crate::aerial::Aerial;
use crate::scene::{dist_seg, dist_to_way, point_in_polygon, Scene, Vec2, YardKind};

/// Profiles this close to another road's centreline cross a junction.
const JUNCTION_M: f32 = 9.0;

/// Profile spacing along a road, metres.
pub const STEP_M: f32 = 4.0;
/// How far out a profile reads, metres from the centreline.
const REACH_M: f32 = 14.0;
pub const MIN_PROFILES: usize = 6;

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
    /// Luma, saturation and vegetation flag at a map point (in the registered frame).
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
            return None; // no data
        }
        Some((l, sat, veg))
    }
}

/// One side of one profile: (carriageway edge, verge width, sidewalk width) from the centreline, if readable.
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
    // A divided road mapped as one centreline starts on its median: skip up to 6 m of planting or kerb to the first
    // 1.5 m of road. Otherwise the first 1.5 m must be road: else a tree or a car hides the middle.
    let lead = v.iter().position(|(_, s)| *s == S::Asphalt).filter(|&k| v[k].0 <= 6.0).unwrap_or(0);
    let v: Vec<(f32, S)> = if lead > 0 && v[..lead].iter().any(|(_, s)| *s == S::Veg) { v[lead..].to_vec() } else { v };
    let first: Vec<&(f32, S)> = v.iter().take_while(|(d, _)| *d <= v[0].0 + 1.5).collect();
    if first.iter().filter(|(_, s)| *s == S::Asphalt).count() * 3 < first.len() * 2 {
        return None;
    }
    // Carriageway edge: the last asphalt sample before a run of 0.6 m with none; a run of "other" up to 3 m long with
    // asphalt after it (a parked car) does not end it.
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
        let car = v[i..j].iter().all(|(_, s)| *s == S::Other) && gap_m <= 3.0 && j < v.len();
        if j - i >= run_n && !car {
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
    // Verge: vegetation right after the edge (a sample or two of kerb in between is allowed).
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
    // Sidewalk: concrete starting within 0.4 m.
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

/// Sidewalks mapped in OSM as their own footways (`footway=sidewalk`, imported as paths): a path running parallel
/// to a road, 1-9 m beyond its kerb, along most of its length on both sides, is that road's sidewalk. The road then
/// draws none of its own (`walk_m` 0) and the strip between its kerb and the footway is its grass verge. Returns
/// which roads were set (the photo does not measure those again).
pub fn from_osm_sidewalks(m: &mut Scene) -> Vec<bool> {
    let mut done = vec![false; m.roads.len()];
    let paths = m.paths.clone();
    for (wi, w) in m.roads.clone().iter().enumerate() {
        let (mut offs, mut hits, mut n) = (Vec::new(), [0usize; 2], 0usize);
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
                    // The nearest parallel footway on this side, 1-9 m beyond the kerb.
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
                            // Where the line through c along the normal meets the footway segment.
                            let d = dist_seg(c, ps[0], ps[1]);
                            let mid = Vec2::new((ps[0].x + ps[1].x) * 0.5, (ps[0].y + ps[1].y) * 0.5);
                            let on_side = ((mid.x - c.x) * nrm.x + (mid.y - c.y) * nrm.y) * side > 0.0;
                            let beyond = d - w.width * 0.5;
                            if on_side && (1.0..=9.0).contains(&beyond) && best.is_none_or(|b| d < b) {
                                best = Some(d);
                            }
                        }
                    }
                    if let Some(d) = best {
                        hits[k] += 1;
                        offs.push(d);
                    }
                }
            }
        }
        if n < 3 || hits[0] * 2 < n || hits[1] * 2 < n {
            continue;
        }
        let d = median(&mut offs);
        let path_w = paths.iter().map(|p| p.width).fold(1.5f32, f32::min).max(1.2);
        let r = &mut m.roads[wi];
        r.verge_m = ((d - r.width * 0.5 - path_w * 0.5).max(0.0) * 10.0).round() / 10.0;
        r.walk_m = 0.0;
        r.walk_measured = true;
        done[wi] = true;
    }
    done
}

/// Measure every road on the photo (registered by `shift`, as `detect::ClassMap::shift_m`) and set its width,
/// verge and sidewalk. Roads flagged in `skip` (their sidewalks are mapped) keep them, but their width is measured.
pub fn measure(m: &mut Scene, a: &Aerial, shift: (f64, f64), skip: &[bool]) {
    let ph = Photo { a, shift, nir: a.has_nir() };
    let step = (a.m_per_px() as f32 * 0.6).clamp(0.08, 0.3);
    let drives: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| y.outline.clone()).collect();
    let roads = m.roads.clone();
    for (wi, w) in roads.iter().enumerate() {
        // The road's own asphalt: median luma along the centreline (non-vegetation samples).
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
        let (mut edges, mut verges, mut walks) = (Vec::new(), Vec::new(), Vec::new());
        // Sidewalks per side (+n and -n of the way's direction): a street can have one on one side only.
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
                    // A driveway crossing the verge and sidewalk here makes it all paving: skip.
                    let probe = Vec2::new(c.x + nn.x * (w.width * 0.5 + 2.0), c.y + nn.y * (w.width * 0.5 + 2.0));
                    if drives.iter().any(|d| point_in_polygon(probe, d)) {
                        continue;
                    }
                    if let Some((e, v, k)) = profile(&ph, c, nn, step, asphalt) {
                        edges.push(e);
                        verges.push(v);
                        walks.push(k);
                        side_walks[(side < 0.0) as usize].push(k);
                        sides += 1;
                    }
                }
            }
        }
        if sides < MIN_PROFILES {
            continue;
        }
        let half = median(&mut edges);
        let osm = w.width;
        // Up to twice the OSM width for an arterial (8 m or wider in OSM: mapped by its lanes alone, it misses its median
        // and bike lanes), 30 m at most; a residential street, lane or service road by 30 % at most (Duesseldorf: a 4.5 m
        // service track beside a gravel brownfield read 9 m, a 6.5 m forest lane 9.9 m: bare ground and gravel look
        // like the road); a service road (an access road or track) not at all.
        let hi = if osm >= 8.0 {
            (osm * 2.2).min(30.0)
        } else if w.service {
            osm
        } else {
            osm * 1.3
        }
        .max(osm);
        let width = (half * 2.0).clamp((osm * 0.6).max(4.0).min(hi), hi);
        // Each side is decided on its own: a street with a sidewalk on one side only gets it on that side
        // (Livermore's north street). Index 0 is the left of the way's direction.
        // A side is drawn without one only when its profiles clearly show none (6 or more, under 15 % with paving),
        // not when they failed (parked cars, shade, drive aprons: Fresno's Blosser east side).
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
        r.width = (width * 10.0).round() / 10.0;
        if !skip.get(wi).copied().unwrap_or(false) {
            r.verge_m = (verge * 10.0).round() / 10.0;
            r.walk_m = (walk * 10.0).round() / 10.0;
            r.walk_sides = walk_sides;
            r.walk_measured = true;
        }
    }
}
