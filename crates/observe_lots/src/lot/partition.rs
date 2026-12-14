//! Lots from a lot model's output (LOT22-25): per cell, the model gives the chance it lies inside a
//! lot, on a lot boundary, and its closeness to a lot's centre. Basins of the centre map less the
//! boundary map (h-maxima watershed: a basin whose peak rises less than `persist` above the saddle
//! joins its neighbour) are lots; basins a footprint splits across a weak line join, basins with no
//! home join their weakest neighbour, basins with no home or too small are dropped (LOT23); labels
//! are smoothed by majority and each keeps its largest part (LOT24); outlines are traced once per
//! shared arc and simplified once, so neighbours share their corners exactly (LOT25). The model is
//! trained by tools/setup.py (defs/models/lot); ORIGIN measured PQ 0.654 against 0.343 for the
//! nearest-building rule on 16 held-out areas.

use map::gx::P;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Model {
    pub raster: String,
    /// bands: inside, boundary, centre
    pub bands: [String; 3],
    pub mask: f64,
    pub boundary_weight: f64,
    pub blur_passes: usize,
    pub persist: f64,
    pub weak: f64,
    pub home_cells: usize,
    pub whole_cells: usize,
    pub min_cells: usize,
    pub share_of_main: f64,
    pub rounds: usize,
    pub window: usize,
    pub passes: usize,
    pub tol: f64,
    pub tol_shared: f64,
    pub min_area: f64,
    /// a parcel is split by the model when it holds this many homes and no flats
    pub split_homes: usize,
}

/// a grid of cells (row-major, x fastest)
pub(super) struct Grid {
    pub nx: usize,
    pub ny: usize,
    pub x0: f64,
    pub y0: f64,
    pub cell: f64,
}

impl Grid {
    fn around(&self, i: usize) -> impl Iterator<Item = usize> {
        let (c, r, nx, ny) = (i % self.nx, i / self.nx, self.nx, self.ny);
        [(r > 0).then(|| i - nx), (c > 0).then(|| i - 1), (c + 1 < nx).then(|| i + 1), (r + 1 < ny).then(|| i + nx)].into_iter().flatten()
    }
    fn corner(&self, i: usize, j: usize) -> P {
        P { x: self.x0 + i as f64 * self.cell, y: self.y0 + j as f64 * self.cell }
    }
}

fn blur(g: &Grid, v: &[f64], passes: usize) -> Vec<f64> {
    let mut v = v.to_vec();
    for _ in 0..passes {
        for (step, n, lines, stride) in [(1, g.nx, g.ny, g.nx), (g.nx, g.ny, g.nx, 1)] {
            let src = v.clone();
            for l in 0..lines {
                for k in 0..n {
                    let at = |k: usize| src[l * stride + k * step];
                    // the binomial kernel 1/4, 1/2, 1/4
                    v[l * stride + k * step] = (at(k.saturating_sub(1)) + 2.0 * at(k) + at((k + 1).min(n - 1))) * 0.5 * 0.5;
                }
            }
        }
    }
    v
}

fn root(up: &mut [usize], mut i: usize) -> usize {
    while up[i] != i {
        up[i] = up[up[i]];
        i = up[i];
    }
    i
}

/// basins of the level map within each zone (0: no zone), merged below `persist`
fn basins(g: &Grid, m: &Model, zone: &[u32], level: &[f64]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..level.len()).filter(|&i| zone[i] > 0).collect();
    order.sort_by(|&a, &b| level[b].total_cmp(&level[a]).then(a.cmp(&b)));
    let mut lab = vec![0usize; level.len()];
    let (mut up, mut peak) = (vec![0usize], vec![0f64]);
    for &i in &order {
        let v = level[i];
        let mut best = 0;
        for j in g.around(i) {
            if lab[j] == 0 || zone[j] != zone[i] {
                continue;
            }
            let r = root(&mut up, lab[j]);
            if best == 0 {
                best = r;
            } else if r != best {
                let (hi, lo) = if peak[r] > peak[best] { (r, best) } else { (best, r) };
                if peak[lo] - v < m.persist {
                    up[lo] = hi;
                }
                best = hi;
            }
        }
        if best == 0 {
            best = up.len();
            up.push(best);
            peak.push(v);
        }
        lab[i] = best;
    }
    for l in lab.iter_mut() {
        *l = root(&mut up, *l);
    }
    lab
}

/// mean boundary strength and length of every border between two basins of one zone
fn borders(g: &Grid, lab: &[usize], zone: &[u32], line: &[f64]) -> BTreeMap<(usize, usize), (f64, usize)> {
    let mut out: BTreeMap<(usize, usize), (f64, usize)> = BTreeMap::new();
    for i in 0..lab.len() {
        for j in [(i % g.nx + 1 < g.nx).then(|| i + 1), (i + g.nx < lab.len()).then(|| i + g.nx)].into_iter().flatten() {
            let (a, b) = (lab[i].min(lab[j]), lab[i].max(lab[j]));
            if a != b && a > 0 && zone[i] == zone[j] {
                let e = out.entry((a, b)).or_default();
                e.0 += line[i].max(line[j]);
                e.1 += 1;
            }
        }
    }
    out
}

fn shares(lab: &[usize], px: &[usize]) -> BTreeMap<usize, usize> {
    let mut c = BTreeMap::new();
    for &i in px {
        *c.entry(lab[i]).or_default() += 1;
    }
    c
}

/// per label, the most cells any one footprint has in it
fn built(lab: &[usize], fps: &[Vec<usize>]) -> Vec<usize> {
    let mut most = vec![0; lab.iter().copied().max().unwrap_or(0) + 1];
    for px in fps {
        for (l, c) in shares(lab, px) {
            most[l] = most[l].max(c);
        }
    }
    most
}

fn merge(g: &Grid, m: &Model, lab: &mut [usize], zone: &[u32], line: &[f64], fps: &[Vec<usize>]) {
    for _ in 0..m.rounds {
        let home = built(lab, fps);
        let edges = borders(g, lab, zone, line);
        let weak = |a: usize, b: usize| edges.get(&(a.min(b), a.max(b))).is_some_and(|e| e.0 / (e.1 as f64) < m.weak);
        let mut up: Vec<usize> = (0..home.len()).collect();
        let mut joined = false;
        let join = |up: &mut Vec<usize>, a: usize, b: usize| {
            let (a, b) = (root(up, a), root(up, b));
            up[a.max(b)] = a.min(b);
            a != b
        };
        // a footprint split across a weak line is one lot's
        for px in fps.iter().filter(|px| px.len() <= m.whole_cells) {
            let cnt = shares(lab, px);
            let Some((&main, &big)) = cnt.iter().filter(|e| *e.0 > 0).max_by_key(|e| (e.1, std::cmp::Reverse(e.0))) else { continue };
            for (&l, &c) in &cnt {
                if l > 0 && l != main && (c as f64 >= m.share_of_main * big as f64 || home[l] >= m.home_cells) && weak(l, main) {
                    joined |= join(&mut up, l, main);
                }
            }
        }
        // a basin with no home joins its weakest neighbour
        let mut open: BTreeMap<usize, (f64, usize)> = BTreeMap::new();
        for (&(a, b), e) in &edges {
            let s = e.0 / e.1 as f64;
            for (l, o) in [(a, b), (b, a)] {
                if home[l] < m.home_cells && s < m.weak && open.get(&l).is_none_or(|k| s < k.0) {
                    open.insert(l, (s, o));
                }
            }
        }
        for (l, (_, o)) in open {
            joined |= join(&mut up, l, o);
        }
        for l in lab.iter_mut() {
            *l = root(&mut up, *l);
        }
        if !joined {
            break;
        }
    }
    let home = built(lab, fps);
    let mut area = vec![0usize; home.len()];
    for l in lab.iter() {
        area[*l] += 1;
    }
    for l in lab.iter_mut() {
        if home[*l] < m.home_cells || area[*l] < m.min_cells {
            *l = 0;
        }
    }
}

/// majority of the window around each border cell
fn smooth(g: &Grid, m: &Model, lab: &[usize]) -> Vec<usize> {
    let mut out = lab.to_vec();
    let k = m.window;
    for r in k..g.ny.saturating_sub(k) {
        for c in k..g.nx.saturating_sub(k) {
            let i = r * g.nx + c;
            if g.around(i).all(|j| lab[j] == lab[i]) {
                continue;
            }
            let mut w: Vec<usize> = (r - k..=r + k).flat_map(|y| lab[y * g.nx + c - k..=y * g.nx + c + k].iter().copied()).collect();
            w.sort_unstable();
            let mut best = (0, 0);
            for grp in w.chunk_by(|a, b| a == b) {
                if grp.len() > best.0 || (grp.len() == best.0 && grp[0] == lab[i]) {
                    best = (grp.len(), grp[0]);
                }
            }
            out[i] = best.1;
        }
    }
    out
}

/// each label keeps its largest 4-connected part
fn largest_parts(g: &Grid, lab: &mut [usize]) {
    let mut seen = vec![false; lab.len()];
    let mut best: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for s in 0..lab.len() {
        if seen[s] || lab[s] == 0 {
            continue;
        }
        let mut part = vec![s];
        seen[s] = true;
        let mut k = 0;
        while k < part.len() {
            for j in g.around(part[k]).collect::<Vec<_>>() {
                if !seen[j] && lab[j] == lab[s] {
                    seen[j] = true;
                    part.push(j);
                }
            }
            k += 1;
        }
        let e = best.entry(lab[s]).or_default();
        if part.len() > e.len() {
            *e = part;
        }
    }
    lab.fill(0);
    for (l, part) in best {
        for i in part {
            lab[i] = l;
        }
    }
}

/// Douglas-Peucker on a corner chain
/// Douglas-Peucker: the indices of `l` kept within `tol`
fn dp(l: &[P], tol: f64) -> Vec<usize> {
    fn go(l: &[P], tol: f64, off: usize, out: &mut Vec<usize>) {
        let (a, b) = (l[0], l[l.len() - 1]);
        let (k, dmax) = (1..l.len().saturating_sub(1)).map(|i| (i, map::gx::seg_dist(l[i], a, b))).fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
        if dmax > tol {
            go(&l[..=k], tol, off, out);
            go(&l[k..], tol, off + k, out);
        } else {
            out.push(off + l.len() - 1);
        }
    }
    let mut out = vec![0];
    if l.len() >= 2 {
        go(l, tol, 0, &mut out);
    }
    out
}

/// a line fitted to points by their principal axis: (centroid, unit direction)
type Line = (P, P);

fn fit(pts: &[P]) -> Line {
    let n = pts.len() as f64;
    let c = P { x: pts.iter().map(|p| p.x).sum::<f64>() / n, y: pts.iter().map(|p| p.y).sum::<f64>() / n };
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for p in pts {
        let (dx, dy) = (p.x - c.x, p.y - c.y);
        sxx += dx * dx;
        sxy += dx * dy;
        syy += dy * dy;
    }
    let a = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    (c, P { x: a.cos(), y: a.sin() })
}

/// the point nearest all `lines` in least squares; None when they are near parallel
fn meet(lines: &[Line]) -> Option<P> {
    let (mut a, mut b, mut c, mut u, mut v) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (p, d) in lines {
        // I - d d^T, applied to p
        let (m11, m12, m22) = (1.0 - d.x * d.x, -d.x * d.y, 1.0 - d.y * d.y);
        a += m11;
        b += m12;
        c += m22;
        u += m11 * p.x + m12 * p.y;
        v += m12 * p.x + m22 * p.y;
    }
    let det = a * c - b * b;
    // parallel lines leave the normal matrix singular: its determinant is the lines' summed squared
    // sines; under the square of the geometry's length tolerance (defs/geometry.toml eps_len) they
    // are taken as parallel
    (det.abs() > map::gx::gd().eps_len.powi(2)).then(|| P { x: (c * u - b * v) / det, y: (a * v - b * u) / det })
}

/// an arc's corners: the simplified vertices, each inner one moved to where the lines fitted to the
/// raw edge on either side cross (kept where that lands farther than `tol` from it); its two end
/// lines for the nodes
fn shape(raw: &[P], tol: f64) -> (Vec<P>, Line, Line) {
    let idx = dp(raw, tol);
    let lines: Vec<Line> = idx.windows(2).map(|w| fit(&raw[w[0]..=w[1]])).collect();
    let mut pts = vec![raw[idx[0]]];
    for k in 1..idx.len() - 1 {
        let v = raw[idx[k]];
        pts.push(meet(&lines[k - 1..=k]).filter(|q| map::gx::dist(*q, v) <= tol).unwrap_or(v));
    }
    pts.push(raw[idx[idx.len() - 1]]);
    let first = lines.first().copied().unwrap_or((raw[0], P { x: 1.0, y: 0.0 }));
    let last = lines.last().copied().unwrap_or(first);
    (pts, first, last)
}

/// every label's outline, traced along the cell edges with the label on the left; corners where
/// three labels meet (the outside counts) are nodes, the arcs between nodes simplified once each,
/// their corners where fitted lines cross and each node where its arcs' end lines meet in least
/// squares (LOT25), so neighbours share every corner exactly
pub(super) fn outlines(g: &Grid, m: &Model, lab: &[usize]) -> BTreeMap<usize, Vec<P>> {
    let (nx, ny) = (g.nx, g.ny);
    let at = |i: i64, j: i64| -> usize { if i < 0 || j < 0 || i as usize >= nx || j as usize >= ny { 0 } else { lab[j as usize * nx + i as usize] } };
    // corner (i, j) is the cell corner at x0 + i cell, y0 + j cell
    let labels_at = |ci: i64, cj: i64| -> usize {
        let mut v = [at(ci - 1, cj - 1), at(ci, cj - 1), at(ci - 1, cj), at(ci, cj)];
        v.sort_unstable();
        v.windows(2).filter(|w| w[0] != w[1]).count() + 1
    };
    // directed edges, label on the left: start corner -> end corner
    let mut next: HashMap<(usize, (i64, i64)), Vec<(i64, i64)>> = HashMap::new();
    for j in 0..ny as i64 {
        for i in 0..nx as i64 {
            let l = at(i, j);
            if l == 0 {
                continue;
            }
            // counter-clockwise around the cell
            if at(i, j - 1) != l {
                next.entry((l, (i, j))).or_default().push((i + 1, j));
            }
            if at(i + 1, j) != l {
                next.entry((l, (i + 1, j))).or_default().push((i + 1, j + 1));
            }
            if at(i, j + 1) != l {
                next.entry((l, (i + 1, j + 1))).or_default().push((i, j + 1));
            }
            if at(i - 1, j) != l {
                next.entry((l, (i, j + 1))).or_default().push((i, j));
            }
        }
    }
    let mut rings: BTreeMap<usize, Vec<Vec<(i64, i64)>>> = BTreeMap::new();
    let mut keys: Vec<(usize, (i64, i64))> = next.keys().copied().collect();
    keys.sort_unstable();
    for k in keys {
        while let Some(start) = next.get_mut(&k).and_then(|v| v.pop()) {
            let l = k.0;
            let mut ring = vec![k.1, start];
            let mut cur = start;
            while cur != k.1 {
                let Some(n) = next.get_mut(&(l, cur)).and_then(|v| v.pop()) else { break };
                ring.push(n);
                cur = n;
            }
            rings.entry(l).or_default().push(ring);
        }
    }
    // each lot's arcs (the canonical key, whether it runs forward, whether two lots share it)
    let mut arcs: BTreeMap<usize, Vec<(Vec<(i64, i64)>, bool)>> = BTreeMap::new();
    let mut shaped: HashMap<Vec<(i64, i64)>, (Vec<P>, Line, Line)> = HashMap::new();
    for (l, rs) in rings {
        // the outer ring is the longest
        let Some(ring) = rs.into_iter().max_by_key(|r| r.len()) else { continue };
        let ring = &ring[..ring.len() - 1];
        let nodes: Vec<usize> = (0..ring.len()).filter(|&k| labels_at(ring[k].0, ring[k].1) >= 3).collect();
        let n = ring.len();
        let cut: Vec<usize> = if nodes.is_empty() { vec![0, n / 2] } else { nodes };
        for (a, &s) in cut.iter().enumerate() {
            let e = cut[(a + 1) % cut.len()];
            let len = if e > s { e - s } else { e + n - s };
            let arc: Vec<(i64, i64)> = (0..=len).map(|k| ring[(s + k) % n]).collect();
            let rev: Vec<(i64, i64)> = arc.iter().rev().copied().collect();
            let fwd = arc <= rev;
            let key = if fwd { arc.clone() } else { rev };
            // shared with another lot: both sides' labels are lots
            let mid = arc[arc.len() / 2];
            let shared = labels_at(mid.0, mid.1) >= 2 && {
                let (ci, cj) = mid;
                [at(ci - 1, cj - 1), at(ci, cj - 1), at(ci - 1, cj), at(ci, cj)].iter().all(|x| *x != 0)
            };
            shaped.entry(key.clone()).or_insert_with(|| shape(&key.iter().map(|c| g.corner(c.0 as usize, c.1 as usize)).collect::<Vec<_>>(), if shared { m.tol_shared } else { m.tol }));
            arcs.entry(l).or_default().push((key, fwd));
        }
    }
    // each node where its arcs' end lines meet, kept within the tolerance of its cell corner
    let mut ends: HashMap<(i64, i64), Vec<Line>> = HashMap::new();
    for (key, (_, first, last)) in &shaped {
        ends.entry(key[0]).or_default().push(*first);
        ends.entry(key[key.len() - 1]).or_default().push(*last);
    }
    let node = |c: (i64, i64)| -> P {
        let v = g.corner(c.0 as usize, c.1 as usize);
        ends.get(&c).and_then(|ls| meet(ls)).filter(|q| map::gx::dist(*q, v) <= m.tol).unwrap_or(v)
    };
    let mut out = BTreeMap::new();
    for (l, list) in arcs {
        let mut pts: Vec<P> = vec![];
        for (key, fwd) in list {
            let mut simp = shaped[&key].0.clone();
            let last = simp.len() - 1;
            simp[0] = node(key[0]);
            simp[last] = node(key[key.len() - 1]);
            let simp: Vec<P> = if fwd { simp } else { simp.into_iter().rev().collect() };
            pts.extend_from_slice(&simp[..simp.len() - 1]);
        }
        if pts.len() >= 3 {
            pts.push(pts[0]);
            out.insert(l, pts);
        }
    }
    out
}

/// lots from the model's channels over a grid: outlines by label. `zone` gives each cell the area it
/// may be partitioned in (0: none); `fps` the homes' footprint cells
pub(super) fn lots(g: &Grid, m: &Model, prob: [&[f64]; 3], zone: &[u32], fps: &[Vec<usize>]) -> Vec<Vec<P>> {
    let k = g.nx * g.ny;
    let zone: Vec<u32> = (0..k).map(|i| if prob[0][i] > m.mask { zone[i] } else { 0 }).collect();
    let level: Vec<f64> = (0..k).map(|i| prob[2][i] - m.boundary_weight * prob[1][i]).collect();
    let mut lab = basins(g, m, &zone, &blur(g, &level, m.blur_passes));
    merge(g, m, &mut lab, &zone, prob[1], fps);
    for _ in 0..m.passes {
        lab = smooth(g, m, &lab);
    }
    largest_parts(g, &mut lab);
    outlines(g, m, &lab).into_values().filter(|o| map::gx::length(o) > 0.0 && geo::Area::unsigned_area(&map::gx::poly(o.clone())) >= m.min_area).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> Model {
        let d: super::super::Def = crate::test_def("lot");
        d.model
    }

    #[test]
    fn two_lots_with_a_boundary_between_them_and_shared_corners() {
        let m = model();
        // 40 x 20 cells of 0.5 m: two lots side by side, the boundary at x = 10 m
        let g = Grid { nx: 40, ny: 20, x0: 0.0, y0: 0.0, cell: 0.5 };
        let k = g.nx * g.ny;
        let (mut inside, mut bound, mut centre) = (vec![1.0; k], vec![0.0; k], vec![0.0; k]);
        for j in 0..g.ny {
            for i in 0..g.nx {
                let x = (i as f64 + 0.5) * g.cell;
                let y = (j as f64 + 0.5) * g.cell;
                let c = if x < 10.0 { P { x: 5.0, y: 5.0 } } else { P { x: 15.0, y: 5.0 } };
                centre[j * g.nx + i] = 1.0 - map::gx::dist(P { x, y }, c) / 10.0;
                if (x - 10.0).abs() < 0.6 {
                    bound[j * g.nx + i] = 1.0;
                }
            }
        }
        inside[0] = 1.0;
        let zone = vec![1u32; k];
        // a house in each half
        let fp = |x0: usize| -> Vec<usize> { (5..15).flat_map(|j| (x0..x0 + 10).map(move |i| j * 40 + i)).collect() };
        let fps = vec![fp(5), fp(25)];
        let out = lots(&g, &m, [&inside, &bound, &centre], &zone, &fps);
        assert_eq!(out.len(), 2, "{out:?}");
        // the two outlines share the corners on their common line
        let on_line = |o: &Vec<P>| o.iter().filter(|p| (p.x - 10.0).abs() < 1.0).map(|p| ((p.x * 100.0).round() as i64, (p.y * 100.0).round() as i64)).collect::<std::collections::BTreeSet<_>>();
        assert_eq!(on_line(&out[0]), on_line(&out[1]));
        assert!(on_line(&out[0]).len() >= 2);
    }
}
