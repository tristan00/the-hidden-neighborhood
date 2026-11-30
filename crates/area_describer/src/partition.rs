use crate::planes::{self, MPP};
use crate::scene::{BuildingKind, Scene, Vec2};
use std::collections::{BTreeMap, BTreeSet};

const PERSIST: f32 = 0.06;
const MASK: f32 = 0.5;
const WEAK: f32 = 0.3;
const HOME_PX: u32 = 100;
const WHOLE_PX: usize = 1600;
const MIN_PX: usize = 240;
const TOL: f32 = 1.1;
const TOL_SHARED: f32 = 2.4;
const TOL_SIZE: f32 = 0.06;
const WINDOW: usize = 1;
const PASSES: usize = 2;

type P = (i32, i32);

fn blur(v: &[f32], n: usize) -> Vec<f32> {
    let pass = |src: &[f32], step: usize, stride: usize| {
        let mut out = vec![0.0; n * n];
        for i in 0..n {
            for j in 0..n {
                let at = |k: usize| src[i * stride + k * step];
                out[i * stride + j * step] = 0.25 * at(j.saturating_sub(1)) + 0.5 * at(j) + 0.25 * at((j + 1).min(n - 1));
            }
        }
        out
    };
    let mut v = v.to_vec();
    for _ in 0..2 {
        v = pass(&v, 1, n);
        v = pass(&v, n, 1);
    }
    v
}

fn root(up: &mut [u32], mut i: u32) -> u32 {
    while up[i as usize] != i {
        up[i as usize] = up[up[i as usize] as usize];
        i = up[i as usize];
    }
    i
}

fn around(i: usize, n: usize) -> impl Iterator<Item = usize> {
    let (r, c) = (i / n, i % n);
    [(r > 0).then(|| i - n), (c > 0).then(|| i - 1), (c + 1 < n).then(|| i + 1), (r + 1 < n).then(|| i + n)].into_iter().flatten()
}

fn basins(n: usize, zone: &[u32], level: &[f32]) -> Vec<u32> {
    let mut order: Vec<u32> = (0..(n * n) as u32).filter(|&i| zone[i as usize] > 0).collect();
    order.sort_by(|&a, &b| level[b as usize].total_cmp(&level[a as usize]).then(a.cmp(&b)));
    let mut lab = vec![0u32; n * n];
    let mut up = vec![0u32];
    let mut peak = vec![0f32];
    for &i in &order {
        let v = level[i as usize];
        let mut best = 0u32;
        for j in around(i as usize, n) {
            if lab[j] == 0 || zone[j] != zone[i as usize] {
                continue;
            }
            let r = root(&mut up, lab[j]);
            if best == 0 {
                best = r;
            } else if r != best {
                let (hi, lo) = if peak[r as usize] > peak[best as usize] { (r, best) } else { (best, r) };
                if peak[lo as usize] - v < PERSIST {
                    up[lo as usize] = hi;
                }
                best = hi;
            }
        }
        if best == 0 {
            best = up.len() as u32;
            up.push(best);
            peak.push(v);
        }
        lab[i as usize] = best;
    }
    for l in &mut lab {
        *l = root(&mut up, *l);
    }
    lab
}

fn borders(n: usize, lab: &[u32], zone: &[u32], line: &[f32]) -> BTreeMap<(u32, u32), (f32, u32)> {
    let mut out: BTreeMap<(u32, u32), (f32, u32)> = BTreeMap::new();
    for i in 0..n * n {
        for j in [(i % n + 1 < n).then(|| i + 1), (i + n < n * n).then(|| i + n)].into_iter().flatten() {
            let (a, b) = (lab[i].min(lab[j]), lab[i].max(lab[j]));
            if a != b && a > 0 && zone[i] == zone[j] {
                let e = out.entry((a, b)).or_default();
                e.0 += line[i].max(line[j]);
                e.1 += 1;
            }
        }
    }
    out
}

fn shares(lab: &[u32], px: &[u32]) -> BTreeMap<u32, u32> {
    let mut cnt = BTreeMap::new();
    for &i in px {
        *cnt.entry(lab[i as usize]).or_default() += 1;
    }
    cnt
}

fn built(lab: &[u32], footprints: &[Vec<u32>]) -> Vec<u32> {
    let mut most = vec![0; lab.iter().copied().max().unwrap_or(0) as usize + 1];
    for px in footprints {
        for (l, c) in shares(lab, px) {
            most[l as usize] = most[l as usize].max(c);
        }
    }
    most
}

fn join(up: &mut [u32], a: u32, b: u32) -> bool {
    let (a, b) = (root(up, a), root(up, b));
    up[a.max(b) as usize] = a.min(b);
    a != b
}

fn merge(n: usize, lab: &mut [u32], zone: &[u32], line: &[f32], m: &Scene) {
    let mut mask = vec![0u8; n * n];
    let footprints: Vec<Vec<u32>> = m
        .buildings
        .iter()
        .filter(|b| !matches!(b.kind, BuildingKind::Shed | BuildingKind::Greenhouse))
        .map(|b| {
            mask.fill(0);
            planes::fill(n, planes::MPP, &b.footprint, &mut mask, 1);
            (0..(n * n) as u32).filter(|&i| mask[i as usize] > 0).collect()
        })
        .collect();
    for _ in 0..4 {
        let home = built(lab, &footprints);
        let edges = borders(n, lab, zone, line);
        let weak = |a: u32, b: u32| edges.get(&(a.min(b), a.max(b))).is_some_and(|e| e.0 / (e.1 as f32) < WEAK);
        let mut up: Vec<u32> = (0..home.len() as u32).collect();
        let mut joined = false;
        for px in footprints.iter().filter(|px| px.len() <= WHOLE_PX) {
            let cnt = shares(lab, px);
            let Some((&main, &big)) = cnt.iter().filter(|e| *e.0 > 0).max_by_key(|e| (e.1, std::cmp::Reverse(e.0))) else { continue };
            for (&l, &c) in &cnt {
                if l > 0 && l != main && (c * 8 >= big || home[l as usize] >= HOME_PX) && weak(l, main) {
                    joined |= join(&mut up, l, main);
                }
            }
        }
        let mut open: BTreeMap<u32, (f32, u32)> = BTreeMap::new();
        for (&(a, b), e) in &edges {
            let s = e.0 / e.1 as f32;
            for (l, o) in [(a, b), (b, a)] {
                if home[l as usize] < HOME_PX && s < WEAK && open.get(&l).is_none_or(|k| s < k.0) {
                    open.insert(l, (s, o));
                }
            }
        }
        for (l, (_, o)) in open {
            joined |= join(&mut up, l, o);
        }
        for l in lab.iter_mut() {
            *l = root(&mut up, *l);
        }
        if !joined {
            break;
        }
    }
    let home = built(lab, &footprints);
    let mut area = vec![0usize; home.len()];
    for l in lab.iter() {
        area[*l as usize] += 1;
    }
    for l in lab.iter_mut() {
        if home[*l as usize] < HOME_PX || area[*l as usize] < MIN_PX {
            *l = 0;
        }
    }
}

fn largest_parts(n: usize, lab: &mut [u32]) {
    let mut seen = vec![false; n * n];
    let mut best: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for s in 0..n * n {
        if seen[s] || lab[s] == 0 {
            continue;
        }
        let mut part = vec![s];
        seen[s] = true;
        let mut k = 0;
        while k < part.len() {
            for j in around(part[k], n) {
                if !seen[j] && lab[j] == lab[s] {
                    seen[j] = true;
                    part.push(j);
                }
            }
            k += 1;
        }
        let e = best.entry(lab[s]).or_default();
        if part.len() > e.len() {
            *e = part;
        }
    }
    lab.fill(0);
    for (l, part) in best {
        for i in part {
            lab[i] = l;
        }
    }
}

fn ring(n: usize, lab: &[u32], l: u32, start: usize) -> Vec<P> {
    let at = |r: i32, c: i32| r >= 0 && c >= 0 && r < n as i32 && c < n as i32 && lab[r as usize * n + c as usize] == l;
    let first = ((start % n) as i32, (start / n) as i32);
    let (mut p, mut d) = (first, (1i32, 0i32));
    let mut out = Vec::new();
    loop {
        out.push(p);
        p = (p.0 + d.0, p.1 + d.1);
        let right = (-d.1, d.0);
        let cell = |f: P, s: P| {
            let x = (2 * p.0 + f.0 + s.0 - 1) / 2;
            let y = (2 * p.1 + f.1 + s.1 - 1) / 2;
            at(y, x)
        };
        let left = (d.1, -d.0);
        if cell(d, left) && cell(d, right) {
            d = left;
        } else if !cell(d, right) {
            d = right;
        }
        if p == first && d == (1, 0) || out.len() > 8 * n * n {
            return out;
        }
    }
}

fn dp(pts: &[(f32, f32)], a: usize, b: usize, tol: f32, out: &mut Vec<usize>) {
    let (p, q) = (pts[a], pts[b]);
    let l = (q.0 - p.0).hypot(q.1 - p.1);
    let far = (a + 1..b)
        .map(|i| {
            let d = if l < 1e-6 { (pts[i].0 - p.0).hypot(pts[i].1 - p.1) } else { ((pts[i].0 - p.0) * (q.1 - p.1) - (pts[i].1 - p.1) * (q.0 - p.0)).abs() / l };
            (d, i)
        })
        .max_by(|x, y| x.0.total_cmp(&y.0).then(y.1.cmp(&x.1)));
    if let Some((_, i)) = far.filter(|f| f.0 > tol / MPP) {
        dp(pts, a, i, tol, out);
        out.push(i);
        dp(pts, i, b, tol, out);
    }
}

#[derive(Clone, Copy)]
struct Fit {
    c: (f32, f32),
    u: (f32, f32),
    len: f32,
}

fn fit(pts: &[(f32, f32)]) -> Fit {
    let mid: Vec<(f32, f32)> = pts.windows(2).map(|w| ((w[0].0 + w[1].0) / 2.0, (w[0].1 + w[1].1) / 2.0)).collect();
    let k = mid.len() as f32;
    let c = mid.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0 / k, s.1 + p.1 / k));
    let (mut xx, mut xy, mut yy) = (0.0f32, 0.0f32, 0.0f32);
    for p in &mid {
        let (x, y) = (p.0 - c.0, p.1 - c.1);
        xx += x * x;
        xy += x * y;
        yy += y * y;
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let chord = (b.0 - a.0).hypot(b.1 - a.1);
    let t = 0.5 * (2.0 * xy).atan2(xx - yy);
    let u = if mid.len() < 3 && chord > 0.0 { ((b.0 - a.0) / chord, (b.1 - a.1) / chord) } else { (t.cos(), t.sin()) };
    Fit { c, u, len: chord }
}

fn cross(a: Fit, b: Fit) -> Option<(f32, f32)> {
    let det = a.u.0 * b.u.1 - a.u.1 * b.u.0;
    if det.abs() < 0.2 {
        return None;
    }
    let t = ((b.c.0 - a.c.0) * b.u.1 - (b.c.1 - a.c.1) * b.u.0) / det;
    Some((a.c.0 + a.u.0 * t, a.c.1 + a.u.1 * t))
}

fn onto(p: (f32, f32), f: Fit) -> (f32, f32) {
    let t = (p.0 - f.c.0) * f.u.0 + (p.1 - f.c.1) * f.u.1;
    (f.c.0 + f.u.0 * t, f.c.1 + f.u.1 * t)
}

fn held(p: (f32, f32), q: (f32, f32), reach: f32) -> (f32, f32) {
    if (p.0 - q.0).hypot(p.1 - q.1) <= reach { p } else { q }
}

fn meet(at: (f32, f32), fits: &[Fit]) -> (f32, f32) {
    let long: Vec<Fit> = fits.iter().copied().filter(|f| f.len >= 4.0).collect();
    let (mut xx, mut xy, mut yy, mut bx, mut by) = (0.02f32, 0.0f32, 0.02f32, 0.02 * at.0, 0.02 * at.1);
    for f in &long {
        let (nx, ny) = (-f.u.1, f.u.0);
        let d = nx * f.c.0 + ny * f.c.1;
        let w = f.len.min(40.0) / 40.0;
        xx += w * nx * nx;
        xy += w * nx * ny;
        yy += w * ny * ny;
        bx += w * nx * d;
        by += w * ny * d;
    }
    let det = xx * yy - xy * xy;
    if det.abs() < 1e-6 {
        return at;
    }
    held(((bx * yy - by * xy) / det, (by * xx - bx * xy) / det), at, 4.0)
}

fn tolerance(n: usize, lab: &[u32], area: &BTreeMap<u32, usize>, a: P, b: P) -> f32 {
    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
    let at = |x: i32, y: i32| if x >= 0 && y >= 0 && x < n as i32 && y < n as i32 { lab[y as usize * n + x as usize] } else { 0 };
    let (p, q) = if a.1 == b.1 { (at(x, y - 1), at(x, y)) } else { (at(x - 1, y), at(x, y)) };
    let small = [p, q].iter().filter_map(|l| area.get(l)).min().map_or(0.0, |k| *k as f32).sqrt() * MPP * TOL_SIZE;
    small.min(if p > 0 && q > 0 { TOL_SHARED } else { TOL }).max(0.6)
}

fn is_node(n: usize, lab: &[u32], p: P) -> bool {
    let at = |x: i32, y: i32| if x < 0 || y < 0 || x >= n as i32 || y >= n as i32 { u32::MAX } else { lab[y as usize * n + x as usize] };
    let q = [at(p.0 - 1, p.1 - 1), at(p.0, p.1 - 1), at(p.0 - 1, p.1), at(p.0, p.1)];
    let mut k = q.to_vec();
    k.sort_unstable();
    k.dedup();
    k.len() > 2 || q[0] == q[3] && q[1] == q[2] && q[0] != q[1]
}

fn outlines(n: usize, lab: &[u32]) -> Vec<Vec<Vec2>> {
    let (mut first, mut area): (BTreeMap<u32, usize>, BTreeMap<u32, usize>) = Default::default();
    for (i, &l) in lab.iter().enumerate().filter(|(_, l)| **l > 0) {
        first.entry(l).or_insert(i);
        *area.entry(l).or_default() += 1;
    }
    let mut arcs: BTreeMap<Vec<P>, (Vec<usize>, Vec<Fit>)> = BTreeMap::new();
    let mut faces: Vec<Vec<(Vec<P>, bool)>> = Vec::new();
    for (&l, &s) in &first {
        let mut r = ring(n, lab, l, s);
        let cut = r.iter().position(|&p| is_node(n, lab, p)).unwrap_or_else(|| {
            let far = r.iter().map(|p| (p.0 + p.1, p.0)).max().unwrap();
            r.iter().position(|p| (p.0 + p.1, p.0) == far).unwrap()
        });
        r.rotate_left(cut);
        r.push(r[0]);
        let mut nodes: Vec<usize> = (0..r.len()).filter(|&i| i == 0 || i + 1 == r.len() || is_node(n, lab, r[i])).collect();
        if nodes.len() == 2 {
            nodes.insert(1, r.len() / 2);
        }
        let mut face = Vec::new();
        for w in nodes.windows(2) {
            let fwd = r[w[0]..=w[1]].to_vec();
            let mut rev = fwd.clone();
            rev.reverse();
            let flip = rev < fwd;
            let key = if flip { rev } else { fwd };
            if !arcs.contains_key(&key) {
                let pts: Vec<(f32, f32)> = key.iter().map(|p| (p.0 as f32, p.1 as f32)).collect();
                let mut cuts = vec![0];
                dp(&pts, 0, pts.len() - 1, tolerance(n, lab, &area, key[0], key[1]), &mut cuts);
                cuts.push(pts.len() - 1);
                let fits = cuts.windows(2).map(|c| fit(&pts[c[0]..=c[1]])).collect();
                arcs.insert(key.clone(), (cuts, fits));
            }
            face.push((key, flip));
        }
        faces.push(face);
    }
    let mut at_node: BTreeMap<P, Vec<Fit>> = BTreeMap::new();
    for (key, (_, fits)) in &arcs {
        at_node.entry(key[0]).or_default().push(fits[0]);
        at_node.entry(key[key.len() - 1]).or_default().push(fits[fits.len() - 1]);
    }
    let edge = |p: P| p.0 == 0 || p.1 == 0 || p.0 == n as i32 || p.1 == n as i32;
    let mut pinned: BTreeSet<P> = BTreeSet::new();
    let size = n as f32 * MPP;
    loop {
        let moved: BTreeMap<P, (f32, f32)> = at_node
            .iter()
            .map(|(&p, fits)| {
                let at = (p.0 as f32, p.1 as f32);
                (p, if edge(p) || pinned.contains(&p) { at } else { meet(at, fits) })
            })
            .collect();
        let draw = |key: &Vec<P>| {
            let (cuts, fits) = &arcs[key];
            let (first, last) = (key[0], key[key.len() - 1]);
            let raw_arc = pinned.contains(&first) && pinned.contains(&last);
            let mut v = vec![moved[&first]];
            for (k, w) in fits.windows(2).enumerate() {
                let raw = key[cuts[k + 1]];
                let at = (raw.0 as f32, raw.1 as f32);
                v.push(match cross(w[0], w[1]) {
                    _ if raw_arc || edge(raw) => at,
                    Some(p) => held(p, at, 4.0),
                    None => {
                        let (a, b) = (onto(at, w[0]), onto(at, w[1]));
                        ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
                    }
                });
            }
            v.push(moved[&last]);
            v
        };
        let drawn: BTreeMap<&Vec<P>, Vec<(f32, f32)>> = arcs.keys().map(|k| (k, draw(k))).collect();
        let out: Vec<Vec<Vec2>> = faces
            .iter()
            .map(|face| {
                let mut out: Vec<Vec2> = Vec::new();
                for (key, flip) in face {
                    let mut v = drawn[key].clone();
                    if *flip {
                        v.reverse();
                    }
                    v.pop();
                    out.extend(v.iter().map(|p| Vec2::new(p.0.clamp(0.0, n as f32) * MPP, size - p.1.clamp(0.0, n as f32) * MPP)));
                }
                out.dedup();
                out
            })
            .collect();
        let known = pinned.len();
        for (face, o) in faces.iter().zip(&out) {
            if !simple(o) {
                pinned.extend(face.iter().flat_map(|(k, _)| [k[0], k[k.len() - 1]]));
            }
        }
        if pinned.len() == known {
            return out;
        }
    }
}

fn simple(p: &[Vec2]) -> bool {
    let side = |a: Vec2, b: Vec2, c: Vec2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let k = p.len();
    (0..k).all(|i| {
        let (a, b) = (p[i], p[(i + 1) % k]);
        (i + 2..k).filter(|j| i > 0 || *j + 1 < k).all(|j| {
            let (c, d) = (p[j], p[(j + 1) % k]);
            side(a, b, c) * side(a, b, d) > 0.0 || side(c, d, a) * side(c, d, b) > 0.0
        })
    })
}

fn smooth(n: usize, lab: &[u32]) -> Vec<u32> {
    let mut out = lab.to_vec();
    for r in WINDOW..n - WINDOW {
        for c in WINDOW..n - WINDOW {
            let i = r * n + c;
            if around(i, n).all(|j| lab[j] == lab[i]) {
                continue;
            }
            let mut w: Vec<u32> = (r - WINDOW..=r + WINDOW).flat_map(|y| lab[y * n + c - WINDOW..=y * n + c + WINDOW].iter().copied()).collect();
            w.sort_unstable();
            let mut best = (0, 0);
            for g in w.chunk_by(|a, b| a == b) {
                if g.len() > best.0 || g.len() == best.0 && g[0] == lab[i] {
                    best = (g.len(), g[0]);
                }
            }
            out[i] = best.1;
        }
    }
    out
}

pub fn lots(n: usize, prob: &[f32], m: &Scene, zone: &[u32]) -> Vec<Vec<Vec2>> {
    let k = n * n;
    let zone: Vec<u32> = (0..k).map(|i| if prob[i] > MASK { zone[i] } else { 0 }).collect();
    let level: Vec<f32> = (0..k).map(|i| prob[2 * k + i] - 0.5 * prob[k + i]).collect();
    let mut lab = basins(n, &zone, &blur(&level, n));
    merge(n, &mut lab, &zone, &prob[k..2 * k], m);
    for _ in 0..PASSES {
        lab = smooth(n, &lab);
    }
    largest_parts(n, &mut lab);
    outlines(n, &lab).into_iter().filter(|o| o.len() >= 3 && crate::scene::signed_area(o).abs() > 30.0).collect()
}
