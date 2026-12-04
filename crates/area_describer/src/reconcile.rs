use crate::authority::{rank, Attr, Claim, SourceKind};
use crate::found::{BuildingFact, Found};
use area::geom::{bbox, centroid, dist_seg, dist_to_boundary, line_length, point_in_polygon, signed_area};
use area::{Barrier, BarrierKind, Building, Entrance, Fixture, FixtureKind, Ground, GroundKind, Kerb, Tree, Vec2, Watercourse};

pub struct Cover {
    n: usize,
    cell: f32,
    pub of: Vec<u16>,
}

impl Cover {
    pub fn new(size: f32, cell: f32) -> Cover {
        let n = (size / cell).ceil() as usize;
        Cover { n, cell, of: vec![0; n * n] }
    }

    pub fn each(&self, outline: &[Vec2], holes: &[Vec<Vec2>], mut f: impl FnMut(usize)) {
        if outline.len() < 3 {
            return;
        }
        let (lo, hi) = bbox(outline);
        let index = |v: f32| (v / self.cell).max(0.0) as usize;
        for j in index(lo.y)..(index(hi.y) + 1).min(self.n) {
            for i in index(lo.x)..(index(hi.x) + 1).min(self.n) {
                let p = Vec2::new((i as f32 + 0.5) * self.cell, (j as f32 + 0.5) * self.cell);
                if point_in_polygon(p, outline) && !holes.iter().any(|h| point_in_polygon(p, h)) {
                    f(j * self.n + i);
                }
            }
        }
    }

    pub fn stamp(&mut self, outline: &[Vec2], holes: &[Vec<Vec2>], mark: u16) {
        let mut cells = Vec::new();
        self.each(outline, holes, |c| cells.push(c));
        for c in cells {
            self.of[c] = mark;
        }
    }

    pub fn at(&self, p: Vec2) -> u16 {
        if p.x < 0.0 || p.y < 0.0 {
            return 0;
        }
        let (i, j) = ((p.x / self.cell) as usize, (p.y / self.cell) as usize);
        if i < self.n && j < self.n { self.of[j * self.n + i] } else { 0 }
    }

    pub fn share(&self, outline: &[Vec2], holes: &[Vec<Vec2>], hit: impl Fn(u16) -> bool) -> f32 {
        let (mut all, mut n) = (0usize, 0usize);
        self.each(outline, holes, |c| {
            all += 1;
            n += hit(self.of[c]) as usize;
        });
        if all == 0 { 0.0 } else { n as f32 / all as f32 }
    }
}

pub fn is_use(k: GroundKind) -> bool {
    matches!(k, GroundKind::Park | GroundKind::Pitch | GroundKind::Playground | GroundKind::Field | GroundKind::Garden | GroundKind::CarPark | GroundKind::Wood)
}

pub fn is_street_surface(k: GroundKind) -> bool {
    matches!(
        k,
        GroundKind::Carriageway
            | GroundKind::Footway
            | GroundKind::Cycleway
            | GroundKind::ParkingBay
            | GroundKind::SpeedHump
            | GroundKind::Platform
    )
}

const WATER: u16 = GroundKind::Water as u16 + 1;

fn cut_out(list: &mut [Ground]) {
    for i in 0..list.len() {
        let g = &list[i];
        let m2 = signed_area(&g.outline).abs();
        let cands: Vec<usize> = list.iter().enumerate()
            .filter(|(j, o)| *j != i && signed_area(&o.outline).abs() < 0.8 * m2)
            .filter(|(_, o)| o.outline.iter().all(|p| point_in_polygon(*p, &g.outline) && !g.holes.iter().any(|h| point_in_polygon(*p, h))))
            .map(|(j, _)| j)
            .collect();
        let holes: Vec<Vec<Vec2>> = cands.iter().copied()
            .filter(|&j| !cands.iter().any(|&k| k != j && list[j].outline.iter().all(|p| point_in_polygon(*p, &list[k].outline))))
            .map(|j| list[j].outline.clone())
            .collect();
        list[i].holes.extend(holes);
    }
}

pub fn mean_width(g: &[Vec2]) -> f32 {
    let perimeter: f32 = (0..g.len()).map(|i| (g[(i + 1) % g.len()].x - g[i].x).hypot(g[(i + 1) % g.len()].y - g[i].y)).sum();
    2.0 * signed_area(g).abs() / perimeter.max(0.01)
}

pub fn ground(layers: &mut [Found], mapped: Vec<Ground>, seen: Vec<Ground>, size: f32) -> (Vec<Ground>, Cover) {
    let mut cover = Cover::new(size, 0.5);
    let mut uses: Vec<Ground> = Vec::new();
    let mut out: Vec<Ground> = Vec::new();
    let mut lists: Vec<Vec<Ground>> = Vec::with_capacity(layers.len() + 1);
    for l in layers.iter_mut().filter(|l| !l.source.is_modelled()) {
        lists.push(std::mem::take(&mut l.ground));
    }
    lists.push(mapped);
    for l in layers.iter_mut().filter(|l| l.source.is_modelled()) {
        let mut g = std::mem::take(&mut l.ground);
        for item in &mut g {
            item.modelled = true;
        }
        lists.push(g);
    }
    for list in lists {
        let mut fresh = Vec::new();
        for g in list {
            if g.modelled && is_street_surface(g.kind) {
                continue;
            }
            if is_use(g.kind) {
                let same = |o: &&Ground| o.kind == g.kind && overlap(&g.outline, &o.outline) > 0.6 && overlap(&o.outline, &g.outline) > 0.6;
                match uses.iter_mut().find(|o| same(&&**o)) {
                    Some(o) => {
                        o.name = o.name.take().or(g.name);
                        o.sport = o.sport.take().or(g.sport);
                        o.surface = o.surface.or(g.surface);
                        o.capacity = o.capacity.or(g.capacity);
                    }
                    None => uses.push(g),
                }
            } else if cover.share(&g.outline, &g.holes, |c| c > 0 && (g.kind != GroundKind::Water || c == WATER)) <= 0.5 {
                fresh.push(g);
            }
        }
        cut_out(&mut fresh);
        for g in &fresh {
            cover.stamp(&g.outline, &g.holes, g.kind as u16 + 1);
        }
        out.extend(fresh);
    }
    let mut pitches = Cover::new(size, 0.5);
    for g in uses.iter().filter(|g| matches!(g.kind, GroundKind::Pitch | GroundKind::Playground | GroundKind::CarPark)) {
        pitches.stamp(&g.outline, &g.holes, 1);
    }
    out.extend(seen.into_iter().filter(|g| {
        if g.modelled && is_street_surface(g.kind) {
            return false;
        }
        let thin = g.kind == GroundKind::Paved && (mean_width(&g.outline) < 0.8 || signed_area(&g.outline).abs() < 6.0);
        if g.kind == GroundKind::Water {
            return cover.share(&g.outline, &g.holes, |c| c == WATER) <= 0.5;
        }
        !thin && cover.share(&g.outline, &g.holes, |c| c > 0) <= 0.35 && (g.kind != GroundKind::Paved || pitches.share(&g.outline, &g.holes, |c| c > 0) <= 0.35)
    }));
    uses.extend(out);
    (uses, cover)
}

pub fn overlap(a: &[Vec2], b: &[Vec2]) -> f32 {
    area::geom::overlap_ratio(a, b, 9)
}

fn fill_tree(t: &mut Tree, o: &Tree) {
    t.height_m = t.height_m.or(o.height_m);
    t.crown_radius_m = t.crown_radius_m.or(o.crown_radius_m);
    t.leaf_type = t.leaf_type.or(o.leaf_type);
    t.leaf_cycle = t.leaf_cycle.or(o.leaf_cycle);
    t.genus = t.genus.or(o.genus);
    t.species = t.species.take().or_else(|| o.species.clone());
    t.trunk_diameter_m = t.trunk_diameter_m.or(o.trunk_diameter_m);
}

pub fn trees(lists: Vec<Vec<Tree>>) -> Vec<Tree> {
    let mut out: Vec<Tree> = Vec::new();
    for list in lists {
        let known = out.len();
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for (j, t) in list.iter().enumerate() {
            for (i, o) in out.iter().enumerate() {
                let d = (t.position.x - o.position.x).hypot(t.position.y - o.position.y);
                if d < (0.7 * o.crown_radius_m.or(t.crown_radius_m).unwrap_or(3.0)).clamp(1.5, 4.5) {
                    pairs.push((d, i, j));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut held, mut used) = (vec![false; known], vec![false; list.len()]);
        for (_, i, j) in pairs {
            if !held[i] && !used[j] {
                held[i] = true;
                used[j] = true;
                fill_tree(&mut out[i], &list[j]);
            }
        }
        for (j, t) in list.into_iter().enumerate() {
            let crowded = out.iter().enumerate().any(|(i, o)| (t.position.x - o.position.x).hypot(t.position.y - o.position.y) < if i < known { (0.6 * o.crown_radius_m.unwrap_or(0.0)).clamp(1.2, 4.0) } else { 1.2 });
            if !used[j] && !crowded {
                out.push(t);
            }
        }
    }
    out
}

fn reach(k: FixtureKind) -> f32 {
    use FixtureKind::*;
    match k {
        BusStop | TramStop => 8.0,
        Crossing | UnmarkedCrossing => 5.0,
        StreetLight | TrafficSignals | Shelter | TurningCircle | TrafficCalming => 4.0,
        UtilityPole | Bench | CycleStand | Transformer | Cabinet | Gate => 2.0,
        Manhole | Drain | TrafficSign | Bollard | KerbRamp => 0.8,
        _ => 1.5,
    }
}

fn alike(a: &Fixture, b: &Fixture) -> bool {
    let crossings = |k| matches!(k, FixtureKind::Crossing | FixtureKind::UnmarkedCrossing);
    let near = (a.position.x - b.position.x).hypot(a.position.y - b.position.y) < reach(a.kind);
    near && (a.kind == b.kind && (a.kind != FixtureKind::TrafficSign || a.text == b.text) || crossings(a.kind) && crossings(b.kind))
}

pub fn fixtures(lists: Vec<Vec<Fixture>>) -> Vec<Fixture> {
    let mut out: Vec<Fixture> = Vec::new();
    for list in lists {
        let known = out.len();
        for f in list {
            let pool = if matches!(f.kind, FixtureKind::Crossing | FixtureKind::UnmarkedCrossing) { out.len() } else { known };
            match out[..pool].iter_mut().find(|o| alike(o, &f)) {
                Some(o) => {
                    if f.kind == FixtureKind::Crossing {
                        o.kind = f.kind;
                        o.crossing = o.crossing.filter(|c| c.markings.is_some()).or(f.crossing);
                    }
                    o.height_m = o.height_m.or(f.height_m);
                    o.direction_deg = o.direction_deg.or(f.direction_deg);
                    o.speed_limit_kph = o.speed_limit_kph.or(f.speed_limit_kph);
                    o.model = o.model.take().or(f.model);
                    o.text = o.text.take().or(f.text);
                }
                None => out.push(f),
            }
        }
    }
    out
}

fn along(p: Vec2, dir: (f32, f32), line: &[Vec2], tol: f32) -> bool {
    line.windows(2).any(|w| {
        let (dx, dy) = (w[1].x - w[0].x, w[1].y - w[0].y);
        let l = dx.hypot(dy);
        let t = (p.x - w[0].x) * dx + (p.y - w[0].y) * dy;
        l > 0.05 && (dir.0 * dx + dir.1 * dy).abs() >= 0.93 * l && t > -0.3 * l && t < l * (l + 0.3) && dist_seg(p, w[0], w[1]) < tol
    })
}

fn uncovered(line: &[Vec2], covered: impl Fn(Vec2, (f32, f32)) -> bool, least: f32) -> Vec<Vec<Vec2>> {
    let mut runs: Vec<Vec<Vec2>> = Vec::new();
    let mut cur: Vec<Vec2> = Vec::new();
    for w in line.windows(2) {
        let (dx, dy) = (w[1].x - w[0].x, w[1].y - w[0].y);
        let l = dx.hypot(dy);
        if l < 1e-3 {
            continue;
        }
        let dir = (dx / l, dy / l);
        let n = (l / 0.5).ceil() as usize;
        let at = |t: f32| Vec2::new(w[0].x + dx * t, w[0].y + dy * t);
        for k in 0..n {
            if covered(at((k as f32 + 0.5) / n as f32), dir) {
                if cur.len() > 1 {
                    runs.push(std::mem::take(&mut cur));
                }
                cur.clear();
                continue;
            }
            if cur.is_empty() {
                cur.push(at(k as f32 / n as f32));
            }
            let end = at((k + 1) as f32 / n as f32);
            if k > 0 && cur.len() > 1 {
                *cur.last_mut().unwrap() = end;
            } else {
                cur.push(end);
            }
        }
    }
    if cur.len() > 1 {
        runs.push(cur);
    }
    runs.retain(|r| line_length(r) >= least);
    runs
}

pub fn barriers(lists: Vec<Vec<Barrier>>) -> Vec<Barrier> {
    let last = lists.len().saturating_sub(1);
    let mut out: Vec<Barrier> = Vec::new();
    for (rank, mut list) in lists.into_iter().enumerate() {
        list.sort_by(|a, b| line_length(&b.line).total_cmp(&line_length(&a.line)));
        let known = out.len();
        for b in list {
            let hedge = b.kind == BarrierKind::Hedge;
            let covers = |i: usize, o: &Barrier, p: Vec2, d: (f32, f32)| {
                let tol = if i >= known { 0.6 } else if rank == last { 1.5 } else { 1.0 };
                (rank == last && i < known || (o.kind == BarrierKind::Hedge) == hedge) && along(p, d, &o.line, tol)
            };
            let total = line_length(&b.line);
            let runs = uncovered(&b.line, |p, d| out.iter().enumerate().any(|(i, o)| covers(i, o, p, d)), if total < 2.0 { 0.5 } else { 1.5 });
            let left: f32 = runs.iter().map(|r| line_length(r)).sum();
            if left < total - 0.5 {
                for o in out.iter_mut() {
                    let off: f32 = uncovered(&o.line, |p, d| along(p, d, &b.line, 1.5), 0.0).iter().map(|r| line_length(r)).sum();
                    if off < 0.5 * line_length(&o.line) {
                        o.height_m = o.height_m.or(b.height_m);
                        o.material = o.material.or(b.material);
                        o.form = o.form.or(b.form);
                        o.colour = o.colour.or(b.colour);
                    }
                }
            }
            out.extend(runs.into_iter().map(|line| Barrier { line, ..b.clone() }));
        }
    }
    out
}

pub fn kerbs(lists: Vec<Vec<Kerb>>) -> Vec<Kerb> {
    let mut out: Vec<Kerb> = Vec::new();
    for list in lists {
        let known = out.len();
        for k in list {
            let runs = uncovered(&k.line, |p, d| out[..known].iter().any(|o| along(p, d, &o.line, 0.8)), 1.0);
            out.extend(runs.into_iter().map(|line| Kerb { line, kind: k.kind }));
        }
    }
    out
}

pub fn watercourses(lists: Vec<Vec<Watercourse>>) -> Vec<Watercourse> {
    let mut out: Vec<Watercourse> = Vec::new();
    for list in lists {
        let known = out.len();
        for w in list {
            let runs = uncovered(&w.line, |p, d| out[..known].iter().any(|o| along(p, d, &o.line, 6.0)), 4.0);
            out.extend(runs.into_iter().map(|line| Watercourse { line, ..w.clone() }));
        }
    }
    out
}

fn building_of(buildings: &[Building], fact: &BuildingFact) -> Vec<usize> {
    let c = centroid(&fact.at);
    if fact.at.len() >= 3 {
        return (0..buildings.len()).filter(|&i| {
            let f = &buildings[i].footprint;
            point_in_polygon(centroid(f), &fact.at) && overlap(f, &fact.at) > 0.5 || point_in_polygon(c, f) && overlap(&fact.at, f) > 0.5
        }).collect();
    }
    let holder = (0..buildings.len()).find(|&i| point_in_polygon(c, &buildings[i].footprint));
    let nearest = || {
        (0..buildings.len())
            .filter(|&i| !buildings[i].kind.is_outbuilding())
            .map(|i| (dist_to_boundary(&buildings[i].footprint, c), i))
            .filter(|(d, _)| *d < 8.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|p| p.1)
    };
    holder.or_else(nearest).into_iter().collect()
}

fn retype(b: &mut Building) {
    use area::BuildingKind::*;
    let m2 = signed_area(&b.footprint).abs();
    if b.kind == House && b.storeys.is_some_and(|s| s >= 4.0) {
        b.kind = Apartments;
    } else if b.kind == Garage && m2 >= 25.0 && b.eaves_m.is_some_and(|e| e >= 4.5) {
        b.kind = House;
    }
}

fn merge_opt<T>(slot: &mut Option<T>, src: &mut SourceKind, attr: Attr, next_src: SourceKind, next: Option<T>) {
    let Some(val) = next else { return };
    let mut c = Claim { value: slot.take(), source: *src };
    c.set(attr, next_src, val);
    *slot = c.value;
    *src = c.source;
}

pub fn buildings(buildings: &mut [Building], initial: &[[SourceKind; 5]], layers: &[Found]) {
    let n = buildings.len();
    let mut st_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].storeys.is_some() { initial[i][0] } else { SourceKind::Default }).collect();
    let mut fr_src = vec![SourceKind::Default; n];
    let mut yr_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].year_built.is_some() { initial[i][1] } else { SourceKind::Default }).collect();
    let mut wl_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].wall.is_some() { initial[i][2] } else { SourceKind::Default }).collect();
    let mut rm_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].roof.material.is_some() { initial[i][3] } else { SourceKind::Default }).collect();
    let mut sy_src = vec![SourceKind::Default; n];
    let mut un_src = vec![SourceKind::Default; n];
    let mut bs_src = vec![SourceKind::Default; n];
    let mut gr_src = vec![SourceKind::Default; n];
    let mut pr_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].purpose.is_some() { initial[i][4] } else { SourceKind::Default }).collect();
    let mut sl_src = vec![SourceKind::Default; n];
    let mut order: Vec<usize> = (0..layers.len()).collect();
    order.sort_by(|&a, &b| rank(layers[b].source, Attr::Geometry).cmp(&rank(layers[a].source, Attr::Geometry)));
    for li in order {
        let l = &layers[li];
        let src = l.source;
        for fact in &l.buildings {
            let matches = building_of(buildings, fact);
            let point = fact.at.len() < 3;
            for i in matches {
                let b = &mut buildings[i];
                if fact.part.is_some() {
                    b.parts.extend(fact.part.clone());
                    continue;
                }
                merge_opt(&mut b.solar, &mut sl_src[i], Attr::BuildingSolar, src, fact.solar);
                if b.kind.is_outbuilding() || point && fact.units.is_some_and(|u| u > 1) && b.units.is_some() {
                    continue;
                }
                merge_opt(&mut b.storeys, &mut st_src[i], Attr::BuildingStoreys, src, fact.storeys);
                merge_opt(&mut b.frame, &mut fr_src[i], Attr::BuildingFrame, src, fact.frame);
                merge_opt(&mut b.year_built, &mut yr_src[i], Attr::BuildingYear, src, fact.year);
                merge_opt(&mut b.wall, &mut wl_src[i], Attr::BuildingWall, src, fact.wall);
                merge_opt(&mut b.roof.material, &mut rm_src[i], Attr::RoofMaterial, src, fact.roof);
                merge_opt(&mut b.style, &mut sy_src[i], Attr::BuildingStyle, src, fact.style);
                merge_opt(&mut b.units, &mut un_src[i], Attr::BuildingUnits, src, fact.units);
                merge_opt(&mut b.basement, &mut bs_src[i], Attr::BuildingBasement, src, fact.basement);
                merge_opt(&mut b.garage, &mut gr_src[i], Attr::BuildingGarage, src, fact.garage);
                merge_opt(&mut b.purpose, &mut pr_src[i], Attr::BuildingPurpose, src, fact.purpose.clone());
            }
        }
        for e in &l.entrances {
            let near = buildings.iter().enumerate().map(|(i, b)| (dist_to_boundary(&b.footprint, e.position), i)).filter(|(d, _)| *d < 1.5).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, i)) = near {
                add_entrance(&mut buildings[i].entrances, *e);
            }
        }
    }
    buildings.iter_mut().for_each(retype);
}

fn street_fact<'a>(line: &[Vec2], layers: &'a [Found], attr: Attr, has: impl Fn(&crate::found::StreetFact) -> bool) -> Option<(SourceKind, &'a crate::found::StreetFact)> {
    let share = |f: &crate::found::StreetFact| {
        let off: f32 = uncovered(line, |p, d| along(p, d, &f.line, 6.0), 0.0).iter().map(|r| line_length(r)).sum();
        1.0 - off / line_length(line).max(0.1)
    };
    layers.iter()
        .flat_map(|l| l.streets.iter().filter(|f| has(f)).map(move |f| (l.source, f)))
        .map(|(src, f)| (rank(src, attr), share(f), src, f))
        .filter(|(_, s, _, _)| *s > 0.5)
        .max_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
        .map(|(_, _, src, f)| (src, f))
}

pub fn widths(m: &mut crate::scene::Scene, layers: &[Found]) {
    for w in m.roads.iter_mut().chain(&mut m.alleys) {
        if let Some((src, f)) = street_fact(&w.points, layers, Attr::RoadWidth, |f| f.width_m.is_some()) {
            if let Some(width) = f.width_m {
                w.set_width(src, width);
            }
        }
    }
}

pub fn streets(streets: &mut [area::Street], layers: &[Found]) {
    for s in streets.iter_mut().filter(|s| matches!(s.kind, area::StreetKind::Road | area::StreetKind::Service | area::StreetKind::Alley)) {
        if s.lanes.is_none() {
            if let Some((_, f)) = street_fact(&s.line, layers, Attr::RoadMeta, |f| f.lanes.is_some()) {
                s.lanes = f.lanes;
            }
        }
        if s.speed_limit_kph.is_none() {
            if let Some((_, f)) = street_fact(&s.line, layers, Attr::RoadMeta, |f| f.speed_limit_kph.is_some()) {
                s.speed_limit_kph = f.speed_limit_kph;
            }
        }
        if s.name.is_none() {
            if let Some((_, f)) = street_fact(&s.line, layers, Attr::RoadMeta, |f| f.name.is_some()) {
                s.name = f.name.clone();
            }
        }
        if s.aadt.is_none() && s.kind == area::StreetKind::Road {
            s.aadt = street_fact(&s.line, layers, Attr::RoadMeta, |f| f.aadt.is_some() && f.line.len() >= 2).and_then(|(_, f)| f.aadt);
        }
    }
    assign_point_aadt(streets, layers);
}

fn assign_point_aadt(streets: &mut [area::Street], layers: &[Found]) {
    let class_rank = |c: Option<area::StreetClass>| match c {
        Some(area::StreetClass::Arterial) => 3u8,
        Some(area::StreetClass::Collector) => 2,
        _ => 1,
    };
    let name_hit = |a: Option<&str>, b: Option<&str>| match (a, b) {
        (Some(x), Some(y)) => {
            let (x, y) = (x.trim().to_ascii_lowercase(), y.trim().to_ascii_lowercase());
            !x.is_empty() && !y.is_empty() && (x == y || x.contains(&y) || y.contains(&x))
        }
        _ => false,
    };
    for f in layers.iter().flat_map(|l| &l.streets) {
        let Some(v) = f.aadt.filter(|_| f.line.len() == 1) else { continue };
        let pt = f.line[0];
        let mut best: Option<(usize, bool, u8, f32)> = None;
        for (i, s) in streets.iter().enumerate() {
            if s.kind != area::StreetKind::Road || s.aadt.is_some() {
                continue;
            }
            let d = area::geom::dist_to_line(pt, &s.line);
            if d > 12.0 {
                continue;
            }
            let cand = (i, name_hit(f.name.as_deref(), s.name.as_deref()), class_rank(s.class), d);
            let better = match best {
                None => true,
                Some((_, bn, bc, bd)) => (cand.1, cand.2) > (bn, bc) || ((cand.1, cand.2) == (bn, bc) && cand.3 < bd),
            };
            if better {
                best = Some(cand);
            }
        }
        if let Some((i, _, _, _)) = best {
            streets[i].aadt = Some(v);
        }
    }
}

fn add_entrance(list: &mut Vec<Entrance>, e: Entrance) {
    match list.iter_mut().find(|o| (o.position.x - e.position.x).hypot(o.position.y - e.position.y) < 0.8) {
        Some(o) => o.main |= e.main,
        None => list.push(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(y: f32, x0: f32, x1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y), Vec2::new(x1, y)]
    }

    fn fence(y: f32, x0: f32, x1: f32, height_m: Option<f32>) -> Barrier {
        Barrier { kind: BarrierKind::Fence, line: line(y, x0, x1), height_m, material: None, form: None, colour: None, base: None }
    }

    fn square(x: f32, y: f32, s: f32) -> Vec<Vec2> {
        vec![Vec2::new(x, y), Vec2::new(x + s, y), Vec2::new(x + s, y + s), Vec2::new(x, y + s)]
    }

    #[test]
    fn a_parallel_copy_gives_its_height_and_only_its_uncovered_run_survives() {
        let out = barriers(vec![vec![fence(10.0, 0.0, 20.0, None)], vec![fence(10.9, 0.0, 30.0, Some(1.8))]]);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].height_m, Some(1.8));
        assert!((line_length(&out[1].line) - 10.0).abs() < 1.0 && out[1].line[0].x > 19.0);
    }

    #[test]
    fn the_registered_tree_keeps_its_place_and_takes_measured_dimensions() {
        let mut recorded = Tree::at(Vec2::new(10.0, 10.0));
        recorded.genus = Some(area::TreeGenus::Acer);
        let mut seen = Tree::at(Vec2::new(11.5, 10.0));
        (seen.height_m, seen.crown_radius_m) = (Some(9.0), Some(3.0));
        let mut other = Tree::at(Vec2::new(16.0, 10.0));
        other.height_m = Some(6.0);
        let out = trees(vec![vec![recorded], vec![seen, other]]);
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].position.x, out[0].height_m, out[0].genus), (10.0, Some(9.0), Some(area::TreeGenus::Acer)));
    }

    #[test]
    fn registered_ground_drops_the_photo_paving_over_it() {
        let mut layer = Found { ground: vec![Ground::new(GroundKind::Grass, square(0.0, 0.0, 20.0))], ..Default::default() };
        let seen = vec![Ground::new(GroundKind::Paved, square(5.0, 5.0, 10.0)), Ground::new(GroundKind::Paved, square(30.0, 30.0, 10.0))];
        let (out, _) = ground(std::slice::from_mut(&mut layer), Vec::new(), seen, 60.0);
        assert_eq!(out.iter().map(|g| g.kind).collect::<Vec<_>>(), vec![GroundKind::Grass, GroundKind::Paved]);
        assert_eq!(out[1].outline[0].x, 30.0);
    }

    #[test]
    fn a_marked_crossing_replaces_its_unmarked_copy() {
        let mut marked = Fixture::at(FixtureKind::Crossing, Vec2::new(10.0, 10.0));
        marked.crossing = Some(area::Crossing { markings: Some(area::CrossingMarkings::Zebra), ..Default::default() });
        let out = fixtures(vec![vec![Fixture::at(FixtureKind::UnmarkedCrossing, Vec2::new(12.0, 10.0)), marked, Fixture::at(FixtureKind::Bench, Vec2::new(12.0, 10.0)), Fixture::at(FixtureKind::Bench, Vec2::new(13.0, 10.0))]]);
        assert_eq!(out.iter().map(|f| f.kind).collect::<Vec<_>>(), vec![FixtureKind::Crossing, FixtureKind::Bench, FixtureKind::Bench]);
    }

    #[test]
    fn building_reconciliation_is_independent_of_layer_order() {
        let fp = square(10.0, 10.0, 12.0);
        let base = area::Building {
            id: "b0".into(),
            kind: area::BuildingKind::House,
            footprint: fp.clone(),
            eaves_m: Some(5.0),
            ..Default::default()
        };
        let reg = Found {
            source: SourceKind::Register,
            buildings: vec![crate::found::BuildingFact {
                at: vec![Vec2::new(16.0, 16.0)],
                storeys: Some(2.0),
                year: Some(1964),
                wall: Some(area::Wall::Brick),
                roof: Some(area::RoofMaterial::ClayTile),
                ..Default::default()
            }],
            ..Default::default()
        };
        let osm = Found {
            source: SourceKind::Osm,
            buildings: vec![crate::found::BuildingFact {
                at: vec![Vec2::new(16.0, 16.0)],
                storeys: Some(3.0),
                year: Some(1970),
                wall: Some(area::Wall::Wood),
                roof: Some(area::RoofMaterial::Shingle),
                ..Default::default()
            }],
            ..Default::default()
        };
        let (mut a, mut b) = (vec![base.clone()], vec![base]);
        let prior = [SourceKind::Prior; 5];
        buildings(&mut a, &[prior], &[reg.clone(), osm.clone()]);
        buildings(&mut b, &[prior], &[osm, reg]);
        assert_eq!(a, b);
        assert_eq!(a[0].storeys, Some(2.0));
        assert_eq!(a[0].year_built, Some(1964));
        assert_eq!(a[0].wall, Some(area::Wall::Brick));
        assert_eq!(a[0].roof.material, Some(area::RoofMaterial::ClayTile));
    }

    #[test]
    fn ground_reconciliation_orders_non_modelled_then_mapped_then_modelled_then_seen() {
        let reg = Found {
            source: SourceKind::Register,
            ground: vec![Ground::new(GroundKind::Paved, square(5.0, 5.0, 15.0))],
            ..Default::default()
        };
        let yard = Found {
            source: SourceKind::FineModel,
            ground: vec![
                Ground::new(GroundKind::Grass, square(25.0, 5.0, 15.0)),
                Ground::new(GroundKind::CarPark, square(45.0, 5.0, 15.0)),
                Ground::new(GroundKind::Carriageway, square(65.0, 5.0, 15.0)),
                Ground::new(GroundKind::Footway, square(82.0, 5.0, 10.0)),
            ],
            ..Default::default()
        };
        let mut mapped_grass = Ground::new(GroundKind::Bare, square(25.0, 5.0, 15.0));
        mapped_grass.surface = Some(area::StreetSurface::Gravel);
        let mapped = vec![
            Ground::new(GroundKind::Bare, square(5.0, 5.0, 15.0)),
            mapped_grass,
            Ground::new(GroundKind::CarPark, square(45.0, 5.0, 15.0)),
        ];
        let mut seen_street = Ground::new(GroundKind::Footway, square(5.0, 30.0, 15.0));
        seen_street.modelled = true;
        let seen = vec![
            seen_street,
            Ground::new(GroundKind::Paved, square(65.0, 5.0, 15.0)),
        ];
        let mut layers = vec![yard, reg];
        let (out, cover) = ground(&mut layers, mapped, seen, 100.0);
        assert!(out.iter().all(|g| !is_street_surface(g.kind)));
        assert_eq!(cover.at(Vec2::new(72.0, 12.0)), 0);
        assert_eq!(cover.at(Vec2::new(86.0, 10.0)), 0);
        assert!(out.iter().any(|g| g.kind == GroundKind::Paved && !g.modelled && overlap(&g.outline, &square(5.0, 5.0, 15.0)) > 0.8));
        assert!(!out.iter().any(|g| g.kind == GroundKind::Bare && overlap(&g.outline, &square(5.0, 5.0, 15.0)) > 0.8));
        assert!(out.iter().any(|g| g.kind == GroundKind::Bare && !g.modelled && g.surface == Some(area::StreetSurface::Gravel)));
        assert!(!out.iter().any(|g| g.kind == GroundKind::Grass));
        let cp = out.iter().find(|g| g.kind == GroundKind::CarPark).unwrap();
        assert!(!cp.modelled);
        assert!(out.iter().any(|g| g.kind == GroundKind::Paved && overlap(&g.outline, &square(65.0, 5.0, 15.0)) > 0.8));
    }

    #[test]
    fn cut_out_avoids_nested_holes_inside_holes() {
        let mut list = vec![
            Ground::new(GroundKind::Park, square(0.0, 0.0, 100.0)),
            Ground::new(GroundKind::Water, square(20.0, 20.0, 50.0)),
            Ground::new(GroundKind::Grass, square(35.0, 35.0, 15.0)),
        ];
        cut_out(&mut list);
        assert_eq!(list[0].holes.len(), 1);
        assert_eq!(list[1].holes.len(), 1);
        assert!(list[2].holes.is_empty());
    }

    #[test]
    fn street_fact_reads_missing_fields_from_secondary_layers() {
        let a = Found {
            source: SourceKind::Register,
            streets: vec![crate::found::StreetFact { line: line(10.0, 0.0, 40.0), name: Some("Oak St".into()), ..Default::default() }],
            ..Default::default()
        };
        let b = Found {
            source: SourceKind::Osm,
            streets: vec![crate::found::StreetFact { line: line(10.0, 0.0, 40.0), lanes: Some(2), speed_limit_kph: Some(50), ..Default::default() }],
            ..Default::default()
        };
        let mut s = vec![area::Street { kind: area::StreetKind::Road, line: line(10.0, 0.0, 40.0), ..Default::default() }];
        streets(&mut s, &[a, b]);
        assert_eq!((s[0].name.as_deref(), s[0].lanes, s[0].speed_limit_kph), (Some("Oak St"), Some(2), Some(50)));
    }

    #[test]
    fn aerial_heuristic_roof_material_on_register_footprint_yields_to_osm() {
        let mut b = vec![Building {
            footprint: square(10.0, 10.0, 12.0),
            roof: area::Roof { material: Some(area::RoofMaterial::Metal), ..Default::default() },
            ..Default::default()
        }];
        let src = [SourceKind::Default, SourceKind::Default, SourceKind::Default, SourceKind::AerialHeuristic, SourceKind::Default];
        let osm = Found {
            source: SourceKind::Osm,
            buildings: vec![crate::found::BuildingFact { at: vec![Vec2::new(16.0, 16.0)], roof: Some(area::RoofMaterial::Slate), ..Default::default() }],
            ..Default::default()
        };
        buildings(&mut b, &[src], &[osm]);
        assert_eq!(b[0].roof.material, Some(area::RoofMaterial::Slate));
    }

    #[test]
    fn aadt_polylines_never_leak_to_crossing_streets_and_point_stations_pick_single_best_road() {
        let poly_layer = Found {
            source: SourceKind::Register,
            streets: vec![crate::found::StreetFact { line: line(20.0, 0.0, 80.0), aadt: Some(12_000), ..Default::default() }],
            ..Default::default()
        };
        let point_layer = Found {
            source: SourceKind::Register,
            streets: vec![crate::found::StreetFact { line: vec![Vec2::new(40.0, 50.0)], aadt: Some(9_000), name: Some("Main St".into()), ..Default::default() }],
            ..Default::default()
        };
        let mut s = vec![
            area::Street { kind: area::StreetKind::Road, class: Some(area::StreetClass::Arterial), line: line(20.0, 0.0, 80.0), ..Default::default() },
            area::Street { kind: area::StreetKind::Road, class: Some(area::StreetClass::Residential), line: vec![Vec2::new(40.0, 0.0), Vec2::new(40.0, 40.0)], ..Default::default() },
            area::Street { kind: area::StreetKind::Road, class: Some(area::StreetClass::Arterial), name: Some("Main St".into()), line: line(52.0, 0.0, 80.0), ..Default::default() },
            area::Street { kind: area::StreetKind::Road, class: Some(area::StreetClass::Residential), name: Some("Side Ln".into()), line: line(49.0, 0.0, 80.0), ..Default::default() },
        ];
        streets(&mut s, &[poly_layer, point_layer]);
        assert_eq!(s[0].aadt, Some(12_000));
        assert_eq!(s[1].aadt, None);
        assert_eq!(s[2].aadt, Some(9_000));
        assert_eq!(s[3].aadt, None);
    }
}
