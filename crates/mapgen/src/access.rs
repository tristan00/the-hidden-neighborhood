use area::geom::{nearest_on_segment, seg_intersect, simplify_line};
use sim::map::{bbox, dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, AreaKind, FenceMaterial, FootAccess, MapData, Opening, OpeningKind, PassageKind, PropKind, Source, Vec2, YardKind, YardObject};
use crate::gamify::homes;
use sim::humans::WalkGrid;

const CELL: f32 = 0.5;

pub struct Access {
    w: usize,
    h: usize,
    labels: Vec<usize>,
    sizes: Vec<usize>,
    public: Vec<bool>,
    owners: Vec<usize>,
    grid: WalkGrid,
}

impl Access {
    fn cell(&self, p: Vec2) -> Option<usize> {
        let (x, y) = ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32);
        (x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h).then(|| y as usize * self.w + x as usize)
    }

    fn component(&self, p: Vec2) -> Option<usize> {
        self.cell(p).map(|i| self.labels[i]).filter(|i| *i < self.sizes.len())
    }

    pub fn node(&self, p: Vec2) -> Option<usize> {
        self.component(p).map(|c| if self.public[c] && self.owners[c] == 0 { usize::MAX } else { c })
    }

    pub fn owner(&self, p: Vec2) -> Option<usize> {
        self.component(p).map(|c| self.owners[c])
    }

    pub fn build(m: &MapData) -> Self {
        let mut grid = crate::gamify::grids::base_grid_raw(m);
        crate::gamify::grids::add_things_raw(&mut grid, &m.things);
        let (w, h) = (grid.w as usize, grid.h as usize);
        let domain = grid.domains.clone();
        let seed = grid.public.clone();
        let mut out = Self { w, h, labels: vec![usize::MAX; w * h], sizes: Vec::new(), public: Vec::new(), owners: Vec::new(), grid };
        let mut stack = Vec::new();
        for start in 0..w * h {
            if out.grid.is_blocked_cell((start as u32 % out.grid.w, start as u32 / out.grid.w)) || out.labels[start] != usize::MAX { continue; }
            let id = out.sizes.len();
            out.sizes.push(0);
            out.public.push(false);
            out.owners.push(domain[start]);
            out.labels[start] = id;
            stack.push(start);
            while let Some(i) = stack.pop() {
                out.sizes[id] += 1;
                out.public[id] |= seed[i];
                for (x, y) in [(i % w + 1, i / w), ((i % w).wrapping_sub(1), i / w), (i % w, i / w + 1), (i % w, (i / w).wrapping_sub(1)), (i % w + 1, i / w + 1), ((i % w).wrapping_sub(1), i / w + 1), (i % w + 1, (i / w).wrapping_sub(1)), ((i % w).wrapping_sub(1), (i / w).wrapping_sub(1))] {
                    if x >= w || y >= h { continue; }
                    let j = y * w + x;
                    if domain[j] != domain[i] || out.labels[j] != usize::MAX || !out.grid.can_step(((i % w) as u32, (i / w) as u32), (x as u32, y as u32)) { continue; }
                    out.labels[j] = id;
                    stack.push(j);
                }
            }
        }
        for i in 0..w * h {
            let id = out.labels[i];
            if id == usize::MAX || out.owners[id] == 0 { continue; }
            for (x, y) in [(i % w + 1, i / w), ((i % w).wrapping_sub(1), i / w), (i % w, i / w + 1), (i % w, (i / w).wrapping_sub(1)), (i % w + 1, i / w + 1), ((i % w).wrapping_sub(1), i / w + 1), (i % w + 1, (i / w).wrapping_sub(1)), ((i % w).wrapping_sub(1), (i / w).wrapping_sub(1))] {
                if x >= w || y >= h { continue; }
                let other = out.labels[y * w + x];
                if other != usize::MAX && out.owners[other] == 0 && out.public[other] && out.grid.can_step(((i % w) as u32, (i / w) as u32), (x as u32, y as u32)) { out.public[id] = true; }
            }
        }
        out
    }
}

fn cell_box(lo: Vec2, hi: Vec2, pad: f32, w: usize, h: usize) -> impl Iterator<Item = (usize, usize)> {
    let x0 = ((lo.x - pad).max(0.0) / CELL).floor() as usize;
    let y0 = ((lo.y - pad).max(0.0) / CELL).floor() as usize;
    let x1 = (((hi.x + pad) / CELL).ceil() as usize).min(w);
    let y1 = (((hi.y + pad) / CELL).ceil() as usize).min(h);
    (y0..y1).flat_map(move |y| (x0..x1).map(move |x| (x, y)))
}

pub struct DomainMask {
    pub domains: Vec<usize>,
    pub public: Vec<bool>,
    pub denied: Vec<bool>,
}

pub fn compute_domains(m: &MapData, w: usize, h: usize) -> DomainMask {
    let at = |x: usize, y: usize| Vec2::new((x as f32 + 0.5) * CELL, (y as f32 + 0.5) * CELL);
    let mut domain = vec![0; w * h];
    let mut seed = vec![false; w * h];
    let mut denied = vec![false; w * h];
    let mut owner = 0;
    let mut stamp = |polygon: &[Vec2], overwrite: bool| {
        owner += 1;
        let (lo, hi) = bbox(polygon);
        for (x, y) in cell_box(lo, hi, 0.0, w, h) {
            let i = y * w + x;
            if (overwrite || domain[i] == 0) && point_in_polygon(at(x, y), polygon) { domain[i] = owner; }
        }
    };
    let homes: Vec<(Vec2, Vec2, &Vec<Vec2>)> = m.lots.iter().filter(|l| l.residential).map(|l| { let (lo, hi) = bbox(&l.outline); (lo, hi, &l.outline) }).collect();
    for &(_, _, outline) in &homes { stamp(outline, true); }
    for yard in m.areas.iter().filter(|a| a.kind == AreaKind::Yard) { stamp(&yard.polygon, false); }
    for area in m.areas.iter().filter(|a| a.kind.street()) {
        let (lo, hi) = bbox(&area.polygon);
        for (x, y) in cell_box(lo, hi, 0.0, w, h) {
            if area.contains(at(x, y)) { domain[y * w + x] = 0; seed[y * w + x] = true; }
        }
    }
    for (street, way) in m.paths.iter().map(|w| (false, w)).chain(m.alleys.iter().chain(&m.roads).map(|w| (true, w))) {
        let public = matches!(way.foot_access, None | Some(FootAccess::Public | FootAccess::Permissive)) || street && way.foot_access != Some(FootAccess::No);
        owner += 1;
        let p0 = way.points[0];
        let owner = homes.iter().rposition(|&(lo, hi, o)| p0.x >= lo.x && p0.x <= hi.x && p0.y >= lo.y && p0.y <= hi.y && point_in_polygon(p0, o)).map_or(owner, |i| i + 1);
        let half = way.outer_half();
        let inner = way.width * 0.5;
        let left_r = inner + way.edge(true).reach();
        let right_r = inner + way.edge(false).reach();
        for k in 0..way.points.len().saturating_sub(1).max(1) {
            let (a, b) = (way.points[k], way.points[(k + 1).min(way.points.len() - 1)]);
            let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)));
            let seg_d = b - a;
            let seg_l = seg_d.len().max(1e-3);
            let seg_u = seg_d / seg_l;
            for (x, y) in cell_box(lo, hi, half, w, h) {
                let (i, p) = (y * w + x, at(x, y));
                let d = dist_seg(p, a, b);
                if d > half { continue; }
                if street && d > inner {
                    let rel = p - a;
                    let proj = rel.dot(seg_u);
                    let off = seg_u.cross(rel);
                    let on_seg = (-0.5..=seg_l + 0.5).contains(&proj) && off.abs() <= if off > 0.0 { left_r } else { right_r };
                    if !on_seg && !crate::streets::within(way, p) { continue; }
                }
                if public { domain[i] = 0; seed[i] = true; }
                else if !seed[i] {
                    if way.foot_access == Some(FootAccess::No) { denied[i] = true; }
                    if domain[i] != owner { domain[i] = 0; }
                }
            }
        }
    }
    for way in m.railways.iter().filter(|w| !w.is_bridge()) {
        let half = way.width.max(sim::map::RAIL_MIN_WIDTH) * 0.5 + 0.5;
        for seg in way.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let (lo, hi) = (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)));
            for (x, y) in cell_box(lo, hi, half, w, h) {
                if dist_seg(at(x, y), a, b) < half { denied[y * w + x] = true; }
            }
        }
    }
    DomainMask { domains: domain, public: seed, denied }
}

pub fn apply_domains(mask: &DomainMask, grid: &mut WalkGrid) {
    let w = grid.w as usize;
    for i in 0..mask.denied.len() {
        if mask.denied[i] && !mask.public[i] { grid.set_blocked(((i % w) as u32, (i / w) as u32), true); }
    }
    grid.domains.clone_from(&mask.domains);
    grid.public.clone_from(&mask.public);
}

pub fn assign_domains(m: &MapData, grid: &mut WalkGrid) {
    let mask = compute_domains(m, grid.w as usize, grid.h as usize);
    let w = grid.w as usize;
    for i in 0..mask.denied.len() {
        if mask.denied[i] && !mask.public[i] { grid.set_blocked(((i % w) as u32, (i / w) as u32), true); }
    }
    grid.domains = mask.domains;
    grid.public = mask.public;
}

const FENCE_COST: f32 = 8.0;
const STAIR_COST: f32 = 4.0;
const WINDOW: i32 = 160;
const DOOR_PASSES: usize = 3;
const EASEMENT_COST: f32 = 12.0;
const DOOR_WALK_M: f32 = 1.0;
const STAIR_WALK_M: f32 = 1.4;
const SAME_DOOR_M: f32 = 2.6;
const DOOR_DROP_M: f32 = crate::grading::PLINTH_M;
const STOOP_M: f32 = 0.20;
const STAIR_GRADE: f32 = 0.30;
const LANDING_M: f32 = 1.4;
const GRADE_M: f32 = 0.9;
const GRADE_FADE_M: f32 = 2.4;

pub fn movable(y: &YardObject) -> bool {
    y.source == Source::Generated && matches!(y.kind, YardKind::Shrub | YardKind::GardenBed | YardKind::RaisedBed | YardKind::Woodpile | YardKind::PlaySet | YardKind::Trampoline | YardKind::Car | YardKind::Greenhouse)
}

fn light(k: PropKind) -> bool {
    matches!(k, PropKind::Bin | PropKind::Compost | PropKind::Hedge | PropKind::Mailbox)
}

pub fn open_doors(m: &mut MapData) {
    open_loop(m, DOOR_PASSES, false);
}

pub fn open_remaining(m: &mut MapData) {
    open_loop(m, 2, true);
}

fn open_loop(m: &mut MapData, passes: usize, always_again: bool) {
    let mut cached_open: Option<(WalkGrid, Vec<bool>)> = None;
    for pass in 0..passes {
        if !open_shut_doors(m, always_again || pass > 0, &mut cached_open) { break }
    }
    add_door_pads(m);
}

fn add_door_pads(m: &mut MapData) {
    if !m.index_ready() { m.build_index(); }
    let mut pads = Vec::new();
    for b in &m.buildings {
        if !crate::plots::is_home(b) { continue }
        let Some(f) = crate::plots::Frame::of(m, b) else { continue };
        let led = [0.7, 1.2, 1.8, 2.4].iter().flat_map(|v| [-0.9, 0.0, 0.9].map(|u| f.p(u, *v))).any(|p| {
            let c = m.footing(p).cover;
            c.walkway() || c.carriageway() || matches!(c, sim::map::Cover::Drive | sim::map::Cover::Paved | sim::map::Cover::Patio)
        });
        if !led {
            let pad = f.rect(-0.55, 0.55, 0.05, 1.05);
            if pad.iter().all(|p| m.in_bounds(*p)) {
                pads.push(YardObject { colour: None, surface: None, kind: YardKind::Patio, outline: pad, height_m: YardKind::Patio.default_height_m(), source: Source::Generated });
            }
        }
    }
    if !pads.is_empty() {
        m.yard_objects.extend(pads);
        m.build_index();
    }
}

fn open_shut_doors(m: &mut MapData, again: bool, cached_open: &mut Option<(WalkGrid, Vec<bool>)>) -> bool {
    if !m.index_ready() { m.build_index(); }
    let (gw, gh) = ((m.width / CELL).ceil().max(1.0) as usize, (m.height / CELL).ceil().max(1.0) as usize);
    let domains = compute_domains(m, gw, gh);
    let full = crate::gamify::grids::base_grid_with(m, Some(&domains), false);
    let lived: Vec<usize> = (0..m.buildings.len()).filter(|&i| homes::is_home(&m.buildings[i])).collect();
    let map: &MapData = m;
    let shut_homes: Vec<(usize, Vec<Vec2>)> = sim::par::map(&lived, |&home| {
        let b = &map.buildings[home];
        let front = crate::plots::Frame::of(map, b)?.p(0.0, 0.7);
        let mut doors: Vec<Vec2> = homes::entries(map, home as u32).into_iter().filter(|d| d.2 != PassageKind::GarageDoorGap).map(|d| d.0).collect();
        let mut push_door = |p: Vec2| {
            if map.in_bounds(p) && !map.buildings.iter().enumerate().any(|(j, ob)| j != home && point_in_polygon(p, &ob.footprint)) && !doors.iter().any(|x| x.dist(p) < 0.8) {
                doors.push(p);
            }
        };
        if let Some(d) = sim::map::door_of(b, &map.roads) {
            push_door(d.at + d.out * 0.55);
        }
        let sgn = if sim::map::signed_area(&b.footprint) > 0.0 { 1.0 } else { -1.0 };
        for &(e, t) in &b.secondary_entrances {
            let n = b.footprint.len();
            if (e as usize) < n {
                let (p0, q0) = (b.footprint[e as usize], b.footprint[(e as usize + 1) % n]);
                let out_n = -((q0 - p0) / p0.dist(q0).max(1e-3)).perp() * sgn;
                push_door(p0.lerp(q0, t) + out_n * 0.55);
            }
        }
        doors.sort_by(|a, b| a.dist(front).total_cmp(&b.dist(front)));
        if doors.iter().any(|d| homes::street_from(&full, *d).is_some() && b.base_m - full.height_at(*d) <= STOOP_M) { return None }
        Some((home, doors))
    }).into_iter().flatten().collect();
    let routes: Vec<(usize, Option<(u32, f32)>, (Vec<Vec2>, bool, bool))> = if shut_homes.is_empty() {
        Vec::new()
    } else {
        let (open, drives) = match cached_open {
            Some((open, drives)) => {
                open.domains.clone_from(&domains.domains);
                open.public.clone_from(&domains.public);
                (open as &WalkGrid, drives as &[bool])
            }
            None => {
                let mut bare = m.clone();
                bare.replace_fences(Vec::new());
                bare.clear_walls();
                bare.retain_yard_objects(|_, y| !movable(y) && y.kind != YardKind::Car && !(y.source == Source::Generated && matches!(y.kind, YardKind::Porch | YardKind::Steps)));
                bare.retain_props(|_, p| !light(p.kind));
                bare.build_index();
                let mut open = crate::gamify::grids::base_grid_with(&bare, Some(&domains), false);
                for y in bare.yard_objects.iter().filter(|y| y.kind == YardKind::Deck && y.height_m > sim::humans::grid::MAX_WALK_RISER_M) {
                    let (lo, hi) = bbox(&y.outline);
                    for (cx, cy) in cell_box(lo, hi, 0.0, open.w as usize, open.h as usize) {
                        if point_in_polygon(open.centre((cx as u32, cy as u32)), &y.outline) { open.set_blocked((cx as u32, cy as u32), true); }
                    }
                }
                let mut drives = vec![false; (open.w * open.h) as usize];
                for y in m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway) {
                    let (lo, hi) = bbox(&y.outline);
                    for (cx, cy) in cell_box(lo, hi, 0.0, open.w as usize, open.h as usize) {
                        if point_in_polygon(open.centre((cx as u32, cy as u32)), &y.outline) { drives[cy * open.w as usize + cx] = true; }
                    }
                }
                *cached_open = Some((open, drives));
                let (open, drives) = cached_open.as_ref().unwrap();
                (open, drives.as_slice())
            }
        };
        sim::par::map(&shut_homes, |(home, doors)| {
            let home = *home;
            let b = &map.buildings[home];
            let sgn = if sim::map::signed_area(&b.footprint) > 0.0 { 1.0 } else { -1.0 };
            let relocate = || {
                let n = b.footprint.len();
                let mut cands: Vec<(f32, u32, f32, Vec2, Vec2)> = (0..n).flat_map(|i| {
                    let (p0, q0) = (b.footprint[i], b.footprint[(i + 1) % n]);
                    let l = p0.dist(q0);
                    let out_n = -((q0 - p0) / l.max(1e-3)).perp() * sgn;
                    let ts: &[f32] = if l >= 2.0 { &[0.5, 0.25, 0.75] } else { &[0.5] };
                    ts.iter().filter_map(move |&t| {
                        if l < 1.0 { return None }
                        let p = p0.lerp(q0, t) + out_n * 0.55;
                        let q = p + out_n * 0.6;
                        if !map.in_bounds(p) || !map.in_bounds(q) || map.buildings.iter().enumerate().any(|(j, ob)| j != home && point_in_polygon(p, &ob.footprint)) { return None }
                        let rd = map.roads.iter().map(|w| dist_to_way(p, w)).fold(f32::MAX, f32::min);
                        Some((rd, i as u32, t, p, q))
                    }).collect::<Vec<_>>()
                }).collect();
                cands.sort_by(|a, b| a.0.total_cmp(&b.0));
                cands.iter().find(|(_, _, _, p, q)| homes::street_from(&full, *p).is_some() && b.base_m - full.height_at(*p) <= STOOP_M && b.base_m - full.height_at(*q) <= STOOP_M)
                    .map(|&(_, e, t, p, q)| (Some((e, t)), (vec![p, q], false, false)))
                    .or_else(|| cands.into_iter().filter_map(|(rd, e, t, p, _)| {
                        let r = route(open, &full, drives, p)?;
                        let drop = r.0.iter().take(3).any(|q| b.base_m - map.terrain_height(*q) > STOOP_M);
                        Some(((r.1 || drop, r.2, rd), (Some((e, t)), r)))
                    }).min_by(|a, b| a.0.0.cmp(&b.0.0).then(a.0.1.cmp(&b.0.1)).then(a.0.2.total_cmp(&b.0.2))).map(|x| x.1))
            };
            let (reloc, found) = if again {
                relocate().or_else(|| doors.iter().find_map(|d| route(open, &full, drives, *d)).map(|r| (None, r)))?
            } else {
                match doors.iter().find_map(|d| route(open, &full, drives, *d)) {
                    Some(r) => (None, r),
                    None => relocate()?,
                }
            };
            let (line, climbs, strays) = found;
            let climbs = climbs || line.iter().take(3).any(|p| b.base_m - map.terrain_height(*p) > STOOP_M) || line.windows(2).any(|w| !open.height_clear(w[0], w[1]));
            Some((home, reloc, (line, climbs, strays)))
        }).into_iter().flatten().collect()
    };
    let shut = !routes.is_empty();
    let before_hash = (again && shut).then(|| m.content_hash());
    let mut dirty_bare = false;
    for (home, reloc, (line, climbs, strays)) in routes {
        if let Some((e, t)) = reloc {
            m.buildings[home].entrance = Some(e);
            m.buildings[home].entrance_t = Some(t);
            dirty_bare = true;
        }
        let walk = if climbs || strays { simplify_line(&line, 0.25) } else { straight(&full, &line) };
        crate::boundaries::give_way(m, &walk);
        let openings_before = m.openings.len();
        for s in walk.windows(2) { clear_way(m, s[0], s[1]); }
        let cut_gate = m.openings.len() > openings_before;
        let walls_before = m.walls.clone();
        crate::grading::breach(m, &line);
        if m.walls != walls_before { dirty_bare = true; }
        if climbs {
            dirty_bare = true;
            m.retain_yard_objects(|_, y| y.source != Source::Generated || !matches!(y.kind, YardKind::Porch | YardKind::Steps) || !point_in_polygon(line[0], &y.outline) && dist_to_boundary(&y.outline, line[0]) > SAME_DOOR_M);
            grade(m, &line, m.buildings[home].base_m - DOOR_DROP_M);
        }
        let walked = m.paths.iter().any(|w| dist_to_way(line[0], w) < w.width * 0.5 + 1.2) || m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && dist_to_boundary(&y.outline, line[0]) < 1.5);
        if !climbs && !strays && walked && !cut_gate { continue }
        let walk: Vec<Vec2> = walk.into_iter().map(|p| Vec2::new(p.x.clamp(0.0, m.width), p.y.clamp(0.0, m.height))).collect();
        let mut w = sim::map::Way::new(walk, if climbs || strays { STAIR_WALK_M } else { DOOR_WALK_M });
        (w.edges, w.unlit, w.foot_access) = (Default::default(), true, Some(FootAccess::Private));
        w.surface = Some(sim::map::StreetSurface::PavingStones);
        if w.points.len() < 2 || w.points[0].dist(w.points[w.points.len() - 1]) < 0.05 { continue }
        let from = w.points[0];
        let lot = m.lots.iter().find(|l| l.residential && point_in_polygon(from, &l.outline)).map(|l| l.outline.clone());
        m.paths.retain(|o| o.foot_access != Some(FootAccess::Private) || !o.points.iter().take(2).any(|p| { let d = p.dist(from); d < 1.2 || d < SAME_DOOR_M && lot.as_ref().is_some_and(|l| point_in_polygon(*p, l)) }));
        m.paths.push(w);
        dirty_bare = true;
    }
    if dirty_bare { *cached_open = None; }
    let changed = before_hash.map_or(shut, |h| m.content_hash() != h);
    if shut { m.build_index(); }
    changed
}

fn route(open: &WalkGrid, full: &WalkGrid, drives: &[bool], door: Vec2) -> Option<(Vec<Vec2>, bool, bool)> {
    let start = open.cell_of(open.nearest_walkable(door, 1.0)?)?;
    let own = open.domain_at(open.centre(start));
    let slot = |c: (u32, u32)| {
        let (x, y) = (c.0 as i32 - start.0 as i32 + WINDOW, c.1 as i32 - start.1 as i32 + WINDOW);
        (x >= 0 && y >= 0 && x < 2 * WINDOW && y < 2 * WINDOW).then_some((y * 2 * WINDOW + x) as usize)
    };
    let mut best: Vec<(f32, (u32, u32), bool)> = vec![(f32::MAX, start, false); (4 * WINDOW * WINDOW) as usize];
    let mut done = vec![false; best.len()];
    let mut heap = std::collections::BinaryHeap::new();
    best[slot(start)?].0 = 0.0;
    heap.push((std::cmp::Reverse(0u64), start));
    let edge = |c: (u32, u32)| c.0 == 0 || c.1 == 0 || c.0 + 1 == open.w || c.1 + 1 == open.h;
    let mut fallback = None;
    let goal = loop {
        let Some((_, c)) = heap.pop() else { break fallback? };
        let k = slot(c)?;
        if std::mem::replace(&mut done[k], true) { continue }
        if full.public[(c.1 * full.w + c.0) as usize] { break c }
        if fallback.is_none() && edge(c) { fallback = Some(c); }
        let here = best[k].0;
        for (dx, dy) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let (nx, ny) = (c.0 as i32 + dx, c.1 as i32 + dy);
            if nx < 0 || ny < 0 || nx >= open.w as i32 || ny >= open.h as i32 { continue }
            let n = (nx as u32, ny as u32);
            let Some(j) = slot(n) else { continue };
            if done[j] { continue }
            let domain = open.domain_at(open.centre(n));
            let foreign = domain != 0 && domain != own;
            if open.is_blocked_cell(n) || dx != 0 && dy != 0 && (open.is_blocked_cell((c.0, n.1)) || open.is_blocked_cell((n.0, c.1))) { continue }
            let climbs = !open.level_step(c, n);
            let rise = if climbs { (open.height_at(open.centre(n)) - open.height_at(open.centre(c))).abs() } else { 0.0 };
            let cost = here + if dx != 0 && dy != 0 { 1.414 } else { 1.0 } + if full.is_blocked_cell(n) { FENCE_COST } else { 0.0 } + if climbs { STAIR_COST * (1.0 + rise) * if drives[(n.1 * open.w + n.0) as usize] { 4.0 } else { 1.0 } } else { 0.0 } + if foreign { EASEMENT_COST } else { 0.0 };
            if cost < best[j].0 {
                best[j] = (cost, c, climbs);
                heap.push((std::cmp::Reverse((cost * 1000.0) as u64), n));
            }
        }
    };
    let (mut line, mut c, mut climbs, mut strays) = (vec![open.centre(goal)], goal, false, false);
    while c != start {
        let b = best[slot(c)?];
        climbs |= b.2;
        strays |= ![0, own].contains(&open.domain_at(open.centre(c)));
        c = b.1;
        line.push(open.centre(c));
    }
    line.reverse();
    if open.cell_of(door).is_some() && line[0].dist(door) > 0.1 { line.insert(0, door); }
    Some((line, climbs, strays))
}

fn grade(m: &mut MapData, line: &[Vec2], door: f32) {
    let Some(mut t) = m.terrain.take() else { return };
    let mut at = vec![0.0];
    for s in line.windows(2) { at.push(at[at.len() - 1] + s[0].dist(s[1])); }
    let landing = LANDING_M.min(at[at.len() - 1] * 0.25);
    for d in &mut at { *d = (*d - landing).max(0.0); }
    let total = at[at.len() - 1].max(0.5);
    let mut z: Vec<f32> = line.iter().map(|&p| t.sample(p).unwrap_or(0.0)).collect();
    let end = z[z.len() - 1];
    z[0] = door;
    let k = STAIR_GRADE.max((door - end).abs() / total);
    let level: Vec<f32> = (0..z.len()).map(|i| {
        let (mut lo, mut hi) = (f32::MIN, f32::MAX);
        for j in 0..z.len() { let d = k * (at[i] - at[j]).abs(); lo = lo.max(z[j] - d); hi = hi.min(z[j] + d); }
        let d = (k * at[i], k * (total - at[i]));
        ((lo + hi) * 0.5).clamp(door - d.0, door + d.0).clamp(end - d.1, end + d.1)
    }).collect();
    let (lo, hi) = bbox(line);
    let reach = GRADE_M + GRADE_FADE_M;
    let cell = |v: f32, o: f32, n: u32| (((v - o) / t.spacing_m).max(0.0) as u32).min(n - 1);
    let (xs, ys) = (cell(lo.x - reach, t.origin.x, t.width)..=cell(hi.x + reach, t.origin.x, t.width), cell(lo.y - reach, t.origin.y, t.height)..=cell(hi.y + reach, t.origin.y, t.height));
    let (spacing, origin, reference, width) = (t.spacing_m, t.origin, t.reference_m, t.width);
    for (x, y) in ys.flat_map(|y| xs.clone().map(move |x| (x, y))) {
        let p = Vec2::new(origin.x + x as f32 * spacing, origin.y + y as f32 * spacing);
        let (d, i) = line.iter().enumerate().map(|(i, q)| (q.dist(p), i)).fold((f32::MAX, 0), |a, b| if b.0 < a.0 { b } else { a });
        if d > reach || m.roads.iter().chain(&m.alleys).any(|w| dist_to_way(p, w) <= w.width * 0.5 + 0.35) || m.areas.iter().any(|a| a.kind.carriage() && a.contains(p)) { continue }
        let roof = m.buildings.iter().find(|b| point_in_polygon(p, &b.footprint)).map_or(f32::MAX, |b| b.base_m - DOOR_DROP_M);
        let share = 1.0 - ((d - GRADE_M) / GRADE_FADE_M).clamp(0.0, 1.0);
        let z = &mut t.elevations_m[(y * width + x) as usize];
        *z = z.map(|z| z + (reference + level[i].min(roof) - z) * share);
    }
    m.terrain = Some(t);
}

fn straight(grid: &WalkGrid, line: &[Vec2]) -> Vec<Vec2> {
    let clear = |a: Vec2, b: Vec2| {
        let n = (a.dist(b) / 0.2).ceil().max(1.0) as usize;
        (0..=n).all(|k| { let p = a.lerp(b, k as f32 / n as f32); line.iter().any(|q| q.dist(p) < 0.6) || grid.walkable(p) })
    };
    let mut out = vec![line[0]];
    let mut k = 0;
    while k + 1 < line.len() {
        let mut j = line.len() - 1;
        while j > k + 1 && !clear(line[k], line[j]) { j -= 1 }
        out.push(line[j]);
        k = j;
    }
    out
}

fn clear_way(m: &mut MapData, a: Vec2, b: Vec2) {
    let n = (a.dist(b) / 0.4).ceil().max(1.0) as usize;
    let spots: Vec<Vec2> = (0..=n).map(|k| a.lerp(b, k as f32 / n as f32)).collect();
    let close = |o: &[Vec2]| spots.iter().any(|p| point_in_polygon(*p, o) || dist_to_boundary(o, *p) < 0.45);
    m.retain_yard_objects(|_, y| (!movable(y) && y.kind != YardKind::Car) || !close(&y.outline));
    if m.props.iter().any(|p| light(p.kind) && dist_seg(p.pos, a, b) < 1.1) {
        m.retain_props(|_, p| !light(p.kind) || dist_seg(p.pos, a, b) >= if p.kind == PropKind::Hedge { 1.1 } else { 0.7 });
    }
    for fi in 0..m.fences.len() {
        let mut s = 0.0;
        let points = m.fences[fi].points.clone();
        for w in points.windows(2) {
            let l = w[0].dist(w[1]);
            if let Some((_, hit)) = seg_intersect(a, b, w[0], w[1]) {
                open_gate(m, fi, s + hit * l);
            } else if l > 1e-4 {
                for &p in &spots {
                    if dist_seg(p, w[0], w[1]) < 0.55 {
                        open_gate(m, fi, s + nearest_on_segment(p, w[0], w[1]).dist(w[0]));
                    }
                }
            }
            s += l;
        }
    }
}

pub fn absorb_openings(m: &mut MapData, fi: usize, s0: f32, s1: f32) -> (f32, f32) {
    let high = m.fences[fi].height;
    let touches = |o: &Opening| o.fence as usize == fi && o.s1 >= s0 && o.s0 <= s1;
    let (lo, hi) = m.openings.iter().filter(|o| touches(o) && o.human_passable(high)).fold((s0, s1), |(a, b), o| (a.min(o.s0), b.max(o.s1)));
    m.openings.retain(|o| !touches(o));
    (lo, hi)
}

pub fn open_gate(m: &mut MapData, fi: usize, at: f32) {
    let (total, high, hedge) = (m.fences[fi].length(), m.fences[fi].height, m.fences[fi].material == FenceMaterial::Hedge);
    let half = (DOOR_WALK_M * 0.5 + 0.15).min(total * 0.5);
    let at = at.clamp(half, total - half);
    let (s0, s1) = (at - half, at + half);
    if m.openings.iter().any(|o| o.fence as usize == fi && o.human_passable(high) && o.s0 <= at + 0.1 && o.s1 >= at - 0.1) { return }
    let (s0, s1) = absorb_openings(m, fi, s0, s1);
    m.openings.push(Opening { source: Source::Generated, fence: fi as u32, s0, s1, bottom_cm: 0.0, top_cm: high * 100.0, kind: if hedge { OpeningKind::Gap } else { OpeningKind::Gate } });
}

pub fn connect_yards(m: &mut MapData) -> usize {
    let access = Access::build(m);
    let mut candidates = Vec::new();
    for (fi, fence) in m.fences.iter().enumerate() {
        if m.openings.iter().any(|o| o.fence as usize == fi && o.source != Source::Generated && !o.human_passable(fence.height)) { continue; }
        let mut along = 0.0;
        for segment in fence.points.windows(2) {
            let len = segment[0].dist(segment[1]);
            let normal = ((segment[1] - segment[0]) / len.max(0.01)).perp();
            for k in 2..(len / CELL).floor() as usize {
                let d = k as f32 * CELL;
                if len - d < 0.75 { continue; }
                let p = segment[0].lerp(segment[1], d / len);
                let sides = [p + normal * 0.75, p - normal * 0.75];
                let (Some(a), Some(b)) = (access.component(sides[0]), access.component(sides[1])) else { continue; };
                if a == b || access.public[a] && access.public[b] { continue; }
                let same_yard = access.owners[a] == access.owners[b] && access.owners[a] != 0;
                let public_side = access.owners[a] == 0 && access.public[a] || access.owners[b] == 0 && access.public[b];
                if !same_yard && !public_side || !access.grid.height_clear(sides[0], sides[1]) { continue; }
                if [a, b].iter().any(|i| !access.public[*i] && access.sizes[*i] as f32 * CELL * CELL < 9.0) { continue; }
                if !sides.iter().any(|p| m.areas.iter().any(|a| a.kind == AreaKind::Yard && point_in_polygon(*p, &a.polygon))) { continue; }
                if m.openings.iter().any(|o| o.fence as usize == fi && o.s0 < along + d + 0.75 && o.s1 > along + d - 0.75 && o.source != Source::Generated) { continue; }
                let existing = m.openings.iter().any(|o| o.fence as usize == fi && o.s0 < along + d + 0.6 && o.s1 > along + d - 0.6);
                candidates.push(((fence.source != Source::Generated, !same_yard, !existing, fi, k), a, b, fi, along + d, p));
            }
            along += len;
        }
    }
    candidates.sort_by_key(|v| v.0);
    let mut connected = access.public.clone();
    let mut added = 0;
    while let Some((_, a, b, fi, s, p)) = candidates.iter().copied().find(|(_, a, b, ..)| connected[*a] != connected[*b]) {
        let fence = &m.fences[fi];
        if let Some(o) = m.openings.iter_mut().find(|o| o.fence as usize == fi && o.s0 < s + 0.6 && o.s1 > s - 0.6) {
            o.s0 = o.s0.min(s - 0.6); o.s1 = o.s1.max(s + 0.6); o.bottom_cm = 0.0; o.top_cm = fence.height * 100.0;
            o.kind = if fence.material == FenceMaterial::Hedge { OpeningKind::Gap } else { OpeningKind::Gate };
        } else { m.openings.push(Opening { source: Source::Generated, fence: fi as u32, s0: s - 0.6, s1: s + 0.6, bottom_cm: 0.0, top_cm: fence.height * 100.0, kind: if fence.material == FenceMaterial::Hedge { OpeningKind::Gap } else { OpeningKind::Gate } }); }
        m.retain_props(|_, q| !(q.kind == sim::map::PropKind::Hedge && q.pos.dist(p) < 1.0));
        connected[a] = true; connected[b] = true;
        added += 1;
    }
    added
}
