//! Walls as the facade fill sees them: each building's bodies (its own rings, or its mapped parts
//! when it has them), each ring cut into runs (edges turning less than `run_turn` at each corner:
//! a curved wall is one run), which way is out of each, and the neighbours a wall might stand
//! against or face.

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

/// a ring without its closing repeat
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

/// even-odd point in rings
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

/// the nearest point on segment a-c to p, and how far along (0-1)
pub fn closest(p: Pt, a: Pt, c: Pt) -> (Pt, f64) {
    let d = sub(c, a);
    let l2 = dot(d, d);
    let u = if l2 > 0.0 { (dot(sub(p, a), d) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (add(a, mul(d, u)), u)
}

/// where segments p-q and a-c cross, as shares along each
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

/// one volume whose walls get openings: a building's own rings, or one of its parts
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
    /// stands on the ground (its walls hold the building's doors and its floor is the ground floor)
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

/// a facade: edges of one ring from one corner to the next
pub struct Run<'a> {
    pub ring: usize,
    pub r: &'a [Pt],
    pub edges: Vec<usize>,
    /// +1: out is to the right of the edges' direction; -1: to the left
    pub out_sign: f64,
}

impl Run<'_> {
    /// an edge's start, unit direction and length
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
    /// the point a distance along the run: the point, the edge's direction, out, the edge (index in
    /// the ring) and the distance along that edge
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
    /// the distance of a point from the run's edges, and the distance along the run of its foot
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
    /// the run's direction overall (first point to last), as a unit vector
    pub fn dir(&self) -> Pt {
        let a = self.edge(self.edges[0]).0;
        let (z, ax, l) = self.edge(*self.edges.last().expect("a run has an edge"));
        let d = sub(add(z, mul(ax, l)), a);
        let l = len(d);
        if l > 0.0 { mul(d, 1.0 / l) } else { ax }
    }
}

/// classify each ring of `rings` as an interior hole (using its interior point, never a boundary
/// vertex that can touch an adjacent exterior ring in multi-part buildings, against strictly larger rings)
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

/// the runs of every ring of a body
pub fn runs<'a>(body: &Body<'a>, run_turn: f64) -> Vec<Run<'a>> {
    let holes = ring_is_hole(body.rings);
    let mut out = vec![];
    for (ri, ring) in body.rings.iter().enumerate() {
        let r = open(ring);
        let n = r.len();
        if n < 3 {
            continue;
        }
        // out is away from the floor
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

/// every volume on the map another wall can stand against or face
pub struct Index {
    vols: Vec<Vol>,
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
        for (i, b) in bs.iter().enumerate() {
            for body in bodies(b) {
                vols.push(Vol { building: i, part: body.part, rings: body.rings.to_vec(), base: body.base, top: body.eave, bbox: bbox(body.rings) });
            }
        }
        Index { vols }
    }

    fn others<'a>(&'a self, building: usize, part: Option<usize>, lo: f64, hi: f64) -> impl Iterator<Item = &'a Vol> {
        self.vols.iter().filter(move |v| !(v.building == building && (part.is_none() || v.part == part)) && v.base < hi && v.top > lo)
    }

    /// another volume stands at p, between heights lo and hi
    pub fn against(&self, building: usize, part: Option<usize>, p: Pt, lo: f64, hi: f64) -> bool {
        self.others(building, part, lo, hi).any(|v| p[0] >= v.bbox[0] && p[0] <= v.bbox[2] && p[1] >= v.bbox[1] && p[1] <= v.bbox[3] && inside(&v.rings, p))
    }

    fn hit_vols<'a>(vols: impl Iterator<Item = &'a Vol>, p: Pt, q: Pt) -> Option<f64> {
        let b = [p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])];
        let l = len(sub(q, p));
        vols.filter(|v| v.bbox[0] <= b[2] && v.bbox[2] >= b[0] && v.bbox[1] <= b[3] && v.bbox[3] >= b[1])
            .flat_map(|v| {
                v.rings.iter().flat_map(|r| {
                    let r = open(r);
                    (0..r.len()).filter_map(move |i| crossing(p, q, r[i], r[(i + 1) % r.len()]).map(|(t, _)| t * l))
                })
            })
            .reduce(f64::min)
    }

    /// how far along the line from p to q any volume's wall (including concave wings of the same
    /// building) first crosses it, between heights lo and hi
    pub fn hit_any(&self, p: Pt, q: Pt, lo: f64, hi: f64) -> Option<f64> {
        Self::hit_vols(self.vols.iter().filter(|v| v.base < hi && v.top > lo), p, q)
    }

    /// how far along the line from p to q another volume's wall first crosses it, between heights
    /// lo and hi, among the buildings `keep` accepts
    #[allow(clippy::too_many_arguments)]
    pub fn hit(&self, building: usize, part: Option<usize>, p: Pt, q: Pt, lo: f64, hi: f64, keep: &dyn Fn(usize) -> bool) -> Option<f64> {
        Self::hit_vols(self.others(building, part, lo, hi).filter(|v| keep(v.building)), p, q)
    }
}

/// how far along the line from p to q it first crosses a ring edge `keep` accepts
pub fn ray(rings: &[Vec<Pt>], p: Pt, q: Pt, keep: &dyn Fn(Pt, Pt) -> bool) -> Option<f64> {
    let l = len(sub(q, p));
    rings
        .iter()
        .flat_map(|r| {
            let r = open(r);
            (0..r.len()).map(move |i| (r[i], r[(i + 1) % r.len()]))
        })
        .filter(|(a, c)| keep(*a, *c))
        .filter_map(|(a, c)| crossing(p, q, a, c).map(|(t, _)| t * l))
        .fold(None, |m: Option<f64>, d| Some(m.map_or(d, |m| m.min(d))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_is_hole_ignores_shared_vertex_and_detects_courtyard() {
        // two exterior squares sharing vertex (10, 0) as r[0] of the second ring
        let a = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]];
        let b = vec![[10.0, 0.0], [16.0, 0.0], [16.0, 6.0], [10.0, 6.0], [10.0, 0.0]];
        let courtyard = vec![[2.0, 2.0], [8.0, 2.0], [8.0, 8.0], [2.0, 8.0], [2.0, 2.0]];
        assert_eq!(ring_is_hole(&[a, b, courtyard]), vec![false, false, true]);
    }
}
