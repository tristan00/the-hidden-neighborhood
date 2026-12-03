use area::geom::{nearest_on_segment as onto, polyline_at, seg_intersect, simplify_line};
use crate::access::Access;
use sim::map::{dist_seg, dist_to_boundary, dist_to_way, AreaKind, Fence, FenceMaterial, FootAccess, MapData, OpeningKind, PropKind, Source, StreetClass, Vec2};

const STEP_M: f32 = 0.25;
const BEHIND_M: f32 = 0.5;
const STUB_HOLD_M: f32 = 0.5;
const STUB_M: f32 = 3.0;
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

pub fn rails(m: &mut MapData) {
    let tracks: Vec<sim::map::Way> = m.railways.iter().filter(|w| w.class != Some(StreetClass::Tram) && !w.is_bridge()).cloned().collect();
    let mut laid: Vec<Fence> = Vec::new();
    for (wi, w) in tracks.iter().enumerate() {
        for side in [1.0, -1.0] {
            let total = w.along_to(w.points.len() - 1);
            let mut run: Vec<Vec2> = Vec::new();
            let mut runs = Vec::new();
            let off = |s: f32, d: f32| { let (q, u) = w.at(s); q + u.perp() * (d * side) };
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
            laid.extend(runs.into_iter().filter(|r| r.len() as f32 > RAIL_MIN_M).map(|r| Fence::of(simplify_line(&r, 0.3), 1.8, FenceMaterial::ChainLink)));
        }
    }
    m.fences.extend(laid);
}

pub fn tidy(m: &mut MapData, first: usize) {
    let rank = |s: Source| match s { Source::Generated => 0u8, Source::Lidar => 1, _ => 2 };
    let mut order: Vec<usize> = (first..m.fences.len()).collect();
    order.sort_by(|&a, &b| rank(m.fences[b].source).cmp(&rank(m.fences[a].source)).then(m.fences[b].length().total_cmp(&m.fences[a].length())).then(a.cmp(&b)));
    let lanes: Vec<&sim::map::Way> = m.paths.iter().chain(&m.alleys).filter(|w| w.foot_access != Some(FootAccess::Private)).collect();
    let mut kept: Vec<Fence> = m.fences[..first].to_vec();
    let mut segs: Vec<(Vec2, Vec2)> = kept.iter().flat_map(|f| f.points.windows(2).map(|s| (s[0], s[1]))).collect();
    let twin_m = 1.4;
    for i in order {
        let f = &m.fences[i];
        if f.source == Source::Observed {
            segs.extend(f.points.windows(2).map(|s| (s[0], s[1])));
            kept.push(f.clone());
            continue;
        }
        let (lo, hi) = sim::map::bbox(&f.points);
        let near: Vec<(Vec2, Vec2)> = segs.iter().filter(|(a, b)| a.x.max(b.x) > lo.x - twin_m && a.x.min(b.x) < hi.x + twin_m && a.y.max(b.y) > lo.y - twin_m && a.y.min(b.y) < hi.y + twin_m).copied().collect();
        let twin = |p: Vec2, d: Vec2| near.iter().filter(|(a, b)| {
            let l = a.dist(*b).max(1e-6);
            (*b - *a).dot(d).abs() / l > 0.91 && dist_seg(p, *a, *b) < twin_m
        }).map(|(a, b)| onto(p, *a, *b)).filter(|q| q.dist(p) < 0.5 || !lanes.iter().any(|w| dist_to_way(q.lerp(p, 0.5), w) < w.width * 0.5)).min_by(|a, b| a.dist(p).total_cmp(&b.dist(p)));
        let walls: Vec<&Vec<Vec2>> = m.buildings.iter().map(|b| &b.footprint).filter(|b| { let (l, h) = sim::map::bbox(b); l.x < hi.x && h.x > lo.x && l.y < hi.y && h.y > lo.y }).collect();
        let mut pieces: Vec<Vec<Vec2>> = vec![Vec::new()];
        for s in f.points.windows(2) {
            let l = s[0].dist(s[1]).max(1e-6);
            let d = (s[1] - s[0]) / l;
            let n = (l / STEP_M).ceil().max(1.0) as usize;
            for k in 0..=n {
                let p = s[0].lerp(s[1], k as f32 / n as f32);
                let piece = pieces.last_mut().unwrap();
                if walls.iter().any(|b| sim::map::point_in_polygon(p, b)) {
                    if !piece.is_empty() { pieces.push(Vec::new()); }
                    continue;
                }
                match twin(p, d) {
                    None => piece.push(p),
                    Some(q) if !piece.is_empty() => { piece.push(q); pieces.push(Vec::new()); }
                    Some(q) if k < n && twin(s[0].lerp(s[1], (k + 1) as f32 / n as f32), d).is_none() => piece.push(q),
                    Some(_) => {}
                }
            }
        }
        for piece in pieces {
            let points = simplify_line(&piece, 0.02);
            if points.len() < 2 || area::geom::line_length(&points) < MIN_PIECE_M { continue }
            segs.extend(points.windows(2).map(|s| (s[0], s[1])));
            kept.push(Fence { points, ..f.clone() });
        }
    }
    let old_to_new: Vec<Option<u32>> = (0..m.fences.len()).map(|i| (i < first).then_some(i as u32)).collect();
    m.remap_fences(kept, &old_to_new);
}

pub fn halve_slivers(m: &mut MapData) {
    let twin_m = 1.4;
    let edges: Vec<(usize, Vec2, Vec2)> = m.lots.iter().enumerate().filter(|(_, l)| l.residential).flat_map(|(li, l)| (0..l.outline.len()).map(move |k| (li, l.outline[k], l.outline[(k + 1) % l.outline.len()]))).collect();
    for f in m.fences.iter_mut().filter(|f| !matches!(f.source, Source::Observed | Source::Lidar)) {
        let (lo, hi) = sim::map::bbox(&f.points);
        let near: Vec<&(usize, Vec2, Vec2)> = edges.iter().filter(|(_, a, b)| a.x.max(b.x) > lo.x - twin_m && a.x.min(b.x) < hi.x + twin_m && a.y.max(b.y) > lo.y - twin_m && a.y.min(b.y) < hi.y + twin_m).collect();
        let mut out = Vec::new();
        for s in f.points.windows(2) {
            let l = s[0].dist(s[1]).max(1e-6);
            let n = (l / (2.0 * STEP_M)).ceil().max(1.0) as usize;
            for k in 0..=n {
                let p = s[0].lerp(s[1], k as f32 / n as f32);
                let mut hits: Vec<(usize, Vec2)> = near.iter().filter(|(_, a, b)| { let e = a.dist(*b).max(1e-6); (*b - *a).dot(s[1] - s[0]).abs() / (e * l) > 0.93 }).map(|(li, a, b)| (*li, onto(p, *a, *b))).filter(|(_, q)| q.dist(p) < twin_m).collect();
                hits.sort_by(|a, b| a.1.dist(p).total_cmp(&b.1.dist(p)));
                let other = hits.first().and_then(|h| hits.iter().filter(|o| o.0 != h.0).max_by(|a, b| a.1.dist(h.1).total_cmp(&b.1.dist(h.1))).map(|o| (h.1, o.1)));
                out.push(other.filter(|(a, b)| a.dist(p) < SLIVER_M && a.dist(*b) > SLIVER_M).map_or(p, |(a, b)| a.lerp(b, 0.5)));
            }
        }
        f.points = simplify_line(&out, 0.02);
    }
}

pub fn behind_walks(m: &mut MapData) {
    let walks: Vec<&sim::map::Way> = m.roads.iter().filter(|w| w.walked()).collect();
    for f in m.fences.iter_mut().filter(|f| f.source == Source::Observed || f.material == FenceMaterial::Hedge) {
        let obs = f.source == Source::Observed;
        let clear = if f.material == FenceMaterial::Hedge && !obs { sim::map::hedge_half(f.height) } else { 0.0 };
        let limit = if obs { 0.45 } else { BEHIND_M + clear };
        let back = |p: Vec2| walks.iter().find_map(|w| {
            let (_, d, q, t) = area::geom::nearest_on_polyline(&w.points, p);
            let e = w.edge(t.cross(p - q) > 0.0);
            let reach = w.width * 0.5 + e.reach() + clear;
            (e.walk_m > 0.0 && d > 0.5 && (0.0..limit).contains(&(reach - d))).then(|| q.lerp(p, reach / d))
        });
        if !f.points.windows(2).any(|s| { let n = s[0].dist(s[1]).ceil().max(1.0) as usize; (0..=n).any(|k| back(s[0].lerp(s[1], k as f32 / n as f32)).is_some()) }) { continue }
        let mut out = Vec::new();
        for s in f.points.windows(2) {
            let n = (s[0].dist(s[1]) / (2.0 * STEP_M)).ceil().max(1.0) as usize;
            out.extend((0..=n).map(|k| s[0].lerp(s[1], k as f32 / n as f32)).map(|p| back(p).unwrap_or(p)));
        }
        f.points = simplify_line(&out, 0.02);
    }
}

pub fn straighten(m: &mut MapData) {
    for f in m.fences.iter_mut().filter(|f| !matches!(f.source, Source::Observed | Source::Lidar)) {
        while let Some(i) = (1..f.points.len().saturating_sub(1)).find(|&i| {
            let (a, p, b) = (f.points[i - 1], f.points[i], f.points[i + 1]);
            let (l, r) = (a.dist(p), p.dist(b));
            l.min(r) < SPIKE_M && (l.min(r) < 0.05 || (p - a).dot(b - p) / (l * r) < SPIKE)
        }) { f.points.remove(i); }
        while let Some(i) = (1..f.points.len().saturating_sub(2)).find(|&i| {
            let (a, b, c, d) = (f.points[i - 1], f.points[i], f.points[i + 1], f.points[i + 2]);
            let turn = |p: Vec2, q: Vec2, r: Vec2| (q - p).cross(r - q) / (p.dist(q) * q.dist(r)).max(1e-6);
            let (t0, t1) = (turn(a, b, c), turn(b, c, d));
            b.dist(c) < JOG_M && t0 * t1 < 0.0 && t0.abs().min(t1.abs()) > 0.3
        }) {
            let (ab, cd) = (f.points[i - 1].dist(f.points[i]), f.points[i + 1].dist(f.points[i + 2]));
            f.points.remove(if ab <= cd { i } else { i + 1 });
        }
    }
}

fn endpoint_held(m: &MapData, fi: usize, p: Vec2) -> bool {
    p.x < 1.0 || p.y < 1.0 || p.x > m.width - 1.0 || p.y > m.height - 1.0
        || m.fences.iter().enumerate().any(|(i, f)| i != fi && f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.6))
        || m.buildings.iter().any(|b| sim::map::point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < 0.6)
        || m.yard_objects.iter().any(|y| y.kind == sim::map::YardKind::Driveway && (sim::map::point_in_polygon(p, &y.outline) || dist_to_boundary(&y.outline, p) < 1.2))
        || m.roads.iter().chain(&m.alleys).chain(&m.paths).any(|w| dist_to_way(p, w) < w.outer_half() + 1.5)
        || m.areas.iter().any(|a| (a.kind.street() || a.kind == AreaKind::Water) && (a.contains(p) || a.edge_distance(p) < 1.2))
        || m.lots.iter().any(|l| l.outline.iter().any(|q| q.dist(p) < 1.0))
}

pub fn prune_stubs(m: &mut MapData) {
    loop {
        let held = |p: Vec2, fi: usize| m.fences.iter().enumerate().any(|(i, f)| i != fi && f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < STUB_HOLD_M))
            || m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, p) < STUB_HOLD_M) || p.x.min(p.y) < 1.0 || p.x > m.width - 1.0 || p.y > m.height - 1.0;
        let stub = |fi: usize| {
            let f = &m.fences[fi];
            let total = f.length();
            if f.source == Source::Observed { return false }
            let open: f32 = m.openings.iter().filter(|o| o.fence as usize == fi && o.human_passable(f.height)).map(|o| o.s1 - o.s0).sum();
            let anchored = usize::from(endpoint_held(m, fi, f.points[0])) + usize::from(endpoint_held(m, fi, f.points[f.points.len() - 1]));
            let ends = usize::from(held(f.points[0], fi)) + usize::from(held(f.points[f.points.len() - 1], fi));
            let lone_lim = if f.material == FenceMaterial::Hedge { 6.5 } else { 14.0 };
            (anchored == 0 && total < lone_lim) || (ends == 1 && total <= STUB_M && total - open < 1.6)
        };
        let drop: Vec<bool> = (0..m.fences.len()).map(stub).collect();
        if !drop.contains(&true) { return }
        m.retain_fences(|i, _| !drop[i]);
        m.build_index();
    }
}

pub fn cut_out(m: &mut MapData, fi: usize, s0: f32, s1: f32) -> bool {
    m.cut_fence(fi, s0, s1, MIN_PIECE_M)
}

pub fn cut_fences(m: &mut MapData, cut: impl Fn(&MapData, Vec2, Vec2) -> bool, min_samples: usize, min_piece_m: f32, keep_measured: bool) -> usize {
    let mut out: Vec<Fence> = Vec::with_capacity(m.fences.len());
    let mut old_to_new: Vec<Option<u32>> = vec![None; m.fences.len()];
    let mut opened = 0;
    for (fi, f) in m.fences.iter().enumerate() {
        if keep_measured && matches!(f.source, Source::Observed | Source::Lidar) {
            old_to_new[fi] = Some(out.len() as u32);
            out.push(f.clone());
            continue;
        }
        let mut samples: Vec<(Vec2, bool)> = Vec::new();
        for (k, s) in f.points.windows(2).enumerate() {
            let len = s[0].dist(s[1]);
            let dir = (s[1] - s[0]) / len.max(1e-6);
            let n = (len / 0.2).ceil().max(1.0) as usize;
            for j in usize::from(k > 0)..=n {
                let p = s[0].lerp(s[1], j as f32 / n as f32);
                samples.push((p, cut(m, p, dir)));
            }
        }
        let mut i = 0;
        while i < samples.len() {
            if samples[i].1 {
                let j = (i..samples.len()).find(|&j| !samples[j].1).unwrap_or(samples.len());
                if j - i < min_samples {
                    for s in &mut samples[i..j] { s.1 = false; }
                }
                i = j;
            } else {
                i += 1;
            }
        }
        if !samples.iter().any(|s| s.1) {
            old_to_new[fi] = Some(out.len() as u32);
            out.push(f.clone());
            continue;
        }
        opened += 1;
        let mut piece: Vec<Vec2> = Vec::new();
        let flush = |piece: &mut Vec<Vec2>, out: &mut Vec<Fence>| {
            if piece.len() >= 2 && area::geom::line_length(piece) >= min_piece_m {
                out.push(Fence { points: simplify_line(piece, 0.005), ..f.clone() });
            }
            piece.clear();
        };
        for &(p, hit) in &samples {
            if hit { flush(&mut piece, &mut out); } else { piece.push(p); }
        }
        flush(&mut piece, &mut out);
    }
    if opened > 0 {
        let drop_hedges: Vec<bool> = m.props.iter().map(|p| p.kind == PropKind::Hedge && (cut(m, p.pos, Vec2::ZERO) || !out.iter().filter(|f| f.material == FenceMaterial::Hedge).any(|r| r.points.windows(2).any(|s| dist_seg(p.pos, s[0], s[1]) < 1.2)))).collect();
        m.remap_fences(out, &old_to_new);
        m.retain_props(|i, _| !drop_hedges[i]);
    }
    opened
}

pub fn clear_doors(m: &mut MapData) {
    let doors: Vec<crate::plots::Frame> = m.buildings.iter().filter(|b| crate::plots::is_home(b)).filter_map(|b| crate::plots::Frame::of(m, b)).collect();
    cut_fences(m, |_, p, _| doors.iter().any(|d| { let (u, v) = d.uv(p); u.abs() < DOOR_HALF_M && (-0.2..DOOR_AHEAD_M).contains(&v) }), 6, MIN_PIECE_M, true);
}

pub fn give_way(m: &mut MapData, walk: &[Vec2]) {
    cut_fences(m, |_, p, dir| walk.windows(2).any(|g| dist_seg(p, g[0], g[1]) < WALK_HALF_M && (g[1] - g[0]).norm().dot(dir).abs() > 0.9), 6, MIN_PIECE_M, true);
}

pub fn path_fence_crossings(m: &MapData, skip_bridges: bool) -> Vec<(usize, usize, f32, Vec2)> {
    let mut out = Vec::new();
    for (fi, f) in m.fences.iter().enumerate() {
        let mut s = 0.0;
        for seg in f.points.windows(2) {
            let l = seg[0].dist(seg[1]);
            for (wi, w) in m.paths.iter().enumerate().filter(|(_, w)| !skip_bridges || !w.is_bridge()) {
                for q in w.points.windows(2) {
                    if let Some((_, u)) = seg_intersect(q[0], q[1], seg[0], seg[1]) {
                        out.push((fi, wi, s + u * l, seg[0].lerp(seg[1], u)));
                    }
                }
            }
            s += l;
        }
    }
    out
}

pub fn prune_gates(m: &mut MapData) {
    let generated = |o: &sim::map::Opening| o.source == Source::Generated && o.kind != OpeningKind::Hole;
    let mut shut = m.clone();
    shut.openings.retain(|o| !generated(o));
    shut.build_index();
    let access = Access::build(&shut);
    let open = crate::gamify::grids::base_grid(m);
    let ways: Vec<(Vec2, Vec2)> = m.paths.iter().flat_map(|w| w.points.windows(2).map(|s| (s[0], s[1]))).collect();
    let crossed = path_fence_crossings(m, false);
    let gates: Vec<(usize, [Option<usize>; 2], (u8, u32))> = m.openings.iter().enumerate().filter(|(_, o)| generated(o)).map(|(i, o)| {
        let f = &m.fences[o.fence as usize];
        let mid_s = (o.s0 + o.s1) * 0.5;
        let mid = polyline_at(&f.points, mid_s);
        let (_, _, _, u) = area::geom::nearest_on_polyline(&f.points, mid);
        let (a, b) = (mid + u.perp() * GATE_SIDE_M, mid - u.perp() * GATE_SIDE_M);
        let passes = open.find_path(a, b, 2.0, 80).is_some_and(|p| p.len() < 12);
        let owners = [access.owner(a), access.owner(b)];
        let own = passes && (owners[0] == owners[1] || owners.contains(&Some(0)));
        let sides = [a, b].map(|p| access.node(p));
        let walked = crossed.iter().any(|&(fi, _, s, _)| fi == o.fence as usize && (o.s0 - 0.4..o.s1 + 0.4).contains(&s))
            || ways.iter().any(|(p, q)| dist_seg(mid, *p, *q) < 0.7);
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
    let spots: Vec<Option<Vec2>> = m.openings.iter().map(|o| {
        let f = &m.fences[o.fence as usize];
        o.human_passable(f.height).then(|| polyline_at(&f.points, (o.s0 + o.s1) * 0.5))
    }).collect();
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
