use crate::access::Access;
use sim::map::{dist_seg, dist_to_boundary, dist_to_way, AreaKind, Fence, FenceMaterial, FootAccess, MapData, OpeningKind, Source, StreetClass, Vec2};

const STEP_M: f32 = 0.25;
const TWIN_M: f32 = 1.3;
const BEHIND_M: f32 = 0.5;
const STUB_HOLD_M: f32 = 0.5;
const STUB_M: f32 = 3.0;
const LONE_M: f32 = 1.6;
const DOOR_HALF_M: f32 = 0.8;
const DOOR_AHEAD_M: f32 = 0.8;
const JOG_M: f32 = 0.6;
const SPIKE_M: f32 = 1.2;
const SPIKE: f32 = -0.3;
const SLIVER_M: f32 = 0.3;
const WALK_HALF_M: f32 = 0.55;
const MIN_PIECE_M: f32 = 1.5;
const RAIL_HALF_M: f32 = 5.5;
const CREST_M: f32 = 12.0;
const CREST_RISE_M: f32 = 0.3;
const CREST_WINDOW: usize = 12;
const RAIL_MIN_M: f32 = 6.0;
const CLEAR_M: f32 = 2.5;
const GATE_SIDE_M: f32 = 0.75;

fn len(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn lerp(a: Vec2, b: Vec2, t: f32) -> Vec2 {
    Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn onto(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let l2 = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).max(1e-9);
    lerp(a, b, (((p.x - a.x) * (b.x - a.x) + (p.y - a.y) * (b.y - a.y)) / l2).clamp(0.0, 1.0))
}

pub fn rails(m: &mut MapData) {
    let tracks: Vec<sim::map::Way> = m.railways.iter().filter(|w| w.class != Some(StreetClass::Tram) && !w.is_bridge()).cloned().collect();
    let mut laid: Vec<Fence> = Vec::new();
    for (wi, w) in tracks.iter().enumerate() {
        for side in [1.0, -1.0] {
            let total = w.along_to(w.points.len() - 1);
            let mut run: Vec<Vec2> = Vec::new();
            let mut runs = Vec::new();
            let off = |s: f32, d: f32| { let (q, u) = w.at(s); Vec2::new(q.x - u.y * d * side, q.y + u.x * d * side) };
            let crest = |s: f32| {
                let mut d = RAIL_HALF_M;
                while d < CREST_M && (m.terrain_height(off(s, d + 1.5)) - m.terrain_height(off(s, d))).abs() > CREST_RISE_M && !m.lots.iter().any(|l| sim::map::point_in_polygon(off(s, d + 0.8), &l.outline)) && !m.paths.iter().any(|o| dist_to_way(off(s, d + 1.2), o) < o.width * 0.5 + 0.6) { d += 0.5; }
                d
            };
            let crests: Vec<f32> = (0..=total as usize).map(|s| crest(s as f32)).collect();
            for (i, _) in crests.iter().enumerate() {
                let (a, b) = (i.saturating_sub(CREST_WINDOW), (i + CREST_WINDOW).min(crests.len() - 1));
                let (s, reach) = (i as f32, crests[a..=b].iter().sum::<f32>() / (b - a + 1) as f32);
                let (q, _) = w.at(s);
                let p = off(s, reach);
                let clear = m.in_bounds(p)
                    && !tracks.iter().enumerate().any(|(k, o)| k != wi && dist_to_way(p, o) < reach - 0.3)
                    && !m.roads.iter().chain(&m.alleys).chain(&m.paths).any(|o| dist_to_way(p, o) < o.outer_half() + 0.6 || dist_to_way(p, o) < CLEAR_M && dist_to_way(q, o) < RAIL_HALF_M)
                    && !m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, p) < 1.0 || sim::map::point_in_polygon(p, &b.footprint))
                    && !m.fences.iter().chain(&laid).any(|f| f.points.windows(2).any(|g| dist_seg(p, g[0], g[1]) < RAIL_HALF_M))
                    && dist_to_way(p, w) > RAIL_HALF_M - 0.5
                    && !m.areas.iter().any(|a| a.kind == AreaKind::Water && (a.contains(p) || a.edge_distance(p) < 0.5));
                if clear { run.push(p) } else { runs.push(std::mem::take(&mut run)) }
            }
            runs.push(run);
            laid.extend(runs.into_iter().filter(|r| r.len() as f32 > RAIL_MIN_M).map(|r| Fence::of(crate::streets::simplify(r, 0.3), 1.8, FenceMaterial::ChainLink)));
        }
    }
    m.fences.extend(laid);
}

pub fn tidy(m: &mut MapData, first: usize) {
    let mut order: Vec<usize> = (first..m.fences.len()).collect();
    order.sort_by(|&a, &b| (m.fences[b].source == Source::Observed).cmp(&(m.fences[a].source == Source::Observed)).then(m.fences[b].length().total_cmp(&m.fences[a].length())).then(a.cmp(&b)));
    let lanes: Vec<&sim::map::Way> = m.paths.iter().chain(&m.alleys).filter(|w| w.foot_access != Some(FootAccess::Private)).collect();
    let mut kept: Vec<Fence> = m.fences[..first].to_vec();
    let mut segs: Vec<(Vec2, Vec2)> = kept.iter().flat_map(|f| f.points.windows(2).map(|s| (s[0], s[1]))).collect();
    for i in order {
        let f = &m.fences[i];
        if f.source == Source::Observed {
            segs.extend(f.points.windows(2).map(|s| (s[0], s[1])));
            kept.push(f.clone());
            continue;
        }
        let (lo, hi) = sim::map::bbox(&f.points);
        let near: Vec<(Vec2, Vec2)> = segs.iter().filter(|(a, b)| a.x.max(b.x) > lo.x - TWIN_M && a.x.min(b.x) < hi.x + TWIN_M && a.y.max(b.y) > lo.y - TWIN_M && a.y.min(b.y) < hi.y + TWIN_M).copied().collect();
        let twin = |p: Vec2, d: Vec2| near.iter().filter(|(a, b)| {
            let l = len(*a, *b).max(1e-6);
            ((b.x - a.x) * d.x + (b.y - a.y) * d.y).abs() / l > 0.93 && dist_seg(p, *a, *b) < TWIN_M
        }).map(|(a, b)| onto(p, *a, *b)).filter(|q| len(*q, p) < 0.5 || !lanes.iter().any(|w| dist_to_way(lerp(*q, p, 0.5), w) < w.width * 0.5)).min_by(|a, b| len(*a, p).total_cmp(&len(*b, p)));
        let walls: Vec<&Vec<Vec2>> = m.buildings.iter().map(|b| &b.footprint).filter(|b| { let (l, h) = sim::map::bbox(b); l.x < hi.x && h.x > lo.x && l.y < hi.y && h.y > lo.y }).collect();
        let mut pieces: Vec<Vec<Vec2>> = vec![Vec::new()];
        for s in f.points.windows(2) {
            let l = len(s[0], s[1]).max(1e-6);
            let d = Vec2::new((s[1].x - s[0].x) / l, (s[1].y - s[0].y) / l);
            let n = (l / STEP_M).ceil().max(1.0) as usize;
            for k in 0..=n {
                let p = lerp(s[0], s[1], k as f32 / n as f32);
                let piece = pieces.last_mut().unwrap();
                if walls.iter().any(|b| sim::map::point_in_polygon(p, b)) {
                    if !piece.is_empty() { pieces.push(Vec::new()); }
                    continue;
                }
                match twin(p, d) {
                    None => piece.push(p),
                    Some(q) if !piece.is_empty() => { piece.push(q); pieces.push(Vec::new()); }
                    Some(q) if k < n && twin(lerp(s[0], s[1], (k + 1) as f32 / n as f32), d).is_none() => piece.push(q),
                    Some(_) => {}
                }
            }
        }
        for piece in pieces {
            let points = crate::streets::simplify(piece, 0.02);
            if points.len() < 2 || points.windows(2).map(|s| len(s[0], s[1])).sum::<f32>() < MIN_PIECE_M { continue }
            segs.extend(points.windows(2).map(|s| (s[0], s[1])));
            kept.push(Fence { points, ..f.clone() });
        }
    }
    m.fences = kept;
}

pub fn halve_slivers(m: &mut MapData) {
    let edges: Vec<(usize, Vec2, Vec2)> = m.lots.iter().enumerate().filter(|(_, l)| l.residential).flat_map(|(li, l)| (0..l.outline.len()).map(move |k| (li, l.outline[k], l.outline[(k + 1) % l.outline.len()]))).collect();
    for f in m.fences.iter_mut().filter(|f| f.source != Source::Observed) {
        let (lo, hi) = sim::map::bbox(&f.points);
        let near: Vec<&(usize, Vec2, Vec2)> = edges.iter().filter(|(_, a, b)| a.x.max(b.x) > lo.x - TWIN_M && a.x.min(b.x) < hi.x + TWIN_M && a.y.max(b.y) > lo.y - TWIN_M && a.y.min(b.y) < hi.y + TWIN_M).collect();
        let mut out = Vec::new();
        for s in f.points.windows(2) {
            let l = len(s[0], s[1]).max(1e-6);
            let n = (l / (2.0 * STEP_M)).ceil().max(1.0) as usize;
            for k in 0..=n {
                let p = lerp(s[0], s[1], k as f32 / n as f32);
                let mut hits: Vec<(usize, Vec2)> = near.iter().filter(|(_, a, b)| { let e = len(*a, *b).max(1e-6); ((b.x - a.x) * (s[1].x - s[0].x) + (b.y - a.y) * (s[1].y - s[0].y)).abs() / (e * l) > 0.93 }).map(|(li, a, b)| (*li, onto(p, *a, *b))).filter(|(_, q)| len(*q, p) < TWIN_M).collect();
                hits.sort_by(|a, b| len(a.1, p).total_cmp(&len(b.1, p)));
                let other = hits.first().and_then(|h| hits.iter().filter(|o| o.0 != h.0).max_by(|a, b| len(a.1, h.1).total_cmp(&len(b.1, h.1))).map(|o| (h.1, o.1)));
                out.push(other.filter(|(a, b)| len(*a, p) < SLIVER_M && len(*a, *b) > SLIVER_M).map_or(p, |(a, b)| lerp(a, b, 0.5)));
            }
        }
        f.points = crate::streets::simplify(out, 0.02);
    }
}

pub fn behind_walks(m: &mut MapData) {
    let walks: Vec<&sim::map::Way> = m.roads.iter().filter(|w| w.walked()).collect();
    for f in m.fences.iter_mut().filter(|f| f.source == Source::Observed || f.material == FenceMaterial::Hedge) {
        let clear = if f.material == FenceMaterial::Hedge { sim::map::hedge_half(f.height) } else { 0.0 };
        let back = |p: Vec2| walks.iter().find_map(|w| {
            let q = w.points.windows(2).map(|s| onto(p, s[0], s[1])).min_by(|a, b| len(*a, p).total_cmp(&len(*b, p)))?;
            let (d, left) = (len(p, q), w.points.windows(2).any(|s| onto(p, s[0], s[1]) == q && (s[1].x - s[0].x) * (p.y - s[0].y) - (s[1].y - s[0].y) * (p.x - s[0].x) > 0.0));
            let e = w.edge(left);
            let reach = w.width * 0.5 + e.reach() + clear;
            (e.walk_m > 0.0 && d > 0.5 && (0.0..BEHIND_M + clear).contains(&(reach - d))).then(|| lerp(q, p, reach / d))
        });
        if !f.points.windows(2).any(|s| { let n = (len(s[0], s[1])).ceil().max(1.0) as usize; (0..=n).any(|k| back(lerp(s[0], s[1], k as f32 / n as f32)).is_some()) }) { continue }
        let mut out = Vec::new();
        for s in f.points.windows(2) {
            let n = (len(s[0], s[1]) / (2.0 * STEP_M)).ceil().max(1.0) as usize;
            out.extend((0..=n).map(|k| lerp(s[0], s[1], k as f32 / n as f32)).map(|p| back(p).unwrap_or(p)));
        }
        f.points = crate::streets::simplify(out, 0.02);
    }
}

pub fn straighten(m: &mut MapData) {
    for f in m.fences.iter_mut().filter(|f| f.source != Source::Observed) {
        while let Some(i) = (1..f.points.len().saturating_sub(1)).find(|&i| {
            let (a, p, b) = (f.points[i - 1], f.points[i], f.points[i + 1]);
            let (l, r) = (len(a, p), len(p, b));
            l.min(r) < SPIKE_M && (l.min(r) < 0.05 || ((p.x - a.x) * (b.x - p.x) + (p.y - a.y) * (b.y - p.y)) / (l * r) < SPIKE)
        }) { f.points.remove(i); }
        while let Some(i) = (1..f.points.len().saturating_sub(2)).find(|&i| {
            let (a, b, c, d) = (f.points[i - 1], f.points[i], f.points[i + 1], f.points[i + 2]);
            let turn = |p: Vec2, q: Vec2, r: Vec2| ((q.x - p.x) * (r.y - q.y) - (q.y - p.y) * (r.x - q.x)) / (len(p, q) * len(q, r)).max(1e-6);
            let (t0, t1) = (turn(a, b, c), turn(b, c, d));
            len(b, c) < JOG_M && t0 * t1 < 0.0 && t0.abs().min(t1.abs()) > 0.3
        }) {
            let (ab, cd) = (len(f.points[i - 1], f.points[i]), len(f.points[i + 1], f.points[i + 2]));
            f.points.remove(if ab <= cd { i } else { i + 1 });
        }
    }
}

pub fn prune_stubs(m: &mut MapData) {
    loop {
        let held = |p: Vec2, fi: usize| m.fences.iter().enumerate().any(|(i, f)| i != fi && f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < STUB_HOLD_M))
            || m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, p) < STUB_HOLD_M) || p.x.min(p.y) < 1.0 || p.x > m.width - 1.0 || p.y > m.height - 1.0;
        let stub = |fi: usize| {
            let f = &m.fences[fi];
            let total = f.length();
            if f.source == Source::Observed || total > STUB_M { return false }
            let open: f32 = m.openings.iter().filter(|o| o.fence as usize == fi && o.human_passable(f.height)).map(|o| o.s1 - o.s0).sum();
            let ends = usize::from(held(f.points[0], fi)) + usize::from(held(f.points[f.points.len() - 1], fi));
            ends == 0 || ends == 1 && total - open < LONE_M
        };
        let drop: Vec<bool> = (0..m.fences.len()).map(stub).collect();
        if !drop.contains(&true) { return }
        let mut place = Vec::new();
        for d in &drop { place.push(place.last().map_or(0, |p: &u32| *p) + u32::from(!d)); }
        m.openings.retain_mut(|o| { let keep = !drop[o.fence as usize]; o.fence = place[o.fence as usize].saturating_sub(1); keep });
        let mut k = 0;
        m.fences.retain(|_| { k += 1; !drop[k - 1] });
        m.build_index();
    }
}

fn part(points: &[Vec2], s0: f32, s1: f32) -> Vec<Vec2> {
    let mut out = Vec::new();
    let mut s = 0.0;
    for w in points.windows(2) {
        let l = len(w[0], w[1]);
        let (a, b) = (s0.max(s), s1.min(s + l));
        if b > a {
            if out.is_empty() { out.push(lerp(w[0], w[1], (a - s) / l.max(1e-6))); }
            out.push(lerp(w[0], w[1], (b - s) / l.max(1e-6)));
        }
        s += l;
    }
    out
}

pub fn cut_out(m: &mut MapData, fi: usize, s0: f32, s1: f32) -> bool {
    let total = m.fences[fi].length();
    let (before, after) = (part(&m.fences[fi].points, 0.0, s0), part(&m.fences[fi].points, s1, total));
    if s0 < MIN_PIECE_M && total - s1 < MIN_PIECE_M { return false }
    let keep_first = s0 >= MIN_PIECE_M;
    let moved = if keep_first { m.fences.len() as u32 } else { fi as u32 };
    let stays = total - s1 >= MIN_PIECE_M;
    m.openings.retain(|o| o.fence as usize != fi || o.s1 <= s0 && keep_first || o.s0 >= s1 && stays);
    for o in m.openings.iter_mut().filter(|o| o.fence as usize == fi && o.s0 >= s1) { (o.fence, o.s0, o.s1) = (moved, o.s0 - s1, o.s1 - s1); }
    let second = Fence { points: after, ..m.fences[fi].clone() };
    if keep_first {
        m.fences[fi].points = before;
        if stays { m.fences.push(second); }
    } else {
        m.fences[fi] = second;
    }
    true
}

pub fn clear_doors(m: &mut MapData) {
    let doors: Vec<crate::plots::Frame> = m.buildings.iter().filter(|b| crate::plots::is_home(b)).filter_map(|b| crate::plots::Frame::of(m, b)).collect();
    cut_where(m, &|p, _, _| doors.iter().any(|d| { let (u, v) = d.uv(p); u.abs() < DOOR_HALF_M && (-0.2..DOOR_AHEAD_M).contains(&v) }));
}

pub fn give_way(m: &mut MapData, walk: &[Vec2]) {
    cut_where(m, &|p, a, b| walk.windows(2).any(|g| { let gl = len(g[0], g[1]).max(1e-6); dist_seg(p, g[0], g[1]) < WALK_HALF_M && ((g[1].x - g[0].x) * (b.x - a.x) + (g[1].y - g[0].y) * (b.y - a.y)).abs() / (gl * len(a, b).max(1e-6)) > 0.9 }));
}

fn cut_where(m: &mut MapData, over: &dyn Fn(Vec2, Vec2, Vec2) -> bool) {
    for fi in 0..m.fences.len() {
        if m.fences[fi].source == Source::Observed { continue }
        let mut s = 0.0;
        let mut beside: Option<(f32, f32)> = None;
        for w in m.fences[fi].points.windows(2) {
            let l = len(w[0], w[1]);
            let n = (l / STEP_M).ceil().max(1.0) as usize;
            for k in 0..=n {
                let p = lerp(w[0], w[1], k as f32 / n as f32);
                if over(p, w[0], w[1]) { let at = s + l * k as f32 / n as f32; beside = Some(beside.map_or((at, at), |b| (b.0, at))); }
            }
            s += l;
        }
        if let Some((a, b)) = beside.filter(|b| b.1 - b.0 > 1.0) { cut_out(m, fi, a, b); }
    }
}

pub fn prune_gates(m: &mut MapData) {
    let generated = |o: &sim::map::Opening| o.source == Source::Generated && o.kind != OpeningKind::Hole;
    let mut shut = m.clone();
    shut.openings.retain(|o| !generated(o));
    shut.build_index();
    let access = Access::build(&shut);
    let open = crate::gamify::grids::base_grid(m);
    let ways: Vec<(Vec2, Vec2)> = m.paths.iter().flat_map(|w| w.points.windows(2).map(|s| (s[0], s[1]))).collect();
    let mut crossed: Vec<(usize, f32)> = Vec::new();
    for (fi, f) in m.fences.iter().enumerate() {
        let mut s = 0.0;
        for seg in f.points.windows(2) {
            let l = len(seg[0], seg[1]);
            crossed.extend(ways.iter().filter_map(|(p, q)| crate::gamify::drivable::seg_cross(*p, *q, seg[0], seg[1])).map(|t| (fi, s + t * l)));
            s += l;
        }
    }
    let gates: Vec<(usize, [Option<usize>; 2], (u8, u32))> = m.openings.iter().enumerate().filter(|(_, o)| generated(o)).map(|(i, o)| {
        let f = &m.fences[o.fence as usize];
        let (mut left, mut at) = ((o.s0 + o.s1) * 0.5, (f.points[0], f.points[1]));
        for s in f.points.windows(2) {
            at = (s[0], s[1]);
            if left <= len(s[0], s[1]) { break }
            left -= len(s[0], s[1]);
        }
        let l = len(at.0, at.1).max(1e-6);
        let u = Vec2::new((at.1.x - at.0.x) / l, (at.1.y - at.0.y) / l);
        let side = |t: f32, k: f32| Vec2::new(at.0.x + u.x * t - u.y * GATE_SIDE_M * k, at.0.y + u.y * t + u.x * GATE_SIDE_M * k);
        let (a, b) = (side(left, 1.0), side(left, -1.0));
        let passes = open.find_path(a, b, 2.0, 80).is_some_and(|p| p.len() < 12);
        let owners = [access.owner(a), access.owner(b)];
        let own = passes && (owners[0] == owners[1] || owners.contains(&Some(0)));
        let sides = [a, b].map(|p| access.node(p));
        let walked = crossed.iter().any(|(fi, s)| *fi == o.fence as usize && (o.s0 - 0.4..o.s1 + 0.4).contains(s))
            || ways.iter().any(|(p, q)| dist_seg(lerp(at.0, at.1, left / l), *p, *q) < 0.7);
        let rank = if walked { 0 } else { 1 };
        (i, sides, (if own { rank } else { rank + 2 }, ((o.s1 - o.s0) * 100.0) as u32))
    }).collect();
    let mut order: Vec<usize> = (0..gates.len()).collect();
    order.sort_by_key(|&k| (gates[k].2.0, std::cmp::Reverse(gates[k].2.1), k));
    let mut root: std::collections::BTreeMap<usize, usize> = Default::default();
    fn find(root: &std::collections::BTreeMap<usize, usize>, mut a: usize) -> usize {
        while let Some(&b) = root.get(&a) { if b == a { break } a = b; }
        a
    }
    let mut drop = vec![false; m.openings.len()];
    for k in order {
        let (i, sides, (rank, _)) = &gates[k];
        let joined = match sides { [Some(a), Some(b)] => { let (a, b) = (find(&root, *a), find(&root, *b)); if a != b { root.insert(a, b); } a == b } _ => true };
        if joined && *rank % 2 > 0 { drop[*i] = true; }
    }
    let at = |o: &sim::map::Opening| {
        let f = &m.fences[o.fence as usize];
        let mut left = (o.s0 + o.s1) * 0.5;
        f.points.windows(2).find_map(|s| { let l = len(s[0], s[1]); if left <= l { Some(lerp(s[0], s[1], left / l.max(1e-6))) } else { left -= l; None } }).unwrap_or(f.points[0])
    };
    let spots: Vec<Option<Vec2>> = m.openings.iter().map(|o| o.human_passable(m.fences[o.fence as usize].height).then(|| at(o))).collect();
    let mut own = vec![false; m.openings.len()];
    for (i, _, (rank, _)) in &gates { own[*i] = *rank < 2; }
    for a in m.areas.iter().filter(|a| a.kind == AreaKind::Yard) {
        let near = |i: usize| spots[i].is_some_and(|p| crate::features::near_boundary(p, &a.polygon, 1.0));
        let mine = |i: usize| own[i] && spots[i].is_some_and(|p| sim::map::point_in_polygon(p, &a.polygon) || crate::features::near_boundary(p, &a.polygon, 1.0));
        if !(0..drop.len()).any(|i| !drop[i] && mine(i)) {
            if let Some(i) = (0..drop.len()).find(|&i| drop[i] && mine(i)) { drop[i] = false; }
        }
        if (0..drop.len()).any(|i| !drop[i] && near(i)) { continue }
        if let Some(i) = (0..drop.len()).find(|&i| drop[i] && near(i)) { drop[i] = false; }
    }
    let mut i = 0;
    m.openings.retain(|_| { i += 1; !drop[i - 1] });
    m.build_index();
    for k in (0..m.areas.len()).filter(|&k| m.areas[k].kind == AreaKind::Yard).collect::<Vec<_>>() {
        if crate::features::yard_entrances(m, k) > 0 { continue }
        let poly = m.areas[k].polygon.clone();
        if let Some((_, fi, s0, s1)) = crate::features::gate_runs(m, &poly).into_iter().max_by(|a, b| a.0.total_cmp(&b.0)) { crate::access::open_gate(m, fi, (s0 + s1) * 0.5); }
    }
}
