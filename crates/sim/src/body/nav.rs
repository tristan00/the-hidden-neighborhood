use super::solids::{Form, Owner, Solids};
use super::{def, Body, Gait, Intent};
use crate::geom::{self, Pt};
use crate::replay::rng::Rng;
use serde::Deserialize;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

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
    pub pocket_cells: usize,
}

fn squeeze_q(squeeze: f64) -> u16 {
    ((squeeze.max(0.0) / SQUEEZE_STEP_M) - 1e-6).max(0.0).ceil().min(u16::MAX as f64) as u16
}

fn squeeze_lim_q(q: u16) -> f32 {
    (q as f64 * SQUEEZE_STEP_M - 1e-4) as f32
}

fn squeeze_lim(squeeze: f64) -> f32 {
    squeeze_lim_q(squeeze_q(squeeze))
}

const SQUEEZE_STEP_M: f64 = 0.01;

pub fn nd() -> &'static NavDef {
    &def().nav
}

const BUILDING: u8 = 1;
const DOOR: u8 = 1 << 1;
const GATE: u8 = 1 << 2;
const WATER: u8 = 1 << 3;
const PORTAL: u8 = 1 << 4;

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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct PassKey {
    gmask: u32,
    swim: bool,
    person: bool,
    max_top_q: u16,
    squeeze_q: u16,
}

pub struct Nav {
    cell: f64,
    inv_cell: f64,
    origin: Pt,
    n: [usize; 2],
    cells: Vec<Cell>,
    non_plain_sum: Vec<u32>,
    grips: Vec<String>,
    portals: HashMap<usize, Vec<(usize, f32, f32)>>,
    comps: HashMap<PassKey, (Vec<u16>, u16, Vec<u32>)>,
    search: Vec<SearchNode>,
    gen: u32,
    open: BinaryHeap<Open>,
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
            non_plain_sum: Vec::new(),
            grips: vec!["none".into()],
            portals: HashMap::new(),
            comps: HashMap::new(),
            search: vec![SearchNode { g: 0.0, parent: 0, stamp: 0 }; len],
            gen: 0,
            open: BinaryHeap::new(),
        };
        let mut hole_gap = vec![0.0f32; len];
        let apply_cell = |cells: &mut [Cell], hgap: &mut [f32], c: usize, ground: f32, s_base: f32, s_top: f32, s_gap: f32, gi: u8, is_building: bool, is_gate: bool, is_barrier: bool| {
            if s_base > ground + 1.8 {
                return;
            }
            if is_barrier && s_base > ground + 0.04 && s_gap > 0.0 {
                hgap[c] = hgap[c].max(s_gap);
            }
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
            if s.building.is_some()
                || matches!(
                    s.owner,
                    Owner::Wire(_) | Owner::FloorSlab(..) | Owner::InnerWall(..) | Owner::Stair(..) | Owner::Furniture(..) | Owner::Steps(_)
                )
            {
                continue;
            }
            if matches!(s.owner, Owner::Bridge(_)) && s.slope.is_some() {
                continue;
            }
            let mid_pt = [(s.bb[0] + s.bb[2]) * 0.5, (s.bb[1] + s.bb[3]) * 0.5];
            let mid_g = w.ground(mid_pt);
            if s.base > mid_g + 1.8 {
                continue;
            }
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
            let is_barrier = matches!(s.owner, Owner::Barrier(_));
            let s_base = s.base as f32;
            let s_top = s.top as f32;
            let s_gap = if matches!(s.owner, Owner::Porch(_)) && s.base > mid_g + 0.25 {
                (s.base - mid_g) as f32
            } else {
                s.gap as f32
            };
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
                            apply_cell(&mut nav.cells, &mut hole_gap, row + i, ground, s_base, s_top, s_gap, gi, is_building, is_gate, is_barrier);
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
                        apply_cell(&mut nav.cells, &mut hole_gap, c, ground, s_base, s_top, s_gap, gi, is_building, is_gate, is_barrier);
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
                        apply_cell(&mut nav.cells, &mut hole_gap, c, ground, s_base, s_top, s_gap, gi, is_building, is_gate, is_barrier);
                    }
                }
                Form::Rect { c, u, half } => {
                    cells.clear();
                    let v = geom::perp(*u);
                    nav.each_cell([s.bb[0], s.bb[1]], [s.bb[2], s.bb[3]], |ci, p| {
                        let rel = geom::sub(p, *c);
                        if geom::dot(rel, *u).abs() <= half[0] + cell * 0.35 && geom::dot(rel, v).abs() <= half[1] + cell * 0.35 {
                            cells.push(ci);
                        }
                    });
                    for &ci in &cells {
                        let ground = w.ground(nav.centre(ci)) as f32;
                        apply_cell(&mut nav.cells, &mut hole_gap, ci, ground, s_base, s_top, s_gap, gi, is_building, is_gate, is_barrier);
                    }
                }
            }
            for (d, _) in &s.doors {
                if let Some(c) = nav.cell_at(*d) {
                    nav.cells[c].flags |= DOOR;
                }
            }
        }
        for c in 0..len {
            if hole_gap[c] > 0.0 {
                nav.cells[c].gap = nav.cells[c].gap.max(hole_gap[c]);
            }
        }
        for ps in &w.passages {
            let perp = geom::perp(ps.dir);
            let lo = [ps.a[0].min(ps.b[0]) - ps.half_width, ps.a[1].min(ps.b[1]) - ps.half_width];
            let hi = [ps.a[0].max(ps.b[0]) + ps.half_width, ps.a[1].max(ps.b[1]) + ps.half_width];
            let mut clear_cells = Vec::new();
            nav.each_cell(lo, hi, |c, p| {
                let rel = geom::sub(p, ps.a);
                let s = geom::dot(rel, ps.dir);
                let lat = geom::dot(rel, perp).abs();
                if s >= -cell && s <= ps.len + cell && lat <= ps.half_width + cell * 0.25 {
                    clear_cells.push(c);
                }
            });
            for c in clear_cells {
                nav.cells[c].flags &= !BUILDING;
                nav.cells[c].top = 0.0;
                nav.cells[c].gap = f32::INFINITY;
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
        for up in &w.underpasses {
            let perp = geom::perp(up.dir);
            let lo = [up.a[0].min(up.b[0]) - up.half_width, up.a[1].min(up.b[1]) - up.half_width];
            let hi = [up.a[0].max(up.b[0]) + up.half_width, up.a[1].max(up.b[1]) + up.half_width];
            let mut dry = Vec::new();
            nav.each_cell(lo, hi, |c, p| {
                let rel = geom::sub(p, up.a);
                let s = geom::dot(rel, up.dir);
                let lat = geom::dot(rel, perp).abs();
                if s >= -cell && s <= up.len + cell && lat <= up.half_width {
                    dry.push(c);
                }
            });
            for c in dry {
                nav.cells[c].flags &= !WATER;
                nav.cells[c].top = 0.0;
            }
        }
        if !w.drain_nodes.is_empty() && !w.drain_pipes.is_empty() {
            let nn = w.drain_nodes.len();
            let mut adj: Vec<Vec<(usize, f64, f64)>> = vec![vec![]; nn];
            for dp in &w.drain_pipes {
                if dp.a < nn && dp.b < nn {
                    let l = geom::dist(w.drain_nodes[dp.a].chamber_pos(), w.drain_nodes[dp.b].chamber_pos()).max(0.5);
                    let diam = dp.radius * 2.0;
                    adj[dp.a].push((dp.b, l, diam));
                    adj[dp.b].push((dp.a, l, diam));
                }
            }
            for src in 0..nn {
                let ns = &w.drain_nodes[src];
                if !ns.is_open_portal() {
                    continue;
                }
                let Some(sc) = nav.cell_at(ns.p) else { continue };
                let s_ap = ns.aperture_w.min(ns.aperture_h);
                let mut dist_m = vec![f64::INFINITY; nn];
                let mut bottle = vec![0.0f64; nn];
                let mut q: Vec<(usize, f64, f64)> = vec![(src, 0.0, s_ap)];
                dist_m[src] = 0.0;
                bottle[src] = s_ap;
                while let Some((u, du, bu)) = q.pop() {
                    if du > dist_m[u] + 1e-6 {
                        continue;
                    }
                    for &(v, l, diam) in &adj[u] {
                        let nd = du + l;
                        let nb = bu.min(diam);
                        if nb > 0.01 && (nd < dist_m[v] || nb > bottle[v] + 0.02) {
                            if nd < dist_m[v] {
                                dist_m[v] = nd;
                            }
                            if nb > bottle[v] {
                                bottle[v] = nb;
                            }
                            q.push((v, nd, nb));
                        }
                    }
                }
                for dst in 0..nn {
                    if dst == src || !dist_m[dst].is_finite() {
                        continue;
                    }
                    let nd_node = &w.drain_nodes[dst];
                    if !nd_node.is_open_portal() {
                        continue;
                    }
                    let Some(dc) = nav.cell_at(nd_node.p) else { continue };
                    if dc == sc {
                        continue;
                    }
                    let cap = bottle[dst].min(nd_node.aperture_w.min(nd_node.aperture_h));
                    if cap > 0.01 {
                        let cost_cells = (dist_m[dst] / cell).max(1.0) as f32 * 1.15;
                        nav.portals.entry(sc).or_default().push((dc, cost_cells, cap as f32));
                        nav.cells[sc].flags |= PORTAL;
                    }
                }
            }
        }
        let pw = side + 1;
        let mut psum = vec![0u32; pw * (side + 1)];
        for j in 0..side {
            let mut row_acc = 0u32;
            let crow = j * side;
            let prev = j * pw;
            let cur = (j + 1) * pw;
            for i in 0..side {
                let c = nav.cells[crow + i];
                if !((c.flags & !PORTAL) == 0 && c.top == 0.0) {
                    row_acc += 1;
                }
                psum[cur + i + 1] = psum[prev + i + 1] + row_acc;
            }
        }
        nav.non_plain_sum = psum;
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
        let f = cell.flags & !PORTAL;
        if f == 0 && cell.top == 0.0 {
            return Some(1.0);
        }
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
        if cell.gap >= squeeze_lim(t.squeeze) {
            return Some(d.squeeze as f32);
        }
        if can_grip {
            return Some((d.climb_per_m * top) as f32);
        }
        (!t.person && top <= t.reach_top).then_some(d.jump as f32)
    }

    pub fn cost(&self, b: &Body, c: usize) -> Option<f32> {
        self.cost_masked(b, self.grip_mask(b), nd(), c)
    }

    pub fn obstacle(&self, b: &Body, c: usize) -> bool {
        let cell = self.cells[c];
        (cell.top as f64) > b.t.step_up && cell.gap < squeeze_lim(b.t.squeeze) && !(b.t.person && cell.flags & (GATE | DOOR) != 0)
    }

    pub fn reach(&self, b: &Body, from: Pt) -> Vec<bool> {
        let mut seen = vec![false; self.cells.len()];
        for c in self.reach_within(b, from, f64::INFINITY) {
            seen[c] = true;
        }
        seen
    }

    pub fn reach_within(&self, b: &Body, from: Pt, radius: f64) -> Vec<usize> {
        let d = nd();
        let gmask = self.grip_mask(b);
        let Some(s) = self.cell_at(from).and_then(|c| self.open_near_masked(b, gmask, d, c, from)) else { return vec![] };
        let nx = self.n[0] as i64;
        let ny = self.n[1] as i64;
        let nx_u = self.n[0];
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

    #[inline]
    fn on_top_masked(&self, b: &Body, gmask: u32, d: &NavDef, on_top: bool, c: usize, k: usize) -> Option<f32> {
        if !on_top {
            return None;
        }
        let blocked = |x: usize| self.cost_masked(b, gmask, d, x).is_none() && self.cells[x].flags & WATER == 0;
        (blocked(c) && blocked(k)).then_some(d.roof as f32)
    }

    fn open_near_masked(&self, b: &Body, gmask: u32, d: &NavDef, c: usize, p: Pt) -> Option<usize> {
        if self.cost_masked(b, gmask, d, c).is_some() {
            return Some(c);
        }
        let r = (d.snap_m / self.cell).ceil() as i64;
        let max_d2 = (d.snap_m + self.cell).powi(2);
        let (nx, ny) = (self.n[0] as i64, self.n[1] as i64);
        let (ci, cj) = ((c % self.n[0]) as i64, (c / self.n[0]) as i64);
        let mut best: Option<(f64, usize)> = None;
        for dj in -r..=r {
            let j = cj + dj;
            if j < 0 || j >= ny {
                continue;
            }
            let cy = self.origin[1] + (j as f64 + 0.5) * self.cell;
            let dy = cy - p[1];
            let row = (j * nx) as usize;
            for di in -r..=r {
                let i = ci + di;
                if i < 0 || i >= nx {
                    continue;
                }
                let cx = self.origin[0] + (i as f64 + 0.5) * self.cell;
                let dx = cx - p[0];
                let d2 = dx * dx + dy * dy;
                if d2 <= max_d2 && best.is_none_or(|(bd, _)| d2 < bd) {
                    let k = row + i as usize;
                    if self.cost_masked(b, gmask, d, k).is_some() {
                        best = Some((d2, k));
                    }
                }
            }
        }
        best.map(|(_, k)| k)
    }

    fn main_near_masked(&mut self, b: &Body, gmask: u32, d: &NavDef, p: Pt, max_m: f64) -> Option<usize> {
        let c = self.cell_at(p)?;
        let key = self.ensure_components(b, gmask);
        let main = self.comps[&key].1;
        if main == 0 {
            return None;
        }
        let r = (max_m / self.cell).ceil() as i64;
        let max_d2 = (max_m + self.cell * 0.5).powi(2);
        let (nx, ny) = (self.n[0] as i64, self.n[1] as i64);
        let (ci, cj) = ((c % self.n[0]) as i64, (c / self.n[0]) as i64);
        let mut best: Option<(f64, usize)> = None;
        for dj in -r..=r {
            let j = cj + dj;
            if j < 0 || j >= ny {
                continue;
            }
            for di in -r..=r {
                let i = ci + di;
                if i < 0 || i >= nx {
                    continue;
                }
                let k = (j * nx + i) as usize;
                let q = self.centre(k);
                let d2 = (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2);
                if d2 <= max_d2 && best.is_none_or(|(bd, _)| d2 < bd) && self.comps[&key].0[k] == main && self.cost_masked(b, gmask, d, k).is_some() {
                    best = Some((d2, k));
                }
            }
        }
        best.map(|(_, k)| k)
    }

    fn start_masked(&mut self, b: &Body, gmask: u32, d: &NavDef, c: usize, p: Pt) -> Option<usize> {
        let open = self.cost_masked(b, gmask, d, c).is_some();
        if open {
            let key = self.ensure_components(b, gmask);
            let (comp, main, sizes) = &self.comps[&key];
            let id = comp[c];
            if id == *main || sizes.get(id as usize).is_none_or(|&n| n as usize >= d.pocket_cells) {
                return Some(c);
            }
        }
        self.main_near_masked(b, gmask, d, p, d.snap_m).or_else(|| if open { Some(c) } else { self.open_near_masked(b, gmask, d, c, p) })
    }

    pub fn snap_main(&mut self, b: &Body, p: Pt, max_m: f64) -> Option<Pt> {
        let d = nd();
        let gmask = self.grip_mask(b);
        self.main_near_masked(b, gmask, d, p, max_m).map(|k| self.centre(k))
    }

    pub fn snap(&self, b: &Body, p: Pt) -> Option<Pt> {
        let d = nd();
        let gmask = self.grip_mask(b);
        let c = self.cell_at(p)?;
        self.open_near_masked(b, gmask, d, c, p).map(|k| self.centre(k))
    }

    #[inline]
    fn pass_key(b: &Body, gmask: u32) -> PassKey {
        let max_top = if b.t.person { b.t.step_up } else { b.t.step_up.max(b.t.reach_top) }.max(0.0);
        let max_top_q = (max_top / 0.10).ceil().min(u16::MAX as f64) as u16;
        let squeeze_q = squeeze_q(b.t.squeeze);
        PassKey { gmask, swim: b.t.swim, person: b.t.person, max_top_q, squeeze_q }
    }

    #[inline]
    fn passable_key(&self, key: PassKey, c: usize) -> bool {
        let cell = self.cells[c];
        let f = cell.flags & !PORTAL;
        if f == 0 && cell.top == 0.0 {
            return true;
        }
        let can_grip = (key.gmask & (1u32 << (cell.grip & 31))) != 0;
        if f & WATER != 0 {
            return key.swim;
        }
        if f & BUILDING != 0 {
            return can_grip;
        }
        let top_lim = key.max_top_q as f32 * 0.10;
        let squeeze_lim = squeeze_lim_q(key.squeeze_q);
        cell.top <= top_lim || (key.person && f & GATE != 0) || cell.gap >= squeeze_lim || can_grip
    }

    fn ensure_components(&mut self, b: &Body, gmask: u32) -> PassKey {
        let key = Self::pass_key(b, gmask);
        if self.comps.contains_key(&key) {
            return key;
        }
        let nx = self.n[0];
        let ny = self.n[1];
        let len = nx * ny;
        let mut comp = vec![0u16; len];
        let mut queue: Vec<u32> = Vec::with_capacity(4096);
        let mut next_id = 1u16;
        let mut best_id = 0u16;
        let mut best_count = 0usize;
        let mut sizes: Vec<u32> = vec![0];
        let has_portals = !self.portals.is_empty();
        let sq = squeeze_lim_q(key.squeeze_q);
        for start in 0..len {
            if comp[start] != 0 || !self.passable_key(key, start) {
                continue;
            }
            let id = next_id;
            if next_id < u16::MAX {
                next_id += 1;
            }
            comp[start] = id;
            queue.clear();
            queue.push(start as u32);
            let mut head = 0usize;
            while head < queue.len() {
                let c = queue[head] as usize;
                head += 1;
                let j = c / nx;
                let i = c - j * nx;
                if i + 1 < nx {
                    let k = c + 1;
                    if comp[k] == 0 && self.passable_key(key, k) {
                        comp[k] = id;
                        queue.push(k as u32);
                    }
                }
                if i > 0 {
                    let k = c - 1;
                    if comp[k] == 0 && self.passable_key(key, k) {
                        comp[k] = id;
                        queue.push(k as u32);
                    }
                }
                if j + 1 < ny {
                    let k = c + nx;
                    if comp[k] == 0 && self.passable_key(key, k) {
                        comp[k] = id;
                        queue.push(k as u32);
                    }
                }
                if j > 0 {
                    let k = c - nx;
                    if comp[k] == 0 && self.passable_key(key, k) {
                        comp[k] = id;
                        queue.push(k as u32);
                    }
                }
                if has_portals && (self.cells[c].flags & PORTAL) != 0 {
                    if let Some(edges) = self.portals.get(&c) {
                        for &(dst, _, cap) in edges {
                            if sq <= cap + 1e-3 && comp[dst] == 0 && self.passable_key(key, dst) {
                                comp[dst] = id;
                                queue.push(dst as u32);
                            }
                        }
                    }
                }
            }
            if sizes.len() <= id as usize {
                sizes.resize(id as usize + 1, 0);
            }
            sizes[id as usize] = sizes[id as usize].saturating_add(queue.len() as u32);
            if id != u16::MAX && queue.len() > best_count {
                best_count = queue.len();
                best_id = id;
            }
        }
        self.comps.insert(key, (comp, best_id, sizes));
        key
    }

    pub fn in_main_component(&mut self, b: &Body, p: Pt) -> bool {
        let d = nd();
        let gmask = self.grip_mask(b);
        let Some(c) = self.cell_at(p) else { return false };
        if self.cost_masked(b, gmask, d, c).is_none() {
            return false;
        }
        let key = self.ensure_components(b, gmask);
        let (comp, main_id, _) = &self.comps[&key];
        *main_id != 0 && comp[c] == *main_id
    }

    pub fn can_reach(&mut self, b: &Body, a: Pt, goal: Pt) -> bool {
        let d = nd();
        let gmask = self.grip_mask(b);
        let Some(raw_s) = self.cell_at(a) else { return false };
        let s = if b.on.is_none() {
            self.start_masked(b, gmask, d, raw_s, a).unwrap_or(raw_s)
        } else {
            raw_s
        };
        let Some(t) = self.cell_at(goal).and_then(|c| self.open_near_masked(b, gmask, d, c, goal)) else { return false };
        if self.cost_masked(b, gmask, d, s).is_none() {
            return true;
        }
        let key = self.ensure_components(b, gmask);
        let (comp, _, _) = &self.comps[&key];
        let cs = comp[s];
        let ct = comp[t];
        cs != 0 && (cs == ct || (cs == u16::MAX && ct == u16::MAX))
    }

    pub fn sample_reachable(&mut self, b: &Body, from: Pt, radius: f64, count: usize, rng: &mut Rng) -> Vec<Pt> {
        let d = nd();
        let gmask = self.grip_mask(b);
        let Some(s) = self.cell_at(from).and_then(|c| self.start_masked(b, gmask, d, c, from)) else { return vec![] };
        let key = self.ensure_components(b, gmask);
        let (comp, _, _) = &self.comps[&key];
        let cs = comp[s];
        if cs == 0 {
            return vec![];
        }
        let nx = self.n[0];
        let ny = self.n[1];
        let i0 = (((from[0] - radius - self.origin[0]) * self.inv_cell).floor().max(0.0) as usize).min(nx - 1);
        let j0 = (((from[1] - radius - self.origin[1]) * self.inv_cell).floor().max(0.0) as usize).min(ny - 1);
        let i1 = (((from[0] + radius - self.origin[0]) * self.inv_cell).floor().max(0.0) as usize).min(nx - 1);
        let j1 = (((from[1] + radius - self.origin[1]) * self.inv_cell).floor().max(0.0) as usize).min(ny - 1);
        let wi = i1 - i0 + 1;
        let wj = j1 - j0 + 1;
        let r2 = radius * radius;
        let mut out = Vec::with_capacity(count);
        for _ in 0..(count * 16) {
            let i = i0 + rng.below(wi);
            let j = j0 + rng.below(wj);
            let k = j * nx + i;
            if comp[k] != cs || self.cost_masked(b, gmask, d, k).is_none() {
                continue;
            }
            let p = [self.origin[0] + (i as f64 + 0.5) * self.cell, self.origin[1] + (j as f64 + 0.5) * self.cell];
            let dx = p[0] - from[0];
            let dy = p[1] - from[1];
            if dx * dx + dy * dy <= r2 {
                out.push(p);
                if out.len() == count {
                    return out;
                }
            }
        }
        if out.is_empty() {
            let cells = self.reach_within(b, from, radius);
            if !cells.is_empty() {
                for _ in 0..count {
                    out.push(self.centre(cells[rng.below(cells.len())]));
                }
            }
        }
        out
    }

    pub fn path(&mut self, b: &Body, a: Pt, goal: Pt) -> Option<Vec<Pt>> {
        let d = nd();
        let gmask = self.grip_mask(b);
        let raw_s = self.cell_at(a)?;
        let s = if b.on.is_none() {
            self.start_masked(b, gmask, d, raw_s, a).unwrap_or(raw_s)
        } else {
            raw_s
        };
        let t = self.open_near_masked(b, gmask, d, self.cell_at(goal)?, goal)?;
        let on_top = self.cost_masked(b, gmask, d, s).is_none();
        let end = if self.cell_at(goal) == Some(t) { goal } else { self.centre(t) };
        if !on_top && self.plain_masked(b, gmask, d, a, end) {
            return Some(vec![end]);
        }
        if !on_top {
            let key = self.ensure_components(b, gmask);
            let (comp, _, _) = &self.comps[&key];
            let cs = comp[s];
            let ct = comp[t];
            if cs == 0 || ct == 0 || (cs != ct && !(cs == u16::MAX && ct == u16::MAX)) {
                return None;
            }
        }
        if self.gen >= u32::MAX - 1 {
            for sn in &mut self.search {
                sn.stamp = 0;
            }
            self.gen = 1;
        } else {
            self.gen += 1;
        }
        let gen = self.gen;
        let mut open = std::mem::take(&mut self.open);
        open.clear();
        let nx_u = self.n[0];
        let nx = nx_u as i64;
        let ny = self.n[1] as i64;
        let (tx, ty) = ((t % nx_u) as f32, (t / nx_u) as f32);
        let h_xy = |x: f32, y: f32| {
            let (dx, dy) = ((x - tx).abs(), (y - ty).abs());
            (dx.max(dy) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dy)) * 1.35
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
            let cj = (c / nx_u) as i64;
            let ci = (c - cj as usize * nx_u) as i64;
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
            if (self.cells[c].flags & PORTAL) != 0 {
                if let Some(edges) = self.portals.get(&c) {
                    let sq = b.t.squeeze as f32;
                    for &(dst, pcost, cap) in edges {
                        if sq <= cap + 1e-3 {
                            let g = cur_g + pcost;
                            let sn = &mut self.search[dst];
                            if sn.stamp != gen || g < sn.g {
                                sn.stamp = gen;
                                sn.g = g;
                                sn.parent = c as u32;
                                let (pi, pj) = ((dst % nx_u) as f32, (dst / nx_u) as f32);
                                open.push(Open(g + h_xy(pi, pj), g, dst as u32));
                            }
                        }
                    }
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
        Some(self.pull_masked(b, gmask, d, &cells, end))
    }

    fn pull_masked(&self, b: &Body, gmask: u32, d: &NavDef, cells: &[usize], goal: Pt) -> Vec<Pt> {
        let mut out = vec![];
        let mut from = 0;
        let mut i = 1;
        while i < cells.len() {
            let portal_jump = geom::dist(self.centre(cells[i - 1]), self.centre(cells[i])) > self.cell * 2.5;
            let plain = !portal_jump && !self.obstacle(b, cells[i]) && self.plain_masked(b, gmask, d, self.centre(cells[from]), self.centre(cells[i]));
            if !plain {
                out.push(self.centre(cells[i - 1]));
                from = i - 1;
                if portal_jump || self.obstacle(b, cells[i]) {
                    out.push(self.centre(cells[i]));
                    from = i;
                }
            }
            i += 1;
        }
        out.push(goal);
        out
    }

    fn plain_masked(&self, b: &Body, gmask: u32, d: &NavDef, a: Pt, c: Pt) -> bool {
        let inv_cell = self.inv_cell;
        let (ox, oy) = (self.origin[0], self.origin[1]);
        let (nx, ny) = (self.n[0], self.n[1]);
        let r = b.t.radius;
        let x0f = ((a[0].min(c[0]) - r - ox) * inv_cell).floor();
        let y0f = ((a[1].min(c[1]) - r - oy) * inv_cell).floor();
        let x1f = ((a[0].max(c[0]) + r - ox) * inv_cell).floor();
        let y1f = ((a[1].max(c[1]) + r - oy) * inv_cell).floor();
        if x0f >= 0.0 && y0f >= 0.0 && (x1f as usize) < nx && (y1f as usize) < ny {
            let (i0, j0, i1, j1) = (x0f as usize, y0f as usize, x1f as usize + 1, y1f as usize + 1);
            let pw = nx + 1;
            let count = self.non_plain_sum[j1 * pw + i1] + self.non_plain_sum[j0 * pw + i0]
                - self.non_plain_sum[j0 * pw + i1]
                - self.non_plain_sum[j1 * pw + i0];
            if count == 0 {
                return true;
            }
        }
        let dx = c[0] - a[0];
        let dy = c[1] - a[1];
        let dist = dx.hypot(dy);
        let k = (dist / (self.cell * 0.5)).ceil().max(1.0) as usize;
        let inv_k = 1.0 / k as f64;
        let (sx, sy) = if dist > 0.0 { (-dy / dist * r, dx / dist * r) } else { (0.0, 0.0) };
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

const LEAP_AHEAD_M: f64 = 1.4;
const LEAP_SLOW_M: f64 = 3.0;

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
    pub(crate) tries: u32,
    pub failed: bool,
    pub leap: Option<(Pt, Pt)>,
}

impl Walker {
    pub fn new(goal: Pt, gait: Gait) -> Walker {
        Walker { goal, gait, path: vec![], next: 0, since: f64::INFINITY, mark: [f64::MAX; 2], mark_z: 0.0, sidestep: 0.0, side: [0.0; 2], tries: 0, failed: false, leap: None }
    }

    pub fn with_path(goal: Pt, gait: Gait, path: Vec<Pt>) -> Walker {
        Walker { goal, gait, path, next: 0, since: f64::INFINITY, mark: [f64::MAX; 2], mark_z: 0.0, sidestep: 0.0, side: [0.0; 2], tries: 0, failed: false, leap: None }
    }

    pub fn arrived(&self, b: &Body) -> bool {
        let end = self.path.last().copied().unwrap_or(self.goal);
        geom::dist(b.p, end) <= nd().arrive_cells * nd().cell_m
    }

    pub fn retarget(&mut self, b: &Body, goal: Pt, gait: Gait) {
        let drifted = self.path.last().is_some_and(|&end| geom::dist(end, goal) > 2.5);
        if self.arrived(b) || drifted {
            *self = Walker::new(goal, gait);
        } else {
            self.goal = goal;
            self.gait = gait;
        }
    }

    pub fn intent(&mut self, b: &Body, nav: &mut Nav, dt: f64, rng: &mut Rng) -> Option<Intent> {
        let d = def();
        if self.failed || self.arrived(b) {
            return None;
        }
        self.since += dt;
        if self.since >= d.replan_s {
            let moved = if self.mark[0] != f64::MAX { geom::dist(b.p, self.mark).hypot(b.z - self.mark_z) } else { f64::INFINITY };
            let stuck = moved < d.stuck_m && !matches!(b.mode, super::Mode::Air | super::Mode::Recover { .. });
            if stuck {
                self.tries += 1;
                if self.tries > d.sidesteps {
                    self.failed = true;
                    return None;
                }
                let wp = self.path.get(self.next).copied().unwrap_or(self.goal);
                let ahead = geom::norm(geom::sub(wp, b.p));
                let sign = if (self.tries % 2 == 0) ^ rng.chance(0.5) { 1.0 } else { -1.0 };
                let perp = geom::mul(geom::perp(ahead), sign);
                self.side = if self.tries >= 3 { geom::norm(geom::sub(perp, geom::mul(ahead, 0.6))) } else { perp };
                self.sidestep = d.replan_s * 0.5;
            }
            self.mark = b.p;
            self.mark_z = b.z;
            self.since = 0.0;
            if self.path.is_empty() || stuck {
                let Some(mut p) = nav.path(b, b.p, self.goal) else {
                    self.failed = true;
                    return None;
                };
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
        let nose = geom::add(b.p, geom::mul(dir, b.t.radius + 0.1));
        let ahead = geom::add(b.p, geom::mul(dir, b.t.radius + reach * 0.75));
        let jumpable = |c: usize| -> bool {
            let cell = nav.cells[c];
            cell.flags & BUILDING == 0 && (cell.top as f64) <= b.t.reach_top && nav.obstacle(b, c)
        };
        let on_ground = matches!(b.mode, crate::body::Mode::Ground);
        let jump = on_ground
            && (nav.cell_at(to).is_some_and(jumpable)
                || nav.cell_at(nose).is_some_and(jumpable)
                || nav.cell_at(ahead).is_some_and(jumpable));
        let enter = b.t.person && nav.cell_at(self.goal).is_some_and(|c| nav.cells[c].flags & BUILDING != 0);
        let to_leap = self.leap.map(|(a, e)| geom::sub(geom::seg_closest(b.p, a, e).0, b.p)).filter(|v| geom::dot(*v, dir) > 0.0).map(geom::len);
        let leap = on_ground && to_leap.is_some_and(|d| d <= b.t.radius + LEAP_AHEAD_M);
        let gait = if to_leap.is_some_and(|d| d <= LEAP_SLOW_M) && self.gait == Gait::Run { Gait::Walk } else { self.gait };
        if self.leap.is_some_and(|(a, e)| geom::seg_cross(b.p, self.goal, a, e).is_none()) {
            self.leap = None;
        }
        Some(Intent { dir, gait: Some(gait), jump: jump || leap, drop: false, enter })
    }
}
