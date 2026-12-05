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

pub fn buildings(buildings: &mut [Building], initial: &[[SourceKind; 8]], layers: &[Found]) {
    let n = buildings.len();
    let mut st_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].storeys.is_some() { initial[i][0] } else { SourceKind::Default }).collect();
    let mut fr_src = vec![SourceKind::Default; n];
    let mut yr_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].year_built.is_some() { initial[i][1] } else { SourceKind::Default }).collect();
    let mut wl_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].wall.is_some() { initial[i][2] } else { SourceKind::Default }).collect();
    let mut rm_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].roof.material.is_some() { initial[i][3] } else { SourceKind::Default }).collect();
    let mut sy_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].style.is_some() { initial[i][7] } else { SourceKind::Default }).collect();
    let mut un_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].units.is_some() { initial[i][5] } else { SourceKind::Default }).collect();
    let mut bs_src: Vec<SourceKind> = (0..n).map(|i| if buildings[i].basement.is_some() { initial[i][6] } else { SourceKind::Default }).collect();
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
                if let Some(p) = &fact.part {
                    if !b.parts.iter().any(|o| o.outline == p.outline && o.base_m == p.base_m) {
                        b.parts.push(p.clone());
                    }
                    continue;
                }
                merge_opt(&mut b.solar, &mut sl_src[i], Attr::BuildingSolar, src, fact.solar);
                if b.kind.is_outbuilding() || point && fact.units.is_some_and(|u| u > 1) && b.units.is_some() {
                    continue;
                }
                if b.kind == area::BuildingKind::Other {
                    if let Some(k) = fact.kind {
                        b.kind = k;
                    }
                }
                if b.eaves_m.is_none() {
                    if let Some(h) = fact.height_m.filter(|h| (1.8..=200.0).contains(h)) {
                        b.eaves_m = Some((h * 100.0).round() / 100.0);
                    }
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

pub fn streets(streets: &mut Vec<area::Street>, layers: &[Found]) {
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
        if s.surface.is_none() {
            if let Some((_, f)) = street_fact(&s.line, layers, Attr::RoadMeta, |f| f.surface.is_some()) {
                s.surface = f.surface;
            }
        }
        if s.cycle_lane_sides.is_none() {
            if let Some((_, f)) = street_fact(&s.line, layers, Attr::RoadMeta, |f| f.cycle_lane_sides.is_some()) {
                s.cycle_lane_sides = f.cycle_lane_sides;
            }
        }
        if s.oneway.is_none() {
            if let Some((_, f)) = street_fact(&s.line, layers, Attr::RoadMeta, |f| f.oneway.is_some()) {
                s.oneway = f.oneway;
            }
        }
        if !s.bridge {
            if let Some((_, f)) = street_fact(&s.line, layers, Attr::RoadMeta, |f| f.bridge == Some(true)) {
                s.bridge = f.bridge.unwrap_or(false);
            }
        }
        if s.aadt.is_none() && s.kind == area::StreetKind::Road {
            s.aadt = street_fact(&s.line, layers, Attr::RoadMeta, |f| f.aadt.is_some() && f.line.len() >= 2).and_then(|(_, f)| f.aadt);
        }
    }
    assign_point_aadt(streets, layers);
    let mut added_rails: Vec<area::Street> = Vec::new();
    for f in layers.iter().flat_map(|l| &l.streets).filter(|f| f.rail && f.line.len() >= 2) {
        let covered = |p: Vec2, d: (f32, f32)| {
            streets.iter().chain(&added_rails).filter(|s| s.kind == area::StreetKind::Rail).any(|s| along(p, d, &s.line, 6.0))
        };
        for line in uncovered(&f.line, covered, 10.0) {
            added_rails.push(area::Street {
                kind: area::StreetKind::Rail,
                line,
                class: Some(if f.tram { area::StreetClass::Tram } else { area::StreetClass::Railway }),
                bridge: f.bridge.unwrap_or(false),
                name: f.name.clone(),
                ..Default::default()
            });
        }
    }
    streets.extend(added_rails);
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

    fn square(x: f32, y: f32, s: f32) -> Vec<Vec2> {
        vec![Vec2::new(x, y), Vec2::new(x + s, y), Vec2::new(x + s, y + s), Vec2::new(x, y + s)]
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
        let prior = [SourceKind::Prior; 8];
        buildings(&mut a, &[prior], &[reg.clone(), osm.clone()]);
        buildings(&mut b, &[prior], &[osm, reg]);
        assert_eq!(a, b);
        assert_eq!(a[0].storeys, Some(2.0));
        assert_eq!(a[0].year_built, Some(1964));
        assert_eq!(a[0].wall, Some(area::Wall::Brick));
        assert_eq!(a[0].roof.material, Some(area::RoofMaterial::ClayTile));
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
}
