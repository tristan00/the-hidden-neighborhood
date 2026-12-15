use map::gx::{Rings, P};
use std::collections::VecDeque;

pub const BLD: u16 = 1;
pub const STREET: u16 = BLD << 1;
pub const CARR: u16 = STREET << 1;
pub const WALK: u16 = CARR << 1;
pub const DRIVE: u16 = WALK << 1;
pub const THROUGH: u16 = DRIVE << 1;
pub const WATER: u16 = THROUGH << 1;
pub const BAR: u16 = WATER << 1;
pub const BAR_CAR: u16 = BAR << 1;
pub const SIDEWALK: u16 = BAR_CAR << 1;

pub const NONE: u32 = u32::MAX;

pub struct Grid {
    pub n: usize,
    pub cell: f64,
    pub half: f64,
    pub bits: Vec<u16>,
    pub lot: Vec<u32>,
    pub bld: Vec<u32>,
}

impl Grid {
    pub fn new(half: f64, cell: f64) -> Grid {
        let n = (2.0 * half / cell).ceil() as usize;
        Grid { n, cell, half, bits: vec![0; n * n], lot: vec![NONE; n * n], bld: vec![NONE; n * n] }
    }
    fn px(&self, p: &[f64; 2]) -> (f64, f64) {
        ((p[0] + self.half) / self.cell, (self.half - p[1]) / self.cell)
    }
    pub fn at(&self, p: P) -> Option<usize> {
        let (x, y) = self.px(&[p.x, p.y]);
        (x >= 0.0 && y >= 0.0 && x < self.n as f64 && y < self.n as f64).then(|| y as usize * self.n + x as usize)
    }
    pub fn centre(&self, k: usize) -> P {
        let (x, y) = (k % self.n, k / self.n);
        P { x: (x as f64 + 0.5) * self.cell - self.half, y: self.half - (y as f64 + 0.5) * self.cell }
    }
    pub fn has(&self, k: usize, b: u16) -> bool {
        self.bits[k] & b != 0
    }
    pub fn cells(&self, rings: &Rings, mut f: impl FnMut(usize)) {
        let px: Vec<Vec<(f64, f64)>> = rings.iter().map(|r| r.iter().map(|p| self.px(p)).collect()).collect();
        let n = self.n as i64;
        map::scan::scan_fill(&px, n, n, |x, y| f(y as usize * self.n + x as usize));
    }
    pub fn mark(&mut self, rings: &Rings, b: u16) {
        let mut ks = vec![];
        self.cells(rings, |k| ks.push(k));
        for k in ks {
            self.bits[k] |= b;
        }
    }
    pub fn line_cells(&self, l: &[P], keep: impl Fn(f64) -> bool) -> Vec<usize> {
        let len = map::gx::length(l);
        let n = (len / (self.cell * 0.5)).ceil().max(1.0) as usize;
        let mut out = vec![];
        for i in 0..=n {
            let s = len * i as f64 / n as f64;
            if keep(s) {
                if let Some(k) = self.at(map::gx::along(l, s).0) {
                    out.push(k);
                }
            }
        }
        out.dedup();
        out
    }
    pub fn neighbours(&self, k: usize) -> impl Iterator<Item = usize> + '_ {
        let (x, y, n) = ((k % self.n) as i64, (k / self.n) as i64, self.n as i64);
        [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().filter_map(move |(dx, dy)| {
            let (u, v) = (x + dx, y + dy);
            (u >= 0 && v >= 0 && u < n && v < n).then(|| v as usize * self.n + u as usize)
        })
    }
    pub fn flood(&self, seeds: impl Iterator<Item = usize>, pass: impl Fn(usize) -> bool) -> Vec<bool> {
        let mut seen = vec![false; self.n * self.n];
        let mut stack: Vec<usize> = seeds.filter(|&k| pass(k)).collect();
        for &k in &stack {
            seen[k] = true;
        }
        while let Some(k) = stack.pop() {
            for j in self.neighbours(k) {
                if !seen[j] && pass(j) {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        seen
    }
    pub fn parts(&self, on: &[bool]) -> Vec<Vec<usize>> {
        let mut seen = vec![false; on.len()];
        let mut out = vec![];
        for s in 0..on.len() {
            if !on[s] || seen[s] {
                continue;
            }
            seen[s] = true;
            let mut part = vec![s];
            let mut i = 0;
            while i < part.len() {
                let k = part[i];
                i += 1;
                for j in self.neighbours(k) {
                    if on[j] && !seen[j] {
                        seen[j] = true;
                        part.push(j);
                    }
                }
            }
            out.push(part);
        }
        out
    }
}

pub struct Walker {
    stamp: Vec<u32>,
    now: u32,
    queue: VecDeque<usize>,
}

impl Walker {
    pub fn new(g: &Grid) -> Walker {
        Walker { stamp: vec![0; g.n * g.n], now: 0, queue: VecDeque::new() }
    }
    pub fn reach(&mut self, g: &Grid, start: usize, pass: impl Fn(usize) -> bool, goal: impl Fn(usize) -> bool) -> Option<usize> {
        self.now += 1;
        self.queue.clear();
        self.stamp[start] = self.now;
        self.queue.push_back(start);
        while let Some(k) = self.queue.pop_front() {
            if goal(k) {
                return Some(k);
            }
            for j in g.neighbours(k) {
                if self.stamp[j] != self.now && pass(j) {
                    self.stamp[j] = self.now;
                    self.queue.push_back(j);
                }
            }
        }
        None
    }
}
