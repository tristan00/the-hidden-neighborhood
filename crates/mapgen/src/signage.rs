
use sim::map::{MapData, Prop, PropKind, Vec2};

use crate::street_furniture::free;

const REPLACE_M: f32 = 25.0;
const TWIN_M: f32 = 14.0;
const ON_ROAD_M: f32 = 3.0;

pub fn nearest(m: &MapData, p: Vec2) -> Option<(usize, usize, f32, Vec2, Vec2)> {
    m.roads.iter().enumerate().filter(|(_, r)| !r.service && r.points.len() >= 2).map(|(ri, r)| {
        let (si, d, q, u) = area::geom::nearest_on_polyline(&r.points, p);
        (ri, si, d, q, u)
    }).min_by(|a, b| a.2.total_cmp(&b.2))
}

pub fn add_mapped(m: &mut MapData, a: &area::Area) {
    let left_hand = matches!(m.region.as_str(), "uk_ireland" | "au_east" | "au_south" | "nz");
    let signs: Vec<(area::FixtureKind, Vec2)> = a.fixtures.iter().filter(|f| f.kind.is_signage() && f.kind != area::FixtureKind::Crossing).map(|f| (f.kind, f.position)).collect();
    if signs.is_empty() {
        return;
    }
    let controls: Vec<Vec2> = signs.iter().map(|(_, p)| *p).collect();
    let dropped: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::StopSign && controls.iter().any(|c| c.dist(p.pos) < REPLACE_M)).map(|p| p.pos).collect();
    m.retain_props(|_, p| !(p.kind == PropKind::StopSign && dropped.contains(&p.pos)));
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
                    let p = q + right * (off * flip) - heading * back;
                    if facing.iter().any(|(o, f): &(Vec2, Vec2)| o.dist(p) < TWIN_M && f.dot(heading) < -0.5 && placed.iter().any(|q| q.pos == *o && q.kind == kind)) { return true }
                    if free(m, p, placed) {
                        placed.push(Prop { kind, pos: p });
                        facing.push((p, -heading));
                        return true;
                    }
                }
            }
        }
        false
    };
    for &(kind, p) in &signs {
        let Some((ri, _, d, q, u)) = nearest(m, p) else { continue };
        if d > ON_ROAD_M + m.roads[ri].width * 0.5 {
            continue;
        }
        match kind {
            area::FixtureKind::SpeedLimit | area::FixtureKind::SpeedZone => {
                stand(m, &mut placed, if kind == area::FixtureKind::SpeedLimit { PropKind::SpeedLimitSign } else { PropKind::SpeedZoneSign }, ri, q, u);
            }
            area::FixtureKind::StopSign | area::FixtureKind::GiveWay if junctions.iter().any(|(c, _)| c.dist(p) < 4.0) => {
                let pk = if kind == area::FixtureKind::StopSign { PropKind::StopSign } else { PropKind::GiveWaySign };
                let (c, arms) = junctions.iter().min_by(|x, y| x.0.dist(p).total_cmp(&y.0.dist(p))).unwrap();
                let back = arms.iter().map(|(r, _)| m.roads[*r].width).fold(0.0, f32::max) * 0.5 + 4.0;
                for (r, dir) in arms.iter().filter(|(r, _)| !m.roads[*r].service) {
                    stand(m, &mut placed, pk, *r, *c + *dir * back, -*dir);
                }
            }
            area::FixtureKind::StopSign | area::FixtureKind::GiveWay => {
                let s = area::geom::polyline_locate(&m.roads[ri].points, q).0;
                let ahead = junctions
                    .iter()
                    .map(|(c, _)| *c)
                    .filter(|c| c.dist(q) < 40.0)
                    .min_by(|x, y| x.dist(q).total_cmp(&y.dist(q)));
                let heading = match ahead {
                    Some(c) if (c - q).dot(u) >= 0.0 => u,
                    Some(_) => -u,
                    None => {
                        let total = area::geom::line_length(&m.roads[ri].points);
                        if total - s < s { u } else { -u }
                    }
                };
                let pk = if kind == area::FixtureKind::StopSign { PropKind::StopSign } else { PropKind::GiveWaySign };
                stand(m, &mut placed, pk, ri, q, heading);
            }
            area::FixtureKind::TrafficSignals => {
                let arms: Vec<(usize, Vec2)> = match junctions.iter().find(|(c, _)| c.dist(p) < 12.0) {
                    Some((c, arms)) => arms.iter().map(|(r, dir)| (*r, *c + *dir * (m.roads[*r].width * 0.5 + 3.0))).collect(),
                    None => vec![(ri, q)],
                };
                for (r, at) in arms {
                    let (_, _, _, q2, u2) = nearest(m, at).unwrap_or((r, 0, 0.0, at, u));
                    let into = match junctions.iter().find(|(c, _)| c.dist(p) < 12.0) {
                        Some((c, _)) if (*c - q2).dot(u2) < 0.0 => -u2,
                        Some(_) => u2,
                        None => u2,
                    };
                    stand(m, &mut placed, PropKind::TrafficLight, r, q2, into);
                    if junctions.iter().all(|(c, _)| c.dist(p) >= 12.0) {
                        stand(m, &mut placed, PropKind::TrafficLight, r, q2, -into);
                    }
                }
            }
            _ => {}
        }
    }
    m.props.extend(placed);
    m.prop_facing.extend(facing);
}
