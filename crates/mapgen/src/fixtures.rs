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
        FixtureKind::Drain => PropKind::Drain,
        FixtureKind::Crossing | FixtureKind::UnmarkedCrossing | FixtureKind::KerbRamp | FixtureKind::TrafficCalming | FixtureKind::TurningCircle | FixtureKind::MiniRoundabout => return None,
        k => PropKind::Fixture(k),
    })
}

fn in_road(k: FixtureKind) -> bool {
    matches!(k, FixtureKind::Manhole | FixtureKind::Drain | FixtureKind::Gate | FixtureKind::LiftGate | FixtureKind::Bollard | FixtureKind::CycleBarrier)
}

fn at(f: &area::Fixture) -> Vec2 {
    Vec2::new(f.position.x, f.position.y)
}

pub fn crossings(m: &mut MapData, a: &Area) {
    let rank = |k: FixtureKind| match k { FixtureKind::Crossing => 0, FixtureKind::UnmarkedCrossing => 1, FixtureKind::KerbRamp => 2, _ => 3 };
    let mut list: Vec<&area::Fixture> = a.fixtures.iter().collect();
    list.sort_by_key(|f| rank(f.kind));
    for f in list {
        let Some((ri, _, d, q, u)) = signage::nearest(m, at(f)) else { continue };
        let w = &m.roads[ri];
        if d > w.width * 0.5 + if f.kind == FixtureKind::KerbRamp { w.outer_half() } else { 1.0 } { continue }
        let detail = f.crossing.unwrap_or_default();
        let calming = f.kind == FixtureKind::TrafficCalming && f.model.as_deref().is_none_or(|t| ["hump", "bump", "table", "cushion"].iter().any(|k| t.contains(k)));
        if calming || detail.raised == Some(true) {
            let half = (w.width * 0.5 - 0.35).max(0.5);
            let p = |s: f32, t: f32| Vec2::new(q.x + u.x * s - u.y * t, q.y + u.y * s + u.x * t);
            let outline = vec![p(-HUMP_HALF_M, -half), p(HUMP_HALF_M, -half), p(HUMP_HALF_M, half), p(-HUMP_HALF_M, half)];
            if !m.areas.iter().any(|a| a.kind == AreaKind::Hump && dist_to_boundary(&a.polygon, q) < 4.0) && outline.iter().all(|p| m.in_bounds(*p)) { m.areas.push(sim::map::Area::new(AreaKind::Hump, outline)); }
        }
        let (marks, along, at, width) = match f.kind {
            FixtureKind::Crossing => (Some(detail.markings.unwrap_or(CrossingMarkings::Marked)), u, q, w.width),
            FixtureKind::UnmarkedCrossing => (None, u, q, w.width),
            FixtureKind::KerbRamp => {
                let side = if (f.position.y - q.y) * u.x - (f.position.x - q.x) * u.y > 0.0 { 1.0 } else { -1.0 };
                (None, u, Vec2::new(q.x - u.y * side * w.width * 0.5, q.y + u.x * side * w.width * 0.5), RAMP_HALF_M * 2.0)
            }
            _ => continue,
        };
        if !m.crossings.iter().any(|c| (c.at.x - at.x).hypot(c.at.y - at.y) < CROSSING_GAP_M) { m.crossings.push(Crossing { at, along, width, marks }); }
    }
}

fn settle(m: &MapData, f: &area::Fixture) -> Vec2 {
    let mut p = at(f);
    if let Some(b) = m.buildings.iter().find(|b| point_in_polygon(p, &b.footprint)) {
        let (q, _) = nearest_on_boundary(&b.footprint, p);
        let l = (q.x - p.x).hypot(q.y - p.y).max(1e-3);
        p = Vec2::new(q.x + (q.x - p.x) / l * 0.3, q.y + (q.y - p.y) / l * 0.3);
    }
    if f.kind == FixtureKind::Drain && !m.footing(p).cover.carriageway() {
        let around = (1..=12).flat_map(|r| (0..16).map(move |k| { let (a, r) = (k as f32 * std::f32::consts::TAU / 16.0, r as f32 * 0.25); Vec2::new(p.x + a.cos() * r, p.y + a.sin() * r) }));
        return around.into_iter().find(|q| m.kerb_edge(*q) < -0.25).unwrap_or(p);
    }
    if in_road(f.kind) || !m.footing(p).cover.carriageway() { return p }
    let Some((ri, _, _, q, u)) = signage::nearest(m, p) else { return p };
    let left = (p.y - q.y) * u.x - (p.x - q.x) * u.y > 0.0;
    let off = streets::kit(&m.roads[ri], left) * if left { 1.0 } else { -1.0 };
    Vec2::new(q.x - u.y * off, q.y + u.x * off)
}

pub fn add_observed(m: &mut MapData, a: &Area) {
    m.build_index();
    let known = |k: PropKind| a.known.fixtures.iter().any(|f| !f.is_signage() && kind(*f) == Some(k));
    let observed: Vec<(PropKind, Vec2)> = a.fixtures.iter().filter(|f| !f.kind.is_signage()).filter_map(|f| Some((kind(f.kind)?, settle(m, f)))).filter(|(_, p)| m.in_bounds(*p)).collect();
    crate::features::retain_props(m, |p| matches!(p.kind, PropKind::Tree | PropKind::Hedge | PropKind::Bin | PropKind::Deck | PropKind::Compost | PropKind::Dumpster) || !known(p.kind) && !observed.iter().any(|(k, q)| *k == p.kind && (p.pos.x - q.x).hypot(p.pos.y - q.y) < SAME_M));
    for (k, p) in observed {
        if !m.props.iter().any(|q| q.kind == k && (q.pos.x - p.x).hypot(q.pos.y - p.y) < 0.3) { m.props.push(Prop { kind: k, pos: p }); }
    }
}

fn facing(m: &MapData, k: FixtureKind, p: Vec2) -> Option<(Vec2, f32)> {
    let on = |w: &sim::map::Way| {
        let s = w.points.windows(2).min_by(|a, b| sim::map::dist_seg(p, a[0], a[1]).total_cmp(&sim::map::dist_seg(p, b[0], b[1]))).unwrap();
        let l = (s[1].x - s[0].x).hypot(s[1].y - s[0].y).max(1e-3);
        Vec2::new((s[1].x - s[0].x) / l, (s[1].y - s[0].y) / l)
    };
    let near = |ws: &mut dyn Iterator<Item = &sim::map::Way>| ws.map(|w| (dist_to_way(p, w) - w.width * 0.5, on(w), w.width)).min_by(|a, b| a.0.total_cmp(&b.0));
    let barrier = matches!(k, FixtureKind::Gate | FixtureKind::LiftGate | FixtureKind::CycleBarrier);
    let (d, u, width) = if barrier || matches!(k, FixtureKind::Bench | FixtureKind::PicnicTable | FixtureKind::WasteBin) {
        near(&mut m.paths.iter().chain(&m.roads).chain(&m.alleys))?
    } else {
        near(&mut m.roads.iter().filter(|w| !w.service))?
    };
    if barrier { return (d < 1.0).then_some((u, width)) }
    let toward = m.paths.iter().chain(&m.roads).chain(&m.alleys).flat_map(|w| w.points.windows(2)).map(|s| { let l2 = ((s[1].x - s[0].x).powi(2) + (s[1].y - s[0].y).powi(2)).max(1e-6); let t = (((p.x - s[0].x) * (s[1].x - s[0].x) + (p.y - s[0].y) * (s[1].y - s[0].y)) / l2).clamp(0.0, 1.0); Vec2::new(s[0].x + (s[1].x - s[0].x) * t, s[0].y + (s[1].y - s[0].y) * t) }).min_by(|a, b| (a.x - p.x).hypot(a.y - p.y).total_cmp(&(b.x - p.x).hypot(b.y - p.y)))?;
    let side = if (toward.x - p.x) * -u.y + (toward.y - p.y) * u.x >= 0.0 { 1.0 } else { -1.0 };
    Some((Vec2::new(-u.y * side, u.x * side), width))
}

pub fn details(m: &mut MapData, a: &Area) {
    for f in &a.fixtures {
        let Some(k) = kind(f.kind) else { continue };
        let near = if f.kind.is_signage() { at(f) } else { settle(m, f) };
        let dist = |p: Vec2| (p.x - near.x).hypot(p.y - near.y);
        let Some((i, pos)) = m.props.iter().enumerate().filter(|(i, p)| p.kind == k && m.detail_of(*i).is_none() && dist(p.pos) < if f.kind.is_signage() { 20.0 } else { 0.5 }).min_by(|(_, x), (_, y)| dist(x.pos).total_cmp(&dist(y.pos))).map(|(i, p)| (i, p.pos)) else { continue };
        let usual = if f.kind.is_signage() { None } else { facing(m, f.kind, pos) };
        let barrier = matches!(f.kind, FixtureKind::Gate | FixtureKind::LiftGate | FixtureKind::CycleBarrier);
        let way = f.direction_deg.map(|d| Vec2::new(d.to_radians().sin(), d.to_radians().cos())).or(usual.map(|u| u.0));
        if let Some(v) = way {
            m.prop_facing.retain(|(q, _)| *q != pos);
            m.prop_facing.push((pos, v));
        }
        if k == PropKind::StreetSign { if let Some(v) = way { if let Some(n) = named(m, pos, f.text.as_deref()) { m.sign_names.push((pos, n, v)); } } }
        let size = usual.filter(|_| barrier).map(|u| Vec2::new(u.1.max(1.2), 0.12));
        m.fixture_details.push(FixtureDetail { prop: i as u32, height_m: f.height_m, speed_limit_kph: f.speed_limit_kph, model: f.model.as_deref().map(|m| if m == "basketswing" { "basket_swing" } else { m }.to_owned()), text: f.text.clone(), crossing: f.crossing, colour: None, size, facing: way, recorded: true });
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
