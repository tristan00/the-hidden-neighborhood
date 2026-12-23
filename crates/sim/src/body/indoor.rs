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
    pub open_under: BTreeMap<String, f64>,
    pub furniture_radius: f64,
}

pub struct Floor {
    origin: Pt,
    n: [usize; 2],
    cell: f64,
    free: Vec<bool>,
    tight: Vec<bool>,
    comp: Vec<u16>,
    pub stairs: Vec<(Pt, Pt, usize)>,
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
    pub fn new(level: &Level, radius: f64, height: f64) -> Option<Floor> {
        let d = &def().indoor;
        let rings: Vec<Vec<Pt>> = level.outline.iter().map(|r| geom::open_ring(r)).filter(|r| r.len() >= 3).collect();
        let outer = rings.first()?;
        let (lo, hi) = geom::bbox(outer.iter());
        let area = (hi[0] - lo[0]).max(0.0) * (hi[1] - lo[1]).max(0.0);
        let cell = d.cell_m.max((area / 16_384.0).sqrt());
        let nx = ((hi[0] - lo[0]) / cell).ceil() as usize + 1;
        let ny = ((hi[1] - lo[1]) / cell).ceil() as usize + 1;
        let len = nx * ny;
        let mut free = vec![false; len];
        let mut tight = vec![false; len];
        let mut xs: Vec<f64> = Vec::new();
        for j in 0..ny {
            let y = lo[1] + j as f64 * cell;
            xs.clear();
            for ring in &rings {
                let m = ring.len();
                for k in 0..m {
                    let (a, b) = (ring[k], ring[(k + 1) % m]);
                    if (a[1] > y) != (b[1] > y) {
                        xs.push((b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0]);
                    }
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            let row = j * nx;
            for pr in xs.chunks(2) {
                if pr.len() < 2 {
                    continue;
                }
                let i0 = ((pr[0] - lo[0]) / cell).ceil().max(0.0) as usize;
                let i1 = (((pr[1] - lo[0]) / cell).floor() as i64).min(nx as i64 - 1);
                if i1 < 0 || i0 > i1 as usize {
                    continue;
                }
                for i in i0..=(i1 as usize) {
                    let x = lo[0] + i as f64 * cell;
                    if x < pr[1] {
                        free[row + i] = true;
                    }
                }
            }
        }
        let clamp_i = |v: f64| ((v - lo[0]) / cell).floor().max(0.0).min((nx - 1) as f64) as usize;
        let clamp_i_hi = |v: f64| ((v - lo[0]) / cell).ceil().max(0.0).min((nx - 1) as f64) as usize;
        let clamp_j = |v: f64| ((v - lo[1]) / cell).floor().max(0.0).min((ny - 1) as f64) as usize;
        let clamp_j_hi = |v: f64| ((v - lo[1]) / cell).ceil().max(0.0).min((ny - 1) as f64) as usize;
        let doors: Vec<(Pt, f64)> = level.doors.iter().map(|o| (o.p, (o.width * 0.5) * (o.width * 0.5))).collect();
        let in_door = |p: Pt| {
            doors.iter().any(|&(dp, hw2)| {
                let dx = dp[0] - p[0];
                let dy = dp[1] - p[1];
                dx * dx + dy * dy <= hw2
            })
        };
        for w in &level.walls {
            let r_free = radius + w.thickness * 0.5;
            let r_tight = radius + cell + w.thickness * 0.5;
            for s in w.line.windows(2) {
                let i0 = clamp_i(s[0][0].min(s[1][0]) - r_tight);
                let i1 = clamp_i_hi(s[0][0].max(s[1][0]) + r_tight);
                let j0 = clamp_j(s[0][1].min(s[1][1]) - r_tight);
                let j1 = clamp_j_hi(s[0][1].max(s[1][1]) + r_tight);
                for j in j0..=j1 {
                    let y = lo[1] + j as f64 * cell;
                    let row = j * nx;
                    for i in i0..=i1 {
                        let c = row + i;
                        if !free[c] {
                            continue;
                        }
                        let p = [lo[0] + i as f64 * cell, y];
                        let dist = geom::dist(p, geom::seg_closest(p, s[0], s[1]).0);
                        if dist <= r_tight && !in_door(p) {
                            if dist <= r_free {
                                free[c] = false;
                            } else {
                                tight[c] = true;
                            }
                        }
                    }
                }
            }
        }
        let f_free = radius + d.furniture_radius;
        let f_tight = radius + cell + d.furniture_radius;
        let f_free2 = f_free * f_free;
        let f_tight2 = f_tight * f_tight;
        for o in &level.furniture {
            if d.open_under.get(&o.kind).is_some_and(|clear| *clear >= height) {
                continue;
            }
            let i0 = clamp_i(o.p[0] - f_tight);
            let i1 = clamp_i_hi(o.p[0] + f_tight);
            let j0 = clamp_j(o.p[1] - f_tight);
            let j1 = clamp_j_hi(o.p[1] + f_tight);
            for j in j0..=j1 {
                let dy = o.p[1] - (lo[1] + j as f64 * cell);
                let dy2 = dy * dy;
                let row = j * nx;
                for i in i0..=i1 {
                    let c = row + i;
                    if !free[c] {
                        continue;
                    }
                    let dx = o.p[0] - (lo[0] + i as f64 * cell);
                    let d2 = dx * dx + dy2;
                    if d2 <= f_free2 {
                        free[c] = false;
                    } else if d2 <= f_tight2 {
                        tight[c] = true;
                    }
                }
            }
        }
        let mut stairs = Vec::with_capacity(level.stairs.len());
        for s in &level.stairs {
            stairs.push((s.from, s.to, s.to_level));
            let r_free = (s.width * 0.5).max(0.4);
            let i0 = clamp_i(s.from[0].min(s.to[0]) - r_free);
            let i1 = clamp_i_hi(s.from[0].max(s.to[0]) + r_free);
            let j0 = clamp_j(s.from[1].min(s.to[1]) - r_free);
            let j1 = clamp_j_hi(s.from[1].max(s.to[1]) + r_free);
            for j in j0..=j1 {
                let y = lo[1] + j as f64 * cell;
                let row = j * nx;
                for i in i0..=i1 {
                    let p = [lo[0] + i as f64 * cell, y];
                    let dist = geom::dist(p, geom::seg_closest(p, s.from, s.to).0);
                    if dist <= r_free {
                        free[row + i] = true;
                        tight[row + i] = false;
                    }
                }
            }
        }
        for c in 0..len {
            if !free[c] {
                tight[c] = false;
            }
        }
        let mut comp = vec![0u16; len];
        let mut queue: Vec<u32> = Vec::new();
        let mut next_id = 1u16;
        for start in 0..len {
            if !free[start] || comp[start] != 0 {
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
                if i + 1 < nx && free[c + 1] && comp[c + 1] == 0 {
                    comp[c + 1] = id;
                    queue.push((c + 1) as u32);
                }
                if i > 0 && free[c - 1] && comp[c - 1] == 0 {
                    comp[c - 1] = id;
                    queue.push((c - 1) as u32);
                }
                if j + 1 < ny && free[c + nx] && comp[c + nx] == 0 {
                    comp[c + nx] = id;
                    queue.push((c + nx) as u32);
                }
                if j > 0 && free[c - nx] && comp[c - nx] == 0 {
                    comp[c - nx] = id;
                    queue.push((c - nx) as u32);
                }
            }
        }
        Some(Floor { origin: lo, n: [nx, ny], cell, free, tight, comp, stairs })
    }

    fn centre(&self, c: usize) -> Pt {
        [self.origin[0] + (c % self.n[0]) as f64 * self.cell, self.origin[1] + (c / self.n[0]) as f64 * self.cell]
    }

    fn cell_at(&self, p: Pt) -> Option<usize> {
        let i = ((p[0] - self.origin[0]) / self.cell).round();
        let j = ((p[1] - self.origin[1]) / self.cell).round();
        (i >= 0.0 && j >= 0.0 && (i as usize) < self.n[0] && (j as usize) < self.n[1]).then(|| j as usize * self.n[0] + i as usize)
    }

    pub fn free(&self, p: Pt) -> bool {
        self.cell_at(p).is_some_and(|c| self.free[c])
    }

    pub fn connected(&self, a: Pt, b: Pt) -> bool {
        let (Some(sa), Some(sb)) = (self.cell_at(a), self.cell_at(b)) else { return false };
        let ca = self.comp[sa];
        ca != 0 && ca == self.comp[sb]
    }

    pub fn snap(&self, p: Pt, reach: f64) -> Option<Pt> {
        if let Some(c) = self.cell_at(p) {
            if self.free[c] {
                let q = self.centre(c);
                let dx = q[0] - p[0];
                let dy = q[1] - p[1];
                if dx * dx + dy * dy <= reach * reach {
                    return Some(q);
                }
            }
        }
        let (i0, i1, j0, j1) = if reach.is_finite() {
            (
                ((p[0] - reach - self.origin[0]) / self.cell).floor().max(0.0).min((self.n[0] - 1) as f64) as usize,
                ((p[0] + reach - self.origin[0]) / self.cell).ceil().max(0.0).min((self.n[0] - 1) as f64) as usize,
                ((p[1] - reach - self.origin[1]) / self.cell).floor().max(0.0).min((self.n[1] - 1) as f64) as usize,
                ((p[1] + reach - self.origin[1]) / self.cell).ceil().max(0.0).min((self.n[1] - 1) as f64) as usize,
            )
        } else {
            (0, self.n[0] - 1, 0, self.n[1] - 1)
        };
        let reach2 = reach * reach;
        let mut best: Option<(f64, Pt)> = None;
        for j in j0..=j1 {
            let y = self.origin[1] + j as f64 * self.cell;
            let dy = y - p[1];
            let dy2 = dy * dy;
            let row = j * self.n[0];
            for i in i0..=i1 {
                if !self.free[row + i] {
                    continue;
                }
                let x = self.origin[0] + i as f64 * self.cell;
                let dx = x - p[0];
                let d2 = dx * dx + dy2;
                if d2 <= reach2 && best.is_none_or(|(bd, _)| d2 < bd) {
                    best = Some((d2, [x, y]));
                }
            }
        }
        best.map(|(_, q)| q)
    }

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
