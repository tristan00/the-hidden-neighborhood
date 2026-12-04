
use sim::humans::grid::MAX_WALK_RISER_M;
use sim::humans::{Thing, WalkGrid, CELL_M};
use sim::map::{bbox, Area, AreaKind, BarrierForm, Form, MapData, Owner, Solid, Vec2, YardKind};

const BODY_M: f32 = 0.2;
const HEAD_M: f32 = 1.75;

thread_local! {
    static SURFACES: std::cell::RefCell<Option<(u64, std::sync::Arc<MapData>, Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}

fn fill_box(g: &mut WalkGrid, lo: Vec2, hi: Vec2, mut f: impl FnMut(&mut WalkGrid, (u32, u32), Vec2)) {
    let cell = |v: f32, n: u32| ((v / CELL_M).floor().max(0.0) as u32).min(n.saturating_sub(1));
    let ceil = |v: f32, n: u32| ((v / CELL_M).ceil().max(0.0) as u32).min(n.saturating_sub(1));
    for y in cell(lo.y, g.h)..=ceil(hi.y, g.h) {
        for x in cell(lo.x, g.w)..=ceil(hi.x, g.w) {
            let p = g.centre((x, y));
            f(g, (x, y), p);
        }
    }
}

fn mark(g: &mut WalkGrid, c: (u32, u32), block: bool, cover: f32) {
    if block { g.set_blocked(c, true); }
    if cover > 0.0 { g.raise_cover(c, cover); }
}

fn fill_poly(g: &mut WalkGrid, poly: &[Vec2], grow: f32, block: bool, cover: f32) {
    let (lo, hi) = bbox(poly);
    let pad = Vec2::new(grow, grow);
    fill_box(g, lo - pad, hi + pad, |g, cell, p| {
        if sim::map::point_in_polygon(p, poly) || grow > 0.0 && sim::map::dist_to_boundary(poly, p) <= grow {
            mark(g, cell, block, cover);
        }
    });
}

fn fill_area(g: &mut WalkGrid, a: &Area, block: bool, cover: f32) {
    let (lo, hi) = bbox(&a.polygon);
    fill_box(g, lo, hi, |g, cell, p| {
        if a.contains(p) { mark(g, cell, block, cover); }
    });
}

fn fill_disc(g: &mut WalkGrid, c: Vec2, r: f32, block: bool, cover: f32) {
    let pad = Vec2::new(r + CELL_M, r + CELL_M);
    fill_box(g, c - pad, c + pad, |g, cell, p| {
        if p.dist(c) <= r + CELL_M * 0.5 { mark(g, cell, block, cover); }
    });
}

fn gateways(g: &WalkGrid, map: &MapData) -> std::collections::HashSet<(u32, u32)> {
    let mut out = std::collections::HashSet::new();
    for o in map.openings.iter().filter(|o| o.human_passable(map.fences[o.fence as usize].height)) {
        let mut s = 0.0;
        for w in map.fences[o.fence as usize].points.windows(2) {
            let len = w[0].dist(w[1]).max(1e-3);
            let u = (w[1] - w[0]) / len;
            let (from, to) = ((o.s0 - s).max(0.0), (o.s1 - s).min(len));
            for i in 0..=((to - from) / 0.1).max(-1.0) as i32 {
                let base = w[0] + u * (from + i as f32 * 0.1);
                out.extend((-6..=6).filter_map(|k| g.cell_of(base + u.perp() * (k as f32 * 0.1))));
            }
            s += len;
        }
    }
    for p in map.props.iter().filter(|p| matches!(p.kind.fixture(), Some(area::FixtureKind::Gate | area::FixtureKind::LiftGate | area::FixtureKind::CycleBarrier))) {
        let Some(cc) = g.cell_of(p.pos) else { continue };
        for dy in -4i64..=4 {
            for dx in -4i64..=4 {
                let (x, y) = (cc.0 as i64 + dx, cc.1 as i64 + dy);
                if x >= 0 && y >= 0 && (x as u32) < g.w && (y as u32) < g.h {
                    out.insert((x as u32, y as u32));
                }
            }
        }
    }
    out
}

fn solid_cells(g: &WalkGrid, gates: &std::collections::HashSet<(u32, u32)>, map: &MapData, full: &MapData, s: &Solid) -> Vec<((u32, u32), f32)> {
    let mut cells = Vec::new();
    let (lo, hi) = s.form.bounds();
    let cell = |v: f32, n: u32| ((v / CELL_M).floor().max(0.0) as u32).min(n.saturating_sub(1));
    let spine = match &s.form { Form::Rect { c, u, half } => Some((*c, *u, half.x)), _ => None };
    let wide = match &s.form { Form::Rect { half, .. } => half.x.min(half.y), Form::Disc { r, .. } => *r, Form::Poly(_) => f32::MAX };
    let gate_prop = matches!(s.owner, Owner::Prop(pi) if matches!(full.props[pi as usize].kind.fixture(), Some(area::FixtureKind::Gate | area::FixtureKind::LiftGate | area::FixtureKind::CycleBarrier)));
    let slat = matches!(s.owner, Owner::Fence(fi) if full.fences[fi as usize].resolved_form() == BarrierForm::Slat);
    for y in cell(lo.y - BODY_M, g.h)..=cell(hi.y + BODY_M, g.h) {
        for x in cell(lo.x - BODY_M, g.w)..=cell(hi.x + BODY_M, g.w) {
            let p = g.centre((x, y));
            let near = s.form.gap(p, p).d < BODY_M || spine.is_some_and(|(c, u, half)| {
                let q = c + u * (p - c).dot(u).clamp(-half, half);
                half > CELL_M && (q.x - p.x).abs() <= CELL_M * 0.5 && (q.y - p.y).abs() <= CELL_M * 0.5
            });
            if !near || (matches!(s.owner, Owner::Fence(_)) || gate_prop) && gates.contains(&(x, y)) { continue; }
            let (floor, (lo, hi)) = (g.height_at(p), s.span(map, p));
            if hi - floor < MAX_WALK_RISER_M + 0.08 || lo - floor > HEAD_M { continue; }
            let covers = (lo - floor < 0.3 || slat && lo - floor < 0.45) && (wide > 0.2 || slat || matches!(s.owner, Owner::Fence(_)) && s.pass_cm == 0.0 && s.stand_cm > 0.0);
            cells.push(((x, y), if covers { hi - floor } else { 0.0 }));
        }
    }
    cells
}

pub fn base_grid(map: &MapData) -> WalkGrid {
    let mut g = WalkGrid::open(map.width, map.height);
    for b in &map.buildings {
        let (lo, hi) = bbox(&b.footprint);
        let pad = Vec2::new(0.2, 0.2);
        let cover = b.height.max(2.5);
        fill_box(&mut g, lo - pad, hi + pad, |g, cell, p| {
            let in_hole = b.holes.iter().any(|h| sim::map::point_in_polygon(p, h) && sim::map::dist_to_boundary(h, p) > 0.2);
            if !in_hole && (sim::map::point_in_polygon(p, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, p) <= 0.2) {
                mark(g, cell, true, cover);
            }
        });
    }
    for a in &map.areas {
        match a.kind {
            AreaKind::Water => fill_area(&mut g, a, true, 0.0),
            AreaKind::Wetland => fill_area(&mut g, a, false, 0.85),
            AreaKind::Wood | AreaKind::Shrubs => fill_area(&mut g, a, false, a.height_m.unwrap_or(1.2).min(1.8)),
            AreaKind::Planting => fill_area(&mut g, a, false, 0.5),
            _ => {}
        }
    }
    for path in map.paths.iter().chain(&map.roads).chain(&map.alleys).filter(|p| p.is_bridge()) {
        let (lo, hi) = bbox(&path.points);
        let half = (path.width * 0.5 - 0.15).max(0.15);
        let pad = Vec2::new(half, half);
        fill_box(&mut g, lo - pad, hi + pad, |g, cell, p| {
            if sim::map::dist_to_way(p, path) <= half && !map.buildings.iter().any(|b| sim::map::point_in_polygon(p, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, p) < 0.2) {
                g.set_blocked(cell, false);
            }
        });
    }
    let snapshot = map.walking_snapshot();
    let hash = snapshot.content_hash();
    SURFACES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, surface, transitions)) = cache.as_ref().filter(|(key, surface, _)| *key == hash && surface.as_ref() == &snapshot) {
            g.surface = Some(surface.clone());
            g.transitions.clone_from(transitions);
        } else {
            g.set_surface(&snapshot);
            *cache = Some((hash, g.surface.as_ref().unwrap().clone(), g.transitions.clone()));
        }
    });
    for y in map.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::GardenBed | YardKind::RaisedBed | YardKind::Pool | YardKind::Pond | YardKind::Car | YardKind::Shrub | YardKind::Bramble)) {
        let block = !matches!(y.kind, YardKind::Shrub | YardKind::Bramble);
        let cover = if matches!(y.kind, YardKind::Car | YardKind::Shrub | YardKind::Bramble) { y.height_m } else { 0.0 };
        fill_poly(&mut g, &y.outline, if block { 0.15 } else { 0.0 }, block, cover);
    }
    let ground = g.surface.clone().expect("a surface");
    let gates = gateways(&g, map);
    let car = |s: &&Solid| matches!(s.owner, Owner::Yard(i) if map.yard_objects[i as usize].kind == YardKind::Car);
    let solids: Vec<Solid> = map.solids().into_iter().filter(|s| !car(&s)).collect();
    for (cell, cover) in sim::par::map(&solids, |s| solid_cells(&g, &gates, &ground, map, s)).into_iter().flatten() {
        g.set_blocked(cell, true);
        g.raise_cover(cell, cover);
    }
    crate::access::assign_domains(map, &mut g);
    g.rebuild_components();
    g
}

pub fn add_things(g: &mut WalkGrid, things: &[Thing]) {
    for t in things {
        if t.from_yard.is_some() || t.from_prop.is_some() {
            continue;
        }
        fill_disc(g, t.pos, t.radius_m, true, t.height_m);
    }
    g.rebuild_components();
}
