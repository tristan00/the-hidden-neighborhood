pub type Plane = [f64; 3];

pub fn z_at(c: &Plane, x: f64, y: f64) -> f64 {
    c[0] + c[1] * x + c[2] * y
}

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

pub struct Ransac {
    pub tol: f64,
    pub tries: usize,
    pub min_points: usize,
    pub max_planes: usize,
}

pub fn ransac(pts: &[[f64; 3]], r: &Ransac) -> Vec<(Plane, Vec<usize>)> {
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
