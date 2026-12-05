
use area::grid::SpatialGrid;
use sim::humans::grid::MAX_WALK_RISER_M;
use sim::humans::{Thing, WalkGrid, CELL_M};
use sim::map::{bbox, Area, AreaKind, BarrierForm, Form, MapData, Owner, Solid, Vec2, YardKind};

const BODY_M: f32 = 0.2;
const HEAD_M: f32 = 1.75;

const SURFACE_SLOTS: usize = 4;

thread_local! {
    static SURFACES: std::cell::RefCell<Vec<(u64, std::sync::Arc<MapData>, Vec<u8>)>> = const { std::cell::RefCell::new(Vec::new()) };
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

fn gateways(g: &WalkGrid, map: &MapData) -> Vec<bool> {
    let mut out = vec![false; (g.w * g.h) as usize];
    let w = g.w as usize;
    for o in map.openings.iter().filter(|o| o.human_passable(map.fences[o.fence as usize].height)) {
        let mut s = 0.0;
        for seg in map.fences[o.fence as usize].points.windows(2) {
            let len = seg[0].dist(seg[1]).max(1e-3);
            let u = (seg[1] - seg[0]) / len;
            let (from, to) = ((o.s0 - s).max(0.0), (o.s1 - s).min(len));
            for i in 0..=((to - from) / 0.1).max(-1.0) as i32 {
                let base = seg[0] + u * (from + i as f32 * 0.1);
                for k in -6..=6 {
                    if let Some((cx, cy)) = g.cell_of(base + u.perp() * (k as f32 * 0.1)) {
                        out[cy as usize * w + cx as usize] = true;
                    }
                }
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
                    out[y as usize * w + x as usize] = true;
                }
            }
        }
    }
    out
}

fn terrain_range(map: &MapData, lo: Vec2, hi: Vec2) -> (f32, f32) {
    let Some(t) = &map.terrain else { return (0.0, 0.0); };
    let pad = t.spacing_m + 0.5;
    let cx = |v: f32| (((v - t.origin.x) / t.spacing_m).floor().max(0.0) as u32).min(t.width.saturating_sub(1));
    let cy = |v: f32| (((v - t.origin.y) / t.spacing_m).floor().max(0.0) as u32).min(t.height.saturating_sub(1));
    let (x0, x1) = (cx(lo.x - pad), cx(hi.x + pad + t.spacing_m));
    let (y0, y1) = (cy(lo.y - pad), cy(hi.y + pad + t.spacing_m));
    let (mut zmin, mut zmax) = (f32::INFINITY, f32::NEG_INFINITY);
    for y in y0..=y1 {
        let row = (y * t.width) as usize;
        for x in x0..=x1 {
            let r = t.elevations_m[row + x as usize].map_or(0.0, |z| z - t.reference_m);
            zmin = zmin.min(r);
            zmax = zmax.max(r);
        }
    }
    if zmin <= zmax { (zmin, zmax) } else { (0.0, 0.0) }
}

fn form_near(form: &Form, p: Vec2, r: f32) -> bool {
    match form {
        Form::Disc { c, r: rad } => p.dist(*c) < rad + r,
        Form::Rect { c, u, half } => {
            let d = p - *c;
            let dx = (d.dot(*u).abs() - half.x).max(0.0);
            let dy = (d.dot(u.perp()).abs() - half.y).max(0.0);
            dx * dx + dy * dy < r * r
        }
        Form::Poly(poly) => sim::map::point_in_polygon(p, poly) || sim::map::dist_to_boundary(poly, p) < r,
    }
}

fn elevated_zones(ground: &MapData) -> (Vec<(Vec2, Vec2, f32)>, SpatialGrid<usize>) {
    let mut out = Vec::new();
    for y in ground.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::Deck | YardKind::Porch | YardKind::Steps)) {
        let (lo, hi) = bbox(&y.outline);
        let top = ground.yard_base(&y.outline).max(ground.step_base(y)) + y.height_m + 0.1;
        out.push((lo, hi, top));
    }
    for w in ground.paths.iter().chain(&ground.roads).chain(&ground.alleys).chain(&ground.railways).filter(|w| w.is_bridge()) {
        let (lo, hi) = bbox(&w.points);
        let pad = Vec2::new(w.width * 0.5 + 0.2, w.width * 0.5 + 0.2);
        let z0 = w.points.first().map_or(0.0, |&p| ground.ground_height(p));
        let z1 = w.points.last().map_or(0.0, |&p| ground.ground_height(p));
        let deck = w.deck_elevation_m.map_or(z0.max(z1) + 0.15, |z| z - ground.terrain.as_ref().map_or(0.0, |t| t.reference_m));
        out.push((lo - pad, hi + pad, deck.max(z0).max(z1) + 0.1));
    }
    for b in &ground.buildings {
        let (lo, hi) = bbox(&b.footprint);
        let pad = Vec2::new(2.0, 2.0);
        out.push((lo - pad, hi + pad, b.base_m + 0.2));
    }
    let mut grid = SpatialGrid::from_size(ground.width.max(1.0), ground.height.max(1.0), 16.0);
    for (i, &(lo, hi, _)) in out.iter().enumerate() {
        grid.insert_rect(lo, hi, i);
    }
    (out, grid)
}

fn solid_cells(g: &WalkGrid, gates: &[bool], map: &MapData, full: &MapData, elevated: &[(Vec2, Vec2, f32)], elev_grid: &SpatialGrid<usize>, s: &Solid) -> Vec<((u32, u32), f32)> {
    let mut cells = Vec::new();
    let (lo, hi) = s.form.bounds();
    let cell = |v: f32, n: u32| ((v / CELL_M).floor().max(0.0) as u32).min(n.saturating_sub(1));
    let spine = match &s.form { Form::Rect { c, u, half } => Some((*c, *u, half.x)), _ => None };
    let wide = match &s.form { Form::Rect { half, .. } => half.x.min(half.y), Form::Disc { r, .. } => *r, Form::Poly(_) => f32::MAX };
    let gate_prop = matches!(s.owner, Owner::Prop(pi) if matches!(full.props[pi as usize].kind.fixture(), Some(area::FixtureKind::Gate | area::FixtureKind::LiftGate | area::FixtureKind::CycleBarrier)));
    let slat = matches!(s.owner, Owner::Fence(fi) if full.fences[fi as usize].resolved_form() == BarrierForm::Slat);
    let lim = if slat { 0.45 } else { 0.30 };
    let gated = matches!(s.owner, Owner::Fence(_)) || gate_prop;
    let base_cover = wide > 0.2 || slat || matches!(s.owner, Owner::Fence(_)) && s.pass_cm == 0.0 && s.stand_cm > 0.0;
    let (may_cover, max_dm) = if !s.draped || s.roof.is_some() {
        let pad = Vec2::new(BODY_M, BODY_M);
        let (tmin, tmax) = terrain_range(map, lo - pad, hi + pad);
        let mut hi_floor = tmax + 0.5;
        let lo_floor = tmin - 0.5;
        let epad = BODY_M + CELL_M * 0.5;
        let qlo = lo - Vec2::new(epad, epad);
        let qhi = hi + Vec2::new(epad, epad);
        elev_grid.query_rect(qlo, qhi, |ei| {
            let (elo, ehi, ez) = elevated[ei];
            if ehi.x >= qlo.x && elo.x <= qhi.x && ehi.y >= qlo.y && elo.y <= qhi.y {
                hi_floor = hi_floor.max(ez);
            }
        });
        if s.lo - hi_floor > HEAD_M || (s.roof.is_none() && s.hi - lo_floor < MAX_WALK_RISER_M + 0.08) {
            return cells;
        }
        let mc = base_cover && s.lo - hi_floor < lim;
        let max_hi = s.roof.as_ref().map_or(s.hi, |r| r.ridge.max(r.eave));
        let dm = if mc { ((max_hi - lo_floor).max(0.0) * 10.0).round().clamp(0.0, 255.0) as u8 } else { 0 };
        (mc, dm)
    } else {
        (base_cover, if base_cover { 255 } else { 0 })
    };
    for y in cell(lo.y - BODY_M, g.h)..=cell(hi.y + BODY_M, g.h) {
        let row = (y * g.w) as usize;
        for x in cell(lo.x - BODY_M, g.w)..=cell(hi.x + BODY_M, g.w) {
            if gated && gates[row + x as usize] { continue; }
            if g.is_blocked_cell((x, y)) && (!may_cover || g.cover_dm[row + x as usize] >= max_dm) { continue; }
            let p = g.centre((x, y));
            let near = form_near(&s.form, p, BODY_M) || spine.is_some_and(|(c, u, half)| {
                let q = c + u * (p - c).dot(u).clamp(-half, half);
                half > CELL_M && (q.x - p.x).abs() <= CELL_M * 0.5 && (q.y - p.y).abs() <= CELL_M * 0.5
            });
            if !near { continue; }
            let (floor, (lo, hi)) = (g.height_at(p), s.span(map, p));
            if hi - floor < MAX_WALK_RISER_M + 0.08 || lo - floor > HEAD_M { continue; }
            let covers = base_cover && lo - floor < lim;
            cells.push(((x, y), if covers { hi - floor } else { 0.0 }));
        }
    }
    cells
}

fn diff_slice<T: PartialEq>(old: &[T], new: &[T], mut push: impl FnMut(&T)) {
    let mut oi = 0;
    let mut ni = 0;
    while oi < old.len() && ni < new.len() {
        if old[oi] == new[ni] {
            oi += 1;
            ni += 1;
            continue;
        }
        let n_end = (ni + 32).min(new.len());
        if let Some(k) = new[ni + 1..n_end].iter().position(|x| x == &old[oi]) {
            for x in &new[ni..ni + 1 + k] { push(x); }
            ni += 1 + k;
            continue;
        }
        let o_end = (oi + 32).min(old.len());
        if let Some(k) = old[oi + 1..o_end].iter().position(|x| x == &new[ni]) {
            for x in &old[oi..oi + 1 + k] { push(x); }
            oi += 1 + k;
            continue;
        }
        push(&old[oi]);
        push(&new[ni]);
        oi += 1;
        ni += 1;
    }
    for x in &old[oi..] { push(x); }
    for x in &new[ni..] { push(x); }
}

fn is_flat_snapshot(s: &MapData) -> bool {
    s.terrain.is_none()
        && s.buildings.iter().all(|b| b.base_m.abs() < 0.001)
        && s.yard_objects.iter().all(|y| y.height_m <= MAX_WALK_RISER_M || !matches!(y.kind, YardKind::Deck | YardKind::Porch | YardKind::Steps))
        && !s.paths.iter().chain(&s.roads).chain(&s.alleys).chain(&s.railways).any(|w| w.is_bridge())
}

fn surface_dirty(old: &MapData, new: &MapData) -> Option<Vec<(Vec2, Vec2)>> {
    if old.width != new.width || old.height != new.height || old.kerb_m != new.kerb_m
        || old.roads != new.roads || old.alleys != new.alleys || old.railways != new.railways
        || old.crossings != new.crossings || old.kerbs != new.kerbs || old.areas != new.areas
        || old.buildings.len() != new.buildings.len()
    {
        return None;
    }
    let mut dirty = Vec::new();
    let mut terrain_boxes = Vec::new();
    match (&old.terrain, &new.terrain) {
        (None, None) => {}
        (Some(ot), Some(nt)) if ot.width == nt.width && ot.height == nt.height && ot.origin == nt.origin && ot.spacing_m == nt.spacing_m && ot.reference_m == nt.reference_m && ot.elevations_m.len() == nt.elevations_m.len() => {
            let pad = Vec2::new(nt.spacing_m + CELL_M, nt.spacing_m + CELL_M);
            let tw = nt.width as usize;
            let limit = ot.elevations_m.len() / 5;
            for (i, (&a, &b)) in ot.elevations_m.iter().zip(&nt.elevations_m).enumerate() {
                if a != b {
                    let p = Vec2::new(nt.origin.x + (i % tw) as f32 * nt.spacing_m, nt.origin.y + (i / tw) as f32 * nt.spacing_m);
                    terrain_boxes.push((p - pad, p + pad));
                    if terrain_boxes.len() > limit { return None; }
                }
            }
        }
        _ => return None,
    }
    if !terrain_boxes.is_empty() {
        for y in new.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::Deck | YardKind::Porch | YardKind::Steps)) {
            let (lo, hi) = bbox(&y.outline);
            if terrain_boxes.iter().any(|&(a, b)| lo.x <= b.x && hi.x >= a.x && lo.y <= b.y && hi.y >= a.y) {
                dirty.push((lo - Vec2::new(1.5, 1.5), hi + Vec2::new(1.5, 1.5)));
            }
        }
        for w in new.paths.iter().chain(&new.roads).chain(&new.alleys).chain(&new.railways).filter(|w| w.is_bridge() && w.deck_elevation_m.is_none()) {
            let (lo, hi) = bbox(&w.points);
            let r = w.outer_half() + 1.5;
            if terrain_boxes.iter().any(|&(a, b)| lo.x - r <= b.x && hi.x + r >= a.x && lo.y - r <= b.y && hi.y + r >= a.y) {
                dirty.push((lo - Vec2::new(r, r), hi + Vec2::new(r, r)));
            }
        }
        dirty.extend(terrain_boxes);
    }
    for (ob, nb) in old.buildings.iter().zip(&new.buildings) {
        if ob != nb {
            let pad = Vec2::new(3.0, 3.0);
            let (lo, hi) = bbox(&ob.footprint);
            dirty.push((lo - pad, hi + pad));
            let (lo, hi) = bbox(&nb.footprint);
            dirty.push((lo - pad, hi + pad));
        }
    }
    diff_slice(&old.paths, &new.paths, |w| {
        let (lo, hi) = bbox(&w.points);
        let r = w.outer_half() + 1.5;
        dirty.push((lo - Vec2::new(r, r), hi + Vec2::new(r, r)));
    });
    let wall_pad = new.terrain.as_ref().map_or(1.0, |t| t.spacing_m) + 1.5;
    let wpad = Vec2::new(wall_pad, wall_pad);
    diff_slice(&old.walls, &new.walls, |w| {
        for s in w.windows(2) {
            let lo = Vec2::new(s[0].x.min(s[1].x), s[0].y.min(s[1].y));
            let hi = Vec2::new(s[0].x.max(s[1].x), s[0].y.max(s[1].y));
            dirty.push((lo - wpad, hi + wpad));
        }
    });
    let ypad = Vec2::new(1.5, 1.5);
    diff_slice(&old.yard_objects, &new.yard_objects, |y| {
        let (lo, hi) = bbox(&y.outline);
        dirty.push((lo - ypad, hi + ypad));
    });
    Some(dirty)
}

fn try_patch_surface(g: &mut WalkGrid, mut snapshot: MapData, old_t: &[u8], dirty: &[(Vec2, Vec2)]) -> Result<(), MapData> {
    if is_flat_snapshot(&snapshot) {
        snapshot.build_index();
        g.surface = Some(std::sync::Arc::new(snapshot));
        g.transitions.fill(0);
        return Ok(());
    }
    let (w, h) = (g.w, g.h);
    let wu = w as usize;
    let total = (w * h) as usize;
    let mut mark = vec![false; total];
    let mut count = 0usize;
    for &(lo, hi) in dirty {
        let x0 = ((lo.x / CELL_M).floor().max(0.0) as u32).saturating_sub(1).min(w - 1);
        let y0 = ((lo.y / CELL_M).floor().max(0.0) as u32).saturating_sub(1).min(h - 1);
        let x1 = ((hi.x / CELL_M).ceil().max(0.0) as u32).min(w - 1);
        let y1 = ((hi.y / CELL_M).ceil().max(0.0) as u32).min(h - 1);
        for y in y0..=y1 {
            let row = y as usize * wu;
            for x in x0..=x1 {
                let idx = row + x as usize;
                if !mark[idx] {
                    mark[idx] = true;
                    count += 1;
                }
            }
        }
    }
    if count > total / 4 {
        return Err(snapshot);
    }
    snapshot.build_index();
    g.surface = Some(std::sync::Arc::new(snapshot));
    g.transitions.clone_from_slice(old_t);
    let cells: Vec<(u32, u32)> = mark.iter().enumerate().filter_map(|(i, &m)| m.then(|| ((i % wu) as u32, (i / wu) as u32))).collect();
    let results: Vec<(usize, [bool; 4])> = sim::par::map(&cells, |&(x, y)| {
        let map = g.surface.as_ref().unwrap().as_ref();
        let p00 = Vec2::new((x as f32 + 0.5) * CELL_M, (y as f32 + 0.5) * CELL_M);
        let b00 = !map.is_blocked(p00);
        let p10 = Vec2::new((x as f32 + 1.5) * CELL_M, p00.y);
        let p01 = Vec2::new(p00.x, (y as f32 + 1.5) * CELL_M);
        let b10 = x + 1 < w && !map.is_blocked(p10);
        let b01 = y + 1 < h && !map.is_blocked(p01);
        let e = b00 && b10 && !g.height_clear(p00, p10);
        let so = b00 && b01 && !g.height_clear(p00, p01);
        let (mut se, mut ne_below) = (false, false);
        if x + 1 < w && y + 1 < h {
            let p11 = Vec2::new(p10.x, p01.y);
            if b00 && !map.is_blocked(p11) {
                se = !g.height_clear(p00, p11);
            }
            if b01 && b10 {
                ne_below = !g.height_clear(p01, p10);
            }
        }
        (y as usize * wu + x as usize, [e, so, se, ne_below])
    });
    for (i, [e, so, se, ne_below]) in results {
        let x = i % wu;
        let y = i / wu;
        if x + 1 < wu {
            if e { g.transitions[i] |= 1 << 0; g.transitions[i + 1] |= 1 << 1; } else { g.transitions[i] &= !(1 << 0); g.transitions[i + 1] &= !(1 << 1); }
        }
        if y + 1 < h as usize {
            if so { g.transitions[i] |= 1 << 2; g.transitions[i + wu] |= 1 << 3; } else { g.transitions[i] &= !(1 << 2); g.transitions[i + wu] &= !(1 << 3); }
        }
        if x + 1 < wu && y + 1 < h as usize {
            if se { g.transitions[i] |= 1 << 4; g.transitions[i + wu + 1] |= 1 << 7; } else { g.transitions[i] &= !(1 << 4); g.transitions[i + wu + 1] &= !(1 << 7); }
            if ne_below { g.transitions[i + wu] |= 1 << 5; g.transitions[i + 1] |= 1 << 6; } else { g.transitions[i + wu] &= !(1 << 5); g.transitions[i + 1] &= !(1 << 6); }
        }
    }
    Ok(())
}

pub fn base_grid_with(map: &MapData, domains: Option<&crate::access::DomainMask>, rebuild_components: bool) -> WalkGrid {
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
        if let Some(i) = cache.iter().position(|(key, surface, _)| *key == hash && surface.as_ref() == &snapshot) {
            let entry = cache.remove(i);
            g.surface = Some(entry.1.clone());
            g.transitions.clone_from(&entry.2);
            cache.insert(0, entry);
        } else {
            let patched = cache.iter().find_map(|(_, old, t)| surface_dirty(old, &snapshot).map(|d| (t.clone(), d)));
            match patched {
                Some((old_t, dirty)) => {
                    if let Err(snap) = try_patch_surface(&mut g, snapshot, &old_t, &dirty) {
                        g.set_surface(snap);
                    }
                }
                None => g.set_surface(snapshot),
            }
            cache.insert(0, (hash, g.surface.as_ref().unwrap().clone(), g.transitions.clone()));
            cache.truncate(SURFACE_SLOTS);
        }
    });
    for y in map.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::GardenBed | YardKind::RaisedBed | YardKind::Pool | YardKind::Pond | YardKind::Car | YardKind::Shrub | YardKind::Bramble)) {
        let block = !matches!(y.kind, YardKind::Shrub | YardKind::Bramble);
        let cover = if matches!(y.kind, YardKind::Car | YardKind::Shrub | YardKind::Bramble) { y.height_m } else { 0.0 };
        fill_poly(&mut g, &y.outline, if block { 0.15 } else { 0.0 }, block, cover);
    }
    let ground = g.surface.clone().expect("a surface");
    let (elevated, elev_grid) = elevated_zones(&ground);
    let gates = gateways(&g, map);
    let car = |s: &&Solid| matches!(s.owner, Owner::Yard(i) if map.yard_objects[i as usize].kind == YardKind::Car);
    let solids: Vec<Solid> = map.solids().into_iter().filter(|s| !car(&s)).collect();
    for (cell, cover) in sim::par::map(&solids, |s| solid_cells(&g, &gates, &ground, map, &elevated, &elev_grid, s)).into_iter().flatten() {
        g.set_blocked(cell, true);
        g.raise_cover(cell, cover);
    }
    match domains {
        Some(mask) => crate::access::apply_domains(mask, &mut g),
        None => crate::access::assign_domains(map, &mut g),
    }
    if rebuild_components {
        g.rebuild_components();
    }
    g
}

pub fn base_grid_raw(map: &MapData) -> WalkGrid {
    base_grid_with(map, None, false)
}

pub fn base_grid(map: &MapData) -> WalkGrid {
    base_grid_with(map, None, true)
}

pub fn add_things_raw(g: &mut WalkGrid, things: &[Thing]) {
    for t in things {
        if t.from_yard.is_some() || t.from_prop.is_some() {
            continue;
        }
        fill_disc(g, t.pos, t.radius_m, true, t.height_m);
    }
}

pub fn add_things(g: &mut WalkGrid, things: &[Thing]) {
    add_things_raw(g, things);
    g.rebuild_components();
}
