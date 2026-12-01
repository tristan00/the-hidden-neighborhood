
use sim::humans::grid::MAX_WALK_RISER_M;
use sim::humans::{Thing, WalkGrid, CELL_M};
use sim::map::{Form, MapData, Owner, Solid, Vec2, YardKind};

use super::homes::centroid;

const BODY_M: f32 = 0.2;
const HEAD_M: f32 = 1.75;
const PORCH_RAIL_M: f32 = 1.4;

thread_local! {
    static SURFACES: std::cell::RefCell<Option<(u64, std::sync::Arc<MapData>, Vec<u8>)>> = const { std::cell::RefCell::new(None) };
}

fn bbox(poly: &[Vec2]) -> (f32, f32, f32, f32) {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in poly {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    (x0, y0, x1, y1)
}

fn fill_poly(g: &mut WalkGrid, poly: &[Vec2], grow: f32, block: bool, cover: f32) {
    let (x0, y0, x1, y1) = bbox(poly);
    let c = centroid(poly);
    let grown: Vec<Vec2> = if grow > 0.0 {
        poly.iter()
            .map(|p| {
                let (dx, dy) = (p.x - c.x, p.y - c.y);
                let l = dx.hypot(dy).max(1e-3);
                Vec2::new(p.x + dx / l * grow, p.y + dy / l * grow)
            })
            .collect()
    } else {
        poly.to_vec()
    };
    let (cx0, cy0) = (((x0 - grow) / CELL_M).floor().max(0.0) as u32, ((y0 - grow) / CELL_M).floor().max(0.0) as u32);
    let (cx1, cy1) = ((((x1 + grow) / CELL_M).ceil() as u32).min(g.w.saturating_sub(1)), (((y1 + grow) / CELL_M).ceil() as u32).min(g.h.saturating_sub(1)));
    for y in cy0..=cy1 {
        for x in cx0..=cx1 {
            let p = g.centre((x, y));
            if sim::map::point_in_polygon(p, &grown) {
                if block {
                    g.set_blocked((x, y), true);
                }
                if cover > 0.0 {
                    g.raise_cover((x, y), cover);
                }
            }
        }
    }
}

fn fill_disc(g: &mut WalkGrid, c: Vec2, r: f32, block: bool, cover: f32) {
    let k = (r / CELL_M).ceil() as i64 + 1;
    let Some(cc) = g.cell_of(c) else { return };
    for dy in -k..=k {
        for dx in -k..=k {
            let (x, y) = (cc.0 as i64 + dx, cc.1 as i64 + dy);
            if x < 0 || y < 0 || x >= g.w as i64 || y >= g.h as i64 {
                continue;
            }
            let p = g.centre((x as u32, y as u32));
            if (p.x - c.x).hypot(p.y - c.y) <= r + CELL_M * 0.5 {
                if block {
                    g.set_blocked((x as u32, y as u32), true);
                }
                if cover > 0.0 {
                    g.raise_cover((x as u32, y as u32), cover);
                }
            }
        }
    }
}

fn gateways(g: &WalkGrid, map: &MapData) -> std::collections::HashSet<(u32, u32)> {
    let mut out = std::collections::HashSet::new();
    for o in map.openings.iter().filter(|o| o.human_passable(map.fences[o.fence as usize].height)) {
        let mut s = 0.0;
        for w in map.fences[o.fence as usize].points.windows(2) {
            let (dx, dy) = (w[1].x - w[0].x, w[1].y - w[0].y);
            let len = dx.hypot(dy).max(1e-3);
            let (from, to) = ((o.s0 - s).max(0.0), (o.s1 - s).min(len));
            for i in 0..=((to - from) / 0.1).max(-1.0) as i32 {
                let t = from + i as f32 * 0.1;
                let at = |k: f32| Vec2::new(w[0].x + dx / len * t - dy / len * k, w[0].y + dy / len * t + dx / len * k);
                out.extend((-6..=6).filter_map(|k| g.cell_of(at(k as f32 * 0.1))));
            }
            s += len;
        }
    }
    out
}

fn solid_cells(g: &WalkGrid, gates: &std::collections::HashSet<(u32, u32)>, map: &MapData, s: &Solid) -> Vec<((u32, u32), f32)> {
    let mut cells = Vec::new();
    let (lo, hi) = s.form.bounds();
    let cell = |v: f32, n: u32| ((v / CELL_M).floor().max(0.0) as u32).min(n.saturating_sub(1));
    let spine = match &s.form {
        Form::Rect { c, u, half } => Some((*c, *u, half.x)),
        _ => None,
    };
    let wide = match &s.form {
        Form::Rect { half, .. } => half.x.min(half.y),
        Form::Disc { r, .. } => *r,
        Form::Poly(_) => f32::MAX,
    };
    for y in cell(lo.y - BODY_M, g.h)..=cell(hi.y + BODY_M, g.h) {
        for x in cell(lo.x - BODY_M, g.w)..=cell(hi.x + BODY_M, g.w) {
            let p = g.centre((x, y));
            let near = s.form.gap(p, p).d < BODY_M || spine.is_some_and(|(c, u, half)| {
                let t = ((p.x - c.x) * u.x + (p.y - c.y) * u.y).clamp(-half, half);
                let q = Vec2::new(c.x + u.x * t, c.y + u.y * t);
                half > CELL_M && (q.x - p.x).abs() <= CELL_M * 0.5 && (q.y - p.y).abs() <= CELL_M * 0.5
            });
            if !near || matches!(s.owner, Owner::Fence(_)) && gates.contains(&(x, y)) {
                continue;
            }
            let (floor, (lo, hi)) = (g.height_at(p), s.span(map, p));
            let step = if matches!(s.owner, Owner::Building(_)) { PORCH_RAIL_M } else { MAX_WALK_RISER_M + 0.08 };
            if hi - floor < step || lo - floor > HEAD_M {
                continue;
            }
            let covers = lo - floor < 0.3 && (wide > 0.2 || matches!(s.owner, Owner::Fence(_)) && s.pass_cm == 0.0 && s.stand_cm > 0.0);
            cells.push(((x, y), if covers { hi - floor } else { 0.0 }));
        }
    }
    cells
}

pub fn base_grid(map: &MapData) -> WalkGrid {
    let mut g = WalkGrid::open(map.width, map.height);
    for b in &map.buildings {
        fill_poly(&mut g, &b.footprint, 0.2, true, b.height.max(2.5));
    }
    for a in &map.areas {
        if a.kind == sim::map::AreaKind::Water {
            fill_poly(&mut g, &a.polygon, 0.0, true, 0.0);
        } else if a.kind == sim::map::AreaKind::Wetland {
            fill_poly(&mut g, &a.polygon, 0.0, false, 0.85);
        }
    }
    for path in map.paths.iter().chain(&map.roads).chain(&map.alleys).filter(|p| p.is_bridge()) {
        let (lo, hi) = sim::map::bbox(&path.points);
        let half = (path.width * 0.5 - 0.15).max(0.15);
        let x0 = ((lo.x - half).max(0.0) / CELL_M).floor() as u32;
        let y0 = ((lo.y - half).max(0.0) / CELL_M).floor() as u32;
        let x1 = (((hi.x + half) / CELL_M).ceil() as u32).min(g.w.saturating_sub(1));
        let y1 = (((hi.y + half) / CELL_M).ceil() as u32).min(g.h.saturating_sub(1));
        for y in y0..=y1 { for x in x0..=x1 {
            let p = g.centre((x, y));
            if sim::map::dist_to_way(p, path) <= half && !map.buildings.iter().any(|b| sim::map::point_in_polygon(p, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, p) < 0.2) { g.set_blocked((x, y), false); }
        } }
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
    for y in map.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::GardenBed | YardKind::RaisedBed | YardKind::Pool | YardKind::Car)) {
        fill_poly(&mut g, &y.outline, 0.15, true, if y.kind == YardKind::Car { y.height_m } else { 0.0 });
    }
    let ground = g.surface.clone().expect("a surface");
    let gates = gateways(&g, map);
    let car = |s: &&Solid| matches!(s.owner, Owner::Yard(i) if map.yard_objects[i as usize].kind == YardKind::Car);
    let solids: Vec<Solid> = map.solids().into_iter().filter(|s| !car(&s)).collect();
    for (cell, cover) in crate::par::map(&solids, |s| solid_cells(&g, &gates, &ground, s)).into_iter().flatten() {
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
