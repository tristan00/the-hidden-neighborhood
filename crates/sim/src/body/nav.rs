//! Paths: one grid over the map built from the solids (the tallest solid in each cell, its grip, its
//! gap, buildings, doors, gates and water), searched by each body with its own reach, grips and
//! size, so one graph serves people walking to a door and a squirrel going over a roof. A walker
//! follows the path, jumps or climbs where the path crosses a solid, sidesteps when stuck, replans
//! and gives up. Used alike by minds and by the player's click-to-go.

use super::solids::{Form, Owner, Solids};
use super::{def, Body, Gait, Intent};
use crate::geom::{self, Pt};
use crate::replay::rng::Rng;
use serde::Deserialize;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NavDef {
    pub cell_m: f64,
    pub climb_per_m: f64,
    pub jump: f64,
    pub squeeze: f64,
    pub roof: f64,
    pub swim: f64,
    pub max_nodes: usize,
    pub arrive_cells: f64,
    pub snap_m: f64,
}

pub fn nd() -> &'static NavDef {
    &def().nav
}

const BUILDING: u8 = 1;
const DOOR: u8 = 1 << 1;
const GATE: u8 = 1 << 2;
const WATER: u8 = 1 << 3;

pub struct Nav {
    cell: f64,
    origin: Pt,
    n: [usize; 2],
    /// tallest solid top over the ground in the cell (m)
    top: Vec<f32>,
    grip: Vec<u8>,
    /// smallest gap of the solids in the cell (a body narrower passes)
    gap: Vec<f32>,
    flags: Vec<u8>,
    grips: Vec<String>,
    // search scratch, reused
    g: Vec<f32>,
    parent: Vec<u32>,
    stamp: Vec<u32>,
    gen: u32,
}

#[derive(PartialEq)]
struct Open(f32, u32);
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}

impl Nav {
    pub fn new(w: &Solids, half: f64) -> Nav {
        let cell = nd().cell_m;
        let origin = [-half, -half];
        let side = ((half * 2.0) / cell).ceil() as usize;
        let n = [side, side];
        let len = side * side;
        let mut nav = Nav { cell, origin, n, top: vec![0.0; len], grip: vec![0; len], gap: vec![f32::INFINITY; len], flags: vec![0; len], grips: vec!["none".into()], g: vec![0.0; len], parent: vec![0; len], stamp: vec![0; len], gen: 0 };
        for s in &w.list {
            let gi = match nav.grips.iter().position(|g| *g == s.grip) {
                Some(i) => i,
                None => {
                    nav.grips.push(s.grip.clone());
                    nav.grips.len() - 1
                }
            } as u8;
            let mut cells = vec![];
            match &s.form {
                Form::Ring { ring, .. } => {
                    let (lo, hi) = geom::bbox(ring.iter());
                    nav.each_cell(lo, hi, |c, p| {
                        if geom::inside(p, ring) {
                            cells.push(c)
                        }
                    });
                    // and every cell its walls pass through
                    for k in 0..ring.len() {
                        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
                        let n = (geom::dist(a, b) / (cell * 0.5)).ceil().max(1.0) as usize;
                        for i in 0..=n {
                            if let Some(c) = nav.cell_at(geom::lerp(a, b, i as f64 / n as f64)) {
                                cells.push(c);
                            }
                        }
                    }
                }
                Form::Line { a, b, half } => {
                    let l = geom::dist(*a, *b);
                    let k = (l / (cell * 0.5)).ceil().max(1.0) as usize;
                    for i in 0..=k {
                        let p = geom::lerp(*a, *b, i as f64 / k as f64);
                        nav.each_cell([p[0] - half, p[1] - half], [p[0] + half, p[1] + half], |c, _| cells.push(c));
                    }
                }
                Form::Disc { c, r } => nav.each_cell([c[0] - r, c[1] - r], [c[0] + r, c[1] + r], |k, _| cells.push(k)),
            }
            for c in cells {
                let ground = w.ground(nav.centre(c)) as f32;
                let top = (s.top as f32 - ground).max(0.0);
                if top >= nav.top[c] {
                    nav.top[c] = top;
                    nav.grip[c] = gi;
                }
                if matches!(s.owner, Owner::Building(_)) {
                    nav.flags[c] |= BUILDING;
                    nav.gap[c] = 0.0;
                } else {
                    nav.gap[c] = nav.gap[c].min(s.gap as f32);
                }
                if matches!(s.owner, Owner::Gate(_)) {
                    nav.flags[c] |= GATE;
                }
            }
            for (d, _) in &s.doors {
                if let Some(c) = nav.cell_at(*d) {
                    nav.flags[c] |= DOOR;
                }
            }
        }
        for r in &w.water {
            let (lo, hi) = geom::bbox(r.iter());
            let mut cells = vec![];
            nav.each_cell(lo, hi, |c, p| {
                if geom::inside(p, r) {
                    cells.push(c)
                }
            });
            for c in cells {
                nav.flags[c] |= WATER;
            }
        }
        nav
    }

    fn each_cell(&self, lo: Pt, hi: Pt, mut f: impl FnMut(usize, Pt)) {
        let i0 = ((lo[0] - self.origin[0]) / self.cell).floor().max(0.0) as usize;
        let j0 = ((lo[1] - self.origin[1]) / self.cell).floor().max(0.0) as usize;
        let i1 = (((hi[0] - self.origin[0]) / self.cell).floor().max(0.0) as usize).min(self.n[0] - 1);
        let j1 = (((hi[1] - self.origin[1]) / self.cell).floor().max(0.0) as usize).min(self.n[1] - 1);
        for j in j0..=j1 {
            for i in i0..=i1 {
                let c = j * self.n[0] + i;
                f(c, self.centre(c));
            }
        }
    }

    pub fn cell_at(&self, p: Pt) -> Option<usize> {
        let i = ((p[0] - self.origin[0]) / self.cell).floor();
        let j = ((p[1] - self.origin[1]) / self.cell).floor();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.n[0] && (j as usize) < self.n[1]).then(|| j as usize * self.n[0] + i as usize)
    }

    pub fn centre(&self, c: usize) -> Pt {
        let (i, j) = (c % self.n[0], c / self.n[0]);
        [self.origin[0] + (i as f64 + 0.5) * self.cell, self.origin[1] + (j as f64 + 0.5) * self.cell]
    }

    /// what entering cell c costs body b (walked metres per metre), or None when it cannot
    pub fn cost(&self, b: &Body, c: usize) -> Option<f32> {
        let d = nd();
        let f = self.flags[c];
        let t = &b.t;
        let grip = &self.grips[self.grip[c] as usize];
        if f & WATER != 0 {
            return t.swim.then_some(d.swim as f32);
        }
        if f & BUILDING != 0 {
            if t.person && f & DOOR != 0 {
                return Some(1.0);
            }
            return t.can_grip(grip).then_some(d.roof as f32 + d.climb_per_m as f32 * self.top[c]);
        }
        let top = self.top[c] as f64;
        if top <= t.step_up || (t.person && f & GATE != 0) {
            return Some(1.0);
        }
        if (self.gap[c] as f64) >= t.squeeze {
            return Some(d.squeeze as f32);
        }
        if t.can_grip(grip) {
            return Some((d.climb_per_m * top) as f32);
        }
        (top <= t.reach_top).then_some(d.jump as f32)
    }

    /// whether crossing cell c needs a jump or a climb
    pub fn obstacle(&self, b: &Body, c: usize) -> bool {
        (self.top[c] as f64) > b.t.step_up && (self.gap[c] as f64) < b.t.squeeze && !(b.t.person && self.flags[c] & (GATE | DOOR) != 0)
    }

    /// the cheapest path from a to goal for body b, as cell centres (the goal last), or None
    /// the cells body b can walk to from `from` (on the ground), as a mask over the grid
    pub fn reach(&self, b: &Body, from: Pt) -> Vec<bool> {
        let mut seen = vec![false; self.flags.len()];
        for c in self.reach_within(b, from, f64::INFINITY) {
            seen[c] = true;
        }
        seen
    }

    /// the cells body b can walk to from `from` without going further than `radius` from it
    pub fn reach_within(&self, b: &Body, from: Pt, radius: f64) -> Vec<usize> {
        let Some(s) = self.cell_at(from).and_then(|c| self.open_near(b, c)) else { return vec![] };
        let nx = self.n[0] as i64;
        let mut seen = std::collections::HashSet::from([s]);
        let mut todo = vec![s];
        let mut out = vec![s];
        while let Some(c) = todo.pop() {
            let (ci, cj) = ((c % self.n[0]) as i64, (c / self.n[0]) as i64);
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (i, j) = (ci + di, cj + dj);
                if i < 0 || j < 0 || i >= nx || j >= self.n[1] as i64 {
                    continue;
                }
                let k = (j * nx + i) as usize;
                if !seen.contains(&k) && self.cost(b, k).is_some() && geom::dist(self.centre(k), from) <= radius {
                    seen.insert(k);
                    todo.push(k);
                    out.push(k);
                }
            }
        }
        out
    }

    /// moving from c to k along the top of something the body stands on but could not get onto
    /// from the ground: the roof's cost while both cells are such cells (dry ones)
    fn on_top(&self, b: &Body, on_top: bool, c: usize, k: usize) -> Option<f32> {
        let blocked = |x: usize| self.cost(b, x).is_none() && self.flags[x] & WATER == 0;
        (on_top && blocked(c) && blocked(k)).then_some(nd().roof as f32)
    }

    /// the cell nearest c that body b can stand on, within the snap distance
    fn open_near(&self, b: &Body, c: usize) -> Option<usize> {
        if self.cost(b, c).is_some() {
            return Some(c);
        }
        let r = (nd().snap_m / self.cell).ceil() as i64;
        let (nx, ny) = (self.n[0] as i64, self.n[1] as i64);
        let (ci, cj) = ((c % self.n[0]) as i64, (c / self.n[0]) as i64);
        let mut best: Option<(i64, usize)> = None;
        for dj in -r..=r {
            for di in -r..=r {
                let (i, j) = (ci + di, cj + dj);
                if i < 0 || j < 0 || i >= nx || j >= ny {
                    continue;
                }
                let k = (j * nx + i) as usize;
                let d = di * di + dj * dj;
                if d <= r * r && best.is_none_or(|(bd, _)| d < bd) && self.cost(b, k).is_some() {
                    best = Some((d, k));
                }
            }
        }
        best.map(|(_, k)| k)
    }

    pub fn path(&mut self, b: &Body, a: Pt, goal: Pt) -> Option<Vec<Pt>> {
        let s = self.cell_at(a)?;
        let t = self.open_near(b, self.cell_at(goal)?)?;
        // a body standing on what it could not walk onto (a roof, a wall top) walks along it to an edge
        let on_top = self.cost(b, s).is_none();
        self.gen = self.gen.wrapping_add(1);
        let gen = self.gen;
        let mut open = BinaryHeap::new();
        let (tx, ty) = ((t % self.n[0]) as f32, (t / self.n[0]) as f32);
        let h = |c: usize| {
            let (dx, dy) = (((c % self.n[0]) as f32 - tx).abs(), ((c / self.n[0]) as f32 - ty).abs());
            dx.max(dy) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dy)
        };
        self.stamp[s] = gen;
        self.g[s] = 0.0;
        self.parent[s] = s as u32;
        open.push(Open(h(s), s as u32));
        let mut expanded = 0;
        let nx = self.n[0] as i64;
        while let Some(Open(_, c)) = open.pop() {
            let c = c as usize;
            if c == t {
                break;
            }
            expanded += 1;
            if expanded > nd().max_nodes {
                return None;
            }
            let (ci, cj) = ((c % self.n[0]) as i64, (c / self.n[0]) as i64);
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let (i, j) = (ci + di, cj + dj);
                if i < 0 || j < 0 || i >= nx || j >= self.n[1] as i64 {
                    continue;
                }
                let k = (j * nx + i) as usize;
                let Some(cost) = self.cost(b, k).or_else(|| self.on_top(b, on_top, c, k)) else { continue };
                let diag = di != 0 && dj != 0;
                let pass = |x: usize| self.cost(b, x).is_some() || self.on_top(b, on_top, c, x).is_some();
                if diag && (!pass((cj * nx + i) as usize) || !pass((j * nx + ci) as usize)) {
                    continue;
                }
                let step = if diag { std::f32::consts::SQRT_2 } else { 1.0 } * cost;
                let g = self.g[c] + step;
                if self.stamp[k] != gen || g < self.g[k] {
                    self.stamp[k] = gen;
                    self.g[k] = g;
                    self.parent[k] = c as u32;
                    open.push(Open(g + h(k), k as u32));
                }
            }
        }
        if self.stamp[t] != gen {
            return None;
        }
        let mut cells = vec![t];
        let mut c = t;
        while c != s {
            c = self.parent[c] as usize;
            cells.push(c);
        }
        cells.reverse();
        Some(self.pull(b, &cells, goal))
    }

    /// keep a cell only where the straight way from the last kept one stops being plain walking
    fn pull(&self, b: &Body, cells: &[usize], goal: Pt) -> Vec<Pt> {
        let mut out = vec![];
        let mut from = 0;
        let mut i = 1;
        while i < cells.len() {
            if !self.plain(b, self.centre(cells[from]), self.centre(cells[i])) {
                out.push(self.centre(cells[i - 1]));
                from = i - 1;
                if self.obstacle(b, cells[i]) {
                    // the crossing itself is a waypoint, so the walker jumps or climbs there
                    out.push(self.centre(cells[i]));
                    from = i;
                }
            }
            i += 1;
        }
        out.push(goal);
        out
    }

    /// a straight walk with nothing to cross
    fn plain(&self, b: &Body, a: Pt, c: Pt) -> bool {
        let k = (geom::dist(a, c) / (self.cell * 0.5)).ceil().max(1.0) as usize;
        let side = geom::mul(geom::perp(geom::norm(geom::sub(c, a))), b.t.radius);
        (0..=k).all(|i| {
            let p = geom::lerp(a, c, i as f64 / k as f64);
            [p, geom::add(p, side), geom::sub(p, side)].iter().all(|q| self.cell_at(*q).is_some_and(|x| self.cost(b, x) == Some(1.0)))
        })
    }
}

/// a body walking a path to a goal
#[derive(Clone, Debug)]
pub struct Walker {
    pub goal: Pt,
    pub gait: Gait,
    path: Vec<Pt>,
    next: usize,
    since: f64,
    mark: Pt,
    sidestep: f64,
    side: Pt,
    tries: u32,
    pub failed: bool,
}

impl Walker {
    pub fn new(goal: Pt, gait: Gait) -> Walker {
        Walker { goal, gait, path: vec![], next: 0, since: f64::INFINITY, mark: [f64::MAX; 2], sidestep: 0.0, side: [0.0; 2], tries: 0, failed: false }
    }

    pub fn arrived(&self, b: &Body) -> bool {
        geom::dist(b.p, self.goal) <= nd().arrive_cells * nd().cell_m
    }

    /// the intent this tick, or None when arrived or given up
    pub fn intent(&mut self, b: &Body, nav: &mut Nav, dt: f64, rng: &mut Rng) -> Option<Intent> {
        let d = def();
        if self.failed || self.arrived(b) {
            return None;
        }
        self.since += dt;
        if self.since >= d.replan_s {
            let stuck = geom::dist(b.p, self.mark) < d.stuck_m;
            if stuck && self.mark[0] != f64::MAX {
                self.tries += 1;
                if self.tries > d.sidesteps {
                    self.failed = true;
                    return None;
                }
                let ahead = geom::norm(geom::sub(self.goal, b.p));
                self.side = geom::mul(geom::perp(ahead), if rng.chance(0.5) { 1.0 } else { -1.0 });
                self.sidestep = d.replan_s * 0.5;
            }
            self.mark = b.p;
            self.since = 0.0;
            // plan at the start and again when stuck (a path stays good while the body moves along it)
            if self.path.is_empty() || stuck {
                let Some(mut p) = nav.path(b, b.p, self.goal) else {
                    self.failed = true;
                    return None;
                };
                // a person going indoors walks the last steps through the door to the goal itself
                if b.t.person && nav.cell_at(self.goal).is_some_and(|c| nav.flags[c] & BUILDING != 0) {
                    p.push(self.goal);
                }
                self.path = p;
                self.next = 0;
            }
        }
        if self.sidestep > 0.0 {
            self.sidestep -= dt;
            return Some(Intent { dir: self.side, gait: Some(self.gait), jump: false, drop: false });
        }
        let reach = nd().cell_m;
        while self.next + 1 < self.path.len() && geom::dist(b.p, self.path[self.next]) < reach {
            self.next += 1;
        }
        let to = *self.path.get(self.next)?;
        let dir = geom::norm(geom::sub(to, b.p));
        let jump = nav.cell_at(to).is_some_and(|c| nav.obstacle(b, c));
        Some(Intent { dir, gait: Some(self.gait), jump, drop: false })
    }
}
