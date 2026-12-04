
use area::geom::{line_length, polyline_at, polyline_locate};
use crate::streets;
use sim::core::rng::Rng;
use sim::map::{dist_seg, dist_to_way, door_of, point_in_polygon, BuildingKind, MapData, Prop, PropKind, Vec2, Way};

const SALT: u64 = 0x57EE_7F00_0000_0013;
const SIGNED_M: f32 = 12.0;
const MAILBOX: f32 = 0.6;
const HYDRANT_GAP_M: f32 = 40.0;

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
    if w.points.len() < 2 { return Vec::new(); }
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
                .flat_map(|(rj, o)| along_from(o, p, 8.0).into_iter().filter_map(move |q| { let l = q.dist(p); (l > 3.0).then(|| (rj, (q - p) / l)) }))
                .collect();
            if arms.len() >= 3 { out.push((p, arms)); }
        }
    }
    out
}

pub fn add_street_furniture(m: &mut MapData, seed: u64) {
    m.build_index();
    let mut rng = Rng::new(seed ^ SALT);
    let mut placed: Vec<Prop> = Vec::new();
    let put = |m: &MapData, placed: &mut Vec<Prop>, kind: PropKind, p: Vec2| -> bool {
        if free(m, p, placed) && !footway(m, p) {
            placed.push(Prop { kind, pos: p });
            true
        } else {
            false
        }
    };

    let mut post_box = m.props.iter().any(|p| p.kind == PropKind::PostBox);
    for (c, arms) in junctions(m) {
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
        for (r, d) in &arms {
            let w = &m.roads[*r];
            for (ahead, side) in [(2.8, 1.0), (2.8, -1.0), (4.8, 1.0), (4.8, -1.0)] {
                let (s, off) = (widest * 0.5 + ahead, w.width * 0.5 + 0.45);
                spots.push(c + *d * s + d.perp() * (off * side));
            }
        }
        let named: std::collections::BTreeSet<&String> = arms.iter().filter_map(|(r, _)| m.roads[*r].name.as_ref().filter(|_| !m.roads[*r].service)).collect();
        if named.len() < 2 || m.props.iter().chain(&placed).any(|q| q.kind == PropKind::StreetSign && q.pos.dist(c) < SIGNED_M) { continue }
        let want_signs = if arms.len() >= 4 { 2 } else { 1 };
        let mut signs_here: Vec<Vec2> = Vec::new();
        for p in spots {
            if signs_here.len() >= want_signs { break }
            if signs_here.iter().any(|q| q.dist(p) < widest.max(6.0)) { continue }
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
            if put(m, &mut placed, pk, p) { m.prop_facing.push((p, *d)); }
        }
        if !post_box {
            let (r1, d1) = arms[arms.len() - 1];
            let off = streets::kit(&m.roads[r1], true);
            post_box = put(m, &mut placed, PropKind::PostBox, c + d1 * (off + 4.0) - d1.perp() * off);
        }
    }

    for w in m.roads.clone().iter().filter(|w| w.width <= 14.0 && !w.service && w.kerbed()) {
        let total = w.along_to(w.points.len() - 1);
        let (mut s, mut left) = (30.0 + rng.unit_f32() * 40.0, true);
        while s < total {
            let p = beside(w, s, left);
            let spaced = !placed.iter().chain(m.props.iter()).any(|q| q.kind == PropKind::Hydrant && q.pos.dist(p) < HYDRANT_GAP_M);
            if spaced && put(m, &mut placed, PropKind::Hydrant, p) {
                left = !left;
                s += 90.0;
            } else {
                s += 4.0;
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
            if put(m, &mut placed, PropKind::Mailbox, d.at + d.out * to_kerb + d.along * side) { break; }
        }
    }

    let count = |k: &[BuildingKind]| m.buildings.iter().filter(|b| k.contains(&b.kind)).count();
    let (houses, attached) = (count(&[BuildingKind::House]), count(&[BuildingKind::Terrace, BuildingKind::Apartments]));
    let attached_share = attached as f32 / (houses + attached).max(1) as f32;
    let poles = !m.wires.is_empty() || (houses >= 4 && attached_share < 0.45 && !sim::map::dense_core(m));
    let len = |w: &Way| w.along_to(w.points.len() - 1);
    if poles {
        let total = |ws: &[Way]| ws.iter().map(len).sum::<f32>();
        let alley_share = total(&m.alleys) / total(&m.roads).max(1.0);
        let mut lines: Vec<Way> = m.alleys.clone();
        if alley_share < 0.35 { lines.extend(m.roads.iter().filter(|w| w.width <= 12.0 && !w.service).cloned()); }
        for w in &lines {
            let left = w.name.as_deref().map_or(rng.unit_f32() < 0.5, |n| n.len() % 2 == 0);
            let mut s = rng.unit_f32() * 20.0;
            while s < len(w) {
                let done = [0.0f32, 2.0, -2.0, 4.0].into_iter().any(|k| put(m, &mut placed, PropKind::UtilityPole, beside(w, (s + k).clamp(0.0, len(w)), left)));
                s += if done { 38.0 } else { 6.0 };
            }
        }
    }
    let spacing = 34.0;
    let mut facing = Vec::new();
    for (w, gap) in m.roads.iter().filter(|w| !w.service && !w.unlit && (w.lit || w.kerbed() || w.width >= 6.0)).map(|w| (w, spacing)).chain(m.alleys.iter().filter(|w| !w.unlit).map(|w| (w, 45.0))).chain(m.paths.iter().filter(|w| w.lit).map(|w| (w, 40.0))) {
        let (mut s, mut left) = (4.0 + rng.unit_f32() * (gap - 8.0), rng.unit_f32() < 0.5);
        while s < len(w) {
            let p = beside(w, s, left);
            let spaced = !placed.iter().chain(m.props.iter()).any(|q| q.kind == PropKind::Streetlamp && q.pos.dist(p) < gap * 0.4);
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
    for w in m.roads.iter().filter(|w| w.drawn && !w.service && len(w) >= 60.0) {
        let total = len(w);
        let side_left = m.driving_side == sim::map::DrivingSide::Left;
        let mut s = 22.0 + rng.unit_f32() * 25.0;
        while s < total - 15.0 {
            let p = beside(w, s, side_left);
            let near = placed.iter().chain(&m.props).any(|q| matches!(q.kind, PropKind::SpeedLimitSign | PropKind::SpeedZoneSign) && q.pos.dist(p) < 85.0);
            if !near && put(m, &mut placed, PropKind::SpeedLimitSign, p) {
                let (_, u) = w.at(s);
                facing.push((p, -u));
                s += 110.0;
            } else {
                s += 14.0;
            }
        }
    }
    for a in m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::CarPark && sim::map::signed_area(&a.polygon).abs() >= 300.0) {
        let n = a.polygon.len();
        for i in 0..n {
            let (u0, u1) = (a.polygon[i], a.polygon[(i + 1) % n]);
            let d = u0.dist(u1);
            if d < 14.0 { continue; }
            let count = (d / 28.0).floor().max(1.0) as usize;
            let inward = (area::geom::centroid(&a.polygon) - u0.lerp(u1, 0.5)).norm();
            for k in 0..count {
                let p = u0.lerp(u1, (k as f32 + 0.5) / count as f32) + inward * 0.9;
                let spaced = !placed.iter().chain(&m.props).any(|q| q.kind == PropKind::Streetlamp && q.pos.dist(p) < 20.0);
                if spaced && put(m, &mut placed, PropKind::Streetlamp, p) {
                    facing.push((p, -inward.perp()));
                }
            }
        }
    }
    m.prop_facing.extend(facing);
    benches(m, &mut rng, &mut placed);
    public_street_kit(m, &mut rng, &mut placed);
    m.props.extend(placed);
}

fn public_street_kit(m: &mut MapData, rng: &mut Rng, placed: &mut Vec<Prop>) {
    use area::FixtureKind;
    let has_near = |m: &MapData, placed: &[Prop], kind: PropKind, p: Vec2, r: f32| {
        m.props.iter().chain(placed).any(|q| q.kind == kind && q.pos.dist(p) < r)
    };
    let put_fix = |m: &mut MapData, placed: &mut Vec<Prop>, k: FixtureKind, p: Vec2, f: Vec2| -> bool {
        if free(m, p, placed) && !footway(m, p) {
            placed.push(Prop { kind: PropKind::Fixture(k), pos: p });
            m.prop_facing.push((p, f));
            true
        } else {
            false
        }
    };
    for w in m.roads.clone().iter().filter(|w| w.drawn && !w.service && w.kerbed()) {
        let total = w.along_to(w.points.len() - 1);
        let mut s = 14.0 + rng.unit_f32() * 14.0;
        let mut left = true;
        while s < total - 8.0 {
            let p = beside(w, s, left);
            let (_, u) = w.at(s);
            let f = if left { -u.perp() } else { u.perp() };
            if !has_near(m, placed, PropKind::Fixture(FixtureKind::WasteBin), p, 34.0) && put_fix(m, placed, FixtureKind::WasteBin, p, f) {
                left = !left;
                s += 42.0;
            } else {
                s += 8.0;
            }
        }
    }
    let mut rec_placed = 0usize;
    let mut cam_placed = 0usize;
    let mut planter_placed = 0usize;
    let mut bollard_placed = 0usize;
    for bi in 0..m.buildings.len() {
        let commercial = matches!(m.buildings[bi].kind, BuildingKind::Shop | BuildingKind::Restaurant) || !m.stores_in(bi).is_empty();
        if !commercial {
            continue;
        }
        let Some(d) = door_of(&m.buildings[bi], &m.roads) else { continue };
        if planter_placed < 10 {
            let p = d.at + d.out * 0.85 + d.along * 1.9;
            if !has_near(m, placed, PropKind::Fixture(FixtureKind::Planter), p, 6.0) && put_fix(m, placed, FixtureKind::Planter, p, d.out) {
                planter_placed += 1;
            }
        }
        if bollard_placed < 14 {
            for sgn in [-1.0f32, 1.0] {
                let p = d.at + d.out * 1.2 + d.along * (1.35 * sgn);
                if !has_near(m, placed, PropKind::Fixture(FixtureKind::Bollard), p, 1.5) && put_fix(m, placed, FixtureKind::Bollard, p, d.out) {
                    bollard_placed += 1;
                }
            }
        }
        if cam_placed < 6 {
            let p = d.at + d.out * 0.65 - d.along * 2.2;
            if !has_near(m, placed, PropKind::Fixture(FixtureKind::Camera), p, 24.0) && put_fix(m, placed, FixtureKind::Camera, p, d.out) {
                cam_placed += 1;
            }
        }
        if rec_placed < 3 {
            let p = d.at + d.out * 1.2 + d.along * 3.6;
            if !has_near(m, placed, PropKind::Fixture(FixtureKind::Recycling), p, 36.0) && put_fix(m, placed, FixtureKind::Recycling, p, d.out) {
                rec_placed += 1;
            }
        }
    }
    for (c, arms) in junctions(m) {
        if cam_placed >= 8 {
            break;
        }
        let (r0, d0) = arms[0];
        let w = &m.roads[r0];
        let off = streets::kit(w, true);
        let p = c + d0 * (w.width * 0.5 + 3.5) + d0.perp() * off;
        if !has_near(m, placed, PropKind::Fixture(FixtureKind::Camera), p, 28.0) && put_fix(m, placed, FixtureKind::Camera, p, -d0) {
            cam_placed += 1;
        }
    }
}

fn benches(m: &mut MapData, rng: &mut Rng, placed: &mut Vec<Prop>) {
    let parks: Vec<Vec<Vec2>> = m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Park && sim::map::signed_area(&a.polygon).abs() >= 200.0).map(|a| a.polygon.clone()).collect();
    for w in m.paths.clone().iter().filter(|w| w.foot_access != Some(sim::map::FootAccess::Private) && !w.is_bridge()) {
        let total = w.along_to(w.points.len() - 1);
        let mut s = 6.0 + rng.unit_f32() * 25.0;
        while s < total {
            let (q, u) = w.at(s);
            let side = if rng.unit_f32() < 0.5 { 1.0 } else { -1.0 };
            let p = q + u.perp() * ((w.width * 0.5 + 0.55) * side);
            let ok = parks.iter().any(|o| point_in_polygon(p, o)) && !m.roads.iter().any(|r| dist_to_way(p, r) < r.outer_half() + 2.0) && !placed.iter().any(|b| b.kind == PropKind::Bench && b.pos.dist(p) < 30.0);
            if ok && free(m, p, placed) {
                placed.push(Prop { kind: PropKind::Bench, pos: p });
                m.prop_facing.push((p, -u.perp() * side));
                let bin = p + u * 1.6;
                if rng.unit_f32() < 0.4 && free(m, bin, placed) { placed.push(Prop { kind: PropKind::Bin, pos: bin }); }
                s += 40.0;
            } else {
                s += 5.0;
            }
        }
    }
    let walked = |o: &[Vec2]| m.paths.iter().flat_map(|w| &w.points).any(|p| point_in_polygon(*p, o));
    let nested = |o: &[Vec2]| parks.iter().any(|q| q.as_slice() != o && point_in_polygon(crate::plots::centroid(o), q) && sim::map::signed_area(q).abs() > sim::map::signed_area(o).abs());
    let lone: Vec<&Vec<Vec2>> = parks.iter().filter(|o| !walked(o) && !nested(o)).collect();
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
                (point_in_polygon(p, o) && free(m, p, placed) && !placed.iter().any(|b| b.kind == PropKind::Bench && b.pos.dist(p) < 12.0)).then_some((p, f))
            });
            if let Some((p, f)) = spot {
                placed.push(Prop { kind: PropKind::Bench, pos: p });
                m.prop_facing.push((p, f));
            }
        }
    }
}
