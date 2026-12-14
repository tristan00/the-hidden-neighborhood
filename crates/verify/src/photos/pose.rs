//! Where a photo's camera stands and looks, from the photo alone (TASKS D9): its position from the
//! drive's own GPS track, its heading from the drive's direction of travel and the road's vanishing
//! direction in the photo's own segmentation, its pitch from where that road meets the horizon and
//! from the convergence of the photo's vertical edges, and its field of view from its metadata or,
//! where the photo's geometry determines it, from the photo. Nothing here reads the map.

use super::{PoseDef, Track};
use serde::Serialize;

/// compass direction of travel at photo `i` of a drive (positions in drive order), or None where
/// the drive bends there or barely moves
pub(super) fn travel_axis(pos: &[[f64; 2]], i: usize, t: &Track) -> Option<f64> {
    let (axis, m, near) = local_axis(pos, i, t)?;
    let along: Vec<f64> = near.iter().map(|q| (q[0] - m[0]) * axis[0] + (q[1] - m[1]) * axis[1]).collect();
    // the drive's order says which way along the axis it went
    let sign = (along.last()? - along.first()?).signum();
    Some((sign * axis[0]).atan2(sign * axis[1]).to_degrees().rem_euclid(map::units::DEG_TURN))
}

/// how far photo `i` lies across its drive's local straight axis (m): the scatter of the phone's
/// own positions about the line it drove, the measure of its position noise (no map involved)
pub(super) fn across_track(pos: &[[f64; 2]], i: usize, t: &Track) -> Option<f64> {
    let (axis, m, _) = local_axis(pos, i, t)?;
    let q = pos[i];
    Some(((q[0] - m[0]) * -axis[1] + (q[1] - m[1]) * axis[0]).abs())
}

/// the drive's principal axis around photo `i`, the mean of the positions used, and those positions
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
    // principal axis of the 2x2 scatter, and its two eigenvalues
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

/// the road ahead in a photo: (azimuth of its vanishing direction right of the image centre,
/// elevation of its farthest point above the image centre), both degrees in the camera's frame,
/// or None where no single far road end stands out (v13 tools/visual_eval/align.py `ahead`).
/// `road`: w x h mask of the road groups; `hfov` degrees.
pub(super) fn road_ahead(road: &[bool], w: usize, h: usize, hfov: f64, d: &PoseDef) -> Option<(f64, f64)> {
    let part = largest_part(road, w, h)?;
    let f = w as f64 / 2.0 / (hfov.to_radians() / 2.0).tan();
    let bins = (map::units::DEG_TURN / d.bin_deg).round() as usize;
    let mut reach = vec![f64::NEG_INFINITY; bins];
    for u in 0..w {
        // the topmost pixel of the road in this column
        let Some(v) = (0..h).find(|&v| part[v * w + u]) else { continue };
        let (x, y) = ((u as f64 + 0.5 - w as f64 / 2.0) / f, (h as f64 / 2.0 - v as f64 - 0.5) / f);
        let az = x.atan().to_degrees();
        let el = y.atan2(x.hypot(1.0)).to_degrees();
        let b = ((az / d.bin_deg).round() as i64).rem_euclid(bins as i64) as usize;
        reach[b] = reach[b].max(el);
    }
    // each bin takes its neighbours' reach too (a road edge one pixel off is the same road)
    let r: Vec<f64> = (0..bins).map(|b| reach[b].max(reach[(b + 1) % bins]).max(reach[(b + bins - 1) % bins])).collect();
    let (top, rmax) = r.iter().copied().enumerate().max_by(|a, b| a.1.total_cmp(&b.1))?;
    if !rmax.is_finite() {
        return None;
    }
    let far: Vec<bool> = r.iter().map(|&x| x >= rmax - d.plateau_deg).collect();
    if far.iter().all(|&x| x) {
        return None;
    }
    // the run of far bins holding the top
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

/// the largest 8-connected part of a mask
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

/// edges of a grey image that may be images of verticals: (x, y from the image centre, y up; unit
/// direction along the edge; weight), from 3x3 Sobel gradients stronger than the image's median
/// gradient, leaning no more from the image's vertical than a vertical can lean anywhere in the
/// image for a camera within the def's pitch, roll and field of view ranges
pub(super) fn vertical_edges(grey: &image::GrayImage, d: &PoseDef) -> Vec<([f64; 2], [f64; 2], f64)> {
    let (w, h) = (grey.width() as i64, grey.height() as i64);
    let p = |x: i64, y: i64| grey.get_pixel(x as u32, y as u32).0[0] as f64;
    let half_fov = (d.hfov_range[1] / 2.0).to_radians();
    let tilt = d.pitch_range[0].abs().max(d.pitch_range[1].abs()).to_radians();
    let roll = d.roll_range[0].abs().max(d.roll_range[1].abs()).to_radians();
    let max_lean = (half_fov.tan() * tilt.tan()).atan() + roll;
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
        .filter_map(|(x, y, gx, gy, g)| {
            // the edge runs across the gradient (the sign of a direction does not matter)
            let dir = [gy / g, gx / g];
            let dir = if dir[1] < 0.0 { [-dir[0], -dir[1]] } else { dir };
            (dir[0].abs() <= max_lean.sin()).then(|| ([x as f64 + 0.5 - w as f64 / 2.0, h as f64 / 2.0 - y as f64 - 0.5], dir, g))
        })
        .collect()
}

/// how well vertical edges point at the vanishing point of the world's vertical for a camera of
/// pitch and roll (radians, pitch up and roll clockwise positive) and focal length f (pixels)
fn vertical_score(edges: &[([f64; 2], [f64; 2], f64)], pitch: f64, roll: f64, f: f64, tol: f64) -> f64 {
    // the world's up in the camera's frame (x right, y up, z ahead)
    let (sp, cp, sr, cr) = (pitch.sin(), pitch.cos(), roll.sin(), roll.cos());
    let u = [sr * cp, cr * cp, sp];
    edges
        .iter()
        .map(|(q, e, g)| {
            // the image of the vertical through this pixel runs along (f u_xy - q u_z)
            let dv = [f * u[0] - q[0] * u[2], f * u[1] - q[1] * u[2]];
            let n = dv[0].hypot(dv[1]);
            if n == 0.0 {
                return 0.0;
            }
            let cross = (e[0] * dv[1] - e[1] * dv[0]).abs() / n;
            let t = cross.asin() / tol;
            g * (1.0 - t * t).max(0.0)
        })
        .sum()
}

/// pitch and roll (degrees) best explained by the photo's vertical edges, for a focal length f
/// (pixels), searched over the def's ranges; None with too few vertical edges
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

/// field of view from the photo alone (degrees): the road's far end must sit on the horizon
/// (`horizon_deg` below it) and the vertical edges must converge for the same pitch; only one focal
/// length makes both hold when the camera is pitched. `road_top_px`: the far end's height above
/// the image centre (px). Returns (hfov, pitch) or None where no focal length is clearly better
/// (a level camera: every focal length explains both).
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
    // a clear best: the scores across the range differ by more than the def's share of the best
    (best.0 > 0.0 && (best.0 - worst) / best.0 >= d.hfov_contrast).then_some((best.1, best.2))
}

/// how a photo's pose was found
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(super) enum HeadingFrom {
    /// the drive's direction of travel, turned by the road's vanishing direction in the photo
    TravelAndRoad,
    /// the stated heading, which agrees with the direction of travel
    StatedAgreesWithTravel,
    /// the direction of travel alone (no road end seen; the camera taken to look along the drive)
    Travel,
    /// the stated heading, unchecked (the drive bends or stands there)
    Stated,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(super) enum PitchFrom {
    /// the road's far end on the horizon
    RoadEnd,
    /// the photo's vertical edges
    Verticals,
    /// the service states the camera level (a view cut level from a panorama)
    Stated,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(super) enum FovFrom {
    /// the photo's metadata or the service's camera fields
    Metadata,
    /// the photo's own geometry (road end and vertical edges)
    Photo,
    /// not known: every comparison is made at both ends of the def's range
    Unknown,
}

/// a photo's camera, from the photo alone
#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct Pose {
    pub heading: f64,
    pub heading_from: HeadingFrom,
    pub pitch: f64,
    pub pitch_from: PitchFrom,
    pub roll: f64,
    /// horizontal field of view (degrees); for `FovFrom::Unknown` the def range's lower end, with
    /// `hfov_hi` the upper
    pub hfov: f64,
    pub hfov_hi: f64,
    pub fov_from: FovFrom,
}

/// what the photo itself gives toward its pose
pub(super) struct Cues<'a> {
    /// the service's stated heading, the drive's travel direction
    pub stated: Option<f64>,
    pub travel: Option<f64>,
    /// field of view from metadata (degrees)
    pub meta_hfov: Option<f64>,
    /// a view cut level from a panorama: pitch and roll are known to be 0
    pub level: bool,
    pub road: &'a [bool],
    pub grey: &'a image::GrayImage,
    pub w: usize,
    pub h: usize,
}

/// the photo-only pose, or None where the photo gives no heading
pub(super) fn pose(c: &Cues, d: &PoseDef) -> Option<Pose> {
    let edges = if c.level { vec![] } else { vertical_edges(c.grey, d) };
    // field of view: metadata, else the photo's geometry (which needs the road end at some focal
    // length: the road end's height in pixels does not depend on it)
    let road_px = |hf: f64| road_ahead(c.road, c.w, c.h, hf, d);
    let (mut hfov, mut hfov_hi, mut fov_from) = match c.meta_hfov {
        Some(f) => (f, f, FovFrom::Metadata),
        None => (d.hfov_range[0], d.hfov_range[1], FovFrom::Unknown),
    };
    let mid = (hfov + hfov_hi) / 2.0;
    let mut photo_pitch = None;
    if fov_from == FovFrom::Unknown {
        if let Some((_, el)) = road_px(mid) {
            let f = c.w as f64 / 2.0 / (mid.to_radians() / 2.0).tan();
            let top_px = el.to_radians().tan() * f;
            if let Some((hf, p)) = hfov_from_photo(&edges, top_px, c.w, d) {
                (hfov, hfov_hi, fov_from) = (hf, hf, FovFrom::Photo);
                photo_pitch = Some(p);
            }
        }
    }
    let work = (hfov + hfov_hi) / 2.0;
    let road = road_px(work);
    let agrees = |a: f64, b: f64| map::units::bearing_gap(a, b) <= d.heading_agree;
    let (heading, heading_from) = match (c.travel, road, c.stated) {
        (Some(t), Some((az, _)), _) => ((t - az).rem_euclid(map::units::DEG_TURN), HeadingFrom::TravelAndRoad),
        (Some(t), None, Some(s)) if agrees(s, t) => (s, HeadingFrom::StatedAgreesWithTravel),
        (Some(t), None, _) => (t, HeadingFrom::Travel),
        (None, _, Some(s)) => (s, HeadingFrom::Stated),
        (None, _, None) => return None,
    };
    let f = c.w as f64 / 2.0 / (work.to_radians() / 2.0).tan();
    let (pitch, roll, pitch_from) = if c.level {
        (0.0, 0.0, PitchFrom::Stated)
    } else if let (Some(p), Some(_)) = (photo_pitch, road) {
        (p, pitch_from_verticals(&edges, f, d).map_or(0.0, |x| x.1), PitchFrom::RoadEnd)
    } else if let Some((_, el)) = road {
        let roll = pitch_from_verticals(&edges, f, d).map_or(0.0, |x| x.1);
        (d.horizon_deg - el, roll, PitchFrom::RoadEnd)
    } else {
        let (p, r) = pitch_from_verticals(&edges, f, d)?;
        (p, r, PitchFrom::Verticals)
    };
    Some(Pose { heading, heading_from, pitch, pitch_from, roll, hfov, hfov_hi, fov_from })
}

/// distance from p to the segment a-b
pub(super) fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l = dx * dx + dy * dy;
    let t = if l > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

/// whether a point is inside a polygon's rings (even-odd over all rings: holes excluded)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn def() -> PoseDef {
        map::defs::init(&map::defs::test_root());
        map::defs::load::<super::super::Def>("photos").unwrap().pose
    }

    #[test]
    fn travel_axis_follows_the_drive() {
        let t = Track { photos: 12, radius: 30.0, bend: 0.2, min_span: 10.0 };
        // driving south along x = 5, one photo every 3 m
        let south: Vec<[f64; 2]> = (0..20).map(|k| [5.0, 40.0 - 3.0 * k as f64]).collect();
        let h = travel_axis(&south, 10, &t).unwrap();
        assert!((h - 180.0).abs() < 1e-6, "{h}");
        assert!(across_track(&south, 10, &t).unwrap() < 1e-9);
        // driving east
        let east: Vec<[f64; 2]> = (0..20).map(|k| [3.0 * k as f64, 0.0]).collect();
        assert!((travel_axis(&east, 3, &t).unwrap() - 90.0).abs() < 1e-6);
        // a right-angle corner is a bend; standing still spans nothing
        let corner: Vec<[f64; 2]> = (0..10).map(|k| [3.0 * k as f64, 0.0]).chain((1..10).map(|k| [27.0, -3.0 * k as f64])).collect();
        assert!(travel_axis(&corner, 9, &t).is_none());
        let still: Vec<[f64; 2]> = (0..20).map(|k| [0.1 * k as f64, 0.0]).collect();
        assert!(travel_axis(&still, 10, &t).is_none());
    }

    /// a straight road seen by a level camera: a wedge narrowing to a point on the horizon, the
    /// vanishing point `off` px right of the centre
    fn road_mask(w: usize, h: usize, off: f64, top: f64) -> Vec<bool> {
        let vx = w as f64 / 2.0 + off;
        let vy = h as f64 / 2.0 - top;
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f64 + 0.5, (i / w) as f64 + 0.5);
                y > vy && (x - vx).abs() < (y - vy) * 1.2
            })
            .collect()
    }

    #[test]
    fn road_ahead_finds_the_vanishing_direction() {
        let d = def();
        let (w, h, hfov) = (640usize, 360usize, 80.0f64);
        let f = w as f64 / 2.0 / (hfov.to_radians() / 2.0).tan();
        for off_deg in [-15.0f64, 0.0, 12.0] {
            let off = off_deg.to_radians().tan() * f;
            let (az, el) = road_ahead(&road_mask(w, h, off, 0.0), w, h, hfov, &d).expect("a road end");
            assert!((az - off_deg).abs() <= d.bin_deg, "{az} vs {off_deg}");
            assert!(el.abs() < 1.0, "{el}");
        }
        // no road: nothing
        assert!(road_ahead(&vec![false; w * h], w, h, hfov, &d).is_none());
    }

    #[test]
    fn vertical_edges_give_the_pitch() {
        let d = def();
        // posts of a level world seen by a camera pitched up by 6 degrees: their images converge
        // on the vanishing point straight above the centre at f / tan(pitch)
        let (w, h, f) = (640u32, 360u32, 380.0f64);
        let pitch = 6.0f64.to_radians();
        let vy = f / pitch.tan();
        // drawn smooth (a profile across each post a few pixels wide), as a lens draws them: an
        // aliased staircase would give Sobel orientations of 0 and 45 degrees only
        let img = image::GrayImage::from_fn(w, h, |px, py| {
            let (x, y) = (px as f64 + 0.5 - w as f64 / 2.0, h as f64 / 2.0 - py as f64 - 0.5);
            let near = (0..12)
                .map(|k| {
                    let x0 = -300.0 + 55.0 * k as f64;
                    // distance from the post's line through (x0, 0) and (0, vy)
                    let (a, b) = (vy, x0);
                    (a * (x - x0) + b * y).abs() / a.hypot(b)
                })
                .fold(f64::INFINITY, f64::min);
            image::Luma([(40.0 + 180.0 * (-near * near / 4.0).exp()) as u8])
        });
        let e = vertical_edges(&img, &d);
        let (p, r) = pitch_from_verticals(&e, f, &d).expect("enough edges");
        assert!((p - 6.0).abs() <= d.pitch_range[2], "pitch {p}");
        assert!(r.abs() <= d.roll_range[2], "roll {r}");
    }
}
