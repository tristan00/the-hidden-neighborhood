//! Features cut by tile edges, made whole again (SRC57). A vector tile holds only the part of a
//! feature inside it (plus a buffer), so a building across a tile edge arrives as two or more pieces
//! in neighbouring tiles. Each piece is clipped to its own tile, so the edges the cut made lie on the
//! tile edge, and the two sides of one cut run along it in opposite directions. After quantising (the
//! manifest's `quantum` steps per tile unit, with a coordinate within `seam_tolerance` steps of a
//! tile edge snapped onto it), those opposite edges cancel, and what is left is traced into whole
//! rings: exterior rings and holes, each hole given to the exterior that holds it. Lines are joined
//! end to end where one piece stops on a tile edge and the next starts there.
//!
//! Coordinates are tile units at the tiles' zoom (`mvt::decode`): tile (x, y) spans [x, x+1] by
//! [y, y+1], and an exterior ring has positive signed area (y down).

use crate::mvt::signed_area;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

/// how pieces are matched along tile edges (manifest `params.stitch`)
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(deny_unknown_fields)]
pub struct Stitch {
    /// quantisation steps per tile unit
    pub quantum: f64,
    /// a coordinate this many steps from a tile edge lies on it
    pub seam_tolerance: f64,
}

/// one tile's part of a feature: the tile (x, y) and its rings or lines in tile units
pub struct Piece {
    pub tile: (u32, u32),
    pub parts: Vec<Vec<(f64, f64)>>,
}

type Q = (i64, i64);

/// a line made whole: its points, and whether each end stops on a tile edge (the feature goes on
/// in a tile that was not read, so the line is not the whole feature)
pub struct Joined {
    pub pts: Vec<(f64, f64)>,
    pub cut_start: bool,
    pub cut_end: bool,
}

impl Stitch {
    fn step(&self) -> i64 {
        self.quantum.round() as i64
    }

    /// a coordinate in steps, snapped onto a tile edge when within the tolerance of one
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

    /// Whole polygons from the pieces of one feature: each an exterior ring then its holes. A
    /// feature in one tile only is returned as it came (its buffer is real geometry).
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

    /// Edges along a tile edge are cut at every point any other edge on that tile edge has, then each
    /// is cancelled by one running the other way (the two sides of a cut). Other edges stay.
    fn cancel_on_edges(&self, edges: Vec<(Q, Q)>) -> Vec<(Q, Q)> {
        // tile edges by (axis, value): axis 0 = a vertical edge at x = value, 1 = horizontal at y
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

    /// Directed edges traced into closed rings. Where several edges leave one point, the walk takes
    /// the sharpest turn towards the inside (the face stays on that side), never straight back along its own edge
    /// unless nothing else leaves; an open chain (edges that do not close) is dropped.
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
                    // exterior rings have positive signed area, so their inside is where the
                    // cross product of travel and turn is positive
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

    /// Whole lines from the pieces of one feature: each piece clipped to its own tile, then pieces
    /// joined where one ends on a tile edge exactly where another starts. A feature in one tile only
    /// is clipped too, so an end on a tile edge always means the feature goes on beyond what was read.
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
            // extend forward, then backward, through ends on tile edges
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

/// points that only continue a straight edge removed (a cut point left after cancelling)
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

/// rings into polygons: exterior rings (positive area) each with the holes whose points lie inside
/// it (the smallest exterior holding a hole takes it); a hole no exterior holds is dropped
fn assemble(rings: Vec<Vec<(f64, f64)>>) -> Vec<Vec<Vec<(f64, f64)>>> {
    let (mut outers, holes): (Vec<Vec<(f64, f64)>>, Vec<Vec<(f64, f64)>>) = rings.into_iter().filter(|r| signed_area(r) != 0.0).partition(|r| signed_area(r) > 0.0);
    outers.sort_by(|a, b| signed_area(b).total_cmp(&signed_area(a)));
    let mut polys: Vec<Vec<Vec<(f64, f64)>>> = outers.into_iter().map(|o| vec![o]).collect();
    for h in holes {
        // a hole may touch its exterior at a point: test its points until one is clearly inside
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

/// a ring clipped to the unit square at (x0, y0) (Sutherland-Hodgman; orientation kept). Points
/// made on an edge sit exactly on it.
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

/// where segment a-b crosses the line axis = v (the point lies exactly on it)
fn cross_at(a: (f64, f64), b: (f64, f64), axis: usize, v: f64) -> (f64, f64) {
    if axis == 0 {
        let t = (v - a.0) / (b.0 - a.0);
        (v, a.1 + t * (b.1 - a.1))
    } else {
        let t = (v - a.1) / (b.1 - a.1);
        (a.0 + t * (b.0 - a.0), v)
    }
}

/// a line clipped to the unit square at (x0, y0): the parts inside, in order (Liang-Barsky per segment)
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

/// the point at t along a-b where it meets the square's border, put exactly on the border it meets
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mvt::{decode, Shape};

    /// the earlier describer's grid: 1e7 steps per tile unit, 2 steps of tolerance at a tile edge
    const S: Stitch = Stitch { quantum: 1e7, seam_tolerance: 2.0 };

    fn area(poly: &[Vec<(f64, f64)>]) -> f64 {
        poly.iter().map(|r| signed_area(r)).sum()
    }

    /// Two real Overture building tiles (release 2026-11-18.0, z14 x4413 y6199 and y6200, trimmed to
    /// two buildings across their shared edge): each building comes out as one polygon, as large as
    /// its two clipped halves together and as the whole outline the tile buffer holds
    #[test]
    fn recorded_buildings_across_a_tile_edge_come_out_whole() {
        let mut by_id: BTreeMap<String, Vec<Piece>> = BTreeMap::new();
        let mut whole: BTreeMap<String, f64> = BTreeMap::new();
        for y in [6199u32, 6200] {
            let b = std::fs::read(format!("{}/tests/data/overture_buildings_14_4413_{y}.mvt", env!("CARGO_MANIFEST_DIR"))).unwrap();
            for f in decode(&b, "building", 4413, y).unwrap() {
                let Shape::Polygons(ps) = f.shape else { panic!("buildings are polygons") };
                let id = f.fields["id"].as_str().unwrap().to_string();
                let a: f64 = ps.iter().map(|p| area(p)).sum();
                let w = whole.entry(id.clone()).or_default();
                *w = w.max(a);
                by_id.entry(id).or_default().push(Piece { tile: (4413, y), parts: ps.into_iter().flatten().collect() });
            }
        }
        assert_eq!(by_id.len(), 2);
        for (id, pieces) in &by_id {
            assert_eq!(pieces.len(), 2, "{id} is in both tiles");
            let halves: Vec<f64> = pieces.iter().map(|p| p.parts.iter().map(|r| signed_area(&clip_ring(r, p.tile.0 as f64, p.tile.1 as f64))).sum()).collect();
            assert!(halves.iter().all(|h| *h > 0.0), "{id}: both tiles hold a part inside them");
            let polys = S.polygons(pieces);
            assert_eq!(polys.len(), 1, "{id}: one polygon");
            assert_eq!(polys[0].len(), 1, "{id}: no holes");
            let a = area(&polys[0]);
            // equal up to the grid: a step of 1e-7 along a perimeter of a few hundredths
            assert!((a - halves.iter().sum::<f64>()).abs() / a < 1e-4, "{id}: {a} vs halves {halves:?}");
            assert!((a - whole[id]).abs() / whole[id] < 0.01, "{id}: {a} vs whole outline {}", whole[id]);
            let (lo, hi) = polys[0][0].iter().fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p.1), h.max(p.1)));
            assert!(lo < 6200.0 && hi > 6200.0, "{id}: spans the tile edge");
        }
    }

    /// a polygon with a hole, both cut by the edge between tiles (0,0) and (1,0): one exterior of
    /// area 0.8 and one hole of 0.16 come out, each spanning the edge
    #[test]
    fn a_hole_across_a_tile_edge_is_recovered() {
        let left = Piece { tile: (0, 0), parts: vec![vec![(0.5, 0.1), (1.05, 0.1), (1.05, 0.9), (0.5, 0.9)], vec![(0.8, 0.3), (0.8, 0.7), (1.05, 0.7), (1.05, 0.3)]] };
        let right = Piece { tile: (1, 0), parts: vec![vec![(0.95, 0.1), (1.5, 0.1), (1.5, 0.9), (0.95, 0.9)], vec![(0.95, 0.3), (0.95, 0.7), (1.2, 0.7), (1.2, 0.3)]] };
        let polys = S.polygons(&[left, right]);
        assert_eq!(polys.len(), 1);
        assert_eq!(polys[0].len(), 2, "exterior and one hole");
        assert!((signed_area(&polys[0][0]) - 0.8).abs() < 1e-9);
        assert!((signed_area(&polys[0][1]) + 0.16).abs() < 1e-9);
        assert_eq!(polys[0][0].len(), 4, "cut points along the edge are removed");
        let xs = |r: &[(f64, f64)]| r.iter().fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p.0), h.max(p.0)));
        assert_eq!(xs(&polys[0][1]), (0.8, 1.2));
    }

    /// two buildings sharing a wall but not a feature stay two rings (only edges on tile edges cancel)
    #[test]
    fn neighbours_sharing_a_wall_stay_apart() {
        let a = Piece { tile: (0, 0), parts: vec![vec![(0.2, 0.2), (0.4, 0.2), (0.4, 0.4), (0.2, 0.4)], vec![(0.4, 0.2), (0.6, 0.2), (0.6, 0.4), (0.4, 0.4)]] };
        let polys = S.polygons(&[a]);
        assert_eq!(polys.len(), 2);
    }

    /// a line across a tile edge is joined into one; a line stopping on the edge of what was read is cut there
    #[test]
    fn lines_join_across_tile_edges() {
        let a = Piece { tile: (0, 0), parts: vec![vec![(0.5, 0.5), (1.02, 0.5)]] };
        let b = Piece { tile: (1, 0), parts: vec![vec![(0.98, 0.5), (1.5, 0.5)]] };
        let j = S.lines(&[a, b]);
        assert_eq!(j.len(), 1);
        assert_eq!(j[0].pts, vec![(0.5, 0.5), (1.0, 0.5), (1.5, 0.5)]);
        assert!(!j[0].cut_start && !j[0].cut_end);
        let alone = S.lines(&[Piece { tile: (0, 0), parts: vec![vec![(0.5, 0.5), (1.02, 0.5)]] }]);
        assert!(alone[0].cut_end && !alone[0].cut_start);
    }
}
