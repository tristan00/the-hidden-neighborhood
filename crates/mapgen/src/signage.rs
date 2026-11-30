
use sim::map::{MapData, Prop, PropKind, Vec2, Way};

use crate::street_furniture::free;

const REPLACE_M: f32 = 25.0;
const TWIN_M: f32 = 14.0;
const ON_ROAD_M: f32 = 3.0;

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

pub fn nearest(m: &MapData, p: Vec2) -> Option<(usize, usize, f32, Vec2, Vec2)> {
    let mut best: Option<(usize, usize, f32, Vec2, Vec2)> = None;
    for (ri, r) in m.roads.iter().enumerate().filter(|(_, r)| !r.service) {
        for (si, s) in r.points.windows(2).enumerate() {
            let (a, b) = (s[0], s[1]);
            let l = dist(a, b);
            if l < 1e-3 {
                continue;
            }
            let u = Vec2::new((b.x - a.x) / l, (b.y - a.y) / l);
            let t = ((p.x - a.x) * u.x + (p.y - a.y) * u.y).clamp(0.0, l);
            let q = Vec2::new(a.x + u.x * t, a.y + u.y * t);
            let d = dist(p, q);
            if best.is_none_or(|b| d < b.2) {
                best = Some((ri, si, d, q, u));
            }
        }
    }
    best
}

fn along(w: &Way, si: usize, q: Vec2) -> f32 {
    w.points.windows(2).take(si).map(|s| dist(s[0], s[1])).sum::<f32>() + dist(w.points[si], q)
}

pub fn add_mapped(m: &mut MapData, a: &area::Area) {
    let left_hand = matches!(m.region.as_str(), "uk_ireland" | "au_east" | "au_south" | "nz");
    let at = |f: &area::Fixture| Vec2::new(f.position.x, f.position.y);
    let signs: Vec<(area::FixtureKind, Vec2)> = a.fixtures.iter().filter(|f| f.kind.is_signage() && f.kind != area::FixtureKind::Crossing).map(|f| (f.kind, at(f))).collect();
    if signs.is_empty() {
        return;
    }
    let controls: Vec<Vec2> = signs.iter().map(|(_, p)| *p).collect();
    let dropped: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::StopSign && controls.iter().any(|c| dist(*c, p.pos) < REPLACE_M)).map(|p| p.pos).collect();
    m.props.retain(|p| !(p.kind == PropKind::StopSign && dropped.contains(&p.pos)));
    m.prop_facing.retain(|(p, _)| !dropped.contains(p));
    let junctions = crate::street_furniture::junctions(m);
    let mut placed: Vec<Prop> = Vec::new();
    let mut facing: Vec<(Vec2, Vec2)> = Vec::new();
    let mut stand = |m: &MapData, placed: &mut Vec<Prop>, kind: PropKind, ri: usize, q: Vec2, heading: Vec2| {
        let w = &m.roads[ri];
        let side = if left_hand { -1.0 } else { 1.0 };
        let right = Vec2::new(heading.y * side, -heading.x * side);
        for flip in [1.0f32, -1.0] {
            for off in [crate::streets::kit(w, true).max(crate::streets::kit(w, false)), w.outer_half() + 0.4, w.width * 0.5 + 0.35] {
                for back in [0.0f32, -1.5, 1.5, -3.0, 3.0, -4.5, 4.5] {
                    let p = Vec2::new(q.x + right.x * off * flip - heading.x * back, q.y + right.y * off * flip - heading.y * back);
                    if facing.iter().any(|(o, f): &(Vec2, Vec2)| dist(*o, p) < TWIN_M && f.x * heading.x + f.y * heading.y < -0.5 && placed.iter().any(|q| q.pos == *o && q.kind == kind)) { return true }
                    if free(m, p, placed) {
                        placed.push(Prop { kind, pos: p });
                        facing.push((p, Vec2::new(-heading.x, -heading.y)));
                        return true;
                    }
                }
            }
        }
        false
    };
    for &(kind, p) in &signs {
        let Some((ri, si, d, q, u)) = nearest(m, p) else { continue };
        if d > ON_ROAD_M + m.roads[ri].width * 0.5 {
            continue;
        }
        match kind {
            area::FixtureKind::SpeedLimit | area::FixtureKind::SpeedZone => {
                stand(m, &mut placed, if kind == area::FixtureKind::SpeedLimit { PropKind::SpeedLimitSign } else { PropKind::SpeedZoneSign }, ri, q, u);
            }
            area::FixtureKind::StopSign | area::FixtureKind::GiveWay if junctions.iter().any(|(c, _)| dist(*c, p) < 4.0) => {
                let pk = if kind == area::FixtureKind::StopSign { PropKind::StopSign } else { PropKind::GiveWaySign };
                let (c, arms) = junctions.iter().min_by(|x, y| dist(x.0, p).total_cmp(&dist(y.0, p))).unwrap();
                let back = arms.iter().map(|(r, _)| m.roads[*r].width).fold(0.0, f32::max) * 0.5 + 4.0;
                for (r, dir) in arms.iter().filter(|(r, _)| !m.roads[*r].service) {
                    stand(m, &mut placed, pk, *r, Vec2::new(c.x + dir.x * back, c.y + dir.y * back), Vec2::new(-dir.x, -dir.y));
                }
            }
            area::FixtureKind::StopSign | area::FixtureKind::GiveWay => {
                let s = along(&m.roads[ri], si, q);
                let ahead = junctions
                    .iter()
                    .map(|(c, _)| *c)
                    .filter(|c| dist(*c, q) < 40.0)
                    .min_by(|x, y| dist(*x, q).total_cmp(&dist(*y, q)));
                let heading = match ahead {
                    Some(c) if (c.x - q.x) * u.x + (c.y - q.y) * u.y >= 0.0 => u,
                    Some(_) => Vec2::new(-u.x, -u.y),
                    None => {
                        let total: f32 = m.roads[ri].points.windows(2).map(|s| dist(s[0], s[1])).sum();
                        if total - s < s { u } else { Vec2::new(-u.x, -u.y) }
                    }
                };
                let pk = if kind == area::FixtureKind::StopSign { PropKind::StopSign } else { PropKind::GiveWaySign };
                stand(m, &mut placed, pk, ri, q, heading);
            }
            area::FixtureKind::TrafficSignals => {
                let arms: Vec<(usize, Vec2)> = match junctions.iter().find(|(c, _)| dist(*c, p) < 12.0) {
                    Some((c, arms)) => arms.iter().map(|(r, dir)| (*r, Vec2::new(c.x + dir.x * (m.roads[*r].width * 0.5 + 3.0), c.y + dir.y * (m.roads[*r].width * 0.5 + 3.0)))).collect(),
                    None => vec![(ri, q)],
                };
                for (r, at) in arms {
                    let (_, _, _, q2, u2) = nearest(m, at).unwrap_or((r, 0, 0.0, at, u));
                    let into = match junctions.iter().find(|(c, _)| dist(*c, p) < 12.0) {
                        Some((c, _)) if (c.x - q2.x) * u2.x + (c.y - q2.y) * u2.y < 0.0 => Vec2::new(-u2.x, -u2.y),
                        Some(_) => u2,
                        None => u2,
                    };
                    stand(m, &mut placed, PropKind::TrafficLight, r, q2, into);
                    if junctions.iter().all(|(c, _)| dist(*c, p) >= 12.0) {
                        stand(m, &mut placed, PropKind::TrafficLight, r, q2, Vec2::new(-into.x, -into.y));
                    }
                }
            }
            _ => {}
        }
    }
    m.props.extend(placed);
    m.prop_facing.extend(facing);
}
