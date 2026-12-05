
use area::geom::{line_length, nearest_on_polyline, obb_axes};
use area::grid::GridBounds;
use sim::map::{point_in_polygon, BuildingKind, MapData, Vec2};

const DETOUR_M: f32 = 18.0;
pub const GATE_GAP_CM: f32 = 9.0;

fn homes(m: &MapData) -> Vec<usize> {
    (0..m.buildings.len()).filter(|&i| matches!(m.buildings[i].kind, BuildingKind::House | BuildingKind::Terrace)).collect()
}

pub fn palm_shares(a: &area::Area) -> (f32, f32) {
    let warm = a.climate.as_ref().is_none_or(|c| c.min_temp_c >= -6.0);
    if !warm {
        return (0.0, 0.0);
    }
    let observed = a.trees.iter().chain(a.properties.iter().flat_map(|p| &p.yard.trees)).collect::<Vec<_>>();
    let obs_palms = observed.iter().filter(|t| matches!(t.genus, Some(area::TreeGenus::Washingtonia | area::TreeGenus::Phoenix))).count();
    let obs_share = if observed.len() >= 10 && obs_palms > 0 { (obs_palms as f32 / observed.len() as f32).min(0.6) } else { 0.0 };
    let eco_share = a.ecology.as_ref().map_or(0.0, |e| e.palm_share);
    let share = obs_share.max(eco_share).clamp(0.0, 0.6);
    if share < 0.02 { (0.0, 0.0) } else { (share, (share * 0.55).min(0.35)) }
}

pub fn make_palms(m: &mut MapData, street_share: f32, yard_share: f32) -> usize {
    if street_share <= 0.0 && yard_share <= 0.0 {
        return 0;
    }
    let mut n = 0;
    for t in m.trees.iter_mut() {
        let Some(p) = m.props.get(t.prop as usize) else { continue };
        let street = m.roads.iter().any(|w| sim::map::dist_to_way(p.pos, w) <= w.outer_half() + 2.0);
        let hv = sim::map::vary(p.pos.x, p.pos.y, 4242) % 1000;
        if (hv as f32) < 1000.0 * if street { street_share } else { yard_share } {
            t.palm = true;
            t.crown_radius_m = t.crown_radius_m.clamp(1.8, 3.2);
            t.trunk_radius_m = t.trunk_radius_m.clamp(0.14, 0.24);
            t.lowest_branch_m = t.height_m * 0.58;
            n += 1;
        }
    }
    n
}

pub fn alley_aprons(m: &mut MapData) -> usize {
    if m.alleys.is_empty() { return 0; }
    let mut added: Vec<sim::map::YardObject> = Vec::new();
    for &i in &homes(m) {
        let b = &m.buildings[i];
        if b.kind != BuildingKind::House { continue; }
        let Some(f) = crate::plots::Frame::of(m, b) else { continue };
        let (s0, s1, t0) = b.footprint.iter().map(|&p| f.uv(p)).fold((f32::MAX, f32::MIN, f32::MAX), |(a, b, t), (s, v)| (a.min(s), b.max(s), t.min(v)));
        if s1 - s0 < 6.5 { continue; }
        let left = ((b.footprint[0].x * 0.31).floor() as i64 + (b.footprint[0].y * 0.29).floor() as i64).rem_euclid(2) == 0;
        let (g0, g1) = if left { (s0 + 0.3, s0 + 5.8) } else { (s1 - 5.8, s1 - 0.3) };
        let gm = (g0 + g1) * 0.5;
        let mut reach = None;
        let mut dd = 0.3;
        while dd < 15.0 {
            let p = f.p(gm, t0 - dd);
            if m.alleys.iter().any(|w| sim::map::dist_to_way(p, w) <= w.width * 0.5) { reach = Some(dd); break; }
            if m.is_blocked_scan(p) { break; }
            dd += 0.3;
        }
        let Some(dd) = reach else { continue };
        let outline = f.rect(g0, g1, t0 - 0.05, t0 - dd);
        if !outline.iter().all(|p| p.x > 0.5 && p.y > 0.5 && p.x < m.width - 0.5 && p.y < m.height - 0.5) { continue; }
        let (lo, hi) = sim::map::bbox(&outline);
        let clash = m.yard_objects.iter().chain(&added).any(|y| {
            let (a, c) = sim::map::bbox(&y.outline);
            a.x < hi.x && c.x > lo.x && a.y < hi.y && c.y > lo.y && matches!(y.kind, sim::map::YardKind::Driveway | sim::map::YardKind::Pool | sim::map::YardKind::Deck | sim::map::YardKind::HotTub | sim::map::YardKind::Porch)
        }) || m.buildings.iter().enumerate().any(|(k, o)| k != i && outline.iter().any(|p| point_in_polygon(*p, &o.footprint)));
        if !clash {
            added.push(sim::map::YardObject { colour: None, surface: None, kind: sim::map::YardKind::Driveway, outline, height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated });
        }
    }
    let n = added.len();
    m.yard_objects.extend(added);
    n
}

struct Obstacles {
    polys: Vec<(Vec2, Vec2, Vec<Vec2>, usize)>,
}

impl Obstacles {
    fn new(m: &MapData) -> Obstacles {
        let mut polys = Vec::new();
        for (i, b) in m.buildings.iter().enumerate() { let (lo, hi) = sim::map::bbox(&b.footprint); polys.push((lo, hi, b.footprint.clone(), i)); }
        for a in m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Water) { let (lo, hi) = sim::map::bbox(&a.polygon); polys.push((lo, hi, a.polygon.clone(), usize::MAX)); }
        for y in m.yard_objects.iter().filter(|y| matches!(y.kind, sim::map::YardKind::Pool | sim::map::YardKind::HotTub | sim::map::YardKind::Deck | sim::map::YardKind::Porch | sim::map::YardKind::Greenhouse)) {
            let (lo, hi) = sim::map::bbox(&y.outline);
            polys.push((lo, hi, y.outline.clone(), usize::MAX));
        }
        Obstacles { polys }
    }
    fn hit(&self, p: Vec2, skip: usize) -> bool {
        self.polys.iter().any(|(lo, hi, o, i)| *i != skip && p.x >= lo.x && p.y >= lo.y && p.x <= hi.x && p.y <= hi.y && point_in_polygon(p, o))
    }
}

fn reach_street(m: &MapData, obs: &Obstacles, p: Vec2, dir: Vec2, width: f32, skip: usize, max: f32) -> Option<f32> {
    let side = dir.perp();
    let mut d = 0.3;
    while d < max {
        let c = p + dir * d;
        if crate::streets::on_carriage(m, c, 0.0) { return Some(d); }
        for k in [-0.5f32, 0.0, 0.5] {
            let q = c + side * (width * k);
            if !(q.x > 0.3 && q.y > 0.3 && q.x < m.width - 0.3 && q.y < m.height - 0.3) || obs.hit(q, skip) { return None; }
        }
        d += 0.3;
    }
    None
}

pub fn drive_ends(o: &[Vec2]) -> (Vec2, Vec2, f32) {
    let (c, u, _, du, dv) = obb_axes(o);
    (c - u * (du * 0.5), c + u * (du * 0.5), dv)
}

fn strip(a: Vec2, dir: Vec2, len: f32, width: f32) -> Vec<Vec2> {
    let side = dir.perp() * (width * 0.5);
    let b = a + dir * len;
    vec![a + side, b + side, b - side, a - side]
}

fn nearest_carriageway(m: &MapData, p: Vec2) -> Option<Vec2> {
    let ways = m.roads.iter().chain(&m.alleys).filter(|w| w.drawn && w.points.len() >= 2).map(|w| {
        let (_, d, q, _) = nearest_on_polyline(&w.points, p);
        (d - w.width * 0.5, q)
    });
    let areas = m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Carriageway).map(|a| {
        let (q, d) = sim::map::nearest_on_boundary(&a.polygon, p);
        (d, q)
    });
    ways.chain(areas).min_by(|a, b| a.0.total_cmp(&b.0)).map(|b| b.1)
}

pub fn connect_drives(m: &mut MapData) -> usize {
    let obs = Obstacles::new(m);
    let mut added = Vec::new();
    let mut grid: Option<DriveGrid> = None;
    let drives: Vec<(&Vec<Vec2>, Option<sim::map::StreetSurface>)> = m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Driveway).map(|y| (&y.outline, y.surface)).collect();
    let touch = |a: &[Vec2], b: &[Vec2]| a.iter().any(|p| point_in_polygon(*p, b) || sim::map::dist_to_boundary(b, *p) < 0.6) || b.iter().any(|p| point_in_polygon(*p, a) || sim::map::dist_to_boundary(a, *p) < 0.6);
    let mut joined: Vec<bool> = drives.iter().map(|(o, _)| { let (a, b, _) = drive_ends(o); crate::streets::on_carriage(m, a, 0.4) || crate::streets::on_carriage(m, b, 0.4) || o.iter().any(|p| crate::streets::on_carriage(m, *p, 0.4)) }).collect();
    let mut adrift = Vec::new();
    while let Some(i) = (0..drives.len()).filter(|&i| !joined[i]).min_by(|&i, &j| { let near = |k: usize| drives[k].0.iter().filter_map(|p| nearest_carriageway(m, *p).map(|q| q.dist(*p))).fold(f32::MAX, f32::min); near(i).total_cmp(&near(j)) }) {
        joined[i] = true;
        let reached = (0..drives.len()).any(|j| joined[j] && j != i && !adrift.contains(&j) && touch(drives[i].0, drives[j].0));
        let (a, b, w) = drive_ends(drives[i].0);
        if reached { continue }
        let width = w.clamp(2.6, 3.5);
        let mut best: Option<(f32, Vec2, Vec2)> = None;
        for (end, other) in [(a, b), (b, a)] {
            let mut tries = vec![(end - other).norm()];
            if let Some(q) = nearest_carriageway(m, end) { tries.push((q - end).norm()); }
            for dir in tries {
                if let Some(d) = reach_street(m, &obs, end, dir, width, usize::MAX, 20.0) {
                    if best.is_none_or(|bb| d < bb.0) { best = Some((d, end, dir)); }
                }
            }
        }
        if let Some((d, end, dir)) = best {
            let outline = strip(end, dir, d + 0.2, width).into_iter().map(|p| Vec2::new(p.x.clamp(0.0, m.width), p.y.clamp(0.0, m.height))).collect();
            added.push(sim::map::YardObject { colour: None, surface: drives[i].1, kind: sim::map::YardKind::Driveway, outline, height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated });
        } else {
            let grid = grid.get_or_insert_with(|| DriveGrid::new(m, 1.3));
            let near = |p: Vec2| nearest_carriageway(m, p).map_or(f32::MAX, |q| q.dist(p));
            let end = if near(a) <= near(b) { a } else { b };
            match grid.route(end, DETOUR_M) {
                Some(route) => added.extend(drive_strips(&route, 2.6, drives[i].1, m.width, m.height)),
                None => adrift.push(i),
            }
        }
    }
    let walls: Vec<Vec<Vec2>> = m.buildings.iter().filter(|b| crate::plots::is_home(b)).map(|b| b.footprint.clone()).collect();
    let mut keep = vec![true; m.yard_objects.len()];
    let mut k = 0;
    for (i, y) in m.yard_objects.iter_mut().enumerate() {
        if y.kind != sim::map::YardKind::Driveway { continue }
        let di = k;
        k += 1;
        if !adrift.contains(&di) || y.source == sim::map::Source::Observed { continue }
        y.kind = sim::map::YardKind::Patio;
        keep[i] = y.source != sim::map::Source::Generated || walls.iter().any(|w| y.outline.iter().any(|p| sim::map::dist_to_boundary(w, *p) < 1.0));
    }
    m.retain_yard_objects(|i, _| keep[i]);
    let n = added.len();
    clamp_to_map(m, &mut added);
    m.yard_objects.extend(added);
    n
}

fn clamp_to_map(m: &MapData, drives: &mut [sim::map::YardObject]) {
    for y in drives.iter_mut() {
        for p in y.outline.iter_mut() {
            p.x = p.x.clamp(0.05, m.width - 0.05);
            p.y = p.y.clamp(0.05, m.height - 0.05);
        }
    }
}

pub fn garage_drives(m: &mut MapData) {
    const WIDTH: f32 = 2.6;
    let cands: Vec<usize> = (0..m.buildings.len())
        .filter(|&gi| m.buildings[gi].kind == BuildingKind::Garage && sim::map::signed_area(&m.buildings[gi].footprint).abs() >= MIN_GARAGE_M2)
        .collect();
    if cands.is_empty() {
        return;
    }
    let drives = joined_drives(m);
    let need: Vec<usize> = cands.into_iter().filter(|&gi| garage_door_with(m, &m.buildings[gi], &drives).is_none()).collect();
    if need.is_empty() {
        return;
    }
    let grid = DriveGrid::new(m, WIDTH * 0.5);
    let obs = Obstacles::new(m);
    let mut added: Vec<sim::map::YardObject> = Vec::new();
    let mut cut_off = Vec::new();
    for gi in need {
        let fp = m.buildings[gi].footprint.clone();
        let sgn = if sim::map::signed_area(&fp) >= 0.0 { 1.0 } else { -1.0 };
        let centre = crate::plots::centroid(&fp);
        let foreign = |p: Vec2| m.lots.iter().any(|l| l.residential && !point_in_polygon(centre, &l.outline) && point_in_polygon(p, &l.outline));
        let wild = m.areas.iter().any(|a| (a.kind.green() || a.kind == sim::map::AreaKind::Water) && a.contains(centre));
        let mut best: Option<(f32, Vec<Vec2>)> = None;
        for i in (0..fp.len()).filter(|_| !wild) {
            let (a, b) = (fp[i], fp[(i + 1) % fp.len()]);
            let len = a.dist(b);
            if len < 2.0 { continue; }
            let out = -((b - a) / len).perp() * sgn;
            let mid = a.lerp(b, 0.5) + out * 0.05;
            let start = mid + out * 0.2;
            let at = |d: f32| mid + out * d;
            let mut lines: Vec<(f32, Vec<Vec2>)> = Vec::new();
            if let Some(d) = reach_street(m, &obs, mid, out, WIDTH * 0.9, gi, 40.0) { lines.push((1.0, vec![mid, at(d + 0.2)])); }
            for d in [WIDTH * 0.5 + 0.5, 4.5] {
                if !grid.squeeze(start, at(d)) { break }
                if let Some(route) = grid.route(at(d), DETOUR_M) { lines.push((2.5, std::iter::once(mid).chain(route).collect())); }
            }
            for (weight, line) in lines {
                let l = line_length(&line);
                let strayed = line.windows(2).map(|w| {
                    let n = (w[0].dist(w[1]) / 0.5).ceil().max(1.0);
                    (0..n as usize).filter(|k| foreign(w[0].lerp(w[1], (*k as f32 + 0.5) / n))).count() as f32 * 0.5
                }).sum::<f32>();
                if strayed <= 2.5 && best.as_ref().is_none_or(|b| l * weight < b.0) { best = Some((l * weight, line)); }
            }
        }
        match best {
            Some((_, line)) => added.extend(drive_strips(&line, WIDTH, None, m.width, m.height)),
            None => cut_off.push(gi),
        }
    }
    for gi in cut_off {
        if m.buildings[gi].kind_source != sim::map::Source::Observed {
            m.buildings[gi].kind = if m.buildings[gi].height >= 4.0 { BuildingKind::Other } else { BuildingKind::Shed };
        }
    }
    clamp_to_map(m, &mut added);
    m.yard_objects.extend(added);
}

const GARAGE_WALL_M: f32 = 2.4;
const GARAGE_GAP_M: f32 = 6.0;
const DOOR_ROOM_M: f32 = 1.5;
const APRON_M: f32 = 5.0;

fn garage_apron(m: &MapData, s: &crate::plots::Site, width: f32) -> Option<Vec<Vec2>> {
    let b = &m.buildings[s.building];
    let lot = &m.lots[s.lot].outline;
    let door = sim::map::door_of(b, &m.roads);
    let sgn = if sim::map::signed_area(&b.footprint) >= 0.0 { 1.0 } else { -1.0 };
    let drives: Vec<&Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Driveway && point_in_polygon(crate::plots::centroid(&y.outline), lot)).map(|y| &y.outline).collect();
    let n = b.footprint.len();
    (0..n).flat_map(|i| {
        let (a, q) = (b.footprint[i], b.footprint[(i + 1) % n]);
        let len = a.dist(q).max(1e-3);
        let u = (q - a) / len;
        let out = -u.perp() * sgn;
        let shut = door.filter(|d| d.edge == i).map(|d| (d.at - a).dot(u));
        [width, 2.9].into_iter().flat_map(move |w| [w * 0.5 + 0.3, len * 0.5, len - w * 0.5 - 0.3].map(|t| (w, t))).filter(move |(w, t)| t - w * 0.5 >= 0.2 && t + w * 0.5 <= len - 0.2 && shut.is_none_or(|d| (d - t).abs() > w * 0.5 + 0.8))
            .map(move |(w, t)| { let at = |s: f32, o: f32| a + u * (t + s) + out * o; (w, vec![at(-w * 0.5, 0.05), at(w * 0.5, 0.05), at(w * 0.5, APRON_M), at(-w * 0.5, APRON_M)], at(0.0, APRON_M)) })
    }).filter(|(_, o, _)| o.iter().all(|p| m.in_bounds(*p) && point_in_polygon(*p, lot)) && !m.buildings.iter().any(|g| o.iter().skip(2).any(|p| point_in_polygon(*p, &g.footprint)) || g.footprint.iter().any(|p| point_in_polygon(*p, o)))
        && !m.yard_objects.iter().any(|y| matches!(y.kind, sim::map::YardKind::Pool | sim::map::YardKind::HotTub | sim::map::YardKind::Deck | sim::map::YardKind::Porch) && o.iter().any(|p| point_in_polygon(*p, &y.outline))))
        .map(|(w, o, end)| {
            let near = drives.iter().map(|d| if point_in_polygon(end, d) { 0.0 } else { sim::map::dist_to_boundary(d, end) }).fold(f32::MAX, f32::min);
            let street = nearest_carriageway(m, end).map_or(f32::MAX, |q| q.dist(end));
            (near.min(street) + (width - w) * 2.0, o)
        }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1)
}

pub fn attached_garages(m: &mut MapData, sites: &[crate::plots::Site]) {
    for s in sites {
        let b = &m.buildings[s.building];
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) { continue }
        let lot = &m.lots[s.lot].outline;
        if b.garage.is_none_or(|g| g.attached != Some(true)) && m.has_detached_garage(s.building) { continue }
        if !m.garage_candidates(s.building).is_empty() { continue }
        let wall = |u0: f32, u1: f32| (0..=8).map(|k| u0 + (u1 - u0) * k as f32 / 8.0).map(|u| {
            let mut v = s.front;
            while v > s.back && !point_in_polygon(s.frame.p(u, v), &b.footprint) { v -= 0.1; }
            v
        }).fold(f32::MIN, f32::max);
        let found = m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Driveway && point_in_polygon(crate::plots::centroid(&y.outline), lot)).filter_map(|y| {
            let uv: Vec<(f32, f32)> = y.outline.iter().map(|p| s.frame.uv(*p)).collect();
            let span = |f: fn(&(f32, f32)) -> f32| uv.iter().map(f).fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
            let ((u0, u1), (v0, v1)) = (span(|p| p.0), span(|p| p.1));
            let (u0, u1) = (u0.max(s.u0 + 0.2), u1.min(s.u1 - 0.2));
            if u1 - u0 < GARAGE_WALL_M || v1 < s.front { return None }
            let mid = (u0 + u1) * 0.5;
            let half = ((u1 - u0) * 0.5).min(2.7);
            let (u0, u1) = (mid - half, mid + half);
            let w = wall(u0, u1);
            (v0 - w < GARAGE_GAP_M).then_some((u0, u1, v0, w))
        }).min_by(|a, b| (a.2 - a.3).total_cmp(&(b.2 - b.3)));
        let Some((u0, u1, v0, w)) = found else {
            if let Some(outline) = b.garage.filter(|g| g.attached == Some(true)).and_then(|g| garage_apron(m, s, if g.cars > 1 { 5.0 } else { 2.9 })) {
                m.yard_objects.push(sim::map::YardObject { colour: None, surface: None, kind: sim::map::YardKind::Driveway, outline, height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated });
            }
            continue
        };
        let strip = (v0 - w > 0.2).then(|| s.frame.rect(u0, u1, w + 0.05, v0 + 0.3));
        if let Some(o) = &strip {
            let hit = m.buildings.iter().enumerate().any(|(i, g)| i != s.building && o.iter().any(|p| point_in_polygon(*p, &g.footprint)))
                || m.yard_objects.iter().any(|y| matches!(y.kind, sim::map::YardKind::Pool | sim::map::YardKind::HotTub | sim::map::YardKind::Porch | sim::map::YardKind::Deck) && (y.outline.iter().any(|p| point_in_polygon(*p, o)) || o.iter().any(|p| point_in_polygon(*p, &y.outline))));
            if hit || !o.iter().all(|p| m.in_bounds(*p) && point_in_polygon(*p, lot)) { continue }
        }
        let door = sim::map::door_of(b, &m.roads).and_then(|d| {
            let at = s.frame.uv(d.at);
            if at.0 < u0 - 0.9 || at.0 > u1 + 0.9 { return None }
            let (p, q) = (b.footprint[d.edge], b.footprint[(d.edge + 1) % b.footprint.len()]);
            let (a, z) = (s.frame.uv(p).0, s.frame.uv(q).0);
            let (lo, hi) = (a.min(z), a.max(z));
            let (left, right) = (u0 - lo, hi - u1);
            if left.max(right) < DOOR_ROOM_M { return None }
            let u = if left >= right { lo + (left - 0.75).min(left * 0.6).max(0.65) } else { hi - (right - 0.75).min(right * 0.6).max(0.65) };
            if (z - a).abs() < 1e-4 { return None }
            Some((d.edge as u32, ((u - a) / (z - a)).clamp(0.05, 0.95)))
        });
        if let Some((e, t)) = door { (m.buildings[s.building].entrance, m.buildings[s.building].entrance_t) = (Some(e), Some(t)); }
        if let Some(outline) = strip {
            m.yard_objects.push(sim::map::YardObject { colour: None, surface: None, kind: sim::map::YardKind::Driveway, outline, height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated });
        }
    }
}

pub fn joined(m: &MapData, drives: &[&Vec<Vec2>]) -> Vec<bool> {
    let boxes: Vec<(Vec2, Vec2)> = drives.iter().map(|o| sim::map::bbox(o)).collect();
    let touch = |i: usize, j: usize| {
        let ((la, ha), (lb, hb)) = (boxes[i], boxes[j]);
        la.x <= hb.x + 0.8 && ha.x >= lb.x - 0.8 && la.y <= hb.y + 0.8 && ha.y >= lb.y - 0.8 && {
            let (a, b) = (drives[i], drives[j]);
            a.iter().any(|p| point_in_polygon(*p, b) || sim::map::dist_to_boundary(b, *p) < 0.8)
                || b.iter().any(|p| point_in_polygon(*p, a) || sim::map::dist_to_boundary(a, *p) < 0.8)
        }
    };
    let mut joined: Vec<bool> = drives.iter().enumerate().map(|(i, o)| {
        let (lo, hi) = boxes[i];
        o.iter().any(|p| crate::streets::on_carriage(m, *p, 0.4))
            || m.roads.iter().chain(&m.alleys).any(|w| w.points.iter().any(|p| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y && point_in_polygon(*p, o)))
    }).collect();
    let mut stack: Vec<usize> = (0..drives.len()).filter(|&i| joined[i]).collect();
    while let Some(j) = stack.pop() {
        for i in 0..drives.len() {
            if !joined[i] && touch(i, j) {
                joined[i] = true;
                stack.push(i);
            }
        }
    }
    joined
}

pub fn joined_drives(m: &MapData) -> Vec<(Vec2, Vec2, &[Vec2])> {
    let all_drives: Vec<&Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Driveway).map(|y| &y.outline).collect();
    let ok = if m.roads.is_empty() && m.alleys.is_empty() { vec![true; all_drives.len()] } else { joined(m, &all_drives) };
    all_drives.into_iter().zip(ok).filter(|&(_, j)| j).map(|(o, _)| { let (lo, hi) = sim::map::bbox(o); (lo, hi, o.as_slice()) }).collect()
}

pub fn drop_stranded(m: &mut MapData) {
    let drives: Vec<&Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Driveway).map(|y| &y.outline).collect();
    let mut joined = joined(m, &drives).into_iter();
    let mut keep = vec![true; m.yard_objects.len()];
    for (i, y) in m.yard_objects.iter_mut().enumerate() {
        if y.kind != sim::map::YardKind::Driveway || joined.next().unwrap() { continue }
        y.kind = sim::map::YardKind::Patio;
        keep[i] = y.source != sim::map::Source::Generated;
    }
    m.retain_yard_objects(|i, _| keep[i]);
}

pub fn doorless_garages(m: &mut MapData) {
    let cands: Vec<usize> = (0..m.buildings.len())
        .filter(|&i| m.buildings[i].kind == BuildingKind::Garage && sim::map::signed_area(&m.buildings[i].footprint).abs() >= MIN_GARAGE_M2)
        .collect();
    if cands.is_empty() { return }
    let drives = joined_drives(m);
    let shut: Vec<usize> = cands.into_iter()
        .filter(|&i| garage_door_with(m, &m.buildings[i], &drives).is_none() || !m.interiors.iter().any(|it| it.building as usize == i && it.passages.iter().any(|p| p.kind == sim::map::PassageKind::GarageDoorGap)))
        .collect();
    for i in shut {
        if m.buildings[i].kind_source != sim::map::Source::Observed {
            m.buildings[i].kind = if m.buildings[i].height >= 4.0 { BuildingKind::Other } else { BuildingKind::Shed };
        }
    }
}

pub fn garage_door_with(m: &MapData, b: &sim::map::Building, all_drives: &[(Vec2, Vec2, &[Vec2])]) -> Option<sim::map::Door> {
    let fp = &b.footprint;
    let n = fp.len();
    if n < 3 {
        return None;
    }
    let sgn = if sim::map::signed_area(fp) >= 0.0 { 1.0 } else { -1.0 };
    let (flo, fhi) = sim::map::bbox(fp);
    let drives: Vec<&[Vec2]> = all_drives
        .iter()
        .filter(|&&(lo, hi, _)| lo.x <= fhi.x + 2.0 && hi.x >= flo.x - 2.0 && lo.y <= fhi.y + 2.0 && hi.y >= flo.y - 2.0)
        .map(|&(_, _, o)| o)
        .collect();
    let mut best: Option<(f32, usize, f32)> = None;
    for i in 0..n {
        let (a, q) = (fp[i], fp[(i + 1) % n]);
        let len = a.dist(q);
        if len < 2.0 { continue; }
        let out = -((q - a) / len).perp() * sgn;
        let probe = |t: f32, d: f32| a.lerp(q, t) + out * d;
        let ground = |p: Vec2| if drives.iter().any(|o| point_in_polygon(p, o)) { 2.0 } else if crate::streets::on_carriage(m, p, 0.0) { 1.0 } else { 0.0 };
        let hits: Vec<f32> = (1..=9).map(|k| k as f32 * 0.1).filter(|&t| ground(probe(t, 0.6)) > 0.0 && ground(probe(t, 1.5)) > 0.0).collect();
        if hits.is_empty() { continue; }
        let score: f32 = hits.iter().map(|&t| ground(probe(t, 0.6)) + ground(probe(t, 1.5))).sum();
        if score > 0.0 && best.is_none_or(|bb| score > bb.0) { best = Some((score, i, (hits[0] + hits[hits.len() - 1]) * 0.5)); }
    }
    let (_, e, mid_t) = best?;
    let (a, q) = (fp[e], fp[(e + 1) % n]);
    let len = a.dist(q);
    let along = (q - a) / len;
    Some(sim::map::Door { edge: e, at: a.lerp(q, mid_t), along, out: -along.perp() * sgn, wall_len: len })
}

pub const MIN_GARAGE_M2: f32 = 12.0;

pub(crate) struct DriveGrid {
    g: GridBounds,
    solid: Vec<bool>,
    closed: Vec<bool>,
    goal: Vec<bool>,
}

const DG: f32 = 0.5;

impl DriveGrid {
    pub(crate) fn new(m: &MapData, half_width: f32) -> DriveGrid {
        let g = GridBounds::from_size(m.width, m.height, DG);
        let (w, h) = (g.cols as i32, g.rows as i32);
        let mut solid = vec![false; g.len()];
        let mut goal = vec![false; g.len()];
        let stamp = |v: &mut [bool], lo: Vec2, hi: Vec2, f: &dyn Fn(Vec2) -> bool| {
            g.for_rect(lo, hi, |x, y, i| if f(Vec2::new((x as f32 + 0.5) * DG, (y as f32 + 0.5) * DG)) { v[i] = true; });
        };
        for (lo, hi, o, _) in &Obstacles::new(m).polys { stamp(&mut solid, *lo, *hi, &|c| point_in_polygon(c, o)); }
        for a in m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Carriageway) { let (lo, hi) = sim::map::bbox(&a.polygon); stamp(&mut goal, lo, hi, &|c| a.contains(c)); }
        for way in m.roads.iter().chain(m.alleys.iter()).filter(|w| w.drawn) {
            let r = way.width * 0.5 + 0.2;
            for s in way.points.windows(2) {
                stamp(&mut goal, Vec2::new(s[0].x.min(s[1].x) - r, s[0].y.min(s[1].y) - r), Vec2::new(s[0].x.max(s[1].x) + r, s[0].y.max(s[1].y) + r), &|c| sim::map::dist_seg(c, s[0], s[1]) <= r);
            }
        }
        let k = (half_width / DG).ceil() as i32;
        let mut closed = solid.clone();
        for y in 0..h {
            for x in 0..w {
                if !solid[(y * w + x) as usize] { continue; }
                for dy in -k..=k {
                    for dx in -k..=k {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx >= 0 && ny >= 0 && nx < w && ny < h && ((dx * dx + dy * dy) as f32) * DG * DG <= half_width * half_width { closed[(ny * w + nx) as usize] = true; }
                    }
                }
            }
        }
        DriveGrid { g, solid, closed, goal }
    }

    fn cell(&self, p: Vec2) -> Option<(i32, i32)> {
        let (x, y) = ((p.x / DG).floor() as i32, (p.y / DG).floor() as i32);
        (x >= 0 && y >= 0 && x < self.g.cols as i32 && y < self.g.rows as i32).then_some((x, y))
    }

    fn centre(&self, c: (i32, i32)) -> Vec2 {
        Vec2::new((c.0 as f32 + 0.5) * DG, (c.1 as f32 + 0.5) * DG)
    }

    pub(crate) fn route(&self, from: Vec2, max: f32) -> Option<Vec<Vec2>> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let start = self.cell(from)?;
        let (w, h) = (self.g.cols as i32, self.g.rows as i32);
        let idx = |c: (i32, i32)| (c.1 * w + c.0) as usize;
        if self.closed[idx(start)] { return None; }
        let lim = (max / DG) as i32;
        let (x0, y0) = (start.0 - lim, start.1 - lim);
        let side = 2 * lim + 1;
        let li = |c: (i32, i32)| ((c.1 - y0) * side + (c.0 - x0)) as usize;
        let mut dist = vec![u32::MAX; (side * side) as usize];
        let mut prev = vec![u32::MAX; (side * side) as usize];
        let mut heap = BinaryHeap::new();
        dist[li(start)] = 0;
        heap.push(Reverse((0u32, start.0, start.1)));
        let mut end = None;
        while let Some(Reverse((d, x, y))) = heap.pop() {
            if d > dist[li((x, y))] { continue; }
            if self.goal[idx((x, y))] { end = Some((x, y)); break; }
            if d > (max / DG) as u32 * 10 { break; }
            for (dx, dy, c) in [(1, 0, 10), (-1, 0, 10), (0, 1, 10), (0, -1, 10), (1, 1, 14), (1, -1, 14), (-1, 1, 14), (-1, -1, 14)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < x0 || ny < y0 || nx >= x0 + side || ny >= y0 + side || nx < 0 || ny < 0 || nx >= w || ny >= h || self.closed[idx((nx, ny))] { continue; }
                let nd = d + c;
                if nd < dist[li((nx, ny))] {
                    dist[li((nx, ny))] = nd;
                    prev[li((nx, ny))] = li((x, y)) as u32;
                    heap.push(Reverse((nd, nx, ny)));
                }
            }
        }
        let end = end?;
        let mut cells = vec![end];
        let mut i = li(end);
        while prev[i] != u32::MAX {
            i = prev[i] as usize;
            cells.push(((i as i32 % side) + x0, (i as i32 / side) + y0));
        }
        cells.reverse();
        let pts: Vec<Vec2> = cells.iter().map(|&c| self.centre(c)).collect();
        let mut out = vec![from];
        let mut k = 0;
        while k + 1 < pts.len() {
            let mut j = pts.len() - 1;
            while j > k + 1 && !self.clear(*out.last().unwrap(), pts[j]) { j -= 1; }
            out.push(pts[j]);
            k = j;
        }
        Some(out)
    }

    fn squeeze(&self, a: Vec2, b: Vec2) -> bool {
        let side = (b - a).norm().perp() * 0.95;
        let n = (a.dist(b) / (DG * 0.5)).ceil().max(1.0) as usize;
        (0..=n).all(|i| {
            let c = a.lerp(b, i as f32 / n as f32);
            [c + side, c, c - side].iter().all(|q| self.cell(*q).is_some_and(|k| !self.solid[self.g.idx(k.0 as usize, k.1 as usize)]))
        })
    }

    fn clear(&self, a: Vec2, b: Vec2) -> bool {
        let n = (a.dist(b) / (DG * 0.5)).ceil().max(1.0) as usize;
        (0..=n).all(|i| self.cell(a.lerp(b, i as f32 / n as f32)).is_some_and(|c| !self.closed[self.g.idx(c.0 as usize, c.1 as usize)]))
    }
}

fn drive_strips(line: &[Vec2], width: f32, surface: Option<sim::map::StreetSurface>, w_lim: f32, h_lim: f32) -> Vec<sim::map::YardObject> {
    line.windows(2)
        .filter(|w| w[0].dist(w[1]) > 0.05)
        .enumerate()
        .map(|(k, w)| {
            let dir = (w[1] - w[0]).norm();
            let lead = if k == 0 { 0.0 } else { width * 0.5 };
            let start = w[0] - dir * lead;
            let len = w[0].dist(w[1]) + lead + width * 0.5;
            let outline = strip(start, dir, len, width).into_iter().map(|p| Vec2::new(p.x.clamp(0.0, w_lim), p.y.clamp(0.0, h_lim))).collect();
            sim::map::YardObject { colour: None, surface, kind: sim::map::YardKind::Driveway, outline, height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated }
        })
        .collect()
}
