use area::{Area, GroundKind, Street, StreetKind};
use sim::map::{dist_to_boundary, dist_to_way, point_in_polygon, BuildingKind, Edge, FootAccess, MapData, StreetClass, Vec2, Way};

const SAME_M: f32 = 0.6;
const BEND_M: f32 = 0.6;
const FRONTAGE_M: f32 = 40.0;
const TOWN_HOMES: f32 = 5.0;
pub const ROW_HOMES: f32 = 9.0;
const SIDE_HOMES: f32 = 1.5;
const FLANK_M: f32 = 8.0;
const NEAR_FLANK_M: f32 = 3.0;
const SIDEWALKED: f32 = 0.05;
const GUTTER_PAN_M: f32 = 0.6;
const VERGE_TREES: usize = 3;
const FENCED_M: usize = 10;
const ISLAND_REACH_M: f32 = 12.0;
const ISLAND_CELL_M: f32 = 0.25;
const ISLAND_M2: f32 = 7.0;
const OLD_YEAR: f32 = 1945.0;
const TRUNK_M: f32 = 0.7;
const ROW_REACH_M: f32 = 16.0;
const BULB_STRIP_M: f32 = 2.4;
const BULB_M: f32 = 15.0;
const STUB_REACH_M: f32 = 7.0;
const HEAD_REACH_M: f32 = 14.0;

fn v(p: area::Vec2) -> Vec2 {
    Vec2::new(p.x, p.y)
}

pub fn same(a: Vec2, b: Vec2) -> bool {
    (a.x - b.x).hypot(a.y - b.y) < SAME_M
}

fn median(v: &mut [f32]) -> Option<f32> {
    v.sort_by(f32::total_cmp);
    v.get(v.len() / 2).copied()
}

pub fn america(m: &MapData) -> bool {
    matches!(m.country.as_str(), "US" | "CA") || m.region.starts_with("na")
}

fn wide(m: &MapData) -> bool {
    america(m) || matches!(m.country.as_str(), "AU" | "NZ") || m.region.starts_with("au")
}

pub fn import(a: &Area, m: &mut MapData) {
    let mut kinds: Vec<(StreetKind, Vec<Way>)> = [StreetKind::Road, StreetKind::Service, StreetKind::Alley, StreetKind::Path, StreetKind::Steps, StreetKind::Rail].map(|k| (k, Vec::new())).into();
    for s in a.streets.iter().filter(|s| s.line.len() > 1) {
        let mut w = Way::new(s.line.iter().map(|&p| v(p)).collect(), s.width_m.filter(|w| w.is_finite() && *w > 0.0).unwrap_or(0.0));
        let street = matches!(s.kind, StreetKind::Road | StreetKind::Service | StreetKind::Alley);
        let walk = Edge { kerb_m: 0.0, verge_m: s.verge_m.unwrap_or(0.0), walk_m: s.sidewalk_m.filter(|_| street).unwrap_or(0.0) };
        w.edges = [area::Sides::Right, area::Sides::Left].map(|other| if s.sidewalk_sides == other { Edge::default() } else { walk });
        w.class = s.class;
        w.steps = s.kind == StreetKind::Steps;
        w.service = s.kind == StreetKind::Service;
        w.lit = s.lit == Some(true);
        w.unlit = s.lit == Some(false);
        w.unpaved = !s.paved;
        w.deck_elevation_m = s.deck_elevation_m;
        w.bridge = s.bridge;
        w.foot_access = s.foot_access;
        w.name = s.name.clone();
        w.surface = s.surface;
        w.sidewalk_surface = s.sidewalk_surface;
        w.sidewalk_modelled = s.sidewalk_modelled;
        w.oneway = s.oneway;
        w.lanes = s.lanes;
        w.center_marking = s.center_marking;
        w.cycle_lane_sides = s.cycle_lane_sides;
        w.parking_left = s.parking_left;
        w.parking_right = s.parking_right;
        if w.width == 0.0 && !street { w.width = path_width(a, s); }
        kinds.iter_mut().find(|(k, _)| *k == s.kind).unwrap().1.push(w);
    }
    let ends: Vec<Vec2> = kinds.iter().flat_map(|(_, ways)| ways.iter().flat_map(|w| w.points.iter().copied())).collect();
    for (kind, ways) in kinds {
        let ways = join(ways);
        let target = match kind { StreetKind::Road | StreetKind::Service => &mut m.roads, StreetKind::Alley => &mut m.alleys, StreetKind::Path | StreetKind::Steps => &mut m.paths, StreetKind::Rail => &mut m.railways };
        target.extend(ways.into_iter().map(|w| round(w, &ends)));
    }
}

fn path_width(a: &Area, s: &Street) -> f32 {
    let public = |w: &Street| !matches!(w.foot_access, Some(area::FootAccess::Private | area::FootAccess::Destination | area::FootAccess::No));
    let c = area::geom::centroid(&s.line);
    let mut peers: Vec<f32> = a.streets.iter().filter(|w| w.kind == s.kind && w.paved == s.paved && public(w) == public(s) && area::geom::dist_to_line(c, &w.line) < 150.0).filter_map(|w| w.width_m.filter(|v| v.is_finite() && *v > 0.0)).collect();
    if peers.len() >= 3 { if let Some(w) = median(&mut peers) { return w } }
    match s.kind { StreetKind::Rail => 4.0, _ if !s.paved => 1.2, _ if public(s) => 1.8, _ => 1.5 }
}

fn join(mut ways: Vec<Way>) -> Vec<Way> {
    let touching = |ways: &[Way], p: Vec2| ways.iter().map(|w| w.points.iter().filter(|q| same(**q, p)).count()).sum::<usize>();
    let alike = |a: &Way, b: &Way| {
        a.bridge == b.bridge && a.deck_elevation_m.is_none() && b.deck_elevation_m.is_none() && a.unpaved == b.unpaved && a.oneway == b.oneway && a.surface == b.surface && a.steps == b.steps && (a.class == b.class || a.class.is_none() || b.class.is_none())
            && (a.width == b.width || a.width == 0.0 || b.width == 0.0) && (a.name == b.name || a.name.is_none() || b.name.is_none())
    };
    'again: loop {
        for i in 0..ways.len() {
            for j in 0..ways.len() {
                if i == j || !alike(&ways[i], &ways[j]) { continue }
                let end = ways[i].points[ways[i].points.len() - 1];
                let (first, last) = (ways[j].points[0], ways[j].points[ways[j].points.len() - 1]);
                let turned = same(end, last) && ways[j].oneway != Some(true);
                if !(same(end, first) || turned) || touching(&ways, end) != 2 { continue }
                let mut b = ways[j].clone();
                if !same(end, first) { reverse(&mut b); }
                let len = |w: &Way| w.along_to(w.points.len() - 1);
                let mut out = if len(&ways[i]) >= len(&b) { ways[i].clone() } else { b.clone() };
                out.points = ways[i].points.iter().chain(&b.points[1..]).copied().collect();
                out.name = out.name.or_else(|| ways[i].name.clone()).or(b.name);
                out.width = ways[i].width.max(b.width);
                out.class = out.class.or(b.class);
                out.sidewalk_surface = out.sidewalk_surface.or(b.sidewalk_surface);
                out.sidewalk_modelled = ways[i].sidewalk_modelled || b.sidewalk_modelled;
                out.edges = [0, 1].map(|k| ways[i].edges[k].max(b.edges[k]));
                ways[i] = out;
                ways.remove(j);
                continue 'again;
            }
        }
        return ways;
    }
}

fn reverse(w: &mut Way) {
    w.points.reverse();
    std::mem::swap(&mut w.parking_left, &mut w.parking_right);
    w.edges.swap(0, 1);
    w.cycle_lane_sides = w.cycle_lane_sides.map(|s| match s { area::Sides::Left => area::Sides::Right, area::Sides::Right => area::Sides::Left, s => s });
}

fn round(mut w: Way, nodes: &[Vec2]) -> Way {
    if w.is_bridge() { return w }
    let p = std::mem::take(&mut w.points);
    for i in 0..p.len() {
        let bend = (i > 0 && i + 1 < p.len() && nodes.iter().filter(|q| same(**q, p[i])).count() == 1).then(|| {
            let (a, b) = ((p[i].x - p[i - 1].x, p[i].y - p[i - 1].y), (p[i + 1].x - p[i].x, p[i + 1].y - p[i].y));
            let (la, lb) = (a.0.hypot(a.1).max(1e-3), b.0.hypot(b.1).max(1e-3));
            let turn = (a.0 * b.1 - a.1 * b.0).atan2(a.0 * b.0 + a.1 * b.1).abs();
            let t = (BEND_M / (turn * 0.25).tan().max(1e-3)).min(0.45 * la).min(0.45 * lb);
            (turn, Vec2::new(p[i].x - a.0 / la * t, p[i].y - a.1 / la * t), Vec2::new(p[i].x + b.0 / lb * t, p[i].y + b.1 / lb * t))
        });
        match bend.filter(|b| (0.05..2.0).contains(&b.0)) {
            Some((turn, a, b)) => {
                let n = (turn / 0.12).ceil().clamp(2.0, 8.0) as usize;
                for k in 0..=n {
                    let t = k as f32 / n as f32;
                    let (u, s, r) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t);
                    w.points.push(Vec2::new(a.x * u + p[i].x * s + b.x * r, a.y * u + p[i].y * s + b.y * r));
                }
            }
            None => w.points.push(p[i]),
        }
    }
    w
}

pub fn homes_along(m: &MapData) -> Vec<f32> {
    let mut homes = vec![0.0; m.roads.len()];
    for b in m.buildings.iter().filter(|b| !matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage | BuildingKind::Greenhouse)) {
        let near = m.roads.iter().enumerate().filter(|(_, w)| !w.service).map(|(i, w)| (i, b.footprint.iter().map(|p| dist_to_way(*p, w)).fold(f32::MAX, f32::min))).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = near.filter(|n| n.1 < FRONTAGE_M) { homes[i] += if b.kind == BuildingKind::Apartments { 3.0 } else { 1.0 }; }
    }
    homes
}

pub fn kit(w: &Way, left: bool) -> f32 {
    let e = w.edge(left);
    w.width * 0.5 + if e.walk_m <= 0.0 { 0.75 } else if e.verge_m >= 0.8 { e.verge_m * 0.5 } else if e.walk_m >= 1.6 { 0.35 } else { e.reach() + 0.35 }
}

fn over(w: &Way, p: Vec2, slack: f32) -> bool {
    let reach = w.width * 0.5 + slack;
    let far = |q: Vec2| (q.x - p.x).hypot(q.y - p.y);
    if dist_to_way(p, w) > reach.max(w.turn_start_m).max(w.turn_end_m) { return false }
    let (first, last) = (w.points[0], w.points[w.points.len() - 1]);
    far(first) <= w.turn_start_m + slack && w.turn_start_m > 0.0 || far(last) <= w.turn_end_m + slack && w.turn_end_m > 0.0
        || beside(w, p).any(|(off, _)| off.abs() <= reach) || w.points[1..w.points.len() - 1].iter().any(|q| far(*q) <= reach)
}

pub fn on_carriage(m: &MapData, p: Vec2, slack: f32) -> bool {
    m.roads.iter().chain(&m.alleys).any(|w| w.drawn && over(w, p, slack))
        || m.areas.iter().any(|a| a.kind.carriage() && a.kind != sim::map::AreaKind::Cycleway && (a.contains(p) || slack > 0.0 && a.edge_distance(p) <= slack))
}

pub fn within(w: &Way, p: Vec2) -> bool {
    let d = dist_to_way(p, w);
    d <= w.width * 0.5 || d <= w.outer_half() && beside(w, p).any(|(off, _)| off.abs() <= w.width * 0.5 + w.edge(off > 0.0).reach())
}

pub fn on_street(m: &MapData, p: Vec2) -> bool {
    m.roads.iter().chain(&m.alleys).any(|w| w.drawn && within(w, p))
        || m.paths.iter().any(|w| w.drawn && w.foot_access != Some(FootAccess::Private) && dist_to_way(p, w) <= w.width * 0.5)
        || m.areas.iter().any(|a| a.kind.street() && a.contains(p))
}

pub fn in_walk(w: &Way, p: Vec2) -> bool {
    beside(w, p).any(|(off, _)| {
        let (e, d) = (w.edge(off > 0.0), off.abs() - w.width * 0.5);
        e.walk_m > 0.0 && d > e.verge_m + 0.4 && d < e.reach() - 0.1
    })
}

pub fn at_edge(m: &MapData, p: Vec2) -> bool {
    p.x < 3.0 || p.y < 3.0 || p.x > m.width - 3.0 || p.y > m.height - 3.0
}

fn right_of_way(m: &MapData, w: &Way, surveyed: usize, sides: &[f32]) -> Option<f32> {
    let total = w.along_to(w.points.len() - 1);
    let (mut hits, mut tries) = (Vec::new(), 0);
    let mut s = 4.0;
    while s < total - 4.0 {
        let (p, u) = w.at(s);
        for &side in sides {
            tries += 1;
            let mut d = 1.0;
            while d < ROW_REACH_M {
                let q = Vec2::new(p.x - u.y * side * d, p.y + u.x * side * d);
                if m.lots[..surveyed].iter().any(|l| point_in_polygon(q, &l.outline)) {
                    if d > 2.5 { hits.push(d); }
                    break;
                }
                d += 0.5;
            }
        }
        s += 6.0;
    }
    if hits.len() * 2 < tries { return None }
    median(&mut hits)
}

fn beside<'a>(w: &'a Way, p: Vec2) -> impl Iterator<Item = (f32, Vec2)> + 'a {
    w.points.windows(2).filter_map(move |s| {
        let (dx, dy) = (s[1].x - s[0].x, s[1].y - s[0].y);
        let l = dx.hypot(dy).max(1e-3);
        let u = Vec2::new(dx / l, dy / l);
        let t = (p.x - s[0].x) * u.x + (p.y - s[0].y) * u.y;
        (-0.5..=l + 0.5).contains(&t).then(|| ((p.y - s[0].y) * u.x - (p.x - s[0].x) * u.y, u))
    })
}

fn sidewalkish(q: &Way) -> bool {
    !q.steps && !q.is_bridge() && !matches!(q.foot_access, Some(FootAccess::Private | FootAccess::No)) && matches!(q.class, None | Some(StreetClass::Sidewalk | StreetClass::Footway | StreetClass::Cycleway))
}

fn flank(m: &MapData, w: &Way, left: bool, far: bool) -> Option<(f32, f32)> {
    let total = w.along_to(w.points.len() - 1);
    let (mut offs, mut widths, mut n, mut sure) = (Vec::new(), Vec::new(), 0, 0);
    let reach = |q: &Way| if far || q.class == Some(StreetClass::Sidewalk) || !america(m) { FLANK_M } else { NEAR_FLANK_M };
    let mut s = 2.0;
    while s < total {
        let (p, u) = w.at(s);
        n += 1;
        s += 3.0;
        let hit = m.paths.iter().filter(|q| sidewalkish(q)).flat_map(|q| q.points.windows(2).map(move |g| (q, g))).filter_map(|(q, g)| {
            let (dx, dy) = (g[1].x - g[0].x, g[1].y - g[0].y);
            let l = dx.hypot(dy).max(1e-3);
            let across = u.x * dy - u.y * dx;
            if (dx * u.x + dy * u.y).abs() / l < 0.93 { return None }
            let t = (-(g[0].x - p.x) * u.x - (g[0].y - p.y) * u.y) / (dx * u.x + dy * u.y);
            let off = (g[0].y - p.y) * u.x - (g[0].x - p.x) * u.y + across * t;
            ((0.0..=1.0).contains(&t) && (off > 0.0) == left && off.abs() > 2.0 && off.abs() < w.width.max(6.0) * 0.5 + reach(q)).then_some((off.abs(), q))
        }).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((off, q)) = hit else { continue };
        offs.push(off);
        widths.push(q.width);
        sure += usize::from(q.class == Some(StreetClass::Sidewalk));
    }
    let seen = offs.len();
    (seen * 10 >= n * if sure * 2 > seen { 3 } else { 6 }).then(|| Some((median(&mut offs)?, median(&mut widths)?))).flatten()
}

fn absorb(m: &mut MapData) {
    const PIECE_M: f32 = 1.0;
    let roads: Vec<Way> = m.roads.iter().filter(|w| w.walked()).cloned().collect();
    let within = |a: Vec2, b: Vec2| {
        let l = (b.x - a.x).hypot(b.y - a.y).max(1e-3);
        let p = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        roads.iter().any(|w| beside(w, p).any(|(off, u)| {
            let e = w.edge(off > 0.0);
            let d = off.abs() - w.width * 0.5;
            e.walk_m > 0.0 && ((b.x - a.x) * u.x + (b.y - a.y) * u.y).abs() / l > 0.85 && d > e.verge_m - 1.6 && d < e.reach() + 1.8
        }))
    };
    let paths = std::mem::take(&mut m.paths);
    for w in paths {
        if !sidewalkish(&w) { m.paths.push(w); continue }
        let mut pieces: Vec<Vec2> = vec![w.points[0]];
        for g in w.points.windows(2) {
            let n = ((g[1].x - g[0].x).hypot(g[1].y - g[0].y) / PIECE_M).ceil().max(1.0) as usize;
            pieces.extend((1..=n).map(|k| Vec2::new((g[0].x + (g[1].x - g[0].x) * k as f32 / n as f32).clamp(0.0, m.width), (g[0].y + (g[1].y - g[0].y) * k as f32 / n as f32).clamp(0.0, m.height))));
        }
        let mut run: Vec<Vec2> = Vec::new();
        let mut out: Vec<Vec<Vec2>> = Vec::new();
        for g in pieces.windows(2) {
            if within(g[0], g[1]) { if run.len() > 1 { out.push(std::mem::take(&mut run)); } run.clear(); continue }
            if run.is_empty() { run.push(g[0]); }
            run.push(g[1]);
        }
        if run.len() > 1 { out.push(run); }
        let length = |r: &[Vec2]| r.windows(2).map(|s| (s[1].x - s[0].x).hypot(s[1].y - s[0].y)).sum::<f32>();
        for r in out.into_iter().filter(|r| length(r) > 1.5) { m.paths.push(Way { points: simplify(r, 0.02), ..w.clone() }); }
    }
}

pub fn simplify(points: Vec<Vec2>, tolerance: f32) -> Vec<Vec2> {
    if points.len() < 3 { return points }
    let mut keep = vec![false; points.len()];
    let last = points.len() - 1;
    (keep[0], keep[last]) = (true, true);
    let mut stack = vec![(0, last)];
    while let Some((i, j)) = stack.pop() {
        let far = (i + 1..j).map(|k| (k, sim::map::dist_seg(points[k], points[i], points[j]))).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((k, _)) = far.filter(|f| f.1 > tolerance) { keep[k] = true; stack.extend([(i, k), (k, j)]); }
    }
    points.into_iter().zip(keep).filter(|p| p.1).map(|p| p.0).collect()
}

pub fn fronting(m: &MapData, w: &Way, left: bool) -> f32 {
    let len = w.along_to(w.points.len() - 1).max(20.0);
    let n: f32 = m.buildings.iter().filter(|b| !crate::plots::outbuilding(b)).filter(|b| {
        let c = crate::plots::centroid(&b.footprint);
        b.footprint.iter().map(|p| dist_to_way(*p, w)).fold(f32::MAX, f32::min) < 22.0 && beside(w, c).map(|o| o.0).min_by(|a, b| a.abs().total_cmp(&b.abs())).is_some_and(|off| (off > 0.0) == left)
    }).map(|b| if b.kind == BuildingKind::House { 1.0 } else { 3.0 }).sum();
    n / len * 100.0
}

pub fn drawn(a: &Area, m: &mut MapData) {
    if !a.known.street_surfaces { return }
    let areas: Vec<&sim::map::Area> = m.areas.iter().filter(|a| a.kind.street() || a.kind.lot()).collect();
    let recorded = |w: &Way| {
        let total = w.along_to(w.points.len() - 1);
        let n = (total / 2.0).ceil().max(1.0) as usize;
        let hits = (0..n).filter(|k| { let (p, _) = w.at(total * (*k as f32 + 0.5) / n as f32); areas.iter().any(|a| a.contains(p)) }).count();
        hits * 2 < n || w.is_bridge()
    };
    let flags: Vec<Vec<bool>> = [&m.roads, &m.alleys, &m.paths].map(|ws| ws.iter().map(recorded).collect()).into();
    for (ws, f) in [&mut m.roads, &mut m.alleys, &mut m.paths].into_iter().zip(flags) { for (w, d) in ws.iter_mut().zip(f) { w.drawn = d; } }
}

pub fn sidewalked(m: &MapData) -> bool {
    let long = |ws: &mut dyn Iterator<Item = &Way>| ws.map(|w| w.along_to(w.points.len() - 1)).sum::<f32>();
    long(&mut m.paths.iter().filter(|w| w.class == Some(StreetClass::Sidewalk))) > SIDEWALKED * long(&mut m.roads.iter().filter(|w| !w.service))
}

pub fn kerb_height(m: &MapData) -> f32 {
    match m.country.as_str() { "GB" | "IE" | "NL" | "BE" => 0.1, "DE" | "AT" | "CH" | "FR" => 0.11, _ => 0.13 }
}

fn usual_walk(m: &MapData) -> f32 {
    match m.country.as_str() { "GB" | "IE" | "NL" | "BE" => 1.8, "DE" | "AT" => 2.0, _ => 1.5 }
}

fn carriageway(m: &MapData, i: usize, surveyed: usize, trees: &[Vec2], density: f32, flanks: [Option<(f32, f32)>; 2]) -> f32 {
    let w = &m.roads[i];
    let named: Vec<&Way> = m.roads.iter().filter(|o| o.name.is_some() && o.name == w.name).collect();
    if w.width > 0.0 { return w.width }
    if let Some(v) = median(&mut named.iter().map(|o| o.width).filter(|v| *v > 0.0).collect::<Vec<_>>()) { return v }
    let (na, wide) = (america(m), wide(m));
    let lanes = w.lanes.unwrap_or(if w.oneway == Some(true) { 1 } else { 2 }).clamp(1, 8) as f32;
    let parking: f32 = [w.parking_left, w.parking_right].into_iter().flatten().map(sim::map::parking_depth).sum();
    let town = density >= TOWN_HOMES;
    let usual = match (w.service || w.unpaved, w.oneway == Some(true)) {
        (true, _) => return 4.0,
        _ if w.class == Some(StreetClass::Motorway) => return lanes * 3.6 + 2.0,
        (_, true) => (lanes * 3.2).max(if wide { 5.5 } else { 3.6 }) + parking,
        _ if wide => (lanes * 3.2).max(if town { 8.6 } else { 7.2 }) + parking,
        _ => (lanes * 2.75).max(if town { 5.5 } else { 4.8 }) + parking,
    };
    if let Some(off) = flanks.into_iter().flatten().map(|f| f.0 - f.1 * 0.5).min_by(f32::total_cmp) { return usual.min(2.0 * (off - if na { 0.9 } else { 0.0 })).max(4.5) }
    let width = match right_of_way(m, w, surveyed, &[1.0, -1.0]) {
        Some(r) if wide => (2.0 * (r - 2.7)).clamp(usual.min(7.0), usual.max(9.6)),
        Some(r) => usual.min(2.0 * (r - usual_walk(m))).max(3.0),
        None => usual,
    };
    let mut trunks: Vec<f32> = trees.iter().map(|p| dist_to_way(*p, w)).filter(|d| (2.4..width * 0.5 + 0.6).contains(d)).collect();
    trunks.sort_by(f32::total_cmp);
    if trunks.len() < 3 { width } else { width.min(2.0 * (trunks[trunks.len() / 4] - TRUNK_M)).max(5.0_f32.min(width)) }
}

pub fn islands(m: &mut MapData) {
    m.build_index();
    let nodes: Vec<Vec2> = {
        let mut seen: Vec<Vec2> = Vec::new();
        for (i, w) in m.roads.iter().enumerate().filter(|(_, w)| w.drawn && !w.is_bridge()) {
            for p in &w.points {
                if m.roads.iter().enumerate().any(|(j, o)| j != i && dist_to_way(*p, o) < SAME_M) && !seen.iter().any(|q| (q.x - p.x).hypot(q.y - p.y) < ISLAND_REACH_M * 0.5) { seen.push(*p); }
            }
        }
        seen
    };
    let n = (2.0 * ISLAND_REACH_M / ISLAND_CELL_M) as i32;
    let found: Vec<Vec<Vec<Vec2>>> = crate::par::map(&nodes, |c| {
        let at = |x: i32, y: i32| Vec2::new(c.x - ISLAND_REACH_M + (x as f32 + 0.5) * ISLAND_CELL_M, c.y - ISLAND_REACH_M + (y as f32 + 0.5) * ISLAND_CELL_M);
        let open: Vec<bool> = (0..n * n).map(|i| !m.footing(at(i % n, i / n)).cover.carriageway()).collect();
        let mut done = vec![false; open.len()];
        let mut out = Vec::new();
        for start in 0..n * n {
            if !open[start as usize] || done[start as usize] { continue }
            let (mut stack, mut cells, mut closed) = (vec![start], Vec::new(), true);
            done[start as usize] = true;
            while let Some(i) = stack.pop() {
                let (x, y) = (i % n, i / n);
                cells.push(at(x, y));
                closed &= x > 0 && y > 0 && x + 1 < n && y + 1 < n;
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (a, b) = (x + dx, y + dy);
                    let j = (b * n + a) as usize;
                    if a >= 0 && b >= 0 && a < n && b < n && open[j] && !done[j] { done[j] = true; stack.push(b * n + a); }
                }
            }
            if closed && cells.len() as f32 * ISLAND_CELL_M * ISLAND_CELL_M < ISLAND_M2 {
                let mut corners: Vec<Vec2> = cells.iter().flat_map(|p| [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(a, b)| Vec2::new(p.x + a * ISLAND_CELL_M, p.y + b * ISLAND_CELL_M))).collect();
                out.push(crate::paving::hull(&mut corners));
            }
        }
        out
    });
    let filled: Vec<sim::map::Area> = found.into_iter().flatten().filter(|p| p.len() > 2 && p.iter().all(|q| m.in_bounds(*q))).map(|p| sim::map::Area::new(sim::map::AreaKind::Carriageway, p)).collect();
    m.areas.extend(filled);
}

pub fn old(m: &MapData) -> bool {
    let mut years: Vec<f32> = m.lots.iter().map(|l| l.year_built as f32).filter(|y| *y > 0.0).collect();
    median(&mut years).is_some_and(|y| y < OLD_YEAR)
}

pub fn sections(a: &Area, m: &mut MapData) {
    let surveyed = crate::surveyed_lots(a);
    let homes = homes_along(m);
    let lengths: Vec<f32> = m.roads.iter().map(|w| w.along_to(w.points.len() - 1)).collect();
    let group = |m: &MapData, i: usize| -> Vec<usize> { (0..m.roads.len()).filter(|&j| j == i || m.roads[i].name.is_some() && m.roads[i].name == m.roads[j].name).collect() };
    let density: Vec<f32> = (0..m.roads.len()).map(|i| { let g = group(m, i); g.iter().map(|&j| homes[j]).sum::<f32>() / g.iter().map(|&j| lengths[j]).sum::<f32>().max(20.0) * 100.0 }).collect();
    let trees: Vec<Vec2> = a.trees.iter().chain(a.properties.iter().flat_map(|p| &p.yard.trees)).map(|t| v(t.position)).collect();
    let (na, kerb) = (america(m), kerb_height(m));
    m.kerb_m = kerb;
    let sidewalked = sidewalked(m);
    for w in m.roads.iter_mut().filter(|_| na && !sidewalked) {
        if w.sidewalk_modelled { continue }
        for k in 0..2 {
            if w.edges[k].walk_m <= 0.0 || w.edges[k].verge_m >= 0.3 { continue }
            w.edges[k] = Edge::default();
            if w.width > 0.0 { w.width += GUTTER_PAN_M; }
        }
    }
    let flanks: Vec<[Option<(f32, f32)>; 2]> = m.roads.iter().map(|w| if w.service { [None, None] } else { [flank(m, w, true, false), flank(m, w, false, false)] }).collect();
    let widths: Vec<f32> = (0..m.roads.len()).map(|i| carriageway(m, i, surveyed, &trees, density[i], flanks[i])).collect();
    for (w, width) in m.roads.iter_mut().zip(widths) { w.width = width; }
    let public: Vec<usize> = (0..m.roads.len()).filter(|&i| !m.roads[i].service && m.roads[i].class != Some(StreetClass::Motorway)).collect();
    let walked: f32 = public.iter().filter(|&&i| m.roads[i].walked() || flanks[i].iter().any(Option::is_some)).map(|&i| lengths[i]).sum();
    let walks_usual = walked > 0.35 * public.iter().map(|&i| lengths[i]).sum::<f32>();
    let old = old(m);
    let built_up = homes.iter().sum::<f32>() > 0.02 * public.iter().map(|&i| lengths[i]).sum::<f32>();
    let fenced: Vec<Vec2> = a.barriers.iter().filter(|b| crate::import::mapped(b)).flat_map(|b| b.line.windows(2)).flat_map(|s| {
        let n = (s[1].x - s[0].x).hypot(s[1].y - s[0].y).ceil().max(1.0);
        (0..n as usize).map(move |k| { let t = (k as f32 + 0.5) / n; Vec2::new(s[0].x + (s[1].x - s[0].x) * t, s[0].y + (s[1].y - s[0].y) * t) })
    }).collect();
    let shared = |w: &Way| w.class == Some(StreetClass::LivingStreet) && m.country != "FR";
    let edges: Vec<[Edge; 2]> = (0..m.roads.len()).map(|i| {
        let w = &m.roads[i];
        let half = w.width * 0.5;
        let plain = w.service || w.unpaved || matches!(w.class, Some(StreetClass::Motorway | StreetClass::Track));
        let seen: Vec<Edge> = group(m, i).iter().flat_map(|&j| m.roads[j].edges).filter(|e| e.walk_m > 0.0).collect();
        let walk = median(&mut seen.iter().map(|e| e.walk_m).collect::<Vec<_>>()).unwrap_or(usual_walk(m)).clamp(1.2, 3.5);
        let town = density[i] >= TOWN_HOMES || !na && density[i] >= 2.0;
        let row = |left: bool| right_of_way(m, w, surveyed, &[if left { 1.0 } else { -1.0 }]).or_else(|| right_of_way(m, w, surveyed, &[1.0, -1.0]));
        let room = |left: bool| m.buildings.iter().flat_map(|b| &b.footprint).filter_map(|p| beside(w, *p).map(|o| o.0).filter(|o| (*o > 0.0) == left).map(f32::abs).min_by(f32::total_cmp)).fold(f32::MAX, f32::min) - half;
        let room = |left: bool| {
            let mut kept: Vec<f32> = fenced.iter().filter_map(|p| beside(w, *p).map(|o| o.0).filter(|o| (*o > 0.0) == left).map(|o| o.abs() - half).min_by(f32::total_cmp)).filter(|d| (0.9..5.0).contains(d)).collect();
            kept.sort_by(f32::total_cmp);
            room(left).min(if kept.len() < FENCED_M { f32::MAX } else { kept[kept.len() / 10] + 0.1 })
        };
        let verge = |left: bool| {
            let mut trunks: Vec<f32> = trees.iter().filter_map(|p| beside(w, *p).map(|o| o.0).filter(|o| (*o > 0.0) == left).map(|o| o.abs() - half).min_by(f32::total_cmp)).filter(|d| (0.4..2.6).contains(d)).collect();
            let v = match (row(left), seen.iter().map(|e| e.verge_m).fold(0.0, f32::max)) {
                (Some(r), seen) if r - half - walk > 0.6 => (r - half - walk - 0.15).clamp(0.0, 3.0).max(if r > 5.0 { 0.0 } else { seen }),
                (_, seen) if seen > 0.0 => seen,
                _ if trunks.len() >= VERGE_TREES && trunks.len() as f32 > lengths[i] / 50.0 => (2.0 * median(&mut trunks).unwrap_or(0.0)).clamp(1.0, 2.6),
                _ => 0.0,
            }.min(room(left) - walk - 0.3);
            if v < if m.country == "FR" { 1.4 } else { 0.6 } { 0.0 } else { v }
        };
        [true, false].map(|left| {
            let e = w.edge(left);
            let fronts = fronting(m, w, left);
            let fronted = fronts >= SIDE_HOMES;
            let default = !plain && if w.sidewalk_modelled && e.walk_m <= 0.0 {
                fronts >= ROW_HOMES
            } else if na {
                fronted && (sidewalked || old || density[i] >= 2.0 * ROW_HOMES || fronts >= ROW_HOMES)
            } else {
                town && (fronted || walks_usual || built_up) || fronts >= SIDE_HOMES * 2.0
            };
            let kerb_m = if !plain && !shared(w) && (built_up && (wide(m) || density[i] >= 2.0) || e.walk_m > 0.0 || default) { kerb } else { 0.0 };
            match flanks[i][usize::from(!left)] {
                Some((off, width)) if !plain => {
                    let width = width.clamp(1.4, 3.0);
                    let verge_m = off - width * 0.5 - half;
                    let kerb_m = if shared(w) { 0.0 } else { kerb };
                    if verge_m < if m.country == "FR" { 1.4 } else { 0.6 } { Edge { kerb_m, verge_m: 0.0, walk_m: (verge_m + width).clamp(1.3, 3.5) } } else { Edge { kerb_m, verge_m, walk_m: width } }
                }
                _ if plain => Edge::default(),
                _ if e.walk_m <= 0.0 && flank(m, w, left, true).is_some() => Edge { kerb_m, ..Edge::default() },
                _ if e.walk_m > 0.0 || default => Edge { kerb_m, verge_m: verge(left), walk_m: walk.min((room(left) - 0.1).max(0.9)) },
                _ => Edge { kerb_m, ..Edge::default() },
            }
        })
    }).collect();
    for (w, edges) in m.roads.iter_mut().zip(edges) {
        w.edges = edges;
        let through = [w.points[0], w.points[w.points.len() - 1]].iter().any(|p| p.x < 3.0 || p.y < 3.0 || p.x > m.width - 3.0 || p.y > m.height - 3.0);
        let major = matches!(w.class, Some(StreetClass::Arterial | StreetClass::Collector));
        w.center_marking = w.center_marking.or_else(|| (!w.service && w.oneway != Some(true)).then(|| (major || through && !na) && w.width >= if na { 6.6 } else { 5.8 }));
    }
    for w in &mut m.alleys {
        if w.width == 0.0 { w.width = 3.0; }
        w.edges = Default::default();
    }
    for w in m.paths.iter_mut().chain(&mut m.railways) { w.edges = Default::default(); }
    absorb(m);
    join_paths(m);
    turning_heads(a, m);
}

fn join_paths(m: &mut MapData) {
    for i in 0..m.paths.len() {
        for end in [0, m.paths[i].points.len() - 1] {
            let w = &m.paths[i];
            let p = w.points[end];
            let near = |o: &Way| dist_to_way(p, o) - o.outer_half();
            if at_edge(m, p) || w.is_bridge() || w.foot_access == Some(FootAccess::Private) { continue }
            let others = || m.paths.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, o)| o).chain(&m.roads).chain(&m.alleys);
            if others().any(|o| near(o) < 0.6) || m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, p) < 2.0) || m.areas.iter().any(|a| a.kind.street() && a.edge_distance(p) < 1.0) { continue }
            let onto = others().filter(|o| near(o) < STUB_REACH_M).flat_map(|o| o.points.windows(2)).map(|s| sim::map::nearest_on_boundary(&[s[0], s[1], s[0]], p).0).min_by(|a, b| (a.x - p.x).hypot(a.y - p.y).total_cmp(&(b.x - p.x).hypot(b.y - p.y)));
            let Some(q) = onto else { continue };
            let at = |t: f32| Vec2::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t);
            if (1..=10).any(|k| { let c = at(k as f32 / 10.0); m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, c) < 0.8 || point_in_polygon(c, &b.footprint)) || m.lots.iter().any(|l| l.residential && point_in_polygon(c, &l.outline)) || m.areas.iter().any(|a| a.kind == sim::map::AreaKind::Water && a.contains(c)) || m.railways.iter().any(|r| dist_to_way(c, r) < 5.0) }) { continue }
            let points = &mut m.paths[i].points;
            if end == 0 { points.insert(0, q) } else { points.push(q) }
        }
    }
}

fn turning_heads(a: &Area, m: &mut MapData) {
    let paved: Vec<Vec<Vec2>> = a.ground.iter().filter(|g| g.kind == GroundKind::Paved).map(|g| g.outline.iter().map(|&p| v(p)).collect()).collect();
    let homes = homes_along(m);
    let circles: Vec<Vec2> = a.fixtures.iter().filter(|f| f.kind == area::FixtureKind::TurningCircle).map(|f| v(f.position)).collect();
    for i in 0..m.roads.len() {
        let w = &m.roads[i];
        let mapped = |p: Vec2| circles.iter().any(|c| (c.x - p.x).hypot(c.y - p.y) < HEAD_REACH_M);
        if w.service || w.unpaved || homes[i] < 3.0 && ![w.points[0], w.points[w.points.len() - 1]].into_iter().any(mapped) { continue }
        for end in [0, w.points.len() - 1] {
            let w = &m.roads[i];
            let p = w.points[end];
            if at_edge(m, p) || m.roads.iter().chain(&m.alleys).enumerate().any(|(j, o)| j != i && dist_to_way(p, o) < o.width * 0.5 + 1.0) || m.roads[i].points.iter().enumerate().any(|(k, q)| k != end && same(*q, p)) { continue }
            let lots = |p: Vec2| m.lots[..crate::surveyed_lots(a)].iter().map(|l| dist_to_boundary(&l.outline, p)).fold(f32::MAX, f32::min);
            let cell = 1.0;
            let n = HEAD_REACH_M as i32;
            let spread = (-n..=n).flat_map(|x| (-n..=n).map(move |y| (x, y))).filter(|(x, y)| ((x * x + y * y) as f32).sqrt() <= HEAD_REACH_M)
                .filter(|&(x, y)| { let q = Vec2::new(p.x + x as f32 * cell, p.y + y as f32 * cell); dist_to_way(q, w) <= w.width * 0.5 || paved.iter().any(|o| point_in_polygon(q, o)) }).count() as f32;
            let q = w.points[if end == 0 { 1 } else { end - 1 }];
            let bulb = if wide(m) { (-12..=12).flat_map(|x| (-12..=12).map(move |y| Vec2::new(x as f32, y as f32))).filter(|d| d.x * (p.x - q.x) + d.y * (p.y - q.y) >= 0.0).map(|d| Vec2::new(p.x + d.x, p.y + d.y))
                .filter(|c| m.in_bounds(*c) && !m.lots[..crate::surveyed_lots(a)].iter().any(|l| point_in_polygon(*c, &l.outline)))
                .map(|c| (lots(c) - BULB_STRIP_M, c)).filter(|(r, _)| (w.width * 0.5 + 0.8..BULB_M).contains(r)).max_by(|a, b| a.0.total_cmp(&b.0)) } else { None };
            if let Some((r, c)) = bulb {
                let w = &mut m.roads[i];
                if (c.x - p.x).hypot(c.y - p.y) > 1.0 { w.points.insert(if end == 0 { 0 } else { end + 1 }, c); }
                if end == 0 { w.turn_start_m = r } else { w.turn_end_m = r }
                continue
            }
            let seen = (spread / std::f32::consts::PI).sqrt();
            let usual = if wide(m) { 9.5 } else { 5.5 };
            let walls = m.buildings.iter().map(|b| dist_to_boundary(&b.footprint, p)).fold(f32::MAX, f32::min) - w.edges[0].max(w.edges[1]).reach() - 2.5;
            let r = if seen > w.width * 0.5 + 1.5 { seen.clamp(5.0, 12.0) } else { usual }.min(walls).min(if mapped(p) { f32::MAX } else { lots(p).max(w.width * 0.5) });
            if r < w.width * 0.5 + 0.8 { continue }
            let w = &mut m.roads[i];
            if end == 0 { w.turn_start_m = r } else { w.turn_end_m = r }
        }
    }
}
