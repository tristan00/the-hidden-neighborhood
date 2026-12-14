//! Where a photo's camera stands and looks: the direction of travel along its drive, its eye over
//! the ground, and the plan geometry the check needs.

use crate::view::Scene;
use super::{Shot, Track};

/// compass direction of travel at photo `i` of a drive (positions in drive order), or None where
/// the drive bends there or barely moves
pub(super) fn travel_axis(pos: &[[f64; 2]], i: usize, t: &Track) -> Option<f64> {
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
    if span < t.min_span {
        return None;
    }
    // the drive's order says which way along the axis it went
    let sign = (along.last()? - along.first()?).signum();
    Some((sign * axis[0]).atan2(sign * axis[1]).to_degrees().rem_euclid(map::units::DEG_TURN))
}

/// the eye of a photo's `li`-th sideways-shifted view, the camera's height over the ground there
pub(super) fn pano_eye(s: &Shot, li: usize, cam_h: f64, sc: &Scene) -> [f64; 3] {
    let l = s.panos[li].0;
    let h = s.heading.to_radians();
    let p = [s.eye[0] + h.cos() * l, s.eye[1] - h.sin() * l];
    [p[0], p[1], sc.ground_at(p) + cam_h]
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

    #[test]
    fn travel_axis_follows_the_drive() {
        let t = Track { photos: 12, radius: 30.0, bend: 0.2, min_span: 10.0 };
        // driving south along x = 5, one photo every 3 m
        let south: Vec<[f64; 2]> = (0..20).map(|k| [5.0, 40.0 - 3.0 * k as f64]).collect();
        let h = travel_axis(&south, 10, &t).unwrap();
        assert!((h - 180.0).abs() < 1e-6, "{h}");
        // driving east
        let east: Vec<[f64; 2]> = (0..20).map(|k| [3.0 * k as f64, 0.0]).collect();
        assert!((travel_axis(&east, 3, &t).unwrap() - 90.0).abs() < 1e-6);
        // a right-angle corner is a bend; standing still spans nothing
        let corner: Vec<[f64; 2]> = (0..10).map(|k| [3.0 * k as f64, 0.0]).chain((1..10).map(|k| [27.0, -3.0 * k as f64])).collect();
        assert!(travel_axis(&corner, 9, &t).is_none());
        let still: Vec<[f64; 2]> = (0..20).map(|k| [0.1 * k as f64, 0.0]).collect();
        assert!(travel_axis(&still, 10, &t).is_none());
    }
}
