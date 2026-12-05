use area::{FixtureKind, ParkingKind};
use sim::map::{FixtureDetail, MapData, Prop, PropKind, StreetClass, Vec2, Way};

use crate::street_furniture::free;

const REPLACE_M: f32 = 25.0;
const TWIN_M: f32 = 14.0;
const ON_ROAD_M: f32 = 3.0;

pub fn nearest(m: &MapData, p: Vec2) -> Option<(usize, usize, f32, Vec2, Vec2)> {
    m.roads
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.service && r.points.len() >= 2)
        .map(|(ri, r)| {
            let (si, d, q, u) = area::geom::nearest_on_polyline(&r.points, p);
            (ri, si, d, q, u)
        })
        .min_by(|a, b| a.2.total_cmp(&b.2))
}

fn is_arterial(w: &Way) -> bool {
    matches!(w.class, Some(StreetClass::Motorway | StreetClass::Arterial))
        || w.lanes.is_some_and(|n| n >= 3)
        || (w.lanes.is_some_and(|n| n >= 2) && w.width >= 9.5)
}

fn is_collector(w: &Way) -> bool {
    w.class == Some(StreetClass::Collector) || (w.lanes.is_some_and(|n| n >= 2) && w.width >= 7.5)
}

pub fn add_mapped(m: &mut MapData, a: &area::Area) {
    let left_hand = m.driving_side == sim::map::DrivingSide::Left;
    let junctions = crate::street_furniture::junctions(m);
    let signs: Vec<(FixtureKind, Vec2)> = a
        .fixtures
        .iter()
        .filter(|f| f.kind.is_signage() && (f.kind != FixtureKind::Crossing || f.crossing.is_some_and(|c| c.signals == Some(true))))
        .map(|f| (if f.kind == FixtureKind::Crossing { FixtureKind::TrafficSignals } else { f.kind }, f.position))
        .collect();

    let mut signal_controls: Vec<Vec2> = signs.iter().map(|(_, p)| *p).collect();
    for c in m.crossings.iter().filter(|c| c.signals) {
        if signal_controls.iter().all(|q| q.dist(c.at) > 6.0) {
            signal_controls.push(c.at);
        }
    }

    let mut inferred_signal_junctions: Vec<usize> = Vec::new();
    for (ji, (c, arms)) in junctions.iter().enumerate() {
        let mut distinct_arterial = std::collections::BTreeSet::new();
        let mut distinct_collector = std::collections::BTreeSet::new();
        for &(r, _) in arms {
            let w = &m.roads[r];
            if w.service {
                continue;
            }
            if is_arterial(w) {
                distinct_arterial.insert(r);
            } else if is_collector(w) {
                distinct_collector.insert(r);
            }
        }
        let major_cross = distinct_arterial.len() >= 2
            || (distinct_arterial.len() >= 1 && !distinct_collector.is_empty() && arms.len() >= 4);
        let already = m.props.iter().any(|q| q.kind == PropKind::TrafficLight && q.pos.dist(*c) < REPLACE_M)
            || signs.iter().any(|(k, p)| *k == FixtureKind::TrafficSignals && p.dist(*c) < REPLACE_M);
        if major_cross && !already {
            inferred_signal_junctions.push(ji);
            signal_controls.push(*c);
        }
    }

    if !signal_controls.is_empty() {
        m.retain_props(|_, p| !(matches!(p.kind, PropKind::StopSign | PropKind::GiveWaySign) && signal_controls.iter().any(|c| c.dist(p.pos) < REPLACE_M)));
    }

    let mut placed: Vec<Prop> = Vec::new();
    let mut facing: Vec<(Vec2, Vec2)> = Vec::new();
    let mut details: Vec<(usize, FixtureDetail)> = Vec::new();
    let stand = |m: &MapData, placed: &mut Vec<Prop>, facing: &mut Vec<(Vec2, Vec2)>, kind: PropKind, ri: usize, q: Vec2, heading: Vec2| -> Option<usize> {
        let w = &m.roads[ri];
        let side = if left_hand { -1.0 } else { 1.0 };
        let right = Vec2::new(heading.y * side, -heading.x * side);
        for flip in [1.0f32, -1.0] {
            for off in [crate::streets::kit(w, true).max(crate::streets::kit(w, false)), w.outer_half() + 0.4, w.width * 0.5 + 0.35] {
                for back in [0.0f32, -1.5, 1.5, -3.0, 3.0, -4.5, 4.5] {
                    let p = q + right * (off * flip) - heading * back;
                    if facing
                        .iter()
                        .any(|(o, f): &(Vec2, Vec2)| o.dist(p) < TWIN_M && f.dot(heading) < -0.5 && placed.iter().any(|q| q.pos == *o && q.kind == kind))
                    {
                        return None;
                    }
                    if free(m, p, placed) {
                        placed.push(Prop { kind, pos: p });
                        facing.push((p, -heading));
                        return Some(placed.len() - 1);
                    }
                }
            }
        }
        None
    };

    let place_signals = |m: &MapData, placed: &mut Vec<Prop>, facing: &mut Vec<(Vec2, Vec2)>, p: Vec2, ri: usize, q: Vec2, u: Vec2| {
        let hit = junctions
            .iter()
            .filter(|(c, _)| c.dist(p) < 12.0)
            .min_by(|a, b| a.0.dist(p).total_cmp(&b.0.dist(p)));
        let arms: Vec<(usize, Vec2, Vec2)> = match hit {
            Some((c, arms)) => arms
                .iter()
                .filter(|(r, _)| !m.roads[*r].service)
                .map(|(r, dir)| (*r, *c + *dir * (m.roads[*r].width * 0.5 + 3.0), -*dir))
                .collect(),
            None => vec![(ri, q, u)],
        };
        for (r, at, fallback_u) in arms {
            let (_, _, _, q2, u2) = nearest(m, at).unwrap_or((r, 0, 0.0, at, fallback_u));
            let into = match hit {
                Some((c, _)) if (*c - q2).dot(u2) < 0.0 => -u2,
                _ => u2,
            };
            stand(m, placed, facing, PropKind::TrafficLight, r, q2, into);
            if hit.is_none() {
                stand(m, placed, facing, PropKind::TrafficLight, r, q2, -into);
            }
        }
    };

    for &(kind, p) in &signs {
        let Some((ri, _, d, q, u)) = nearest(m, p) else { continue };
        if d > ON_ROAD_M + m.roads[ri].width * 0.5 {
            continue;
        }
        match kind {
            FixtureKind::SpeedLimit | FixtureKind::SpeedZone => {
                stand(
                    m,
                    &mut placed,
                    &mut facing,
                    if kind == FixtureKind::SpeedLimit { PropKind::SpeedLimitSign } else { PropKind::SpeedZoneSign },
                    ri,
                    q,
                    u,
                );
            }
            FixtureKind::StopSign | FixtureKind::GiveWay if junctions.iter().any(|(c, _)| c.dist(p) < 4.0) => {
                let pk = if kind == FixtureKind::StopSign { PropKind::StopSign } else { PropKind::GiveWaySign };
                let (c, arms) = junctions.iter().min_by(|x, y| x.0.dist(p).total_cmp(&y.0.dist(p))).unwrap();
                let back = arms.iter().map(|(r, _)| m.roads[*r].width).fold(0.0, f32::max) * 0.5 + 4.0;
                for (r, dir) in arms.iter().filter(|(r, _)| !m.roads[*r].service) {
                    stand(m, &mut placed, &mut facing, pk, *r, *c + *dir * back, -*dir);
                }
            }
            FixtureKind::StopSign | FixtureKind::GiveWay => {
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
                let pk = if kind == FixtureKind::StopSign { PropKind::StopSign } else { PropKind::GiveWaySign };
                stand(m, &mut placed, &mut facing, pk, ri, q, heading);
            }
            FixtureKind::TrafficSignals => {
                place_signals(m, &mut placed, &mut facing, p, ri, q, u);
            }
            _ => {}
        }
    }

    for c in &m.crossings {
        let Some((ri, _, d, q, u)) = nearest(m, c.at) else { continue };
        if d > ON_ROAD_M + m.roads[ri].width * 0.5 {
            continue;
        }
        if c.signals {
            let near_light = m.props.iter().chain(&placed).any(|p| p.kind == PropKind::TrafficLight && p.pos.dist(c.at) < 16.0);
            if !near_light {
                place_signals(m, &mut placed, &mut facing, c.at, ri, q, u);
            }
        } else if c.marks.is_some() {
            let near = m
                .props
                .iter()
                .chain(&placed)
                .any(|p| matches!(p.kind, PropKind::TrafficLight | PropKind::Fixture(FixtureKind::Crossing)) && p.pos.dist(c.at) < 16.0);
            if !near {
                stand(m, &mut placed, &mut facing, PropKind::Fixture(FixtureKind::Crossing), ri, q, u);
            }
        }
    }

    for ji in inferred_signal_junctions {
        let (c, arms) = &junctions[ji];
        place_signals(m, &mut placed, &mut facing, *c, arms[0].0, *c, -arms[0].1);
    }

    let has_sign_near = |m: &MapData, placed: &[Prop], p: Vec2, r: f32| {
        m.props
            .iter()
            .chain(placed)
            .any(|q| matches!(q.kind, PropKind::Fixture(FixtureKind::TrafficSign)) && q.pos.dist(p) < r)
    };
    for (ri, w) in m.roads.iter().enumerate() {
        if !w.drawn || w.service || w.is_bridge() || w.points.len() < 2 {
            continue;
        }
        let total = w.along_to(w.points.len() - 1);
        if w.oneway == Some(true) && total >= 12.0 {
            let mut s = 8.0f32.min(total * 0.4);
            while s < total - 4.0 {
                let (q, u) = w.at(s);
                if !has_sign_near(m, &placed, q, 35.0) {
                    if let Some(idx) = stand(m, &mut placed, &mut facing, PropKind::Fixture(FixtureKind::TrafficSign), ri, q, u) {
                        details.push((idx, FixtureDetail { model: Some("oneway".into()), facing: Some(-u), ..Default::default() }));
                    }
                }
                s += 75.0;
            }
        }
        let has_parking = [w.parking_left, w.parking_right].into_iter().any(|p| p.is_some_and(|k| k != ParkingKind::None));
        if has_parking && total >= 35.0 {
            let mut s = 36.0f32.min(total * 0.5);
            while s < total - 10.0 {
                let (q, u) = w.at(s);
                if !has_sign_near(m, &placed, q, 26.0) {
                    if let Some(idx) = stand(m, &mut placed, &mut facing, PropKind::Fixture(FixtureKind::TrafficSign), ri, q, u) {
                        details.push((idx, FixtureDetail { model: Some("R_parking".into()), facing: Some(-u), ..Default::default() }));
                        s += 80.0;
                        continue;
                    }
                }
                s += 20.0;
            }
        }
        let major = matches!(w.class, Some(StreetClass::Motorway | StreetClass::Arterial | StreetClass::Collector));
        if (major || w.cycle_lane_sides.is_some()) && total >= 40.0 {
            let model = if w.cycle_lane_sides.is_some() { "R_cycle" } else if is_arterial(w) { "R_priority" } else { "W_ahead" };
            let mut s = 26.0;
            while s < total - 14.0 {
                let (q, u) = w.at(s);
                if !has_sign_near(m, &placed, q, 28.0) {
                    if let Some(idx) = stand(m, &mut placed, &mut facing, PropKind::Fixture(FixtureKind::TrafficSign), ri, q, u) {
                        details.push((idx, FixtureDetail { model: Some(model.into()), facing: Some(-u), ..Default::default() }));
                        s += 95.0;
                        continue;
                    }
                }
                s += 20.0;
            }
        }
    }

    let base = m.props.len();
    m.props.extend(placed);
    m.prop_facing.extend(facing);
    for (local, mut d) in details {
        d.prop = (base + local) as u32;
        m.fixture_details.push(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{Crossing, CrossingMarkings};

    #[test]
    fn places_crossing_signals_arterial_signals_and_synthesized_signs() {
        let mut m = MapData { width: 160.0, height: 160.0, ..Default::default() };
        let mut ew = Way::new(vec![Vec2::new(10.0, 80.0), Vec2::new(80.0, 80.0), Vec2::new(150.0, 80.0)], 10.0);
        ew.class = Some(StreetClass::Arterial);
        ew.lanes = Some(2);
        let mut ns = Way::new(vec![Vec2::new(80.0, 10.0), Vec2::new(80.0, 80.0), Vec2::new(80.0, 150.0)], 10.0);
        ns.class = Some(StreetClass::Arterial);
        ns.lanes = Some(2);
        let mut oneway = Way::new(vec![Vec2::new(10.0, 30.0), Vec2::new(150.0, 30.0)], 6.5);
        oneway.oneway = Some(true);
        oneway.parking_right = Some(ParkingKind::Parallel);
        m.roads = vec![ew, ns, oneway];
        m.crossings.push(Crossing {
            at: Vec2::new(40.0, 80.0),
            along: Vec2::new(1.0, 0.0),
            width: 10.0,
            marks: Some(CrossingMarkings::Zebra),
            signals: true,
            island: false,
            tactile: false,
            kerb: None,
        });
        m.crossings.push(Crossing {
            at: Vec2::new(120.0, 80.0),
            along: Vec2::new(1.0, 0.0),
            width: 10.0,
            marks: Some(CrossingMarkings::Zebra),
            signals: false,
            island: false,
            tactile: false,
            kerb: None,
        });
        m.props.push(Prop { kind: PropKind::StopSign, pos: Vec2::new(72.0, 74.0) });
        m.build_index();

        let a = area::Area::default();
        add_mapped(&mut m, &a);

        assert!(!m.props.iter().any(|p| p.kind == PropKind::StopSign));
        assert!(m.props.iter().any(|p| p.kind == PropKind::TrafficLight && p.pos.dist(Vec2::new(80.0, 80.0)) < 20.0));
        assert!(m.props.iter().any(|p| p.kind == PropKind::TrafficLight && p.pos.dist(Vec2::new(40.0, 80.0)) < 15.0));
        assert!(m.props.iter().any(|p| p.kind == PropKind::Fixture(FixtureKind::Crossing) && p.pos.dist(Vec2::new(120.0, 80.0)) < 15.0));
        assert!(m.fixture_details.iter().any(|d| d.model.as_deref() == Some("oneway")));
        assert!(m.fixture_details.iter().any(|d| d.model.as_deref() == Some("R_parking")));
    }
}
