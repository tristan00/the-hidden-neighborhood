//! Indoor paths: A* over one level's floor on its own grid (`defs/sim/body.toml` [indoor]). The
//! floor is the level's outline; inner walls block except across their doors; furniture blocks
//! unless the body passes under it (a table's clearance over the body's height); stairs are not
//! walked here (a level is searched on its own). A cell beside a blocker costs more, so paths keep
//! off walls and furniture where there is room.

use super::def;
use crate::geom::{self, Pt};
use map::layers::Level;
use serde::Deserialize;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndoorDef {
    pub cell_m: f64,
    pub tight_cost: f64,
    pub max_nodes: usize,
    /// furniture kinds a body passes under, with the clear height (m) under them
    pub open_under: BTreeMap<String, f64>,
    /// the radius (m) furniture blocks when its kind's plan size is not known
    pub furniture_radius: f64,
}

/// one level's floor as a grid of free and blocked cells for a body of a radius and height
pub struct Floor {
    origin: Pt,
    n: [usize; 2],
    cell: f64,
    free: Vec<bool>,
    tight: Vec<bool>,
}

#[derive(PartialEq)]
struct Node(f64, usize);
impl Eq for Node {}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}

impl Floor {
    /// the floor of a level for a body of this radius and height; None when the level has no outline
    pub fn new(level: &Level, radius: f64, height: f64) -> Option<Floor> {
        let d = &def().indoor;
        let rings: Vec<Vec<Pt>> = level.outline.iter().map(|r| geom::open_ring(r)).filter(|r| r.len() >= 3).collect();
        let outer = rings.first()?;
        let (lo, hi) = geom::bbox(outer.iter());
        let cell = d.cell_m;
        let n = [((hi[0] - lo[0]) / cell).ceil() as usize + 1, ((hi[1] - lo[1]) / cell).ceil() as usize + 1];
        let mut f = Floor { origin: lo, n, cell, free: vec![false; n[0] * n[1]], tight: vec![false; n[0] * n[1]] };
        for c in 0..f.free.len() {
            let p = f.centre(c);
            if !geom::inside(p, outer) || rings[1..].iter().any(|h| geom::inside(p, h)) {
                continue;
            }
            let near = |reach: f64| {
                let wall = level.walls.iter().any(|w| {
                    w.line.windows(2).any(|s| geom::line_closest(p, s).1 <= reach + w.thickness * 0.5) && !level.doors.iter().any(|o| geom::dist(o.p, p) <= o.width * 0.5)
                });
                let stuff = level.furniture.iter().any(|o| {
                    let under = d.open_under.get(&o.kind).is_some_and(|clear| *clear >= height);
                    !under && geom::dist(o.p, p) <= reach + d.furniture_radius
                });
                let stairs = level.stairs.iter().any(|s| geom::line_closest(p, &[s.from, s.to]).1 <= reach + s.width * 0.5);
                wall || stuff || stairs
            };
            f.free[c] = !near(radius);
            f.tight[c] = f.free[c] && near(radius + cell);
        }
        Some(f)
    }

    fn centre(&self, c: usize) -> Pt {
        [self.origin[0] + (c % self.n[0]) as f64 * self.cell, self.origin[1] + (c / self.n[0]) as f64 * self.cell]
    }

    fn cell_at(&self, p: Pt) -> Option<usize> {
        let i = ((p[0] - self.origin[0]) / self.cell).round();
        let j = ((p[1] - self.origin[1]) / self.cell).round();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.n[0] && (j as usize) < self.n[1]).then(|| j as usize * self.n[0] + i as usize)
    }

    /// whether a body stands free at p
    pub fn free(&self, p: Pt) -> bool {
        self.cell_at(p).is_some_and(|c| self.free[c])
    }

    /// the free cell nearest p, within `reach` m
    pub fn snap(&self, p: Pt, reach: f64) -> Option<Pt> {
        (0..self.free.len()).filter(|c| self.free[*c]).map(|c| self.centre(c)).filter(|q| geom::dist(*q, p) <= reach).min_by(|a, b| geom::dist(*a, p).total_cmp(&geom::dist(*b, p)))
    }

    /// cell centres from a to b over free cells (8-connected), or None
    pub fn path(&self, a: Pt, b: Pt) -> Option<Vec<Pt>> {
        let d = &def().indoor;
        let (s, g) = (self.cell_at(a)?, self.cell_at(b)?);
        if !self.free[s] || !self.free[g] {
            return None;
        }
        let h = |c: usize| geom::dist(self.centre(c), self.centre(g));
        let mut cost = vec![f64::INFINITY; self.free.len()];
        let mut from = vec![usize::MAX; self.free.len()];
        let mut open = BinaryHeap::new();
        cost[s] = 0.0;
        open.push(Node(h(s), s));
        let mut seen = 0;
        while let Some(Node(_, c)) = open.pop() {
            if c == g {
                let mut out = vec![self.centre(c)];
                let mut k = c;
                while from[k] != usize::MAX {
                    k = from[k];
                    out.push(self.centre(k));
                }
                out.reverse();
                return Some(out);
            }
            seen += 1;
            if seen > d.max_nodes {
                return None;
            }
            let (i, j) = ((c % self.n[0]) as i64, (c / self.n[0]) as i64);
            for (di, dj) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let (x, y) = (i + i64::from(di), j + i64::from(dj));
                if x < 0 || y < 0 || x as usize >= self.n[0] || y as usize >= self.n[1] {
                    continue;
                }
                let k = y as usize * self.n[0] + x as usize;
                // a diagonal step needs both sides free (no corner cutting through a wall end)
                if !self.free[k] || (di != 0 && dj != 0 && (!self.free[j as usize * self.n[0] + x as usize] || !self.free[y as usize * self.n[0] + i as usize])) {
                    continue;
                }
                let step = self.cell * f64::from(di * di + dj * dj).sqrt() * if self.tight[k] { d.tight_cost } else { 1.0 };
                if cost[c] + step < cost[k] {
                    cost[k] = cost[c] + step;
                    from[k] = c;
                    open.push(Node(cost[k] + h(k), k));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::layers::{InnerDoor, InnerWall};

    #[test]
    fn walks_round_a_wall_through_its_door() {
        map::defs::init(&map::defs::test_root());
        let mut l = Level { outline: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0], [0.0, 0.0]]], ..Default::default() };
        l.walls.push(InnerWall { line: vec![[5.0, 0.0], [5.0, 6.0]], thickness: 0.1, ..Default::default() });
        let f = Floor::new(&l, 0.25, 1.7).unwrap();
        assert!(f.path([2.0, 3.0], [8.0, 3.0]).is_none(), "a wall with no door splits the floor");
        l.doors.push(InnerDoor { p: [5.0, 3.0], dir: [1.0, 0.0], width: 0.9, ..Default::default() });
        let f = Floor::new(&l, 0.25, 1.7).unwrap();
        let p = f.path([2.0, 3.0], [8.0, 3.0]).expect("through the door");
        assert!(p.iter().any(|q| (q[0] - 5.0).abs() < 0.3 && (q[1] - 3.0).abs() < 0.6));
    }
}
