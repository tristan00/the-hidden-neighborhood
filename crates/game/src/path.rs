//! Paths on the walk grid for one body: connected parts (so "can a get to b" is a lookup), the
//! nearest cell a body stands in, and A* (8 directions, octile distance, a node budget) whose path
//! is pulled straight wherever the straight line is walkable. Costs: `defs/game/path.toml`.

use crate::def;
use crate::grid::pass::{walk_clear, Cross, Walker};
use crate::grid::raster::cells_on;
use anyhow::Result;
use map::schema::Pt;
use serde::Deserialize;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct PathDef {
    /// extra cost (m of walking) of getting past a barrier each way, beyond the walk itself
    pub gap_cost: f64,
    pub hop_cost: f64,
    pub climb_cost: f64,
    /// most cells A* opens before it gives up
    pub budget: usize,
    /// farthest (m) to look for a cell a body can stand in
    pub snap: f64,
}

pub fn pd() -> Result<PathDef> {
    def("path")
}

/// connected parts of the grid for one walker: part id per cell (u32::MAX where it cannot stand).
/// Parts are joined where a step is possible either way, so a one-way drop joins too: the part
/// says "can get there by some way", A* says how.
pub fn parts(w: &Walker) -> Vec<u32> {
    let n = w.g.f.len();
    let mut part = vec![u32::MAX; n];
    let mut next = 0u32;
    let mut nb = vec![];
    for s in 0..n {
        if part[s] != u32::MAX || !w.stand(s) {
            continue;
        }
        let mut stack = vec![s];
        part[s] = next;
        while let Some(k) = stack.pop() {
            w.next(k, &mut nb);
            for (m, _, _) in &nb {
                if part[*m] == u32::MAX {
                    part[*m] = next;
                    stack.push(*m);
                }
            }
        }
        next += 1;
    }
    part
}

/// the nearest cell to p the walker stands in, within `snap` metres
pub fn nearest(w: &Walker, p: Pt, snap: f64) -> Option<usize> {
    let f = &w.g.f;
    let k0 = f.at(p)?;
    if w.stand(k0) {
        return Some(k0);
    }
    let (i0, j0) = f.ij(k0);
    let r = (snap / f.cell).ceil() as i64;
    let mut best: Option<(f64, usize)> = None;
    for dj in -r..=r {
        for di in -r..=r {
            let Some(k) = f.k(i0 + di, j0 + dj) else { continue };
            if !w.stand(k) {
                continue;
            }
            let c = f.centre(k);
            let d = (c[0] - p[0]).hypot(c[1] - p[1]);
            if d <= snap && best.is_none_or(|(bd, bk)| d < bd || (d == bd && k < bk)) {
                best = Some((d, k));
            }
        }
    }
    best.map(|b| b.1)
}

#[derive(PartialEq)]
struct Open(f64, usize);
impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// the cheapest path of cells from a to b, or None (no way, or over the budget)
pub fn astar(w: &Walker, d: &PathDef, a: usize, b: usize) -> Option<Vec<usize>> {
    let f = &w.g.f;
    let (bi, bj) = f.ij(b);
    let h = |k: usize| {
        let (i, j) = f.ij(k);
        let (dx, dy) = (((i - bi).abs()) as f64, ((j - bj).abs()) as f64);
        (dx.max(dy) + (std::f64::consts::SQRT_2 - 1.0) * dx.min(dy)) * f.cell
    };
    search(w, d, a, |k| k == b, h)
}

/// the cheapest path of cells from a to the nearest cell (by walking cost) that meets `goal`
pub fn to_nearest(w: &Walker, d: &PathDef, a: usize, goal: impl Fn(usize) -> bool) -> Option<Vec<usize>> {
    search(w, d, a, goal, |_| 0.0)
}

fn search(w: &Walker, d: &PathDef, a: usize, goal: impl Fn(usize) -> bool, h: impl Fn(usize) -> f64) -> Option<Vec<usize>> {
    let mut g: std::collections::HashMap<usize, (f64, usize)> = std::collections::HashMap::new();
    let mut open = BinaryHeap::new();
    g.insert(a, (0.0, a));
    open.push(Open(h(a), a));
    let mut opened = 0;
    let mut nb = vec![];
    while let Some(Open(_, k)) = open.pop() {
        if goal(k) {
            let mut path = vec![k];
            let mut c = k;
            while c != a {
                c = g[&c].1;
                path.push(c);
            }
            path.reverse();
            return Some(path);
        }
        opened += 1;
        if opened > d.budget {
            return None;
        }
        let gk = g[&k].0;
        w.next(k, &mut nb);
        for (m, dist, cross) in &nb {
            let extra = match cross {
                Cross::None | Cross::Gate => 0.0,
                Cross::Gap => d.gap_cost,
                Cross::Hop => d.hop_cost,
                Cross::Climb => d.climb_cost,
            };
            let cost = gk + dist * w.g.cost[w.g.class[*m] as usize] + extra;
            if g.get(m).is_none_or(|(old, _)| cost < *old) {
                g.insert(*m, (cost, k));
                open.push(Open(cost + h(*m), *m));
            }
        }
    }
    None
}

/// a path of cells as points, pulled straight: from the last kept point the line is stretched
/// along the path while it stays walkable and crosses no ground dearer to walk than the stretch
/// of path it replaces (a path along paving is not pulled across a lawn)
pub fn pull(w: &Walker, cells: &[usize]) -> Vec<Pt> {
    let pts: Vec<Pt> = cells.iter().map(|k| w.g.f.centre(*k)).collect();
    if pts.len() < 3 {
        return pts;
    }
    let cost = |k: usize| w.g.cost[w.g.class[k] as usize];
    let fits = |i: usize, j: usize| {
        let most = cells[i..=j].iter().map(|k| cost(*k)).fold(0.0, f64::max);
        let mut ok = walk_clear(w, pts[i], pts[j]);
        if ok {
            cells_on(&w.g.f, &[pts[i], pts[j]], |k, _| ok &= cost(k) <= most);
        }
        ok
    };
    let mut out = vec![pts[0]];
    let mut i = 0;
    let mut j = 1;
    while j < pts.len() {
        if j + 1 < pts.len() && fits(i, j + 1) {
            j += 1;
            continue;
        }
        out.push(pts[j]);
        i = j;
        j += 1;
    }
    out
}

/// a walk from point to point for the walker: None when either end has no cell to stand in near
/// it or no way joins them
pub fn walk(w: &Walker, d: &PathDef, a: Pt, b: Pt) -> Option<Vec<Pt>> {
    let ka = nearest(w, a, d.snap)?;
    let kb = nearest(w, b, d.snap)?;
    let cells = astar(w, d, ka, kb)?;
    Some(pull(w, &cells))
}
