use crate::common::{self, line, pt, ring_area};
use crate::Ctx;
use map::gx::{self, P};
use map::schema::{Building, Gate, Map, Passage, Surface};
use std::collections::VecDeque;

const HALF_WIDTH: f64 = 1.3;
const MAX_CUT_M: i32 = 30;
const MIN_PATCH_M2: u32 = 20;
const MAX_ROUNDS: usize = 32;
const WALL_REACH_M: f64 = 1.0;

struct Grid {
    x0: f64,
    y0: f64,
    w: i32,
    h: i32,
    blocked: Vec<bool>,
    keep: Vec<bool>,
    label: Vec<u32>,
    sizes: Vec<u32>,
}

fn small_home(b: &Building) -> bool {
    if b.class != "house" {
        return false;
    }
    let r = common::outer(b);
    r.len() >= 4 && ring_area(&r) < 60.0
}

fn bounds_of(m: &Map) -> Option<(f64, f64, i32, i32)> {
    if m.meta.half_size > 1.0 {
        let h = m.meta.half_size.ceil();
        let n = (h * 2.0) as i32;
        if n > 0 && n <= 1200 {
            return Some((-h, -h, n, n));
        }
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for b in &m.buildings {
        for r in &b.rings {
            for q in r {
                min_x = min_x.min(q[0]);
                min_y = min_y.min(q[1]);
                max_x = max_x.max(q[0]);
                max_y = max_y.max(q[1]);
            }
        }
    }
    if !min_x.is_finite() {
        return None;
    }
    let x0 = (min_x - 4.0).floor();
    let y0 = (min_y - 4.0).floor();
    let w = ((max_x + 4.0).ceil() - x0) as i32;
    let h = ((max_y + 4.0).ceil() - y0) as i32;
    if w <= 0 || h <= 0 || w > 1200 || h > 1200 {
        return None;
    }
    Some((x0, y0, w, h))
}

impl Grid {
    fn build(m: &Map, bld_rings: &[(usize, Vec<P>, (P, P))], water_rings: &[(Vec<P>, (P, P))]) -> Option<Self> {
        let (x0, y0, w, h) = bounds_of(m)?;
        let n = (w * h) as usize;
        let mut blocked = vec![false; n];
        let mut keep = vec![false; n];
        let mark_poly = |grid: &mut [bool], ring: &[P], lo: P, hi: P| {
            let ix0 = ((lo.x - x0).floor() as i32).max(0);
            let iy0 = ((lo.y - y0).floor() as i32).max(0);
            let ix1 = ((hi.x - x0).floor() as i32).min(w - 1);
            let iy1 = ((hi.y - y0).floor() as i32).min(h - 1);
            for y in iy0..=iy1 {
                for x in ix0..=ix1 {
                    let c = P { x: x0 + x as f64 + 0.5, y: y0 + y as f64 + 0.5 };
                    if common::inside(c, ring) {
                        grid[(y * w + x) as usize] = true;
                    }
                }
            }
        };
        for (bi, r, (lo, hi)) in bld_rings {
            mark_poly(&mut blocked, r, *lo, *hi);
            if small_home(&m.buildings[*bi]) {
                mark_poly(&mut keep, r, *lo, *hi);
            }
        }
        for (r, (lo, hi)) in water_rings {
            mark_poly(&mut blocked, r, *lo, *hi);
        }
        let mut g = Grid { x0, y0, w, h, blocked, keep, label: vec![0; n], sizes: vec![0] };
        g.flood();
        Some(g)
    }

    fn flood(&mut self) {
        let n = (self.w * self.h) as usize;
        self.label.fill(0);
        self.sizes.clear();
        self.sizes.push(0);
        let mut stack = Vec::new();
        for sy in 0..self.h {
            for sx in 0..self.w {
                let si = (sy * self.w + sx) as usize;
                if self.label[si] != 0 || self.blocked[si] {
                    continue;
                }
                let id = self.sizes.len() as u32;
                let mut cnt = 0u32;
                self.label[si] = id;
                stack.push((sx, sy));
                while let Some((x, y)) = stack.pop() {
                    cnt += 1;
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= self.w || ny >= self.h {
                            continue;
                        }
                        let ni = (ny * self.w + nx) as usize;
                        if self.label[ni] == 0 && !self.blocked[ni] {
                            self.label[ni] = id;
                            stack.push((nx, ny));
                        }
                    }
                }
                self.sizes.push(cnt);
            }
        }
        debug_assert_eq!(self.label.len(), n);
    }

    fn centre(&self, x: i32, y: i32) -> P {
        P { x: self.x0 + x as f64 + 0.5, y: self.y0 + y as f64 + 0.5 }
    }

    fn cell(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            0
        } else {
            self.label[(y * self.w + x) as usize]
        }
    }

    fn largest(&self) -> u32 {
        (1..self.sizes.len()).max_by_key(|&i| (self.sizes[i], std::cmp::Reverse(i))).unwrap_or(0) as u32
    }

    fn touches(&self, q: P, r: f64, label: u32) -> bool {
        let fx = q.x - self.x0;
        let fy = q.y - self.y0;
        let ix0 = (fx - r).floor() as i32;
        let ix1 = (fx + r).ceil() as i32;
        let iy0 = (fy - r).floor() as i32;
        let iy1 = (fy + r).ceil() as i32;
        let r2 = r * r;
        for y in iy0..=iy1 {
            for x in ix0..=ix1 {
                let dx = x as f64 + 0.5 - fx;
                let dy = y as f64 + 0.5 - fy;
                if dx * dx + dy * dy <= r2 && self.cell(x, y) == label {
                    return true;
                }
            }
        }
        false
    }

    fn carve_cells(&mut self, a: P, b: P) {
        let len = gx::dist(a, b);
        let n = (len / 0.4).ceil().max(1.0) as usize;
        let pad = HALF_WIDTH.ceil() as i32;
        for k in 0..=n {
            let q = gx::lerp(a, b, k as f64 / n as f64);
            let cx = (q.x - self.x0).floor() as i32;
            let cy = (q.y - self.y0).floor() as i32;
            for dy in -pad..=pad {
                for dx in -pad..=pad {
                    let (nx, ny) = (cx + dx, cy + dy);
                    if nx >= 0 && ny >= 0 && nx < self.w && ny < self.h {
                        let c = self.centre(nx, ny);
                        if gx::seg_dist(c, a, b) <= HALF_WIDTH + 0.35 {
                            self.blocked[(ny * self.w + nx) as usize] = false;
                        }
                    }
                }
            }
        }
    }

    fn shortest_cut_from(&self, starts: &[(i32, i32)], from: u32, main: u32) -> Option<(P, P)> {
        let idx = |x: i32, y: i32| (y * self.w + x) as usize;
        let mut seen = vec![false; (self.w * self.h) as usize];
        let mut queue: VecDeque<((i32, i32), i32, (i32, i32))> = VecDeque::new();
        for &(x, y) in starts {
            if x >= 0 && y >= 0 && x < self.w && y < self.h {
                seen[idx(x, y)] = true;
                queue.push_back(((x, y), 0, (x, y)));
            }
        }
        let mut other: Option<((i32, i32), i32, (i32, i32))> = None;
        while let Some(((x, y), d, entry)) = queue.pop_front() {
            if d > MAX_CUT_M || other.is_some_and(|(_, od, _)| d > od) {
                break;
            }
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= self.w || ny >= self.h || seen[idx(nx, ny)] {
                    continue;
                }
                let l = self.cell(nx, ny);
                if l == from || self.keep[idx(nx, ny)] {
                    continue;
                }
                seen[idx(nx, ny)] = true;
                if l != 0 {
                    if l == main {
                        return Some((self.centre(entry.0, entry.1), self.centre(nx, ny)));
                    }
                    if other.is_none() {
                        other = Some(((nx, ny), d, entry));
                    }
                    continue;
                }
                queue.push_back(((nx, ny), d + 1, if d == 0 { (x, y) } else { entry }));
            }
        }
        other.map(|(c, _, e)| (self.centre(e.0, e.1), self.centre(c.0, c.1)))
    }
}

fn ring_bbox(r: &[P]) -> (P, P) {
    r.iter().fold((r[0], r[0]), |(lo, hi), q| (P { x: lo.x.min(q.x), y: lo.y.min(q.y) }, P { x: hi.x.max(q.x), y: hi.y.max(q.y) }))
}

fn is_blocked_pt(q: P, blds: &[(usize, Vec<P>, (P, P))], waters: &[(Vec<P>, (P, P))]) -> bool {
    blds.iter().any(|(_, r, (lo, hi))| q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y && common::inside(q, r))
        || waters.iter().any(|(r, (lo, hi))| q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y && common::inside(q, r))
}

fn joins_fine(g: &Grid, blds: &[(usize, Vec<P>, (P, P))], waters: &[(Vec<P>, (P, P))], label: u32, main: u32) -> bool {
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for y in 0..g.h {
        for x in 0..g.w {
            if g.cell(x, y) == label {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x0 > x1 || (x1 - x0) > 64 || (y1 - y0) > 64 {
        return false;
    }
    const STEP: f64 = 0.25;
    let bx0 = g.x0 + (x0 - 3).max(0) as f64;
    let by0 = g.y0 + (y0 - 3).max(0) as f64;
    let bx1 = g.x0 + (x1 + 4).min(g.w) as f64;
    let by1 = g.y0 + (y1 + 4).min(g.h) as f64;
    let (w, h) = (((bx1 - bx0) / STEP) as i32, ((by1 - by0) / STEP) as i32);
    if w <= 0 || h <= 0 {
        return false;
    }
    let at = |i: i32, j: i32| P { x: bx0 + (i as f64 + 0.5) * STEP, y: by0 + (j as f64 + 0.5) * STEP };
    let mut seen = vec![false; (w * h) as usize];
    let mut stack = vec![];
    for j in 0..h {
        for i in 0..w {
            let p = at(i, j);
            let gx_i = (p.x - g.x0).floor() as i32;
            let gy_i = (p.y - g.y0).floor() as i32;
            if g.cell(gx_i, gy_i) == label && !is_blocked_pt(p, blds, waters) {
                seen[(j * w + i) as usize] = true;
                stack.push((i, j));
            }
        }
    }
    while let Some((i, j)) = stack.pop() {
        for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (ni, nj) = (i + di, j + dj);
            if ni < 0 || nj < 0 || ni >= w || nj >= h || seen[(nj * w + ni) as usize] {
                continue;
            }
            let p = at(ni, nj);
            if is_blocked_pt(p, blds, waters) {
                continue;
            }
            let gx_i = (p.x - g.x0).floor() as i32;
            let gy_i = (p.y - g.y0).floor() as i32;
            if g.cell(gx_i, gy_i) == main {
                return true;
            }
            seen[(nj * w + ni) as usize] = true;
            stack.push((ni, nj));
        }
    }
    false
}

fn open_barriers_along(m: &mut Map, a: P, b: P, width: f64) {
    for bar in &mut m.barriers {
        let l = line(&bar.line);
        let total = gx::length(&l);
        if total <= 0.0 {
            continue;
        }
        let mut acc = 0.0;
        let mut added = false;
        for seg in l.windows(2) {
            let slen = gx::dist(seg[0], seg[1]);
            if let Some((u, _)) = gx::seg_cross(seg[0], seg[1], a, b) {
                let s = acc + u * slen;
                let s0 = (s - width * 0.5).max(0.0);
                let s1 = (s + width * 0.5).min(total);
                if !bar.gates.iter().any(|g| g.from <= s && g.to >= s) {
                    bar.gates.push(Gate { from: s0, to: s1, vehicle: false, inferred: false, filled_by: "passages".into() });
                    added = true;
                }
            }
            acc += slen;
        }
        if added {
            bar.gates.sort_by(|x, y| x.from.total_cmp(&y.from));
        }
    }
}

pub fn run(c: &mut Ctx) {
    let bld_rings: Vec<(usize, Vec<P>, (P, P))> = c
        .map
        .buildings
        .iter()
        .enumerate()
        .filter(|(_, b)| !b.open)
        .filter_map(|(bi, b)| {
            let r = common::outer(b);
            (r.len() >= 4).then(|| {
                let bb = ring_bbox(&r);
                (bi, r, bb)
            })
        })
        .collect();
    if bld_rings.is_empty() {
        return;
    }
    let mut water_rings: Vec<(Vec<P>, (P, P))> = c
        .map
        .water
        .iter()
        .flat_map(|w| w.rings.iter().map(|r| line(r)))
        .filter(|r| r.len() >= 4)
        .map(|r| {
            let bb = ring_bbox(&r);
            (r, bb)
        })
        .collect();
    for s in c.map.surfaces.iter().filter(|s| s.kind == "water") {
        for r in &s.rings {
            let rl = line(r);
            if rl.len() >= 4 {
                let bb = ring_bbox(&rl);
                water_rings.push((rl, bb));
            }
        }
    }
    let Some(mut grid) = Grid::build(c.map, &bld_rings, &water_rings) else { return };
    let mut failed: Vec<(i32, i32)> = vec![];
    let mut open_fine: Vec<(i32, i32)> = vec![];
    let mut carved: Vec<Passage> = vec![];
    for _ in 0..MAX_ROUNDS {
        let main = grid.largest();
        if main == 0 {
            break;
        }
        let mut first_cell = vec![None; grid.sizes.len()];
        for y in 0..grid.h {
            for x in 0..grid.w {
                let l = grid.cell(x, y) as usize;
                if l != 0 && first_cell[l].is_none() {
                    first_cell[l] = Some((x, y));
                }
            }
        }
        let mut cuts: Vec<(P, P)> = vec![];
        for l in 1..grid.sizes.len() as u32 {
            let Some(first) = first_cell[l as usize] else { continue };
            if l == main || grid.sizes[l as usize] < MIN_PATCH_M2 || failed.contains(&first) || open_fine.contains(&first) {
                continue;
            }
            if joins_fine(&grid, &bld_rings, &water_rings, l, main) {
                open_fine.push(first);
                continue;
            }
            let starts: Vec<(i32, i32)> = (0..grid.h)
                .flat_map(|y| (0..grid.w).map(move |x| (x, y)))
                .filter(|&(x, y)| grid.cell(x, y) == l)
                .collect();
            match grid.shortest_cut_from(&starts, l, main) {
                Some(cut) => cuts.push(cut),
                None => failed.push(first),
            }
        }
        if cuts.is_empty() {
            for (bi, r, (lo, hi)) in &bld_rings {
                let b = &c.map.buildings[*bi];
                if !matches!(b.class.as_str(), "house" | "apartments") {
                    continue;
                }
                let touches_main = r.windows(2).any(|w| {
                    let n = (gx::dist(w[0], w[1]) / 0.5).ceil().max(1.0) as usize;
                    (0..=n).any(|k| grid.touches(gx::lerp(w[0], w[1], k as f64 / n as f64), WALL_REACH_M, main))
                });
                if touches_main {
                    continue;
                }
                let ix0 = ((lo.x - grid.x0).floor() as i32).max(0);
                let iy0 = ((lo.y - grid.y0).floor() as i32).max(0);
                let ix1 = ((hi.x - grid.x0).floor() as i32).min(grid.w - 1);
                let iy1 = ((hi.y - grid.y0).floor() as i32).min(grid.h - 1);
                let mut starts = vec![];
                for y in iy0..=iy1 {
                    for x in ix0..=ix1 {
                        if grid.cell(x, y) == 0 && gx::line_dist(grid.centre(x, y), r) <= 0.8 {
                            starts.push((x, y));
                        }
                    }
                }
                if let Some(cut) = grid.shortest_cut_from(&starts, u32::MAX, main) {
                    if !small_home(b) {
                        cuts.push(cut);
                    }
                }
            }
        }
        if cuts.is_empty() {
            break;
        }
        let mut any = false;
        for (a, b_pt) in cuts {
            let len = gx::dist(a, b_pt);
            if len < 0.5 {
                continue;
            }
            if carved.iter().any(|p| gx::dist(common::p(p.a), a) < 2.0 && gx::dist(common::p(p.b), b_pt) < 2.0) {
                continue;
            }
            let mid = gx::lerp(a, b_pt, 0.5);
            let hit_bld = bld_rings
                .iter()
                .find(|(_, r, (lo, hi))| mid.x >= lo.x && mid.x <= hi.x && mid.y >= lo.y && mid.y <= hi.y && common::inside(mid, r))
                .or_else(|| {
                    bld_rings.iter().find(|(_, r, _)| {
                        [0.25, 0.5, 0.75].into_iter().any(|t| common::inside(gx::lerp(a, b_pt, t), r))
                    })
                })
                .map(|(bi, _, _)| *bi);
            let height = hit_bld
                .map(|bi| (c.map.buildings[bi].eave - 0.3).clamp(2.4, 3.2))
                .unwrap_or(3.0);
            grid.carve_cells(a, b_pt);
            carved.push(Passage { a: pt(a), b: pt(b_pt), width: HALF_WIDTH * 2.0, height, building: hit_bld });
            any = true;
        }
        if !any {
            break;
        }
        grid.flood();
    }
    for p in &carved {
        let (a, b_pt) = (common::p(p.a), common::p(p.b));
        open_barriers_along(c.map, a, b_pt, p.width);
        let dir = gx::norm(gx::sub(b_pt, a));
        let mid = gx::lerp(a, b_pt, 0.5);
        let len = gx::dist(a, b_pt);
        let ring = common::rect(mid, dir, p.width, len);
        let poly = gx::poly_of(&vec![ring.clone()]);
        common::subtract_soft_surfaces(c.map, &poly);
        c.map.surfaces.push(Surface {
            kind: "walk".into(),
            rings: vec![ring],
            lot: None,
            inferred: false,
            source: "fill".into(),
            lift: 0.0,
            area_use: String::new(),
            filled_by: "passages".into(),
            material: "paving".into(),
            colour: vec![],
        });
    }
    if !carved.is_empty() {
        c.ledger.infer("fill/passages: walkable urban passages carved into trapped pockets", carved.len());
        c.map.passages.extend(carved);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::ledger::Ledger;
    use map::schema::Meta;

    #[test]
    fn carves_passage_into_trapped_courtyard() {
        let b = |id: usize, x0: f64, y0: f64, x1: f64, y1: f64| Building {
            id,
            class: "apartments".into(),
            rings: vec![vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]],
            eave: 12.0,
            ridge: 12.0,
            levels: 4.0,
            ..Building::default()
        };
        let mut m = Map {
            meta: Meta { half_size: 40.0, ..Meta::default() },
            buildings: vec![
                b(1, -15.0, -15.0, 15.0, -10.0),
                b(2, -15.0, 10.0, 15.0, 15.0),
                b(3, -15.0, -10.0, -10.0, 10.0),
                b(4, 10.0, -10.0, 15.0, 10.0),
            ],
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: None };
        run(&mut ctx);
        assert!(!m.passages.is_empty(), "expected a carved passage into the enclosed courtyard");
        assert!((m.passages[0].width - 2.6).abs() < 1e-6);
        assert!(m.passages[0].building.is_some());
    }
}
