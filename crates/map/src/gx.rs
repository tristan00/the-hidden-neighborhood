//! Geometry helpers shared by the concepts. Tolerances come from `defs/geometry.toml`.

use crate::defs;
use geo::{Area, BooleanOps, Buffer, Coord, LineString, MultiPolygon, Polygon};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeomDef {
    /// lengths below this are zero
    pub eps_len: f64,
    /// polygons smaller than this (m²) are slivers and dropped by `clean`
    pub sliver_area: f64,
    /// decimals kept in the map file
    pub decimals: i32,
    /// cell size of segment indexes
    pub index_cell: f64,
}

static G: OnceLock<GeomDef> = OnceLock::new();
pub fn gd() -> &'static GeomDef {
    defs::once(&G, "geometry")
}

pub type P = Coord;
pub type Rings = Vec<Vec<[f64; 2]>>;

pub fn sub(a: P, b: P) -> P {
    P { x: a.x - b.x, y: a.y - b.y }
}
pub fn add(a: P, b: P) -> P {
    P { x: a.x + b.x, y: a.y + b.y }
}
pub fn mul(a: P, k: f64) -> P {
    P { x: a.x * k, y: a.y * k }
}
pub fn dot(a: P, b: P) -> f64 {
    a.x * b.x + a.y * b.y
}
pub fn cross(a: P, b: P) -> f64 {
    a.x * b.y - a.y * b.x
}
pub fn len(a: P) -> f64 {
    (a.x * a.x + a.y * a.y).sqrt()
}
pub fn dist(a: P, b: P) -> f64 {
    len(sub(a, b))
}
pub fn norm(a: P) -> P {
    let l = len(a);
    if l < gd().eps_len {
        P { x: 0.0, y: 0.0 }
    } else {
        mul(a, 1.0 / l)
    }
}
/// left normal
pub fn perp(a: P) -> P {
    P { x: -a.y, y: a.x }
}
pub fn lerp(a: P, b: P, t: f64) -> P {
    add(a, mul(sub(b, a), t))
}

/// closest point on segment ab to p, and its parameter
pub fn seg_closest(p: P, a: P, b: P) -> (P, f64) {
    let d = sub(b, a);
    let l2 = dot(d, d);
    let t = if l2 > 0.0 { (dot(sub(p, a), d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (add(a, mul(d, t)), t)
}

pub fn seg_dist(p: P, a: P, b: P) -> f64 {
    dist(p, seg_closest(p, a, b).0)
}

pub fn line_dist(p: P, l: &[P]) -> f64 {
    l.windows(2).map(|w| seg_dist(p, w[0], w[1])).fold(f64::INFINITY, f64::min)
}

/// closest point on a polyline: (point, distance along the line, segment index)
pub fn line_closest(p: P, l: &[P]) -> (P, f64, usize) {
    let mut best = (l[0], 0.0, 0usize, f64::INFINITY);
    let mut s = 0.0;
    for (i, w) in l.windows(2).enumerate() {
        let (q, t) = seg_closest(p, w[0], w[1]);
        let d = dist(p, q);
        let sl = dist(w[0], w[1]);
        if d < best.3 {
            best = (q, s + t * sl, i, d);
        }
        s += sl;
    }
    (best.0, best.1, best.2)
}

pub fn length(l: &[P]) -> f64 {
    l.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// point and unit direction at distance s along a polyline
pub fn along(l: &[P], s: f64) -> (P, P) {
    let mut acc = 0.0;
    for w in l.windows(2) {
        let sl = dist(w[0], w[1]);
        if acc + sl >= s && sl > 0.0 {
            return (lerp(w[0], w[1], (s - acc) / sl), norm(sub(w[1], w[0])));
        }
        acc += sl;
    }
    let n = l.len();
    (l[n - 1], norm(sub(l[n - 1], l[n.saturating_sub(2)])))
}


/// segment intersection parameters (t on ab, u on cd)
pub fn seg_cross(a: P, b: P, c: P, d: P) -> Option<(f64, f64)> {
    let r = sub(b, a);
    let s = sub(d, c);
    let den = cross(r, s);
    if den.abs() < gd().eps_len {
        return None;
    }
    let t = cross(sub(c, a), s) / den;
    let u = cross(sub(c, a), r) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}

pub fn poly(ring: Vec<P>) -> Polygon {
    Polygon::new(LineString::new(ring), vec![])
}

pub fn rect_poly(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon {
    poly(vec![P { x: x0, y: y0 }, P { x: x1, y: y0 }, P { x: x1, y: y1 }, P { x: x0, y: y1 }, P { x: x0, y: y0 }])
}

pub fn mp(p: Polygon) -> MultiPolygon {
    MultiPolygon(vec![p])
}

pub fn empty() -> MultiPolygon {
    MultiPolygon(vec![])
}

/// union of many areas, merged pairwise in a balanced tree (a single many-way union lost areas on
/// large inputs: a point inside one footprint fell outside the union of 900)
pub fn union_all(v: &[MultiPolygon]) -> MultiPolygon {
    let mut level: Vec<MultiPolygon> = v.iter().filter(|m| !m.0.is_empty()).cloned().collect();
    if level.is_empty() {
        return empty();
    }
    while level.len() > 1 {
        level = level.chunks(2).map(|c| if c.len() == 2 { c[0].union(&c[1]) } else { c[0].clone() }).collect();
    }
    level.pop().unwrap()
}

pub fn union_polys(v: &[Polygon]) -> MultiPolygon {
    union_all(&v.iter().map(|p| MultiPolygon::new(vec![p.clone()])).collect::<Vec<_>>())
}

/// drop slivers: polygons and holes smaller than the sliver area
pub fn clean(m: MultiPolygon) -> MultiPolygon {
    let a = gd().sliver_area;
    MultiPolygon(
        m.0.into_iter()
            .filter(|p| p.unsigned_area() > a)
            .map(|p| {
                let (ext, holes) = p.into_inner();
                Polygon::new(ext, holes.into_iter().filter(|h| Polygon::new(h.clone(), vec![]).unsigned_area() > a).collect())
            })
            .collect(),
    )
}

/// morphological closing: fills concave corners and gaps narrower than 2r
pub fn close(m: &MultiPolygon, r: f64) -> MultiPolygon {
    if m.0.is_empty() || r <= 0.0 {
        return m.clone();
    }
    m.buffer(r).buffer(-r)
}

/// morphological opening: removes parts narrower than 2r
pub fn open(m: &MultiPolygon, r: f64) -> MultiPolygon {
    if m.0.is_empty() || r <= 0.0 {
        return m.clone();
    }
    m.buffer(-r).buffer(r)
}

/// A strip along a polyline from `-right` to `left` of it (left positive), with flat ends and
/// bevelled joins.
pub fn strip(l: &[P], left: f64, right: f64) -> MultiPolygon {
    let mut pieces: Vec<Polygon> = vec![];
    for w in l.windows(2) {
        let d = norm(sub(w[1], w[0]));
        if len(d) == 0.0 {
            continue;
        }
        let n = perp(d);
        pieces.push(poly(vec![add(w[0], mul(n, -right)), add(w[1], mul(n, -right)), add(w[1], mul(n, left)), add(w[0], mul(n, left)), add(w[0], mul(n, -right))]));
    }
    for i in 1..l.len().saturating_sub(1) {
        let d0 = norm(sub(l[i], l[i - 1]));
        let d1 = norm(sub(l[i + 1], l[i]));
        let turn = cross(d0, d1);
        // the convex side is the right when turning left, the left when turning right
        let (side, n0, n1) = if turn > 0.0 { (-right, perp(d0), perp(d1)) } else { (left, perp(d0), perp(d1)) };
        if side.abs() < gd().eps_len {
            continue;
        }
        let v = l[i];
        let tri = poly(vec![v, add(v, mul(n0, side)), add(v, mul(n1, side)), v]);
        if tri.unsigned_area() > gd().eps_len {
            pieces.push(tri);
        }
    }
    union_polys(&pieces)
}


pub fn rings_of(m: &MultiPolygon) -> Rings {
    let dec = crate::units::decimal_scale(gd().decimals);
    let r = |v: f64| (v * dec).round() / dec;
    let mut out = vec![];
    // a ring rounded to the output's decimals, repeated points dropped; None when it collapses
    let ring = |l: &LineString| -> Option<Vec<[f64; 2]>> {
        let mut v: Vec<[f64; 2]> = vec![];
        for c in &l.0 {
            let q = [r(c.x), r(c.y)];
            if v.last() != Some(&q) {
                v.push(q);
            }
        }
        let area: f64 = v.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum::<f64>() / 2.0;
        (v.len() >= 4 && area.abs() > 0.0).then_some(v)
    };
    // exteriors counter-clockwise, holes clockwise: readers group holes by orientation
    for p in &m.0 {
        let p = geo::Orient::orient(p, geo::orient::Direction::Default);
        let Some(e) = ring(p.exterior()) else { continue };
        out.push(e);
        out.extend(p.interiors().iter().filter_map(ring));
    }
    out
}

pub fn round_pt(p: P) -> [f64; 2] {
    let dec = crate::units::decimal_scale(gd().decimals);
    [(p.x * dec).round() / dec, (p.y * dec).round() / dec]
}

pub fn line_of(l: &[P]) -> Vec<[f64; 2]> {
    l.iter().map(|p| round_pt(*p)).collect()
}

/// The polygons of a ring list written by `rings_of` (exterior rings are counter-clockwise or
/// clockwise consistently; a ring inside the previous exterior is its hole).
pub fn poly_of(r: &Rings) -> MultiPolygon {
    use geo::Contains;
    let mut polys: Vec<Polygon> = vec![];
    for ring in r {
        let ls = LineString::new(ring.iter().map(|p| P { x: p[0], y: p[1] }).collect());
        if let Some(last) = polys.last_mut() {
            if ls.0.len() > 2 && last.exterior().0.len() > 2 && Polygon::new(last.exterior().clone(), vec![]).contains(&ls.0[0]) && geo::Polygon::new(ls.clone(), vec![]).unsigned_area() < last.unsigned_area() {
                last.interiors_push(ls);
                continue;
            }
        }
        polys.push(Polygon::new(ls, vec![]));
    }
    MultiPolygon(polys)
}

/// oriented bounding box: (centre, unit long axis, half length, half width)
pub fn obb(m: &MultiPolygon) -> Option<(P, P, f64, f64)> {
    use geo::MinimumRotatedRect;
    let r = m.minimum_rotated_rect()?;
    let c = &r.exterior().0;
    let e0 = sub(c[1], c[0]);
    let e1 = sub(c[2], c[1]);
    let ctr = mul(add(c[0], c[2]), 0.5);
    if len(e0) >= len(e1) {
        Some((ctr, norm(e0), len(e0) / 2.0, len(e1) / 2.0))
    } else {
        Some((ctr, norm(e1), len(e1) / 2.0, len(e0) / 2.0))
    }
}



/// Segments indexed on a grid, for nearest and ray queries.
pub struct SegIndex {
    pub segs: Vec<(P, P, usize)>,
    grid: BTreeMap<(i64, i64), Vec<usize>>,
    cell: f64,
}

impl Default for SegIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl SegIndex {
    pub fn new() -> Self {
        SegIndex { segs: vec![], grid: BTreeMap::new(), cell: gd().index_cell }
    }
    fn key(&self, p: P) -> (i64, i64) {
        ((p.x / self.cell).floor() as i64, (p.y / self.cell).floor() as i64)
    }
    pub fn add(&mut self, a: P, b: P, tag: usize) {
        let i = self.segs.len();
        self.segs.push((a, b, tag));
        let (k0, k1) = (self.key(P { x: a.x.min(b.x), y: a.y.min(b.y) }), self.key(P { x: a.x.max(b.x), y: a.y.max(b.y) }));
        for gx in k0.0..=k1.0 {
            for gy in k0.1..=k1.1 {
                self.grid.entry((gx, gy)).or_default().push(i);
            }
        }
    }
    pub fn add_line(&mut self, l: &[P], tag: usize) {
        for w in l.windows(2) {
            self.add(w[0], w[1], tag);
        }
    }
    pub fn add_mp(&mut self, m: &MultiPolygon, tag: usize) {
        for p in &m.0 {
            self.add_line(&p.exterior().0, tag);
            for h in p.interiors() {
                self.add_line(&h.0, tag);
            }
        }
    }
    fn around(&self, p: P, r: f64) -> Vec<usize> {
        let (k0, k1) = (self.key(P { x: p.x - r, y: p.y - r }), self.key(P { x: p.x + r, y: p.y + r }));
        let mut v = vec![];
        for gx in k0.0..=k1.0 {
            for gy in k0.1..=k1.1 {
                if let Some(s) = self.grid.get(&(gx, gy)) {
                    v.extend(s);
                }
            }
        }
        v.sort();
        v.dedup();
        v
    }
    /// tags of segments within r of p, each once
    pub fn tags_near(&self, p: P, r: f64) -> Vec<usize> {
        let mut t: Vec<usize> = self.around(p, r).into_iter().filter(|&i| { let (a, b, _) = self.segs[i]; seg_dist(p, a, b) <= r }).map(|i| self.segs[i].2).collect();
        t.sort();
        t.dedup();
        t
    }
    /// nearest segment point within r: (point, distance, tag)
    pub fn near(&self, p: P, r: f64) -> Option<(P, f64, usize)> {
        self.around(p, r)
            .into_iter()
            .map(|i| {
                let (a, b, t) = self.segs[i];
                let (q, _) = seg_closest(p, a, b);
                (q, dist(p, q), t)
            })
            .filter(|x| x.1 <= r)
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)))
    }
    /// first hit of the ray p + t·dir, t in (0, max]: (t, tag)
    pub fn ray(&self, p: P, dir: P, max: f64) -> Option<(f64, usize)> {
        let q = add(p, mul(dir, max));
        let steps = (max / self.cell).ceil() as usize + 1;
        let mut ids: Vec<usize> = vec![];
        for k in 0..=steps {
            let c = lerp(p, q, k as f64 / steps as f64);
            ids.extend(self.around(c, self.cell));
        }
        ids.sort();
        ids.dedup();
        ids.into_iter()
            .filter_map(|i| {
                let (a, b, t) = self.segs[i];
                seg_cross(p, q, a, b).map(|(u, _)| (u * max, t))
            })
            .filter(|x| x.0 > gd().eps_len)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
    }
}

/// the area of a multipolygon minus another, cleaned
pub fn minus(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    if b.0.is_empty() {
        return a.clone();
    }
    clean(a.difference(b))
}

pub fn inter(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    clean(a.intersection(b))
}

/// The region of grid cells where `inside(i, j)` holds, as polygons: row runs merged into
/// rectangles, then unioned. Cell (i, j) spans x0 + i·cell .. x0 + (i+1)·cell, likewise y.
pub fn grid_region(nx: usize, ny: usize, x0: f64, y0: f64, cell: f64, inside: impl Fn(usize, usize) -> bool) -> MultiPolygon {
    // vertical merging of identical runs keeps the rectangle count low
    let mut open: BTreeMap<(usize, usize), (usize, usize)> = BTreeMap::new(); // (i0, i1) -> (j0, j1)
    let mut rects: Vec<Polygon> = vec![];
    for j in 0..=ny {
        let mut runs = vec![];
        if j < ny {
            let mut i = 0;
            while i < nx {
                if inside(i, j) {
                    let s = i;
                    while i < nx && inside(i, j) {
                        i += 1;
                    }
                    runs.push((s, i));
                } else {
                    i += 1;
                }
            }
        }
        let mut next: BTreeMap<(usize, usize), (usize, usize)> = BTreeMap::new();
        for r in &runs {
            match open.remove(r) {
                Some((j0, _)) => {
                    next.insert(*r, (j0, j + 1));
                }
                None => {
                    next.insert(*r, (j, j + 1));
                }
            }
        }
        for ((i0, i1), (j0, j1)) in std::mem::take(&mut open) {
            rects.push(rect_poly(x0 + i0 as f64 * cell, y0 + j0 as f64 * cell, x0 + i1 as f64 * cell, y0 + j1 as f64 * cell));
        }
        open = next;
    }
    union_polys(&rects)
}

/// the parts of `m` whose bounding boxes meet the bounding box of `near` (to keep booleans local)
pub fn parts_near(m: &MultiPolygon, near: &MultiPolygon) -> MultiPolygon {
    use geo::{BoundingRect, Intersects};
    let Some(r) = near.bounding_rect() else { return empty() };
    MultiPolygon(m.0.iter().filter(|p| p.bounding_rect().is_some_and(|b| b.intersects(&r))).cloned().collect())
}
