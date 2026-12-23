use map::schema::{Building, Pt};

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

pub fn open(r: &[Pt]) -> &[Pt] {
    if r.len() > 1 && r.first() == r.last() {
        &r[..r.len() - 1]
    } else {
        r
    }
}

pub fn signed_area(r: &[Pt]) -> f64 {
    let n = r.len();
    (0..n).map(|i| cross(r[i], r[(i + 1) % n])).sum::<f64>() / 2.0
}

pub fn perimeter(r: &[Pt]) -> f64 {
    let n = r.len();
    (0..n).map(|i| len(sub(r[(i + 1) % n], r[i]))).sum()
}

pub fn inside(rings: &[Vec<Pt>], p: Pt) -> bool {
    let mut c = false;
    for ring in rings {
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

pub fn closest(p: Pt, a: Pt, c: Pt) -> (Pt, f64) {
    let d = sub(c, a);
    let l2 = dot(d, d);
    let u = if l2 > 0.0 { (dot(sub(p, a), d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (add(a, mul(d, u)), u)
}

pub(super) fn crossing(p: Pt, q: Pt, a: Pt, c: Pt) -> Option<(f64, f64)> {
    let (r, s) = (sub(q, p), sub(c, a));
    let den = cross(r, s);
    if den == 0.0 {
        return None;
    }
    let t = cross(sub(a, p), s) / den;
    let u = cross(sub(a, p), r) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}

pub fn bbox(rings: &[Vec<Pt>]) -> [f64; 4] {
    let pts = rings.iter().flatten();
    pts.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

pub struct Body<'a> {
    pub part: Option<usize>,
    pub rings: &'a [Vec<Pt>],
    pub base: f64,
    pub eave: f64,
    pub ridge: f64,
    pub levels: f64,
    pub roof: &'a str,
    pub roof_dir: Pt,
    pub material: &'a str,
    pub grounded: bool,
}

pub fn bodies(b: &Building) -> Vec<Body<'_>> {
    if b.parts.is_empty() {
        return vec![Body { part: None, rings: &b.rings, base: b.base, eave: b.eave, ridge: b.ridge, levels: b.levels, roof: &b.roof, roof_dir: b.roof_dir, material: &b.wall_material, grounded: true }];
    }
    b.parts
        .iter()
        .enumerate()
        .map(|(k, p)| {
            let material = if p.wall_material.is_empty() || p.wall_material == "unknown" { &b.wall_material } else { &p.wall_material };
            Body { part: Some(k), rings: &p.rings, base: p.base, eave: p.eave, ridge: p.ridge, levels: p.levels, roof: &p.roof, roof_dir: p.roof_dir, material, grounded: p.base <= b.base }
        })
        .collect()
}

pub struct Run<'a> {
    pub ring: usize,
    pub r: &'a [Pt],
    pub edges: Vec<usize>,
    pub out_sign: f64,
}

impl Run<'_> {
    pub fn edge(&self, e: usize) -> (Pt, Pt, f64) {
        let n = self.r.len();
        let (a, c) = (self.r[e % n], self.r[(e + 1) % n]);
        let l = len(sub(c, a));
        (a, if l > 0.0 { mul(sub(c, a), 1.0 / l) } else { [0.0, 0.0] }, l)
    }
    pub fn len(&self) -> f64 {
        self.edges.iter().map(|&e| self.edge(e).2).sum()
    }
    pub fn out(&self, ax: Pt) -> Pt {
        [ax[1] * self.out_sign, -ax[0] * self.out_sign]
    }
    pub fn at(&self, along: f64) -> (Pt, Pt, Pt, usize, f64) {
        let n = self.r.len();
        let mut rest = along;
        for (k, &e) in self.edges.iter().enumerate() {
            let (a, ax, l) = self.edge(e);
            if rest <= l || k + 1 == self.edges.len() {
                return (add(a, mul(ax, rest)), ax, self.out(ax), e % n, rest);
            }
            rest -= l;
        }
        (self.r[0], [0.0, 0.0], [0.0, 0.0], 0, 0.0)
    }
    pub fn straight_span(&self, along: f64, tolerance: f64) -> (f64, f64) {
        let (origin, axis, _, edge, offset) = self.at(along);
        let i = self.edges.iter().position(|e| e % self.r.len() == edge).unwrap();
        let mut lo = along - offset;
        let mut hi = lo + self.edge(edge).2;
        let aligned = |p| cross(axis, sub(p, origin)).abs() <= tolerance;
        for &e in self.edges[..i].iter().rev() {
            let (a, dir, length) = self.edge(e);
            if dot(axis, dir) <= 0.0 || !aligned(a) {
                break;
            }
            lo -= length;
        }
        for &e in &self.edges[i + 1..] {
            let (a, dir, length) = self.edge(e);
            if dot(axis, dir) <= 0.0 || !aligned(add(a, mul(dir, length))) {
                break;
            }
            hi += length;
        }
        (lo, hi)
    }

    pub fn locate(&self, p: Pt) -> (f64, f64) {
        let mut best = (f64::INFINITY, 0.0);
        let mut before = 0.0;
        for &e in &self.edges {
            let (a, ax, l) = self.edge(e);
            let (q, u) = closest(p, a, add(a, mul(ax, l)));
            let d = len(sub(p, q));
            if d < best.0 {
                best = (d, before + u * l);
            }
            before += l;
        }
        best
    }
    pub fn dir(&self) -> Pt {
        let a = self.edge(self.edges[0]).0;
        let (z, ax, l) = self.edge(*self.edges.last().expect("a run has an edge"));
        let d = sub(add(z, mul(ax, l)), a);
        let l = len(d);
        if l > 0.0 { mul(d, 1.0 / l) } else { ax }
    }
}

pub fn ring_is_hole(rings: &[Vec<Pt>]) -> Vec<bool> {
    let areas: Vec<f64> = rings.iter().map(|r| signed_area(open(r)).abs()).collect();
    (0..rings.len())
        .map(|ri| {
            let r = open(&rings[ri]);
            if r.len() < 3 {
                return true;
            }
            let poly = geo::Polygon::new(geo::LineString(r.iter().map(|q| geo::Coord { x: q[0], y: q[1] }).collect()), vec![]);
            let Some(ip) = geo::InteriorPoint::interior_point(&poly) else { return false };
            let pt = [ip.x(), ip.y()];
            rings.iter().enumerate().any(|(j, o)| j != ri && areas[j] > areas[ri] && inside(std::slice::from_ref(o), pt))
        })
        .collect()
}

pub fn runs<'a>(body: &Body<'a>, run_turn: f64) -> Vec<Run<'a>> {
    let holes = ring_is_hole(body.rings);
    let mut out = vec![];
    for (ri, ring) in body.rings.iter().enumerate() {
        let r = open(ring);
        let n = r.len();
        if n < 3 {
            continue;
        }
        let hole = holes[ri];
        let out_sign = if (signed_area(r) > 0.0) != hole { 1.0 } else { -1.0 };
        let whole = Run { ring: ri, r, edges: vec![], out_sign };
        let turn = |i: usize| {
            let (u, v) = (whole.edge(i + n - 1).1, whole.edge(i).1);
            cross(u, v).atan2(dot(u, v)).abs().to_degrees()
        };
        let corners: Vec<usize> = (0..n).filter(|&i| turn(i) >= run_turn).collect();
        let starts = if corners.is_empty() { vec![0] } else { corners.clone() };
        for (k, &s0) in starts.iter().enumerate() {
            let s1 = if corners.is_empty() { s0 + n } else if k + 1 < starts.len() { starts[k + 1] } else { starts[0] + n };
            let edges: Vec<usize> = (s0..s1).filter(|&e| whole.edge(e).2 > 0.0).collect();
            if !edges.is_empty() {
                out.push(Run { ring: ri, r, edges, out_sign });
            }
        }
    }
    out
}

pub struct Index {
    vols: Vec<Vol>,
    cell: f64,
    x0: f64,
    y0: f64,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<usize>>,
}

struct Vol {
    building: usize,
    part: Option<usize>,
    rings: Vec<Vec<Pt>>,
    base: f64,
    top: f64,
    bbox: [f64; 4],
}

impl Index {
    pub fn new(bs: &[Building]) -> Index {
        let mut vols = vec![];
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (i, b) in bs.iter().enumerate() {
            for body in bodies(b) {
                let bb = bbox(body.rings);
                if bb[0] <= bb[2] && bb[1] <= bb[3] {
                    min_x = min_x.min(bb[0]);
                    min_y = min_y.min(bb[1]);
                    max_x = max_x.max(bb[2]);
                    max_y = max_y.max(bb[3]);
                }
                vols.push(Vol { building: i, part: body.part, rings: body.rings.to_vec(), base: body.base, top: body.eave, bbox: bb });
            }
        }
        let cell = 20.0;
        let (x0, y0, nx, ny) = if min_x.is_finite() {
            let nx = (((max_x - min_x) / cell).floor() as usize) + 1;
            let ny = (((max_y - min_y) / cell).floor() as usize) + 1;
            (min_x, min_y, nx.max(1), ny.max(1))
        } else {
            (0.0, 0.0, 0, 0)
        };
        let mut cells = vec![Vec::new(); nx * ny];
        for (vi, v) in vols.iter().enumerate() {
            if nx == 0 || v.bbox[0] > v.bbox[2] {
                continue;
            }
            let ix0 = (((v.bbox[0] - x0) / cell).floor().max(0.0) as usize).min(nx - 1);
            let ix1 = (((v.bbox[2] - x0) / cell).floor().max(0.0) as usize).min(nx - 1);
            let iy0 = (((v.bbox[1] - y0) / cell).floor().max(0.0) as usize).min(ny - 1);
            let iy1 = (((v.bbox[3] - y0) / cell).floor().max(0.0) as usize).min(ny - 1);
            for iy in iy0..=iy1 {
                for ix in ix0..=ix1 {
                    cells[iy * nx + ix].push(vi);
                }
            }
        }
        Index { vols, cell, x0, y0, nx, ny, cells }
    }

    #[inline]
    fn is_other(v: &Vol, building: usize, part: Option<usize>, lo: f64, hi: f64) -> bool {
        !(v.building == building && (part.is_none() || v.part == part)) && v.base < hi && v.top > lo
    }

    #[inline]
    fn cell_range(&self, bb: [f64; 4]) -> Option<(usize, usize, usize, usize)> {
        if self.nx == 0 || self.ny == 0 {
            return None;
        }
        let ix0 = ((bb[0] - self.x0) / self.cell).floor() as isize;
        let ix1 = ((bb[2] - self.x0) / self.cell).floor() as isize;
        let iy0 = ((bb[1] - self.y0) / self.cell).floor() as isize;
        let iy1 = ((bb[3] - self.y0) / self.cell).floor() as isize;
        if ix1 < 0 || iy1 < 0 || ix0 >= self.nx as isize || iy0 >= self.ny as isize {
            return None;
        }
        Some((
            ix0.max(0) as usize,
            ix1.min(self.nx as isize - 1) as usize,
            iy0.max(0) as usize,
            iy1.min(self.ny as isize - 1) as usize,
        ))
    }

    pub fn against(&self, building: usize, part: Option<usize>, p: Pt, lo: f64, hi: f64) -> bool {
        let Some((ix, _, iy, _)) = self.cell_range([p[0], p[1], p[0], p[1]]) else {
            return false;
        };
        for &vi in &self.cells[iy * self.nx + ix] {
            let v = &self.vols[vi];
            if Self::is_other(v, building, part, lo, hi)
                && p[0] >= v.bbox[0]
                && p[0] <= v.bbox[2]
                && p[1] >= v.bbox[1]
                && p[1] <= v.bbox[3]
                && inside(&v.rings, p)
            {
                return true;
            }
        }
        false
    }

    fn hit_in(&self, p: Pt, q: Pt, mut allow: impl FnMut(&Vol) -> bool) -> Option<f64> {
        let b = [p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])];
        let (ix0, ix1, iy0, iy1) = self.cell_range(b)?;
        let l = len(sub(q, p));
        let mut best = f64::INFINITY;
        for iy in iy0..=iy1 {
            for ix in ix0..=ix1 {
                for &vi in &self.cells[iy * self.nx + ix] {
                    let v = &self.vols[vi];
                    if v.bbox[0] > b[2] || v.bbox[2] < b[0] || v.bbox[1] > b[3] || v.bbox[3] < b[1] || !allow(v) {
                        continue;
                    }
                    for r in &v.rings {
                        let r = open(r);
                        let rn = r.len();
                        for i in 0..rn {
                            if let Some((t, _)) = crossing(p, q, r[i], r[(i + 1) % rn]) {
                                let d = t * l;
                                if d < best {
                                    best = d;
                                }
                            }
                        }
                    }
                }
            }
        }
        best.is_finite().then_some(best)
    }

    pub fn hit_any(&self, p: Pt, q: Pt, lo: f64, hi: f64) -> Option<f64> {
        self.hit_in(p, q, |v| v.base < hi && v.top > lo)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn hit(&self, building: usize, part: Option<usize>, p: Pt, q: Pt, lo: f64, hi: f64, keep: &dyn Fn(usize) -> bool) -> Option<f64> {
        self.hit_in(p, q, |v| Self::is_other(v, building, part, lo, hi) && keep(v.building))
    }
}

pub fn ray(rings: &[Vec<Pt>], p: Pt, q: Pt, keep: &dyn Fn(Pt, Pt) -> bool) -> Option<f64> {
    let l = len(sub(q, p));
    rings
        .iter()
        .flat_map(|r| {
            let r = open(r);
            (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))
        })
        .filter_map(|(a, c)| crossing(p, q, a, c).filter(|_| keep(a, c)).map(|(t, _)| t * l))
        .fold(None, |m: Option<f64>, d| Some(m.map_or(d, |m| m.min(d))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_follows_straight_wall_across_ring_seam_but_stops_at_bends() {
        let r = [[0.0, 0.0], [4.0, 0.0], [8.0, 1.0], [-8.0, 1.0], [-4.0, 0.0]];
        let run = Run { ring: 0, r: &r, edges: vec![3, 4, 5, 6], out_sign: 1.0 };
        let start = 4.0_f64.hypot(1.0);
        for door in [start + 1.0, start + 7.0] {
            let (lo, hi) = run.straight_span(door, 0.05);
            assert!((lo - start).abs() < 1e-8 && (hi - start - 8.0).abs() < 1e-8);
        }
    }

    #[test]
    fn ring_is_hole_ignores_shared_vertex_and_detects_courtyard() {
        let a = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]];
        let b = vec![[10.0, 0.0], [16.0, 0.0], [16.0, 6.0], [10.0, 6.0], [10.0, 0.0]];
        let courtyard = vec![[2.0, 2.0], [8.0, 2.0], [8.0, 8.0], [2.0, 8.0], [2.0, 2.0]];
        assert_eq!(ring_is_hole(&[a, b, courtyard]), vec![false, false, true]);
    }
}
