use crate::defs;
use geo::{Area, BooleanOps, BoundingRect, Buffer, Contains, Coord, Intersects, LineString, MultiPolygon, Polygon};
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeomDef {
    pub eps_len: f64,
    pub sliver_area: f64,
    pub decimals: i32,
    pub index_cell: f64,
}

static G: OnceLock<GeomDef> = OnceLock::new();
pub fn gd() -> &'static GeomDef {
    defs::once(&G, "geometry")
}

pub type P = Coord;
pub type Rings = Vec<Vec<[f64; 2]>>;

#[derive(Clone, Copy)]
pub struct Footprint {
    centre: P,
    axis: P,
    half: [f64; 2],
}

impl Footprint {
    pub fn new(centre: [f64; 2], direction: [f64; 2], length: f64, width: f64) -> Self {
        let axis = norm(P { x: direction[0], y: direction[1] });
        Self {
            centre: P { x: centre[0], y: centre[1] },
            axis: if len(axis) > 0.0 { axis } else { P { x: 0.0, y: 1.0 } },
            half: [length * 0.5, width * 0.5],
        }
    }

    fn extent(self, axis: P) -> f64 {
        self.half[0] * dot(self.axis, axis).abs() + self.half[1] * cross(self.axis, axis).abs()
    }

    pub fn overlaps(self, other: Self, gap: f64) -> bool {
        let d = sub(other.centre, self.centre);
        let reach = self.half[0] + self.half[1] + other.half[0] + other.half[1] + gap;
        d.x.abs() < reach && d.y.abs() < reach &&
            [self.axis, perp(self.axis), other.axis, perp(other.axis)].into_iter()
                .all(|u| dot(d, u).abs() < self.extent(u) + other.extent(u) + gap)
    }
}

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
pub fn perp(a: P) -> P {
    P { x: -a.y, y: a.x }
}
pub fn lerp(a: P, b: P, t: f64) -> P {
    add(a, mul(sub(b, a), t))
}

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

fn union_tree(mut level: Vec<MultiPolygon>) -> MultiPolygon {
    if level.is_empty() {
        return empty();
    }
    while level.len() > 1 {
        if level.len() >= 4 {
            level = level.par_chunks(2).map(|c| if c.len() == 2 { c[0].union(&c[1]) } else { c[0].clone() }).collect();
        } else {
            level = level.chunks(2).map(|c| if c.len() == 2 { c[0].union(&c[1]) } else { c[0].clone() }).collect();
        }
    }
    level.pop().unwrap()
}

pub fn union_all(v: &[MultiPolygon]) -> MultiPolygon {
    let total: usize = v.iter().map(|m| m.0.len()).sum();
    if total == 0 {
        return empty();
    }
    let mut polys: Vec<Polygon> = Vec::with_capacity(total);
    let mut bbs: Vec<[f64; 4]> = Vec::with_capacity(total);
    for m in v {
        for p in &m.0 {
            if let Some(r) = p.bounding_rect() {
                bbs.push([r.min().x, r.min().y, r.max().x, r.max().y]);
                polys.push(p.clone());
            }
        }
    }
    let n = polys.len();
    if n <= 1 {
        return MultiPolygon(polys);
    }
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| bbs[a][0].total_cmp(&bbs[b][0]));
    for a_pos in 0..n {
        let i = order[a_pos];
        let [_, ay0, ax1, ay1] = bbs[i];
        for &j in &order[a_pos + 1..] {
            if bbs[j][0] > ax1 {
                break;
            }
            if bbs[j][1] <= ay1 && bbs[j][3] >= ay0 {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                if ri != rj {
                    if ri < rj {
                        parent[rj] = ri;
                    } else {
                        parent[ri] = rj;
                    }
                }
            }
        }
    }
    let mut groups: GridMap<usize, Vec<usize>> = GridMap::default();
    for i in 0..n {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    let mut roots: Vec<(usize, Vec<usize>)> = groups.into_iter().collect();
    roots.sort_unstable_by_key(|(r, _)| *r);
    let mut out: Vec<Polygon> = Vec::with_capacity(n);
    let mut multi: Vec<Vec<MultiPolygon>> = Vec::new();
    let mut slot_polys: Vec<Option<Polygon>> = polys.into_iter().map(Some).collect();
    for (_, idxs) in roots {
        if idxs.len() == 1 {
            out.push(slot_polys[idxs[0]].take().unwrap());
        } else {
            multi.push(idxs.into_iter().map(|i| MultiPolygon(vec![slot_polys[i].take().unwrap()])).collect());
        }
    }
    if multi.len() >= 2 {
        let merged: Vec<MultiPolygon> = multi.into_par_iter().map(union_tree).collect();
        for m in merged {
            out.extend(m.0);
        }
    } else {
        for items in multi {
            out.extend(union_tree(items).0);
        }
    }
    MultiPolygon(out)
}

pub fn union_polys(v: &[Polygon]) -> MultiPolygon {
    union_all(&v.iter().map(|p| MultiPolygon::new(vec![p.clone()])).collect::<Vec<_>>())
}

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

pub fn drop_small(m: MultiPolygon, min_area: f64) -> MultiPolygon {
    clean(MultiPolygon(
        m.0.into_iter()
            .filter(|p| Polygon::new(p.exterior().clone(), vec![]).unsigned_area() >= min_area)
            .map(|p| {
                let (ext, holes) = p.into_inner();
                Polygon::new(ext, holes.into_iter().filter(|h| Polygon::new(h.clone(), vec![]).unsigned_area() >= min_area).collect())
            })
            .collect(),
    ))
}

pub fn close(m: &MultiPolygon, r: f64) -> MultiPolygon {
    if m.0.is_empty() || r <= 0.0 {
        return m.clone();
    }
    m.buffer(r).buffer(-r)
}

pub fn open(m: &MultiPolygon, r: f64) -> MultiPolygon {
    if m.0.is_empty() || r <= 0.0 {
        return m.clone();
    }
    let eroded = if m.0.len() >= 16 {
        let min_span = 2.0 * r;
        let parts: Vec<Polygon> = m
            .0
            .par_iter()
            .filter(|p| p.bounding_rect().is_some_and(|bb| bb.width() > min_span && bb.height() > min_span))
            .flat_map_iter(|p| p.buffer(-r).0)
            .collect();
        MultiPolygon(parts)
    } else {
        m.buffer(-r)
    };
    if eroded.0.is_empty() {
        return eroded;
    }
    eroded.buffer(r)
}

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
        let (outer, inner) = if turn > 0.0 {
            if right <= 0.0 { continue; }
            (-right, left.min(0.0))
        } else {
            if left <= 0.0 { continue; }
            (left, -right.min(0.0))
        };
        let at = |d, offset| add(l[i], mul(perp(d), offset));
        let mut join = vec![at(d0, inner), at(d0, outer), at(d1, outer)];
        if inner != 0.0 {
            join.push(at(d1, inner));
        }
        join.push(join[0]);
        let wedge = poly(join);
        if wedge.unsigned_area() > gd().eps_len {
            pieces.push(wedge);
        }
    }
    union_polys(&pieces)
}

pub fn rings_of(m: &MultiPolygon) -> Rings {
    let dec = crate::units::decimal_scale(gd().decimals);
    let r = |v: f64| (v * dec).round() / dec;
    let mut out = vec![];
    let ring = |l: &LineString| -> Option<Vec<[f64; 2]>> {
        let mut v: Vec<[f64; 2]> = vec![];
        for c in &l.0 {
            let q = [r(c.x), r(c.y)];
            if v.last() == Some(&q) {
                continue;
            }
            if v.len() >= 2 && v[v.len() - 2] == q {
                v.pop();
                continue;
            }
            v.push(q);
        }
        while v.len() >= 4 && v.first() == v.last() && v[1] == v[v.len() - 2] {
            v.pop();
            v.remove(0);
            if let Some(&f) = v.first() {
                if v.last() != Some(&f) {
                    v.push(f);
                }
            }
        }
        let area: f64 = v.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum::<f64>() / 2.0;
        (v.len() >= 4 && area.abs() > 0.0).then_some(v)
    };
    let self_crosses = |v: &[[f64; 2]]| -> bool {
        let n = v.len().saturating_sub(1);
        if n < 4 {
            return false;
        }
        if n <= 32 {
            return (0..n).any(|i| {
                let (ax0, ay0, ax1, ay1) = (v[i][0].min(v[i + 1][0]), v[i][1].min(v[i + 1][1]), v[i][0].max(v[i + 1][0]), v[i][1].max(v[i + 1][1]));
                let (a, b) = (P { x: v[i][0], y: v[i][1] }, P { x: v[i + 1][0], y: v[i + 1][1] });
                (i + 2..n).any(|j| {
                    if i == 0 && j == n - 1 {
                        return false;
                    }
                    let (bx0, bx1) = (v[j][0].min(v[j + 1][0]), v[j][0].max(v[j + 1][0]));
                    if bx0 > ax1 || bx1 < ax0 {
                        return false;
                    }
                    let (by0, by1) = (v[j][1].min(v[j + 1][1]), v[j][1].max(v[j + 1][1]));
                    if by0 > ay1 || by1 < ay0 {
                        return false;
                    }
                    seg_cross(a, b, P { x: v[j][0], y: v[j][1] }, P { x: v[j + 1][0], y: v[j + 1][1] }).is_some()
                })
            });
        }
        let mut segs: Vec<(f64, f64, f64, f64, usize)> = (0..n)
            .map(|i| {
                let (p0, p1) = (v[i], v[i + 1]);
                (p0[0].min(p1[0]), p0[0].max(p1[0]), p0[1].min(p1[1]), p0[1].max(p1[1]), i)
            })
            .collect();
        segs.sort_by(|a, b| a.0.total_cmp(&b.0));
        for a_idx in 0..segs.len() {
            let (_, ax1, ay0, ay1, i) = segs[a_idx];
            let (pa, pb) = (P { x: v[i][0], y: v[i][1] }, P { x: v[i + 1][0], y: v[i + 1][1] });
            for &(bx0, _, by0, by1, j) in &segs[a_idx + 1..] {
                if bx0 > ax1 {
                    break;
                }
                if by0 > ay1 || by1 < ay0 {
                    continue;
                }
                let diff = i.abs_diff(j);
                if diff <= 1 || diff == n - 1 {
                    continue;
                }
                if seg_cross(pa, pb, P { x: v[j][0], y: v[j][1] }, P { x: v[j + 1][0], y: v[j + 1][1] }).is_some() {
                    return true;
                }
            }
        }
        false
    };
    let to_ls = |v: &[[f64; 2]]| LineString::new(v.iter().map(|q| P { x: q[0], y: q[1] }).collect());
    for p in &m.0 {
        let p = geo::Orient::orient(p, geo::orient::Direction::Default);
        let Some(e) = ring(p.exterior()) else { continue };
        let hs: Vec<Vec<[f64; 2]>> = p.interiors().iter().filter_map(ring).collect();
        if !self_crosses(&e) && hs.iter().all(|h| !self_crosses(h)) {
            out.push(e);
            out.extend(hs);
            continue;
        }
        let rp = geo::Orient::orient(&Polygon::new(to_ls(&e), hs.iter().map(|h| to_ls(h)).collect()), geo::orient::Direction::Default);
        let fixed = clean(geo::BooleanOps::union(&mp(rp), &empty()));
        if fixed.0.is_empty() {
            out.push(e);
            out.extend(hs);
            continue;
        }
        for fp in &fixed.0 {
            let fp = geo::Orient::orient(fp, geo::orient::Direction::Default);
            let Some(fe) = ring(fp.exterior()) else { continue };
            out.push(fe);
            out.extend(fp.interiors().iter().filter_map(ring));
        }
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

#[derive(Default)]
pub struct GridHasher(u64);

impl std::hash::Hasher for GridHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x517cc1b727220a95);
        }
    }
    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

pub type GridMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<GridHasher>>;

pub struct SegIndex {
    pub segs: Vec<(P, P, usize)>,
    grid: GridMap<(i64, i64), Vec<usize>>,
    cell: f64,
    inv_cell: f64,
}

impl Default for SegIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl SegIndex {
    pub fn new() -> Self {
        let cell = gd().index_cell;
        SegIndex { segs: vec![], grid: GridMap::default(), cell, inv_cell: 1.0 / cell }
    }
    #[inline]
    fn key(&self, p: P) -> (i64, i64) {
        ((p.x * self.inv_cell).floor() as i64, (p.y * self.inv_cell).floor() as i64)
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
    #[inline]
    pub fn for_each_near(&self, p: P, r: f64, mut f: impl FnMut(P, P, usize)) {
        let (k0, k1) = (self.key(P { x: p.x - r, y: p.y - r }), self.key(P { x: p.x + r, y: p.y + r }));
        for gx in k0.0..=k1.0 {
            for gy in k0.1..=k1.1 {
                if let Some(s) = self.grid.get(&(gx, gy)) {
                    for &i in s {
                        let (a, b, t) = self.segs[i];
                        f(a, b, t);
                    }
                }
            }
        }
    }
    pub fn tags_near(&self, p: P, r: f64) -> Vec<usize> {
        let mut t = vec![];
        self.for_each_near(p, r, |a, b, tag| {
            if seg_dist(p, a, b) <= r {
                t.push(tag);
            }
        });
        t.sort_unstable();
        t.dedup();
        t
    }
    pub fn near(&self, p: P, r: f64) -> Option<(P, f64, usize)> {
        let mut best: Option<(P, f64, usize)> = None;
        let mut best_d = r;
        self.for_each_near(p, r, |a, b, t| {
            if p.x < a.x.min(b.x) - best_d || p.x > a.x.max(b.x) + best_d || p.y < a.y.min(b.y) - best_d || p.y > a.y.max(b.y) + best_d {
                return;
            }
            let (q, _) = seg_closest(p, a, b);
            let d = dist(p, q);
            if d <= best_d && best.is_none_or(|(_, bd, bt)| d.total_cmp(&bd).then(t.cmp(&bt)).is_lt()) {
                best = Some((q, d, t));
                best_d = d;
            }
        });
        best
    }
    pub fn ray(&self, p: P, dir: P, max: f64) -> Option<(f64, usize)> {
        let eps = gd().eps_len;
        if max <= eps {
            return None;
        }
        let q = add(p, mul(dir, max));
        let (dx, dy) = (q.x - p.x, q.y - p.y);
        let (mut gx, mut gy) = self.key(p);
        let (ex, ey) = self.key(q);
        let step_x: i64 = if dx > 0.0 { 1 } else if dx < 0.0 { -1 } else { 0 };
        let step_y: i64 = if dy > 0.0 { 1 } else if dy < 0.0 { -1 } else { 0 };
        let mut t_max_x = if step_x > 0 {
            (((gx + 1) as f64 * self.cell) - p.x) / dx
        } else if step_x < 0 {
            ((gx as f64 * self.cell) - p.x) / dx
        } else {
            f64::INFINITY
        };
        let mut t_max_y = if step_y > 0 {
            (((gy + 1) as f64 * self.cell) - p.y) / dy
        } else if step_y < 0 {
            ((gy as f64 * self.cell) - p.y) / dy
        } else {
            f64::INFINITY
        };
        let t_delta_x = if step_x != 0 { (self.cell / dx).abs() } else { f64::INFINITY };
        let t_delta_y = if step_y != 0 { (self.cell / dy).abs() } else { f64::INFINITY };
        let mut best: Option<(f64, usize)> = None;
        let mut t_enter = 0.0f64;
        let max_steps = ((ex - gx).abs() + (ey - gy).abs()) as usize + 2;
        for _ in 0..max_steps {
            if best.is_some_and(|(bt, _)| t_enter * max > bt) {
                break;
            }
            if let Some(s) = self.grid.get(&(gx, gy)) {
                for &i in s {
                    let (a, b, t) = self.segs[i];
                    if let Some((u, _)) = seg_cross(p, q, a, b) {
                        let hit = u * max;
                        if hit > eps && best.is_none_or(|(bh, bt)| hit.total_cmp(&bh).then(t.cmp(&bt)).is_lt()) {
                            best = Some((hit, t));
                        }
                    }
                }
            }
            if gx == ex && gy == ey {
                break;
            }
            if t_max_x < t_max_y {
                t_enter = t_max_x;
                t_max_x += t_delta_x;
                gx += step_x;
            } else if t_max_y < t_max_x {
                t_enter = t_max_y;
                t_max_y += t_delta_y;
                gy += step_y;
            } else {
                for &(cx, cy) in &[(gx + step_x, gy), (gx, gy + step_y)] {
                    if let Some(s) = self.grid.get(&(cx, cy)) {
                        for &i in s {
                            let (a, b, t) = self.segs[i];
                            if let Some((u, _)) = seg_cross(p, q, a, b) {
                                let hit = u * max;
                                if hit > eps && best.is_none_or(|(bh, bt)| hit.total_cmp(&bh).then(t.cmp(&bt)).is_lt()) {
                                    best = Some((hit, t));
                                }
                            }
                        }
                    }
                }
                t_enter = t_max_x;
                t_max_x += t_delta_x;
                t_max_y += t_delta_y;
                gx += step_x;
                gy += step_y;
            }
        }
        best
    }
}

pub fn minus(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    if a.0.is_empty() {
        return empty();
    }
    if b.0.is_empty() {
        return a.clone();
    }
    let (Some(ra), Some(rb)) = (a.bounding_rect(), b.bounding_rect()) else { return clean(a.clone()) };
    if !ra.intersects(&rb) {
        return clean(a.clone());
    }
    let b_near: Vec<(geo::Rect, &Polygon)> = b.0.iter().filter_map(|p| p.bounding_rect().filter(|r| r.intersects(&ra)).map(|r| (r, p))).collect();
    if b_near.is_empty() {
        return clean(a.clone());
    }
    if a.0.len() == 1 {
        let b_mp = MultiPolygon(b_near.into_iter().map(|(_, p)| p.clone()).collect());
        return clean(a.difference(&b_mp));
    }
    let cut_one = |p: &Polygon| -> Vec<Polygon> {
        let Some(rp) = p.bounding_rect() else { return vec![] };
        let local_b: Vec<Polygon> = b_near.iter().filter(|(r, _)| r.intersects(&rp)).map(|(_, bp)| (*bp).clone()).collect();
        if local_b.is_empty() {
            vec![p.clone()]
        } else {
            MultiPolygon(vec![p.clone()]).difference(&MultiPolygon(local_b)).0
        }
    };
    let keep: Vec<Polygon> = if a.0.len() >= 16 {
        a.0.par_iter().flat_map_iter(cut_one).collect()
    } else {
        a.0.iter().flat_map(cut_one).collect()
    };
    clean(MultiPolygon(keep))
}

pub fn inter(a: &MultiPolygon, b: &MultiPolygon) -> MultiPolygon {
    if a.0.is_empty() || b.0.is_empty() {
        return empty();
    }
    let (Some(ra), Some(rb)) = (a.bounding_rect(), b.bounding_rect()) else { return empty() };
    if !ra.intersects(&rb) {
        return empty();
    }
    let a_near: Vec<(geo::Rect, &Polygon)> = a.0.iter().filter_map(|p| p.bounding_rect().filter(|r| r.intersects(&rb)).map(|r| (r, p))).collect();
    if a_near.is_empty() {
        return empty();
    }
    let b_near: Vec<(geo::Rect, &Polygon)> = b.0.iter().filter_map(|p| p.bounding_rect().filter(|r| r.intersects(&ra)).map(|r| (r, p))).collect();
    if b_near.is_empty() {
        return empty();
    }
    if a_near.len() == 1 || b_near.len() == 1 {
        let am = MultiPolygon(a_near.into_iter().map(|(_, p)| p.clone()).collect());
        let bm = MultiPolygon(b_near.into_iter().map(|(_, p)| p.clone()).collect());
        return clean(am.intersection(&bm));
    }
    let (small, big) = if a_near.len() <= b_near.len() { (a_near, b_near) } else { (b_near, a_near) };
    let cut_one = |&(rp, p): &(geo::Rect, &Polygon)| -> Vec<Polygon> {
        let local_big: Vec<Polygon> = big.iter().filter(|(r, _)| r.intersects(&rp)).map(|(_, bp)| (*bp).clone()).collect();
        if local_big.is_empty() {
            vec![]
        } else {
            MultiPolygon(vec![p.clone()]).intersection(&MultiPolygon(local_big)).0
        }
    };
    let out: Vec<Polygon> = if small.len() >= 16 {
        small.par_iter().flat_map_iter(cut_one).collect()
    } else {
        small.iter().flat_map(cut_one).collect()
    };
    clean(MultiPolygon(out))
}

pub fn grid_region(nx: usize, ny: usize, x0: f64, y0: f64, cell: f64, inside: impl Fn(usize, usize) -> bool) -> MultiPolygon {
    if nx == 0 || ny == 0 {
        return empty();
    }
    let mut grid = vec![false; nx * ny];
    let mut any = false;
    for j in 0..ny {
        let row = j * nx;
        for i in 0..nx {
            if inside(i, j) {
                grid[row + i] = true;
                any = true;
            }
        }
    }
    if !any {
        return empty();
    }
    let stride = nx + 1;
    let mut out = vec![0u8; stride * (ny + 1)];
    for j in 0..ny {
        let row = j * nx;
        for i in 0..nx {
            if !grid[row + i] {
                continue;
            }
            if j == 0 || !grid[row - nx + i] {
                out[j * stride + i] |= 1 << 0;
            }
            if i + 1 == nx || !grid[row + i + 1] {
                out[j * stride + (i + 1)] |= 1 << 1;
            }
            if j + 1 == ny || !grid[row + nx + i] {
                out[(j + 1) * stride + (i + 1)] |= 1 << 2;
            }
            if i == 0 || !grid[row + i - 1] {
                out[(j + 1) * stride + i] |= 1 << 3;
            }
        }
    }
    const DX: [isize; 4] = [1, 0, -1, 0];
    const DY: [isize; 4] = [0, 1, 0, -1];
    let mut exteriors: Vec<(i64, [usize; 4], LineString, Vec<LineString>)> = vec![];
    let mut holes: Vec<(P, [usize; 4], LineString)> = vec![];
    for sy in 0..=ny {
        for sx in 0..=nx {
            for sd in 0..4usize {
                let sv = sy * stride + sx;
                if out[sv] & (1 << sd) == 0 {
                    continue;
                }
                let mut vx = sx;
                let mut vy = sy;
                let mut d = sd;
                let mut verts: Vec<(usize, usize)> = vec![];
                let first_edge = (sx, sy, sd);
                loop {
                    let vi = vy * stride + vx;
                    out[vi] &= !(1 << d);
                    vx = (vx as isize + DX[d]) as usize;
                    vy = (vy as isize + DY[d]) as usize;
                    if vx == sx && vy == sy && out[sv] & (1 << sd) == 0 {
                        let mask = out[sv];
                        if mask == 0 {
                            if sd != d {
                                verts.push((vx, vy));
                            }
                            break;
                        }
                        let left = (d + 1) & 3;
                        if left == sd {
                            if sd != d {
                                verts.push((vx, vy));
                            }
                            break;
                        }
                    }
                    let mask = out[vy * stride + vx];
                    let next_d = if mask.count_ones() > 1 && mask & (1 << ((d + 1) & 3)) != 0 {
                        (d + 1) & 3
                    } else if mask & (1 << d) != 0 {
                        d
                    } else {
                        mask.trailing_zeros() as usize
                    };
                    if next_d != d {
                        verts.push((vx, vy));
                    }
                    d = next_d;
                    if vx == sx && vy == sy && d == sd {
                        break;
                    }
                }
                if verts.len() < 3 {
                    continue;
                }
                let mut area2: i64 = 0;
                let mut bb = [usize::MAX, usize::MAX, 0usize, 0usize];
                for k in 0..verts.len() {
                    let (ax, ay) = verts[k];
                    let (bx, by) = verts[(k + 1) % verts.len()];
                    area2 += ax as i64 * by as i64 - bx as i64 * ay as i64;
                    bb[0] = bb[0].min(ax);
                    bb[1] = bb[1].min(ay);
                    bb[2] = bb[2].max(ax);
                    bb[3] = bb[3].max(ay);
                }
                let mut coords: Vec<Coord> = Vec::with_capacity(verts.len() + 1);
                for &(ix, iy) in &verts {
                    coords.push(P { x: x0 + ix as f64 * cell, y: y0 + iy as f64 * cell });
                }
                coords.push(coords[0]);
                let ls = LineString::new(coords);
                if area2 > 0 {
                    exteriors.push((area2, bb, ls, vec![]));
                } else if area2 < 0 {
                    let (ex, ey, ed) = first_edge;
                    let (cx, cy) = match ed {
                        0 => (ex as f64 + 0.5, ey as f64 - 0.5),
                        1 => (ex as f64 + 0.5, ey as f64 + 0.5),
                        2 => (ex as f64 - 0.5, ey as f64 + 0.5),
                        _ => (ex as f64 - 0.5, ey as f64 - 0.5),
                    };
                    holes.push((P { x: x0 + cx * cell, y: y0 + cy * cell }, bb, ls));
                }
            }
        }
    }
    if !holes.is_empty() {
        let mut order: Vec<usize> = (0..exteriors.len()).collect();
        order.sort_by_key(|&i| exteriors[i].0);
        let ext_polys: Vec<Polygon> = exteriors.iter().map(|e| Polygon::new(e.2.clone(), vec![])).collect();
        for (probe, hbb, hls) in holes {
            for &ei in &order {
                let ebb = exteriors[ei].1;
                if hbb[0] >= ebb[0] && hbb[1] >= ebb[1] && hbb[2] <= ebb[2] && hbb[3] <= ebb[3] && ext_polys[ei].contains(&probe) {
                    exteriors[ei].3.push(hls);
                    break;
                }
            }
        }
    }
    MultiPolygon(exteriors.into_iter().map(|(_, _, ext, hs)| Polygon::new(ext, hs)).collect())
}

pub struct PolyBoxes<'a> {
    items: Vec<(geo::Rect, &'a Polygon)>,
}

impl<'a> PolyBoxes<'a> {
    pub fn of(m: &'a MultiPolygon) -> Self {
        Self::from_iter(m.0.iter())
    }

    pub fn from_iter(polys: impl IntoIterator<Item = &'a Polygon>) -> Self {
        PolyBoxes { items: polys.into_iter().filter_map(|p| p.bounding_rect().map(|r| (r, p))).collect() }
    }

    pub fn near(&self, target: &MultiPolygon) -> MultiPolygon {
        let Some(r) = target.bounding_rect() else { return empty() };
        MultiPolygon(self.items.iter().filter(|(b, _)| b.intersects(&r)).map(|(_, p)| (*p).clone()).collect())
    }

    pub fn subtract_from(&self, mut target: MultiPolygon) -> MultiPolygon {
        let Some(mut r) = target.bounding_rect() else { return target };
        for &(b, p) in &self.items {
            if !b.intersects(&r) {
                continue;
            }
            target = minus(&target, &mp((*p).clone()));
            match target.bounding_rect() {
                Some(nr) => r = nr,
                None => return target,
            }
        }
        target
    }

    pub fn contains_pt(&self, p: P) -> bool {
        let pt = geo::Point(p);
        self.items
            .iter()
            .any(|(b, poly)| p.x >= b.min().x && p.x <= b.max().x && p.y >= b.min().y && p.y <= b.max().y && poly.contains(&pt))
    }
}

pub fn parts_near(m: &MultiPolygon, near: &MultiPolygon) -> MultiPolygon {
    let Some(r) = near.bounding_rect() else { return empty() };
    MultiPolygon(m.0.iter().filter(|p| p.bounding_rect().is_some_and(|b| b.intersects(&r))).cloned().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_bands_do_not_extend_back_to_the_center_of_a_turn() {
        crate::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let line = [P { x: -10.0, y: 0.0 }, P { x: 0.0, y: 0.0 }, P { x: 0.0, y: 10.0 }];
        for band in [strip(&line, -3.0, 4.0), strip(&line, 4.0, -3.0)] {
            assert!(!band.contains(&P { x: 0.5, y: -0.5 }));
            assert!(!band.contains(&P { x: -0.5, y: 0.5 }));
        }
        assert!(strip(&line, -3.0, 4.0).contains(&P { x: 1.75, y: -1.75 }));
    }

    #[test]
    fn parking_footprints_separate_adjacent_bays_and_detect_crossed_cars() {
        crate::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let car = |x, y, dir| Footprint::new([x,y], dir, 4.5, 1.8);
        let forward = [0.0,1.0];
        let a = car(0.0,0.0,forward);
        assert!(!a.overlaps(car(2.4,0.0,forward), 0.15));
        assert!(a.overlaps(car(2.4,0.0,[1.0,0.0]), 0.15));
        assert!(a.overlaps(car(0.0,4.55,forward), 0.15));
        assert!(!a.overlaps(car(0.0,5.1,forward), 0.15));
    }

    fn grid_region_ref(nx: usize, ny: usize, x0: f64, y0: f64, cell: f64, inside: impl Fn(usize, usize) -> bool) -> MultiPolygon {
        let mut rects = vec![];
        for j in 0..ny {
            for i in 0..nx {
                if inside(i, j) {
                    rects.push(rect_poly(x0 + i as f64 * cell, y0 + j as f64 * cell, x0 + (i + 1) as f64 * cell, y0 + (j + 1) as f64 * cell));
                }
            }
        }
        union_polys(&rects)
    }

    fn assert_same_region(nx: usize, ny: usize, mask: &[bool]) {
        let got = grid_region(nx, ny, -10.0, 5.0, 0.5, |i, j| mask[j * nx + i]);
        let want = grid_region_ref(nx, ny, -10.0, 5.0, 0.5, |i, j| mask[j * nx + i]);
        let xor_area = got.xor(&want).unsigned_area();
        assert!(xor_area < 1e-9, "mismatch xor area {xor_area}: got {} polys, want {} polys", got.0.len(), want.0.len());
    }

    #[test]
    fn grid_region_matches_union_on_holes_islands_and_saddles() {
        let mut m = vec![false; 7 * 7];
        for j in 0..7 {
            for i in 0..7 {
                if i == 0 || i == 6 || j == 0 || j == 6 || (i == 3 && j == 3) {
                    m[j * 7 + i] = true;
                }
            }
        }
        assert_same_region(7, 7, &m);
        assert_same_region(2, 2, &[true, false, false, true]);
        let mut h = vec![true; 6 * 6];
        h[2 * 6 + 2] = false;
        h[3 * 6 + 3] = false;
        assert_same_region(6, 6, &h);
        let mut state: u64 = 0x9e3779b97f4a7c15;
        let mut rnd = vec![false; 24 * 24];
        for v in &mut rnd {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            *v = (state >> 32) % 100 < 52;
        }
        assert_same_region(24, 24, &rnd);
    }

    #[test]
    fn seg_index_near_and_ray_match_brute_force() {
        crate::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut idx = SegIndex { segs: vec![], grid: GridMap::default(), cell: 5.0, inv_cell: 0.2 };
        idx.add(P { x: 2.0, y: -3.0 }, P { x: 2.0, y: 8.0 }, 1);
        idx.add(P { x: -4.0, y: 5.0 }, P { x: 12.0, y: 5.0 }, 2);
        idx.add(P { x: 10.0, y: 0.0 }, P { x: 15.0, y: 15.0 }, 3);
        let hit = idx.ray(P { x: -1.0, y: 1.0 }, P { x: 1.0, y: 0.0 }, 20.0);
        assert_eq!(hit.map(|(t, tag)| (t.round() as i64, tag)), Some((3, 1)));
        let hit2 = idx.ray(P { x: 0.0, y: 0.0 }, norm(P { x: 1.0, y: 1.0 }), 25.0);
        assert_eq!(hit2.map(|(_, tag)| tag), Some(1));
        let near = idx.near(P { x: 2.5, y: 2.0 }, 2.0);
        assert_eq!(near.map(|(_, _, tag)| tag), Some(1));
    }

    #[test]
    fn rings_of_removes_quantization_spikes_and_hairline_crossings() {
        crate::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let p = poly(vec![
            P { x: 0.0, y: 0.0 },
            P { x: 10.0, y: 0.0 },
            P { x: 10.0, y: -0.3 },
            P { x: 10.004, y: 0.0 },
            P { x: 10.0, y: 10.0 },
            P { x: 0.0, y: 10.0 },
            P { x: 0.0, y: 0.0 },
        ]);
        let rs = rings_of(&mp(p));
        assert_eq!(rs.len(), 1);
        let r = &rs[0];
        let n = r.len() - 1;
        for i in 0..n {
            let (a, b) = (P { x: r[i][0], y: r[i][1] }, P { x: r[i + 1][0], y: r[i + 1][1] });
            for j in i + 2..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                assert!(seg_cross(a, b, P { x: r[j][0], y: r[j][1] }, P { x: r[j + 1][0], y: r[j + 1][1] }).is_none(), "ring still self-crosses");
            }
        }
        let ext = LineString::new(vec![P { x: 0.0, y: 0.0 }, P { x: 20.0, y: 0.0 }, P { x: 20.0, y: 20.0 }, P { x: 0.0, y: 20.0 }, P { x: 0.0, y: 0.0 }]);
        let hole = LineString::new(vec![
            P { x: 5.0, y: 5.0 },
            P { x: 5.0, y: 15.0 },
            P { x: 15.0, y: 15.0 },
            P { x: 15.0, y: 5.0 },
            P { x: 15.004, y: 5.0 },
            P { x: 15.0, y: 4.7 },
            P { x: 15.0, y: 5.0 },
            P { x: 5.0, y: 5.0 },
        ]);
        let hrs = rings_of(&mp(Polygon::new(ext, vec![hole])));
        assert_eq!(hrs.len(), 2, "expected exterior + hole preserved");
        let hole_area: f64 = hrs[1].windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum::<f64>() / 2.0;
        assert!(hole_area < -90.0, "expected clockwise hole with ~100 m² area, got {hole_area:.2}");
    }

    #[test]
    fn boolean_ops_match_naive_on_disjoint_and_overlapping_clusters() {
        crate::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut items = vec![];
        for k in 0..24 {
            let x = (k % 6) as f64 * 10.0;
            let y = (k / 6) as f64 * 10.0;
            items.push(mp(rect_poly(x, y, x + 4.0, y + 4.0)));
            if k % 3 == 0 {
                items.push(mp(rect_poly(x + 2.0, y + 2.0, x + 6.0, y + 6.0)));
            }
        }
        let got_u = union_all(&items);
        let naive_u = items.iter().fold(empty(), |acc, m| acc.union(m));
        assert!(got_u.xor(&naive_u).unsigned_area() < 1e-9, "union_all mismatch");

        let cutters: Vec<MultiPolygon> = (0..20).map(|k| mp(rect_poly((k % 5) as f64 * 11.0 + 1.0, (k / 5) as f64 * 11.0 + 1.0, (k % 5) as f64 * 11.0 + 5.0, (k / 5) as f64 * 11.0 + 5.0))).collect();
        let cut_mp = union_all(&cutters);
        let got_m = minus(&got_u, &cut_mp);
        let naive_m = clean(got_u.difference(&cut_mp));
        assert!(got_m.xor(&naive_m).unsigned_area() < 1e-9, "minus mismatch");

        let got_i = inter(&got_u, &cut_mp);
        let naive_i = clean(got_u.intersection(&cut_mp));
        assert!(got_i.xor(&naive_i).unsigned_area() < 1e-9, "inter mismatch");
    }

    #[test]
    fn drop_small_removes_small_parts_and_fills_small_holes() {
        crate::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let ring = |x0: f64, y0: f64, x1: f64, y1: f64| rect_poly(x0, y0, x1, y1).exterior().clone();
        let big = Polygon::new(ring(0.0, 0.0, 10.0, 10.0), vec![ring(1.0, 1.0, 2.0, 1.5), ring(4.0, 4.0, 7.0, 7.0)]);
        let small = rect_poly(20.0, 0.0, 21.0, 1.0);
        let edge = rect_poly(30.0, 0.0, 32.0, 1.0);
        let out = drop_small(MultiPolygon(vec![big, small, edge]), 2.0);
        assert_eq!(out.0.len(), 2);
        assert_eq!(out.0[0].interiors().len(), 1);
        assert!((out.0[0].unsigned_area() - 91.0).abs() < 1e-9);
        assert!((out.0[1].unsigned_area() - 2.0).abs() < 1e-9);
    }
}
