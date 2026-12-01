use crate::{plots, streets};
use sim::map::{bbox, dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, signed_area, Area, AreaKind, Building, BuildingKind, Fence, FenceMaterial, MapData, StreetClass, Vec2, YardKind};

const STEP_M: f32 = 0.5;
const SLIVER_M: f32 = 1.7;
const WALL_M: f32 = 2.4;
const US_WALL_M: f32 = 1.4;
const FRONTAGE_M: f32 = 9.0;
const HEDGE_HALF_M: f32 = 0.45;
const MIN_RUN: usize = 4;
const CORE_M: f32 = 60.0;
const CORE_BUILDINGS: usize = 4;
const WORKS_M2: f32 = 500.0;
const GREEN_SHARE: f32 = 0.04;
const TERRACE_M: f32 = 4.0;
const AISLE_GAP_M: f32 = 11.0;
const TOWN_APRON_M: f32 = 4.5;
const APRON_M: f32 = 2.5;
const BAY_M: f32 = 2.6;
const BAY_DEPTH_M: f32 = 5.2;
const POOL_DECK_M: f32 = 2.2;
const PUBLIC_POOL_M2: f32 = 120.0;
const COLONY_M2: f32 = 300.0;
const COLONY_HUTS: usize = 6;
const COLONY_REACH_M: f32 = 60.0;
const HUT_PAIR_M: f32 = 7.5;
const HUT_M2: f32 = 70.0;
const PARCEL_M: f32 = 14.0;

fn trade(b: &Building) -> bool {
    matches!(b.kind, BuildingKind::Shop | BuildingKind::Restaurant)
}

fn public(b: &Building) -> bool {
    !plots::is_home(b) && !plots::outbuilding(b)
}

fn size_of(o: &[Vec2]) -> f32 {
    signed_area(o).abs()
}

fn size(b: &Building) -> f32 {
    size_of(&b.footprint)
}

fn near<T: Copy>(all: &[((Vec2, Vec2), T)], p: Vec2) -> Vec<T> {
    let reach = FRONTAGE_M + HEDGE_HALF_M;
    all.iter().filter(|((lo, hi), _)| p.x > lo.x - reach && p.x < hi.x + reach && p.y > lo.y - reach && p.y < hi.y + reach).map(|b| b.1).collect()
}

pub fn forecourts(m: &mut MapData) {
    let na = streets::america(m);
    let lots: Vec<_> = m.lots.iter().filter(|l| l.residential).map(|l| (bbox(&l.outline), &l.outline)).collect();
    let walls: Vec<_> = m.buildings.iter().map(|b| (bbox(&b.footprint), b)).collect();
    let green: Vec<_> = m.areas.iter().filter(|a| a.kind.green() || a.kind == AreaKind::Water).map(|a| (bbox(&a.polygon), a)).collect();
    let rails: Vec<_> = m.fences.iter().flat_map(|f| f.points.windows(2).map(move |s| (bbox(s), (s, if f.material == FenceMaterial::Hedge { HEDGE_HALF_M } else { 0.1 })))).collect();
    let raised: Vec<_> = m.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::Porch | YardKind::Deck | YardKind::Steps)).map(|y| (bbox(&y.outline), y)).collect();
    let sides: Vec<(&sim::map::Way, bool)> = m.roads.iter().filter(|w| w.drawn && !w.service && !w.is_bridge()).flat_map(|w| [(w, true), (w, false)]).collect();
    let made: Vec<Vec<Area>> = crate::par::map(&sides, |&(w, left)| {
        let mut made = Vec::new();
        let total = w.along_to(w.points.len() - 1);
        let e = w.edge(left);
        if e.walk_m <= 0.0 { return made }
        let k = if left { 1.0 } else { -1.0 };
        let start = w.width * 0.5 + e.reach() - 0.06;
        let depth = |q: Vec2, u: Vec2| -> f32 {
            let at = |d: f32| Vec2::new(q.x - u.y * d * k, q.y + u.x * d * k);
            let origin = at(start);
            if !m.in_bounds(origin) || m.roads.iter().chain(&m.alleys).any(|o| !std::ptr::eq(o, w) && dist_to_way(origin, o) < o.width * 0.5 + 0.1) { return 0.0 }
            let (lots, walls, green, rails, raised) = (near(&lots, origin), near(&walls, origin), near(&green, origin), near(&rails, origin), near(&raised, origin));
            let (mut g, mut lot) = (0.1, None);
            while g < FRONTAGE_M {
                let p = at(start + g);
                if let Some(b) = walls.iter().find(|b| point_in_polygon(p, &b.footprint)) {
                    let reach = if na { US_WALL_M } else if trade(b) { FRONTAGE_M } else { WALL_M };
                    return if g <= reach { g + 0.05 } else { lot.filter(|_| !na).unwrap_or(0.0) }
                }
                if green.iter().any(|a| a.contains(p)) { return 0.0 }
                if rails.iter().any(|(s, half)| dist_seg(p, s[0], s[1]) < *half) || raised.iter().any(|y| point_in_polygon(p, &y.outline)) { return if na || g > SLIVER_M { lot.filter(|_| !na).unwrap_or(0.0) } else { g } }
                if lot.is_none() && g <= SLIVER_M && lots.iter().any(|l| point_in_polygon(p, l)) { lot = Some(g); }
                g += 0.1;
            }
            lot.filter(|_| !na).unwrap_or(0.0)
        };
        let n = (total / STEP_M) as usize;
        let mut spots: Vec<(Vec2, Vec2, f32)> = (0..=n).map(|i| { let (q, u) = w.at(i as f32 * STEP_M); (q, u, depth(q, u)) }).collect();
        let raw: Vec<f32> = spots.iter().map(|s| s.2).collect();
        for i in 1..n { let mut v = [raw[i - 1], raw[i], raw[i + 1]]; v.sort_by(f32::total_cmp); spots[i].2 = v[1]; }
        for run in spots.split(|s| s.2 < 0.08).filter(|r| r.len() >= MIN_RUN) {
            let at = |s: &(Vec2, Vec2, f32), d: f32| Vec2::new((s.0.x - s.1.y * d * k).clamp(0.0, m.width), (s.0.y + s.1.x * d * k).clamp(0.0, m.height));
            let outer = streets::simplify(run.iter().map(|s| at(s, start + s.2)).collect(), 0.04);
            let inner = streets::simplify(run.iter().map(|s| at(s, start)).collect(), 0.02);
            made.push(Area::new(AreaKind::Forecourt, inner.into_iter().chain(outer.into_iter().rev()).collect()));
        }
        made
    });
    m.areas.extend(made.into_iter().flatten());
}

pub fn yards(m: &mut MapData, seen: &crate::paving::Seen) {
    let na = streets::america(m);
    let core = |b: &Building| {
        let c = plots::centroid(&b.footprint);
        m.buildings.iter().filter(|o| public(o) && size(o) > 60.0 && { let q = plots::centroid(&o.footprint); (q.x - c.x).hypot(q.y - c.y) < CORE_M }).count() >= CORE_BUILDINGS
    };
    let green = |p: Vec2| m.areas.iter().any(|a| (a.kind.green() || matches!(a.kind, AreaKind::Water | AreaKind::Yard)) && a.contains(p)) || m.lots.iter().any(|l| l.residential && point_in_polygon(p, &l.outline));
    let mut made = Vec::new();
    for b in m.buildings.iter().filter(|b| public(b) && size(b) > 40.0) {
        let reach = match b.kind {
            BuildingKind::Shop | BuildingKind::Restaurant => 1.0,
            BuildingKind::School => 0.55,
            _ if core(b) || size(b) > WORKS_M2 => 0.8,
            _ => continue,
        };
        let reach = if size(b) > 4.0 * WORKS_M2 { 1.4 } else { reach };
        let Some(f) = plots::Frame::of(m, b) else { continue };
        let c = plots::centroid(&b.footprint);
        let others: Vec<&[Vec2]> = m.buildings.iter().filter(|o| !std::ptr::eq(*o, b) && !plots::outbuilding(o)).map(|o| o.footprint.as_slice()).filter(|o| { let q = plots::centroid(o); (q.x - c.x).hypot(q.y - c.y) < plots::NEIGHBOUR_M }).collect();
        let polygon = [1.0, 0.7, 0.45, 0.3].into_iter().filter_map(|k| plots::plot(m, &b.footprint, &f, plots::Reach { side: 11.0 * k * reach, front: 40.0 * k * reach, back: 18.0 * k * reach }, &others)).find(|p| {
            if crate::paving::ragged(p) || na && seen.any && seen.over(p) < PAVED_SEEN { return false }
            let spots = plots::spots(p);
            spots.iter().filter(|q| green(**q)).count() as f32 <= spots.len() as f32 * GREEN_SHARE
        });
        if trade(b) && !na {
            let (u0, u1, front) = b.footprint.iter().map(|p| f.uv(*p)).fold((f32::MAX, f32::MIN, f32::MIN), |(a, z, v), p| (a.min(p.0), z.max(p.0), v.max(p.1)));
            let mid = (u0 + u1) * 0.5;
            let deep = (0..28).map(|k| k as f32 * 0.5).find(|d| streets::on_street(m, f.p(mid, front + d))).map_or(TERRACE_M, |d| d + 0.3);
            let shop = f.rect(u0, u1, front - 0.3, front + deep);
            let clear = shop.iter().all(|p| m.in_bounds(*p)) && !m.buildings.iter().any(|o| !std::ptr::eq(o, b) && o.footprint.iter().any(|p| point_in_polygon(*p, &shop)));
            if clear { made.push(Area::new(AreaKind::Forecourt, shop)); }
        }
        let Some(p) = polygon else { continue };
        made.push(Area::new(AreaKind::Apron, sim::map::outset(&p, if core(b) { TOWN_APRON_M } else { APRON_M }).into_iter().map(|q| Vec2::new(q.x.clamp(0.0, m.width), q.y.clamp(0.0, m.height))).collect()));
        made.push(Area::new(AreaKind::Paved, p));
    }
    m.areas.extend(made);
}

const PAVED_SEEN: f32 = 0.4;

pub fn aisles(m: &mut MapData) {
    let mut made: Vec<Area> = Vec::new();
    for w in m.roads.iter().filter(|w| w.class == Some(StreetClass::ParkingAisle) && w.drawn) {
        for s in w.points.windows(2) {
            let l = (s[1].x - s[0].x).hypot(s[1].y - s[0].y);
            let n = (l / BAY_M).floor() as usize;
            if n < 3 { continue }
            let (u, c) = (Vec2::new((s[1].x - s[0].x) / l, (s[1].y - s[0].y) / l), w.width * 0.5);
            for side in [1.0, -1.0] {
                let at = |t: f32, d: f32| Vec2::new(s[0].x + u.x * t - u.y * d * side, s[0].y + u.y * t + u.x * d * side);
                let free = |k: usize| (0..=2).all(|i| (0..=4).all(|j| {
                    let p = at((k as f32 + 0.1 + 0.4 * i as f32) * BAY_M, c + 0.3 + j as f32 * BAY_DEPTH_M * 0.25);
                    m.in_bounds(p) && !m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < 0.8)
                        && !m.roads.iter().chain(&m.alleys).any(|o| dist_to_way(p, o) < o.outer_half() - 0.1) && !m.paths.iter().any(|o| dist_to_way(p, o) < o.width * 0.5 + 0.2)
                        && !m.lots.iter().any(|q| q.residential && point_in_polygon(p, &q.outline)) && !m.areas.iter().chain(&made).any(|a| (a.kind.lot() || a.kind.street() || a.kind == AreaKind::Water) && a.contains(p))
                }));
                let open: Vec<bool> = (0..n).map(free).collect();
                let mut k = 0;
                while k < n {
                    let e = k + open[k..].iter().take_while(|f| **f).count();
                    if e >= k + 2 {
                        let (t0, t1) = (k as f32 * BAY_M, e as f32 * BAY_M);
                        made.push(Area::new(AreaKind::Bay, vec![at(t0, c - 0.05), at(t1, c - 0.05), at(t1, c + BAY_DEPTH_M), at(t0, c + BAY_DEPTH_M)]));
                    }
                    k = e.max(k + 1);
                }
            }
        }
    }
    let lanes: Vec<&sim::map::Way> = m.roads.iter().filter(|w| w.service && w.drawn).collect();
    for (wi, w) in lanes.iter().enumerate() {
        let total = w.along_to(w.points.len() - 1);
        for side in [1.0, -1.0] {
            let at = |s: f32, d: f32| { let (p, u) = w.at(s); Vec2::new(p.x - u.y * d * side, p.y + u.x * d * side) };
            let across = |s: f32| (0..(AISLE_GAP_M / 0.5) as usize).map(|k| w.width * 0.5 + 0.3 + k as f32 * 0.5).take_while(|d| { let p = at(s, *d); m.in_bounds(p) && !m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint)) && !m.lots.iter().any(|l| l.residential && point_in_polygon(p, &l.outline)) && !m.trees.iter().any(|t| m.props.get(t.prop as usize).is_some_and(|q| (q.pos.x - p.x).hypot(q.pos.y - p.y) < 1.0)) }).find(|d| lanes.iter().enumerate().any(|(j, o)| j > wi && dist_to_way(at(s, *d), o) < o.width * 0.5));
            let spots: Vec<(f32, f32)> = (0..=(total / 1.0) as usize).map(|k| (k as f32, across(k as f32).unwrap_or(0.0))).collect();
            for run in spots.split(|s| s.1 <= 0.0).filter(|r| r.len() > 6) {
                let rim: Vec<Vec2> = run.iter().map(|s| at(s.0, w.width * 0.5 - 0.1)).chain(run.iter().rev().map(|s| at(s.0, s.1))).collect();
                made.push(Area::new(AreaKind::CarPark, rim));
            }
        }
    }
    m.areas.splice(0..0, made.iter().filter(|a| a.kind == AreaKind::CarPark).cloned());
    m.areas.extend(made.into_iter().filter(|a| a.kind != AreaKind::CarPark));
}

pub fn pools(m: &mut MapData) {
    let open: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Pool).map(|y| y.outline.clone()).filter(|o| { let c = plots::centroid(o); size_of(o) > PUBLIC_POOL_M2 || !m.lots.iter().any(|l| l.residential && point_in_polygon(c, &l.outline)) }).collect();
    for o in open {
        let deck = sim::map::outset(&o, POOL_DECK_M);
        if deck.iter().any(|p| !m.in_bounds(*p) || m.buildings.iter().any(|b| point_in_polygon(*p, &b.footprint))) { continue }
        let a = Area::new(AreaKind::Forecourt, deck);
        crate::parks::enclose(m, &a, 1.3, FenceMaterial::Metal);
        m.areas.push(a);
    }
}

pub fn allotments(m: &mut MapData) {
    let gardens: Vec<Area> = m.areas.iter().filter(|a| a.kind == AreaKind::Yard || a.kind.green()).cloned().chain(m.lots.iter().filter(|l| !l.residential).map(|l| Area::new(AreaKind::Yard, l.outline.clone()))).filter(|a| size_of(&a.polygon) > COLONY_M2 && !m.buildings.iter().any(|b| plots::is_home(b) && a.contains(plots::centroid(&b.footprint)))).collect();
    let first = m.fences.len();
    let mut parcels = Vec::new();
    let colony = |p: Vec2| gardens.iter().any(|g| g.contains(p));
    let mut huts: Vec<Vec<Vec2>> = m.buildings.iter().filter(|b| !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments | BuildingKind::Garage) && size(b) < HUT_M2 && colony(plots::centroid(&b.footprint))).map(|b| b.footprint.clone()).collect();
    huts.sort_by(|a, b| size_of(b).total_cmp(&size_of(a)));
    let apart = |a: &[Vec2], b: &[Vec2]| { let (p, q) = (plots::centroid(a), plots::centroid(b)); (q.x - p.x).hypot(q.y - p.y) };
    let mut own: Vec<Vec<Vec2>> = Vec::new();
    for h in &huts {
        if huts.iter().filter(|o| apart(h, o) < COLONY_REACH_M).count() > COLONY_HUTS && own.iter().all(|o| apart(h, o) > HUT_PAIR_M) { own.push(h.clone()); }
    }
    for h in &own {
        let c = plots::centroid(h);
        let lane = m.paths.iter().chain(&m.alleys).chain(&m.roads).flat_map(|w| w.points.windows(2)).min_by(|a, b| sim::map::dist_seg(c, a[0], a[1]).total_cmp(&sim::map::dist_seg(c, b[0], b[1])));
        let along = lane.map_or_else(|| sim::map::longest_edge_dir(h), |s| { let l = (s[1].x - s[0].x).hypot(s[1].y - s[0].y).max(1e-3); Vec2::new((s[1].x - s[0].x) / l, (s[1].y - s[0].y) / l) });
        let f = plots::Frame { at: c, along, out: Vec2::new(-along.y, along.x) };
        let others: Vec<&[Vec2]> = own.iter().filter(|o| { let d = apart(h, o); d > 0.01 && d < PARCEL_M * 3.0 }).map(|o| o.as_slice()).collect();
        let fits = |p: &Vec<Vec2>| { let s = plots::spots(p); s.iter().filter(|q| colony(**q)).count() * 10 >= s.len() * 8 && s.iter().all(|q| !m.lots.iter().any(|l| l.residential && point_in_polygon(*q, &l.outline))) && p.iter().chain(&s).all(|q| !m.roads.iter().any(|w| dist_to_way(*q, w) < w.outer_half()) && !m.areas.iter().any(|a| (a.kind.street() || a.kind == AreaKind::Water) && a.contains(*q))) };
        let Some(parcel) = [PARCEL_M, PARCEL_M * 0.6, PARCEL_M * 0.4].into_iter().find_map(|r| plots::plot(m, h, &f, plots::Reach { side: r, front: r, back: r }, &others).filter(&fits)) else { continue };
        let hedge = sim::map::vary(c.x, c.y, 91) % 10 < 6;
        let mut ring = parcel.clone();
        ring.push(ring[0]);
        m.fences.push(if hedge { Fence::of(ring, 1.1, FenceMaterial::Hedge) } else { Fence::of(ring, 1.0, FenceMaterial::Wood) });
        for (u, v) in [(0.0, PARCEL_M * 0.5), (0.0, -PARCEL_M * 0.5), (PARCEL_M * 0.5, 0.0), (-PARCEL_M * 0.5, 0.0)] {
            let bed = f.rect(u - 1.8, u + 1.8, v - 0.6, v + 0.6);
            let fits = bed.iter().all(|p| point_in_polygon(*p, &parcel) && dist_to_boundary(&parcel, *p) > 0.5) && !huts.iter().any(|h| bed.iter().any(|p| point_in_polygon(*p, h) || dist_to_boundary(h, *p) < 0.5));
            if fits { m.yard_objects.push(sim::map::YardObject { colour: None, surface: None, kind: YardKind::GardenBed, outline: bed, height_m: YardKind::GardenBed.default_height_m(), source: sim::map::Source::Generated }); }
        }
        parcels.push(parcel);
    }
    crate::boundaries::tidy(m, first);
    for p in parcels {
        let way = |p: Vec2| m.paths.iter().chain(&m.alleys).chain(&m.roads).map(|w| dist_to_way(p, w) - w.width * 0.5).fold(f32::MAX, f32::min);
        let mut gate = (f32::MAX, 0, 0.0);
        for (fi, f) in m.fences.iter().enumerate().skip(first) {
            let mut s = 0.0;
            for e in f.points.windows(2) {
                let l = (e[1].x - e[0].x).hypot(e[1].y - e[0].y);
                let c = Vec2::new((e[0].x + e[1].x) * 0.5, (e[0].y + e[1].y) * 0.5);
                if l > 1.8 && dist_to_boundary(&p, c) < 0.4 && way(c) < gate.0 { gate = (way(c), fi, s + l * 0.5); }
                s += l;
            }
        }
        if gate.0 < f32::MAX { crate::access::open_gate(m, gate.1, gate.2); }
    }
}

pub fn closed_off(m: &mut MapData) {
    let mut grid = m.clone();
    grid.build_index();
    let (w, h) = (m.width.floor() as usize, m.height.floor() as usize);
    if w == 0 || h == 0 { return }
    let centre = |i: usize| Vec2::new((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
    let cell = |p: Vec2| (p.y.floor() as usize).min(h - 1) * w + (p.x.floor() as usize).min(w - 1);
    let mut seen = vec![false; w * h];
    let mut stack = vec![cell(m.spawn)];
    seen[stack[0]] = true;
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        for (a, b) in [(x + 1, y), (x.wrapping_sub(1), y), (x, y + 1), (x, y.wrapping_sub(1))] {
            if a < w && b < h && !seen[b * w + a] && !grid.is_blocked(centre(b * w + a)) { seen[b * w + a] = true; stack.push(b * w + a); }
        }
    }
    let keep: Vec<bool> = m.areas.iter().map(|a| {
        if a.kind != AreaKind::Yard { return true }
        let (lo, hi) = bbox(&a.polygon);
        let (x0, y0) = (lo.x.floor().max(0.0) as usize, lo.y.floor().max(0.0) as usize);
        let (x1, y1) = ((hi.x.ceil() as usize).min(w), (hi.y.ceil() as usize).min(h));
        (y0..y1).any(|y| (x0..x1).any(|x| seen[y * w + x] && a.contains(centre(y * w + x))))
    }).collect();
    let mut k = 0;
    m.areas.retain(|_| { k += 1; keep[k - 1] });
}

pub fn clear(m: &mut MapData) {
    m.build_index();
    let streeted: Vec<bool> = m.yard_objects.iter().map(|y| y.source == sim::map::Source::Generated && matches!(y.kind, YardKind::GardenBed | YardKind::Patio | YardKind::Deck | YardKind::Porch) && y.outline.iter().any(|p| { let c = m.footing(*p).cover; matches!(c, sim::map::Cover::Sidewalk | sim::map::Cover::Footway) || c.carriageway() })).collect();
    let mut k = 0;
    m.yard_objects.retain(|_| { k += 1; !streeted[k - 1] });
    let courts: Vec<Vec<Vec2>> = m.areas.iter().filter(|a| a.kind == AreaKind::Forecourt).map(|a| a.polygon.clone()).collect();
    let on = |o: &[Vec2]| courts.iter().any(|c| o.iter().chain([&plots::centroid(o)]).any(|p| point_in_polygon(*p, c) || dist_to_boundary(c, *p) < 0.05));
    m.yard_objects.retain(|y| y.source != sim::map::Source::Generated || !matches!(y.kind, YardKind::GardenBed | YardKind::Shrub | YardKind::RaisedBed) || !on(&y.outline));
}
