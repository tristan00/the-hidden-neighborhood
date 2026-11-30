use crate::aerial::Aerial;
use crate::detect::{hull, min_rect};
use crate::found::{BuildingFact, Found};
use crate::models::Ndsm;
use crate::planes;
use crate::reconcile::mean_width;
use crate::scene::{signed_area, Building, BuildingKind, Lot, Scene, Vec2};
use crate::unet::Net;
use area::geom::centroid;
use area::{Barrier, BarrierKind, Feature, FeatureKind, Fixture, FixtureKind, Ground, GroundKind, Tree};
use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;

const MPP: f32 = 0.2;
const COARSEST_MPP: f64 = 0.65;
const IN: usize = 9;
const AREAS: usize = 26;
const WIN: usize = 768;
const OVERLAP: usize = 128;
const APRON_M: f32 = 12.0;
const OUT: [(u8, BuildingKind); 4] = [(SHED, BuildingKind::Shed), (GARAGE, BuildingKind::Garage), (CARPORT, BuildingKind::Garage), (GREENHOUSE, BuildingKind::Greenhouse)];
const OUTBUILDING_M2: f32 = 90.0;
const SNAP_M: f32 = 1.3;
const TIE_M: f32 = 2.0;
const STRAY_M: f32 = 6.0;
const BLOCK_M: f32 = 40.0;
const CROSSING_PX: u8 = 22;
const GOOD_IOU: f32 = 0.85;
const EAVE_M: f32 = 8.0;
const JOG_M: f32 = 1.1;
const NONE: u8 = u8::MAX;

const STREET: u8 = 0;
const DRIVEWAY: u8 = 1;
const PARKING: u8 = 2;
const WALK: u8 = 3;
const PATIO: u8 = 4;
const DECK: u8 = 5;
const POOL: u8 = 7;
const HOUSE: u8 = 8;
const SHED: u8 = 9;
const GARAGE: u8 = 10;
const CARPORT: u8 = 11;
const GREENHOUSE: u8 = 12;
const SHRUB: u8 = 14;
const WATER: u8 = 18;
const ISLAND: u8 = 20;
const COURT: u8 = 21;
const TRAMPOLINE: u8 = 22;
const HOT_TUB: u8 = 23;
const PLANTER: u8 = 24;
const PLAY_SET: u8 = 25;

const FENCE_MARK: usize = 0;
const HEDGE_MARK: usize = 1;
const WALL_MARK: usize = 2;
const CROSSWALK_MARK: usize = 4;
const TREE_MARK: usize = 5;
const POLE_MARK: usize = 6;
const LIGHT_MARK: usize = 7;
const SIGN_MARK: usize = 8;
const INLET_MARK: usize = 9;
const MANHOLE_MARK: usize = 10;
const HYDRANT_MARK: usize = 11;
const POST_BOX_MARK: usize = 12;
const SOLAR_MARK: usize = 13;
const MARKS: usize = 14;
const HEADS: [usize; 6] = [7, 10, 4, 6, 2, 4];
const TRAITS: usize = 33;
const SURE: f32 = 0.7;

pub struct Yard {
    n: usize,
    class: Vec<u8>,
    mark: Vec<u8>,
    traits: Vec<(Vec2, [f32; TRAITS])>,
}

pub struct Region {
    pub area: f32,
    pub outer: Vec<Vec2>,
    pub holes: Vec<Vec<Vec2>>,
}

fn net() -> Option<&'static Net> {
    static M: OnceLock<Option<Net>> = OnceLock::new();
    M.get_or_init(|| {
        if cfg!(test) || crate::models::disabled("yard") {
            return None;
        }
        Net::parse(include_bytes!("../models/yard.w8")).map_err(|e| eprintln!("area_describer: yard model: {e}; not used")).ok()
    })
    .as_ref()
}

fn norm(c: usize, v: f32) -> f32 {
    const MEAN: [f32; IN] = [0.45, 0.45, 0.42, 0.45, 0.10, 0.5, 0.5, 0.15, 0.1];
    const STD: [f32; IN] = [0.2, 0.2, 0.2, 0.2, 0.17, 0.5, 0.5, 0.35, 0.3];
    (v / 255.0 - MEAN[c]) / STD[c]
}

fn input(n: usize, m: &Scene, photo: &Aerial, ndsm: Option<&Ndsm>) -> Vec<u8> {
    let k = n * n;
    let mut x = planes::photo_planes(n, MPP, photo);
    x.resize(IN * k, 0);
    if let Some(nd) = ndsm {
        let size = n as f32 * MPP;
        for (i, v) in x[4 * k..5 * k].iter_mut().enumerate() {
            *v = planes::height_byte(nd.at(((i % n) as f32 + 0.5) * MPP, size - ((i / n) as f32 + 0.5) * MPP));
        }
        x[6 * k..7 * k].fill(255);
    }
    if photo.has_nir() {
        x[5 * k..6 * k].fill(255);
    }
    for b in m.buildings.iter().filter(|b| b.footprint.len() >= 3) {
        planes::fill(n, MPP, &b.footprint, &mut x[7 * k..8 * k], 255);
    }
    for w in m.roads.iter().chain(&m.alleys) {
        planes::line(n, MPP, &w.points, 2.0, &mut x[8 * k..]);
    }
    x
}

pub fn classify(m: &Scene, photo: &Aerial, ndsm: Option<&Ndsm>) -> Option<Yard> {
    if photo.m_per_px() > COARSEST_MPP {
        return None;
    }
    let net = net()?;
    let n = (m.width / MPP).round() as usize;
    let x = input(n, m, photo, ndsm);
    let mut y = Yard { n, class: vec![NONE; n * n], mark: vec![0; MARKS * n * n], traits: Vec::new() };
    let mut votes = vec![([0.0; TRAITS], 0.0); m.buildings.len()];
    let mut owner = vec![0u32; n * n];
    for (i, b) in m.buildings.iter().enumerate().filter(|(_, b)| b.footprint.len() >= 3) {
        planes::fill(n, MPP, &b.footprint, &mut owner, i as u32 + 1);
    }
    let win = WIN.min(n);
    let mut starts: Vec<usize> = (0..n - win).step_by(WIN - OVERLAP).collect();
    starts.push(n - win);
    for &r0 in &starts {
        for &c0 in &starts {
            let mut part = Vec::with_capacity(IN * win * win);
            for p in 0..IN {
                for r in r0..r0 + win {
                    part.extend_from_slice(&x[(p * n + r) * n + c0..(p * n + r) * n + c0 + win]);
                }
            }
            let o = net.run(win, &part, norm);
            let keep = |s: usize| if s == 0 { 0 } else { OVERLAP / 2 };
            for r in keep(r0)..win {
                for c in keep(c0)..win {
                    let (i, j) = (r * win + c, (r0 + r) * n + c0 + c);
                    if (0..3).all(|b| x[b * n * n + j] == 0) {
                        continue;
                    }
                    y.class[j] = (0..AREAS).max_by(|&a, &b| o[a * win * win + i].total_cmp(&o[b * win * win + i])).unwrap() as u8;
                    if owner[j] > 0 {
                        let v = &mut votes[owner[j] as usize - 1];
                        v.1 += 1.0;
                        for k in 0..TRAITS {
                            v.0[k] += o[(AREAS + MARKS + k) * win * win + i];
                        }
                    }
                    for k in 0..MARKS {
                        y.mark[k * n * n + j] = (255.0 / (1.0 + (-o[(AREAS + k) * win * win + i]).exp())).round() as u8;
                    }
                }
            }
        }
    }
    y.settle(&owner);
    y.traits = m.buildings.iter().zip(votes).filter(|(_, v)| v.1 > 0.0).map(|(b, v)| (centroid(&b.footprint), v.0.map(|t| t / v.1))).collect();
    Some(y)
}

fn sure(t: &[f32; TRAITS], head: usize) -> Option<usize> {
    let from = HEADS[..head].iter().sum::<usize>();
    let t = &t[from..from + HEADS[head]];
    let top = t.iter().copied().fold(f32::MIN, f32::max);
    let all: f32 = t.iter().map(|v| (v - top).exp()).sum();
    (1.0 / all >= SURE).then(|| t.iter().position(|v| *v == top).unwrap())
}

fn neighbours(n: usize, i: usize) -> impl Iterator<Item = usize> {
    let (r, c) = (i / n, i % n);
    [(r > 0).then(|| i - n), (r + 1 < n).then_some(i + n), (c > 0).then(|| i - 1), (c + 1 < n).then_some(i + 1)].into_iter().flatten()
}

fn components(n: usize, on: &[bool], zone: &[u32]) -> Vec<Vec<usize>> {
    let mut seen = vec![false; n * n];
    let mut out = Vec::new();
    for s in 0..n * n {
        if seen[s] || !on[s] {
            continue;
        }
        seen[s] = true;
        let mut px = vec![s];
        let mut at = 0;
        while at < px.len() {
            for j in neighbours(n, px[at]) {
                if !seen[j] && on[j] && zone[j] == zone[s] {
                    seen[j] = true;
                    px.push(j);
                }
            }
            at += 1;
        }
        out.push(px);
    }
    out
}

fn loops(n: usize, px: &[usize]) -> Vec<Vec<(i32, i32)>> {
    let set: std::collections::HashSet<usize> = px.iter().copied().collect();
    let has = |c: i32, r: i32| c >= 0 && r >= 0 && (c as usize) < n && (r as usize) < n && set.contains(&(r as usize * n + c as usize));
    let mut next: HashMap<(i32, i32), Vec<(i32, i32)>> = HashMap::new();
    for &i in px {
        let (c, r) = ((i % n) as i32, (i / n) as i32);
        for (out, a, b) in [((c, r - 1), (c, r), (c + 1, r)), ((c + 1, r), (c + 1, r), (c + 1, r + 1)), ((c, r + 1), (c + 1, r + 1), (c, r + 1)), ((c - 1, r), (c, r + 1), (c, r))] {
            if !has(out.0, out.1) {
                next.entry(a).or_default().push(b);
            }
        }
    }
    let mut starts: Vec<(i32, i32)> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut out = Vec::new();
    for s in starts {
        while let Some(first) = next.get_mut(&s).and_then(Vec::pop) {
            let mut ring = vec![s];
            let mut cur = first;
            while cur != s {
                ring.push(cur);
                let Some(q) = next.get_mut(&cur).and_then(Vec::pop) else { break };
                cur = q;
            }
            out.push(ring);
        }
    }
    out
}

fn straighten(pts: &[Vec2], eps: f32) -> Vec<Vec2> {
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let far = (1..pts.len().saturating_sub(1)).map(|i| (i, crate::detect::dist_seg(pts[i], a, b))).max_by(|x, y| x.1.total_cmp(&y.1));
    match far {
        Some((i, d)) if d > eps => {
            let mut out = straighten(&pts[..=i], eps);
            out.pop();
            out.extend(straighten(&pts[i..], eps));
            out
        }
        _ => vec![a, b],
    }
}

fn smooth_ring(ring: &[Vec2], eps: f32) -> Vec<Vec2> {
    let d = |k: &usize| (ring[*k].x - ring[0].x).hypot(ring[*k].y - ring[0].y);
    let far = (0..ring.len()).max_by(|a, b| d(a).total_cmp(&d(b))).unwrap();
    if far == 0 {
        return ring.to_vec();
    }
    let mut out = straighten(&ring[..=far], eps);
    out.pop();
    let back: Vec<Vec2> = ring[far..].iter().chain([&ring[0]]).copied().collect();
    out.extend(straighten(&back, eps));
    out.pop();
    out
}

fn thin(w: usize, h: usize, on: &mut [bool]) {
    let around = |on: &[bool], i: usize| -> [bool; 8] { [i - w, i - w + 1, i + 1, i + w + 1, i + w, i + w - 1, i - 1, i - w - 1].map(|j| on[j]) };
    loop {
        let mut changed = false;
        for odd in [false, true] {
            let mut gone = Vec::new();
            for r in 1..h - 1 {
                for c in 1..w - 1 {
                    let i = r * w + c;
                    if !on[i] {
                        continue;
                    }
                    let p = around(on, i);
                    let b = p.iter().filter(|v| **v).count();
                    let a = (0..8).filter(|&k| !p[k] && p[(k + 1) % 8]).count();
                    let (x, y) = if odd { (p[0] && p[2] && p[6], p[0] && p[4] && p[6]) } else { (p[0] && p[2] && p[4], p[2] && p[4] && p[6]) };
                    if (2..=6).contains(&b) && a == 1 && !x && !y {
                        gone.push(i);
                    }
                }
            }
            changed |= !gone.is_empty();
            for i in gone {
                on[i] = false;
            }
        }
        if !changed {
            return;
        }
    }
}

fn strokes(w: usize, h: usize, on: &[bool]) -> Vec<Vec<usize>> {
    let near = |i: usize| -> Vec<usize> {
        let (r, c) = (i / w, i % w);
        let straight = [(r > 0).then(|| i - w), (r + 1 < h).then_some(i + w), (c > 0).then(|| i - 1), (c + 1 < w).then_some(i + 1)].into_iter().flatten();
        let slant = [(r > 0 && c > 0).then(|| (i - w - 1, i - w, i - 1)), (r > 0 && c + 1 < w).then(|| (i - w + 1, i - w, i + 1)), (r + 1 < h && c > 0).then(|| (i + w - 1, i + w, i - 1)), (r + 1 < h && c + 1 < w).then(|| (i + w + 1, i + w, i + 1))];
        straight.filter(|&j| on[j]).chain(slant.into_iter().flatten().filter(|&(j, a, b)| on[j] && !on[a] && !on[b]).map(|t| t.0)).collect()
    };
    let mut used: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    let mut out = Vec::new();
    let px: Vec<usize> = (0..w * h).filter(|&i| on[i]).collect();
    for loops in [false, true] {
        for &s in px.iter().filter(|&&i| loops || near(i).len() != 2) {
            for first in near(s) {
                if used.contains(&(s, first)) {
                    continue;
                }
                let mut line = vec![s];
                let (mut prev, mut cur) = (s, first);
                loop {
                    used.insert((prev, cur));
                    used.insert((cur, prev));
                    line.push(cur);
                    let ahead = near(cur);
                    let Some(&q) = ahead.iter().find(|&&j| j != prev).filter(|&&j| ahead.len() == 2 && cur != s && !used.contains(&(cur, j))) else { break };
                    (prev, cur) = (cur, q);
                }
                out.push(line);
            }
        }
    }
    out
}

fn join(lines: Vec<Vec<Vec2>>, gap: f32) -> Vec<Vec<Vec2>> {
    let dir = |a: Vec2, b: Vec2| {
        let l = (b.x - a.x).hypot(b.y - a.y).max(1e-6);
        ((b.x - a.x) / l, (b.y - a.y) / l)
    };
    let end = |e: usize| -> (Vec2, Vec2) {
        let l = &lines[e / 2];
        if e % 2 == 0 { (l[0], l[1]) } else { (l[l.len() - 1], l[l.len() - 2]) }
    };
    let key = |p: Vec2| ((p.x / gap).floor() as i32, (p.y / gap).floor() as i32);
    let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for e in 0..2 * lines.len() {
        grid.entry(key(end(e).0)).or_default().push(e);
    }
    let mut pairs = Vec::new();
    for e in 0..2 * lines.len() {
        let (p, p0) = end(e);
        let (kx, ky) = key(p);
        for f in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (kx + dx, ky + dy))).filter_map(|k| grid.get(&k)).flatten().copied().filter(|&f| f / 2 > e / 2) {
            let (q, q0) = end(f);
            let d = (q.x - p.x).hypot(q.y - p.y);
            let (u, v) = (dir(p0, p), dir(q, q0));
            let t = if d < 0.5 { u } else { dir(p, q) };
            if d < gap && u.0 * v.0 + u.1 * v.1 > 0.85 && u.0 * t.0 + u.1 * t.1 > 0.85 {
                pairs.push((d, e, f));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut mate: HashMap<usize, usize> = HashMap::new();
    for (_, e, f) in pairs {
        if !mate.contains_key(&e) && !mate.contains_key(&f) {
            mate.insert(e, f);
            mate.insert(f, e);
        }
    }
    let mut used = vec![false; lines.len()];
    let mut out = Vec::new();
    let loose = (0..2 * lines.len()).filter(|e| !mate.contains_key(e));
    for start in loose.chain(0..2 * lines.len()) {
        let mut chain: Vec<Vec2> = Vec::new();
        let mut e = start;
        while !std::mem::replace(&mut used[e / 2], true) {
            let l = &lines[e / 2];
            if e % 2 == 0 { chain.extend(l) } else { chain.extend(l.iter().rev()) }
            match mate.get(&(e ^ 1)) {
                Some(&f) => e = f,
                None => break,
            }
        }
        if !chain.is_empty() {
            out.push(chain);
        }
    }
    out
}

fn squared(cells: &[(i32, i32)], least: f32) -> Vec<(f32, f32)> {
    let side = 2 + cells.iter().map(|c| c.0.max(c.1)).max().unwrap_or(0) as usize;
    let px: Vec<usize> = cells.iter().map(|&(x, y)| y as usize * side + x as usize).collect();
    let Some(ring) = loops(side, &px).into_iter().max_by_key(Vec::len) else { return Vec::new() };
    let k = ring.len();
    let upright = |i: usize| ring[(i + 1) % k].0 == ring[i % k].0;
    let turn = |i: usize| upright(i) != upright(i + k - 1);
    let Some(first) = (0..k).find(|&i| turn(i) && upright(i)) else { return Vec::new() };
    let mut offs: Vec<f32> = (first..first + k).filter(|&i| turn(i)).map(|i| if upright(i) { ring[i % k].0 as f32 } else { ring[i % k].1 as f32 }).collect();
    let length = |o: &[f32], i: usize| (o[(i + 1) % o.len()] - o[(i + o.len() - 1) % o.len()]).abs();
    while offs.len() > 4 {
        let n = offs.len();
        let i = (0..n).min_by(|&a, &b| length(&offs, a).total_cmp(&length(&offs, b))).unwrap();
        if length(&offs, i) >= least {
            break;
        }
        offs.rotate_left((i + n - 1) % n);
        let (a, b) = (length(&offs, 0), length(&offs, 2));
        offs[0] = (offs[0] * a + offs[2] * b) / (a + b).max(1e-3);
        offs.drain(1..3);
        if (i + n - 1) % n % 2 == 1 {
            offs.rotate_left(1);
        }
    }
    let m = offs.len();
    (0..m).map(|i| if i % 2 == 0 { (offs[i], offs[(i + 1) % m]) } else { (offs[(i + 1) % m], offs[i]) }).collect()
}

fn foot(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    Vec2::new(a.x + dx * t, a.y + dy * t)
}

fn gap(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn edges(ring: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()]))
}

fn onto_plots(line: &mut [Vec2], plots: &[(Vec2, Vec2)]) {
    let old = line.to_vec();
    for (i, p) in line.iter_mut().enumerate() {
        for w in [i.checked_sub(1).map(|j| (old[j], old[i])), old.get(i + 1).map(|q| (old[i], *q))].into_iter().flatten() {
            let along = |e: &&(Vec2, Vec2)| ((w.1.x - w.0.x) * (e.1.x - e.0.x) + (w.1.y - w.0.y) * (e.1.y - e.0.y)).abs() > 0.96 * gap(w.0, w.1) * gap(e.0, e.1);
            let near = plots.iter().filter(along).map(|e| foot(old[i], e.0, e.1)).min_by(|a, b| gap(old[i], *a).total_cmp(&gap(old[i], *b)));
            if let Some(q) = near.filter(|q| gap(old[i], *q) < SNAP_M) {
                *p = foot(*p, q, Vec2::new(q.x + w.1.x - w.0.x, q.y + w.1.y - w.0.y));
                if gap(*p, q) > SNAP_M {
                    *p = q;
                }
            }
        }
    }
}

fn tied(lines: Vec<Vec<Vec2>>, m: &Scene) -> Vec<Vec<Vec2>> {
    let plots: Vec<(Vec2, Vec2)> = m.lots.iter().flat_map(|l| edges(&l.outline)).collect();
    let walls: Vec<(Vec2, Vec2)> = m.buildings.iter().flat_map(|b| edges(&b.footprint)).collect();
    let mut lines = lines;
    for l in &mut lines {
        onto_plots(l, &plots);
    }
    let old = lines.clone();
    let mut kept = Vec::new();
    for (i, mut l) in lines.into_iter().enumerate() {
        let mut held = 0;
        for e in [0, l.len() - 1] {
            let p = l[e];
            let others = old.iter().enumerate().filter(|(j, _)| *j != i).flat_map(|(_, o)| o.windows(2).map(|w| foot(p, w[0], w[1])));
            let near = others.chain(walls.iter().map(|w| foot(p, w.0, w.1))).chain(plots.iter().map(|w| w.0)).min_by(|a, b| gap(p, *a).total_cmp(&gap(p, *b)));
            if let Some(q) = near.filter(|q| gap(p, *q) < TIE_M) {
                l[e] = q;
                held += 1;
            }
        }
        l.dedup_by(|a, b| gap(*a, *b) < 0.05);
        if l.len() >= 2 && area::geom::line_length(&l) >= [STRAY_M, 0.6 * STRAY_M, 1.5][held] {
            kept.push(l);
        }
    }
    kept
}

impl Yard {
    pub fn redraw(&self, buildings: &mut [Building]) -> usize {
        let on: Vec<bool> = self.class.iter().map(|c| matches!(*c, HOUSE | SHED | GARAGE | CARPORT)).collect();
        let mut seed = vec![0u32; on.len()];
        for (i, b) in buildings.iter().enumerate().filter(|(_, b)| b.footprint.len() >= 3) {
            planes::fill(self.n, MPP, &b.footprint, &mut seed, i as u32 + 1);
        }
        for (s, _) in seed.iter_mut().zip(&on).filter(|(_, o)| !**o) {
            *s = 0;
        }
        let boxes: Vec<(Vec2, Vec2)> = buildings.iter().map(|b| crate::scene::bbox(&b.footprint)).collect();
        let alone: Vec<bool> = (0..buildings.len()).map(|i| !(0..buildings.len()).any(|j| {
            let ((lo, hi), (a, b)) = (boxes[i], boxes[j]);
            j != i && lo.x < b.x + 1.0 && hi.x > a.x - 1.0 && lo.y < b.y + 1.0 && hi.y > a.y - 1.0 && buildings[i].footprint.iter().any(|p| area::geom::dist_to_boundary(&buildings[j].footprint, *p) < 1.0)
        })).collect();
        let owner = self.spread(&seed, &on, EAVE_M);
        let mut parts: HashMap<u32, Vec<usize>> = HashMap::new();
        for px in components(self.n, &on, &owner).into_iter().filter(|p| owner[p[0]] > 0) {
            let slot = parts.entry(owner[px[0]]).or_default();
            if px.len() > slot.len() {
                *slot = px;
            }
        }
        let mut count = 0;
        for (i, b) in buildings.iter_mut().enumerate().filter(|(i, _)| alone[*i]) {
            let Some(px) = parts.get(&(i as u32 + 1)) else { continue };
            let (seen, known) = (px.len() as f32 * MPP * MPP, signed_area(&b.footprint).abs());
            let held = px.iter().filter(|&&p| seed[p] > 0).count() as f32 * MPP * MPP;
            if held > GOOD_IOU * (seen + known - held) || !(0.6..1.8).contains(&(seen / known)) || held < 0.6 * known.min(seen) {
                continue;
            }
            let out: Vec<(BuildingKind, usize)> = OUT.iter().map(|k| (k.1, px.iter().filter(|&&i| self.class[i] == k.0).count())).collect();
            if seen < OUTBUILDING_M2 && 2 * out.iter().map(|o| o.1).sum::<usize>() > px.len() {
                b.kind = out.iter().max_by_key(|o| o.1).unwrap().0;
            }
            if let Some(ring) = self.drawn(px, &b.footprint) {
                b.footprint = ring;
                b.holes.clear();
                count += 1;
            }
        }
        count
    }

    fn drawn(&self, px: &[usize], old: &[Vec2]) -> Option<Vec<Vec2>> {
        let k = old.len();
        let long = (0..k).map(|i| (old[i], old[(i + 1) % k])).max_by(|a, b| (a.1.x - a.0.x).hypot(a.1.y - a.0.y).total_cmp(&(b.1.x - b.0.x).hypot(b.1.y - b.0.y)))?;
        let l = (long.1.x - long.0.x).hypot(long.1.y - long.0.y).max(1e-3);
        let (ux, uy) = ((long.1.x - long.0.x) / l, (long.1.y - long.0.y) / l);
        let set: std::collections::HashSet<usize> = px.iter().copied().collect();
        let uv: Vec<(f32, f32)> = px.iter().map(|&i| self.point(i)).map(|p| (p.x * ux + p.y * uy, p.y * ux - p.x * uy)).collect();
        let lo = uv.iter().fold((f32::MAX, f32::MAX), |a, p| (a.0.min(p.0), a.1.min(p.1)));
        let hi = uv.iter().fold((f32::MIN, f32::MIN), |a, p| (a.0.max(p.0), a.1.max(p.1)));
        let (o, w, h) = ((lo.0 - 1.0, lo.1 - 1.0), ((hi.0 - lo.0 + 2.0) / MPP) as usize, ((hi.1 - lo.1 + 2.0) / MPP) as usize);
        let world = |u: f32, v: f32| Vec2::new(u * ux - v * uy, u * uy + v * ux);
        let size = self.n as f32 * MPP;
        let raw: Vec<bool> = (0..w * h).map(|i| {
            let p = world(o.0 + ((i % w) as f32 + 0.5) * MPP, o.1 + ((i / w) as f32 + 0.5) * MPP);
            p.x >= 0.0 && p.y > 0.0 && p.x < size && p.y < size && set.contains(&(((size - p.y) / MPP) as usize * self.n + (p.x / MPP) as usize))
        }).collect();
        let spread = |m: &[bool], want: bool| -> Vec<bool> {
            (0..w * h).map(|i| {
                let (x, y) = ((i % w) as i32, (i / w) as i32);
                (-2..=2).any(|dy| (-2..=2).any(|dx| {
                    let (a, b) = (x + dx, y + dy);
                    a >= 0 && b >= 0 && a < w as i32 && b < h as i32 && m[b as usize * w + a as usize] == want
                })) == want
            }).collect()
        };
        let clean = [true, false, false, true].into_iter().fold(raw, |m, want| spread(&m, want));
        let cells: Vec<(i32, i32)> = (0..w * h).filter(|&i| clean[i]).map(|i| ((i % w) as i32, (i / w) as i32)).collect();
        let ring: Vec<Vec2> = squared(&cells, JOG_M / MPP).into_iter().map(|(x, y)| world(o.0 + x * MPP, o.1 + y * MPP)).map(|p| self.kept(p)).collect();
        let seen = px.len() as f32 * MPP * MPP;
        (ring.len() >= 4 && (0.85..1.15).contains(&(signed_area(&ring).abs() / seen))).then_some(ring)
    }

    fn point(&self, i: usize) -> Vec2 {
        Vec2::new(((i % self.n) as f32 + 0.5) * MPP, self.n as f32 * MPP - ((i / self.n) as f32 + 0.5) * MPP)
    }

    fn at(&self, p: Vec2) -> u8 {
        self.class[((self.n as f32 - p.y / MPP) as usize).min(self.n - 1) * self.n + ((p.x / MPP) as usize).min(self.n - 1)]
    }

    fn settle(&mut self, footprints: &[u32]) {
        let n = self.n as i32;
        let spots: Vec<(i32, i32)> = (0..footprints.len()).step_by(3).filter(|&i| footprints[i] > 0).map(|i| (i as i32 / n, i as i32 % n)).collect();
        let hits = |(dr, dc): (i32, i32)| spots.iter().filter(|(r, c)| {
            let (r, c) = (r + dr, c + dc);
            r >= 0 && c >= 0 && r < n && c < n && matches!(self.class[(r * n + c) as usize], HOUSE | SHED | GARAGE)
        }).count();
        let around = |(r, c): (i32, i32), reach: i32, step: i32| (-reach..=reach).flat_map(move |y| (-reach..=reach).map(move |x| (r + y * step, c + x * step)));
        let coarse = around((0, 0), 6, 3).max_by_key(|&d| (hits(d), -d.0.abs() - d.1.abs())).unwrap();
        let (dr, dc) = around(coarse, 2, 1).max_by_key(|&d| (hits(d), -d.0.abs() - d.1.abs())).unwrap();
        if (dr, dc) == (0, 0) || hits((dr, dc)) * 50 < hits((0, 0)) * 51 {
            return;
        }
        eprintln!("area_describer: yard model moved {:.1},{:.1} m onto the buildings", -dc as f32 * MPP, dr as f32 * MPP);
        let (class, mark, nn) = (self.class.clone(), self.mark.clone(), self.n * self.n);
        for i in 0..nn {
            let (r, c) = (i as i32 / n + dr, i as i32 % n + dc);
            let from = (r >= 0 && c >= 0 && r < n && c < n).then(|| (r * n + c) as usize);
            self.class[i] = from.map_or(NONE, |j| class[j]);
            for k in 0..MARKS {
                self.mark[k * nn + i] = from.map_or(0, |j| mark[k * nn + j]);
            }
        }
    }

    fn kept(&self, p: Vec2) -> Vec2 {
        let far = self.n as f32 * MPP - 0.01;
        Vec2::new(p.x.clamp(0.01, far), p.y.clamp(0.01, far))
    }

    fn corner(&self, (c, r): (i32, i32)) -> Vec2 {
        Vec2::new(c as f32 * MPP, self.n as f32 * MPP - r as f32 * MPP)
    }

    fn zones(&self, lots: &[Lot]) -> Vec<u32> {
        let mut out = vec![0u32; self.n * self.n];
        for (li, l) in lots.iter().enumerate() {
            planes::fill(self.n, MPP, &l.outline, &mut out, li as u32 + 1);
        }
        out
    }

    fn spread(&self, zone: &[u32], on: &[bool], reach_m: f32) -> Vec<u32> {
        let mut out = zone.to_vec();
        let mut queue: VecDeque<(usize, f32)> = (0..on.len()).filter(|&i| on[i] && zone[i] > 0).map(|i| (i, 0.0)).collect();
        while let Some((i, d)) = queue.pop_front() {
            for j in neighbours(self.n, i) {
                if on[j] && out[j] == 0 && d + MPP <= reach_m {
                    out[j] = out[i];
                    queue.push_back((j, d + MPP));
                }
            }
        }
        out
    }

    fn steps(&self, from: u8) -> Vec<u8> {
        let mut out: Vec<u8> = self.class.iter().map(|&c| if c == from { 0 } else { NONE }).collect();
        let mut queue: VecDeque<usize> = (0..out.len()).filter(|&i| out[i] == 0).collect();
        while let Some(i) = queue.pop_front() {
            for j in neighbours(self.n, i) {
                if out[i] < CROSSING_PX && out[j] == NONE && self.class[j] != HOUSE {
                    out[j] = out[i] + 1;
                    queue.push_back(j);
                }
            }
        }
        out
    }

    fn driveways(&self) -> Vec<bool> {
        let (drive, street) = (self.steps(DRIVEWAY), self.steps(STREET));
        drive.iter().zip(&street).map(|(&d, &s)| d == 0 || d != NONE && s != NONE && s > 0 && d + s <= CROSSING_PX).collect()
    }

    fn regions(&self, class: u8, zone: &[u32], least_m2: f32) -> Vec<Region> {
        let apron = class == DRIVEWAY;
        let on: Vec<bool> = if apron { self.driveways() } else { self.class.iter().map(|&c| c == class).collect() };
        let side = (BLOCK_M / MPP) as usize;
        let zone = if apron { self.spread(zone, &on, APRON_M) } else { (0..on.len()).map(|i| if class == STREET { (i / self.n / side * self.n + i % self.n / side) as u32 } else { 0 }).collect() };
        components(self.n, &on, &zone).into_iter().filter(|px| px.iter().filter(|&&i| self.class[i] == class).count() as f32 * MPP * MPP >= least_m2).filter_map(|px| {
            let mut rings: Vec<Vec<Vec2>> = loops(self.n, &px).iter().map(|r| r.iter().map(|&p| self.corner(p)).collect()).collect();
            rings.sort_by(|a: &Vec<Vec2>, b| signed_area(b).abs().total_cmp(&signed_area(a).abs()));
            let area = px.len() as f32 * MPP * MPP;
            let mut it = rings.into_iter();
            let outer = it.next()?;
            let rect = min_rect(&hull(outer.iter().map(|p| (p.x as f64, p.y as f64)).collect()));
            let boxy = !matches!(class, STREET | WALK) && area as f64 >= 0.85 * rect.1 * rect.2 && rect.0.len() == 4;
            let outer = if boxy { rect.0.iter().map(|p| self.kept(Vec2::new(p.0 as f32, p.1 as f32))).collect() } else { smooth_ring(&outer, if apron { 0.6 } else { 0.35 }) };
            let outer: Vec<Vec2> = outer.into_iter().map(|p| self.kept(p)).collect();
            let holes = it.filter(|h| signed_area(h).abs() >= 2.0).map(|h| smooth_ring(&h, 0.35)).filter(|h| h.len() >= 3).collect();
            (outer.len() >= 3).then_some(Region { area, outer, holes })
        }).collect()
    }

    fn over(&self, k: usize, cut: u8) -> Vec<bool> {
        let nn = self.n * self.n;
        self.mark[k * nn..(k + 1) * nn].iter().map(|&v| v >= cut).collect()
    }

    fn lines(&self, k: usize, cut: u8, least_m: f32) -> Vec<Vec<Vec2>> {
        let on = self.over(k, cut);
        let zone = vec![0; on.len()];
        let mut out = Vec::new();
        for px in components(self.n, &on, &zone).into_iter().filter(|p| p.len() as f32 * MPP >= least_m) {
            let (c0, c1) = (px.iter().map(|i| i % self.n).min().unwrap(), px.iter().map(|i| i % self.n).max().unwrap());
            let (r0, r1) = (px.iter().map(|i| i / self.n).min().unwrap(), px.iter().map(|i| i / self.n).max().unwrap());
            let (w, h) = (c1 - c0 + 3, r1 - r0 + 3);
            let mut part = vec![false; w * h];
            for i in px {
                part[(i / self.n - r0 + 1) * w + i % self.n - c0 + 1] = true;
            }
            thin(w, h, &mut part);
            for s in strokes(w, h, &part) {
                let pts: Vec<Vec2> = s.iter().map(|&i| self.point((i / w + r0 - 1) * self.n + i % w + c0 - 1)).collect();
                out.push(straighten(&pts, 0.45));
            }
        }
        out.retain(|l| l.len() >= 2 && area::geom::line_length(l) >= 1.0);
        let mut out = join(out, 2.5);
        out.retain(|l| area::geom::line_length(l) >= least_m);
        out.iter().map(|l| straighten(l, 0.45)).collect()
    }

    fn blobs(&self, k: usize, cut: u8, least_px: usize) -> Vec<(Vec2, f32)> {
        let on = self.over(k, cut);
        components(self.n, &on, &vec![0; on.len()]).into_iter().filter(|p| p.len() >= least_px).map(|px| {
            let m = px.len() as f32;
            let (x, y) = px.iter().map(|&i| self.point(i)).fold((0.0, 0.0), |(x, y), p| (x + p.x, y + p.y));
            (Vec2::new(x / m, y / m), m * MPP * MPP)
        }).collect()
    }

    fn peaks(&self, k: usize, cut: u8, reach_m: f32) -> Vec<Vec2> {
        let nn = self.n * self.n;
        let plane = &self.mark[k * nn..(k + 1) * nn];
        let mut best: Vec<usize> = (0..nn).filter(|&i| plane[i] >= cut && neighbours(self.n, i).all(|j| plane[j] <= plane[i])).collect();
        best.sort_by_key(|&i| std::cmp::Reverse(plane[i]));
        let key = |p: Vec2| ((p.x / reach_m) as i32, (p.y / reach_m) as i32);
        let mut grid: HashMap<(i32, i32), Vec<Vec2>> = HashMap::new();
        let mut out = Vec::new();
        for i in best {
            let p = self.point(i);
            let (kx, ky) = key(p);
            let close = (-1..=1).any(|dx| (-1..=1).any(|dy| grid.get(&(kx + dx, ky + dy)).is_some_and(|v| v.iter().any(|q| (q.x - p.x).hypot(q.y - p.y) < reach_m))));
            if !close {
                grid.entry((kx, ky)).or_default().push(p);
                out.push(p);
            }
        }
        out
    }

    pub fn outbuildings(&self) -> Vec<(BuildingKind, Vec<Vec2>)> {
        let on: Vec<bool> = self.class.iter().map(|c| OUT.iter().any(|k| k.0 == *c)).collect();
        components(self.n, &on, &vec![0; on.len()]).into_iter().filter_map(|px| {
            let area = px.len() as f32 * MPP * MPP;
            let count = |k: u8| px.iter().filter(|&&i| self.class[i] == k).count();
            let kind = OUT.iter().max_by_key(|k| count(k.0)).unwrap().1;
            let rect = min_rect(&hull(px.iter().flat_map(|&i| [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(dc, dr)| self.corner(((i % self.n) as i32 + dc, (i / self.n) as i32 + dr)))).map(|p| (p.x as f64, p.y as f64)).collect()));
            let boxy = (area as f64) > 0.7 * rect.1 * rect.2 && rect.1 >= 1.4;
            ((4.0..=120.0).contains(&area) && boxy).then(|| (kind, rect.0.iter().map(|p| self.kept(Vec2::new(p.0 as f32, p.1 as f32))).collect()))
        }).collect()
    }

    pub fn found(&self, m: &Scene) -> Found {
        let zone = self.zones(&m.lots);
        let mut out = Found { title: "objects read from the aerial photo".into(), street_surfaces: true, ..Default::default() };
        for (class, kind, least) in [
            (STREET, GroundKind::Carriageway, 20.0),
            (PARKING, GroundKind::CarPark, 40.0),
            (WALK, GroundKind::Footway, 3.0),
            (SHRUB, GroundKind::Shrubs, 3.0),
            (ISLAND, GroundKind::Planting, 3.0),
            (COURT, GroundKind::Pitch, 60.0),
            (WATER, GroundKind::Water, 30.0),
        ] {
            for r in self.regions(class, &zone, least) {
                let mut g = Ground::new(kind, r.outer);
                g.holes = r.holes;
                out.ground.push(g);
            }
        }
        for (class, kind, least, most, wide) in [
            (DRIVEWAY, FeatureKind::Driveway, 8.0, 2000.0, 0.9),
            (PATIO, FeatureKind::Patio, 4.0, 400.0, 0.7),
            (DECK, FeatureKind::Deck, 4.0, 200.0, 0.7),
            (POOL, FeatureKind::Pool, 5.0, 600.0, 0.9),
            (TRAMPOLINE, FeatureKind::Trampoline, 4.0, 25.0, 0.8),
            (HOT_TUB, FeatureKind::HotTub, 1.5, 12.0, 0.5),
            (PLANTER, FeatureKind::RaisedBed, 0.8, 40.0, 0.3),
            (PLAY_SET, FeatureKind::PlaySet, 2.0, 60.0, 0.5),
        ] {
            for r in self.regions(class, &zone, least) {
                if r.area <= most && mean_width(&r.outer) >= wide {
                    out.features.push(Feature { kind, outline: r.outer, height_m: None, colour: None });
                }
            }
        }
        for (k, kind) in [(FENCE_MARK, BarrierKind::Fence), (HEDGE_MARK, BarrierKind::Hedge), (WALL_MARK, BarrierKind::Wall)] {
            out.barriers.extend(tied(self.lines(k, 128, 2.5), m).into_iter().map(|l| Barrier { kind, line: l.into_iter().map(|p| self.kept(p)).collect(), height_m: None, material: None, form: None, colour: None, base: None }));
        }
        out.trees = self.peaks(TREE_MARK, 128, 2.5).into_iter().map(Tree::at).collect();
        for (k, kind) in [
            (POLE_MARK, FixtureKind::UtilityPole),
            (LIGHT_MARK, FixtureKind::StreetLight),
            (SIGN_MARK, FixtureKind::TrafficSign),
            (INLET_MARK, FixtureKind::Drain),
            (MANHOLE_MARK, FixtureKind::Manhole),
            (HYDRANT_MARK, FixtureKind::Hydrant),
            (POST_BOX_MARK, FixtureKind::PostBox),
            (CROSSWALK_MARK, FixtureKind::Crossing),
        ] {
            let least = if kind == FixtureKind::Crossing { 100 } else { 6 };
            out.fixtures.extend(self.blobs(k, 128, least).into_iter().filter(|b| kind != FixtureKind::Crossing || self.at(b.0) == STREET).map(|(p, _)| Fixture::at(kind, p)));
        }
        out.buildings = self.blobs(SOLAR_MARK, 128, 100).into_iter().map(|(p, _)| BuildingFact { at: vec![p], solar: Some(true), ..Default::default() }).collect();
        out.buildings.extend(self.traits.iter().map(|(p, t)| BuildingFact {
            at: vec![*p],
            wall: sure(t, 2).map(|k| [area::Wall::Wood, area::Wall::Brick, area::Wall::Plaster, area::Wall::Stone][k]),
            roof: sure(t, 3).map(|k| [area::RoofMaterial::Shingle, area::RoofMaterial::Bitumen, area::RoofMaterial::Wood, area::RoofMaterial::Slate, area::RoofMaterial::Metal, area::RoofMaterial::ClayTile][k]),
            storeys: sure(t, 5).map(|k| [1.0, 1.5, 2.0, 3.0][k]),
            guess: true,
            ..Default::default()
        }));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAWN: u8 = 13;

    fn yard(n: usize, paint: impl Fn(usize, usize) -> u8) -> Yard {
        Yard { n, class: (0..n * n).map(|i| paint(i / n, i % n)).collect(), mark: vec![0; MARKS * n * n], traits: Vec::new() }
    }

    #[test]
    fn a_drive_keeps_its_shape_and_splits_at_the_lot_line() {
        let y = yard(100, |r, c| if (20..80).contains(&r) && (10..50).contains(&c) && (r < 50 || c < 25) { DRIVEWAY } else { LAWN });
        let one = y.regions(DRIVEWAY, &vec![0; 10000], 8.0);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].outer.len(), 6);
        assert!((signed_area(&one[0].outer).abs() - one[0].area).abs() < 1.0);
        let zone: Vec<u32> = (0..10000).map(|i| if i / 100 < 50 { 1 } else { 2 }).collect();
        assert_eq!(y.regions(DRIVEWAY, &zone, 8.0).len(), 2);
    }

    #[test]
    fn a_house_is_redrawn_with_its_wing() {
        let y = yard(150, |r, c| if (40..90).contains(&r) && (30..110).contains(&c) || (90..120).contains(&r) && (30..65).contains(&c) { HOUSE } else { LAWN });
        let box_of = |x0: f32, y0: f32, x1: f32, y1: f32| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        let mut b = [Building::new(BuildingKind::House, box_of(7.0, 11.0, 21.0, 21.0), 5.0)];
        assert_eq!(y.redraw(&mut b), 1);
        assert_eq!(b[0].footprint.len(), 6);
        assert!((signed_area(&b[0].footprint).abs() - 202.0).abs() < 4.0, "{:?}", b[0].footprint);
    }

    #[test]
    fn a_ring_of_street_keeps_its_hole() {
        let y = yard(100, |r, c| if (10..90).contains(&r) && (10..90).contains(&c) && !((30..70).contains(&r) && (30..70).contains(&c)) { STREET } else { LAWN });
        let s = y.regions(STREET, &[], 8.0);
        assert_eq!((s.len(), s[0].holes.len()), (1, 1));
        assert!((signed_area(&s[0].holes[0]).abs() - 64.0).abs() < 1.0);
    }

    #[test]
    fn a_fence_band_becomes_one_line_with_a_corner() {
        let mut y = yard(100, |_, _| LAWN);
        for r in 10..80 {
            for c in 10..80 {
                if (30..33).contains(&r) || (40..43).contains(&c) && r >= 30 {
                    y.mark[r * 100 + c] = 255;
                }
            }
        }
        let l = y.lines(FENCE_MARK, 128, 1.5);
        let total: f32 = l.iter().map(|l| area::geom::line_length(l)).sum();
        assert!((total - 24.0).abs() < 2.0, "{total} {l:?}");
    }
}
