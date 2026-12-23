use crate::forms::RoofForm;
use render_kit::plane::{clip as clip2, hull, open_ring};
use render_kit::Pt;

#[derive(Clone)]
pub struct Planes {
    planes: Vec<[f64; 3]>,
    holes: Vec<Vec<[f64; 3]>>,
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
    pub fn of(roof_dir: Pt, form: &RoofForm, poly: &[&Vec<Pt>], slopes: &[bool], tol: f64) -> Planes {
        let ring0 = open_ring(poly[0]);
        let l = (roof_dir[0].powi(2) + roof_dir[1].powi(2)).sqrt();
        let d = if l > 0.0 { [roof_dir[0] / l, roof_dir[1] / l] } else { [1.0, 0.0] };
        let n = [-d[1], d[0]];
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
                let n = ring0.len() as f64;
                let c = ring0.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0] / n, a[1] + p[1] / n]);
                for i in 0..ring0.len() {
                    let (a, e) = (ring0[i], ring0[(i + 1) % ring0.len()]);
                    let l = ((e[0] - a[0]).powi(2) + (e[1] - a[1]).powi(2)).sqrt();
                    if l <= 0.0 {
                        continue;
                    }
                    let mut o = [(e[1] - a[1]) / l, -(e[0] - a[0]) / l];
                    if o[0] * (a[0] - c[0]) + o[1] * (a[1] - c[1]) < 0.0 {
                        o = [-o[0], -o[1]];
                    }
                    let dd = o[0] * (a[0] - c[0]) + o[1] * (a[1] - c[1]);
                    if dd <= 0.0 {
                        continue;
                    }
                    let q = [(o[0] * a[0] + o[1] * a[1]) / dd, -o[0] / dd, -o[1] / dd];
                    for [h, k] in &lines {
                        planes.push([h + k * q[0], k * q[1], k * q[2]]);
                    }
                }
                floor = Some(0.0);
            }
            _ => {
                let r = form.ridge;
                add(1.0 / (2.0 * r), 1.0 / (2.0 * w * r), 0.0, 0.0);
                add(1.0 / (2.0 * (1.0 - r)), -1.0 / (2.0 * w * (1.0 - r)), 0.0, 0.0);
                if form.hip_from < 1.0 {
                    let e = if form.apex { hl } else { w.min(hl) };
                    add(hl / e, 0.0, -1.0 / e, form.hip_from);
                    add(hl / e, 0.0, 1.0 / e, form.hip_from);
                }
                for (ring, _) in poly[1..].iter().zip(slopes).filter(|(_, s)| **s) {
                    let h = hull(open_ring(ring));
                    if h.len() < 3 {
                        continue;
                    }
                    let mut ds: Vec<[f64; 3]> = (0..h.len())
                        .map(|i| {
                            let (a, c) = (h[i], h[(i + 1) % h.len()]);
                            let l = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
                            let o = [(c[1] - a[1]) / l, -(c[0] - a[0]) / l];
                            [-(o[0] * a[0] + o[1] * a[1]), o[0], o[1]]
                        })
                        .collect();
                    ds.push([0.0; 3]);
                    holes.push(ds);
                }
            }
        }
        Planes { planes: dedup(planes, tol), holes, lines, ws: w, floor, tol }
    }
    fn over(&self, dist: [f64; 3]) -> impl Iterator<Item = [f64; 3]> + '_ {
        self.lines.iter().map(move |[a, k]| [a + k * dist[0] / self.ws, k * dist[1] / self.ws, k * dist[2] / self.ws])
    }
    pub fn share(&self, p: Pt) -> f64 {
        let mut v = self.planes.iter().map(|c| ev(*c, p)).fold(f64::INFINITY, f64::min);
        for h in &self.holes {
            let far = h.iter().map(|c| ev(*c, p)).fold(f64::NEG_INFINITY, f64::max);
            v = v.min(self.lines.iter().map(|[a, k]| a + k * far / self.ws).fold(f64::INFINITY, f64::min));
        }
        self.floor.map_or(v, |f| v.max(f))
    }
    pub fn slope(&self, p: Pt) -> [f64; 2] {
        let mut best_v = f64::INFINITY;
        let mut best_s = [0.0, 0.0];
        for c in &self.planes {
            let v = ev(*c, p);
            if v < best_v {
                best_v = v;
                best_s = [c[1], c[2]];
            }
        }
        for h in &self.holes {
            if let Some((far, dh)) = h.iter().map(|c| (ev(*c, p), c)).max_by(|a, b| a.0.total_cmp(&b.0)) {
                for [a, k] in &self.lines {
                    let v = a + k * far / self.ws;
                    if v < best_v {
                        best_v = v;
                        best_s = [k * dh[1] / self.ws, k * dh[2] / self.ws];
                    }
                }
            }
        }
        if self.floor.is_some_and(|f| f >= best_v) {
            [0.0, 0.0]
        } else {
            best_s
        }
    }
    fn cells(&self, poly: Vec<Pt>) -> Vec<(Vec<Pt>, Vec<[f64; 3]>)> {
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
    pub fn pieces(&self, tri: [Pt; 3], out: &mut Vec<[Pt; 3]>) {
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
    pub fn edge(&self, a: Pt, c: Pt, out: &mut Vec<Pt>) {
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

fn dedup(planes: Vec<[f64; 3]>, tol: f64) -> Vec<[f64; 3]> {
    let mut kept: Vec<[f64; 3]> = vec![];
    for p in planes {
        if !kept.iter().any(|k| (0..3).all(|c| (k[c] - p[c]).abs() <= tol)) {
            kept.push(p);
        }
    }
    kept
}
