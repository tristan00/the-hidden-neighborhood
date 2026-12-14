//! Flat geometry the drawn things share: rings grouped into polygons, areas, point in rings,
//! distances to lines, convex clipping, a ring grown outward, a convex hull, triangulation.

use crate::{Pt, P3};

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

/// the part of a convex polygon in space where f >= 0
pub fn clip3(poly: &[P3], f: &dyn Fn(P3) -> f64) -> Vec<P3> {
    let mut out = vec![];
    for k in 0..poly.len() {
        let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
        let (fp, fq) = (f(p), f(q));
        if fp >= 0.0 {
            out.push(p);
        }
        if (fp >= 0.0) != (fq >= 0.0) {
            let u = fp / (fp - fq);
            out.push([p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u, p[2] + (q[2] - p[2]) * u]);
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
    (pts, tris)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(s: f64) -> Vec<Pt> {
        vec![[0.0, 0.0], [s, 0.0], [s, s], [0.0, s], [0.0, 0.0]]
    }

    #[test]
    fn rings_polygons_and_tests() {
        let outer = square(10.0);
        let hole: Vec<Pt> = vec![[4.0, 4.0], [4.0, 6.0], [6.0, 6.0], [6.0, 4.0], [4.0, 4.0]];
        let rings = vec![outer.clone(), hole.clone()];
        let polys = polygons(&rings);
        assert_eq!(polys.len(), 1);
        assert_eq!(polys[0].len(), 2);
        assert!(inside(&rings, [1.0, 1.0]) && !inside(&rings, [5.0, 5.0]));
        assert_eq!(open_ring(&outer).len(), 4);
        let (pts, tris) = triangulate(&polys[0]);
        let area: f64 = tris.chunks(3).map(|t| signed_area(&[pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]]).abs()).sum();
        assert!((area - 96.0).abs() < 1e-9);
        assert!((seg_dist([5.0, 3.0], [0.0, 0.0], [10.0, 0.0]) - 3.0).abs() < 1e-12);
        let (d, q, u) = line_near(&outer, [5.0, -1.0]).unwrap();
        assert!((d - 1.0).abs() < 1e-12 && q == [5.0, 0.0] && u == [1.0, 0.0]);
        let g = grow(open_ring(&outer), 1.0);
        assert_eq!(g.first(), g.last());
        assert!((signed_area(&g) - 144.0).abs() < 1e-9, "a square grown by 1 m each side");
        let h = hull(&[[0.0, 0.0], [2.0, 0.0], [1.0, 0.5], [2.0, 2.0], [0.0, 2.0]]);
        assert_eq!(h.len(), 4);
        let half = clip(&open_ring(&outer).to_vec(), &|p| p[0] - 5.0);
        assert!((signed_area(&half) - 50.0).abs() < 1e-9);
        assert_eq!(bbox(&rings), [0.0, 0.0, 10.0, 10.0]);
    }
}
