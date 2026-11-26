//! The two grids people move and look over, both made by the map generation: where a person can walk (walls,
//! fences without a gate, water, beds and shrubs are out) and how high the cover stands in each cell (what a line of
//! sight has to clear). The town only searches and samples them.

use crate::map::Vec2;

/// Side of a cell, metres.
pub const CELL_M: f32 = 0.5;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct WalkGrid {
    pub w: u32,
    pub h: u32,
    /// One bit per cell, row by row from the south-west corner: 1 = a person cannot stand there.
    pub blocked: Vec<u64>,
    /// Height of the opaque cover in each cell, decimetres above the ground (0 = open). A see-through fence counts
    /// for nothing; a hedge, a board fence, a wall, a car or a building counts its height.
    pub cover_dm: Vec<u8>,
}

impl WalkGrid {
    /// An open grid for a `width` x `height` metre map.
    pub fn open(width: f32, height: f32) -> WalkGrid {
        let (w, h) = ((width / CELL_M).ceil().max(1.0) as u32, (height / CELL_M).ceil().max(1.0) as u32);
        let n = (w * h) as usize;
        WalkGrid { w, h, blocked: vec![0; n.div_ceil(64)], cover_dm: vec![0; n] }
    }

    pub fn cell_of(&self, p: Vec2) -> Option<(u32, u32)> {
        let (x, y) = ((p.x / CELL_M).floor(), (p.y / CELL_M).floor());
        (x >= 0.0 && y >= 0.0 && (x as u32) < self.w && (y as u32) < self.h).then(|| (x as u32, y as u32))
    }

    pub fn centre(&self, c: (u32, u32)) -> Vec2 {
        Vec2::new((c.0 as f32 + 0.5) * CELL_M, (c.1 as f32 + 0.5) * CELL_M)
    }

    fn idx(&self, c: (u32, u32)) -> usize {
        (c.1 * self.w + c.0) as usize
    }

    pub fn is_blocked_cell(&self, c: (u32, u32)) -> bool {
        let i = self.idx(c);
        self.blocked[i / 64] >> (i % 64) & 1 == 1
    }

    pub fn set_blocked(&mut self, c: (u32, u32), b: bool) {
        let i = self.idx(c);
        if b {
            self.blocked[i / 64] |= 1 << (i % 64);
        } else {
            self.blocked[i / 64] &= !(1 << (i % 64));
        }
    }

    /// Whether a person can stand at `p` (off the grid: no).
    pub fn walkable(&self, p: Vec2) -> bool {
        self.cell_of(p).is_some_and(|c| !self.is_blocked_cell(c))
    }

    /// Cover height at `p`, metres.
    pub fn cover_at(&self, p: Vec2) -> f32 {
        self.cell_of(p).map_or(0.0, |c| self.cover_dm[self.idx(c)] as f32 / 10.0)
    }

    pub fn raise_cover(&mut self, c: (u32, u32), m: f32) {
        let i = self.idx(c);
        let dm = (m * 10.0).round().clamp(0.0, 255.0) as u8;
        self.cover_dm[i] = self.cover_dm[i].max(dm);
    }

    /// Whether a person walks straight from `a` to `b` without crossing a blocked cell.
    pub fn clear_walk(&self, a: Vec2, b: Vec2) -> bool {
        let d = (b.x - a.x).hypot(b.y - a.y);
        let n = (d / (CELL_M * 0.5)).ceil().max(1.0) as u32;
        (0..=n).all(|i| {
            let t = i as f32 / n as f32;
            self.walkable(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t))
        })
    }

    /// Whether a line of sight from `eye` (`eye_z` m up) to `target` (`target_z` m up) clears the cover. The cells
    /// within `skip_m` of either end are not tested (the person's own chair, the animal's own pot).
    pub fn sight_clear(&self, eye: Vec2, eye_z: f32, target: Vec2, target_z: f32, skip_m: f32) -> bool {
        let d = (target.x - eye.x).hypot(target.y - eye.y);
        if d < 1e-3 {
            return true;
        }
        let step = CELL_M * 0.5;
        let n = (d / step).ceil() as u32;
        (1..n).all(|i| {
            let s = i as f32 * step;
            if s < skip_m || d - s < skip_m {
                return true;
            }
            let t = s / d;
            let p = Vec2::new(eye.x + (target.x - eye.x) * t, eye.y + (target.y - eye.y) * t);
            self.cover_at(p) <= eye_z + (target_z - eye_z) * t
        })
    }

    /// The walkable cell nearest `p` within `r` metres.
    pub fn nearest_walkable(&self, p: Vec2, r: f32) -> Option<Vec2> {
        if self.walkable(p) {
            return Some(p);
        }
        let c = self.cell_of(Vec2::new(p.x.clamp(0.0, self.w as f32 * CELL_M - 0.01), p.y.clamp(0.0, self.h as f32 * CELL_M - 0.01)))?;
        let k = (r / CELL_M).ceil() as i64;
        let mut best: Option<(f32, Vec2)> = None;
        for dy in -k..=k {
            for dx in -k..=k {
                let (x, y) = (c.0 as i64 + dx, c.1 as i64 + dy);
                if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 || self.is_blocked_cell((x as u32, y as u32)) {
                    continue;
                }
                let q = self.centre((x as u32, y as u32));
                let dd = (q.x - p.x).hypot(q.y - p.y);
                if dd <= r && best.map_or(true, |(bd, _)| dd < bd) {
                    best = Some((dd, q));
                }
            }
        }
        best.map(|b| b.1)
    }

    /// Shortest walk from `a` to `b` over the grid (8 neighbours, no corner cutting), searched within `margin_m` of
    /// the box the two ends span and at most `max_nodes` cells. Waypoints exclude `a` and end at `b` (or at the
    /// nearest walkable point to it). `None` when walled off. Deterministic: integer costs, ties by cell index.
    pub fn find_path(&self, a: Vec2, b: Vec2, margin_m: f32, max_nodes: usize) -> Option<Vec<Vec2>> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let a = self.nearest_walkable(a, 1.5)?;
        let b = self.nearest_walkable(b, 3.0)?;
        if self.clear_walk(a, b) {
            return Some(vec![b]);
        }
        let (ca, cb) = (self.cell_of(a)?, self.cell_of(b)?);
        let m = (margin_m / CELL_M).ceil() as i64;
        let x0 = (ca.0.min(cb.0) as i64 - m).max(0);
        let y0 = (ca.1.min(cb.1) as i64 - m).max(0);
        let x1 = (ca.0.max(cb.0) as i64 + m).min(self.w as i64 - 1);
        let y1 = (ca.1.max(cb.1) as i64 + m).min(self.h as i64 - 1);
        let (bw, bh) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
        let li = |x: i64, y: i64| (y - y0) as usize * bw + (x - x0) as usize;
        let mut g = vec![u32::MAX; bw * bh];
        let mut from = vec![u32::MAX; bw * bh];
        let mut heap = BinaryHeap::new();
        let h = |x: i64, y: i64| {
            let (dx, dy) = ((x - cb.0 as i64).unsigned_abs(), (y - cb.1 as i64).unsigned_abs());
            (10 * dx.max(dy) + 4 * dx.min(dy)) as u32
        };
        let start = li(ca.0 as i64, ca.1 as i64);
        g[start] = 0;
        heap.push(Reverse((h(ca.0 as i64, ca.1 as i64), start as u32)));
        let goal = li(cb.0 as i64, cb.1 as i64);
        let mut seen = 0usize;
        while let Some(Reverse((_, i))) = heap.pop() {
            let i = i as usize;
            if i == goal {
                break;
            }
            seen += 1;
            if seen > max_nodes {
                return None;
            }
            let (x, y) = ((i % bw) as i64 + x0, (i / bw) as i64 + y0);
            for (dx, dy, c) in [(1, 0, 10), (-1, 0, 10), (0, 1, 10), (0, -1, 10), (1, 1, 14), (1, -1, 14), (-1, 1, 14), (-1, -1, 14)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < x0 || ny < y0 || nx > x1 || ny > y1 || self.is_blocked_cell((nx as u32, ny as u32)) {
                    continue;
                }
                if dx != 0 && dy != 0 && (self.is_blocked_cell(((x + dx) as u32, y as u32)) || self.is_blocked_cell((x as u32, (y + dy) as u32))) {
                    continue;
                }
                let ni = li(nx, ny);
                let ng = g[i].saturating_add(c);
                if ng < g[ni] {
                    g[ni] = ng;
                    from[ni] = i as u32;
                    heap.push(Reverse((ng + h(nx, ny), ni as u32)));
                }
            }
        }
        if g[goal] == u32::MAX {
            return None;
        }
        let mut pts = Vec::new();
        let mut i = goal;
        while i != start {
            pts.push(self.centre((((i % bw) as i64 + x0) as u32, ((i / bw) as i64 + y0) as u32)));
            i = from[i] as usize;
        }
        pts.reverse();
        if let Some(last) = pts.last_mut() {
            *last = b;
        }
        Some(self.straighten(a, &pts))
    }

    /// Drop every waypoint that can be skipped by walking straight.
    pub fn straighten(&self, a: Vec2, pts: &[Vec2]) -> Vec<Vec2> {
        let mut out = Vec::new();
        let mut at = a;
        let mut i = 0;
        while i < pts.len() {
            let mut j = pts.len() - 1;
            while j > i && !self.clear_walk(at, pts[j]) {
                j -= 1;
            }
            out.push(pts[j]);
            at = pts[j];
            i = j + 1;
        }
        out
    }
}
