
use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };

    pub const fn new(x: f32, y: f32) -> Vec2 {
        Vec2 { x, y }
    }

    pub fn dot(self, o: Vec2) -> f32 {
        self.x * o.x + self.y * o.y
    }

    pub fn cross(self, o: Vec2) -> f32 {
        self.x * o.y - self.y * o.x
    }

    pub fn len_sq(self) -> f32 {
        self.dot(self)
    }

    pub fn len(self) -> f32 {
        self.x.hypot(self.y)
    }

    pub fn dist(self, o: Vec2) -> f32 {
        (self - o).len()
    }

    pub fn norm(self) -> Vec2 {
        let l = self.len();
        if l < 1e-12 { Vec2::ZERO } else { self / l }
    }

    pub fn perp(self) -> Vec2 {
        Vec2::new(-self.y, self.x)
    }

    pub fn lerp(self, o: Vec2, t: f32) -> Vec2 {
        Vec2::new(self.x + (o.x - self.x) * t, self.y + (o.y - self.y) * t)
    }

    pub fn rot(self, rad: f32) -> Vec2 {
        let (s, c) = rad.sin_cos();
        Vec2::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }
}

impl Add for Vec2 {
    type Output = Vec2;
    fn add(self, o: Vec2) -> Vec2 { Vec2::new(self.x + o.x, self.y + o.y) }
}

impl AddAssign for Vec2 {
    fn add_assign(&mut self, o: Vec2) { self.x += o.x; self.y += o.y; }
}

impl Sub for Vec2 {
    type Output = Vec2;
    fn sub(self, o: Vec2) -> Vec2 { Vec2::new(self.x - o.x, self.y - o.y) }
}

impl SubAssign for Vec2 {
    fn sub_assign(&mut self, o: Vec2) { self.x -= o.x; self.y -= o.y; }
}

impl Mul<f32> for Vec2 {
    type Output = Vec2;
    fn mul(self, s: f32) -> Vec2 { Vec2::new(self.x * s, self.y * s) }
}

impl Div<f32> for Vec2 {
    type Output = Vec2;
    fn div(self, s: f32) -> Vec2 { Vec2::new(self.x / s, self.y / s) }
}

impl Neg for Vec2 {
    type Output = Vec2;
    fn neg(self) -> Vec2 { Vec2::new(-self.x, -self.y) }
}

pub fn bbox(pts: &[Vec2]) -> (Vec2, Vec2) {
    let (mut lo, mut hi) = (Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN));
    for p in pts {
        lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    (lo, hi)
}

pub fn signed_area(poly: &[Vec2]) -> f32 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        a += p.x * q.y - q.x * p.y;
    }
    a * 0.5
}

pub fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
    let mut inside = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn nearest_on_segment(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let l2 = ab.len_sq();
    let t = if l2 < 1e-12 { 0.0 } else { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) };
    a + ab * t
}

pub fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    p.dist(nearest_on_segment(p, a, b))
}

pub fn dist_to_boundary(poly: &[Vec2], p: Vec2) -> f32 {
    let n = poly.len();
    (0..n).map(|i| dist_seg(p, poly[i], poly[(i + 1) % n])).fold(f32::INFINITY, f32::min)
}

pub fn dist_to_line(p: Vec2, line: &[Vec2]) -> f32 {
    line.windows(2).map(|s| dist_seg(p, s[0], s[1])).fold(f32::MAX, f32::min)
}

pub fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f32;
    Vec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

pub fn line_length(line: &[Vec2]) -> f32 {
    line.windows(2).map(|s| s[0].dist(s[1])).sum()
}

pub fn clip_half_plane(poly: &[Vec2], origin: Vec2, normal: Vec2) -> Vec<Vec2> {
    if poly.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(poly.len() + 1);
    let mut prev = *poly.last().unwrap();
    let mut prev_d = (prev - origin).dot(normal);
    for &cur in poly {
        let cur_d = (cur - origin).dot(normal);
        if (cur_d >= 0.0) != (prev_d >= 0.0) {
            let t = prev_d / (prev_d - cur_d);
            out.push(prev.lerp(cur, t));
        }
        if cur_d >= 0.0 {
            out.push(cur);
        }
        prev = cur;
        prev_d = cur_d;
    }
    out
}

pub fn seg_intersect(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> Option<(f32, f32)> {
    let (ab, cd) = (b - a, d - c);
    let den = ab.cross(cd);
    if den.abs() < 1e-9 {
        return None;
    }
    let ac = c - a;
    let t = ac.cross(cd) / den;
    let u = ac.cross(ab) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}

pub fn clip_convex(poly: &[Vec2], clip: &[Vec2]) -> Vec<Vec2> {
    if poly.is_empty() || clip.len() < 3 {
        return Vec::new();
    }
    let sign = if signed_area(clip) >= 0.0 { 1.0 } else { -1.0 };
    let mut cur = poly.to_vec();
    for i in 0..clip.len() {
        let (a, b) = (clip[i], clip[(i + 1) % clip.len()]);
        let n = (b - a).perp() * sign;
        cur = clip_half_plane(&cur, a, n);
        if cur.is_empty() {
            break;
        }
    }
    cur
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame2D {
    pub origin: Vec2,
    pub u: Vec2,
    pub v: Vec2,
}

impl Frame2D {
    pub fn from_dir(origin: Vec2, dir: Vec2) -> Self {
        let u = dir.norm();
        Self { origin, u, v: u.perp() }
    }

    pub fn to_local(self, p: Vec2) -> Vec2 {
        let d = p - self.origin;
        Vec2::new(d.dot(self.u), d.dot(self.v))
    }

    pub fn to_world(self, p: Vec2) -> Vec2 {
        self.origin + self.u * p.x + self.v * p.y
    }
}

pub fn longest_edge_dir(poly: &[Vec2]) -> Vec2 {
    let n = poly.len();
    if n < 2 {
        return Vec2::new(1.0, 0.0);
    }
    (0..n)
        .map(|i| poly[(i + 1) % n] - poly[i])
        .max_by(|a, b| a.len_sq().total_cmp(&b.len_sq()))
        .map_or(Vec2::new(1.0, 0.0), |d| {
            let u = d.norm();
            if u.len_sq() < 0.5 { Vec2::new(1.0, 0.0) } else { u }
        })
}

pub fn obb_axes(poly: &[Vec2]) -> (Vec2, Vec2, Vec2, f32, f32) {
    let u = longest_edge_dir(poly);
    let v = u.perp();
    let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for &p in poly {
        let (pu, pv) = (p.dot(u), p.dot(v));
        u0 = u0.min(pu);
        u1 = u1.max(pu);
        v0 = v0.min(pv);
        v1 = v1.max(pv);
    }
    let center = u * ((u0 + u1) * 0.5) + v * ((v0 + v1) * 0.5);
    (center, u, v, u1 - u0, v1 - v0)
}

pub fn polyline_at(pts: &[Vec2], s: f32) -> Vec2 {
    if pts.is_empty() {
        return Vec2::ZERO;
    }
    let mut left = s.max(0.0);
    for w in pts.windows(2) {
        let l = w[0].dist(w[1]);
        if left <= l || l < 1e-6 {
            return w[0].lerp(w[1], if l < 1e-6 { 0.0 } else { (left / l).clamp(0.0, 1.0) });
        }
        left -= l;
    }
    *pts.last().unwrap()
}

pub fn polyline_slice(pts: &[Vec2], s0: f32, s1: f32) -> Vec<Vec2> {
    if pts.len() < 2 || s1 <= s0 {
        return Vec::new();
    }
    let mut out = vec![polyline_at(pts, s0)];
    let mut acc = 0.0f32;
    for w in pts.windows(2) {
        acc += w[0].dist(w[1]);
        if acc > s0 + 1e-4 && acc < s1 - 1e-4 {
            out.push(w[1]);
        }
    }
    let end = polyline_at(pts, s1);
    if out.last().is_none_or(|p| p.dist(end) > 1e-4) {
        out.push(end);
    }
    out
}

pub fn nearest_on_polyline(pts: &[Vec2], p: Vec2) -> (usize, f32, Vec2, Vec2) {
    let mut best = (0usize, f32::INFINITY, pts.first().copied().unwrap_or(Vec2::ZERO), Vec2::new(1.0, 0.0));
    for (i, w) in pts.windows(2).enumerate() {
        let q = nearest_on_segment(p, w[0], w[1]);
        let d = p.dist(q);
        if d < best.1 {
            let t = (w[1] - w[0]).norm();
            best = (i, d, q, if t.len_sq() > 0.5 { t } else { best.3 });
        }
    }
    best
}

pub fn polyline_locate(pts: &[Vec2], p: Vec2) -> (f32, f32) {
    let (mut acc, mut best_s, mut best_d) = (0.0f32, 0.0f32, f32::INFINITY);
    for w in pts.windows(2) {
        let l = w[0].dist(w[1]);
        let q = nearest_on_segment(p, w[0], w[1]);
        let d = p.dist(q);
        if d < best_d {
            best_d = d;
            best_s = acc + w[0].dist(q);
        }
        acc += l;
    }
    (best_s, best_d)
}

pub fn polyline_sample(pts: &[Vec2], step: f32, mut f: impl FnMut(Vec2, Vec2)) {
    for w in pts.windows(2) {
        let d = w[1] - w[0];
        let l = d.len();
        if l < 1e-5 {
            continue;
        }
        let dir = d / l;
        let n = (l / step).ceil().max(1.0) as usize;
        for k in 0..n {
            f(w[0].lerp(w[1], (k as f32 + 0.5) / n as f32), dir);
        }
    }
}

pub fn overlap_ratio(a: &[Vec2], b: &[Vec2], n: usize) -> f32 {
    if a.len() < 3 || b.len() < 3 || n == 0 {
        return 0.0;
    }
    let (lo, hi) = bbox(a);
    let (blo, bhi) = bbox(b);
    if hi.x < blo.x || bhi.x < lo.x || hi.y < blo.y || bhi.y < lo.y {
        return 0.0;
    }
    let (mut inside_a, mut inside_both) = (0u32, 0u32);
    for iy in 0..n {
        let y = lo.y + (hi.y - lo.y) * (iy as f32 + 0.5) / n as f32;
        for ix in 0..n {
            let p = Vec2::new(lo.x + (hi.x - lo.x) * (ix as f32 + 0.5) / n as f32, y);
            if point_in_polygon(p, a) {
                inside_a += 1;
                if point_in_polygon(p, b) {
                    inside_both += 1;
                }
            }
        }
    }
    if inside_a == 0 { 0.0 } else { inside_both as f32 / inside_a as f32 }
}

pub fn simplify_line(pts: &[Vec2], eps: f32) -> Vec<Vec2> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    fn dp(chain: &[Vec2], eps: f32, out: &mut Vec<Vec2>) {
        if chain.len() <= 2 {
            out.push(chain[0]);
            return;
        }
        let (a, b) = (chain[0], *chain.last().unwrap());
        let (mut idx, mut max_d) = (0, -1.0f32);
        for (i, &p) in chain.iter().enumerate().skip(1).take(chain.len() - 2) {
            let d = dist_seg(p, a, b);
            if d > max_d {
                max_d = d;
                idx = i;
            }
        }
        if max_d > eps {
            dp(&chain[..=idx], eps, out);
            dp(&chain[idx..], eps, out);
        } else {
            out.push(a);
        }
    }
    let mut out = Vec::new();
    dp(pts, eps, &mut out);
    out.push(*pts.last().unwrap());
    out
}

pub fn ring_offsets(max_r: f32, step: f32, spokes: usize) -> impl Iterator<Item = Vec2> {
    let rings = ((max_r + 1e-4) / step).floor() as usize;
    (1..=rings).flat_map(move |k| {
        let r = k as f32 * step;
        (0..spokes).map(move |i| {
            let a = i as f32 * std::f32::consts::TAU / spokes as f32;
            Vec2::new(a.cos() * r, a.sin() * r)
        })
    })
}

pub fn flood_fill(w: usize, h: usize, passable: impl Fn(usize, usize) -> bool, start: (usize, usize)) -> Vec<bool> {
    let mut seen = vec![false; w * h];
    if start.0 >= w || start.1 >= h || !passable(start.0, start.1) {
        return seen;
    }
    let mut q = std::collections::VecDeque::new();
    seen[start.1 * w + start.0] = true;
    q.push_back(start);
    while let Some((x, y)) = q.pop_front() {
        for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
            let (nx, ny) = (x as isize + dx, y as isize + dy);
            if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                let (ux, uy) = (nx as usize, ny as usize);
                let i = uy * w + ux;
                if !seen[i] && passable(ux, uy) {
                    seen[i] = true;
                    q.push_back((ux, uy));
                }
            }
        }
    }
    seen
}

pub fn ll_inside(lat: f64, lon: f64, poly: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (ay, ax) = poly[i];
        let (by, bx) = poly[j];
        if (ay > lat) != (by > lat) && lon < (bx - ax) * (lat - ay) / (by - ay) + ax {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn ll_centroid(poly: &[(f64, f64)]) -> (f64, f64) {
    let n = poly.len().max(1) as f64;
    (poly.iter().map(|p| p.0).sum::<f64>() / n, poly.iter().map(|p| p.1).sum::<f64>() / n)
}

pub fn ll_bbox(poly: &[(f64, f64)]) -> (f64, f64, f64, f64) {
    let (mut s, mut w, mut n, mut e) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(lat, lon) in poly {
        s = s.min(lat);
        w = w.min(lon);
        n = n.max(lat);
        e = e.max(lon);
    }
    (s, w, n, e)
}

pub fn ll_area_m2(poly: &[(f64, f64)]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let (lat0, lon0) = ll_centroid(poly);
    let my = 111_195.0;
    let mx = my * lat0.to_radians().cos();
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        a += (p.1 - lon0) * mx * (q.0 - lat0) * my - (q.1 - lon0) * mx * (p.0 - lat0) * my;
    }
    a.abs() * 0.5
}

pub fn dist_to_polygon(p: Vec2, poly: &[Vec2]) -> f32 {
    if point_in_polygon(p, poly) { 0.0 } else { dist_to_boundary(poly, p) }
}

pub fn convex_hull(pts: &[Vec2]) -> Vec<Vec2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut s = pts.to_vec();
    s.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    s.dedup_by(|a, b| a.dist(*b) < 1e-6);
    if s.len() < 3 {
        return s;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).cross(b - o);
    let mut lo: Vec<Vec2> = Vec::new();
    for &p in &s {
        while lo.len() >= 2 && cross(lo[lo.len() - 2], lo[lo.len() - 1], p) <= 0.0 {
            lo.pop();
        }
        lo.push(p);
    }
    let mut hi: Vec<Vec2> = Vec::new();
    for &p in s.iter().rev() {
        while hi.len() >= 2 && cross(hi[hi.len() - 2], hi[hi.len() - 1], p) <= 0.0 {
            hi.pop();
        }
        hi.push(p);
    }
    lo.pop();
    hi.pop();
    lo.extend(hi);
    lo
}

pub fn min_rect(poly: &[Vec2]) -> Option<([Vec2; 4], f32, f32, f32)> {
    let hull = convex_hull(poly);
    let n = hull.len();
    if n < 3 {
        return None;
    }
    let mut best: Option<(f32, [Vec2; 4], f32, f32, f32)> = None;
    for i in 0..n {
        let d = hull[(i + 1) % n] - hull[i];
        let l = d.len();
        if l < 1e-6 {
            continue;
        }
        let u = d / l;
        let v = u.perp();
        let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for &p in &hull {
            let pu = p.dot(u);
            let pv = p.dot(v);
            u0 = u0.min(pu);
            u1 = u1.max(pu);
            v0 = v0.min(pv);
            v1 = v1.max(pv);
        }
        let (du, dv) = (u1 - u0, v1 - v0);
        let a = du * dv;
        if best.as_ref().is_none_or(|b| a < b.0) {
            let corners = [u * u0 + v * v0, u * u1 + v * v0, u * u1 + v * v1, u * u0 + v * v1];
            let (long, short, dir) = if du >= dv { (du, dv, u) } else { (dv, du, v) };
            best = Some((a, corners, long, short, dir.y.atan2(dir.x)));
        }
    }
    best.map(|(_, c, l, s, ang)| (c, l, s, ang))
}

pub fn simplify_ring(pts: &[Vec2], eps: f32) -> Vec<Vec2> {
    if pts.len() < 4 {
        return pts.to_vec();
    }
    let (mut best_i, mut best_j, mut best_d) = (0, pts.len() / 2, -1.0f32);
    for i in 0..pts.len() {
        for j in (i + 1)..pts.len() {
            let d = (pts[i] - pts[j]).len_sq();
            if d > best_d {
                best_d = d;
                best_i = i;
                best_j = j;
            }
        }
    }
    fn dp(chain: &[Vec2], eps: f32, out: &mut Vec<Vec2>) {
        if chain.len() <= 2 {
            out.push(chain[0]);
            return;
        }
        let (a, b) = (chain[0], *chain.last().unwrap());
        let (mut idx, mut max_d) = (0, -1.0f32);
        for (i, &p) in chain.iter().enumerate().skip(1).take(chain.len() - 2) {
            let d = dist_seg(p, a, b);
            if d > max_d {
                max_d = d;
                idx = i;
            }
        }
        if max_d > eps {
            dp(&chain[..=idx], eps, out);
            dp(&chain[idx..], eps, out);
        } else {
            out.push(a);
        }
    }
    let c1 = &pts[best_i..=best_j];
    let mut c2: Vec<Vec2> = pts[best_j..].to_vec();
    c2.extend_from_slice(&pts[..=best_i]);
    let mut out = Vec::new();
    dp(c1, eps, &mut out);
    dp(&c2, eps, &mut out);
    out
}
