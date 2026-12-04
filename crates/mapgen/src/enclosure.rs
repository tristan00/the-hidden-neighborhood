use area::geom::{line_length, nearest_on_polyline, nearest_on_segment as onto, polyline_locate, simplify_line};
use crate::import::Evidence;
use crate::plots::{self, Site};
use sim::map::{dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, signed_area, BuildingKind, Fence, FenceMaterial, FootAccess, MapData, Opening, OpeningKind, Prop, PropKind, Source, Vec2, YardKind};

const STEP: f32 = 0.25;
const SEEN_M: f32 = 1.3;
const SAME_M: f32 = 0.45;
const ENCLOSED: f32 = 0.22;
const SURROUNDED: f32 = 0.3;
const FRONTED: f32 = 0.35;
const RETURN_M: f32 = 8.0;
const ANCHOR_M: f32 = 1.3;
const INNER_M: f32 = 4.0;
const GATE_M: f32 = 1.0;
const FRONT_GATE_M: f32 = 1.2;

struct Habit {
    back: f32,
    silent: f32,
    link: f32,
    hedge: f32,
    height: f32,
    flank: f32,
}

fn habit(m: &MapData, o: &Options) -> Habit {
    let h = |back, silent, link, hedge, height, flank| Habit { back, silent, link, hedge, height, flank };
    match m.region.as_str() {
        _ if o.privacy_fenced => h(0.97, 0.9, 0.06, 0.02, 1.8, 0.4),
        "na_west" => h(0.95, 0.8, 0.08, 0.05, 1.8, 0.4),
        "na_east" if o.old_rows => h(0.95, 0.8, 0.35, 0.02, 1.7, 0.35),
        "na_east" => h(0.7, 0.35, 0.3, 0.08, 1.7, 0.35),
        "uk_ireland" => h(0.98, 0.95, 0.03, 0.12, 1.8, 0.9),
        "europe_central" if o.hedged => h(0.95, 0.9, 0.15, 0.7, 1.6, 0.7),
        "europe_central" => h(0.95, 0.9, 0.35, 0.35, 1.6, 0.7),
        "au_east" | "au_south" | "nz" => h(0.95, 0.9, 0.05, 0.05, 1.8, 0.6),
        _ => h(0.7, 0.35, 0.2, 0.2, 1.6, 0.4),
    }
}

pub struct Options {
    pub walled: bool,
    pub hedged: bool,
    pub desert: bool,
    pub privacy_fenced: bool,
    pub old_rows: bool,
}

struct Seg {
    a: Vec2,
    b: Vec2,
    height: f32,
    hedge: bool,
    wall: bool,
}

#[derive(Clone, Copy)]
struct Spot {
    p: Vec2,
    dir: Vec2,
    corner: bool,
    uv: (f32, f32),
    shut: bool,
    gap: bool,
    laid: bool,
    seen: Option<(f32, bool, bool)>,
}

struct Layer {
    segs: Vec<(Vec2, Vec2)>,
    out: Vec<Fence>,
    gates: Vec<(Vec2, bool)>,
}

fn roll(p: Vec2, salt: u32) -> f32 {
    (sim::map::vary(p.x, p.y, salt) % 1000) as f32 / 1000.0
}

fn parallel(dir: Vec2, a: Vec2, b: Vec2) -> bool {
    let l = a.dist(b).max(1e-6);
    (dir.dot(b - a) / l).abs() > 0.9
}

fn between(m: &MapData, a: Vec2, b: Vec2) -> bool {
    let c = a.lerp(b, 0.5);
    a.dist(b) > 0.8 && m.paths.iter().chain(&m.alleys).any(|w| dist_to_way(c, w) < w.width * 0.5)
}

impl Layer {
    fn nearest(&self, p: Vec2, r: f32) -> Option<Vec2> {
        self.segs.iter().map(|&(a, b)| onto(p, a, b)).filter(|q| q.dist(p) <= r).min_by(|x, y| x.dist(p).total_cmp(&y.dist(p)))
    }

    fn lay(&mut self, mut points: Vec<Vec2>, f: &Fence) {
        points.dedup_by(|a, b| a.dist(*b) < 0.02);
        let simple = simplify_line(&points, 0.03);
        if simple.len() < 2 || line_length(&simple) < 0.5 { return }
        self.segs.extend(simple.windows(2).map(|s| (s[0], s[1])));
        self.out.push(Fence { points: simple, ..f.clone() });
    }
}

pub fn enclose(m: &mut MapData, ev: &Evidence, sites: &[Site], firm: Vec<Fence>, loose: Vec<Fence>, o: &Options) {
    let h = habit(m, o);
    let mut segs: Vec<Seg> = Vec::new();
    for f in firm.iter().chain(&loose) { segs.extend(f.points.windows(2).map(|s| Seg { a: s[0], b: s[1], height: f.height, hedge: f.material == FenceMaterial::Hedge, wall: matches!(f.material, FenceMaterial::Stone | FenceMaterial::Brick) })); }
    for s in ev.sides.iter().flatten() {
        let Some(bar) = s.barrier else { continue };
        segs.extend(s.line.windows(2).map(|w| Seg { a: w[0], b: w[1], height: bar.height_m, hedge: bar.kind == area::BarrierKind::Hedge, wall: matches!(bar.kind, area::BarrierKind::Wall | area::BarrierKind::RetainingWall) }));
    }
    let mut layer = Layer { segs: Vec::new(), out: Vec::new(), gates: Vec::new() };
    for f in &firm { layer.lay(f.points.clone(), f); }
    let firm_segs = layer.segs.clone();
    let rings: Vec<Vec<Spot>> = sim::par::map(sites, |s| ring(m, s, &segs, &firm_segs));
    let flank: Vec<f32> = sites.iter().map(|s| s.back + (s.front - s.back - 0.6) * if m.buildings[s.building].kind == BuildingKind::Terrace { 0.0 } else { h.flank }).collect();
    let back_seen = |i: usize| {
        let back: Vec<&Spot> = rings[i].iter().filter(|q| q.uv.1 <= flank[i] && !q.shut).collect();
        back.iter().filter(|q| q.seen.is_some() || q.laid).count() as f32 / back.len().max(1) as f32
    };
    let mut open = Vec::new();
    for (i, s) in sites.iter().enumerate() {
        let seen = back_seen(i);
        let inner = segs.iter().filter(|g| { let p = g.a.lerp(g.b, 0.5); let v = s.frame.uv(p).1; v < s.back && v > s.back - 12.0 && point_in_polygon(p, &m.lots[s.lot].outline) && dist_to_boundary(&m.lots[s.lot].outline, p) > SEEN_M }).map(|g| g.a.dist(g.b)).sum::<f32>();
        let lane = rings[i].iter().filter(|q| q.uv.1 <= flank[i] && m.paths.iter().any(|w| w.foot_access != Some(FootAccess::Private) && dist_to_way(q.p, w) < w.width * 0.5 + 1.5)).count() as f32 * STEP > LANE_SIDE_M;
        let odds = if seen >= ENCLOSED || lane && !crate::streets::america(m) { 1.0 } else if ev.dense { h.back * h.silent * (0.5 + seen / ENCLOSED) } else { h.back };
        if inner < INNER_M && roll(s.frame.at, 29) < odds {
            for run in runs(&rings[i], |q| q.uv.1 <= flank[i] && !q.shut) { lay_run(m, &mut layer, &run, &garden_fence(m, s, &h, o), s, true); }
        } else {
            open.push(i);
        }
        front(m, &mut layer, ev, s, &rings[i], flank[i], o);
    }
    loop {
        let shut = open.iter().position(|&i| {
            let back: Vec<&Spot> = rings[i].iter().filter(|q| q.uv.1 <= flank[i] && !q.shut && !q.gap).collect();
            back.iter().filter(|q| q.laid || layer.nearest(q.p, SAME_M).is_some()).count() as f32 > SURROUNDED * back.len() as f32
        });
        let Some(k) = shut else { break };
        let i = open.remove(k);
        for run in runs(&rings[i], |q| q.uv.1 <= flank[i] && !q.shut) { lay_run(m, &mut layer, &run, &garden_fence(m, &sites[i], &h, o), &sites[i], true); }
    }
    anchored(m, &mut layer, loose);
    m.replace_fences(layer.out);
    for f in m.fences.iter_mut().filter(|f| o.desert && f.material == FenceMaterial::Hedge && f.source != Source::Observed) { *f = Fence { points: std::mem::take(&mut f.points), ..Fence::of(Vec::new(), f.height.min(1.5), FenceMaterial::Stone) }; }
    crate::boundaries::rails(m);
    crate::boundaries::tidy(m, 0);
    crate::boundaries::halve_slivers(m);
    crate::boundaries::straighten(m);
    crate::boundaries::behind_walks(m);
    crate::fill::open_driveways(m);
    crate::fill::cut_fences_in_buildings(m);
    crate::fill::cut_fences_on_streets(m);
    tie_ends(m);
    let (w, h) = (m.width, m.height);
    for p in m.fences.iter_mut().flat_map(|f| &mut f.points) { *p = Vec2::new(p.x.clamp(0.0, w), p.y.clamp(0.0, h)); }
    for (at, shut) in layer.gates {
        let Some((fi, s, total)) = m.fences.iter().enumerate().find_map(|(fi, f)| {
            let (s, d) = polyline_locate(&f.points, at);
            (d < 0.05).then(|| (fi, s, f.length()))
        }) else { continue };
        if s > GATE_M * 0.5 && s + GATE_M * 0.5 < total { gate(m, fi, s - GATE_M * 0.5, s + GATE_M * 0.5, shut); }
    }
    path_gates(m);
    m.retain_props(|_, p| p.kind != PropKind::Hedge);
    hedge_markers(m);
}

fn gate(m: &mut MapData, fence: usize, s0: f32, s1: f32, shut: bool) {
    let f = &m.fences[fence];
    let hedge = f.material == FenceMaterial::Hedge;
    let top_cm = if shut && !hedge { crate::lots::GATE_GAP_CM.min(f.height * 100.0 - 1.0) } else { f.height * 100.0 };
    m.openings.push(Opening { source: Source::Generated, fence: fence as u32, s0, s1, bottom_cm: 0.0, top_cm, kind: if hedge { OpeningKind::Gap } else { OpeningKind::Gate } });
}

fn hedge_markers(m: &mut MapData) {
    for (fi, f) in m.fences.iter().enumerate().filter(|(_, f)| f.material == FenceMaterial::Hedge) {
        let mut s = 0.0;
        for w in f.points.windows(2) {
            let l = w[0].dist(w[1]);
            let n = (l / 1.8).ceil().max(1.0) as usize;
            for k in 0..n {
                let t = (k as f32 + 0.5) / n as f32;
                let clear = !m.openings.iter().any(|o| o.fence as usize == fi && (o.s0 - 0.9..o.s1 + 0.9).contains(&(s + l * t)));
                if clear { m.props.push(Prop { kind: PropKind::Hedge, pos: w[0].lerp(w[1], t) }); }
            }
            s += l;
        }
    }
}

fn clear_of_paths(m: &MapData, s: &Site) -> Vec<Vec2> {
    let lot = &m.lots[s.lot].outline;
    let home = &m.buildings[s.building].footprint;
    let c = plots::centroid(home);
    let mut poly = lot.clone();
    for w in m.paths.iter().filter(|w| w.foot_access != Some(FootAccess::Private)) {
        for q in w.points.windows(2) {
            let l = q[0].dist(q[1]);
            let n = (l / 0.5).ceil() as usize;
            if l < 0.5 || (0..=n).filter(|k| point_in_polygon(q[0].lerp(q[1], *k as f32 / n.max(1) as f32), &poly)).count() < 4 { continue }
            let u = (q[1] - q[0]) / l;
            let normal = u.perp() * if u.cross(c - q[0]) >= 0.0 { 1.0 } else { -1.0 };
            let at = q[0] + normal * (w.width * 0.5 + 0.1);
            if home.iter().any(|&p| (p - at).dot(normal) < 0.2) { continue }
            let cut = plots::clip(&poly, at, normal);
            if signed_area(&cut).abs() > signed_area(lot).abs() * OWN_SHARE { poly = cut; }
        }
    }
    poly
}

fn ring(m: &MapData, s: &Site, segs: &[Seg], firm: &[(Vec2, Vec2)]) -> Vec<Spot> {
    let o = &clear_of_paths(m, s);
    let ccw: Vec<Vec2> = if signed_area(o) > 0.0 { o.clone() } else { o.iter().rev().copied().collect() };
    let c = plots::centroid(o);
    let near: Vec<&Seg> = segs.iter().filter(|g| dist_seg(c, g.a, g.b) < 80.0).collect();
    let mut out = Vec::new();
    for i in 0..ccw.len() {
        let (a, b) = (ccw[i], ccw[(i + 1) % ccw.len()]);
        let l = a.dist(b);
        if l < 0.05 { continue }
        let dir = (b - a) / l;
        let n = (l / STEP).ceil() as usize;
        for k in 0..n {
            let p = a.lerp(b, k as f32 / n as f32);
            let at_edge = p.x < 0.3 || p.y < 0.3 || p.x > m.width - 0.3 || p.y > m.height - 0.3;
            let way = m.roads.iter().any(|w| dist_to_way(p, w) <= w.outer_half() - 0.05) || m.alleys.iter().any(|w| dist_to_way(p, w) <= w.width * 0.5 + 0.1) || m.paths.iter().any(|w| w.foot_access != Some(FootAccess::Private) && dist_to_way(p, w) <= w.width * 0.5 + 0.05);
            let wall = m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < 0.25);
            let gap = m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && (point_in_polygon(p, &y.outline) || dist_to_boundary(&y.outline, p) < 0.2))
                && !m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && along_drive(m, &y.outline, p, dir));
            let beside = m.paths.iter().filter(|w| w.foot_access == Some(FootAccess::Private)).flat_map(|w| w.points.windows(2)).any(|q| dist_seg(p, q[0], q[1]) < 0.8 && parallel(dir, q[0], q[1]));
            let gap = gap || beside;
            let corridor = 1.4;
            let seen = near.iter().filter(|g| dist_seg(p, g.a, g.b) < corridor && parallel(dir, g.a, g.b)).min_by(|x, y| dist_seg(p, x.a, x.b).total_cmp(&dist_seg(p, y.a, y.b))).map(|g| (g.height, g.hedge, g.wall));
            let laid = firm.iter().any(|&(a, b)| dist_seg(p, a, b) < corridor && parallel(dir, a, b));
            out.push(Spot { p, dir, corner: k == 0, uv: s.frame.uv(p), shut: at_edge || way || wall, gap, laid, seen });
        }
    }
    out
}

pub(crate) fn drive_axis(m: &MapData, o: &[Vec2]) -> Vec2 {
    let c = plots::centroid(o);
    m.roads.iter().chain(&m.alleys)
        .filter(|w| w.points.len() >= 2)
        .map(|w| { let (_, d, _, t) = nearest_on_polyline(&w.points, c); (d, t.perp()) })
        .filter(|(d, _)| *d < 30.0)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or_else(|| sim::map::longest_edge_dir(o), |(_, n)| n)
}

fn along_drive(m: &MapData, o: &[Vec2], p: Vec2, dir: Vec2) -> bool {
    drive_axis(m, o).dot(dir).abs() > 0.78 && dist_to_boundary(o, p) < 0.45 && !point_in_polygon(p, o)
}

fn runs(ring: &[Spot], keep: impl Fn(&Spot) -> bool) -> Vec<Vec<Spot>> {
    let n = ring.len();
    let on: Vec<bool> = ring.iter().map(keep).collect();
    if n == 0 || !on.iter().any(|b| *b) { return Vec::new() }
    let start = (0..n).find(|&i| !on[i]).unwrap_or(0);
    let mut out: Vec<Vec<Spot>> = vec![Vec::new()];
    for k in 0..n {
        let i = (start + k) % n;
        if on[i] { out.last_mut().unwrap().push(ring[i]); } else if !out.last().unwrap().is_empty() { out.push(Vec::new()); }
    }
    if on.iter().all(|b| *b) { let first = out[0][0]; out[0].push(first); }
    out.retain(|r| r.len() > 1);
    out
}

fn garden_fence(m: &MapData, s: &Site, h: &Habit, o: &Options) -> Fence {
    let block = plots::nearest_road(m, s.frame.at).and_then(|(w, _)| w.name.clone()).map_or(0, |n| n.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32)));
    let r = if roll(s.frame.at, 41) < 0.6 { (block % 1000) as f32 / 1000.0 } else { roll(s.frame.at, 43) };
    if o.walled {
        return if r < if o.desert { 0.92 } else { 0.6 } { Fence::of(Vec::new(), 1.9, FenceMaterial::Stone) } else { Fence::of(Vec::new(), 1.5, FenceMaterial::ChainLink) };
    }
    if roll(s.frame.at, 47) < h.hedge { return Fence::of(Vec::new(), 1.7, FenceMaterial::Hedge) }
    if r < h.link { Fence::of(Vec::new(), 1.2, FenceMaterial::ChainLink) } else { Fence::of(Vec::new(), h.height, FenceMaterial::Wood) }
}

fn dressed(style: &Fence, edge: &[Spot]) -> Fence {
    let seen: Vec<(f32, bool, bool)> = edge.iter().filter_map(|q| q.seen).collect();
    if seen.len() * 10 < edge.len() * 4 { return style.clone() }
    let hedge = seen.iter().filter(|s| s.1).count() * 2 > seen.len();
    let wall = !hedge && seen.iter().filter(|s| s.2).count() * 2 > seen.len();
    let mut hs: Vec<f32> = seen.iter().filter(|s| s.1 == hedge && (!wall || s.2)).map(|s| s.0).collect();
    hs.sort_by(f32::total_cmp);
    let high = hs[hs.len() / 2];
    let mut f = match (hedge, wall, style.material) {
        (true, _, _) => Fence::of(Vec::new(), high.clamp(1.1, 1.9), FenceMaterial::Hedge),
        (false, true, FenceMaterial::Brick) => Fence::of(Vec::new(), high.clamp(0.7, 2.2), FenceMaterial::Brick),
        (false, true, _) => Fence::of(Vec::new(), high.clamp(0.7, 2.2), FenceMaterial::Stone),
        (false, false, FenceMaterial::Hedge) => Fence::of(Vec::new(), high.clamp(0.9, 2.1), FenceMaterial::Wood),
        (false, false, FenceMaterial::ChainLink) if high > 1.5 => Fence::of(Vec::new(), 1.8, FenceMaterial::Wood),
        _ => Fence { height: high.clamp(style.height - 0.4, style.height + 0.4), ..style.clone() },
    };
    f.height = (f.height * 10.0).round() / 10.0;
    f
}

fn lay_run(m: &MapData, layer: &mut Layer, run: &[Spot], style: &Fence, s: &Site, closed: bool) {
    let mut edges: Vec<(usize, usize)> = Vec::new();
    for i in 0..run.len() {
        if i == 0 || run[i].corner && run[i].dir.dot(run[i - 1].dir) < 0.94 { edges.push((i, i + 1)); } else { edges.last_mut().unwrap().1 = i + 1; }
    }
    let mut pieces: Vec<(Fence, Vec<Vec2>)> = Vec::new();
    for &(a, z) in &edges {
        let f = dressed(style, &run[a..z]);
        let before = layer.segs.len();
        let mut cur: Vec<Vec2> = Vec::new();
        let end = if z < run.len() { z + 1 } else { z };
        let corridor = 1.4;
        for q in &run[a..end] {
            let taken = q.gap || q.laid || layer.segs[..before].iter().any(|&(x, y)| dist_seg(q.p, x, y) < corridor && parallel(q.dir, x, y) && !between(m, q.p, onto(q.p, x, y)));
            if taken {
                if cur.len() > 1 { if !q.gap { cur.push(layer.nearest(q.p, SEEN_M).unwrap_or(q.p)); } pieces.push((f.clone(), std::mem::take(&mut cur))); }
                cur.clear();
                if !q.gap { cur.push(layer.nearest(q.p, SEEN_M).unwrap_or(q.p)); }
            } else {
                cur.push(q.p);
            }
        }
        if cur.len() > 1 { pieces.push((f, cur)); }
    }
    let mut joined: Vec<(Fence, Vec<Vec2>)> = Vec::new();
    for (f, p) in pieces {
        match joined.last_mut() {
            Some((g, q)) if g.material == f.material && (g.height - f.height).abs() < 0.25 && q[q.len() - 1].dist(p[0]) < 0.3 => q.extend(p),
            _ => joined.push((f, p)),
        }
    }
    joined.retain(|(_, p)| line_length(p) > 0.6);
    let snap_wall = |p: Vec2| {
        if m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && (point_in_polygon(p, &y.outline) || dist_to_boundary(&y.outline, p) < 0.35)) {
            return None;
        }
        m.buildings.iter().map(|b| sim::map::nearest_on_boundary(&b.footprint, p)).filter(|(_, d)| *d > 0.04 && *d < 0.85).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(q, _)| q)
    };
    for (f, mut p) in joined {
        if let Some(q) = snap_wall(p[0]) { p.insert(0, q); }
        if let Some(q) = snap_wall(p[p.len() - 1]) { p.push(q); }
        layer.lay(p, &f);
    }
    if !closed { return }
    for q in [run[0], run[run.len() - 1]] {
        if q.gap || q.uv.1 < s.back - 1.5 || q.uv.1 > s.front + 1.5 { continue }
        let toward = if q.uv.0 < (s.u0 + s.u1) * 0.5 { 1.0 } else { -1.0 };
        let Some(end) = reach_wall(m, s, q.p, toward) else { continue };
        let l = q.p.dist(end);
        if l < 0.35 { continue }
        let start = layer.nearest(q.p, SAME_M).unwrap_or(q.p);
        let f = if style.material == FenceMaterial::Hedge { Fence::of(Vec::new(), 1.7, if matches!(m.country.as_str(), "DE" | "AT" | "CH" | "FR" | "CZ" | "PL") { FenceMaterial::ChainLink } else { FenceMaterial::Wood }) } else { style.clone() };
        layer.lay(vec![start, end], &f);
        if start.dist(end) > GATE_M + 0.1 { layer.gates.push((start.lerp(end, 0.5), roll(q.p, 53) < 0.6)); }
    }
}

fn reach_wall(m: &MapData, s: &Site, p: Vec2, toward: f32) -> Option<Vec2> {
    let u = s.frame.along * toward;
    let home = &m.buildings[s.building].footprint;
    let mut d = 0.1;
    while d < RETURN_M {
        let q = p + u * d;
        if point_in_polygon(q, home) { return Some(q - u * 0.03) }
        if m.buildings.iter().enumerate().any(|(i, b)| i != s.building && point_in_polygon(q, &b.footprint))
            || m.roads.iter().any(|w| dist_to_way(q, w) < w.width * 0.5)
            || m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && point_in_polygon(q, &y.outline)) { return None }
        d += 0.1;
    }
    None
}

fn front(m: &MapData, layer: &mut Layer, ev: &Evidence, s: &Site, ring: &[Spot], flank: f32, o: &Options) {
    let b = &m.buildings[s.building];
    let ahead: Vec<Vec<Spot>> = runs(ring, |q| q.uv.1 > flank && !q.shut);
    let spots: Vec<&Spot> = ahead.iter().flatten().collect();
    if spots.len() < 8 { return }
    let seen: Vec<(f32, bool, bool)> = spots.iter().filter_map(|q| q.seen).collect();
    let share = seen.len() as f32 / spots.len() as f32;
    let cc = crate::priors::country(m.lat_lon.0, m.lat_lon.1, &m.country);
    let year = b.year.unwrap_or(m.lots[s.lot].year_built);
    let terrace = b.kind == BuildingKind::Terrace || s.u1 - s.u0 < 6.5;
    let historic = (1..1919).contains(&year) || year == 0 && terrace;
    let block = plots::nearest_road(m, s.frame.at).and_then(|(w, _)| w.name.clone()).map_or(0, |n| n.bytes().fold(11u32, |a, b| a.wrapping_mul(33).wrapping_add(b as u32)));
    let r = if roll(s.frame.at, 61) < 0.5 { (block % 997) as f32 / 997.0 } else { roll(s.frame.at, 67) };
    let usual = crate::priors::front(&cc, o.walled, terrace, historic, r as f64);
    let style = if share >= FRONTED {
        let hedge = seen.iter().filter(|s| s.1).count() * 2 > seen.len();
        let wall = !hedge && seen.iter().filter(|s| s.2).count() * 2 > seen.len();
        let mut hs: Vec<f32> = seen.iter().map(|s| s.0).collect();
        hs.sort_by(f32::total_cmp);
        let high = hs[hs.len() / 2];
        match usual {
            _ if hedge => Fence::of(Vec::new(), high.clamp(0.7, 1.4), FenceMaterial::Hedge),
            Some((FenceMaterial::Brick, _)) if wall => Fence::of(Vec::new(), high.clamp(0.6, 1.9), FenceMaterial::Brick),
            _ if wall => Fence::of(Vec::new(), high.clamp(0.6, 1.9), FenceMaterial::Stone),
            Some((mat, _)) if mat != FenceMaterial::Hedge => Fence::of(Vec::new(), high.clamp(0.6, 1.9), mat),
            _ if matches!(cc.as_str(), "US" | "CA") => Fence::of(Vec::new(), high.clamp(0.6, 1.1), FenceMaterial::Hedge),
            _ => Fence::of(Vec::new(), high.clamp(0.8, 1.9), if high > 1.5 || !matches!(cc.as_str(), "GB" | "IE") { FenceMaterial::Wood } else { FenceMaterial::Brick }),
        }
    } else {
        let Some((mat, high)) = usual else { return };
        if ev.dense && share < 0.08 && !o.walled && roll(s.frame.at, 71) < 0.7 { return }
        Fence::of(Vec::new(), high, mat)
    };
    for run in ahead { lay_run(m, layer, &run, &style, s, false); }
}

struct Loose {
    fence: Fence,
    ends: [bool; 2],
    marks: Vec<(Vec2, Vec2, bool)>,
}

impl Loose {
    fn of(m: &MapData, fence: Fence) -> Loose {
        let marks = fence.points.windows(2).flat_map(|s| {
            let (s, l) = ([s[0], s[1]], s[0].dist(s[1]));
            let (n, dir) = ((l / 0.5).ceil().max(1.0) as usize, (s[1] - s[0]) / l.max(1e-6));
            (0..n).map(move |k| (s[0].lerp(s[1], (k as f32 + 0.5) / n as f32), dir, false))
        }).collect();
        let ends = [fence.points[0], fence.points[fence.points.len() - 1]].map(|p| m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, p) < ANCHOR_M));
        Loose { fence, ends, marks }
    }

    fn meet(&mut self, laid: &[(Vec2, Vec2)]) -> bool {
        for (p, dir, hit) in self.marks.iter_mut().filter(|k| !k.2) {
            *hit = laid.iter().any(|&(a, b)| dist_seg(*p, a, b) < SEEN_M + 0.4 && parallel(*dir, a, b));
        }
        let points = &self.fence.points;
        for (p, held) in [points[0], points[points.len() - 1]].into_iter().zip(&mut self.ends) {
            *held = *held || laid.iter().any(|&(a, b)| dist_seg(p, a, b) <= ANCHOR_M);
        }
        self.marks.iter().filter(|k| k.2).count() * 2 < self.marks.len()
    }

    fn keeps(&self) -> bool {
        let (l, hedge) = (self.fence.length(), self.fence.material == FenceMaterial::Hedge);
        let ends = self.ends.iter().filter(|e| **e).count();
        l >= 14.0 && (ends > 0 || l >= 28.0) || ends == 2 || ends == 1 && l >= 2.5 && !hedge || hedge && l >= 4.0
    }
}

fn anchored(m: &MapData, layer: &mut Layer, loose: Vec<Fence>) {
    let mut loose: Vec<Loose> = sim::par::map(&loose, |f| {
        let mut l = Loose::of(m, f.clone());
        l.meet(&layer.segs).then_some(l)
    }).into_iter().flatten().collect();
    loose.sort_by(|a, b| b.fence.length().total_cmp(&a.fence.length()));
    while let Some(i) = loose.iter().position(Loose::keeps) {
        let f = loose.remove(i).fence;
        let mut points = f.points.clone();
        let snap = |p: Vec2| layer.nearest(p, ANCHOR_M).or_else(|| m.buildings.iter().find_map(|b| { let (q, d) = sim::map::nearest_on_boundary(&b.footprint, p); (d < ANCHOR_M).then_some(q) })).unwrap_or(p);
        let last = points.len() - 1;
        let (a, b) = (snap(points[0]), snap(points[last]));
        if a.dist(points[0]) > 0.05 { points.insert(0, a); }
        if b.dist(points[points.len() - 1]) > 0.05 { points.push(b); }
        let before = layer.segs.len();
        layer.lay(points, &f);
        loose.retain_mut(|l| l.meet(&layer.segs[before..]));
    }
}

const RAIL_M: f32 = 1.35;
const LANE_SIDE_M: f32 = 4.0;
const OWN_SHARE: f32 = 0.55;
const HOLD_M: f32 = 0.45;

struct Holds<'a> {
    m: &'a MapData,
    skip: usize,
    dropped: &'a [bool],
    observed_only: bool,
}

impl Holds<'_> {
    fn target(&self, p: Vec2) -> bool {
        let m = self.m;
        p.x < 1.0 || p.y < 1.0 || p.x > m.width - 1.0 || p.y > m.height - 1.0
            || m.fences.iter().enumerate().any(|(i, f)| {
                i != self.skip && !self.dropped[i]
                    && (!self.observed_only || matches!(f.source, Source::Observed | Source::Lidar))
                    && f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < HOLD_M)
            })
            || m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < HOLD_M)
            || m.roads.iter().chain(&m.alleys).chain(&m.paths).any(|w| w.foot_access != Some(FootAccess::Private) && dist_to_way(p, w) < w.outer_half() + 0.8)
            || m.areas.iter().any(|a| (a.kind.street() || a.kind == sim::map::AreaKind::Water) && (a.contains(p) || a.edge_distance(p) < 0.8))
            || m.lots.iter().any(|l| l.outline.iter().any(|q| q.dist(p) < 0.9))
    }

    fn anchored(&self, p: Vec2) -> bool {
        self.target(p)
            || self.m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && (point_in_polygon(p, &y.outline) || dist_to_boundary(&y.outline, p) < 1.0))
    }
}

pub fn tie_ends(m: &mut MapData) {
    for _ in 0..3 {
        let before = m.fences.len();
        tie_ends_pass(m);
        if m.fences.len() == before { break }
    }
}

fn tie_ends_pass(m: &mut MapData) {
    let mut dropped = vec![false; m.fences.len()];
    for fi in 0..m.fences.len() {
        let measured = matches!(m.fences[fi].source, Source::Observed | Source::Lidar);
        let kept = {
            let h = Holds { m, skip: fi, dropped: &dropped, observed_only: measured };
            let mut f = m.fences[fi].clone();
            let mut loose = 0;
            let on_drive = |c: Vec2| m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && (point_in_polygon(c, &y.outline) || dist_to_boundary(&y.outline, c) < 0.2));
            let on_walk = |c: Vec2| !measured && m.paths.iter().any(|w| w.foot_access == Some(FootAccess::Private) && dist_to_way(c, w) < w.width * 0.5 + 0.15);
            let clear_ray = |p: Vec2, target: Vec2| {
                let d = p.dist(target);
                let n = (d / 0.25).ceil().max(1.0) as usize;
                (1..n).all(|k| {
                    let c = p.lerp(target, k as f32 / n as f32);
                    !crate::streets::on_carriage(m, c, 0.0) && !m.roads.iter().any(|w| crate::streets::in_walk(w, c))
                        && !m.areas.iter().any(|a| a.kind == sim::map::AreaKind::Water && a.contains(c))
                        && !m.buildings.iter().any(|b| point_in_polygon(c, &b.footprint))
                        && !on_drive(c) && !on_walk(c)
                        && !m.fences.iter().enumerate().any(|(i, g)| i != fi && !dropped[i] && (!measured || matches!(g.source, Source::Observed | Source::Lidar)) && g.points.windows(2).any(|s| dist_seg(c, s[0], s[1]) < 0.2))
                })
            };
            for back in [true, false] {
                if back { f.points.reverse(); }
                let n = f.points.len();
                let (p, q) = (f.points[n - 1], f.points[n - 2]);
                let u = (p - q) / p.dist(q).max(1e-3);
                if !h.anchored(p) {
                    let reach = [(1.0, 0.0), (0.0, 1.0), (0.0, -1.0)].into_iter().filter_map(|(a, b)| {
                        let d = Vec2::new(u.x * a - u.y * b, u.y * a + u.x * b);
                        let limit = if a > 0.0 { 10.0 } else { 4.5 };
                        let mut t = 0.2;
                        while t < limit {
                            let c = p + d * t;
                            if crate::streets::on_carriage(m, c, 0.0) || m.roads.iter().any(|w| crate::streets::in_walk(w, c)) || m.areas.iter().any(|a| a.kind == sim::map::AreaKind::Water && a.contains(c)) || on_drive(c) || on_walk(c) { return None }
                            if h.target(c) { return Some((t + if a == 0.0 { 1.0 } else { 0.0 }, c)) }
                            t += 0.2;
                        }
                        None
                    }).min_by(|a, b| a.0.total_cmp(&b.0)).or_else(|| {
                        let bld = m.buildings.iter().map(|b| (sim::map::nearest_on_boundary(&b.footprint, p).0, 5.0f32));
                        let fen = m.fences.iter().enumerate().filter(|(i, g)| *i != fi && !dropped[*i] && (!measured || matches!(g.source, Source::Observed | Source::Lidar))).flat_map(|(_, g)| g.points.windows(2).map(|s| (onto(p, s[0], s[1]), 5.0f32)));
                        let corners = m.lots.iter().flat_map(|l| l.outline.iter().map(|&c| (c, 8.0f32)));
                        let ways = m.roads.iter().chain(&m.alleys).chain(&m.paths).filter(|w| w.foot_access != Some(FootAccess::Private)).flat_map(|w| {
                            let back = w.outer_half() + 0.5;
                            w.points.windows(2).filter_map(move |s| {
                                let q = onto(p, s[0], s[1]);
                                let d = p.dist(q);
                                (d > back + 0.05).then(|| (q.lerp(p, back / d), 8.0f32))
                            })
                        });
                        bld.chain(fen).chain(corners).chain(ways)
                            .map(|(c, lim)| (p.dist(c), lim, c))
                            .filter(|(d, lim, c)| *d > 0.05 && *d <= *lim && clear_ray(p, *c))
                            .min_by(|a, b| a.0.total_cmp(&b.0))
                            .map(|(d, _, c)| (d, c))
                    });
                    match reach {
                        Some((_, c)) => f.points.push(c),
                        None => loose += 1,
                    }
                }
                if back { f.points.reverse(); }
            }
            let mid = f.points[f.points.len() / 2];
            let res = m.lots.iter().any(|l| l.residential && point_in_polygon(mid, &l.outline));
            let stray = f.source != Source::Observed && (f.material != FenceMaterial::Hedge && f.length() < 14.0 && (loose == 2 || loose == 1 && !res) || !res && loose > 0 && f.length() < 22.0);
            (!stray).then_some(f)
        };
        match kept {
            Some(f) => m.fences[fi] = f,
            None => dropped[fi] = true,
        }
    }
    if dropped.contains(&true) {
        m.retain_fences(|i, _| !dropped[i]);
    }
}

pub fn path_gates(m: &mut MapData) {
    loop {
        let mut changed = false;
        for (fi, wi, at, _) in crate::boundaries::path_fence_crossings(m, true) {
            let w = &m.paths[wi];
            if w.foot_access == Some(FootAccess::Private) || m.fences[fi].source == Source::Observed || m.fences[fi].height <= RAIL_M { continue }
            let wide = w.width + 0.3;
            let total = m.fences[fi].length();
            let (s0, s1) = ((at - wide * 0.5).max(0.0), (at + wide * 0.5).min(total));
            if s1 - s0 > 0.1 && crate::boundaries::cut_out(m, fi, s0, s1) {
                changed = true;
                break;
            }
        }
        if !changed { break }
    }
    let mut found: Vec<(usize, f32, f32)> = crate::boundaries::path_fence_crossings(m, true).into_iter().map(|(fi, wi, at, _)| {
        let w = &m.paths[wi];
        let wide = if w.foot_access != Some(FootAccess::Private) { w.width + 0.3 } else { FRONT_GATE_M };
        (fi, at, wide)
    }).collect();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (fi, at, wide) in found {
        let total = m.fences[fi].length();
        let (s0, s1) = ((at - wide * 0.5).max(0.0), (at + wide * 0.5).min(total));
        if s1 - s0 < 0.05 { continue }
        let high = m.fences[fi].height;
        if m.openings.iter().any(|o| o.fence as usize == fi && o.human_passable(high) && o.s0 < at + 0.2 && o.s1 > at - 0.2) { continue }
        let (s0, s1) = crate::access::absorb_openings(m, fi, s0, s1);
        gate(m, fi, s0, s1, false);
    }
}
