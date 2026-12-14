//! Planes fitted to height samples: a least-squares plane, and a deterministic RANSAC that peels
//! planes off a point set one at a time (the samples are tried in an order fixed by a seed taken
//! from the points' position, so the same roof always gives the same planes).

/// a plane z = c[0] + c[1] x + c[2] y
pub type Plane = [f64; 3];

pub fn z_at(c: &Plane, x: f64, y: f64) -> f64 {
    c[0] + c[1] * x + c[2] * y
}

/// the least-squares plane through points (x, y, z), and its RMS residual; None when the points
/// do not span a plane
pub fn plane(pts: &[[f64; 3]]) -> Option<(Plane, f64)> {
    let n = pts.len() as f64;
    if pts.len() < 3 {
        return None;
    }
    let (mx, my, mz) = (pts.iter().map(|p| p[0]).sum::<f64>() / n, pts.iter().map(|p| p[1]).sum::<f64>() / n, pts.iter().map(|p| p[2]).sum::<f64>() / n);
    let (mut sxx, mut sxy, mut syy, mut sxz, mut syz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for p in pts {
        let (x, y, z) = (p[0] - mx, p[1] - my, p[2] - mz);
        sxx += x * x;
        sxy += x * y;
        syy += y * y;
        sxz += x * z;
        syz += y * z;
    }
    let det = sxx * syy - sxy * sxy;
    if det.abs() <= f64::EPSILON * (sxx * syy).max(f64::MIN_POSITIVE) {
        return None;
    }
    let a = (sxz * syy - syz * sxy) / det;
    let b = (syz * sxx - sxz * sxy) / det;
    let c = [mz - a * mx - b * my, a, b];
    let rms = (pts.iter().map(|p| (z_at(&c, p[0], p[1]) - p[2]).powi(2)).sum::<f64>() / n).sqrt();
    Some((c, rms))
}

/// deterministic sample orders: the standard library's hasher (fixed keys) over a seed and a count
struct Lcg(u64);
impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.0.hash(&mut h);
        self.0 = h.finish();
        (self.0 % n as u64) as usize
    }
}

/// RANSAC settings
pub struct Ransac {
    /// a point within this (m, vertically) of a plane supports it
    pub tol: f64,
    /// tries per plane
    pub tries: usize,
    /// a plane needs at least this many points
    pub min_points: usize,
    /// at most this many planes
    pub max_planes: usize,
}

/// planes peeled off the points, largest support first: each plane (refitted to its inliers) and
/// the indices of its points
pub fn ransac(pts: &[[f64; 3]], r: &Ransac) -> Vec<(Plane, Vec<usize>)> {
    // the seed: the points' first sample and their count, so a roof gives the same planes every build
    let first = pts.first().map_or(0, |p| p[0].to_bits() ^ p[1].to_bits().rotate_left(1));
    let mut rng = Lcg(first ^ pts.len() as u64);
    let mut left: Vec<usize> = (0..pts.len()).collect();
    let mut out = vec![];
    while left.len() >= r.min_points && out.len() < r.max_planes {
        let mut best: Vec<usize> = vec![];
        for _ in 0..r.tries {
            let s = [left[rng.below(left.len())], left[rng.below(left.len())], left[rng.below(left.len())]];
            let Some((c, _)) = plane(&[pts[s[0]], pts[s[1]], pts[s[2]]]) else { continue };
            let inl: Vec<usize> = left.iter().copied().filter(|&i| (z_at(&c, pts[i][0], pts[i][1]) - pts[i][2]).abs() <= r.tol).collect();
            if inl.len() > best.len() {
                best = inl;
            }
        }
        if best.len() < r.min_points {
            break;
        }
        let q: Vec<[f64; 3]> = best.iter().map(|&i| pts[i]).collect();
        let Some((c, _)) = plane(&q) else { break };
        let inl: Vec<usize> = left.iter().copied().filter(|&i| (z_at(&c, pts[i][0], pts[i][1]) - pts[i][2]).abs() <= r.tol).collect();
        let set: std::collections::BTreeSet<usize> = inl.iter().copied().collect();
        left.retain(|i| !set.contains(i));
        out.push((c, inl));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gable_is_two_planes_explaining_every_point() {
        // a 10 x 8 m gable, ridge along x at y = 4, 30 degree pitch, a 0.5 m grid
        let k = 30f64.to_radians().tan();
        let mut pts = vec![];
        for i in 0..20 {
            for j in 0..16 {
                let (x, y) = (i as f64 * 0.5 + 0.25, j as f64 * 0.5 + 0.25);
                pts.push([x, y, 5.0 + k * (4.0 - (y - 4.0).abs())]);
            }
        }
        let r = Ransac { tol: 0.15, tries: 100, min_points: 20, max_planes: 4 };
        let planes = ransac(&pts, &r);
        assert_eq!(planes.len(), 2, "{planes:?}");
        let explained: usize = planes.iter().map(|p| p.1.len()).sum();
        assert_eq!(explained, pts.len());
        for (c, _) in &planes {
            assert!((c[2].abs() - k).abs() < 1e-6 && c[1].abs() < 1e-6, "{c:?}");
        }
        // the same points give the same planes
        assert_eq!(ransac(&pts, &r).iter().map(|p| p.1.len()).collect::<Vec<_>>(), planes.iter().map(|p| p.1.len()).collect::<Vec<_>>());
    }

    #[test]
    fn a_crown_is_not_a_plane() {
        // heights scattered by a metre (a tree crown) leave most points unexplained
        let mut rng = Lcg(7);
        let pts: Vec<[f64; 3]> = (0..300).map(|i| [(i % 20) as f64 * 0.5, (i / 20) as f64 * 0.5, 8.0 + rng.below(100) as f64 / 50.0]).collect();
        let r = Ransac { tol: 0.15, tries: 100, min_points: 30, max_planes: 4 };
        let explained: usize = ransac(&pts, &r).iter().map(|p| p.1.len()).sum();
        assert!((explained as f64) < 0.7 * pts.len() as f64, "{explained}");
    }
}
