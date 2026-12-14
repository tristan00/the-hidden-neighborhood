//! Roofs as planes: each form (defs/viewer.toml [building.roof_form]) is the lowest of its planes
//! over the footprint, a wide courtyard sloped down to like an outer wall; and the convex-polygon
//! geometry (hull, clipping, growing a ring) it is drawn with.

use super::open_ring;
use crate::cfg::{Cfg, RoofForm};
use crate::map::{signed_area, Building, Pt};

/// a roof as planes: its height over the eave, as a share of the rise, is the lowest of them at
/// each point (never below `floor` where one is set). Every form is drawn so: a concave profile is
/// the lowest of its segments' lines, the slopes from each side the lowest of theirs. A courtyard
/// wide enough has the roof slope down to it as to the outer walls: there the profile is taken
/// over the distance out from the courtyard (from the nearest of its walls' lines, so from its
/// convex hull, and never less than none).
pub(super) struct Planes {
    /// share = p[0] + p[1] x + p[2] y
    planes: Vec<[f64; 3]>,
    /// for each courtyard sloped to, its walls' distances out from it (m) as planes, and zero
    holes: Vec<Vec<[f64; 3]>>,
    /// the profile's lines [a, k] (share = a + k q; the profile is the lowest) and the metres per
    /// unit of q for slopes down to a courtyard
    lines: Vec<[f64; 2]>,
    ws: f64,
    floor: Option<f64>,
    tol: f64,
}

fn ev(c: [f64; 3], p: Pt) -> f64 {
    c[0] + c[1] * p[0] + c[2] * p[1]
}

fn diff(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

impl Planes {
    /// a form's planes over one polygon (outline and courtyards), from its outline's bounding
    /// rectangle along roof_dir
    pub(super) fn of(b: &Building, form: &RoofForm, poly: &[&Vec<Pt>], cfg: &Cfg) -> Planes {
        let ring0 = open_ring(poly[0]);
        let l = (b.roof_dir[0].powi(2) + b.roof_dir[1].powi(2)).sqrt();
        let d = if l > 0.0 { [b.roof_dir[0] / l, b.roof_dir[1] / l] } else { [1.0, 0.0] };
        let n = [-d[1], d[0]];
        // across the ridge (t) and along it (s), and the rectangle's middle and half sizes on each
        let t = |p: Pt| p[0] * n[0] + p[1] * n[1];
        let s = |p: Pt| p[0] * d[0] + p[1] * d[1];
        let span = |f: &dyn Fn(Pt) -> f64| {
            let v: Vec<f64> = ring0.iter().map(|p| f(*p)).collect();
            let (a, c) = (v.iter().cloned().fold(f64::MAX, f64::min), v.iter().cloned().fold(f64::MIN, f64::max));
            ((a + c) / 2.0, ((c - a) / 2.0).max(f64::MIN_POSITIVE))
        };
        let ((tr, w), (sr, hl)) = (span(&t), span(&s));
        let lines: Vec<[f64; 2]> = form
            .half_profile()
            .windows(2)
            .map(|seg| {
                let ([q0, h0], [q1, h1]) = (seg[0], seg[1]);
                let k = (h1 - h0) / (q1 - q0);
                [h0 - k * q0, k]
            })
            .collect();
        let mut planes = vec![];
        // the profile over a measure of the way in, q = c + al (t - tr) + be (s - sr), raised by
        // `up`: one plane per segment
        let mut add = |c: f64, al: f64, be: f64, up: f64| {
            for [a, k] in &lines {
                let (c, al, be) = (a + up + k * c, k * al, k * be);
                planes.push([c - al * tr - be * sr, al * n[0] + be * d[0], al * n[1] + be * d[1]]);
            }
        };
        let mut floor = None;
        let mut holes = vec![];
        match form.kind.as_str() {
            "shed" => add(0.5, 0.0, -1.0 / (2.0 * hl), 0.0),
            "radial" => {
                // a pyramid of many sides standing in the ellipse in the rectangle (its corners on
                // the ellipse, so a round footprint's walls end level at the eave), never below
                // the eave (a dome on a square leaves the corners flat)
                let k = cfg.building.radial_sides;
                let inner = (std::f64::consts::PI / k as f64).cos();
                for i in 0..k {
                    let a = std::f64::consts::TAU * i as f64 / k as f64;
                    add(1.0, -a.cos() / (w * inner), -a.sin() / (hl * inner), 0.0);
                }
                floor = Some(0.0);
            }
            _ => {
                // from the side right of roof_dir to the ridge, and from the left
                let r = form.ridge;
                add(1.0 / (2.0 * r), 1.0 / (2.0 * w * r), 0.0, 0.0);
                add(1.0 / (2.0 * (1.0 - r)), -1.0 / (2.0 * w * (1.0 - r)), 0.0, 0.0);
                if form.hip_from < 1.0 {
                    // the ends, at the sides' pitch (steeper where the rectangle is shorter than
                    // wide, so the top still reaches the ridge), or rising to one apex
                    let e = if form.apex { hl } else { w.min(hl) };
                    add(hl / e, 0.0, -1.0 / e, form.hip_from);
                    add(hl / e, 0.0, 1.0 / e, form.hip_from);
                }
                // courtyards: each hull edge's distance out (away from the courtyard)
                for ring in &poly[1..] {
                    let r = open_ring(ring);
                    let area = signed_area(r).abs();
                    let per: f64 = (0..r.len()).map(|i| ((r[(i + 1) % r.len()][0] - r[i][0]).powi(2) + (r[(i + 1) % r.len()][1] - r[i][1]).powi(2)).sqrt()).sum();
                    if per <= 0.0 || 4.0 * area / per < cfg.building.courtyard_width {
                        continue;
                    }
                    let h = hull(r);
                    if h.len() < 3 {
                        continue;
                    }
                    let mut ds: Vec<[f64; 3]> = (0..h.len())
                        .map(|i| {
                            let (a, c) = (h[i], h[(i + 1) % h.len()]);
                            let l = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
                            // the hull turns counter-clockwise: out is to the right
                            let o = [(c[1] - a[1]) / l, -(c[0] - a[0]) / l];
                            [-(o[0] * a[0] + o[1] * a[1]), o[0], o[1]]
                        })
                        .collect();
                    ds.push([0.0; 3]);
                    holes.push(ds);
                }
            }
        }
        let tol = cfg.building.plane_tolerance;
        Planes { planes: dedup(planes, tol), holes, lines, ws: w, floor, tol }
    }
    /// a courtyard wall's distance plane as the profile's planes
    pub(super) fn over(&self, dist: [f64; 3]) -> impl Iterator<Item = [f64; 3]> + '_ {
        self.lines.iter().map(move |[a, k]| [a + k * dist[0] / self.ws, k * dist[1] / self.ws, k * dist[2] / self.ws])
    }
    pub(super) fn share(&self, p: Pt) -> f64 {
        let mut v = self.planes.iter().map(|c| ev(*c, p)).fold(f64::INFINITY, f64::min);
        for h in &self.holes {
            let far = h.iter().map(|c| ev(*c, p)).fold(f64::NEG_INFINITY, f64::max);
            v = v.min(self.lines.iter().map(|[a, k]| a + k * far / self.ws).fold(f64::INFINITY, f64::min));
        }
        self.floor.map_or(v, |f| v.max(f))
    }
    /// a convex polygon cut where the nearest wall of each courtyard changes: each part with the
    /// planes that hold over it
    pub(super) fn cells(&self, poly: Vec<Pt>) -> Vec<(Vec<Pt>, Vec<[f64; 3]>)> {
        let mut cells = vec![(poly, self.planes.clone())];
        for h in &self.holes {
            let mut next = vec![];
            for (poly, act) in cells {
                for de in h {
                    let mut z = poly.clone();
                    for df in h.iter().filter(|df| *df != de) {
                        z = clip2(&z, &|p| ev(diff(*de, *df), p));
                        if z.len() < 3 {
                            break;
                        }
                    }
                    if z.len() >= 3 {
                        let mut a = act.clone();
                        a.extend(self.over(*de));
                        next.push((z, dedup(a, self.tol)));
                    }
                }
            }
            cells = next;
        }
        cells
    }
    /// a triangle cut into pieces each on one plane (or on the floor): each plane's part of it is
    /// where it is no higher than any other
    pub(super) fn pieces(&self, tri: [Pt; 3], out: &mut Vec<[Pt; 3]>) {
        for (cell, act) in self.cells(tri.to_vec()) {
            for (i, pi) in act.iter().enumerate() {
                let mut poly = cell.clone();
                for (_, pj) in act.iter().enumerate().filter(|(j, _)| *j != i) {
                    poly = clip2(&poly, &|p| ev(diff(*pj, *pi), p));
                    if poly.len() < 3 {
                        break;
                    }
                }
                let mut parts = vec![poly];
                if let Some(f) = self.floor {
                    let p = parts.pop().unwrap();
                    parts = vec![clip2(&p, &|q| ev(*pi, q) - f), clip2(&p, &|q| f - ev(*pi, q))];
                }
                for p in parts.iter().filter(|p| p.len() >= 3) {
                    out.extend((1..p.len() - 1).map(|k| [p[0], p[k], p[k + 1]]));
                }
            }
        }
    }
    /// the points strictly between a and c where the roof over the line a-c bends, in order
    pub(super) fn edge(&self, a: Pt, c: Pt, out: &mut Vec<Pt>) {
        // where along a-c (0 to 1) a plane is no lower than zero, within [lo, hi]
        let keep = |g: [f64; 3], lo: &mut f64, hi: &mut f64| {
            let (g0, g1) = (ev(g, a), ev(g, c));
            if g0 == g1 {
                if g0 < 0.0 {
                    *hi = *lo - 1.0;
                }
            } else if g1 > g0 {
                *lo = lo.max(g0 / (g0 - g1));
            } else {
                *hi = hi.min(g0 / (g0 - g1));
            }
        };
        let mut cells = vec![(0.0f64, 1.0f64, self.planes.clone())];
        for h in &self.holes {
            let mut next = vec![];
            for (lo0, hi0, act) in &cells {
                for de in h {
                    let (mut lo, mut hi) = (*lo0, *hi0);
                    for df in h.iter().filter(|df| *df != de) {
                        keep(diff(*de, *df), &mut lo, &mut hi);
                    }
                    if lo < hi {
                        let mut a = act.clone();
                        a.extend(self.over(*de));
                        next.push((lo, hi, dedup(a, self.tol)));
                    }
                }
            }
            cells = next;
        }
        let mut us: Vec<f64> = vec![];
        for (lo0, hi0, act) in &cells {
            us.extend([*lo0, *hi0]);
            for (i, pi) in act.iter().enumerate() {
                let (mut lo, mut hi) = (*lo0, *hi0);
                for (_, pj) in act.iter().enumerate().filter(|(j, _)| *j != i) {
                    keep(diff(*pj, *pi), &mut lo, &mut hi);
                }
                if lo >= hi {
                    continue;
                }
                us.extend([lo, hi]);
                if let Some(f) = self.floor {
                    let (fa, fc) = (ev(*pi, a) - f, ev(*pi, c) - f);
                    if fa != fc {
                        us.push((fa / (fa - fc)).clamp(lo, hi));
                    }
                }
            }
        }
        us.retain(|u| *u > self.tol && *u < 1.0 - self.tol);
        us.sort_by(|x, y| x.total_cmp(y));
        us.dedup_by(|x, y| (*x - *y).abs() <= self.tol);
        out.extend(us.iter().map(|u| [a[0] + (c[0] - a[0]) * u, a[1] + (c[1] - a[1]) * u]));
    }
}

/// planes without any equal (within tol) to an earlier one
fn dedup(planes: Vec<[f64; 3]>, tol: f64) -> Vec<[f64; 3]> {
    let mut kept: Vec<[f64; 3]> = vec![];
    for p in planes {
        if !kept.iter().any(|k| (0..3).all(|c| (k[c] - p[c]).abs() <= tol)) {
            kept.push(p);
        }
    }
    kept
}

/// a ring's convex hull, counter-clockwise (monotone chain)
fn hull(r: &[Pt]) -> Vec<Pt> {
    let mut p = r.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    let turn = |o: Pt, a: Pt, b: Pt| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut h: Vec<Pt> = vec![];
    for pass in 0..2 {
        let start = h.len();
        let pts: Vec<Pt> = if pass == 0 { p.clone() } else { p.iter().rev().cloned().collect() };
        for q in pts {
            while h.len() >= start + 2 && turn(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h
}

/// the part of a convex polygon where f >= 0
fn clip2(poly: &[Pt], f: &dyn Fn(Pt) -> f64) -> Vec<Pt> {
    let mut out = vec![];
    for k in 0..poly.len() {
        let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
        let (fp, fq) = (f(p), f(q));
        if fp >= 0.0 {
            out.push(p);
        }
        if (fp >= 0.0) != (fq >= 0.0) {
            let u = fp / (fp - fq);
            out.push([p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u]);
        }
    }
    out
}

/// a ring moved out by `d` (each edge along its outward normal, corners mitred; a corner sharper
/// than a right angle's mitre keeps the right angle's length)
pub(super) fn grow(r: &[Pt], d: f64) -> Vec<Pt> {
    let n = r.len();
    let area: f64 = (0..n).map(|i| r[i][0] * r[(i + 1) % n][1] - r[(i + 1) % n][0] * r[i][1]).sum();
    let sg = if area >= 0.0 { 1.0 } else { -1.0 };
    let normal = |a: Pt, b: Pt| {
        let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(f64::MIN_POSITIVE);
        [(b[1] - a[1]) / l * sg, -(b[0] - a[0]) / l * sg]
    };
    let mut out: Vec<Pt> = (0..n)
        .map(|i| {
            let (p, a, b) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
            let (n1, n2) = (normal(p, a), normal(a, b));
            let k = (1.0 + n1[0] * n2[0] + n1[1] * n2[1]).max(1.0);
            [a[0] + (n1[0] + n2[0]) / k * d, a[1] + (n1[1] + n2[1]) / k * d]
        })
        .collect();
    out.push(out[0]);
    out
}
