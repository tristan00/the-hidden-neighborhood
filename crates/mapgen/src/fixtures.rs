use crate::{signage, streets};
use area::{Area, CrossingMarkings, FixtureKind};
use sim::map::{dist_to_boundary, dist_to_way, nearest_on_boundary, point_in_polygon, AreaKind, Crossing, FixtureDetail, MapData, Prop, PropKind, Vec2};

const CROSSING_GAP_M: f32 = 3.0;
const HUMP_HALF_M: f32 = 1.9;
const RAMP_HALF_M: f32 = 0.9;
const SAME_M: f32 = 6.0;

pub fn kind(k: FixtureKind) -> Option<PropKind> {
    Some(match k {
        FixtureKind::StreetLight => PropKind::Streetlamp,
        FixtureKind::Hydrant => PropKind::Hydrant,
        FixtureKind::UtilityPole => PropKind::UtilityPole,
        FixtureKind::StopSign => PropKind::StopSign,
        FixtureKind::GiveWay => PropKind::GiveWaySign,
        FixtureKind::TrafficSignals => PropKind::TrafficLight,
        FixtureKind::SpeedLimit => PropKind::SpeedLimitSign,
        FixtureKind::SpeedZone => PropKind::SpeedZoneSign,
        FixtureKind::StreetNameSign => PropKind::StreetSign,
        FixtureKind::PostBox => PropKind::PostBox,
        FixtureKind::Bench => PropKind::Bench,
        FixtureKind::Drain | FixtureKind::Crossing | FixtureKind::UnmarkedCrossing | FixtureKind::KerbRamp | FixtureKind::TrafficCalming | FixtureKind::TurningCircle => return None,
        k => PropKind::Fixture(k),
    })
}

fn in_road(k: FixtureKind) -> bool {
    matches!(k, FixtureKind::Manhole | FixtureKind::Gate | FixtureKind::LiftGate | FixtureKind::Bollard | FixtureKind::CycleBarrier | FixtureKind::MiniRoundabout)
}

pub fn crossings(m: &mut MapData, a: &Area) {
    let rank = |k: FixtureKind| match k { FixtureKind::Crossing => 0, FixtureKind::UnmarkedCrossing => 1, FixtureKind::KerbRamp => 2, _ => 3 };
    let mut list: Vec<&area::Fixture> = a.fixtures.iter().collect();
    list.sort_by_key(|f| rank(f.kind));
    for f in list {
        let Some((ri, _, d, q, u)) = signage::nearest(m, f.position) else { continue };
        let w = &m.roads[ri];
        if d > w.width * 0.5 + if f.kind == FixtureKind::KerbRamp { w.outer_half() } else { 1.0 } { continue }
        let detail = f.crossing.unwrap_or_default();
        let calming = f.kind == FixtureKind::TrafficCalming && f.model.as_deref().is_none_or(|t| ["hump", "bump", "table", "cushion"].iter().any(|k| t.contains(k)));
        if calming || detail.raised == Some(true) {
            let half = (w.width * 0.5 - 0.35).max(0.5);
            let p = |s: f32, t: f32| q + u * s + u.perp() * t;
            let outline = vec![p(-HUMP_HALF_M, -half), p(HUMP_HALF_M, -half), p(HUMP_HALF_M, half), p(-HUMP_HALF_M, half)];
            if !m.areas.iter().any(|a| a.kind == AreaKind::Hump && dist_to_boundary(&a.polygon, q) < 4.0) && outline.iter().all(|p| m.in_bounds(*p)) { m.areas.push(sim::map::Area::new(AreaKind::Hump, outline)); }
        }
        let (marks, along, at, width) = match f.kind {
            FixtureKind::Crossing => (Some(detail.markings.unwrap_or(CrossingMarkings::Marked)), u, q, w.width),
            FixtureKind::UnmarkedCrossing => (None, u, q, w.width),
            FixtureKind::KerbRamp => {
                let side = if u.cross(f.position - q) > 0.0 { 1.0 } else { -1.0 };
                (None, u, q + u.perp() * (side * w.width * 0.5), RAMP_HALF_M * 2.0)
            }
            _ => continue,
        };
        if m.in_bounds(at) && !m.crossings.iter().any(|c| c.at.dist(at) < CROSSING_GAP_M) {
            m.crossings.push(Crossing { at, along, width, marks, signals: detail.signals == Some(true), island: detail.island == Some(true), tactile: detail.tactile == Some(true), kerb: detail.kerb });
        }
    }
}

fn settle(m: &MapData, f: &area::Fixture) -> Vec2 {
    let mut p = f.position;
    if let Some(b) = m.buildings.iter().find(|b| point_in_polygon(p, &b.footprint)) {
        let (q, _) = nearest_on_boundary(&b.footprint, p);
        p = q + (q - p) / q.dist(p).max(1e-3) * 0.3;
    }
    if in_road(f.kind) { return p }
    let Some((ri, _, _, q, u)) = signage::nearest(m, p) else { return p };
    let pole = matches!(f.kind, FixtureKind::StreetLight | FixtureKind::UtilityPole | FixtureKind::Pole | FixtureKind::TrafficSign | FixtureKind::StreetNameSign | FixtureKind::StopSign | FixtureKind::GiveWay | FixtureKind::SpeedLimit | FixtureKind::SpeedZone | FixtureKind::TrafficSignals);
    if !m.footing(p).cover.carriageway() {
        if pole && (m.roads.iter().any(|w| w.drawn && streets::in_walk(w, p)) || m.paths.iter().any(|w| w.foot_access != Some(sim::map::FootAccess::Private) && dist_to_way(p, w) < w.width * 0.5 - 0.25)) && q.dist(p) > 0.3 {
            let side = if u.cross(p - q) > 0.0 { 1.0 } else { -1.0 };
            let kerb = q + u.perp() * ((m.roads[ri].width * 0.5 + 0.32) * side);
            if m.in_bounds(kerb) && !m.footing(kerb).cover.carriageway() && !m.is_blocked(kerb) {
                return kerb;
            }
        }
        return p;
    }
    let left = u.cross(p - q) > 0.0;
    q + u.perp() * (streets::kit(&m.roads[ri], left) * if left { 1.0 } else { -1.0 })
}

pub fn add_observed(m: &mut MapData, a: &Area) {
    m.build_index();
    let known = |k: PropKind| a.known.fixtures.iter().any(|f| !f.is_signage() && kind(*f) == Some(k));
    let observed: Vec<(PropKind, Vec2)> = a.fixtures.iter().filter(|f| !f.kind.is_signage()).filter_map(|f| Some((kind(f.kind)?, settle(m, f)))).filter(|(_, p)| m.in_bounds(*p)).collect();
    m.retain_props(|_, p| matches!(p.kind, PropKind::Tree | PropKind::Hedge | PropKind::Bin | PropKind::Compost | PropKind::Dumpster) || !known(p.kind) && !observed.iter().any(|(k, q)| *k == p.kind && p.pos.dist(*q) < SAME_M));
    for (k, p) in observed {
        if !m.props.iter().any(|q| q.kind == k && q.pos.dist(p) < 0.3) { m.props.push(Prop { kind: k, pos: p }); }
    }
}

fn facing(m: &MapData, k: FixtureKind, p: Vec2) -> Option<(Vec2, f32)> {
    let near = |ws: &mut dyn Iterator<Item = &sim::map::Way>| ws.filter(|w| w.points.len() >= 2).map(|w| {
        let (_, d, q, u) = area::geom::nearest_on_polyline(&w.points, p);
        (d - w.width * 0.5, q, u, w.width)
    }).min_by(|a, b| a.0.total_cmp(&b.0));
    let barrier = matches!(k, FixtureKind::Gate | FixtureKind::LiftGate | FixtureKind::CycleBarrier);
    let (d, _, u, width) = if barrier || matches!(k, FixtureKind::Bench | FixtureKind::PicnicTable | FixtureKind::WasteBin) {
        near(&mut m.paths.iter().chain(&m.roads).chain(&m.alleys))?
    } else {
        near(&mut m.roads.iter().filter(|w| !w.service))?
    };
    if barrier { return (d < 1.0).then_some((u, width)) }
    let (_, toward, _, _) = near(&mut m.paths.iter().chain(&m.roads).chain(&m.alleys))?;
    let side = if (toward - p).dot(u.perp()) >= 0.0 { 1.0 } else { -1.0 };
    Some((u.perp() * side, width))
}

pub fn details(m: &mut MapData, a: &Area) {
    for f in &a.fixtures {
        let Some(k) = kind(f.kind) else { continue };
        let near = if f.kind.is_signage() { f.position } else { settle(m, f) };
        let Some((i, pos)) = m.props.iter().enumerate().filter(|(i, p)| p.kind == k && m.detail_of(*i).is_none() && p.pos.dist(near) < if f.kind.is_signage() { 20.0 } else { 0.5 }).min_by(|(_, x), (_, y)| x.pos.dist(near).total_cmp(&y.pos.dist(near))).map(|(i, p)| (i, p.pos)) else { continue };
        let usual = if f.kind.is_signage() { None } else { facing(m, f.kind, pos) };
        let barrier = matches!(f.kind, FixtureKind::Gate | FixtureKind::LiftGate | FixtureKind::CycleBarrier);
        let way = f.direction_deg.map(|d| Vec2::new(d.to_radians().sin(), d.to_radians().cos())).or(usual.map(|u| u.0));
        if let Some(v) = way {
            m.prop_facing.retain(|(q, _)| *q != pos);
            m.prop_facing.push((pos, v));
        }
        if k == PropKind::StreetSign { if let Some(v) = way { if let Some(n) = named(m, pos, f.text.as_deref()) { m.sign_names.push((pos, n, v)); } } }
        let size = usual.filter(|_| barrier).map(|u| Vec2::new(u.1.max(1.2), 0.12));
        let height_m = f.height_m.filter(|h| h.is_finite() && *h > 0.0);
        m.fixture_details.push(FixtureDetail { prop: i as u32, height_m, speed_limit_kph: f.speed_limit_kph, model: f.model.as_deref().map(|m| if m == "basketswing" { "basket_swing" } else { m }.to_owned()), text: f.text.clone(), crossing: f.crossing, colour: None, size, facing: way, recorded: true });
    }
}

fn named(m: &MapData, p: Vec2, text: Option<&str>) -> Option<String> {
    let first = text?.split_whitespace().next()?.to_lowercase();
    m.roads.iter().filter(|w| dist_to_way(p, w) < 25.0).filter_map(|w| w.name.clone()).find(|n| n.to_lowercase().starts_with(&first))
}

pub fn place(m: &mut MapData, k: FixtureKind, pos: Vec2, facing: Vec2, model: Option<&str>, size: Option<Vec2>) {
    m.props.push(Prop { kind: PropKind::Fixture(k), pos });
    m.prop_facing.push((pos, facing));
    m.fixture_details.push(FixtureDetail { prop: m.props.len() as u32 - 1, model: model.map(str::to_owned), size, facing: Some(facing), ..Default::default() });
}

pub fn synthesize_wires(m: &mut MapData) {
    let poles: Vec<(usize, Vec2)> = m.props.iter().enumerate().filter(|(_, p)| p.kind == PropKind::UtilityPole).map(|(i, p)| (i, p.pos)).collect();
    let height = |i: usize| m.fixture_details.iter().find(|d| d.prop == poles[i].0 as u32).and_then(|d| d.height_m).unwrap_or(9.0).clamp(3.0, 25.0) - 0.4;
    if m.wires.is_empty() && poles.len() >= 2 {
        let axes: Vec<_> = poles.iter().map(|(_, p)| m.nearest_road_segment(*p).map(|(i, _, on, dir)| (i, on, dir))).collect();
        let mut pairs = std::collections::BTreeSet::new();
        for (i, (_, a)) in poles.iter().enumerate() {
            let Some((road, on, dir)) = axes[i] else { continue };
            let side_a = (*a - on).dot(dir.perp());
            for sign in [-1.0, 1.0] {
                let next = poles.iter().enumerate().filter_map(|(j, (_, b))| {
                    let (other, near, _) = axes[j]?;
                    let len = b.dist(*a);
                    let along = (*b - *a).dot(dir);
                    let side_b = (*b - near).dot(dir.perp());
                    let same = road == other || m.roads[road].name.is_some() && m.roads[road].name == m.roads[other].name;
                    if i == j || !same || !(5.0..48.0).contains(&len) || along * sign < len * 0.75 || side_a * side_b < -0.5 { return None }
                    let clear = (1..6).all(|k| {
                        let t = k as f32 / 6.0;
                        let p = a.lerp(*b, t);
                        let z = (m.terrain_height(*a) + height(i)) * (1.0 - t) + (m.terrain_height(*b) + height(j)) * t - 0.6;
                        dist_to_way(p, &m.roads[road]) <= m.roads[road].outer_half() + 4.0 && !m.buildings.iter().any(|b| b.contains(p) && sim::map::roof_height(b, p) > z - 0.2)
                    });
                    clear.then_some((len, j))
                }).min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, j)) = next { pairs.insert((i.min(j), i.max(j))); }
            }
        }
        for (i, j) in pairs {
            m.wires.push(sim::map::Wire { kind: sim::map::WireKind::Power, points: vec![poles[i].1, poles[j].1], height_m: 0.5 * (height(i) + height(j)), heights_m: vec![height(i), height(j)], service_drop: false });
        }
    }
    if poles.is_empty() || m.wires.iter().any(|w| w.service_drop) {
        return;
    }
    let mut served = vec![false; m.buildings.len()];
    for (i, (_, pole_p)) in poles.iter().enumerate() {
        let pole_h = (height(i) - 0.8).clamp(3.2, 9.0);
        let mut cands: Vec<(f32, usize, Vec2, f32)> = m
            .buildings
            .iter()
            .enumerate()
            .filter(|(bi, b)| !served[*bi] && !matches!(b.kind, sim::map::BuildingKind::Shed | sim::map::BuildingKind::Greenhouse) && b.height >= 2.6 && b.footprint.len() >= 3)
            .filter_map(|(bi, b)| {
                let (q, d) = sim::map::nearest_on_boundary(&b.footprint, *pole_p);
                if !(3.0..=22.0).contains(&d) || !m.in_bounds(q) {
                    return None;
                }
                let eave_h = (b.height - 0.35).clamp(2.8, 9.0);
                let clear = (1..5).all(|k| {
                    let t = k as f32 / 5.0;
                    let p = pole_p.lerp(q, t);
                    !m.buildings.iter().enumerate().any(|(j, o)| j != bi && o.contains(p))
                });
                clear.then_some((d, bi, q, eave_h))
            })
            .collect();
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, bi, q, eave_h) in cands.into_iter().take(3) {
            served[bi] = true;
            m.wires.push(sim::map::Wire { kind: sim::map::WireKind::Telephone, points: vec![*pole_p, q], height_m: 0.5 * (pole_h + eave_h), heights_m: vec![pole_h, eave_h], service_drop: true });
        }
    }
}
