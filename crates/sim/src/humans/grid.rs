
use crate::map::{MapData, Surface, SurfaceKind, Vec2};
use std::sync::Arc;

pub const CELL_M: f32 = 0.5;
pub const MAX_WALK_RISER_M: f32 = 0.22;
pub const MAX_WALK_GRADE: f32 = 0.5;
const BANDS: u32 = 16;
const DIRECTIONS: [(i32, i32); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

#[derive(Clone, Debug, PartialEq, Default)]
pub struct WalkGrid {
    pub w: u32,
    pub h: u32,
    pub blocked: Vec<u64>,
    pub cover_dm: Vec<u8>,
    pub transitions: Vec<u8>,
    pub surface: Option<Arc<MapData>>,
    pub domains: Vec<usize>,
    pub public: Vec<bool>,
    pub components: Vec<u32>,
    pub connections: Vec<Vec<u32>>,
    pub component_domains: Vec<usize>,
}

impl WalkGrid {
    pub fn open(width: f32, height: f32) -> WalkGrid {
        let (w, h) = ((width / CELL_M).ceil().max(1.0) as u32, (height / CELL_M).ceil().max(1.0) as u32);
        let n = (w * h) as usize;
        WalkGrid { w, h, blocked: vec![0; n.div_ceil(64)], cover_dm: vec![0; n], transitions: vec![0; n], surface: None, domains: vec![0; n], public: vec![false; n], components: Vec::new(), connections: Vec::new(), component_domains: Vec::new() }
    }

    pub fn set_surface(&mut self, map: &MapData) {
        self.surface = Some(Arc::new(map.walking_snapshot()));
        self.transitions.fill(0);
        if map.terrain.is_none() && map.buildings.iter().all(|b| b.base_m.abs() < 0.001) && map.yard_objects.iter().all(|y| y.height_m <= MAX_WALK_RISER_M || !matches!(y.kind, crate::map::YardKind::Deck | crate::map::YardKind::Porch | crate::map::YardKind::Steps))
            && !map.paths.iter().chain(&map.roads).chain(&map.alleys).any(|w| w.is_bridge()) { return; }
        let this = &*self;
        let shut = |y: u32| (0..this.w).map(|x| [0usize, 2, 4, 5].map(|bit| {
            let (dx, dy) = DIRECTIONS[bit];
            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
            nx >= 0 && ny >= 0 && nx < this.w as i32 && ny < this.h as i32 && !this.height_clear(this.centre((x, y)), this.centre((nx as u32, ny as u32)))
        })).collect::<Vec<_>>();
        let bands: Vec<u32> = (0..=BANDS).map(|k| this.h * k / BANDS).collect();
        let rows: Vec<Vec<[bool; 4]>> = std::thread::scope(|s| {
            let jobs: Vec<_> = bands.windows(2).map(|r| { let (r0, r1, shut) = (r[0], r[1], &shut); s.spawn(move || (r0..r1).map(shut).collect::<Vec<_>>()) }).collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
        });
        for (y, row) in rows.into_iter().enumerate() { for (x, cell) in row.into_iter().enumerate() {
            for (bit, back) in [(0usize, 1), (2, 3), (4, 7), (5, 6)].into_iter().zip(cell).filter(|(_, shut)| *shut).map(|(b, _)| b) {
                let (dx, dy) = DIRECTIONS[bit];
                let (i, j) = (self.idx((x as u32, y as u32)), self.idx(((x as i32 + dx) as u32, (y as i32 + dy) as u32)));
                self.transitions[i] |= 1 << bit;
                self.transitions[j] |= 1 << back;
            }
        } }
    }

    pub fn height_at(&self, p: Vec2) -> f32 { self.surface.as_ref().map_or(0.0, |m| m.walking_height(p)) }

    pub fn height_clear(&self, a: Vec2, b: Vec2) -> bool {
        let Some(map) = &self.surface else { return true; };
        let d = (b.x - a.x).hypot(b.y - a.y);
        let at = |t: f32| map.walking_surface(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        let mut before = at(0.0);
        let even = |p: &(Surface, u32), q: &(Surface, u32)| p.1 == q.1 && p.0.kind == q.0.kind && p.0.kind != SurfaceKind::Step && (p.0.height - q.0.height).abs() < MAX_WALK_GRADE * d * 0.25;
        let middle = at(0.5);
        if even(&before, &middle) && even(&middle, &at(1.0)) { return true }
        let n = (d / 0.08).ceil().max(1.0) as u32;
        for i in 1..=n {
            let here = at(i as f32 / n as f32);
            let dz = (here.0.height - before.0.height).abs();
            if dz > MAX_WALK_RISER_M + 0.001 || (here.1 == before.1 && here.0.kind == before.0.kind && here.0.kind != SurfaceKind::Step && dz > MAX_WALK_GRADE * d / n as f32 + 0.001) { return false; }
            before = here;
        }
        true
    }

    pub fn level_step(&self, a: (u32, u32), b: (u32, u32)) -> bool {
        let delta = (b.0 as i32 - a.0 as i32, b.1 as i32 - a.1 as i32);
        DIRECTIONS.iter().position(|d| *d == delta).is_some_and(|bit| self.transitions.get(self.idx(a)).is_none_or(|v| v & (1 << bit) == 0))
    }

    pub fn can_step(&self, a: (u32, u32), b: (u32, u32)) -> bool {
        if a.0 >= self.w || b.0 >= self.w || a.1 >= self.h || b.1 >= self.h || self.is_blocked_cell(a) || self.is_blocked_cell(b) { return false; }
        let (da, db) = (self.domains[self.idx(a)], self.domains[self.idx(b)]);
        if da != 0 && db != 0 && da != db { return false; }
        if a == b { return true; }
        if a.0 != b.0 && a.1 != b.1 && (self.is_blocked_cell((a.0, b.1)) || self.is_blocked_cell((b.0, a.1))) { return false; }
        self.level_step(a, b)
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
        self.components.clear();
        let i = self.idx(c);
        if b {
            self.blocked[i / 64] |= 1 << (i % 64);
        } else {
            self.blocked[i / 64] &= !(1 << (i % 64));
        }
    }

    pub fn rebuild_components(&mut self) {
        self.components = vec![u32::MAX; (self.w * self.h) as usize];
        self.component_domains.clear();
        let mut stack = Vec::new();
        let mut label = 0;
        for y in 0..self.h { for x in 0..self.w {
            let start = (x, y);
            if self.is_blocked_cell(start) || self.components[self.idx(start)] != u32::MAX { continue; }
            let i = self.idx(start); self.components[i] = label;
            self.component_domains.push(self.domains[i]);
            stack.push(start);
            while let Some(c) = stack.pop() {
                for (dx, dy) in DIRECTIONS {
                    let (nx, ny) = (c.0 as i32 + dx, c.1 as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= self.w as i32 || ny >= self.h as i32 { continue; }
                    let n = (nx as u32, ny as u32);
                    let i = self.idx(n);
                    if self.components[i] == u32::MAX && self.domains[i] == self.component_domains[label as usize] && self.can_step(c, n) { self.components[i] = label; stack.push(n); }
                }
            }
            label += 1;
        } }
        self.connections = vec![Vec::new(); label as usize];
        for y in 0..self.h { for x in 0..self.w {
            let c = (x, y);
            let a = self.components[self.idx(c)];
            if a == u32::MAX { continue; }
            for (dx, dy) in [DIRECTIONS[0], DIRECTIONS[2], DIRECTIONS[4], DIRECTIONS[5]] {
                let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                if nx < 0 || ny < 0 || nx >= self.w as i32 || ny >= self.h as i32 { continue; }
                let n = (nx as u32, ny as u32);
                let b = self.components[self.idx(n)];
                if b != u32::MAX && a != b && self.can_step(c, n) {
                    self.connections[a as usize].push(b); self.connections[b as usize].push(a);
                }
            }
        } }
        for edges in &mut self.connections { edges.sort_unstable(); edges.dedup(); }
    }

    fn connected(&self, a: (u32, u32), b: (u32, u32), allowed: &[usize]) -> bool {
        if self.components.is_empty() { return true; }
        let (a, b) = (self.components[self.idx(a)], self.components[self.idx(b)]);
        if a == u32::MAX || b == u32::MAX { return false; }
        let mut seen = vec![false; self.connections.len()];
        let mut stack = vec![a]; seen[a as usize] = true;
        while let Some(i) = stack.pop() {
            if i == b { return true; }
            for j in &self.connections[i as usize] {
                if !seen[*j as usize] && allowed.contains(&self.component_domains[*j as usize]) { seen[*j as usize] = true; stack.push(*j); }
            }
        }
        false
    }

    pub fn walkable(&self, p: Vec2) -> bool {
        self.cell_of(p).is_some_and(|c| !self.is_blocked_cell(c))
    }

    pub fn cover_at(&self, p: Vec2) -> f32 {
        self.cell_of(p).map_or(0.0, |c| self.cover_dm[self.idx(c)] as f32 / 10.0)
    }

    pub fn raise_cover(&mut self, c: (u32, u32), m: f32) {
        let i = self.idx(c);
        let dm = (m * 10.0).round().clamp(0.0, 255.0) as u8;
        self.cover_dm[i] = self.cover_dm[i].max(dm);
    }

    pub fn clear_walk(&self, a: Vec2, b: Vec2) -> bool {
        let d = (b.x - a.x).hypot(b.y - a.y);
        let n = (d / (CELL_M * 0.5)).ceil().max(1.0) as u32;
        let allowed = [0, self.domain_at(a), self.domain_at(b)];
        let mut previous = self.domain_at(a);
        self.height_clear(a, b) && (0..=n).all(|i| {
            let t = i as f32 / n as f32;
            let p = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            let domain = self.domain_at(p);
            let pass = allowed.contains(&domain) && (previous == 0 || domain == 0 || previous == domain);
            previous = domain;
            pass && self.walkable(p)
        })
    }

    pub fn domain_at(&self, p: Vec2) -> usize { self.cell_of(p).map_or(usize::MAX, |c| self.domains[self.idx(c)]) }

    pub fn sight_clear(&self, eye: Vec2, eye_z: f32, target: Vec2, target_z: f32, skip_m: f32) -> bool {
        let d = (target.x - eye.x).hypot(target.y - eye.y);
        if d < 1e-3 {
            return true;
        }
        let (z0, z1) = (self.height_at(eye) + eye_z, self.height_at(target) + target_z);
        let step = CELL_M * 0.5;
        let n = (d / step).ceil() as u32;
        (1..n).all(|i| {
            let s = i as f32 * step;
            if s < skip_m || d - s < skip_m {
                return true;
            }
            let t = s / d;
            let p = Vec2::new(eye.x + (target.x - eye.x) * t, eye.y + (target.y - eye.y) * t);
            self.height_at(p) + self.cover_at(p) <= z0 + (z1 - z0) * t
        })
    }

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

    pub fn find_path(&self, a: Vec2, b: Vec2, margin_m: f32, max_nodes: usize) -> Option<Vec<Vec2>> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let a = self.nearest_walkable(a, 1.5)?;
        let b = self.nearest_walkable(b, 3.0)?;
        if self.clear_walk(a, b) {
            return Some(vec![b]);
        }
        let (ca, cb) = (self.cell_of(a)?, self.cell_of(b)?);
        let anchor = |p: Vec2, c: (u32, u32)| {
            (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (c.0 as i64 + dx, c.1 as i64 + dy))).filter(|(x, y)| *x >= 0 && *y >= 0 && *x < self.w as i64 && *y < self.h as i64)
                .map(|(x, y)| (x as u32, y as u32)).filter(|c| self.clear_walk(p, self.centre(*c))).min_by(|a, b| {
                    let d = |c| { let q = self.centre(c); (q.x - p.x).hypot(q.y - p.y) };
                    d(*a).total_cmp(&d(*b))
                })
        };
        let (ca, cb) = (anchor(a, ca)?, anchor(b, cb)?);
        let allowed = [0, self.domain_at(a), self.domain_at(b)];
        if !self.connected(ca, cb, &allowed) { return None; }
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
                if nx < x0 || ny < y0 || nx > x1 || ny > y1 || !self.can_step((x as u32, y as u32), (nx as u32, ny as u32)) {
                    continue;
                }
                if !allowed.contains(&self.domains[self.idx((nx as u32, ny as u32))]) { continue; }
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
        pts.insert(0, self.centre(ca));
        pts.push(b);
        Some(self.straighten(a, &pts))
    }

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
