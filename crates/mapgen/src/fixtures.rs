use area::{Area, FixtureKind};
use sim::map::{FixtureDetail, MapData, Prop, PropKind, Vec2};

fn kind(k: FixtureKind) -> Option<PropKind> {
    Some(match k {
        FixtureKind::StreetLight => PropKind::Streetlamp,
        FixtureKind::Hydrant => PropKind::Hydrant,
        FixtureKind::UtilityPole => PropKind::UtilityPole,
        FixtureKind::StopSign => PropKind::StopSign,
        FixtureKind::GiveWay => PropKind::GiveWaySign,
        FixtureKind::TrafficSignals => PropKind::TrafficLight,
        FixtureKind::SpeedLimit => PropKind::SpeedLimitSign,
        FixtureKind::SpeedZone => PropKind::SpeedZoneSign,
        FixtureKind::Crossing => return None,
    })
}

pub fn add_observed(m: &mut MapData, a: &Area) {
    for k in [FixtureKind::StreetLight, FixtureKind::Hydrant, FixtureKind::UtilityPole] {
        let pk = kind(k).unwrap();
        let observed: Vec<_> = a.fixtures.iter().filter(|f| f.kind == k).map(|f| Vec2::new(f.position.x, f.position.y)).collect();
        crate::features::retain_props(m, |p| p.kind != pk || (!a.known.fixtures.contains(&k) && observed.iter().all(|q| (p.pos.x - q.x).hypot(p.pos.y - q.y) >= 6.0)));
        for p in observed {
            if m.in_bounds(p) && !m.props.iter().any(|q| q.kind == pk && (q.pos.x - p.x).hypot(q.pos.y - p.y) < 0.3) {
                m.props.push(Prop { kind: pk, pos: p });
            }
        }
    }
}

pub fn details(m: &mut MapData, a: &Area) {
    m.fixture_details.clear();
    for f in &a.fixtures {
        let Some(k) = kind(f.kind) else { continue; };
        let dist = |p: Vec2| (p.x - f.position.x).hypot(p.y - f.position.y);
        let Some((i, p)) = m.props.iter().enumerate().filter(|(i, p)| p.kind == k && !m.fixture_details.iter().any(|d| d.prop == *i as u32) && dist(p.pos) < if f.kind.is_signage() { 20.0 } else { 0.5 }).min_by(|(_, x), (_, y)| dist(x.pos).total_cmp(&dist(y.pos))) else { continue; };
        m.fixture_details.push(FixtureDetail { prop: i as u32, height_m: f.height_m, speed_limit_kph: f.speed_limit_kph });
        if let Some(d) = f.direction_deg {
            m.prop_facing.retain(|(q, _)| *q != p.pos);
            m.prop_facing.push((p.pos, Vec2::new(d.to_radians().sin(), d.to_radians().cos())));
        }
    }
}
