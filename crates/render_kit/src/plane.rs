//! Flat geometry the drawn things share: rings grouped into polygons, areas, point in rings,
//! distances to lines, convex clipping, a ring grown outward, a convex hull, triangulation.

use crate::Pt;

/// rings of a multipolygon grouped into polygons: each outline (counter-clockwise) with the holes
/// that follow it (clockwise)
pub fn polygons(r: &[Vec<Pt>]) -> Vec<Vec<&Vec<Pt>>> {
    let mut out: Vec<Vec<&Vec<Pt>>> = vec![];
    for ring in r {
        if ring.len() < 3 {
            continue;
        }
        if signed_area(ring) > 0.0 || out.is_empty() {
            out.push(vec![ring]);
        } else if let Some(last) = out.last_mut() {
            last.push(ring);
        }
    }
    out
}

pub fn signed_area(r: &[Pt]) -> f64 {
    let n = r.len();
    (0..n).map(|i| r[i][0] * r[(i + 1) % n][1] - r[(i + 1) % n][0] * r[i][1]).sum::<f64>() / 2.0
}

/// a ring without its closing repeat
pub fn open_ring(r: &[Pt]) -> &[Pt] {
    if r.len() > 1 && r.first() == r.last() {
        &r[..r.len() - 1]
    } else {
        r
    }
}

/// even-odd point in rings
pub fn inside(r: &[Vec<Pt>], p: Pt) -> bool {
    let mut c = false;
    for ring in r {
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                c = !c;
            }
        }
    }
    c
}

/// distance from a point to a segment
pub fn seg_dist(p: Pt, a: Pt, c: Pt) -> f64 {
    let d = [c[0] - a[0], c[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    let u = if l2 > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    ((p[0] - a[0] - d[0] * u).powi(2) + (p[1] - a[1] - d[1] * u).powi(2)).sqrt()
}

/// distance from a point to a polyline, the nearest point on it and the unit direction of the
/// nearest segment
pub fn line_near(l: &[Pt], p: Pt) -> Option<(f64, Pt, Pt)> {
    let mut best: Option<(f64, Pt, Pt)> = None;
    for s in l.windows(2) {
        let (a, b) = (s[0], s[1]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let len2 = d[0] * d[0] + d[1] * d[1];
        if len2 <= 0.0 {
            continue;
        }
        let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0);
        let q = [a[0] + d[0] * t, a[1] + d[1] * t];
        let dist = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
        let len = len2.sqrt();
        if best.is_none_or(|(bd, _, _)| dist < bd) {
            best = Some((dist, q, [d[0] / len, d[1] / len]));
        }
    }
    best
}

/// unit direction and length of a segment (none when it has no length)
pub fn dir(a: Pt, e: Pt) -> Option<(Pt, f64)> {
    let len = ((e[0] - a[0]).powi(2) + (e[1] - a[1]).powi(2)).sqrt();
    (len > 0.0).then(|| ([(e[0] - a[0]) / len, (e[1] - a[1]) / len], len))
}

/// the part of a convex polygon where f >= 0
pub fn clip(poly: &[Pt], f: &dyn Fn(Pt) -> f64) -> Vec<Pt> {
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
/// than a right angle's mitre keeps the right angle's length); closed
pub fn grow(r: &[Pt], d: f64) -> Vec<Pt> {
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
    if let Some(first) = out.first().copied() {
        out.push(first);
    }
    out
}

/// a ring's convex hull, counter-clockwise (monotone chain)
pub fn hull(r: &[Pt]) -> Vec<Pt> {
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

/// the box holding every point of the rings: [x0, y0, x1, y1]
pub fn bbox(rings: &[Vec<Pt>]) -> [f64; 4] {
    rings.iter().flatten().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

/// an outline with holes as triangles (earcut): the points without closing repeats, and indices
/// oriented counter-clockwise (+Z normal) so double-sided shaders never flip surface normals
pub fn triangulate(poly: &[&Vec<Pt>]) -> (Vec<Pt>, Vec<u32>) {
    let mut pts: Vec<Pt> = vec![];
    let mut holes: Vec<u32> = vec![];
    for (k, ring) in poly.iter().enumerate() {
        if k > 0 {
            holes.push(pts.len() as u32);
        }
        pts.extend_from_slice(open_ring(ring));
    }
    let mut tris: Vec<u32> = vec![];
    earcut::Earcut::new().earcut(pts.iter().copied(), &holes, &mut tris);
    for t in tris.chunks_exact_mut(3) {
        let (a, b, c) = (pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]);
        if (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) < 0.0 {
            t.swap(1, 2);
        }
    }
    (pts, tris)
}

/// cuts a polyline at arc-length `gaps` `(from, to)`, returning the solid runs between gaps and the gap spans
pub fn split_gaps(line: &[Pt], gaps: &[(f64, f64)]) -> (Vec<Vec<Pt>>, Vec<(Pt, Pt)>) {
    if gaps.is_empty() {
        return (if line.len() >= 2 { vec![line.to_vec()] } else { vec![] }, vec![]);
    }
    let (mut runs, mut spans) = (vec![], vec![]);
    let mut cur: Vec<Pt> = vec![];
    let mut along = 0.0;
    for s in line.windows(2) {
        let (a, e) = (s[0], s[1]);
        let len = (e[0] - a[0]).hypot(e[1] - a[1]);
        if len <= 0.0 {
            continue;
        }
        let mut cuts = vec![0.0, len];
        for &(from, to) in gaps {
            for t in [from - along, to - along] {
                if t > 0.0 && t < len {
                    cuts.push(t);
                }
            }
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|x, y| (*x - *y).abs() < 1e-6);
        let p = |u: f64| [a[0] + (e[0] - a[0]) * u / len, a[1] + (e[1] - a[1]) * u / len];
        for w in cuts.windows(2) {
            let mid = along + (w[0] + w[1]) * 0.5;
            if gaps.iter().any(|&(from, to)| mid >= from && mid <= to) {
                if cur.len() >= 2 {
                    runs.push(std::mem::take(&mut cur));
                }
                cur.clear();
                spans.push((p(w[0]), p(w[1])));
            } else {
                let p0 = p(w[0]);
                if cur.last().is_none_or(|q| (q[0] - p0[0]).hypot(q[1] - p0[1]) > 1e-6) {
                    cur.push(p0);
                }
                cur.push(p(w[1]));
            }
        }
        along += len;
    }
    if cur.len() >= 2 {
        runs.push(cur);
    }
    (runs, spans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangulate_enforces_ccw_winding_for_cw_outlines() {
        let cw = vec![[0.0, 0.0], [0.0, 4.0], [4.0, 4.0], [4.0, 0.0], [0.0, 0.0]];
        let (pts, tris) = triangulate(&[&cw]);
        assert!(!tris.is_empty());
        for t in tris.chunks_exact(3) {
            let (a, b, c) = (pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]);
            let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            assert!(cross >= 0.0, "expected CCW triangle, got signed area {cross}");
        }
    }
}
