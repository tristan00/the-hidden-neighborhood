//! Plane geometry on map points (metres, x east, y north): what bodies, sight and paths share.

pub type Pt = [f64; 2];

pub fn sub(a: Pt, b: Pt) -> Pt {
    [a[0] - b[0], a[1] - b[1]]
}
pub fn add(a: Pt, b: Pt) -> Pt {
    [a[0] + b[0], a[1] + b[1]]
}
pub fn mul(a: Pt, k: f64) -> Pt {
    [a[0] * k, a[1] * k]
}
pub fn dot(a: Pt, b: Pt) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
pub fn cross(a: Pt, b: Pt) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
pub fn len(a: Pt) -> f64 {
    dot(a, a).sqrt()
}
pub fn dist(a: Pt, b: Pt) -> f64 {
    len(sub(a, b))
}
/// the unit vector along `a`, or zero for a zero vector
pub fn norm(a: Pt) -> Pt {
    let l = len(a);
    if l > 0.0 {
        mul(a, 1.0 / l)
    } else {
        [0.0, 0.0]
    }
}
pub fn perp(a: Pt) -> Pt {
    [-a[1], a[0]]
}
pub fn lerp(a: Pt, b: Pt, t: f64) -> Pt {
    add(a, mul(sub(b, a), t))
}
/// the unit vector at `yaw` radians counter-clockwise from east
pub fn heading(yaw: f64) -> Pt {
    [yaw.cos(), yaw.sin()]
}
pub fn yaw_of(v: Pt) -> f64 {
    v[1].atan2(v[0])
}

/// the closest point to `p` on segment a-b and its share along it
pub fn seg_closest(p: Pt, a: Pt, b: Pt) -> (Pt, f64) {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    let t = if l2 > 0.0 { (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (add(a, mul(ab, t)), t)
}

/// where segments a-b and c-d cross, as shares along each
#[inline]
pub fn seg_cross(a: Pt, b: Pt, c: Pt, d: Pt) -> Option<(f64, f64)> {
    let (r, s) = (sub(b, a), sub(d, c));
    let den = cross(r, s);
    if den == 0.0 {
        return None;
    }
    let ca = sub(c, a);
    let tn = cross(ca, s);
    let un = cross(ca, r);
    if den > 0.0 {
        if tn < 0.0 || tn > den || un < 0.0 || un > den {
            return None;
        }
    } else if tn > 0.0 || tn < den || un > 0.0 || un < den {
        return None;
    }
    let inv = 1.0 / den;
    Some((tn * inv, un * inv))
}

/// even-odd point in ring (the ring need not repeat its first point)
pub fn inside(p: Pt, ring: &[Pt]) -> bool {
    let mut c = false;
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
            c = !c;
        }
    }
    c
}

/// the closest point on a closed ring's boundary, its distance, and the edge it lies on
pub fn ring_closest(p: Pt, ring: &[Pt]) -> (Pt, f64, usize) {
    let n = ring.len();
    let mut best = (p, f64::MAX, 0);
    for i in 0..n {
        let (q, _) = seg_closest(p, ring[i], ring[(i + 1) % n]);
        let dx = p[0] - q[0];
        let dy = p[1] - q[1];
        let d2 = dx * dx + dy * dy;
        if d2 < best.1 {
            best = (q, d2, i);
        }
    }
    (best.0, if best.1 == f64::MAX { f64::MAX } else { best.1.sqrt() }, best.2)
}

/// the closest point on an open line
pub fn line_closest(p: Pt, l: &[Pt]) -> (Pt, f64) {
    let mut best = (l.first().copied().unwrap_or(p), f64::MAX);
    for s in l.windows(2) {
        let (q, _) = seg_closest(p, s[0], s[1]);
        let dx = p[0] - q[0];
        let dy = p[1] - q[1];
        let d2 = dx * dx + dy * dy;
        if d2 < best.1 {
            best = (q, d2);
        }
    }
    (best.0, if best.1 == f64::MAX { f64::MAX } else { best.1.sqrt() })
}

pub fn line_length(l: &[Pt]) -> f64 {
    l.windows(2).map(|s| dist(s[0], s[1])).sum()
}

/// the point at distance `s` along a line and the direction there
pub fn along(l: &[Pt], s: f64) -> (Pt, Pt) {
    let mut left = s.max(0.0);
    for w in l.windows(2) {
        let d = dist(w[0], w[1]);
        if left <= d && d > 0.0 {
            return (lerp(w[0], w[1], left / d), norm(sub(w[1], w[0])));
        }
        left -= d;
    }
    let n = l.len();
    (l[n - 1], if n > 1 { norm(sub(l[n - 1], l[n - 2])) } else { [1.0, 0.0] })
}

pub fn ring_area(ring: &[Pt]) -> f64 {
    let n = ring.len();
    (0..n).map(|i| cross(ring[i], ring[(i + 1) % n])).sum::<f64>() * 0.5
}

/// the box holding a set of points: (min, max)
pub fn bbox<'a>(pts: impl IntoIterator<Item = &'a Pt>) -> (Pt, Pt) {
    pts.into_iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]))
}

/// a ring without its closing repeat (zero-allocation slice)
#[inline]
pub fn open_ring_slice(r: &[Pt]) -> &[Pt] {
    if r.len() > 1 && r.first() == r.last() {
        &r[..r.len() - 1]
    } else {
        r
    }
}

/// a ring without its closing repeat
pub fn open_ring(r: &[Pt]) -> Vec<Pt> {
    open_ring_slice(r).to_vec()
}

/// the signed smallest difference a - b between two angles in radians, in -pi..pi
pub fn angle_gap(a: f64, b: f64) -> f64 {
    let t = std::f64::consts::TAU;
    (a - b + std::f64::consts::PI).rem_euclid(t) - std::f64::consts::PI
}
