use crate::mvt::signed_area;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct Stitch {
    pub quantum: f64,
    pub seam_tolerance: f64,
}

pub struct Piece {
    pub tile: (u32, u32),
    pub parts: Vec<Vec<(f64, f64)>>,
}

type Q = (i64, i64);

pub struct Joined {
    pub pts: Vec<(f64, f64)>,
    pub cut_start: bool,
    pub cut_end: bool,
}

impl Stitch {
    fn step(&self) -> i64 {
        self.quantum.round() as i64
    }

    fn q1(&self, v: f64) -> i64 {
        let (n, step, tol) = ((v * self.quantum).round() as i64, self.step(), self.seam_tolerance.round() as i64);
        let r = n.rem_euclid(step);
        if r <= tol {
            n - r
        } else if step - r <= tol {
            n + step - r
        } else {
            n
        }
    }

    fn q(&self, p: (f64, f64)) -> Q {
        (self.q1(p.0), self.q1(p.1))
    }

    fn on_edge(&self, v: i64) -> bool {
        v.rem_euclid(self.step()) == 0
    }

    fn back(&self, p: Q) -> (f64, f64) {
        (p.0 as f64 / self.quantum, p.1 as f64 / self.quantum)
    }

    pub fn polygons(&self, pieces: &[Piece]) -> Vec<Vec<Vec<(f64, f64)>>> {
        let mut edges: Vec<(Q, Q)> = vec![];
        let single = pieces.len() == 1;
        for pc in pieces {
            let (x0, y0) = (pc.tile.0 as f64, pc.tile.1 as f64);
            for r in &pc.parts {
                let ring = if single { r.clone() } else { clip_ring(r, x0, y0) };
                let mut qs: Vec<Q> = ring.iter().map(|p| self.q(*p)).collect();
                qs.dedup();
                while qs.len() > 1 && qs.first() == qs.last() {
                    qs.pop();
                }
                if qs.len() < 3 {
                    continue;
                }
                edges.extend((0..qs.len()).map(|i| (qs[i], qs[(i + 1) % qs.len()])));
            }
        }
        let rings = self.trace(self.cancel_on_edges(edges));
        assemble(rings.into_iter().map(|r| r.into_iter().map(|p| self.back(p)).collect()).collect())
    }

    fn cancel_on_edges(&self, edges: Vec<(Q, Q)>) -> Vec<(Q, Q)> {
        let along = |a: Q, b: Q| -> Option<(usize, i64)> {
            if a.0 == b.0 && self.on_edge(a.0) {
                Some((0, a.0))
            } else if a.1 == b.1 && self.on_edge(a.1) {
                Some((1, a.1))
            } else {
                None
            }
        };
        let mut cuts: BTreeMap<(usize, i64), Vec<i64>> = BTreeMap::new();
        for (a, b) in &edges {
            if let Some((ax, v)) = along(*a, *b) {
                let (s, t) = if ax == 0 { (a.1, b.1) } else { (a.0, b.0) };
                cuts.entry((ax, v)).or_default().extend([s, t]);
            }
        }
        for v in cuts.values_mut() {
            v.sort_unstable();
            v.dedup();
        }
        let mut kept: Vec<(Q, Q)> = vec![];
        let mut open: HashMap<(Q, Q), usize> = HashMap::new();
        for (a, b) in edges {
            let Some((ax, v)) = along(a, b) else {
                kept.push((a, b));
                continue;
            };
            let (s, t) = if ax == 0 { (a.1, b.1) } else { (a.0, b.0) };
            let mut chain: Vec<i64> = cuts[&(ax, v)].iter().copied().filter(|c| *c > s.min(t) && *c < s.max(t)).collect();
            if s > t {
                chain.reverse();
            }
            chain.insert(0, s);
            chain.push(t);
            for w in chain.windows(2) {
                let pt = |c: i64| if ax == 0 { (v, c) } else { (c, v) };
                let (u, x) = (pt(w[0]), pt(w[1]));
                match open.get_mut(&(x, u)) {
                    Some(n) if *n > 0 => *n -= 1,
                    _ => *open.entry((u, x)).or_default() += 1,
                }
            }
        }
        let mut rest: Vec<((Q, Q), usize)> = open.into_iter().filter(|(_, n)| *n > 0).collect();
        rest.sort();
        for ((u, x), n) in rest {
            kept.extend(std::iter::repeat_n((u, x), n));
        }
        kept
    }

    fn trace(&self, edges: Vec<(Q, Q)>) -> Vec<Vec<Q>> {
        let mut out_of: BTreeMap<Q, Vec<Q>> = BTreeMap::new();
        for (a, b) in edges {
            if a != b {
                out_of.entry(a).or_default().push(b);
            }
        }
        let mut rings = vec![];
        loop {
            let Some((&start, nexts)) = out_of.iter_mut().find(|(_, v)| !v.is_empty()) else { break };
            let first = nexts.remove(0);
            let (mut prev, mut cur) = (start, first);
            let mut ring = vec![start];
            let closed = loop {
                if cur == start {
                    break true;
                }
                ring.push(cur);
                let Some(cands) = out_of.get_mut(&cur).filter(|v| !v.is_empty()) else { break false };
                let din = ((cur.0 - prev.0) as f64, (cur.1 - prev.1) as f64);
                let turn = |n: &Q| {
                    let d = ((n.0 - cur.0) as f64, (n.1 - cur.1) as f64);
                    if *n == prev {
                        return f64::NEG_INFINITY;
                    }
                    (din.0 * d.1 - din.1 * d.0).atan2(din.0 * d.0 + din.1 * d.1)
                };
                let i = (0..cands.len()).max_by(|a, b| turn(&cands[*a]).total_cmp(&turn(&cands[*b]))).expect("candidates");
                let n = cands.remove(i);
                prev = cur;
                cur = n;
            };
            if closed {
                let r = drop_straight(ring);
                if r.len() >= 3 {
                    rings.push(r);
                }
            }
        }
        rings
    }

    pub fn lines(&self, pieces: &[Piece]) -> Vec<Joined> {
        let mut segs: Vec<Vec<Q>> = vec![];
        for pc in pieces {
            let (x0, y0) = (pc.tile.0 as f64, pc.tile.1 as f64);
            for l in &pc.parts {
                for part in clip_line(l, x0, y0) {
                    let mut qs: Vec<Q> = part.iter().map(|p| self.q(*p)).collect();
                    qs.dedup();
                    if qs.len() >= 2 {
                        segs.push(qs);
                    }
                }
            }
        }
        let on = |p: &Q| self.on_edge(p.0) || self.on_edge(p.1);
        let mut used = vec![false; segs.len()];
        let mut out = vec![];
        for i in 0..segs.len() {
            if used[i] {
                continue;
            }
            used[i] = true;
            let mut line = segs[i].clone();
            loop {
                let end = *line.last().expect("two points");
                let Some(j) = (0..segs.len()).find(|j| !used[*j] && on(&end) && segs[*j][0] == end) else { break };
                used[j] = true;
                line.extend_from_slice(&segs[j][1..]);
            }
            loop {
                let start = line[0];
                let Some(j) = (0..segs.len()).find(|j| !used[*j] && on(&start) && *segs[*j].last().expect("two points") == start) else { break };
                used[j] = true;
                let mut l = segs[j].clone();
                l.extend_from_slice(&line[1..]);
                line = l;
            }
            let (cut_start, cut_end) = (on(&line[0]), on(line.last().expect("two points")));
            out.push(Joined { pts: line.into_iter().map(|p| self.back(p)).collect(), cut_start, cut_end });
        }
        out
    }
}

fn drop_straight(mut r: Vec<Q>) -> Vec<Q> {
    loop {
        let n = r.len();
        if n < 3 {
            return r;
        }
        let i = (0..n).find(|&i| {
            let (a, b, c) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
            let cross = (b.0 - a.0) as i128 * (c.1 - b.1) as i128 - (b.1 - a.1) as i128 * (c.0 - b.0) as i128;
            cross == 0
        });
        match i {
            Some(i) => {
                r.remove(i);
            }
            None => return r,
        }
    }
}

fn inside(p: (f64, f64), r: &[(f64, f64)]) -> bool {
    let mut c = false;
    for i in 0..r.len() {
        let (a, b) = (r[i], r[(i + 1) % r.len()]);
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) {
            c = !c;
        }
    }
    c
}

fn assemble(rings: Vec<Vec<(f64, f64)>>) -> Vec<Vec<Vec<(f64, f64)>>> {
    let (mut outers, holes): (Vec<Vec<(f64, f64)>>, Vec<Vec<(f64, f64)>>) = rings.into_iter().filter(|r| signed_area(r) != 0.0).partition(|r| signed_area(r) > 0.0);
    outers.sort_by(|a, b| signed_area(b).total_cmp(&signed_area(a)));
    let mut polys: Vec<Vec<Vec<(f64, f64)>>> = outers.into_iter().map(|o| vec![o]).collect();
    for h in holes {
        let at = (0..polys.len()).rev().find(|&i| {
            let o = &polys[i][0];
            h.iter().find(|p| !o.contains(p)).is_some_and(|p| inside(*p, o))
        });
        if let Some(i) = at {
            polys[i].push(h);
        }
    }
    polys
}

fn clip_ring(r: &[(f64, f64)], x0: f64, y0: f64) -> Vec<(f64, f64)> {
    let bounds: [(usize, f64, bool); 4] = [(0, x0, true), (0, x0 + 1.0, false), (1, y0, true), (1, y0 + 1.0, false)];
    let mut pts = r.to_vec();
    for (axis, v, keep_above) in bounds {
        if pts.is_empty() {
            break;
        }
        let c = |p: (f64, f64)| if axis == 0 { p.0 } else { p.1 };
        let ins = |p: (f64, f64)| if keep_above { c(p) >= v } else { c(p) <= v };
        let mut out = vec![];
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if ins(a) {
                out.push(a);
            }
            if ins(a) != ins(b) {
                out.push(cross_at(a, b, axis, v));
            }
        }
        pts = out;
    }
    pts
}

fn cross_at(a: (f64, f64), b: (f64, f64), axis: usize, v: f64) -> (f64, f64) {
    if axis == 0 {
        let t = (v - a.0) / (b.0 - a.0);
        (v, a.1 + t * (b.1 - a.1))
    } else {
        let t = (v - a.1) / (b.1 - a.1);
        (a.0 + t * (b.0 - a.0), v)
    }
}

fn clip_line(l: &[(f64, f64)], x0: f64, y0: f64) -> Vec<Vec<(f64, f64)>> {
    let (x1, y1) = (x0 + 1.0, y0 + 1.0);
    let mut parts: Vec<Vec<(f64, f64)>> = vec![];
    let mut cur: Vec<(f64, f64)> = vec![];
    for w in l.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        let mut ok = true;
        for (p, q) in [(-dx, a.0 - x0), (dx, x1 - a.0), (-dy, a.1 - y0), (dy, y1 - a.1)] {
            if p == 0.0 {
                if q < 0.0 {
                    ok = false;
                }
            } else {
                let t = q / p;
                if p < 0.0 {
                    t0 = t0.max(t);
                } else {
                    t1 = t1.min(t);
                }
            }
        }
        if !ok || t0 > t1 {
            if !cur.is_empty() {
                parts.push(std::mem::take(&mut cur));
            }
            continue;
        }
        let p = if t0 > 0.0 { edge_point(a, b, t0, x0, y0) } else { a };
        let q = if t1 < 1.0 { edge_point(a, b, t1, x0, y0) } else { b };
        if cur.is_empty() || t0 > 0.0 {
            if !cur.is_empty() {
                parts.push(std::mem::take(&mut cur));
            }
            cur.push(p);
        }
        cur.push(q);
        if t1 < 1.0 {
            parts.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts.into_iter().filter(|p| p.len() >= 2).collect()
}

fn edge_point(a: (f64, f64), b: (f64, f64), t: f64, x0: f64, y0: f64) -> (f64, f64) {
    let (x1, y1) = (x0 + 1.0, y0 + 1.0);
    let p = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
    let near = |v: f64, e: f64| (v - e).abs();
    let best = [(near(p.0, x0), 0, x0), (near(p.0, x1), 0, x1), (near(p.1, y0), 1, y0), (near(p.1, y1), 1, y1)].into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).expect("four");
    if best.1 == 0 {
        (best.2, p.1)
    } else {
        (p.0, best.2)
    }
}
