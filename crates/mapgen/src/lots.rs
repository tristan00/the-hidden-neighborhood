
use sim::map::{door_of, point_in_polygon, BuildingKind, MapData, Vec2};

const DETOUR_M: f32 = 18.0;
pub const GATE_GAP_CM: f32 = 9.0;

fn homes(m: &MapData) -> Vec<usize> {
    (0..m.buildings.len()).filter(|&i| matches!(m.buildings[i].kind, BuildingKind::House | BuildingKind::Terrace)).collect()
}

pub fn palm_share_at(lat: f64, lon: f64) -> (f32, f32) {
    let florida = (24.4..30.6).contains(&lat) && (-87.7..-79.8).contains(&lon);
    let gulf = (25.8..30.2).contains(&lat) && (-98.0..-88.0).contains(&lon);
    let socal = (32.5..34.6).contains(&lat) && (-119.5..-116.0).contains(&lon);
    let iberia = (36.0..38.6).contains(&lat) && (-9.0..-0.3).contains(&lon);
    if florida || socal {
        (0.55, 0.3)
    } else if crate::fill::desert_at(lat, lon) || gulf || iberia {
        (0.4, 0.18)
    } else {
        (0.0, 0.0)
    }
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
    if !matches!(m.region.as_str(), "na_east" | "na_west") || m.alleys.is_empty() {
        return 0;
    }
    let mut added: Vec<sim::map::YardObject> = Vec::new();
    for &i in &homes(m) {
        let b = &m.buildings[i];
        if b.kind != BuildingKind::House {
            continue;
        }
        let Some(d) = door_of(b, &m.roads) else { continue };
        let (u, n) = (d.along, d.out);
        let st = |p: Vec2| ((p.x - d.at.x) * u.x + (p.y - d.at.y) * u.y, (p.x - d.at.x) * n.x + (p.y - d.at.y) * n.y);
        let (mut s0, mut s1, mut t0) = (f32::MAX, f32::MIN, f32::MAX);
        for p in &b.footprint {
            let (s, t) = st(*p);
            s0 = s0.min(s);
            s1 = s1.max(s);
            t0 = t0.min(t);
        }
        let at = |s: f32, t: f32| Vec2::new(d.at.x + u.x * s + n.x * t, d.at.y + u.y * s + n.y * t);
        if s1 - s0 < 6.5 {
            continue;
        }
        let left = ((b.footprint[0].x * 0.31).floor() as i64 + (b.footprint[0].y * 0.29).floor() as i64).rem_euclid(2) == 0;
        let (g0, g1) = if left { (s0 + 0.3, s0 + 5.8) } else { (s1 - 5.8, s1 - 0.3) };
        let gm = (g0 + g1) * 0.5;
        let mut reach = None;
        let mut dd = 0.3;
        while dd < 15.0 {
            let p = at(gm, t0 - dd);
            if m.alleys.iter().any(|w| sim::map::dist_to_way(p, w) <= w.width * 0.5) {
                reach = Some(dd);
                break;
            }
            if m.is_blocked_scan(p) {
                break;
            }
            dd += 0.3;
        }
        let Some(dd) = reach else { continue };
        let outline = vec![at(g0, t0 - 0.05), at(g1, t0 - 0.05), at(g1, t0 - dd), at(g0, t0 - dd)];
        let inb = |p: &Vec2| p.x > 0.5 && p.y > 0.5 && p.x < m.width - 0.5 && p.y < m.height - 0.5;
        if !outline.iter().all(inb) {
            continue;
        }
        let (lo, hi) = sim::map::bbox(&outline);
        let clash = m.yard_objects.iter().chain(&added).any(|y| {
            let (a, c) = sim::map::bbox(&y.outline);
            a.x < hi.x && c.x > lo.x && a.y < hi.y && c.y > lo.y && matches!(y.kind, sim::map::YardKind::Driveway | sim::map::YardKind::Pool | sim::map::YardKind::Deck | sim::map::YardKind::HotTub | sim::map::YardKind::Porch)
        }) || m.buildings.iter().enumerate().any(|(k, o)| k != i && outline.iter().any(|p| point_in_polygon(*p, &o.footprint)));
        if clash {
            continue;
        }
        added.push(sim::map::YardObject { colour: None, surface: None, kind: sim::map::YardKind::Driveway, outline, height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated });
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
        for (i, b) in m.buildings.iter().enumerate() {
            let (lo, hi) = sim::map::bbox(&b.footprint);
            polys.push((lo, hi, b.footprint.clone(), i));
        }
        for a in m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Water) {
            let (lo, hi) = sim::map::bbox(&a.polygon);
            polys.push((lo, hi, a.polygon.clone(), usize::MAX));
        }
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
    let side = Vec2::new(-dir.y, dir.x);
    let mut d = 0.3;
    while d < max {
        let c = Vec2::new(p.x + dir.x * d, p.y + dir.y * d);
        if crate::streets::on_carriage(m, c, 0.0) {
            return Some(d);
        }
        for k in [-0.5f32, 0.0, 0.5] {
            let q = Vec2::new(c.x + side.x * width * k, c.y + side.y * width * k);
            if !(q.x > 0.3 && q.y > 0.3 && q.x < m.width - 0.3 && q.y < m.height - 0.3) || obs.hit(q, skip) {
                return None;
            }
        }
        d += 0.3;
    }
    None
}

pub fn drive_ends(o: &[Vec2]) -> (Vec2, Vec2, f32) {
    let n = o.len();
    let ax = (0..n)
        .map(|i| (o[i], o[(i + 1) % n]))
        .max_by(|a, b| (a.1.x - a.0.x).hypot(a.1.y - a.0.y).total_cmp(&(b.1.x - b.0.x).hypot(b.1.y - b.0.y)))
        .map_or(Vec2::new(1.0, 0.0), |(a, b)| unit(a, b));
    let side = Vec2::new(-ax.y, ax.x);
    let p0 = o[0];
    let (mut s0, mut s1, mut t0, mut t1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for p in o {
        let (s, t) = ((p.x - p0.x) * ax.x + (p.y - p0.y) * ax.y, (p.x - p0.x) * side.x + (p.y - p0.y) * side.y);
        s0 = s0.min(s);
        s1 = s1.max(s);
        t0 = t0.min(t);
        t1 = t1.max(t);
    }
    let tm = (t0 + t1) * 0.5;
    let at = |s: f32| Vec2::new(p0.x + ax.x * s + side.x * tm, p0.y + ax.y * s + side.y * tm);
    (at(s0), at(s1), t1 - t0)
}

fn unit(from: Vec2, to: Vec2) -> Vec2 {
    let l = (to.x - from.x).hypot(to.y - from.y).max(1e-6);
    Vec2::new((to.x - from.x) / l, (to.y - from.y) / l)
}

fn strip(a: Vec2, dir: Vec2, len: f32, width: f32) -> Vec<Vec2> {
    let side = Vec2::new(-dir.y * width * 0.5, dir.x * width * 0.5);
    let b = Vec2::new(a.x + dir.x * len, a.y + dir.y * len);
    vec![Vec2::new(a.x + side.x, a.y + side.y), Vec2::new(b.x + side.x, b.y + side.y), Vec2::new(b.x - side.x, b.y - side.y), Vec2::new(a.x - side.x, a.y - side.y)]
}

fn nearest_carriageway(m: &MapData, p: Vec2) -> Option<Vec2> {
    let mut best: Option<(f32, Vec2)> = None;
    for w in m.roads.iter().chain(m.alleys.iter()).filter(|w| w.drawn) {
        for s in w.points.windows(2) {
            let (dx, dy) = (s[1].x - s[0].x, s[1].y - s[0].y);
            let l2 = (dx * dx + dy * dy).max(1e-9);
            let t = (((p.x - s[0].x) * dx + (p.y - s[0].y) * dy) / l2).clamp(0.0, 1.0);
            let q = Vec2::new(s[0].x + dx * t, s[0].y + dy * t);
            let d = (q.x - p.x).hypot(q.y - p.y) - w.width * 0.5;
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, q));
            }
        }
    }
    for a in m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Carriageway) {
        let (q, d) = sim::map::nearest_on_boundary(&a.polygon, p);
        if best.is_none_or(|b| d < b.0) { best = Some((d, q)); }
    }
    best.map(|b| b.1)
}

pub fn connect_drives(m: &mut MapData) -> usize {
    let obs = Obstacles::new(m);
    let mut added = Vec::new();
    let mut grid: Option<DriveGrid> = None;
    let drives: Vec<(&Vec<Vec2>, Option<sim::map::StreetSurface>)> = m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Driveway).map(|y| (&y.outline, y.surface)).collect();
    let touch = |a: &[Vec2], b: &[Vec2]| a.iter().any(|p| point_in_polygon(*p, b) || sim::map::dist_to_boundary(b, *p) < 0.6) || b.iter().any(|p| point_in_polygon(*p, a) || sim::map::dist_to_boundary(a, *p) < 0.6);
    let mut joined: Vec<bool> = drives.iter().map(|(o, _)| { let (a, b, _) = drive_ends(o); crate::streets::on_carriage(m, a, 0.4) || crate::streets::on_carriage(m, b, 0.4) || o.iter().any(|p| crate::streets::on_carriage(m, *p, 0.4)) }).collect();
    let mut adrift = Vec::new();
    while let Some(i) = (0..drives.len()).filter(|&i| !joined[i]).min_by(|&i, &j| { let near = |k: usize| drives[k].0.iter().filter_map(|p| nearest_carriageway(m, *p).map(|q| (q.x - p.x).hypot(q.y - p.y))).fold(f32::MAX, f32::min); near(i).total_cmp(&near(j)) }) {
        joined[i] = true;
        let reached = (0..drives.len()).any(|j| joined[j] && j != i && !adrift.contains(&j) && touch(drives[i].0, drives[j].0));
        let (a, b, w) = drive_ends(drives[i].0);
        if reached { continue }
        let width = w.clamp(2.6, 3.5);
        let mut best: Option<(f32, Vec2, Vec2)> = None;
        for (end, other) in [(a, b), (b, a)] {
            let mut tries = vec![unit(other, end)];
            if let Some(q) = nearest_carriageway(m, end) {
                tries.push(unit(end, q));
            }
            for dir in tries {
                if let Some(d) = reach_street(m, &obs, end, dir, width, usize::MAX, 20.0) {
                    if best.is_none_or(|bb| d < bb.0) {
                        best = Some((d, end, dir));
                    }
                }
            }
        }
        if let Some((d, end, dir)) = best {
            added.push(sim::map::YardObject { colour: None, surface: drives[i].1, kind: sim::map::YardKind::Driveway, outline: strip(end, dir, d + 0.2, width), height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated });
        } else {
            let grid = grid.get_or_insert_with(|| DriveGrid::new(m, 1.3));
            let near = |p: Vec2| nearest_carriageway(m, p).map_or(f32::MAX, |q| (q.x - p.x).hypot(q.y - p.y));
            let end = if near(a) <= near(b) { a } else { b };
            match grid.route(end, DETOUR_M) {
                Some(route) => added.extend(drive_strips(&route, 2.6, drives[i].1)),
                None => adrift.push(i),
            }
        }
    }
    let walls: Vec<Vec<Vec2>> = m.buildings.iter().filter(|b| crate::plots::is_home(b)).map(|b| b.footprint.clone()).collect();
    let mut k = 0;
    m.yard_objects.retain_mut(|y| {
        if y.kind != sim::map::YardKind::Driveway { return true }
        k += 1;
        if !adrift.contains(&(k - 1)) { return true }
        y.kind = sim::map::YardKind::Patio;
        walls.iter().any(|w| y.outline.iter().any(|p| sim::map::dist_to_boundary(w, *p) < 1.0))
    });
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
    let need: Vec<usize> = (0..m.buildings.len())
        .filter(|&gi| {
            let b = &m.buildings[gi];
            b.kind == BuildingKind::Garage
                && sim::map::signed_area(&b.footprint).abs() >= MIN_GARAGE_M2
                && garage_door_of(m, b).is_none()
        })
        .collect();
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
            let len = (b.x - a.x).hypot(b.y - a.y);
            if len < 2.0 {
                continue;
            }
            let out = Vec2::new((b.y - a.y) / len * sgn, -(b.x - a.x) / len * sgn);
            let mid = Vec2::new((a.x + b.x) * 0.5 + out.x * 0.05, (a.y + b.y) * 0.5 + out.y * 0.05);
            let start = Vec2::new(mid.x + out.x * 0.2, mid.y + out.y * 0.2);
            let at = |d: f32| Vec2::new(mid.x + out.x * d, mid.y + out.y * d);
            let mut lines: Vec<(f32, Vec<Vec2>)> = Vec::new();
            if let Some(d) = reach_street(m, &obs, mid, out, WIDTH * 0.9, gi, 40.0) { lines.push((1.0, vec![mid, at(d + 0.2)])); }
            for d in [WIDTH * 0.5 + 0.5, 4.5] {
                if !grid.squeeze(start, at(d)) { break }
                if let Some(route) = grid.route(at(d), DETOUR_M) { lines.push((2.5, std::iter::once(mid).chain(route).collect())); }
            }
            for (weight, line) in lines {
                let l: f32 = line.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
                let strayed = line.windows(2).map(|w| {
                    let n = ((w[1].x - w[0].x).hypot(w[1].y - w[0].y) / 0.5).ceil().max(1.0);
                    (0..n as usize).filter(|k| { let t = (*k as f32 + 0.5) / n; foreign(Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t)) }).count() as f32 * 0.5
                }).sum::<f32>();
                if strayed <= 2.5 && best.as_ref().is_none_or(|b| l * weight < b.0) { best = Some((l * weight, line)); }
            }
        }
        match best {
            Some((_, line)) => added.extend(drive_strips(&line, WIDTH, None)),
            None => cut_off.push(gi),
        }
    }
    for gi in cut_off { m.buildings[gi].kind = if m.buildings[gi].height >= 4.0 { BuildingKind::Other } else { BuildingKind::Shed }; }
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
        let len = (q.x - a.x).hypot(q.y - a.y).max(1e-3);
        let u = Vec2::new((q.x - a.x) / len, (q.y - a.y) / len);
        let out = Vec2::new(u.y * sgn, -u.x * sgn);
        let shut = door.filter(|d| d.edge == i).map(|d| (d.at.x - a.x) * u.x + (d.at.y - a.y) * u.y);
        [width, 2.9].into_iter().flat_map(move |w| [w * 0.5 + 0.3, len * 0.5, len - w * 0.5 - 0.3].map(|t| (w, t))).filter(move |(w, t)| t - w * 0.5 >= 0.2 && t + w * 0.5 <= len - 0.2 && shut.is_none_or(|d| (d - t).abs() > w * 0.5 + 0.8))
            .map(move |(w, t)| { let at = |s: f32, o: f32| Vec2::new(a.x + u.x * (t + s) + out.x * o, a.y + u.y * (t + s) + out.y * o); (w, vec![at(-w * 0.5, 0.05), at(w * 0.5, 0.05), at(w * 0.5, APRON_M), at(-w * 0.5, APRON_M)], at(0.0, APRON_M)) })
    }).filter(|(_, o, _)| o.iter().all(|p| m.in_bounds(*p) && point_in_polygon(*p, lot)) && !m.buildings.iter().any(|g| o.iter().skip(2).any(|p| point_in_polygon(*p, &g.footprint)) || g.footprint.iter().any(|p| point_in_polygon(*p, o)))
        && !m.yard_objects.iter().any(|y| matches!(y.kind, sim::map::YardKind::Pool | sim::map::YardKind::HotTub | sim::map::YardKind::Deck | sim::map::YardKind::Porch) && o.iter().any(|p| point_in_polygon(*p, &y.outline))))
        .map(|(w, o, end)| {
            let near = drives.iter().map(|d| if point_in_polygon(end, d) { 0.0 } else { sim::map::dist_to_boundary(d, end) }).fold(f32::MAX, f32::min);
            let street = nearest_carriageway(m, end).map_or(f32::MAX, |q| (q.x - end.x).hypot(q.y - end.y));
            (near.min(street) + (width - w) * 2.0, o)
        }).min_by(|a, b| a.0.total_cmp(&b.0)).map(|f| f.1)
}

pub fn attached_garages(m: &mut MapData, sites: &[crate::plots::Site]) {
    for s in sites {
        let b = &m.buildings[s.building];
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) { continue }
        let lot = &m.lots[s.lot].outline;
        if b.garage.is_none_or(|g| g.attached != Some(true)) && m.buildings.iter().any(|g| g.kind == BuildingKind::Garage && point_in_polygon(crate::plots::centroid(&g.footprint), lot)) { continue }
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
            Some((d.edge as u32, (u - a) / (z - a)))
        });
        if let Some((e, t)) = door { (m.buildings[s.building].entrance, m.buildings[s.building].entrance_t) = (Some(e), Some(t)); }
        if let Some(outline) = strip {
            m.yard_objects.push(sim::map::YardObject { colour: None, surface: None, kind: sim::map::YardKind::Driveway, outline, height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated });
        }
    }
}

pub fn joined(m: &MapData, drives: &[&Vec<Vec2>]) -> Vec<bool> {
    let touch = |a: &[Vec2], b: &[Vec2]| a.iter().any(|p| point_in_polygon(*p, b) || sim::map::dist_to_boundary(b, *p) < 0.8) || b.iter().any(|p| point_in_polygon(*p, a) || sim::map::dist_to_boundary(a, *p) < 0.8);
    let mut joined: Vec<bool> = drives.iter().map(|o| o.iter().any(|p| crate::streets::on_carriage(m, *p, 0.4)) || m.roads.iter().chain(&m.alleys).any(|w| w.points.iter().any(|p| point_in_polygon(*p, o)))).collect();
    while let Some(i) = (0..drives.len()).find(|&i| !joined[i] && (0..drives.len()).any(|j| joined[j] && touch(drives[i], drives[j]))) { joined[i] = true; }
    joined
}

pub fn drop_stranded(m: &mut MapData) {
    let drives: Vec<&Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Driveway).map(|y| &y.outline).collect();
    let mut joined = joined(m, &drives).into_iter();
    m.yard_objects.retain_mut(|y| {
        if y.kind != sim::map::YardKind::Driveway || joined.next().unwrap() { return true }
        y.kind = sim::map::YardKind::Patio;
        y.source != sim::map::Source::Generated
    });
}

pub fn doorless_garages(m: &mut MapData) {
    let shut: Vec<usize> = (0..m.buildings.len()).filter(|&i| m.buildings[i].kind == BuildingKind::Garage && sim::map::signed_area(&m.buildings[i].footprint).abs() >= MIN_GARAGE_M2)
        .filter(|&i| garage_door_of(m, &m.buildings[i]).is_none() || !m.interiors.iter().any(|it| it.building as usize == i && it.passages.iter().any(|p| p.kind == sim::map::PassageKind::GarageDoorGap))).collect();
    for i in shut { m.buildings[i].kind = if m.buildings[i].height >= 4.0 { BuildingKind::Other } else { BuildingKind::Shed }; }
}

pub fn garage_door_of(m: &MapData, b: &sim::map::Building) -> Option<sim::map::Door> {
    let fp = &b.footprint;
    let n = fp.len();
    if n < 3 {
        return None;
    }
    let sgn = if sim::map::signed_area(fp) >= 0.0 { 1.0 } else { -1.0 };
    let (flo, fhi) = sim::map::bbox(fp);
    let drives: Vec<&Vec<Vec2>> = m
        .yard_objects
        .iter()
        .filter(|y| y.kind == sim::map::YardKind::Driveway)
        .filter(|y| {
            let (lo, hi) = sim::map::bbox(&y.outline);
            lo.x <= fhi.x + 2.0 && hi.x >= flo.x - 2.0 && lo.y <= fhi.y + 2.0 && hi.y >= flo.y - 2.0
        })
        .map(|y| &y.outline)
        .collect();
    let mut best: Option<(f32, usize)> = None;
    for i in 0..n {
        let (a, q) = (fp[i], fp[(i + 1) % n]);
        let len = (q.x - a.x).hypot(q.y - a.y);
        if len < 2.0 {
            continue;
        }
        let out = Vec2::new((q.y - a.y) / len * sgn, -(q.x - a.x) / len * sgn);
        let probe = |t: f32, d: f32| Vec2::new(a.x + (q.x - a.x) * t + out.x * d, a.y + (q.y - a.y) * t + out.y * d);
        let ground = |p: Vec2| if drives.iter().any(|o| point_in_polygon(p, o)) { 2.0 } else if crate::streets::on_carriage(m, p, 0.0) { 1.0 } else { 0.0 };
        if ground(probe(0.5, 0.6)) == 0.0 || ground(probe(0.5, 1.5)) == 0.0 {
            continue;
        }
        let mut score = 0.0;
        for t in [0.3f32, 0.5, 0.7] {
            for d in [0.6f32, 1.5] {
                score += ground(probe(t, d));
            }
        }
        if score > 0.0 && best.is_none_or(|bb| score > bb.0) {
            best = Some((score, i));
        }
    }
    let (_, e) = best?;
    let (a, q) = (fp[e], fp[(e + 1) % n]);
    let len = (q.x - a.x).hypot(q.y - a.y);
    let along = Vec2::new((q.x - a.x) / len, (q.y - a.y) / len);
    Some(sim::map::Door { edge: e, at: Vec2::new((a.x + q.x) * 0.5, (a.y + q.y) * 0.5), along, out: Vec2::new(along.y * sgn, -along.x * sgn), wall_len: len })
}

pub const MIN_GARAGE_M2: f32 = 12.0;

pub(crate) struct DriveGrid {
    w: i32,
    h: i32,
    solid: Vec<bool>,
    closed: Vec<bool>,
    goal: Vec<bool>,
}

const DG: f32 = 0.5;

impl DriveGrid {
    pub(crate) fn new(m: &MapData, half_width: f32) -> DriveGrid {
        let (w, h) = ((m.width / DG).ceil() as i32, (m.height / DG).ceil() as i32);
        let mut solid = vec![false; (w * h) as usize];
        let mut goal = vec![false; (w * h) as usize];
        let stamp = |v: &mut Vec<bool>, lo: Vec2, hi: Vec2, f: &dyn Fn(Vec2) -> bool| {
            for y in ((lo.y / DG).floor() as i32).max(0)..=((hi.y / DG).ceil() as i32).min(h - 1) {
                for x in ((lo.x / DG).floor() as i32).max(0)..=((hi.x / DG).ceil() as i32).min(w - 1) {
                    let c = Vec2::new((x as f32 + 0.5) * DG, (y as f32 + 0.5) * DG);
                    if f(c) {
                        v[(y * w + x) as usize] = true;
                    }
                }
            }
        };
        let obs = Obstacles::new(m);
        for (lo, hi, o, _) in &obs.polys {
            stamp(&mut solid, *lo, *hi, &|c| point_in_polygon(c, o));
        }
        for a in m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Carriageway) {
            let (lo, hi) = sim::map::bbox(&a.polygon);
            stamp(&mut goal, lo, hi, &|c| a.contains(c));
        }
        for way in m.roads.iter().chain(m.alleys.iter()).filter(|w| w.drawn) {
            let r = way.width * 0.5 + 0.2;
            for s in way.points.windows(2) {
                let lo = Vec2::new(s[0].x.min(s[1].x) - r, s[0].y.min(s[1].y) - r);
                let hi = Vec2::new(s[0].x.max(s[1].x) + r, s[0].y.max(s[1].y) + r);
                stamp(&mut goal, lo, hi, &|c| sim::map::dist_seg(c, s[0], s[1]) <= r);
            }
        }
        let k = (half_width / DG).ceil() as i32;
        let mut closed = solid.clone();
        for y in 0..h {
            for x in 0..w {
                if !solid[(y * w + x) as usize] {
                    continue;
                }
                for dy in -k..=k {
                    for dx in -k..=k {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx >= 0 && ny >= 0 && nx < w && ny < h && ((dx * dx + dy * dy) as f32) * DG * DG <= half_width * half_width {
                            closed[(ny * w + nx) as usize] = true;
                        }
                    }
                }
            }
        }
        DriveGrid { w, h, solid, closed, goal }
    }

    fn cell(&self, p: Vec2) -> Option<(i32, i32)> {
        let (x, y) = ((p.x / DG).floor() as i32, (p.y / DG).floor() as i32);
        (x >= 0 && y >= 0 && x < self.w && y < self.h).then_some((x, y))
    }

    fn centre(&self, c: (i32, i32)) -> Vec2 {
        Vec2::new((c.0 as f32 + 0.5) * DG, (c.1 as f32 + 0.5) * DG)
    }

    pub(crate) fn route(&self, from: Vec2, max: f32) -> Option<Vec<Vec2>> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let start = self.cell(from)?;
        let idx = |c: (i32, i32)| (c.1 * self.w + c.0) as usize;
        if self.closed[idx(start)] {
            return None;
        }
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
            if d > dist[li((x, y))] {
                continue;
            }
            if self.goal[idx((x, y))] {
                end = Some((x, y));
                break;
            }
            if d > (max / DG) as u32 * 10 {
                break;
            }
            for (dx, dy, c) in [(1, 0, 10), (-1, 0, 10), (0, 1, 10), (0, -1, 10), (1, 1, 14), (1, -1, 14), (-1, 1, 14), (-1, -1, 14)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < x0 || ny < y0 || nx >= x0 + side || ny >= y0 + side || nx < 0 || ny < 0 || nx >= self.w || ny >= self.h || self.closed[idx((nx, ny))] {
                    continue;
                }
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
            while j > k + 1 && !self.clear(*out.last().unwrap(), pts[j]) {
                j -= 1;
            }
            out.push(pts[j]);
            k = j;
        }
        Some(out)
    }

    fn squeeze(&self, a: Vec2, b: Vec2) -> bool {
        let d = unit(a, b);
        let side = Vec2::new(-d.y * 0.95, d.x * 0.95);
        let n = ((b.x - a.x).hypot(b.y - a.y) / (DG * 0.5)).ceil().max(1.0) as usize;
        (0..=n).all(|i| {
            let t = i as f32 / n as f32;
            let c = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            [Vec2::new(c.x + side.x, c.y + side.y), c, Vec2::new(c.x - side.x, c.y - side.y)]
                .iter()
                .all(|q| self.cell(*q).is_some_and(|k| !self.solid[(k.1 * self.w + k.0) as usize]))
        })
    }

    fn clear(&self, a: Vec2, b: Vec2) -> bool {
        let n = ((b.x - a.x).hypot(b.y - a.y) / (DG * 0.5)).ceil().max(1.0) as usize;
        (0..=n).all(|i| {
            let t = i as f32 / n as f32;
            self.cell(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)).is_some_and(|c| !self.closed[(c.1 * self.w + c.0) as usize])
        })
    }
}

fn drive_strips(line: &[Vec2], width: f32, surface: Option<sim::map::StreetSurface>) -> Vec<sim::map::YardObject> {
    line.windows(2)
        .filter(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y) > 0.05)
        .enumerate()
        .map(|(k, w)| {
            let dir = unit(w[0], w[1]);
            let lead = if k == 0 { 0.0 } else { width * 0.5 };
            let start = Vec2::new(w[0].x - dir.x * lead, w[0].y - dir.y * lead);
            let len = (w[1].x - w[0].x).hypot(w[1].y - w[0].y) + lead + width * 0.5;
            sim::map::YardObject { colour: None, surface, kind: sim::map::YardKind::Driveway, outline: strip(start, dir, len, width), height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated }
        })
        .collect()
}
