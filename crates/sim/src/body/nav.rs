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

#[derive(Clone, Copy)]
struct Cell {
    top: f32,
    gap: f32,
    flags: u8,
    grip: u8,
}

#[derive(Clone, Copy)]
struct SearchNode {
    g: f32,
    parent: u32,
    stamp: u32,
}

pub struct Nav {
    cell: f64,
    inv_cell: f64,
    origin: Pt,
    n: [usize; 2],
    /// packed per-cell geometry (12 B, single cache line per cell)
    cells: Vec<Cell>,
    grips: Vec<String>,
    // search scratch, reused (12 B per cell, single cache line per probe)
    search: Vec<SearchNode>,
    gen: u32,
    open: BinaryHeap<Open>,
    rev_queue: Vec<usize>,
}

#[derive(PartialEq)]
struct Open(f32, f32, u32);
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.2.cmp(&self.2))
    }
}

impl Nav {
    pub fn new(w: &Solids, half: f64) -> Nav {
        let cell = nd().cell_m;
        let origin = [-half, -half];
        let side = ((half * 2.0) / cell).ceil() as usize;
        let n = [side, side];
        let len = side * side;
        let mut nav = Nav {
            cell,
            inv_cell: 1.0 / cell,
            origin,
            n,
            cells: vec![Cell { top: 0.0, gap: f32::INFINITY, flags: 0, grip: 0 }; len],
            grips: vec!["none".into()],
            search: vec![SearchNode { g: 0.0, parent: 0, stamp: 0 }; len],
            gen: 0,
            open: BinaryHeap::new(),
            rev_queue: Vec::new(),
        };
        let apply_cell = |cells: &mut [Cell], c: usize, ground: f32, s_top: f32, s_gap: f32, gi: u8, is_building: bool, is_gate: bool| {
            let top = (s_top - ground).max(0.0);
            let cell_ref = &mut cells[c];
            if top >= cell_ref.top {
                cell_ref.top = top;
                cell_ref.grip = gi;
            }
            if is_building {
                cell_ref.flags |= BUILDING;
                cell_ref.gap = 0.0;
            } else {
                cell_ref.gap = cell_ref.gap.min(s_gap);
            }
            if is_gate {
                cell_ref.flags |= GATE;
            }
        };
        let mut cells: Vec<usize> = Vec::new();
        for s in &w.list {
            let gi = if s.grip == "none" {
                0u8
            } else {
                match nav.grips.iter().position(|g| g == s.grip) {
                    Some(i) => i as u8,
                    None => {
                        nav.grips.push(s.grip.to_string());
                        (nav.grips.len() - 1) as u8
                    }
                }
            };
            let is_building = matches!(s.owner, Owner::Building(_));
            let is_gate = matches!(s.owner, Owner::Gate(_));
            let s_top = s.top as f32;
            let s_gap = s.gap as f32;
            match &s.form {
                Form::Disc { c, r } => {
                    let i0 = ((c[0] - r - nav.origin[0]) * nav.inv_cell).floor().max(0.0) as usize;
                    let j0 = ((c[1] - r - nav.origin[1]) * nav.inv_cell).floor().max(0.0) as usize;
                    let i1 = (((c[0] + r - nav.origin[0]) * nav.inv_cell).floor().max(0.0) as usize).min(nav.n[0] - 1);
                    let j1 = (((c[1] + r - nav.origin[1]) * nav.inv_cell).floor().max(0.0) as usize).min(nav.n[1] - 1);
                    for j in j0..=j1 {
                        let y = nav.origin[1] + (j as f64 + 0.5) * nav.cell;
                        let row = j * nav.n[0];
                        for i in i0..=i1 {
                            let ground = w.ground([nav.origin[0] + (i as f64 + 0.5) * nav.cell, y]) as f32;
                            apply_cell(&mut nav.cells, row + i, ground, s_top, s_gap, gi, is_building, is_gate);
                        }
                    }
                }
                Form::Ring { ring, .. } => {
                    cells.clear();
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
                    let mut last_c = usize::MAX;
                    for &c in &cells {
                        if c == last_c {
                            continue;
                        }
                        last_c = c;
                        let ground = w.ground(nav.centre(c)) as f32;
                        apply_cell(&mut nav.cells, c, ground, s_top, s_gap, gi, is_building, is_gate);
                    }
                }
                Form::Line { a, b, half } => {
                    cells.clear();
                    let l = geom::dist(*a, *b);
                    let k = (l / (cell * 0.5)).ceil().max(1.0) as usize;
                    for i in 0..=k {
                        let p = geom::lerp(*a, *b, i as f64 / k as f64);
                        nav.each_cell([p[0] - half, p[1] - half], [p[0] + half, p[1] + half], |c, _| cells.push(c));
                    }
                    let mut last_c = usize::MAX;
                    for &c in &cells {
                        if c == last_c {
                            continue;
                        }
                        last_c = c;
                        let ground = w.ground(nav.centre(c)) as f32;
                        apply_cell(&mut nav.cells, c, ground, s_top, s_gap, gi, is_building, is_gate);
                    }
                }
            }
            for (d, _) in &s.doors {
                if let Some(c) = nav.cell_at(*d) {
                    nav.cells[c].flags |= DOOR;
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
                nav.cells[c].flags |= WATER;
            }
        }
        nav
    }

    fn each_cell(&self, lo: Pt, hi: Pt, mut f: impl FnMut(usize, Pt)) {
        let i0 = ((lo[0] - self.origin[0]) * self.inv_cell).floor().max(0.0) as usize;
        let j0 = ((lo[1] - self.origin[1]) * self.inv_cell).floor().max(0.0) as usize;
        let i1 = (((hi[0] - self.origin[0]) * self.inv_cell).floor().max(0.0) as usize).min(self.n[0] - 1);
        let j1 = (((hi[1] - self.origin[1]) * self.inv_cell).floor().max(0.0) as usize).min(self.n[1] - 1);
        for j in j0..=j1 {
            let y = self.origin[1] + (j as f64 + 0.5) * self.cell;
            let row = j * self.n[0];
            for i in i0..=i1 {
                f(row + i, [self.origin[0] + (i as f64 + 0.5) * self.cell, y]);
            }
        }
    }

    #[inline]
    pub fn cell_at(&self, p: Pt) -> Option<usize> {
        let i = ((p[0] - self.origin[0]) * self.inv_cell).floor();
        let j = ((p[1] - self.origin[1]) * self.inv_cell).floor();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.n[0] && (j as usize) < self.n[1]).then(|| j as usize * self.n[0] + i as usize)
    }

    #[inline]
    pub fn centre(&self, c: usize) -> Pt {
        let j = c / self.n[0];
        let i = c - j * self.n[0];
        [self.origin[0] + (i as f64 + 0.5) * self.cell, self.origin[1] + (j as f64 + 0.5) * self.cell]
    }

    /// bitmask of grip indices in `self.grips` that body `b` can grip (avoids per-cell String scans)
    #[inline]
    fn grip_mask(&self, b: &Body) -> u32 {
        let mut m = 0u32;
        for (i, g) in self.grips.iter().enumerate().take(32) {
            if b.t.can_grip(g) {
                m |= 1u32 << i;
            }
        }
        m
    }

    #[inline]
    fn cost_masked(&self, b: &Body, gmask: u32, d: &NavDef, c: usize) -> Option<f32> {
        let cell = self.cells[c];
        // fast path: ~95%+ of map cells are plain open ground
        if cell.flags == 0 && cell.top == 0.0 {
            return Some(1.0);
        }
        let f = cell.flags;
        let t = &b.t;
        let can_grip = (gmask & (1u32 << (cell.grip & 31))) != 0;
        if f & WATER != 0 {
            return t.swim.then_some(d.swim as f32);
        }
        if f & BUILDING != 0 {
            return can_grip.then_some(d.roof as f32 + d.climb_per_m as f32 * cell.top);
        }
        let top = cell.top as f64;
        if top <= t.step_up || (t.person && f & GATE != 0) {
            return Some(1.0);
        }
        if (cell.gap as f64) >= t.squeeze {
            return Some(d.squeeze as f32);
        }
        if can_grip {
            return Some((d.climb_per_m * top) as f32);
        }
        (top <= t.reach_top).then_some(d.jump as f32)
    }

    /// what entering cell c costs body b (walked metres per metre), or None when it cannot
    pub fn cost(&self, b: &Body, c: usize) -> Option<f32> {
        self.cost_masked(b, self.grip_mask(b), nd(), c)
    }

    /// whether crossing cell c needs a jump or a climb
    pub fn obstacle(&self, b: &Body, c: usize) -> bool {
        let cell = self.cells[c];
        (cell.top as f64) > b.t.step_up && (cell.gap as f64) < b.t.squeeze && !(b.t.person && cell.flags & (GATE | DOOR) != 0)
    }

    /// whether cell c is a non-building obstacle (fence, bin, vehicle, prop) that needs a jump/climb
    fn low_obstacle(&self, b: &Body, c: usize) -> bool {
        self.cells[c].flags & BUILDING == 0 && self.obstacle(b, c)
    }

    /// the cheapest path from a to goal for body b, as cell centres (the goal last), or None
    /// the cells body b can walk to from `from` (on the ground), as a mask over the grid
    pub fn reach(&self, b: &Body, from: Pt) -> Vec<bool> {
        let mut seen = vec![false; self.cells.len()];
        for c in self.reach_within(b, from, f64::INFINITY) {
            seen[c] = true;
        }
        seen
    }

    /// the cells body b can walk to from `from` without going further than `radius` from it
    pub fn reach_within(&self, b: &Body, from: Pt, radius: f64) -> Vec<usize> {
        let d = nd();
        let gmask = self.grip_mask(b);
        let Some(s) = self.cell_at(from).and_then(|c| self.open_near_masked(b, gmask, d, c)) else { return vec![] };
        let nx = self.n[0] as i64;
        let ny = self.n[1] as i64;
        let nx_u = self.n[0];
        // compact local bitset covering only the bounding window of `radius` around `from`
        let (x0, y0, bw, bh) = if radius.is_finite() {
            let i0 = (((from[0] - radius - self.origin[0]) * self.inv_cell).floor().max(0.0) as i64).min(nx - 1);
            let j0 = (((from[1] - radius - self.origin[1]) * self.inv_cell).floor().max(0.0) as i64).min(ny - 1);
            let i1 = (((from[0] + radius - self.origin[0]) * self.inv_cell).floor().max(0.0) as i64).min(nx - 1);
            let j1 = (((from[1] + radius - self.origin[1]) * self.inv_cell).floor().max(0.0) as i64).min(ny - 1);
            let sj = (s / nx_u) as i64;
            let si = (s - sj as usize * nx_u) as i64;
            let (x0, y0) = (i0.min(si), j0.min(sj));
            let (x1, y1) = (i1.max(si), j1.max(sj));
            (x0, y0, (x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize)
        } else {
            (0, 0, self.n[0], self.n[1])
        };
        let mut seen = vec![0u64; (bw * bh).div_ceil(64)];
        let mark = |seen: &mut [u64], i: i64, j: i64| -> bool {
            let bit = (j - y0) as usize * bw + (i - x0) as usize;
            let word = &mut seen[bit >> 6];
            let mask = 1u64 << (bit & 63);
            if *word & mask != 0 {
                return false;
            }
            *word |= mask;
            true
        };
        let sj = (s / nx_u) as i64;
        let si = (s - sj as usize * nx_u) as i64;
        mark(&mut seen, si, sj);
        let r2 = radius * radius;
        let mut todo = vec![s];
        let mut out = vec![s];
        let x1 = x0 + bw as i64;
        let y1 = y0 + bh as i64;
        while let Some(c) = todo.pop() {
            let cj = (c / nx_u) as i64;
            let ci = (c - cj as usize * nx_u) as i64;
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (i, j) = (ci + di, cj + dj);
                if i < x0 || j < y0 || i >= x1 || j >= y1 {
                    continue;
                }
                let k = (j * nx + i) as usize;
                let bit = (j - y0) as usize * bw + (i - x0) as usize;
                if (seen[bit >> 6] & (1u64 << (bit & 63))) != 0 {
                    continue;
                }
                if self.cost_masked(b, gmask, d, k).is_some() {
                    let dx = self.origin[0] + (i as f64 + 0.5) * self.cell - from[0];
                    let dy = self.origin[1] + (j as f64 + 0.5) * self.cell - from[1];
                    if dx * dx + dy * dy <= r2 {
                        seen[bit >> 6] |= 1u64 << (bit & 63);
                        todo.push(k);
                        out.push(k);
                    }
                }
            }
        }
        out
    }

    /// moving from c to k along the top of something the body stands on but could not get onto
    /// from the ground: the roof's cost while both cells are such cells (dry ones)
    #[inline]
    fn on_top_masked(&self, b: &Body, gmask: u32, d: &NavDef, on_top: bool, c: usize, k: usize) -> Option<f32> {
        if !on_top {
            return None;
        }
        let blocked = |x: usize| self.cost_masked(b, gmask, d, x).is_none() && self.cells[x].flags & WATER == 0;
        (blocked(c) && blocked(k)).then_some(d.roof as f32)
    }

    /// the cell nearest c that body b can stand on, within the snap distance
    fn open_near_masked(&self, b: &Body, gmask: u32, d: &NavDef, c: usize) -> Option<usize> {
        if self.cost_masked(b, gmask, d, c).is_some() {
            return Some(c);
        }
        let r = (d.snap_m / self.cell).ceil() as i64;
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
                let dist2 = di * di + dj * dj;
                if dist2 <= r * r && best.is_none_or(|(bd, _)| dist2 < bd) && self.cost_masked(b, gmask, d, k).is_some() {
                    best = Some((dist2, k));
                }
            }
        }
        best.map(|(_, k)| k)
    }

    /// snap `p` to the nearest cell centre body `b` can stand on within `snap_m`, if any
    pub fn snap(&self, b: &Body, p: Pt) -> Option<Pt> {
        let d = nd();
        let gmask = self.grip_mask(b);
        let c = self.cell_at(p)?;
        self.open_near_masked(b, gmask, d, c).map(|k| self.centre(k))
    }

    /// bounded reverse BFS from goal cell `t` using stamp `rev_gen` without disturbing `gen` cells;
    /// returns `true` if `t` is proven disconnected from every `gen`-stamped cell (unreachable)
    fn goal_isolated(&mut self, b: &Body, gmask: u32, d: &NavDef, t: usize, gen: u32, rev_gen: u32, budget: usize) -> bool {
        let nx_u = self.n[0];
        let nx = nx_u as i64;
        let ny = self.n[1] as i64;
        let mut q = std::mem::take(&mut self.rev_queue);
        q.clear();
        q.push(t);
        self.search[t].stamp = rev_gen;
        let mut head = 0usize;
        let mut isolated = true;
        while head < q.len() {
            if head >= budget {
                isolated = false;
                break;
            }
            let c = q[head];
            head += 1;
            let cj = (c / nx_u) as i64;
            let ci = (c - cj as usize * nx_u) as i64;
            for (di, dj) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                let (i, j) = (ci + di, cj + dj);
                if i < 0 || j < 0 || i >= nx || j >= ny {
                    continue;
                }
                let k = (j * nx + i) as usize;
                let st = self.search[k].stamp;
                if st == gen {
                    isolated = false;
                    break;
                }
                if st == rev_gen {
                    continue;
                }
                if self.cost_masked(b, gmask, d, k).is_some() {
                    self.search[k].stamp = rev_gen;
                    q.push(k);
                }
            }
            if !isolated {
                break;
            }
        }
        self.rev_queue = q;
        isolated
    }

    pub fn path(&mut self, b: &Body, a: Pt, goal: Pt) -> Option<Vec<Pt>> {
        let d = nd();
        let gmask = self.grip_mask(b);
        let raw_s = self.cell_at(a)?;
        // a grounded body hugging a wall, bin, or hedge snaps out of the solid-border cell just
        // like the goal does; only a body perched on top (`b.on.is_some()`) walks along a top
        let s = if b.on.is_none() && self.cost_masked(b, gmask, d, raw_s).is_none() {
            self.open_near_masked(b, gmask, d, raw_s).unwrap_or(raw_s)
        } else {
            raw_s
        };
        let t = self.open_near_masked(b, gmask, d, self.cell_at(goal)?)?;
        // a body standing on what it could not walk onto (a roof, a wall top) walks along it to an edge
        let on_top = self.cost_masked(b, gmask, d, s).is_none();
        // reserve 2 generation ids (`gen` for forward A*, `gen + 1` for optional reverse isolation proof)
        if self.gen >= u32::MAX - 2 {
            for sn in &mut self.search {
                sn.stamp = 0;
            }
            self.gen = 1;
        } else {
            self.gen += 2;
        }
        let gen = self.gen;
        let rev_gen = gen + 1;
        let mut open = std::mem::take(&mut self.open);
        open.clear();
        let nx_u = self.n[0];
        let nx = nx_u as i64;
        let ny = self.n[1] as i64;
        let (tx, ty) = ((t % nx_u) as f32, (t / nx_u) as f32);
        let h_xy = |x: f32, y: f32| {
            let (dx, dy) = ((x - tx).abs(), (y - ty).abs());
            dx.max(dy) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dy)
        };
        self.search[s] = SearchNode { g: 0.0, parent: s as u32, stamp: gen };
        open.push(Open(h_xy((s % nx_u) as f32, (s / nx_u) as f32), 0.0, s as u32));
        let mut expanded = 0;
        while let Some(Open(_, cur_g, c)) = open.pop() {
            let c = c as usize;
            if cur_g > self.search[c].g {
                continue;
            }
            if c == t {
                break;
            }
            expanded += 1;
            if expanded > d.max_nodes {
                self.open = open;
                return None;
            }
            // if forward A* is bogging down on a long/failed search, prove whether `t` is trapped
            // in a disconnected pocket (e.g. a fenced yard) before spending 300k expansions
            if expanded == 4096 && !on_top && self.search[t].stamp != gen && self.goal_isolated(b, gmask, d, t, gen, rev_gen, 32_768) {
                self.open = open;
                return None;
            }
            let cj = (c / nx_u) as i64;
            let ci = (c - cj as usize * nx_u) as i64;
            // evaluate the 4 cardinal neighbours once and reuse passability for diagonal corner checks
            let mut card_ok = [false; 4];
            let cardinals = [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)];
            for (idx, &(di, dj)) in cardinals.iter().enumerate() {
                let (i, j) = (ci + di, cj + dj);
                if i < 0 || j < 0 || i >= nx || j >= ny {
                    continue;
                }
                let k = (j * nx + i) as usize;
                let Some(cost) = self.cost_masked(b, gmask, d, k).or_else(|| self.on_top_masked(b, gmask, d, on_top, c, k)) else { continue };
                card_ok[idx] = true;
                let g = cur_g + cost;
                let sn = &mut self.search[k];
                if sn.stamp != gen || g < sn.g {
                    sn.stamp = gen;
                    sn.g = g;
                    sn.parent = c as u32;
                    open.push(Open(g + h_xy(i as f32, j as f32), g, k as u32));
                }
            }
            let diagonals = [(1i64, 1i64, 0usize, 2usize), (1, -1, 0, 3), (-1, 1, 1, 2), (-1, -1, 1, 3)];
            for &(di, dj, c1, c2) in &diagonals {
                if !card_ok[c1] || !card_ok[c2] {
                    continue;
                }
                let (i, j) = (ci + di, cj + dj);
                let k = (j * nx + i) as usize;
                let Some(cost) = self.cost_masked(b, gmask, d, k).or_else(|| self.on_top_masked(b, gmask, d, on_top, c, k)) else { continue };
                let g = cur_g + std::f32::consts::SQRT_2 * cost;
                let sn = &mut self.search[k];
                if sn.stamp != gen || g < sn.g {
                    sn.stamp = gen;
                    sn.g = g;
                    sn.parent = c as u32;
                    open.push(Open(g + h_xy(i as f32, j as f32), g, k as u32));
                }
            }
        }
        self.open = open;
        if self.search[t].stamp != gen {
            return None;
        }
        let mut cells = vec![t];
        let mut c = t;
        while c != s {
            c = self.search[c].parent as usize;
            cells.push(c);
        }
        cells.reverse();
        let end = if self.cell_at(goal) == Some(t) { goal } else { self.centre(t) };
        Some(self.pull_masked(b, gmask, d, &cells, end))
    }

    /// keep a cell only where the straight way from the last kept one stops being plain walking
    fn pull_masked(&self, b: &Body, gmask: u32, d: &NavDef, cells: &[usize], goal: Pt) -> Vec<Pt> {
        let mut out = vec![];
        let mut from = 0;
        let mut i = 1;
        while i < cells.len() {
            let plain = !self.obstacle(b, cells[i]) && self.plain_masked(b, gmask, d, self.centre(cells[from]), self.centre(cells[i]));
            if !plain {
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
    fn plain_masked(&self, b: &Body, gmask: u32, d: &NavDef, a: Pt, c: Pt) -> bool {
        let dx = c[0] - a[0];
        let dy = c[1] - a[1];
        let dist = dx.hypot(dy);
        let k = (dist / (self.cell * 0.5)).ceil().max(1.0) as usize;
        let inv_k = 1.0 / k as f64;
        let (sx, sy) = if dist > 0.0 { (-dy / dist * b.t.radius, dx / dist * b.t.radius) } else { (0.0, 0.0) };
        let inv_cell = self.inv_cell;
        let (ox, oy) = (self.origin[0], self.origin[1]);
        let (nx, ny) = (self.n[0], self.n[1]);
        let plain_pt = |px: f64, py: f64| -> bool {
            let ci = ((px - ox) * inv_cell).floor();
            let cj = ((py - oy) * inv_cell).floor();
            if ci < 0.0 || cj < 0.0 || ci as usize >= nx || cj as usize >= ny {
                return false;
            }
            self.cost_masked(b, gmask, d, cj as usize * nx + ci as usize) == Some(1.0)
        };
        for i in 0..=k {
            let t = i as f64 * inv_k;
            let px = a[0] + dx * t;
            let py = a[1] + dy * t;
            if !plain_pt(px, py) || !plain_pt(px + sx, py + sy) || !plain_pt(px - sx, py - sy) {
                return false;
            }
        }
        true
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
    mark_z: f64,
    sidestep: f64,
    side: Pt,
    tries: u32,
    pub failed: bool,
}

impl Walker {
    pub fn new(goal: Pt, gait: Gait) -> Walker {
        Walker { goal, gait, path: vec![], next: 0, since: f64::INFINITY, mark: [f64::MAX; 2], mark_z: 0.0, sidestep: 0.0, side: [0.0; 2], tries: 0, failed: false }
    }

    pub fn arrived(&self, b: &Body) -> bool {
        let end = self.path.last().copied().unwrap_or(self.goal);
        geom::dist(b.p, end) <= nd().arrive_cells * nd().cell_m
    }

    /// the intent this tick, or None when arrived or given up
    pub fn intent(&mut self, b: &Body, nav: &mut Nav, dt: f64, rng: &mut Rng) -> Option<Intent> {
        let d = def();
        if self.failed || self.arrived(b) {
            return None;
        }
        self.since += dt;
        if self.since >= d.replan_s {
            // measure 3D progress so vertical climbing does not look XY-stuck
            let moved = if self.mark[0] != f64::MAX { geom::dist(b.p, self.mark).hypot(b.z - self.mark_z) } else { f64::INFINITY };
            let stuck = moved < d.stuck_m && !matches!(b.mode, super::Mode::Air | super::Mode::Recover { .. });
            if stuck {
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
            self.mark_z = b.z;
            self.since = 0.0;
            // plan at the start and again when stuck (a path stays good while the body moves along it)
            if self.path.is_empty() || stuck {
                let Some(mut p) = nav.path(b, b.p, self.goal) else {
                    self.failed = true;
                    return None;
                };
                // a person going indoors walks the last steps through the door to the goal itself
                if b.t.person && nav.cell_at(self.goal).is_some_and(|c| nav.cells[c].flags & BUILDING != 0) {
                    p.push(self.goal);
                }
                self.path = p;
                self.next = 0;
            }
        }
        if self.sidestep > 0.0 && !matches!(b.mode, super::Mode::Climb { .. }) {
            self.sidestep -= dt;
            return Some(Intent { dir: self.side, gait: Some(self.gait), jump: false, drop: false, enter: false });
        }
        let reach = nd().cell_m;
        while self.next + 1 < self.path.len() {
            let wp = self.path[self.next];
            let is_obs = nav.cell_at(wp).is_some_and(|c| nav.obstacle(b, c));
            let r = if is_obs { reach * 0.4 } else { reach };
            if geom::dist(b.p, wp) < r {
                self.next += 1;
            } else {
                break;
            }
        }
        let to = *self.path.get(self.next)?;
        let dir = geom::norm(geom::sub(to, b.p));
        let ahead = geom::add(b.p, geom::mul(dir, b.t.radius + reach * 0.75));
        let jump = nav.cell_at(to).is_some_and(|c| nav.obstacle(b, c))
            || nav.cell_at(ahead).is_some_and(|c| nav.low_obstacle(b, c));
        let enter = b.t.person && nav.cell_at(self.goal).is_some_and(|c| nav.cells[c].flags & BUILDING != 0);
        Some(Intent { dir, gait: Some(self.gait), jump, drop: false, enter })
    }
}
