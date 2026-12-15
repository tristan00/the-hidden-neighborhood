use super::{PoseDef, Track};
use serde::Serialize;

pub(super) fn travel_axis(pos: &[[f64; 2]], i: usize, t: &Track) -> Option<f64> {
    let (axis, m, near) = local_axis(pos, i, t)?;
    let along: Vec<f64> = near.iter().map(|q| (q[0] - m[0]) * axis[0] + (q[1] - m[1]) * axis[1]).collect();
    let sign = (along.last()? - along.first()?).signum();
    Some((sign * axis[0]).atan2(sign * axis[1]).to_degrees().rem_euclid(map::units::DEG_TURN))
}

pub(super) fn across_track(pos: &[[f64; 2]], i: usize, t: &Track) -> Option<f64> {
    let (axis, m, _) = local_axis(pos, i, t)?;
    let q = pos[i];
    Some(((q[0] - m[0]) * -axis[1] + (q[1] - m[1]) * axis[0]).abs())
}

fn local_axis(pos: &[[f64; 2]], i: usize, t: &Track) -> Option<([f64; 2], [f64; 2], Vec<[f64; 2]>)> {
    let near: Vec<[f64; 2]> = (i.saturating_sub(t.photos)..(i + t.photos + 1).min(pos.len()))
        .map(|j| pos[j])
        .filter(|q| (q[0] - pos[i][0]).hypot(q[1] - pos[i][1]) <= t.radius)
        .collect();
    let n = near.len() as f64;
    let m = near.iter().fold([0.0, 0.0], |a, q| [a[0] + q[0] / n, a[1] + q[1] / n]);
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for q in &near {
        let (dx, dy) = (q[0] - m[0], q[1] - m[1]);
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (tr, det) = (sxx + syy, sxx * syy - sxy * sxy);
    let disc = (tr * tr / 4.0 - det).max(0.0).sqrt();
    let (l1, l2) = (tr / 2.0 + disc, (tr / 2.0 - disc).max(0.0));
    if l1 <= 0.0 || (l2 / l1).sqrt() > t.bend {
        return None;
    }
    let axis = [theta.cos(), theta.sin()];
    let along: Vec<f64> = near.iter().map(|q| (q[0] - m[0]) * axis[0] + (q[1] - m[1]) * axis[1]).collect();
    let span = along.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - along.iter().cloned().fold(f64::INFINITY, f64::min);
    (span >= t.min_span).then_some((axis, m, near))
}

pub(super) fn road_ahead(road: &[bool], w: usize, h: usize, hfov: f64, d: &PoseDef) -> Option<(f64, f64)> {
    let part = largest_part(road, w, h)?;
    let f = w as f64 / 2.0 / (hfov.to_radians() / 2.0).tan();
    let bins = (map::units::DEG_TURN / d.bin_deg).round() as usize;
    let mut reach = vec![f64::NEG_INFINITY; bins];
    for u in 0..w {
        let Some(v) = (0..h).find(|&v| part[v * w + u]) else { continue };
        let (x, y) = ((u as f64 + 0.5 - w as f64 / 2.0) / f, (h as f64 / 2.0 - v as f64 - 0.5) / f);
        let az = x.atan().to_degrees();
        let el = y.atan2(x.hypot(1.0)).to_degrees();
        let b = ((az / d.bin_deg).round() as i64).rem_euclid(bins as i64) as usize;
        reach[b] = reach[b].max(el);
    }
    let r: Vec<f64> = (0..bins).map(|b| reach[b].max(reach[(b + 1) % bins]).max(reach[(b + bins - 1) % bins])).collect();
    let (top, rmax) = r.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1))?;
    if !rmax.is_finite() {
        return None;
    }
    let far: Vec<bool> = r.iter().map(|&x| x >= rmax - d.plateau_deg).collect();
    if far.iter().all(|&x| x) {
        return None;
    }
    let (mut s, mut e) = (top, top);
    while far[(s + bins - 1) % bins] {
        s = (s + bins - 1) % bins;
    }
    while far[(e + 1) % bins] {
        e = (e + 1) % bins;
    }
    let n = (e + bins - s) % bins + 1;
    let mid = s as f64 + (n as f64 - 1.0) / 2.0;
    let turn = (mid * d.bin_deg + map::units::DEG_TURN / 2.0).rem_euclid(map::units::DEG_TURN) - map::units::DEG_TURN / 2.0;
    let side = (d.side_deg / d.bin_deg).round() as usize;
    let sides = r[(s + bins - side) % bins].max(r[(e + side) % bins]);
    let half = hfov / 2.0;
    (n as f64 * d.bin_deg <= d.narrow_deg && turn.abs() <= half - d.side_deg && sides <= rmax - d.drop_deg).then_some((turn, rmax))
}

fn largest_part(m: &[bool], w: usize, h: usize) -> Option<Vec<bool>> {
    let mut lab = vec![0u32; m.len()];
    let (mut best, mut best_n, mut next) = (0u32, 0usize, 0u32);
    let mut stack = vec![];
    for i in 0..m.len() {
        if !m[i] || lab[i] != 0 {
            continue;
        }
        next += 1;
        lab[i] = next;
        stack.push(i);
        let mut n = 0;
        while let Some(k) = stack.pop() {
            n += 1;
            let (x, y) = ((k % w) as i64, (k / w) as i64);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                        continue;
                    }
                    let j = ny as usize * w + nx as usize;
                    if m[j] && lab[j] == 0 {
                        lab[j] = next;
                        stack.push(j);
                    }
                }
            }
        }
        if n > best_n {
            best = next;
            best_n = n;
        }
    }
    (best_n > 0).then(|| lab.iter().map(|&l| l == best).collect())
}

pub(super) fn edges(grey: &image::GrayImage) -> Vec<([f64; 2], [f64; 2], f64)> {
    let (w, h) = (grey.width() as i64, grey.height() as i64);
    let p = |x: i64, y: i64| grey.get_pixel(x as u32, y as u32).0[0] as f64;
    let mut all = vec![];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let gx = p(x + 1, y - 1) + 2.0 * p(x + 1, y) + p(x + 1, y + 1) - p(x - 1, y - 1) - 2.0 * p(x - 1, y) - p(x - 1, y + 1);
            let gy = p(x - 1, y + 1) + 2.0 * p(x, y + 1) + p(x + 1, y + 1) - p(x - 1, y - 1) - 2.0 * p(x, y - 1) - p(x + 1, y - 1);
            all.push((x, y, gx, gy, gx.hypot(gy)));
        }
    }
    let mut mags: Vec<f64> = all.iter().map(|a| a.4).collect();
    mags.sort_by(f64::total_cmp);
    let median = mags.get(mags.len() / 2).copied().unwrap_or(0.0);
    all.into_iter()
        .filter(|a| a.4 > median)
        .map(|(x, y, gx, gy, g)| {
            let dir = [gy / g, gx / g];
            let dir = if dir[1] < 0.0 { [-dir[0], -dir[1]] } else { dir };
            ([x as f64 + 0.5 - w as f64 / 2.0, h as f64 / 2.0 - y as f64 - 0.5], dir, g)
        })
        .collect()
}

pub(super) fn verticals(all: &[([f64; 2], [f64; 2], f64)], d: &PoseDef) -> Vec<([f64; 2], [f64; 2], f64)> {
    let half_fov = (d.hfov_range[1] / 2.0).to_radians();
    let tilt = d.pitch_range[0].abs().max(d.pitch_range[1].abs()).to_radians();
    let roll = d.roll_range[0].abs().max(d.roll_range[1].abs()).to_radians();
    let max_lean = (half_fov.tan() * tilt.tan()).atan() + roll;
    all.iter().filter(|e| e.1[0].abs() <= max_lean.sin()).cloned().collect()
}

fn to_camera(v: [f64; 3], pitch: f64, roll: f64) -> [f64; 3] {
    let (sp, cp, sr, cr) = (pitch.sin(), pitch.cos(), roll.sin(), roll.cos());
    let (x, y, z) = (v[0], v[1] * cp - v[2] * sp, v[1] * sp + v[2] * cp);
    [x * cr + y * sr, -x * sr + y * cr, z]
}

fn dir_score(edges: &[([f64; 2], [f64; 2], f64)], u: [f64; 3], f: f64, tol: f64) -> f64 {
    edges
        .iter()
        .map(|(q, e, g)| {
            let dv = [f * u[0] - q[0] * u[2], f * u[1] - q[1] * u[2]];
            let n = dv[0].hypot(dv[1]);
            if n == 0.0 {
                return 0.0;
            }
            let t = ((e[0] * dv[1] - e[1] * dv[0]).abs() / n).asin() / tol;
            g * (1.0 - t * t).max(0.0)
        })
        .sum()
}

pub(super) fn road_vanishing(all: &[([f64; 2], [f64; 2], f64)], vert: &[([f64; 2], [f64; 2], f64)], az0: f64, window: f64, roll: f64, f: f64, d: &PoseDef) -> Option<(f64, f64)> {
    if all.is_empty() {
        return None;
    }
    let tol = d.edge_tol_deg.to_radians();
    let r = roll.to_radians();
    let score = |a: f64, p: f64| {
        let (sa, ca) = a.to_radians().sin_cos();
        dir_score(all, to_camera([sa, 0.0, ca], p.to_radians(), r), f, tol) + dir_score(vert, to_camera([0.0, 1.0, 0.0], p.to_radians(), r), f, tol)
    };
    let best = |az: Vec<f64>, pi: Vec<f64>| {
        az.iter().flat_map(|&a| pi.iter().map(move |&p| (a, p))).map(|(a, p)| (score(a, p), a, p)).max_by(|x, y| x.0.total_cmp(&y.0))
    };
    let (_, a, p) = best(steps([az0 - window, az0 + window, d.bin_deg]), steps([d.pitch_range[0], d.pitch_range[1], d.bin_deg]))?;
    let fine = d.pitch_range[2];
    let (_, a, p) = best(steps([a - d.bin_deg, a + d.bin_deg, fine]), steps([(p - d.bin_deg).max(d.pitch_range[0]), (p + d.bin_deg).min(d.pitch_range[1]), fine]))?;
    Some((a, p))
}

fn vertical_score(edges: &[([f64; 2], [f64; 2], f64)], pitch: f64, roll: f64, f: f64, tol: f64) -> f64 {
    dir_score(edges, to_camera([0.0, 1.0, 0.0], pitch, roll), f, tol)
}

pub(super) fn pitch_from_verticals(edges: &[([f64; 2], [f64; 2], f64)], f: f64, d: &PoseDef) -> Option<(f64, f64)> {
    if edges.is_empty() {
        return None;
    }
    let tol = d.edge_tol_deg.to_radians();
    let mut best = (f64::NEG_INFINITY, 0.0, 0.0);
    for p in steps(d.pitch_range) {
        for r in steps(d.roll_range) {
            let s = vertical_score(edges, p.to_radians(), r.to_radians(), f, tol);
            if s > best.0 {
                best = (s, p, r);
            }
        }
    }
    Some((best.1, best.2))
}

fn steps(r: [f64; 3]) -> Vec<f64> {
    let n = ((r[1] - r[0]) / r[2]).round() as i64;
    (0..=n).map(|k| r[0] + k as f64 * r[2]).collect()
}

pub(super) fn hfov_from_photo(edges: &[([f64; 2], [f64; 2], f64)], road_top_px: f64, w: usize, d: &PoseDef) -> Option<(f64, f64)> {
    if edges.is_empty() {
        return None;
    }
    let tol = d.edge_tol_deg.to_radians();
    let cands: Vec<(f64, f64, f64)> = steps(d.hfov_range)
        .into_iter()
        .map(|hf| {
            let f = w as f64 / 2.0 / (hf.to_radians() / 2.0).tan();
            let pitch = d.horizon_deg - (road_top_px / f).atan().to_degrees();
            let s = steps(d.roll_range).into_iter().map(|r| vertical_score(edges, pitch.to_radians(), r.to_radians(), f, tol)).fold(f64::NEG_INFINITY, f64::max);
            (s, hf, pitch)
        })
        .collect();
    let best = cands.iter().copied().max_by(|a, b| a.0.total_cmp(&b.0))?;
    let worst = cands.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
    (best.0 > 0.0 && (best.0 - worst) / best.0 >= d.hfov_contrast).then_some((best.1, best.2))
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(super) enum HeadingFrom {
    TravelAndRoad,
    TravelAndLines,
    StatedAgreesWithTravel,
    Travel,
    Stated,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(super) enum PitchFrom {
    RoadVanishing,
    RoadEnd,
    Verticals,
    Stated,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(super) enum FovFrom {
    Metadata,
    Photo,
    Unknown,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct Pose {
    pub heading: f64,
    pub heading_from: HeadingFrom,
    pub pitch: f64,
    pub pitch_from: PitchFrom,
    pub roll: f64,
    pub hfov: f64,
    pub hfov_hi: f64,
    pub fov_from: FovFrom,
}

pub(super) struct Cues<'a> {
    pub stated: Option<f64>,
    pub travel: Option<f64>,
    pub meta_hfov: Option<f64>,
    pub level: bool,
    pub road: &'a [bool],
    pub grey: &'a image::GrayImage,
    pub w: usize,
    pub h: usize,
}

pub(super) fn pose(c: &Cues, d: &PoseDef) -> Option<Pose> {
    let all = if c.level { vec![] } else { edges(c.grey) };
    let vert = verticals(&all, d);
    let road_px = |hf: f64| road_ahead(c.road, c.w, c.h, hf, d);
    let (mut hfov, mut hfov_hi, mut fov_from) = match c.meta_hfov {
        Some(f) => (f, f, FovFrom::Metadata),
        None => (d.hfov_range[0], d.hfov_range[1], FovFrom::Unknown),
    };
    let mid = (hfov + hfov_hi) / 2.0;
    if fov_from == FovFrom::Unknown {
        if let Some((_, el)) = road_px(mid) {
            let f = c.w as f64 / 2.0 / (mid.to_radians() / 2.0).tan();
            let top_px = el.to_radians().tan() * f;
            if let Some((hf, _)) = hfov_from_photo(&vert, top_px, c.w, d) {
                (hfov, hfov_hi, fov_from) = (hf, hf, FovFrom::Photo);
            }
        }
    }
    let work = (hfov + hfov_hi) / 2.0;
    let f = c.w as f64 / 2.0 / (work.to_radians() / 2.0).tan();
    let road = road_px(work);
    let roll = if c.level { 0.0 } else { pitch_from_verticals(&vert, f, d).map_or(0.0, |x| x.1) };
    let vanish = match road {
        Some((az, _)) => road_vanishing(&all, &vert, az, d.narrow_deg / 2.0, roll, f, d),
        None => road_vanishing(&all, &vert, 0.0, work / 2.0 - d.side_deg, roll, f, d),
    };
    let road_az = vanish.map(|v| v.0).or(road.map(|r| r.0));
    let lines_only = road.is_none() && vanish.is_some();
    let agrees = |a: f64, b: f64| map::units::bearing_gap(a, b) <= d.heading_agree;
    let (heading, heading_from) = match (c.travel, road_az, c.stated) {
        (Some(t), Some(az), _) => ((t - az).rem_euclid(map::units::DEG_TURN), if lines_only { HeadingFrom::TravelAndLines } else { HeadingFrom::TravelAndRoad }),
        (Some(t), None, Some(s)) if agrees(s, t) => (s, HeadingFrom::StatedAgreesWithTravel),
        (Some(t), None, _) => (t, HeadingFrom::Travel),
        (None, _, Some(s)) => (s, HeadingFrom::Stated),
        (None, _, None) => return None,
    };
    let (pitch, pitch_from) = if c.level {
        (0.0, PitchFrom::Stated)
    } else if let Some((_, p)) = vanish {
        (p, PitchFrom::RoadVanishing)
    } else if let Some((_, el)) = road {
        (d.horizon_deg - el, PitchFrom::RoadEnd)
    } else {
        (pitch_from_verticals(&vert, f, d)?.0, PitchFrom::Verticals)
    };
    Some(Pose { heading, heading_from, pitch, pitch_from, roll, hfov, hfov_hi, fov_from })
}

pub(super) fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx * dx + dy * dy;
    let t = if l > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

pub(super) fn inside_rings(rings: &[Vec<[f64; 2]>], p: [f64; 2]) -> bool {
    let mut inside = false;
    for r in rings {
        for (a, b) in r.iter().zip(r.iter().cycle().skip(1)) {
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                inside = !inside;
            }
        }
    }
    inside
}
