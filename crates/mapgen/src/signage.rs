//! Traffic control the map source records at points (`area::FixtureKind::is_signage`): stop and give-way signs,
//! traffic signals, marked crossings. Where something is mapped it is placed as mapped, and the generated signs near
//! it (`street_furniture`'s stop signs, which guess) give way to it; where nothing is mapped the guesses stay.
//!
//! * A **stop** or **give-way** node lies on the road a few metres before the junction it controls: the sign goes on
//!   the kerb on the drivers' side of that arm (right; left in Britain, Australia and New Zealand), facing the cars
//!   coming up to the junction.
//! * A **traffic-signals** node is usually the junction itself: a signal pole on the near kerb of each arm, facing
//!   the cars coming in.
//! * A **crossing** node lies on the road: stripes painted across it (`MapData::crossings`), zebra stripes outside
//!   North America, the two lines and ladder of a crosswalk inside it.

use sim::map::{MapData, Prop, PropKind, Vec2, Way};

use crate::street_furniture::free;

/// Generated stop signs this close to a mapped stop or give-way sign or a signal are dropped: the map knows better.
const REPLACE_M: f32 = 25.0;
/// A mapped point farther than this from every road is not on one (a sign on a footway, a crossing of a path).
const ON_ROAD_M: f32 = 3.0;

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

/// The nearest public road segment to `p`: (road, segment, distance, the point on it, its unit direction).
fn nearest(m: &MapData, p: Vec2) -> Option<(usize, usize, f32, Vec2, Vec2)> {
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

/// Distance along road `w` from its start to segment `si` at point `q`.
fn along(w: &Way, si: usize, q: Vec2) -> f32 {
    w.points.windows(2).take(si).map(|s| dist(s[0], s[1])).sum::<f32>() + dist(w.points[si], q)
}

/// Place the mapped traffic control of `a` on `m`.
pub fn add_mapped(m: &mut MapData, a: &area::Area) {
    let left_hand = matches!(m.region.as_str(), "uk_ireland" | "au_east" | "au_south" | "nz");
    let at = |f: &area::Fixture| Vec2::new(f.position.x, f.position.y);
    let signs: Vec<(area::FixtureKind, Vec2)> = a.fixtures.iter().filter(|f| f.kind.is_signage()).map(|f| (f.kind, at(f))).collect();
    if signs.is_empty() {
        return;
    }
    // The map knows better than the guesses near what it records.
    let controls: Vec<Vec2> = signs.iter().filter(|(k, _)| !matches!(k, area::FixtureKind::Crossing)).map(|(_, p)| *p).collect();
    let dropped: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::StopSign && controls.iter().any(|c| dist(*c, p.pos) < REPLACE_M)).map(|p| p.pos).collect();
    m.props.retain(|p| !(p.kind == PropKind::StopSign && dropped.contains(&p.pos)));
    m.prop_facing.retain(|(p, _)| !dropped.contains(p));
    let junctions = crate::street_furniture::junctions(m);
    let mut placed: Vec<Prop> = Vec::new();
    let mut facing: Vec<(Vec2, Vec2)> = Vec::new();
    // Stand a sign or signal for traffic heading `heading` (unit) along road `ri`, at the kerb beside `q`.
    let mut stand = |m: &MapData, placed: &mut Vec<Prop>, kind: PropKind, ri: usize, q: Vec2, heading: Vec2| {
        let w = &m.roads[ri];
        let side = if left_hand { -1.0 } else { 1.0 };
        // The drivers' kerb: right of the heading (left in left-hand traffic).
        let right = Vec2::new(heading.y * side, -heading.x * side);
        // The drivers' kerb first, a little before or after the mapped spot; then the far kerb (signs are doubled
        // there on wide roads, and a crowded kerb is better than no sign).
        for flip in [1.0f32, -1.0] {
            for off in [w.width * 0.5 + (w.verge_m * 0.5).max(0.5), w.width * 0.5 + w.verge_m + w.walk_m + 0.4, w.width * 0.5 + 0.35] {
                for back in [0.0f32, -1.5, 1.5, -3.0, 3.0, -4.5, 4.5] {
                    let p = Vec2::new(q.x + right.x * off * flip - heading.x * back, q.y + right.y * off * flip - heading.y * back);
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
            area::FixtureKind::StopSign | area::FixtureKind::GiveWay => {
                // Which way the traffic it stops is going: toward the nearest junction along this road.
                let s = along(&m.roads[ri], si, q);
                let ahead = junctions
                    .iter()
                    .map(|(c, _)| *c)
                    .filter(|c| dist(*c, q) < 40.0)
                    .min_by(|x, y| dist(*x, q).total_cmp(&dist(*y, q)));
                let heading = match ahead {
                    Some(c) if (c.x - q.x) * u.x + (c.y - q.y) * u.y >= 0.0 => u,
                    Some(_) => Vec2::new(-u.x, -u.y),
                    // No junction near: the nearer end of the road.
                    None => {
                        let total: f32 = m.roads[ri].points.windows(2).map(|s| dist(s[0], s[1])).sum();
                        if total - s < s { u } else { Vec2::new(-u.x, -u.y) }
                    }
                };
                let pk = if kind == area::FixtureKind::StopSign { PropKind::StopSign } else { PropKind::GiveWaySign };
                stand(m, &mut placed, pk, ri, q, heading);
            }
            area::FixtureKind::TrafficSignals => {
                // At a junction: a pole on the near kerb of each arm; elsewhere (a signalled crossing): one for each
                // direction of the road.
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
            area::FixtureKind::Crossing => {
                if d <= m.roads[ri].width * 0.5 + 0.5 && !m.crossings.iter().any(|c| dist(c.at, q) < 3.0) {
                    let zebra = !matches!(m.region.as_str(), "na_east" | "na_west");
                    m.crossings.push(sim::map::Crossing { at: q, along: u, width: m.roads[ri].width, zebra });
                }
            }
            _ => {}
        }
    }
    m.props.extend(placed);
    m.prop_facing.extend(facing);
}
