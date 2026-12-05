use area::geom::{line_length, nearest_on_polyline, nearest_on_segment as onto, polyline_locate, simplify_line};
use area::grid::SpatialGrid;
use crate::import::Evidence;
use crate::plots::{self, Site};
use sim::map::{bbox, dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, signed_area, BuildingKind, Fence, FenceMaterial, FootAccess, MapData, Opening, OpeningKind, Prop, PropKind, Source, Vec2, YardKind};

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

fn habit(o: &Options) -> Habit {
    let h = |back, silent, link, hedge, height, flank| Habit { back, silent, link, hedge, height, flank };
    if o.privacy_fenced {
        h(0.95, 0.85, 0.08, 0.05, 1.8, 0.45)
    } else if o.hedged {
        h(0.9, 0.8, 0.15, 0.65, 1.6, 0.65)
    } else if o.old_rows {
        h(0.92, 0.85, 0.15, 0.15, 1.75, 0.6)
    } else {
        h(0.8, 0.55, 0.2, 0.15, 1.7, 0.5)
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
    grid: SpatialGrid<usize>,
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
    fn new(w: f32, h: f32) -> Self {
        Self { segs: Vec::new(), grid: SpatialGrid::from_size(w.max(1.0), h.max(1.0), 8.0), out: Vec::new(), gates: Vec::new() }
    }

    fn nearest(&self, p: Vec2, r: f32) -> Option<Vec2> {
        let mut best: Option<(f32, Vec2)> = None;
        self.grid.query_radius(p, r, |si| {
            let (a, b) = self.segs[si];
            let q = onto(p, a, b);
            let d = q.dist(p);
            if d <= r && best.is_none_or(|(bd, _)| d < bd) { best = Some((d, q)); }
        });
        best.map(|(_, q)| q)
    }

    fn has_parallel(&self, m: &MapData, p: Vec2, dir: Vec2, r: f32, before: usize) -> bool {
        let mut hit = false;
        self.grid.query_radius(p, r, |si| {
            if hit || si >= before { return }
            let (x, y) = self.segs[si];
            if dist_seg(p, x, y) < r && parallel(dir, x, y) && !between(m, p, onto(p, x, y)) { hit = true; }
        });
        hit
    }

    fn lay(&mut self, mut points: Vec<Vec2>, f: &Fence) {
        points.dedup_by(|a, b| a.dist(*b) < 0.02);
        let simple = simplify_line(&points, 0.03);
        if simple.len() < 2 || line_length(&simple) < 0.5 { return }
        for s in simple.windows(2) {
            let si = self.segs.len();
            self.segs.push((s[0], s[1]));
            self.grid.insert_segment(s[0], s[1], 0.0, si);
        }
        self.out.push(Fence { points: simple, ..f.clone() });
    }
}

struct RingIndex<'a> {
    roads: SpatialGrid<usize>,
    alleys: SpatialGrid<usize>,
    pub_paths: SpatialGrid<usize>,
    priv_paths: SpatialGrid<(Vec2, Vec2)>,
    buildings: SpatialGrid<usize>,
    drives: Vec<(Vec2, Vec2, usize, Vec2)>,
    drive_grid: SpatialGrid<usize>,
    segs: &'a [Seg],
    seg_grid: SpatialGrid<usize>,
    firm: &'a [(Vec2, Vec2)],
    firm_grid: SpatialGrid<usize>,
}

impl<'a> RingIndex<'a> {
    fn new(m: &MapData, segs: &'a [Seg], firm: &'a [(Vec2, Vec2)]) -> Self {
        let (w, h) = (m.width.max(1.0), m.height.max(1.0));
        let mut roads = SpatialGrid::from_size(w, h, 8.0);
        for (i, r) in m.roads.iter().enumerate() {
            let pad = r.outer_half();
            for s in r.points.windows(2) { roads.insert_segment(s[0], s[1], pad, i); }
        }
        let mut alleys = SpatialGrid::from_size(w, h, 8.0);
        for (i, a) in m.alleys.iter().enumerate() {
            let pad = a.width * 0.5 + 0.1;
            for s in a.points.windows(2) { alleys.insert_segment(s[0], s[1], pad, i); }
        }
        let mut pub_paths = SpatialGrid::from_size(w, h, 8.0);
        let mut priv_paths = SpatialGrid::from_size(w, h, 8.0);
        for (i, p) in m.paths.iter().enumerate() {
            if p.foot_access == Some(FootAccess::Private) {
                for s in p.points.windows(2) { priv_paths.insert_segment(s[0], s[1], 0.8, (s[0], s[1])); }
            } else {
                let pad = p.width * 0.5 + 1.5;
                for s in p.points.windows(2) { pub_paths.insert_segment(s[0], s[1], pad, i); }
            }
        }
        let mut buildings = SpatialGrid::from_size(w, h, 8.0);
        for (i, b) in m.buildings.iter().enumerate() {
            let (lo, hi) = bbox(&b.footprint);
            buildings.insert_rect(lo - Vec2::new(0.25, 0.25), hi + Vec2::new(0.25, 0.25), i);
        }
        let mut drives = Vec::new();
        let mut drive_grid = SpatialGrid::from_size(w, h, 8.0);
        for (i, y) in m.yard_objects.iter().enumerate().filter(|(_, y)| y.kind == YardKind::Driveway) {
            let (lo, hi) = bbox(&y.outline);
            let ax = drive_axis(m, &y.outline);
            let di = drives.len();
            drives.push((lo, hi, i, ax));
            drive_grid.insert_rect(lo - Vec2::new(0.45, 0.45), hi + Vec2::new(0.45, 0.45), di);
        }
        let mut seg_grid = SpatialGrid::from_size(w, h, 8.0);
        for (i, g) in segs.iter().enumerate() {
            seg_grid.insert_segment(g.a, g.b, 0.0, i);
        }
        let mut firm_grid = SpatialGrid::from_size(w, h, 8.0);
        for (i, &(a, b)) in firm.iter().enumerate() {
            firm_grid.insert_segment(a, b, 0.0, i);
        }
        Self { roads, alleys, pub_paths, priv_paths, buildings, drives, drive_grid, segs, seg_grid, firm, firm_grid }
    }
}

pub fn enclose(m: &mut MapData, ev: &Evidence, sites: &[Site], firm: Vec<Fence>, loose: Vec<Fence>, o: &Options) {
    let h = habit(o);
    let mut segs: Vec<Seg> = Vec::new();
    for f in firm.iter().chain(&loose) { segs.extend(f.points.windows(2).map(|s| Seg { a: s[0], b: s[1], height: f.height, hedge: f.material == FenceMaterial::Hedge, wall: matches!(f.material, FenceMaterial::Stone | FenceMaterial::Brick) })); }
    for s in ev.sides.iter().flatten() {
        let Some(bar) = s.barrier else { continue };
        segs.extend(s.line.windows(2).map(|w| Seg { a: w[0], b: w[1], height: bar.height_m, hedge: bar.kind == area::BarrierKind::Hedge, wall: matches!(bar.kind, area::BarrierKind::Wall | area::BarrierKind::RetainingWall) }));
    }
    let mut layer = Layer::new(m.width, m.height);
    for f in &firm { layer.lay(f.points.clone(), f); }
    let firm_segs = layer.segs.clone();
    let ridx = RingIndex::new(m, &segs, &firm_segs);
    let rings: Vec<Vec<Spot>> = sim::par::map(sites, |s| ring(m, s, &ridx));
    let flank: Vec<f32> = sites.iter().map(|s| s.back + (s.front - s.back - 0.6) * if m.buildings[s.building].kind == BuildingKind::Terrace { 0.0 } else { h.flank }).collect();
    let back_seen = |i: usize| {
        let back: Vec<&Spot> = rings[i].iter().filter(|q| q.uv.1 <= flank[i] && !q.shut).collect();
        back.iter().filter(|q| q.seen.is_some() || q.laid).count() as f32 / back.len().max(1) as f32
    };
    let mut open = Vec::new();
    for (i, s) in sites.iter().enumerate() {
        let seen = back_seen(i);
        let lot = &m.lots[s.lot].outline;
        let (llo, lhi) = bbox(lot);
        let mut inner = 0.0f32;
        ridx.seg_grid.query_rect_dedup(llo, lhi, |si| {
            let g = &segs[si];
            let p = g.a.lerp(g.b, 0.5);
            let v = s.frame.uv(p).1;
            if v < s.back && v > s.back - 12.0 && point_in_polygon(p, lot) && dist_to_boundary(lot, p) > SEEN_M {
                inner += g.a.dist(g.b);
            }
        });
        let lane = rings[i].iter().filter(|q| q.uv.1 <= flank[i] && ridx.pub_paths.cells[ridx.pub_paths.bounds.slot(q.p)].iter().any(|&wi| dist_to_way(q.p, &m.paths[wi]) < m.paths[wi].width * 0.5 + 1.5)).count() as f32 * STEP > LANE_SIDE_M;
        let odds = if seen >= ENCLOSED || lane { 1.0 } else if ev.dense { h.back * h.silent * (0.5 + seen / ENCLOSED) } else { h.back };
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

fn ring(m: &MapData, s: &Site, ridx: &RingIndex<'_>) -> Vec<Spot> {
    let o = &clear_of_paths(m, s);
    let ccw: Vec<Vec2> = if signed_area(o) > 0.0 { o.clone() } else { o.iter().rev().copied().collect() };
    let mut out = Vec::new();
    let corridor = 1.4;
    for i in 0..ccw.len() {
        let (a, b) = (ccw[i], ccw[(i + 1) % ccw.len()]);
        let l = a.dist(b);
        if l < 0.05 { continue }
        let dir = (b - a) / l;
        let n = (l / STEP).ceil() as usize;
        for k in 0..n {
            let p = a.lerp(b, k as f32 / n as f32);
            let at_edge = p.x < 0.3 || p.y < 0.3 || p.x > m.width - 0.3 || p.y > m.height - 0.3;
            let way = ridx.roads.cells[ridx.roads.bounds.slot(p)].iter().any(|&wi| dist_to_way(p, &m.roads[wi]) <= m.roads[wi].outer_half() - 0.05)
                || ridx.alleys.cells[ridx.alleys.bounds.slot(p)].iter().any(|&wi| dist_to_way(p, &m.alleys[wi]) <= m.alleys[wi].width * 0.5 + 0.1)
                || ridx.pub_paths.cells[ridx.pub_paths.bounds.slot(p)].iter().any(|&wi| dist_to_way(p, &m.paths[wi]) <= m.paths[wi].width * 0.5 + 0.05);
            let wall = ridx.buildings.cells[ridx.buildings.bounds.slot(p)].iter().any(|&bi| point_in_polygon(p, &m.buildings[bi].footprint) || dist_to_boundary(&m.buildings[bi].footprint, p) < 0.25);
            let dcell = &ridx.drive_grid.cells[ridx.drive_grid.bounds.slot(p)];
            let gap = dcell.iter().any(|&di| {
                let (lo, hi, yi, _) = ridx.drives[di];
                p.x >= lo.x - 0.2 && p.x <= hi.x + 0.2 && p.y >= lo.y - 0.2 && p.y <= hi.y + 0.2
                    && (point_in_polygon(p, &m.yard_objects[yi].outline) || dist_to_boundary(&m.yard_objects[yi].outline, p) < 0.2)
            }) && !dcell.iter().any(|&di| {
                let (lo, hi, yi, ax) = ridx.drives[di];
                ax.dot(dir).abs() > 0.78
                    && p.x >= lo.x - 0.45 && p.x <= hi.x + 0.45 && p.y >= lo.y - 0.45 && p.y <= hi.y + 0.45
                    && dist_to_boundary(&m.yard_objects[yi].outline, p) < 0.45 && !point_in_polygon(p, &m.yard_objects[yi].outline)
            });
            let beside = ridx.priv_paths.cells[ridx.priv_paths.bounds.slot(p)].iter().any(|&(q0, q1)| dist_seg(p, q0, q1) < 0.8 && parallel(dir, q0, q1));
            let gap = gap || beside;
            let mut seen: Option<(f32, f32, bool, bool)> = None;
            ridx.seg_grid.query_radius(p, corridor, |si| {
                let g = &ridx.segs[si];
                let d = dist_seg(p, g.a, g.b);
                if d < corridor && parallel(dir, g.a, g.b) && seen.is_none_or(|s| d < s.0) {
                    seen = Some((d, g.height, g.hedge, g.wall));
                }
            });
            let mut laid = false;
            ridx.firm_grid.query_radius(p, corridor, |fi| {
                if laid { return }
                let (x, y) = ridx.firm[fi];
                if dist_seg(p, x, y) < corridor && parallel(dir, x, y) { laid = true; }
            });
            out.push(Spot { p, dir, corner: k == 0, uv: s.frame.uv(p), shut: at_edge || way || wall, gap, laid, seen: seen.map(|(_, h, he, w)| (h, he, w)) });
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
            let taken = q.gap || q.laid || layer.has_parallel(m, q.p, q.dir, corridor, before);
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
        let f = if style.material == FenceMaterial::Hedge { Fence::of(Vec::new(), 1.7, FenceMaterial::Wood) } else { style.clone() };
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
    let ahead: Vec<Vec<Spot>> = runs(ring, |q| q.uv.1 > flank && !q.shut);
    let spots: Vec<&Spot> = ahead.iter().flatten().collect();
    if spots.len() < 8 { return }
    let seen: Vec<(f32, bool, bool)> = spots.iter().filter_map(|q| q.seen).collect();
    let share = seen.len() as f32 / spots.len() as f32;
    let block = plots::nearest_road(m, s.frame.at).and_then(|(w, _)| w.name.clone()).map_or(0, |n| n.bytes().fold(11u32, |a, b| a.wrapping_mul(33).wrapping_add(b as u32)));
    let r = if roll(s.frame.at, 61) < 0.5 { (block % 997) as f32 / 997.0 } else { roll(s.frame.at, 67) };
    let style = if share >= FRONTED {
        let hedge = seen.iter().filter(|s| s.1).count() * 2 > seen.len();
        let wall = !hedge && seen.iter().filter(|s| s.2).count() * 2 > seen.len();
        let mut hs: Vec<f32> = seen.iter().map(|s| s.0).collect();
        hs.sort_by(f32::total_cmp);
        let high = hs[hs.len() / 2];
        if hedge {
            Fence::of(Vec::new(), high.clamp(0.7, 1.4), FenceMaterial::Hedge)
        } else if wall {
            Fence::of(Vec::new(), high.clamp(0.6, 1.9), FenceMaterial::Stone)
        } else {
            Fence::of(Vec::new(), high.clamp(0.8, 1.9), FenceMaterial::Wood)
        }
    } else if o.walled {
        Fence::of(Vec::new(), 1.8, FenceMaterial::Stone)
    } else if o.hedged && r < 0.5 && !(ev.dense && share < 0.08 && roll(s.frame.at, 71) < 0.7) {
        Fence::of(Vec::new(), 1.1, FenceMaterial::Hedge)
    } else {
        return;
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

    fn meet_grid(&mut self, layer: &Layer) -> bool {
        for (p, dir, hit) in self.marks.iter_mut().filter(|k| !k.2) {
            let mut found = false;
            layer.grid.query_radius(*p, SEEN_M + 0.4, |si| {
                if found { return }
                let (a, b) = layer.segs[si];
                if dist_seg(*p, a, b) < SEEN_M + 0.4 && parallel(*dir, a, b) { found = true; }
            });
            *hit = found;
        }
        let points = &self.fence.points;
        for (p, held) in [points[0], points[points.len() - 1]].into_iter().zip(&mut self.ends) {
            if !*held {
                let mut found = false;
                layer.grid.query_radius(p, ANCHOR_M, |si| {
                    if found { return }
                    let (a, b) = layer.segs[si];
                    if dist_seg(p, a, b) <= ANCHOR_M { found = true; }
                });
                *held = found;
            }
        }
        self.marks.iter().filter(|k| k.2).count() * 2 < self.marks.len()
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
        l.meet_grid(layer).then_some(l)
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

struct TieIndex {
    fences: SpatialGrid<(usize, Vec2, Vec2)>,
    buildings: SpatialGrid<usize>,
    pub_ways: SpatialGrid<(u8, usize)>,
    priv_paths: SpatialGrid<usize>,
    drawn_roads: SpatialGrid<usize>,
    drawn_alleys: SpatialGrid<usize>,
    carriage_areas: SpatialGrid<usize>,
    water_areas: SpatialGrid<usize>,
    hold_areas: SpatialGrid<usize>,
    lot_corners: SpatialGrid<Vec2>,
    drives: SpatialGrid<usize>,
    res_lots: SpatialGrid<usize>,
}

impl TieIndex {
    fn new(m: &MapData) -> Self {
        let (w, h) = (m.width.max(1.0), m.height.max(1.0));
        let mut fences = SpatialGrid::from_size(w, h, 8.0);
        for (i, f) in m.fences.iter().enumerate() {
            for s in f.points.windows(2) { fences.insert_segment(s[0], s[1], 0.0, (i, s[0], s[1])); }
        }
        let mut buildings = SpatialGrid::from_size(w, h, 8.0);
        for (i, b) in m.buildings.iter().enumerate() {
            let (lo, hi) = bbox(&b.footprint);
            buildings.insert_rect(lo - Vec2::new(HOLD_M, HOLD_M), hi + Vec2::new(HOLD_M, HOLD_M), i);
        }
        let mut pub_ways = SpatialGrid::from_size(w, h, 8.0);
        let mut priv_paths = SpatialGrid::from_size(w, h, 8.0);
        let mut drawn_roads = SpatialGrid::from_size(w, h, 8.0);
        let mut drawn_alleys = SpatialGrid::from_size(w, h, 8.0);
        for (i, r) in m.roads.iter().enumerate() {
            if r.foot_access != Some(FootAccess::Private) {
                let pad = r.outer_half() + 0.8;
                for s in r.points.windows(2) { pub_ways.insert_segment(s[0], s[1], pad, (0, i)); }
            }
            if r.drawn || r.walked() {
                let pad = r.outer_half().max(r.turn_start_m).max(r.turn_end_m) + 0.5;
                for s in r.points.windows(2) { drawn_roads.insert_segment(s[0], s[1], pad, i); }
            }
        }
        for (i, a) in m.alleys.iter().enumerate() {
            if a.foot_access != Some(FootAccess::Private) {
                let pad = a.outer_half() + 0.8;
                for s in a.points.windows(2) { pub_ways.insert_segment(s[0], s[1], pad, (1, i)); }
            }
            if a.drawn {
                let pad = a.outer_half().max(a.turn_start_m).max(a.turn_end_m) + 0.5;
                for s in a.points.windows(2) { drawn_alleys.insert_segment(s[0], s[1], pad, i); }
            }
        }
        for (i, p) in m.paths.iter().enumerate() {
            if p.foot_access == Some(FootAccess::Private) {
                let pad = p.width * 0.5 + 0.15;
                for s in p.points.windows(2) { priv_paths.insert_segment(s[0], s[1], pad, i); }
            } else {
                let pad = p.outer_half() + 0.8;
                for s in p.points.windows(2) { pub_ways.insert_segment(s[0], s[1], pad, (2, i)); }
            }
        }
        let mut carriage_areas = SpatialGrid::from_size(w, h, 8.0);
        let mut water_areas = SpatialGrid::from_size(w, h, 8.0);
        let mut hold_areas = SpatialGrid::from_size(w, h, 8.0);
        for (i, a) in m.areas.iter().enumerate() {
            let (lo, hi) = bbox(&a.polygon);
            if a.kind.carriage() && a.kind != sim::map::AreaKind::Cycleway {
                carriage_areas.insert_rect(lo, hi, i);
            }
            if a.kind == sim::map::AreaKind::Water {
                water_areas.insert_rect(lo, hi, i);
            }
            if a.kind.street() || a.kind == sim::map::AreaKind::Water {
                hold_areas.insert_rect(lo - Vec2::new(0.8, 0.8), hi + Vec2::new(0.8, 0.8), i);
            }
        }
        let mut lot_corners = SpatialGrid::from_size(w, h, 8.0);
        let mut res_lots = SpatialGrid::from_size(w, h, 8.0);
        for (i, l) in m.lots.iter().enumerate() {
            for &q in &l.outline { lot_corners.insert_point(q, q); }
            if l.residential {
                let (lo, hi) = bbox(&l.outline);
                res_lots.insert_rect(lo, hi, i);
            }
        }
        let mut drives = SpatialGrid::from_size(w, h, 8.0);
        for (i, y) in m.yard_objects.iter().enumerate().filter(|(_, y)| y.kind == YardKind::Driveway) {
            let (lo, hi) = bbox(&y.outline);
            drives.insert_rect(lo - Vec2::new(1.0, 1.0), hi + Vec2::new(1.0, 1.0), i);
        }
        Self { fences, buildings, pub_ways, priv_paths, drawn_roads, drawn_alleys, carriage_areas, water_areas, hold_areas, lot_corners, drives, res_lots }
    }

    fn way<'a>(&self, m: &'a MapData, kind: u8, i: usize) -> &'a sim::map::Way {
        match kind { 0 => &m.roads[i], 1 => &m.alleys[i], _ => &m.paths[i] }
    }

    fn on_carriage(&self, m: &MapData, c: Vec2) -> bool {
        self.drawn_roads.cells[self.drawn_roads.bounds.slot(c)].iter().any(|&i| m.roads[i].drawn && crate::streets::over(&m.roads[i], c, 0.0))
            || self.drawn_alleys.cells[self.drawn_alleys.bounds.slot(c)].iter().any(|&i| crate::streets::over(&m.alleys[i], c, 0.0))
            || self.carriage_areas.cells[self.carriage_areas.bounds.slot(c)].iter().any(|&i| m.areas[i].contains(c))
    }

    fn in_walk(&self, m: &MapData, c: Vec2) -> bool {
        self.drawn_roads.cells[self.drawn_roads.bounds.slot(c)].iter().any(|&i| crate::streets::in_walk(&m.roads[i], c))
    }

    fn in_water(&self, m: &MapData, c: Vec2) -> bool {
        self.water_areas.cells[self.water_areas.bounds.slot(c)].iter().any(|&i| m.areas[i].contains(c))
    }
}

struct Holds<'a> {
    m: &'a MapData,
    idx: &'a TieIndex,
    skip: usize,
    dropped: &'a [bool],
    observed_only: bool,
}

impl Holds<'_> {
    fn fence_near(&self, p: Vec2, r: f32) -> bool {
        let mut hit = false;
        self.idx.fences.query_radius(p, r, |(i, a, b)| {
            if hit || i == self.skip || self.dropped[i] { return }
            if self.observed_only && !matches!(self.m.fences[i].source, Source::Observed | Source::Lidar) { return }
            if dist_seg(p, a, b) < r { hit = true; }
        });
        hit
    }

    fn target(&self, p: Vec2) -> bool {
        let m = self.m;
        if p.x < 1.0 || p.y < 1.0 || p.x > m.width - 1.0 || p.y > m.height - 1.0 { return true }
        if self.fence_near(p, HOLD_M) { return true }
        if self.idx.buildings.cells[self.idx.buildings.bounds.slot(p)].iter().any(|&bi| point_in_polygon(p, &m.buildings[bi].footprint) || dist_to_boundary(&m.buildings[bi].footprint, p) < HOLD_M) { return true }
        if self.idx.pub_ways.cells[self.idx.pub_ways.bounds.slot(p)].iter().any(|&(k, i)| { let w = self.idx.way(m, k, i); dist_to_way(p, w) < w.outer_half() + 0.8 }) { return true }
        if self.idx.hold_areas.cells[self.idx.hold_areas.bounds.slot(p)].iter().any(|&ai| m.areas[ai].contains(p) || m.areas[ai].edge_distance(p) < 0.8) { return true }
        let mut corner = false;
        self.idx.lot_corners.query_radius(p, 0.9, |q| if !corner && q.dist(p) < 0.9 { corner = true; });
        corner
    }

    fn anchored(&self, p: Vec2) -> bool {
        self.target(p)
            || self.idx.drives.cells[self.idx.drives.bounds.slot(p)].iter().any(|&yi| point_in_polygon(p, &self.m.yard_objects[yi].outline) || dist_to_boundary(&self.m.yard_objects[yi].outline, p) < 1.0)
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
    let mut idx = TieIndex::new(m);
    let mut dropped = vec![false; m.fences.len()];
    for fi in 0..m.fences.len() {
        let measured = matches!(m.fences[fi].source, Source::Observed | Source::Lidar);
        let (kept, added_segs) = {
            let h = Holds { m, idx: &idx, skip: fi, dropped: &dropped, observed_only: measured };
            let mut f = m.fences[fi].clone();
            let mut added_segs: Vec<(Vec2, Vec2)> = Vec::new();
            let mut loose = 0;
            let on_drive = |c: Vec2| idx.drives.cells[idx.drives.bounds.slot(c)].iter().any(|&yi| point_in_polygon(c, &m.yard_objects[yi].outline) || dist_to_boundary(&m.yard_objects[yi].outline, c) < 0.2);
            let on_walk = |c: Vec2| !measured && idx.priv_paths.cells[idx.priv_paths.bounds.slot(c)].iter().any(|&pi| dist_to_way(c, &m.paths[pi]) < m.paths[pi].width * 0.5 + 0.15);
            let clear_ray = |p: Vec2, target: Vec2| {
                let d = p.dist(target);
                let n = (d / 0.25).ceil().max(1.0) as usize;
                (1..n).all(|k| {
                    let c = p.lerp(target, k as f32 / n as f32);
                    !idx.on_carriage(m, c) && !idx.in_walk(m, c)
                        && !idx.in_water(m, c)
                        && !idx.buildings.cells[idx.buildings.bounds.slot(c)].iter().any(|&bi| point_in_polygon(c, &m.buildings[bi].footprint))
                        && !on_drive(c) && !on_walk(c)
                        && !h.fence_near(c, 0.2)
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
                            if idx.on_carriage(m, c) || idx.in_walk(m, c) || idx.in_water(m, c) || on_drive(c) || on_walk(c) { return None }
                            if h.target(c) { return Some((t + if a == 0.0 { 1.0 } else { 0.0 }, c)) }
                            t += 0.2;
                        }
                        None
                    }).min_by(|a, b| a.0.total_cmp(&b.0)).or_else(|| {
                        let mut best: Option<(f32, Vec2)> = None;
                        let mut consider = |c: Vec2, lim: f32| {
                            let d = p.dist(c);
                            if d > 0.05 && d <= lim && best.is_none_or(|(bd, _)| d < bd) && clear_ray(p, c) {
                                best = Some((d, c));
                            }
                        };
                        idx.buildings.query_rect_dedup(p - Vec2::new(5.0, 5.0), p + Vec2::new(5.0, 5.0), |bi| {
                            consider(sim::map::nearest_on_boundary(&m.buildings[bi].footprint, p).0, 5.0);
                        });
                        idx.fences.query_radius(p, 5.0, |(i, a, b)| {
                            if i == fi || dropped[i] || (measured && !matches!(m.fences[i].source, Source::Observed | Source::Lidar)) { return }
                            consider(onto(p, a, b), 5.0);
                        });
                        idx.lot_corners.query_radius(p, 8.0, |c| consider(c, 8.0));
                        idx.pub_ways.query_rect_dedup(p - Vec2::new(8.0, 8.0), p + Vec2::new(8.0, 8.0), |(k, wi)| {
                            let w = idx.way(m, k, wi);
                            let back_off = w.outer_half() + 0.5;
                            for s in w.points.windows(2) {
                                let q = onto(p, s[0], s[1]);
                                let d = p.dist(q);
                                if d > back_off + 0.05 { consider(q.lerp(p, back_off / d), 8.0); }
                            }
                        });
                        best
                    });
                    match reach {
                        Some((_, c)) => {
                            added_segs.push((p, c));
                            f.points.push(c);
                        }
                        None => loose += 1,
                    }
                }
                if back { f.points.reverse(); }
            }
            let mid = f.points[f.points.len() / 2];
            let res = idx.res_lots.cells[idx.res_lots.bounds.slot(mid)].iter().any(|&li| point_in_polygon(mid, &m.lots[li].outline));
            let stray = f.source != Source::Observed && (f.material != FenceMaterial::Hedge && f.length() < 14.0 && (loose == 2 || loose == 1 && !res) || !res && loose > 0 && f.length() < 22.0);
            ((!stray).then_some(f), added_segs)
        };
        match kept {
            Some(f) => {
                m.fences[fi] = f;
                for (a, b) in added_segs { idx.fences.insert_segment(a, b, 0.0, (fi, a, b)); }
            }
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
