use area::geom::dist_seg;
use crate::scene::{point_in_polygon, signed_area, Vec2};
use area::RoofFace;
use std::collections::{HashMap, HashSet, VecDeque};

const CELL: f32 = 0.25;
const ON_PLANE_M: f64 = 0.18;
const SAME_TILT: f64 = 0.12;
const SAME_DROP_M: f64 = 0.18;
const FACE_M2: f64 = 1.6;
const FACE_POINTS: usize = 8;
const AXIS_DEG: f64 = 9.0;
const STEP_M: f32 = 0.2;
const JOIN_M: f32 = 0.65;
const BORDER_M: f32 = 0.8;
const MAX_LINES: usize = 36;
const FLAT: f64 = 0.06;
const WELD_M: f64 = 0.5;
const LEVEL_M: f32 = 1.2;
const SCRAP_M2: f32 = 2.2;

type P3 = (f64, f64, f64);
type Plane = [f64; 3];

#[derive(Clone, Copy)]
struct Line {
    n: (f32, f32),
    d: f32,
    weight: f32,
}

fn at(p: &Plane, x: f64, y: f64) -> f64 {
    p[0] * x + p[1] * y + p[2]
}

fn fit(pts: &[P3], of: &[usize]) -> Option<Plane> {
    let n = of.len() as f64;
    let m = of.iter().fold((0.0, 0.0, 0.0), |m, &i| (m.0 + pts[i].0 / n, m.1 + pts[i].1 / n, m.2 + pts[i].2 / n));
    let (mut xx, mut xy, mut yy, mut xz, mut yz) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &i in of {
        let (x, y, z) = (pts[i].0 - m.0, pts[i].1 - m.1, pts[i].2 - m.2);
        xx += x * x;
        xy += x * y;
        yy += y * y;
        xz += x * z;
        yz += y * z;
    }
    let det = xx * yy - xy * xy;
    if of.len() < 3 || det < 1e-6 * (xx + yy).powi(2).max(1e-9) {
        return None;
    }
    let (a, b) = ((xz * yy - yz * xy) / det, (yz * xx - xz * xy) / det);
    Some([a, b, m.2 - a * m.0 - b * m.1])
}

fn off(pts: &[P3], of: &[usize], p: &Plane) -> f64 {
    (of.iter().map(|&i| (at(p, pts[i].0, pts[i].1) - pts[i].2).powi(2)).sum::<f64>() / of.len().max(1) as f64).sqrt()
}

fn key(x: f64, y: f64, r: f64) -> (i32, i32) {
    ((x / r).floor() as i32, (y / r).floor() as i32)
}

fn neighbours(pts: &[P3], r: f64) -> Vec<Vec<usize>> {
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, p) in pts.iter().enumerate() {
        grid.entry(key(p.0, p.1, r)).or_default().push(i);
    }
    pts.iter().map(|p| {
        let (kx, ky) = key(p.0, p.1, r);
        (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (kx + dx, ky + dy))).filter_map(|k| grid.get(&k)).flatten().copied()
            .filter(|&j| (pts[j].0 - p.0).hypot(pts[j].1 - p.1) <= r && (pts[j].2 - p.2).abs() <= 2.0 * r).collect()
    }).collect()
}

fn regions(pts: &[P3], density: f64, m2: f64) -> Vec<(Plane, Vec<usize>)> {
    let near = neighbours(pts, (2.2 / density.sqrt()).clamp(0.8, 2.6));
    let own: Vec<Option<(Plane, f64)>> = near.iter().map(|q| fit(pts, q).filter(|_| q.len() >= 5).map(|p| (p, off(pts, q, &p)))).collect();
    let mut seeds: Vec<usize> = (0..pts.len()).filter(|&i| own[i].is_some_and(|o| o.1 < 0.14 && o.0[0].hypot(o.0[1]) < 2.2)).collect();
    seeds.sort_by(|&a, &b| own[a].unwrap().1.total_cmp(&own[b].unwrap().1));
    let least = ((FACE_M2.min(0.12 * m2) * density) as usize).max(FACE_POINTS).max(pts.len() / 100);
    let mut taken = vec![false; pts.len()];
    let mut out: Vec<(Plane, Vec<usize>)> = Vec::new();
    for s in seeds {
        if taken[s] {
            continue;
        }
        let mut plane = own[s].unwrap().0;
        let mut held = vec![s];
        let mut seen: HashSet<usize> = HashSet::from([s]);
        let mut queue = VecDeque::from([s]);
        let mut fitted = 1;
        while let Some(i) = queue.pop_front() {
            for &j in &near[i] {
                if taken[j] || seen.contains(&j) || (at(&plane, pts[j].0, pts[j].1) - pts[j].2).abs() > ON_PLANE_M {
                    continue;
                }
                let tilt = own[j].map_or(f64::MAX, |o| (o.0[0] - plane[0]).hypot(o.0[1] - plane[1]));
                if tilt > 0.35 && own[j].is_some_and(|o| o.1 < 0.12) {
                    continue;
                }
                seen.insert(j);
                held.push(j);
                queue.push_back(j);
            }
            if held.len() >= 6 && held.len() * 2 >= fitted * 3 {
                if let Some(p) = fit(pts, &held) {
                    plane = p;
                }
                fitted = held.len();
            }
        }
        if held.len() < least {
            continue;
        }
        let Some(plane) = fit(pts, &held) else { continue };
        for &i in &held {
            taken[i] = true;
        }
        out.push((plane, held));
    }
    out
}

fn merged(pts: &[P3], mut list: Vec<(Plane, Vec<usize>)>) -> Vec<(Plane, Vec<usize>)> {
    let centre = |of: &[usize]| {
        let n = of.len() as f64;
        of.iter().fold((0.0, 0.0), |c, &i| (c.0 + pts[i].0 / n, c.1 + pts[i].1 / n))
    };
    loop {
        let pair = (0..list.len()).flat_map(|i| (i + 1..list.len()).map(move |j| (i, j))).find(|&(i, j)| {
            let (a, b) = (&list[i], &list[j]);
            let (ca, cb) = (centre(&a.1), centre(&b.1));
            (a.0[0] - b.0[0]).hypot(a.0[1] - b.0[1]) < SAME_TILT && [ca, cb].iter().all(|c| (at(&a.0, c.0, c.1) - at(&b.0, c.0, c.1)).abs() < SAME_DROP_M)
        });
        let Some((i, j)) = pair else { return list };
        let b = list.swap_remove(j);
        list[i].1.extend(b.1);
        if let Some(p) = fit(pts, &list[i].1) {
            list[i].0 = p;
        }
    }
}

fn squared(pts: &[P3], plane: &Plane, of: &[usize], axis: (f64, f64)) -> Plane {
    let slope = plane[0].hypot(plane[1]);
    let n = of.len() as f64;
    let m = of.iter().fold((0.0, 0.0, 0.0), |m, &i| (m.0 + pts[i].0 / n, m.1 + pts[i].1 / n, m.2 + pts[i].2 / n));
    if slope < FLAT {
        return [0.0, 0.0, m.2];
    }
    let dirs = [axis, (-axis.1, axis.0)];
    let turned = |d: &(f64, f64)| ((plane[0] * d.0 + plane[1] * d.1).abs() / slope).min(1.0).acos().to_degrees();
    let best = dirs.iter().min_by(|a, b| turned(a).total_cmp(&turned(b))).unwrap();
    if turned(best) > AXIS_DEG {
        return *plane;
    }
    let (mut tt, mut tz) = (0.0, 0.0);
    for &i in of {
        let t = (pts[i].0 - m.0) * best.0 + (pts[i].1 - m.1) * best.1;
        tt += t * t;
        tz += t * (pts[i].2 - m.2);
    }
    let s = tz / tt.max(1e-9);
    let p = [best.0 * s, best.1 * s, m.2 - s * (best.0 * m.0 + best.1 * m.1)];
    if off(pts, of, &p) < off(pts, of, plane) + 0.05 { p } else { *plane }
}

struct Labels {
    w: usize,
    h: usize,
    o: Vec2,
    of: Vec<u8>,
}

const OUT: u8 = u8::MAX;

impl Labels {
    fn centre(&self, i: usize) -> Vec2 {
        Vec2::new(self.o.x + ((i % self.w) as f32 + 0.5) * CELL, self.o.y + ((i / self.w) as f32 + 0.5) * CELL)
    }

    fn new(poly: &[Vec2], pts: &[P3], list: &[(Plane, Vec<usize>)]) -> Labels {
        let (lo, hi) = crate::scene::bbox(poly);
        let (w, h) = (((hi.x - lo.x) / CELL).ceil() as usize + 1, ((hi.y - lo.y) / CELL).ceil() as usize + 1);
        let mut l = Labels { w, h, o: lo, of: vec![OUT; w * h] };
        let mut votes = vec![0f32; w * h * list.len()];
        let reach = 4i32;
        for (k, (_, held)) in list.iter().enumerate() {
            for &i in held {
                let (x, y) = (pts[i].0 as f32 - lo.x, pts[i].1 as f32 - lo.y);
                let (cx, cy) = ((x / CELL) as i32, (y / CELL) as i32);
                for j in (cy - reach).max(0)..=(cy + reach).min(h as i32 - 1) {
                    for c in (cx - reach).max(0)..=(cx + reach).min(w as i32 - 1) {
                        let d2 = ((c as f32 + 0.5) * CELL - x).powi(2) + ((j as f32 + 0.5) * CELL - y).powi(2);
                        votes[(j as usize * w + c as usize) * list.len() + k] += (-d2 / 0.16).exp();
                    }
                }
            }
        }
        let inside: Vec<bool> = (0..w * h).map(|i| point_in_polygon(l.centre(i), poly)).collect();
        for i in (0..w * h).filter(|&i| inside[i]) {
            let v = &votes[i * list.len()..(i + 1) * list.len()];
            let k = (0..v.len()).max_by(|&a, &b| v[a].total_cmp(&v[b])).unwrap();
            if v[k] > 0.02 {
                l.of[i] = k as u8;
            }
        }
        let mut queue: VecDeque<usize> = (0..w * h).filter(|&i| l.of[i] != OUT).collect();
        while let Some(i) = queue.pop_front() {
            for j in l.beside(i) {
                if inside[j] && l.of[j] == OUT {
                    l.of[j] = l.of[i];
                    queue.push_back(j);
                }
            }
        }
        for _ in 0..4 {
            let old = l.of.clone();
            for i in (0..w * h).filter(|&i| inside[i]) {
                let (x, y) = ((i % w) as i32, (i / w) as i32);
                let mut score: HashMap<u8, f32> = HashMap::new();
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (a, b) = (x + dx, y + dy);
                        if a >= 0 && b >= 0 && a < w as i32 && b < h as i32 && old[b as usize * w + a as usize] != OUT {
                            *score.entry(old[b as usize * w + a as usize]).or_default() += 0.25;
                        }
                    }
                }
                let total: f32 = votes[i * list.len()..(i + 1) * list.len()].iter().sum::<f32>().max(0.3);
                let best = score.iter().map(|(&k, s)| (k, s + 2.0 * votes[i * list.len() + k as usize] / total)).max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
                if let Some((k, _)) = best {
                    l.of[i] = k;
                }
            }
        }
        l
    }

    fn beside(&self, i: usize) -> Vec<usize> {
        let (c, r) = (i % self.w, i / self.w);
        [(c > 0).then(|| i - 1), (c + 1 < self.w).then_some(i + 1), (r > 0).then(|| i - self.w), (r + 1 < self.h).then_some(i + self.w)].into_iter().flatten().collect()
    }

    fn borders(&self) -> HashMap<(u8, u8), Vec<(Vec2, bool)>> {
        let mut out: HashMap<(u8, u8), Vec<(Vec2, bool)>> = HashMap::new();
        for i in 0..self.of.len() {
            for (j, upright) in [((i % self.w + 1 < self.w).then_some(i + 1), true), ((i + self.w < self.of.len()).then_some(i + self.w), false)] {
                let Some(j) = j else { continue };
                let (a, b) = (self.of[i], self.of[j]);
                if a != b && a != OUT && b != OUT {
                    let (p, q) = (self.centre(i), self.centre(j));
                    out.entry((a.min(b), a.max(b))).or_default().push((Vec2::new((p.x + q.x) * 0.5, (p.y + q.y) * 0.5), upright));
                }
            }
        }
        out
    }
}

fn steps(spots: &[(Vec2, bool)], upright: bool) -> Vec<Line> {
    let mut at: Vec<f32> = spots.iter().filter(|s| s.1 == upright).map(|s| if upright { s.0.x } else { s.0.y }).collect();
    at.sort_by(f32::total_cmp);
    let mut out = Vec::new();
    let mut k = 0;
    while k < at.len() {
        let e = k + at[k..].iter().take_while(|v| **v - at[k] < 2.5 * CELL).count();
        let weight = (e - k) as f32 * CELL;
        if weight >= BORDER_M {
            let mean = at[k..e].iter().sum::<f32>() / (e - k) as f32;
            out.push(Line { n: if upright { (1.0, 0.0) } else { (0.0, 1.0) }, d: mean, weight });
        }
        k = e;
    }
    out
}

fn lines(labels: &Labels, planes: &[Plane]) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut borders: Vec<_> = labels.borders().into_iter().collect();
    borders.sort_by_key(|b| b.0);
    for ((a, b), spots) in borders {
        let (p, q) = (planes[a as usize], planes[b as usize]);
        let n = ((p[0] - q[0]) as f32, (p[1] - q[1]) as f32);
        let l = n.0.hypot(n.1);
        let mut rest = spots.clone();
        if l > 0.1 {
            let line = Line { n: (n.0 / l, n.1 / l), d: (q[2] - p[2]) as f32 / l, weight: 0.0 };
            let on = |s: &(Vec2, bool)| (line.n.0 * s.0.x + line.n.1 * s.0.y - line.d).abs() < JOIN_M;
            let hit = spots.iter().filter(|s| on(s)).count();
            if hit as f32 * CELL >= BORDER_M && hit * 5 >= spots.len() * 2 {
                out.push(Line { weight: hit as f32 * CELL * 1.5, ..line });
                rest.retain(|s| !on(s));
            }
        }
        let apart = rest.iter().filter(|s| (at(&p, s.0.x as f64, s.0.y as f64) - at(&q, s.0.x as f64, s.0.y as f64)).abs() as f32 > STEP_M).count();
        if apart * 2 >= rest.len() {
            out.extend(steps(&rest, true));
            out.extend(steps(&rest, false));
        }
    }
    out
}

fn alike(a: &Line, b: &Line) -> bool {
    let dot = a.n.0 * b.n.0 + a.n.1 * b.n.1;
    dot.abs() > 0.9994 && (a.d - b.d * dot.signum()).abs() < 0.2
}

fn split(cells: Vec<Vec<Vec2>>, l: &Line) -> Vec<Vec<Vec2>> {
    let mut out = Vec::with_capacity(cells.len() + 8);
    for c in cells {
        let side: Vec<f32> = c.iter().map(|p| l.n.0 * p.x + l.n.1 * p.y - l.d).map(|v| if v.abs() < 0.06 { 0.0 } else { v }).collect();
        if side.iter().all(|v| *v >= 0.0) || side.iter().all(|v| *v <= 0.0) {
            out.push(c);
            continue;
        }
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for i in 0..c.len() {
            let j = (i + 1) % c.len();
            if side[i] >= 0.0 {
                a.push(c[i]);
            }
            if side[i] <= 0.0 {
                b.push(c[i]);
            }
            if side[i] * side[j] < 0.0 {
                let t = side[i] / (side[i] - side[j]);
                let p = Vec2::new(c[i].x + (c[j].x - c[i].x) * t, c[i].y + (c[j].y - c[i].y) * t);
                a.push(p);
                b.push(p);
            }
        }
        out.extend([a, b].into_iter().filter(|p| p.len() >= 3));
    }
    out
}

fn mid(c: &[Vec2]) -> Vec2 {
    let n = c.len() as f32;
    Vec2::new(c.iter().map(|p| p.x).sum::<f32>() / n, c.iter().map(|p| p.y).sum::<f32>() / n)
}

fn knot(p: Vec2) -> (i32, i32) {
    ((p.x * 100.0).round() as i32, (p.y * 100.0).round() as i32)
}

fn joined(cells: &[Vec<Vec2>]) -> Option<Vec<Vec<Vec2>>> {
    let mut next: HashMap<(i32, i32), Vec<(i32, i32)>> = HashMap::new();
    let mut spot: HashMap<(i32, i32), Vec2> = HashMap::new();
    let mut held: HashSet<((i32, i32), (i32, i32))> = HashSet::new();
    for c in cells {
        for i in 0..c.len() {
            let (a, b) = (knot(c[i]), knot(c[(i + 1) % c.len()]));
            spot.entry(a).or_insert(c[i]);
            if a != b && !held.remove(&(b, a)) {
                held.insert((a, b));
            }
        }
    }
    let mut rows: Vec<_> = held.into_iter().collect();
    rows.sort_unstable();
    for (a, b) in rows {
        next.entry(a).or_default().push(b);
    }
    let mut starts: Vec<_> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut rings = Vec::new();
    for s in starts {
        while let Some(mut cur) = next.get_mut(&s).and_then(Vec::pop) {
            let mut ring = vec![spot[&s]];
            while cur != s {
                ring.push(spot[&cur]);
                cur = next.get_mut(&cur)?.pop()?;
            }
            rings.push(ring);
        }
    }
    let (mut outer, holes): (Vec<Vec<Vec2>>, Vec<Vec<Vec2>>) = rings.into_iter().filter(|r| r.len() >= 3).partition(|r| signed_area(r) > 0.0);
    for h in holes {
        let home = outer.iter_mut().find(|o| h.iter().any(|p| point_in_polygon(*p, o)) || point_in_polygon(mid(&h), o))?;
        let far = |a: Vec2, b: Vec2| (a.x - b.x).hypot(a.y - b.y);
        let (i, j) = (0..home.len()).flat_map(|i| (0..h.len()).map(move |j| (i, j))).min_by(|a, b| far(home[a.0], h[a.1]).total_cmp(&far(home[b.0], h[b.1])))?;
        let way: Vec<Vec2> = (0..=h.len()).map(|k| h[(j + k) % h.len()]).chain([home[i]]).collect();
        home.splice(i + 1..i + 1, way);
    }
    (!outer.is_empty()).then_some(outer)
}

fn groups(cells: &[Vec<Vec2>]) -> Vec<Vec<usize>> {
    let mut by: HashMap<((i32, i32), (i32, i32)), usize> = HashMap::new();
    let mut root: Vec<usize> = (0..cells.len()).collect();
    fn top(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    for (i, c) in cells.iter().enumerate() {
        for k in 0..c.len() {
            let (a, b) = (knot(c[k]), knot(c[(k + 1) % c.len()]));
            if let Some(&j) = by.get(&(b, a)) {
                let (x, y) = (top(&mut root, i), top(&mut root, j));
                root[x] = y;
            }
            by.insert((a, b), i);
        }
    }
    let mut out: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..cells.len() {
        out.entry(top(&mut root, i)).or_default().push(i);
    }
    let mut out: Vec<_> = out.into_values().collect();
    out.sort();
    out
}

fn settled(cells: &[Vec<Vec2>], of: &mut [u8], planes: &[Plane], least: f32) {
    let mut beside: Vec<Vec<(usize, f32)>> = vec![Vec::new(); cells.len()];
    let mut sides: HashMap<((i32, i32), (i32, i32)), usize> = HashMap::new();
    for (i, c) in cells.iter().enumerate() {
        for k in 0..c.len() {
            let (p, q) = (c[k], c[(k + 1) % c.len()]);
            let (a, b) = (knot(p), knot(q));
            if let Some(&j) = sides.get(&(b, a)) {
                let l = (p.x - q.x).hypot(p.y - q.y);
                beside[i].push((j, l));
                beside[j].push((i, l));
            }
            sides.insert((a, b), i);
        }
    }
    let area: Vec<f32> = cells.iter().map(|c| signed_area(c).abs()).collect();
    for _ in 0..cells.len() {
        let mut part = vec![usize::MAX; cells.len()];
        let mut parts: Vec<Vec<usize>> = Vec::new();
        for s in 0..cells.len() {
            if part[s] != usize::MAX {
                continue;
            }
            part[s] = parts.len();
            let mut held = vec![s];
            let mut k = 0;
            while k < held.len() {
                for &(j, l) in &beside[held[k]] {
                    if l > 0.05 && part[j] == usize::MAX && of[j] == of[s] {
                        part[j] = parts.len();
                        held.push(j);
                    }
                }
                k += 1;
            }
            parts.push(held);
        }
        let size = |h: &Vec<usize>| h.iter().map(|&i| area[i]).sum::<f32>();
        let Some(scrap) = parts.iter().filter(|h| size(h) < least && h.iter().any(|&i| beside[i].iter().any(|b| of[b.0] != of[i]))).min_by(|a, b| size(a).total_cmp(&size(b))) else { return };
        let own = planes[of[scrap[0]] as usize];
        let cost = |k: u8| scrap.iter().map(|&i| { let m = mid(&cells[i]); area[i] as f64 * (at(&planes[k as usize], m.x as f64, m.y as f64) - at(&own, m.x as f64, m.y as f64)).abs() }).sum::<f64>();
        let near: HashSet<u8> = scrap.iter().flat_map(|&i| &beside[i]).map(|b| of[b.0]).filter(|k| *k != of[scrap[0]]).collect();
        let Some(k) = near.into_iter().min_by(|a, b| cost(*a).total_cmp(&cost(*b)).then(a.cmp(b))) else { return };
        for &i in scrap {
            of[i] = k;
        }
    }
}

pub fn build(points: &[P3], footprint: &[Vec2]) -> Option<Vec<RoofFace>> {
    let m2 = signed_area(footprint).abs();
    let density = points.len() as f64 / m2 as f64;
    if m2 < 8.0 || density < 0.5 || points.len() < 15 {
        return None;
    }
    let k = footprint.len();
    let (a, b) = (0..k).map(|i| (footprint[i], footprint[(i + 1) % k])).max_by(|x, y| (x.1.x - x.0.x).hypot(x.1.y - x.0.y).total_cmp(&(y.1.x - y.0.x).hypot(y.1.y - y.0.y)))?;
    let l = (b.x - a.x).hypot(b.y - a.y).max(1e-3);
    let u = ((b.x - a.x) / l, (b.y - a.y) / l);
    let mut poly: Vec<Vec2> = footprint.iter().map(|p| Vec2::new(p.x * u.0 + p.y * u.1, p.y * u.0 - p.x * u.1)).collect();
    if signed_area(&poly) < 0.0 {
        poly.reverse();
    }
    let pts: Vec<P3> = points.iter().map(|p| (p.0 * u.0 as f64 + p.1 * u.1 as f64, p.1 * u.0 as f64 - p.0 * u.1 as f64, p.2)).collect();
    let mut list = merged(&pts, regions(&pts, density, m2 as f64));
    list.truncate(OUT as usize);
    let caught: usize = list.iter().map(|r| r.1.len()).sum();
    if list.is_empty() || caught * 2 < pts.len() {
        return None;
    }
    let planes: Vec<Plane> = list.iter().map(|(p, held)| squared(&pts, p, held, (1.0, 0.0))).collect();
    let labels = Labels::new(&poly, &pts, &list);
    let walls: Vec<Line> = (0..k).filter_map(|i| {
        let (a, b) = (poly[i], poly[(i + 1) % k]);
        let l = (b.x - a.x).hypot(b.y - a.y);
        let n = ((b.y - a.y) / l.max(1e-6), (a.x - b.x) / l.max(1e-6));
        (l > 0.05).then_some(Line { n, d: n.0 * a.x + n.1 * a.y, weight: l })
    }).collect();
    let mut inner = lines(&labels, &planes);
    inner.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    let mut cuts: Vec<Line> = Vec::new();
    for w in walls {
        if !cuts.iter().any(|c| c.n == w.n && c.d == w.d) {
            cuts.push(w);
        }
    }
    let outer = cuts.len();
    for l in inner {
        if cuts.len() < outer + MAX_LINES && !cuts[outer..].iter().any(|c| alike(c, &l)) {
            let wall = cuts[..outer].iter().find(|c| alike(c, &l)).copied();
            if wall.is_none() {
                cuts.push(l);
            }
        }
    }
    let (lo, hi) = crate::scene::bbox(&poly);
    let mut cells = vec![vec![Vec2::new(lo.x - 1.0, lo.y - 1.0), Vec2::new(hi.x + 1.0, lo.y - 1.0), Vec2::new(hi.x + 1.0, hi.y + 1.0), Vec2::new(lo.x - 1.0, hi.y + 1.0)]];
    for l in &cuts {
        cells = split(cells, l);
    }
    cells.retain(|c| point_in_polygon(mid(c), &poly));
    let spots: Vec<(Vec2, u8)> = (0..labels.of.len()).filter(|&i| labels.of[i] != OUT).map(|i| (labels.centre(i), labels.of[i])).collect();
    let mut of: Vec<u8> = cells.iter().map(|c| {
        let mut n: HashMap<u8, usize> = HashMap::new();
        for s in spots.iter().filter(|s| point_in_polygon(s.0, c)) {
            *n.entry(s.1).or_default() += 1;
        }
        let m = mid(c);
        n.into_iter().max_by_key(|e| (e.1, std::cmp::Reverse(e.0))).map(|e| e.0).unwrap_or_else(|| spots.iter().min_by(|a, b| (a.0.x - m.x).hypot(a.0.y - m.y).total_cmp(&(b.0.x - m.x).hypot(b.0.y - m.y))).map_or(0, |s| s.1))
    }).collect();
    let top = points.iter().map(|p| p.2).fold(f64::MIN, f64::max);
    let floor = points.iter().map(|p| p.2).fold(f64::MAX, f64::min);
    for (i, c) in cells.iter().enumerate() {
        let strays = |k: usize| c.iter().map(|p| at(&planes[k], p.x as f64, p.y as f64)).map(|z| (z - top - 0.3).max(floor - 0.8 - z).max(0.0)).fold(0.0, f64::max);
        if strays(of[i] as usize) > 0.0 {
            let m = mid(c);
            let mut near: Vec<(f64, f64)> = pts.iter().map(|p| ((p.0 - m.x as f64).hypot(p.1 - m.y as f64), p.2)).collect();
            near.sort_by(|a, b| a.0.total_cmp(&b.0));
            let z = near.iter().take(5).map(|n| n.1).sum::<f64>() / near.len().min(5) as f64;
            let cost = |k: usize| 4.0 * strays(k) + (at(&planes[k], m.x as f64, m.y as f64) - z).abs();
            of[i] = (0..planes.len()).min_by(|&a, &b| cost(a).total_cmp(&cost(b))).unwrap() as u8;
        }
    }
    settled(&cells, &mut of, &planes, SCRAP_M2.min(0.08 * m2));
    let mut meets: HashMap<(i32, i32), Vec<f64>> = HashMap::new();
    for (c, k) in cells.iter().zip(&of) {
        for p in c {
            meets.entry(knot(*p)).or_default().push(at(&planes[*k as usize], p.x as f64, p.y as f64));
        }
    }
    let level = |k: usize, p: Vec2| {
        let z = at(&planes[k], p.x as f64, p.y as f64);
        let Some(all) = meets.get(&knot(p)) else { return z };
        let mut v = all.clone();
        v.sort_by(f64::total_cmp);
        let part = v.chunk_by(|a, b| b - a < WELD_M).find(|c| c[0] - 1e-9 <= z && z <= c[c.len() - 1] + 1e-9);
        part.filter(|c| c[c.len() - 1] - c[0] < 2.0 * WELD_M).map_or(z, |c| c.iter().sum::<f64>() / c.len() as f64)
    };
    let world = |p: Vec2, z: f64| [p.x * u.0 - p.y * u.1, p.x * u.1 + p.y * u.0, z as f32];
    let mut out = Vec::new();
    for k in 0..planes.len() {
        let mine: Vec<Vec<Vec2>> = cells.iter().zip(&of).filter(|(_, o)| **o as usize == k).map(|(c, _)| c.clone()).collect();
        for g in groups(&mine) {
            let part: Vec<Vec<Vec2>> = g.iter().map(|&i| mine[i].clone()).collect();
            let rings = joined(&part).unwrap_or(part);
            out.extend(rings.into_iter().map(|r| RoofFace { vertices: r.iter().map(|p| world(*p, level(k, *p))).collect() }));
        }
    }
    let (low, high) = out.iter().flat_map(|f| &f.vertices).fold((f32::MAX, f32::MIN), |(a, z), v| (a.min(v[2]), z.max(v[2])));
    if low < 1.2 || high > top as f32 + 1.0 {
        return None;
    }
    let mut drops = Vec::new();
    for (i, c) in cells.iter().enumerate() {
        for e in 0..c.len() {
            let (a, b) = (c[e], c[(e + 1) % c.len()]);
            let Some(j) = (0..cells.len()).find(|&j| j > i && of[j] != of[i] && (0..cells[j].len()).any(|f| knot(cells[j][f]) == knot(b) && knot(cells[j][(f + 1) % cells[j].len()]) == knot(a))) else { continue };
            let z = |k: u8, p: Vec2| level(k as usize, p);
            let (za_i, zb_i, za_j, zb_j) = (z(of[i], a), z(of[i], b), z(of[j], a), z(of[j], b));
            let (d0, d1) = (za_i - za_j, zb_i - zb_j);
            let len = (a.x - b.x).hypot(a.y - b.y);
            if d0.abs().max(d1.abs()) <= STEP_M as f64 || len <= 0.1 {
                continue;
            }
            if d0 * d1 < 0.0 {
                let t = (d0 / (d0 - d1)) as f32;
                let m = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                let zm = za_i + (zb_i - za_i) * t as f64;
                if d0.abs() > STEP_M as f64 && (a.x - m.x).hypot(a.y - m.y) > 0.1 {
                    drops.push(RoofFace { vertices: vec![world(a, za_i), world(m, zm), world(a, za_j)] });
                }
                if d1.abs() > STEP_M as f64 && (m.x - b.x).hypot(m.y - b.y) > 0.1 {
                    drops.push(RoofFace { vertices: vec![world(m, zm), world(b, zb_i), world(b, zb_j)] });
                }
            } else if d0.abs() <= 1e-4 {
                drops.push(RoofFace { vertices: vec![world(a, za_i), world(b, zb_i), world(b, zb_j)] });
            } else if d1.abs() <= 1e-4 {
                drops.push(RoofFace { vertices: vec![world(a, za_i), world(b, zb_i), world(a, za_j)] });
            } else {
                drops.push(RoofFace { vertices: vec![world(a, za_i), world(b, zb_i), world(b, zb_j), world(a, za_j)] });
            }
        }
    }
    out.extend(drops);
    Some(out)
}

pub fn eave(faces: &[RoofFace], footprint: &[Vec2]) -> f32 {
    let mut z: Vec<f32> = Vec::new();
    for i in 0..footprint.len() {
        let (a, b) = (footprint[i], footprint[(i + 1) % footprint.len()]);
        let n = ((b.x - a.x).hypot(b.y - a.y) / 0.5).ceil().max(1.0) as usize;
        z.extend((0..n).filter_map(|k| {
            let t = (k as f32 + 0.5) / n as f32;
            let p = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            faces.iter().filter_map(|f| f.height_at(p)).max_by(f32::total_cmp)
        }));
    }
    z.sort_by(f32::total_cmp);
    z.get(z.len() * 2 / 5).copied().unwrap_or(0.0)
}

pub fn parted(faces: &[RoofFace], footprint: &[Vec2]) -> Vec<Vec2> {
    let ends: Vec<Vec2> = faces.iter().filter(|f| f.plane().is_none() && f.vertices.len() == 4).flat_map(|f| [(0, 3), (1, 2)].map(|(i, j)| (f.vertices[i], f.vertices[j])))
        .filter(|(p, q)| (p[2] - q[2]).abs() > LEVEL_M).map(|(p, _)| Vec2::new(p[0], p[1])).collect();
    (0..footprint.len()).flat_map(|i| {
        let (a, b) = (footprint[i], footprint[(i + 1) % footprint.len()]);
        let from = |p: &Vec2| (p.x - a.x).hypot(p.y - a.y);
        let mut on: Vec<Vec2> = ends.iter().copied().filter(|p| dist_seg(*p, a, b) < 0.04 && from(p) > 0.6 && (p.x - b.x).hypot(p.y - b.y) > 0.6).collect();
        on.sort_by(|p, q| from(p).total_cmp(&from(q)));
        on.dedup_by(|p, q| (p.x - q.x).hypot(p.y - q.y) < 0.6);
        std::iter::once(a).chain(on)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    fn sampled(poly: &[Vec2], z: impl Fn(f32, f32) -> f32) -> Vec<P3> {
        let (lo, hi) = crate::scene::bbox(poly);
        let mut out = Vec::new();
        let mut y = lo.y + 0.2;
        while y < hi.y {
            let mut x = lo.x + 0.2;
            while x < hi.x {
                if point_in_polygon(Vec2::new(x, y), poly) {
                    let jitter = ((x * 12.9898 + y * 78.233).sin() * 43758.547).fract() * 0.04;
                    out.push((x as f64, y as f64, (z(x, y) + jitter) as f64));
                }
                x += 0.45;
            }
            y += 0.45;
        }
        out
    }

    fn height(faces: &[RoofFace], p: Vec2) -> f32 {
        faces.iter().filter_map(|f| f.height_at(p)).fold(f32::MIN, f32::max)
    }

    fn check(poly: &[Vec2], z: impl Fn(f32, f32) -> f32) -> Vec<RoofFace> {
        let pts = sampled(poly, &z);
        let faces = build(&pts, poly).expect("faces");
        let bad = pts.iter().filter(|p| (height(&faces, Vec2::new(p.0 as f32, p.1 as f32)) - p.2 as f32).abs() > 0.3).count();
        assert!(bad * 20 < pts.len(), "{bad} of {} off", pts.len());
        faces
    }

    fn sloped(f: &[RoofFace]) -> usize {
        f.iter().filter(|f| f.plane().is_some()).count()
    }

    #[test]
    fn a_gable_is_two_faces_meeting_at_the_ridge() {
        let f = check(&rect(0.0, 0.0, 14.0, 8.0), |_, y| 3.0 + 0.6 * (4.0 - (y - 4.0).abs()));
        assert_eq!(sloped(&f), 2);
    }

    #[test]
    fn a_hip_is_four_faces() {
        let f = check(&rect(0.0, 0.0, 16.0, 9.0), |x, y| 3.0 + 0.6 * y.min(9.0 - y).min(x).min(16.0 - x));
        assert_eq!(sloped(&f), 4);
    }

    #[test]
    fn a_cross_gable_keeps_its_valleys() {
        let poly = vec![Vec2::new(0.0, 0.0), Vec2::new(16.0, 0.0), Vec2::new(16.0, 8.0), Vec2::new(11.0, 8.0), Vec2::new(11.0, 13.0), Vec2::new(5.0, 13.0), Vec2::new(5.0, 8.0), Vec2::new(0.0, 8.0)];
        let main = |y: f32| 3.0 + 0.6 * (4.0 - (y - 4.0).abs());
        let wing = |x: f32| 3.0 + 0.6 * (3.0 - (x - 8.0).abs());
        let f = check(&poly, |x, y| if y > 8.0 { wing(x) } else if y > 4.0 && (x - 8.0).abs() < 3.0 { main(y).max(wing(x)) } else { main(y) });
        assert_eq!(sloped(&f), 4);
    }

    #[test]
    fn a_low_garage_wing_is_a_separate_roof_with_a_drop() {
        let poly = rect(0.0, 0.0, 17.0, 8.0);
        let f = check(&poly, |x, y| if x < 11.0 { 5.6 + 0.6 * (4.0 - (y - 4.0).abs()) } else { 2.7 + 0.4 * (4.0 - (y - 4.0).abs()) });
        assert_eq!(sloped(&f), 4);
        assert!(f.iter().any(|f| f.plane().is_none()));
    }

    #[test]
    fn a_dormer_stands_out_of_its_slope() {
        let f = check(&rect(0.0, 0.0, 14.0, 10.0), |x, y| {
            let main = 3.0 + 0.8 * (5.0 - (y - 5.0).abs());
            if (5.0..9.0).contains(&x) && (1.0..4.5).contains(&y) { main.max(6.2) } else { main }
        });
        assert!(sloped(&f) >= 3);
    }
}
