use area::geom::{line_length, polyline_at, polyline_locate};
use crate::streets;
use sim::core::rng::Rng;
use sim::map::{
    centroid, dist_seg, dist_to_way, door_of, point_in_polygon, AreaKind, BuildingKind, FixtureDetail, MapData, Prop, PropKind, StreetClass, Vec2, Way,
};

const SALT: u64 = 0x57EE_7F00_0000_0013;
const SIGNED_M: f32 = 12.0;
const MAILBOX: f32 = 0.6;
const HYDRANT_DENSE_M: f32 = 95.0;
const HYDRANT_SPARSE_M: f32 = 115.0;

fn footway(m: &MapData, p: Vec2) -> bool {
    m.roads.iter().any(|w| streets::in_walk(w, p)) || m.paths.iter().any(|w| dist_to_way(p, w) < w.width * 0.5 + 0.2)
}

pub(crate) fn free(m: &MapData, p: Vec2, placed: &[Prop]) -> bool {
    let inb = p.x > 1.0 && p.y > 1.0 && p.x < m.width - 1.0 && p.y < m.height - 1.0;
    inb && !m.is_blocked_scan(p) && !m.footing(p).cover.carriageway()
        && !m.roads.iter().chain(&m.alleys).any(|w| dist_to_way(p, w) < w.width * 0.5 + 0.25)
        && !m.yard_objects.iter().any(|y| point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < 0.3)
        && !m.fences.iter().any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.4))
        && !m.props.iter().chain(placed).any(|q| q.pos.dist(p) < 1.0)
        && m.spawn.dist(p) > 1.5
}

fn beside(w: &Way, s: f32, left: bool) -> Vec2 {
    let (q, u) = w.at(s);
    q + u.perp() * (streets::kit(w, left) * if left { 1.0 } else { -1.0 })
}

fn along_from(w: &Way, p: Vec2, d: f32) -> Vec<Vec2> {
    if w.points.len() < 2 {
        return Vec::new();
    }
    let (s0, total) = (polyline_locate(&w.points, p).0, line_length(&w.points));
    [(s0 > 0.5, (s0 - d).max(0.0)), (total - s0 > 0.5, (s0 + d).min(total))]
        .into_iter()
        .filter(|(ok, _)| *ok)
        .map(|(_, s)| polyline_at(&w.points, s))
        .collect()
}

pub(crate) fn junctions(m: &MapData) -> Vec<(Vec2, Vec<(usize, Vec2)>)> {
    let mut out: Vec<(Vec2, Vec<(usize, Vec2)>)> = Vec::new();
    for (ri, r) in m.roads.iter().enumerate() {
        for &p in &r.points {
            if !m.roads.iter().enumerate().any(|(rj, o)| rj != ri && dist_to_way(p, o) < 1.5) || out.iter().any(|(q, _)| q.dist(p) < 8.0) {
                continue;
            }
            let arms: Vec<(usize, Vec2)> = m.roads.iter().enumerate()
                .filter(|(_, o)| dist_to_way(p, o) <= 1.5)
                .flat_map(|(rj, o)| along_from(o, p, 8.0).into_iter().filter_map(move |q| {
                    let l = q.dist(p);
                    (l > 3.0).then(|| (rj, (q - p) / l))
                }))
                .collect();
            if arms.len() >= 3 {
                out.push((p, arms));
            }
        }
    }
    out
}

fn is_commercial(m: &MapData, bi: usize) -> bool {
    matches!(m.buildings[bi].kind, BuildingKind::Shop | BuildingKind::Restaurant) || !m.stores_in(bi).is_empty()
}

fn road_near_kinds(m: &MapData, w: &Way, pred: impl Fn(usize) -> bool, max_d: f32) -> bool {
    (0..m.buildings.len()).any(|bi| pred(bi) && dist_to_way(centroid(&m.buildings[bi].footprint), w) <= max_d)
}

fn transit_stops(m: &MapData) -> Vec<Vec2> {
    let mut stops: Vec<Vec2> = m.transit.iter().flat_map(|t| t.stops.iter().copied()).collect();
    for p in &m.props {
        if matches!(p.kind, PropKind::Fixture(area::FixtureKind::BusStop | area::FixtureKind::TramStop | area::FixtureKind::Shelter))
            && stops.iter().all(|q| q.dist(p.pos) > 10.0)
        {
            stops.push(p.pos);
        }
    }
    stops
}

pub fn add_street_furniture(m: &mut MapData, seed: u64) {
    m.build_index();
    let mut rng = Rng::new(seed ^ SALT);
    let mut placed: Vec<Prop> = Vec::new();
    let mut details: Vec<(usize, FixtureDetail)> = Vec::new();
    let put = |m: &MapData, placed: &mut Vec<Prop>, kind: PropKind, p: Vec2| -> bool {
        if free(m, p, placed) && !footway(m, p) {
            placed.push(Prop { kind, pos: p });
            true
        } else {
            false
        }
    };

    let mut post_box = m.props.iter().any(|p| p.kind == PropKind::PostBox);
    let juncs = junctions(m);
    for (c, arms) in &juncs {
        let c = *c;
        let public_arms = arms.iter().filter(|(r, _)| !m.roads[*r].service).count();
        if public_arms < 2 {
            continue;
        }
        let widths: Vec<f32> = arms.iter().map(|(r, _)| m.roads[*r].width).collect();
        let widest = widths.iter().cloned().fold(0.0f32, f32::max);
        let (r0, _) = arms[0];
        let e = m.roads[r0].edges[0].max(m.roads[r0].edges[1]);
        let half = m.roads[r0].width * 0.5 + if e.verge_m >= 0.7 { e.verge_m * 0.5 } else { 0.45 };
        let mut by_angle: Vec<Vec2> = arms.iter().map(|(_, d)| *d).collect();
        by_angle.sort_by(|a, b| a.y.atan2(a.x).total_cmp(&b.y.atan2(b.x)));
        let mut spots: Vec<Vec2> = Vec::new();
        for k in [1.02f32, 1.15, 1.35, 1.65] {
            for i in 0..by_angle.len() {
                let (d0, d1) = (by_angle[i], by_angle[(i + 1) % by_angle.len()]);
                let (a0, a1) = (d0.y.atan2(d0.x), d1.y.atan2(d1.x));
                let gap = (a1 - a0).rem_euclid(std::f32::consts::TAU);
                if gap < 0.35 {
                    continue;
                }
                let mid = a0 + gap * 0.5;
                let r = ((half * k + 0.25) / (gap * 0.5).sin().max(0.45)).min(9.5);
                spots.push(Vec2::new(c.x + mid.cos() * r, c.y + mid.sin() * r));
            }
        }
        for (r, d) in arms {
            let w = &m.roads[*r];
            for (ahead, side) in [(2.8, 1.0), (2.8, -1.0), (4.8, 1.0), (4.8, -1.0)] {
                let (s, off) = (widest * 0.5 + ahead, w.width * 0.5 + 0.45);
                spots.push(c + *d * s + d.perp() * (off * side));
            }
        }
        let named: std::collections::BTreeSet<&String> = arms.iter().filter_map(|(r, _)| m.roads[*r].name.as_ref().filter(|_| !m.roads[*r].service)).collect();
        if named.len() >= 2 && !m.props.iter().chain(&placed).any(|q| q.kind == PropKind::StreetSign && q.pos.dist(c) < SIGNED_M) {
            let want_signs = if arms.len() >= 4 { 2 } else { 1 };
            let mut signs_here: Vec<Vec2> = Vec::new();
            for p in spots {
                if signs_here.len() >= want_signs {
                    break;
                }
                if signs_here.iter().any(|q| q.dist(p) < widest.max(6.0)) {
                    continue;
                }
                let kerb_ok = free(m, p, &placed) && (!footway(m, p) || m.kerb_edge(p).abs() < 0.75);
                if kerb_ok && !m.lots.iter().any(|l| l.residential && point_in_polygon(p, &l.outline) && sim::map::dist_to_boundary(&l.outline, p) > 0.8) {
                    placed.push(Prop { kind: PropKind::StreetSign, pos: p });
                    signs_here.push(p);
                    let mut by_corner = arms.clone();
                    by_corner.sort_by(|a, b| (p - c).dot(b.1).total_cmp(&(p - c).dot(a.1)));
                    for (r, d) in by_corner {
                        let Some(n) = m.roads[r].name.clone().filter(|_| !m.roads[r].service) else { continue };
                        if !m.sign_names.iter().any(|(q, o, _)| q.dist(p) < 0.1 && *o == n) {
                            m.sign_names.push((p, n, d));
                        }
                    }
                }
            }
        }
        for (i, (r, d)) in arms.iter().enumerate() {
            let w = &m.roads[*r];
            if w.service || arms.iter().all(|(q, _)| q == r || m.roads[*q].service)
                || w.width >= widest - 0.5 && widths.iter().filter(|x| **x >= widest - 0.5).count() < arms.len()
                || w.width > 10.0
            {
                continue;
            }
            let off = streets::kit(w, true).max(streets::kit(w, false));
            let p = c + *d * (w.width * 0.5 + 5.0) + d.perp() * off;
            let pk = if i % 2 == 1 && arms.len() > 3 && rng.unit_f32() < 0.5 { PropKind::GiveWaySign } else { PropKind::StopSign };
            if put(m, &mut placed, pk, p) {
                m.prop_facing.push((p, *d));
            }
        }
        if !post_box {
            let (r1, d1) = arms[arms.len() - 1];
            let off = streets::kit(&m.roads[r1], true);
            post_box = put(m, &mut placed, PropKind::PostBox, c + d1 * (off + 4.0) - d1.perp() * off);
        }
    }

    let dense = sim::map::dense_core(m);
    let hydrant_gap = if dense { HYDRANT_DENSE_M } else { HYDRANT_SPARSE_M };
    let built: Vec<Vec2> = m
        .buildings
        .iter()
        .filter(|b| !matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage | BuildingKind::Greenhouse))
        .map(|b| centroid(&b.footprint))
        .collect();
    for w in m.roads.iter().filter(|w| w.width <= 16.0 && !w.service && w.kerbed() && !w.is_bridge()) {
        let total = w.along_to(w.points.len() - 1);
        let (mut s, mut left) = (35.0 + rng.unit_f32() * 50.0, true);
        while s < total {
            let p = beside(w, s, left);
            let near_b = built.iter().any(|q| q.dist(p) <= 40.0);
            let spaced = !placed.iter().chain(m.props.iter()).any(|q| q.kind == PropKind::Hydrant && q.pos.dist(p) < hydrant_gap);
            if near_b && spaced && put(m, &mut placed, PropKind::Hydrant, p) {
                left = !left;
                s += 110.0;
            } else {
                s += 8.0;
            }
        }
    }

    for bi in 0..m.buildings.len() {
        let b = &m.buildings[bi];
        if !matches!(b.kind, BuildingKind::House) {
            continue;
        }
        let Some(d) = door_of(b, &m.roads) else { continue };
        let year = m.lots.iter().find(|l| point_in_polygon(d.at, &l.outline)).map_or(0, |l| l.year_built);
        if (1..1950).contains(&year) || rng.unit_f32() >= MAILBOX {
            continue;
        }
        let Some((w, _)) = m.roads.iter().filter(|w| !w.service).map(|w| (w, dist_to_way(d.at, w))).min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        let to_kerb = dist_to_way(d.at, w) - w.width * 0.5 - 0.35;
        if !(2.0..40.0).contains(&to_kerb) || w.edges.iter().any(|e| e.walk_m > 0.0) {
            continue;
        }
        for side in [1.4f32, -1.4, 2.6, -2.6] {
            if put(m, &mut placed, PropKind::Mailbox, d.at + d.out * to_kerb + d.along * side) {
                break;
            }
        }
    }

    let len = |w: &Way| w.along_to(w.points.len() - 1);
    let total_len = |ws: &[Way]| ws.iter().map(len).sum::<f32>();
    let alley_share = total_len(&m.alleys) / total_len(&m.roads).max(1.0);
    let non_out = built.len();
    let has_wires = !m.wires.is_empty();
    let pole_lines: Vec<(&Way, f32)> = m
        .alleys
        .iter()
        .filter(|w| !w.is_bridge() && (has_wires || !dense))
        .map(|w| (w, 40.0))
        .chain(m.roads.iter().filter(|w| {
            if w.is_bridge() || w.width > 16.0 {
                return false;
            }
            let near_urban = road_near_kinds(
                m,
                w,
                |bi| is_commercial(m, bi) || matches!(m.buildings[bi].kind, BuildingKind::Other | BuildingKind::Apartments),
                35.0,
            );
            if w.service {
                w.lit || near_urban
            } else {
                alley_share < 0.35 && (has_wires || near_urban || (!dense && non_out >= 3) || matches!(w.class, Some(StreetClass::Arterial | StreetClass::Collector)))
            }
        }).map(|w| (w, if w.service { 42.0 } else { 36.0 })))
        .collect();
    for &(w, step) in &pole_lines {
        let left = w.name.as_deref().map_or(rng.unit_f32() < 0.5, |n| n.len() % 2 == 0);
        let mut s = rng.unit_f32() * 18.0;
        let wlen = len(w);
        while s < wlen {
            let done = [0.0f32, 2.0, -2.0, 4.0].into_iter().any(|k| {
                let p = beside(w, (s + k).clamp(0.0, wlen), left);
                !placed.iter().chain(&m.props).any(|q| q.kind == PropKind::UtilityPole && q.pos.dist(p) < 18.0)
                    && put(m, &mut placed, PropKind::UtilityPole, p)
            });
            s += if done { step } else { 6.0 };
        }
    }

    let mut facing = Vec::new();
    let lamp_roads: Vec<(&Way, f32)> = m
        .roads
        .iter()
        .filter_map(|w| {
            if w.unlit || w.is_bridge() {
                return None;
            }
            let near_active = road_near_kinds(
                m,
                w,
                |bi| is_commercial(m, bi) || matches!(m.buildings[bi].kind, BuildingKind::Apartments | BuildingKind::Other),
                32.0,
            );
            let major = matches!(w.class, Some(StreetClass::Motorway | StreetClass::Arterial | StreetClass::Collector));
            if w.service {
                (w.lit || near_active).then_some((w, 34.0))
            } else if w.lit || major || near_active {
                Some((w, 22.0))
            } else if w.kerbed() || w.width >= 5.5 {
                Some((w, 26.0))
            } else {
                None
            }
        })
        .chain(m.alleys.iter().filter(|w| !w.unlit && !w.is_bridge()).map(|w| (w, 38.0)))
        .chain(m.paths.iter().filter(|w| w.lit && !w.is_bridge()).map(|w| (w, 32.0)))
        .collect();
    for &(w, gap) in &lamp_roads {
        let (mut s, mut left) = (4.0 + rng.unit_f32() * (gap - 6.0).max(2.0), rng.unit_f32() < 0.5);
        let wlen = len(w);
        while s < wlen {
            let p = beside(w, s, left);
            let spaced = !placed.iter().chain(m.props.iter()).any(|q| q.kind == PropKind::Streetlamp && q.pos.dist(p) < gap * 0.45);
            if spaced && put(m, &mut placed, PropKind::Streetlamp, p) {
                let (q, _) = w.at(s);
                facing.push((p, -((q - p) / p.dist(q).max(1e-3)).perp()));
                left = !left;
                s += gap;
            } else {
                s += 3.0;
            }
        }
    }

    for w in m.roads.iter().filter(|w| w.drawn && !w.service && !w.is_bridge()) {
        let total = len(w);
        let major = matches!(w.class, Some(StreetClass::Motorway | StreetClass::Arterial | StreetClass::Collector));
        if total < if w.speed_limit_kph.is_some() || major { 25.0 } else { 60.0 } {
            continue;
        }
        let gap = if w.speed_limit_kph.is_some() || major { 85.0 } else { 110.0 };
        let side_left = m.driving_side == sim::map::DrivingSide::Left;
        let mut s = (18.0 + rng.unit_f32() * 22.0).min(total * 0.45);
        while s < total - 12.0 {
            let p = beside(w, s, side_left);
            let near = placed.iter().chain(&m.props).any(|q| matches!(q.kind, PropKind::SpeedLimitSign | PropKind::SpeedZoneSign) && q.pos.dist(p) < 70.0);
            if !near && put(m, &mut placed, PropKind::SpeedLimitSign, p) {
                let (_, u) = w.at(s);
                facing.push((p, -u));
                if let Some(kph) = w.speed_limit_kph {
                    details.push((placed.len() - 1, FixtureDetail { speed_limit_kph: Some(kph), facing: Some(-u), ..Default::default() }));
                }
                s += gap;
            } else {
                s += 12.0;
            }
        }
    }

    for a in m.areas.iter().filter(|a| a.kind == AreaKind::CarPark && sim::map::signed_area(&a.polygon).abs() >= 150.0) {
        let area = sim::map::signed_area(&a.polygon).abs();
        let n = a.polygon.len();
        let c = centroid(&a.polygon);
        for i in 0..n {
            let (u0, u1) = (a.polygon[i], a.polygon[(i + 1) % n]);
            let d = u0.dist(u1);
            if d < 10.0 {
                continue;
            }
            let count = (d / 22.0).floor().max(1.0) as usize;
            let inward = (c - u0.lerp(u1, 0.5)).norm();
            for k in 0..count {
                let p = u0.lerp(u1, (k as f32 + 0.5) / count as f32) + inward * 0.9;
                let spaced = !placed.iter().chain(&m.props).any(|q| q.kind == PropKind::Streetlamp && q.pos.dist(p) < 16.0);
                if spaced && put(m, &mut placed, PropKind::Streetlamp, p) {
                    facing.push((p, -inward.perp()));
                }
            }
        }
        if area >= 900.0 && !placed.iter().chain(&m.props).any(|q| q.kind == PropKind::Streetlamp && q.pos.dist(c) < 14.0) {
            if put(m, &mut placed, PropKind::Streetlamp, c) {
                facing.push((c, Vec2::new(1.0, 0.0)));
            }
        }
    }

    let stops = transit_stops(m);
    benches(m, &mut rng, &mut placed, &mut facing, &stops);
    public_street_kit(m, &mut placed, &mut facing, &juncs, &stops);
    let base = m.props.len();
    m.props.extend(placed);
    m.prop_facing.extend(facing);
    for (local, mut d) in details {
        d.prop = (base + local) as u32;
        m.fixture_details.push(d);
    }
}

fn place_at_stops(m: &MapData, placed: &mut Vec<Prop>, facing: &mut Vec<(Vec2, Vec2)>, stops: &[Vec2], kind: PropKind, min_gap: f32, offsets: &[f32]) {
    for &stop in stops {
        let Some((ri, _, _, q, u)) = crate::signage::nearest(m, stop) else { continue };
        let left = u.cross(stop - q) >= 0.0;
        let side = if left { 1.0f32 } else { -1.0 };
        let off = streets::kit(&m.roads[ri], left);
        for &along in offsets {
            let p = q + u * along + u.perp() * (off * side);
            if !m.props.iter().chain(placed.iter()).any(|b| b.kind == kind && b.pos.dist(p) < min_gap)
                && free(m, p, placed)
                && !footway(m, p)
            {
                placed.push(Prop { kind, pos: p });
                facing.push((p, -u.perp() * side));
                break;
            }
        }
    }
}

fn public_street_kit(m: &MapData, placed: &mut Vec<Prop>, facing: &mut Vec<(Vec2, Vec2)>, juncs: &[(Vec2, Vec<(usize, Vec2)>)], stops: &[Vec2]) {
    use area::FixtureKind;
    let has_near = |m: &MapData, placed: &[Prop], kind: PropKind, p: Vec2, r: f32| {
        m.props.iter().chain(placed).any(|q| q.kind == kind && q.pos.dist(p) < r)
    };
    let put_fix = |placed: &mut Vec<Prop>, facing: &mut Vec<(Vec2, Vec2)>, k: FixtureKind, p: Vec2, f: Vec2| -> bool {
        if free(m, p, placed) && !footway(m, p) {
            placed.push(Prop { kind: PropKind::Fixture(k), pos: p });
            facing.push((p, f));
            true
        } else {
            false
        }
    };
    let has_bin = |m: &MapData, placed: &[Prop], p: Vec2, r: f32| {
        has_near(m, placed, PropKind::Fixture(FixtureKind::WasteBin), p, r)
    };

    place_at_stops(m, placed, facing, stops, PropKind::Fixture(FixtureKind::WasteBin), 30.0, &[2.2, -2.2, 3.6, -3.6]);

    let mut rec_placed = 0usize;
    let mut cam_placed = 0usize;
    let mut planter_placed = 0usize;
    let mut bollard_placed = 0usize;
    for bi in 0..m.buildings.len() {
        if !is_commercial(m, bi) {
            continue;
        }
        let Some(d) = door_of(&m.buildings[bi], &m.roads) else { continue };
        let bin_p = d.at + d.out * 1.1 - d.along * 2.1;
        if !has_bin(m, placed, bin_p, 45.0) {
            put_fix(placed, facing, FixtureKind::WasteBin, bin_p, d.out);
        }
        if planter_placed < 10 {
            let p = d.at + d.out * 0.85 + d.along * 1.9;
            if !has_near(m, placed, PropKind::Fixture(FixtureKind::Planter), p, 6.0) && put_fix(placed, facing, FixtureKind::Planter, p, d.out) {
                planter_placed += 1;
            }
        }
        if bollard_placed < 14 {
            for sgn in [-1.0f32, 1.0] {
                let p = d.at + d.out * 1.2 + d.along * (1.35 * sgn);
                if !has_near(m, placed, PropKind::Fixture(FixtureKind::Bollard), p, 1.5) && put_fix(placed, facing, FixtureKind::Bollard, p, d.out) {
                    bollard_placed += 1;
                }
            }
        }
        if cam_placed < 6 {
            let p = d.at + d.out * 0.65 - d.along * 2.2;
            if !has_near(m, placed, PropKind::Fixture(FixtureKind::Camera), p, 24.0) && put_fix(placed, facing, FixtureKind::Camera, p, d.out) {
                cam_placed += 1;
            }
        }
        if rec_placed < 3 {
            let p = d.at + d.out * 1.2 + d.along * 3.6;
            if !has_near(m, placed, PropKind::Fixture(FixtureKind::Recycling), p, 36.0) && put_fix(placed, facing, FixtureKind::Recycling, p, d.out) {
                rec_placed += 1;
            }
        }
    }

    for (c, arms) in juncs {
        let c = *c;
        let busy = arms.iter().any(|(r, _)| matches!(m.roads[*r].class, Some(StreetClass::Arterial | StreetClass::Collector)))
            || (0..m.buildings.len()).any(|bi| is_commercial(m, bi) && centroid(&m.buildings[bi].footprint).dist(c) <= 28.0)
            || m.areas.iter().any(|a| a.kind == AreaKind::Park && a.edge_distance(c) <= 20.0);
        let (r0, d0) = arms[0];
        let (width, off) = (m.roads[r0].width, streets::kit(&m.roads[r0], true));
        if busy {
            let bp = c + d0 * (width * 0.5 + 4.5) - d0.perp() * off;
            if !has_bin(m, placed, bp, 55.0) {
                put_fix(placed, facing, FixtureKind::WasteBin, bp, d0.perp());
            }
        }
        if cam_placed < 8 {
            let p = c + d0 * (width * 0.5 + 3.5) + d0.perp() * off;
            if !has_near(m, placed, PropKind::Fixture(FixtureKind::Camera), p, 28.0) && put_fix(placed, facing, FixtureKind::Camera, p, -d0) {
                cam_placed += 1;
            }
        }
    }
}

fn benches(m: &MapData, rng: &mut Rng, placed: &mut Vec<Prop>, facing: &mut Vec<(Vec2, Vec2)>, stops: &[Vec2]) {
    let parks: Vec<&[Vec2]> = m.areas.iter().filter(|a| a.kind == AreaKind::Park && sim::map::signed_area(&a.polygon).abs() >= 200.0).map(|a| a.polygon.as_slice()).collect();
    for w in m.paths.iter().filter(|w| w.foot_access != Some(sim::map::FootAccess::Private) && !w.is_bridge()) {
        let total = w.along_to(w.points.len() - 1);
        let mut s = 6.0 + rng.unit_f32() * 25.0;
        while s < total {
            let (q, u) = w.at(s);
            let side = if rng.unit_f32() < 0.5 { 1.0 } else { -1.0 };
            let p = q + u.perp() * ((w.width * 0.5 + 0.55) * side);
            let ok = parks.iter().any(|o| point_in_polygon(p, o))
                && !m.roads.iter().any(|r| dist_to_way(p, r) < r.outer_half() + 2.0)
                && !placed.iter().chain(&m.props).any(|b| b.kind == PropKind::Bench && b.pos.dist(p) < 35.0);
            if ok && free(m, p, placed) {
                placed.push(Prop { kind: PropKind::Bench, pos: p });
                facing.push((p, -u.perp() * side));
                let bin = p + u * 1.6;
                if rng.unit_f32() < 0.35
                    && !placed.iter().chain(&m.props).any(|q| q.kind == PropKind::Fixture(area::FixtureKind::WasteBin) && q.pos.dist(bin) < 45.0)
                    && free(m, bin, placed)
                {
                    placed.push(Prop { kind: PropKind::Fixture(area::FixtureKind::WasteBin), pos: bin });
                    facing.push((bin, -u.perp() * side));
                }
                s += 42.0;
            } else {
                s += 5.0;
            }
        }
    }
    let walked = |o: &[Vec2]| m.paths.iter().flat_map(|w| &w.points).any(|p| point_in_polygon(*p, o));
    let nested = |o: &[Vec2]| parks.iter().any(|&q| q != o && point_in_polygon(crate::plots::centroid(o), q) && sim::map::signed_area(q).abs() > sim::map::signed_area(o).abs());
    let lone: Vec<&[Vec2]> = parks.iter().copied().filter(|&o| !walked(o) && !nested(o)).collect();
    for o in lone {
        let area = sim::map::signed_area(o).abs();
        let here = placed.iter().filter(|b| b.kind == PropKind::Bench && point_in_polygon(b.pos, o)).count();
        let (c, n) = (crate::plots::centroid(o), o.len());
        for _ in here..((area / 1500.0).ceil() as usize).min(6) {
            let spot = (0..24).find_map(|_| {
                let (i, t) = (rng.unit_f32() * n as f32, 0.2 + 0.6 * rng.unit_f32());
                let (a, b) = (o[i as usize % n], o[(i as usize + 1) % n]);
                let q = a.lerp(b, t);
                let l = c.dist(q).max(1e-3);
                let f = (c - q) / l;
                let p = q + f * 1.5;
                (point_in_polygon(p, o) && free(m, p, placed) && !placed.iter().chain(&m.props).any(|b| b.kind == PropKind::Bench && b.pos.dist(p) < 16.0)).then_some((p, f))
            });
            if let Some((p, f)) = spot {
                placed.push(Prop { kind: PropKind::Bench, pos: p });
                facing.push((p, f));
            }
        }
    }

    for a in m.areas.iter().filter(|a| matches!(a.kind, AreaKind::Paved | AreaKind::Footway) && sim::map::signed_area(&a.polygon).abs() >= 120.0) {
        let o = &a.polygon;
        let area = sim::map::signed_area(o).abs();
        let want = ((area / 350.0).ceil() as usize).clamp(1, 3);
        let (c, n) = (centroid(o), o.len());
        let mut count = placed.iter().chain(&m.props).filter(|b| b.kind == PropKind::Bench && point_in_polygon(b.pos, o)).count();
        for i in 0..n {
            if count >= want {
                break;
            }
            let q = o[i].lerp(o[(i + 1) % n], 0.5);
            let f = (c - q).norm();
            let p = q + f * 1.4;
            if point_in_polygon(p, o)
                && free(m, p, placed)
                && !footway(m, p)
                && !placed.iter().chain(&m.props).any(|b| b.kind == PropKind::Bench && b.pos.dist(p) < 16.0)
            {
                placed.push(Prop { kind: PropKind::Bench, pos: p });
                facing.push((p, f));
                count += 1;
            }
        }
    }

    place_at_stops(m, placed, facing, stops, PropKind::Bench, 18.0, &[0.0, 2.0, -2.0]);

    for w in m.roads.iter().filter(|w| w.drawn && !w.service && !w.is_bridge() && w.edges.iter().any(|e| e.walk_m >= 2.2)) {
        let total = w.along_to(w.points.len() - 1);
        for left in [true, false] {
            if w.edge(left).walk_m < 2.2 {
                continue;
            }
            let side = if left { 1.0f32 } else { -1.0 };
            let mut s = 14.0;
            while s < total - 10.0 {
                let p = beside(w, s, left);
                let near_shop = (0..m.buildings.len()).any(|bi| is_commercial(m, bi) && centroid(&m.buildings[bi].footprint).dist(p) <= 18.0);
                if near_shop
                    && !placed.iter().chain(&m.props).any(|b| b.kind == PropKind::Bench && b.pos.dist(p) < 35.0)
                    && free(m, p, placed)
                    && !footway(m, p)
                {
                    let (_, u) = w.at(s);
                    placed.push(Prop { kind: PropKind::Bench, pos: p });
                    facing.push((p, -u.perp() * side));
                    s += 36.0;
                } else {
                    s += 10.0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{Area as MapArea, Building, Edge};

    fn box_fp(x: f32, y: f32, w: f32, d: f32) -> Vec<Vec2> {
        vec![Vec2::new(x, y), Vec2::new(x + w, y), Vec2::new(x + w, y + d), Vec2::new(x, y + d)]
    }

    #[test]
    fn scales_bins_hydrants_lights_poles_and_benches_by_land_use() {
        let mut m = MapData { width: 220.0, height: 140.0, ..Default::default() };
        let mut res_road = Way::new(vec![Vec2::new(10.0, 30.0), Vec2::new(210.0, 30.0)], 7.0);
        res_road.lit = true;
        let mut svc = Way::new(vec![Vec2::new(10.0, 95.0), Vec2::new(180.0, 95.0)], 5.5);
        svc.service = true;
        svc.lit = true;
        svc.edges = [Edge { kerb_m: 0.12, verge_m: 0.0, walk_m: 1.5 }; 2];
        m.roads = vec![res_road, svc];
        for i in 0..5 {
            m.buildings.push(Building::new(BuildingKind::House, box_fp(20.0 + i as f32 * 36.0, 40.0, 10.0, 9.0), 6.0));
        }
        m.areas.push(MapArea::new(AreaKind::CarPark, box_fp(20.0, 105.0, 24.0, 16.0)));
        m.areas.push(MapArea::new(AreaKind::Paved, box_fp(130.0, 105.0, 18.0, 14.0)));
        m.build_index();

        add_street_furniture(&mut m, 99);

        let bins = m.props.iter().filter(|p| p.kind == PropKind::Fixture(area::FixtureKind::WasteBin)).count();
        assert_eq!(bins, 0, "quiet residential street should not get 42 m bin scatter");
        let hydrants: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::Hydrant).map(|p| p.pos).collect();
        for i in 0..hydrants.len() {
            for j in i + 1..hydrants.len() {
                assert!(hydrants[i].dist(hydrants[j]) >= HYDRANT_DENSE_M - 0.1);
            }
        }
        let lamps_main = m.props.iter().filter(|p| p.kind == PropKind::Streetlamp && (p.pos.y - 30.0).abs() < 8.0).count();
        assert!(lamps_main >= 6, "200 m lit street should have tightened ~22 m streetlamp spacing, got {lamps_main}");
        assert!(m.props.iter().any(|p| p.kind == PropKind::Streetlamp && (p.pos.y - 95.0).abs() < 8.0));
        assert!(m.props.iter().any(|p| p.kind == PropKind::UtilityPole && (p.pos.y - 95.0).abs() < 8.0));
        assert!(m.props.iter().any(|p| p.kind == PropKind::Bench && p.pos.x > 125.0 && p.pos.y > 100.0));
    }
}
