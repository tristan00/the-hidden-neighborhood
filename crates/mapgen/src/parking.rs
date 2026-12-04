
use area::geom::{centroid, obb_axes, seg_intersect};
use sim::core::rng::Rng;
use sim::map::{BuildingKind, dist_seg, parking_angle as angle, point_in_polygon, AreaKind, MapData, Mark, ParkingKind, PropKind, StreetClass, Source, Vec2, YardKind, YardObject, PARKED_CAR_LENGTH_M as CAR_LEN_M, PARKED_CAR_WIDTH_M as CAR_W_M};

pub const PARK_BOTH_M: f32 = 9.5;
pub const PARK_ONE_M: f32 = 7.2;
const TAKEN: f32 = 0.08;
const TAKEN_NO_DRIVE: f32 = 0.62;
pub const PARK_BUSY_BOTH_M: f32 = 8.0;
pub const PARK_BUSY_ONE_M: f32 = 6.0;
const SALT: u64 = 0x57EE_7000_0000_0005;

fn overlaps(a: &[Vec2], b: &[Vec2]) -> bool {
    a.iter().any(|p| point_in_polygon(*p, b)) || b.iter().any(|p| point_in_polygon(*p, a))
        || (0..a.len()).any(|i| (0..b.len()).any(|j| seg_intersect(a[i], a[(i + 1) % a.len()], b[j], b[(j + 1) % b.len()]).is_some()))
}

pub(crate) fn rectangle(c: Vec2, u: Vec2, length: f32, width: f32) -> Vec<Vec2> {
    let n = u.perp();
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().map(|(a, b)| c + u * (a * length * 0.5) + n * (b * width * 0.5)).collect()
}

fn kerbside_demand(m: &MapData) -> Vec<Option<f32>> {
    let mut homes = vec![(0.0f32, 0.0f32); m.roads.len()];
    for b in m.buildings.iter().filter(|b| !crate::plots::outbuilding(b)) {
        let c = centroid(&b.footprint);
        let Some((ri, d)) = m.roads.iter().enumerate().filter(|(_, w)| !w.service).map(|(i, w)| (i, sim::map::dist_to_way(c, w))).min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        if d > 40.0 { continue; }
        let near = |o: &[Vec2], r: f32| o.iter().any(|p| point_in_polygon(*p, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, *p) < r);
        let off_street = b.kind == BuildingKind::House && (m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && near(&y.outline, 6.0)) || m.buildings.iter().any(|g| g.kind == BuildingKind::Garage && near(&g.footprint, 8.0)));
        let units = if b.kind == BuildingKind::Apartments { b.storeys.max(2.0) * 2.0 } else { 1.0 };
        homes[ri].0 += units;
        homes[ri].1 += if off_street { 0.0 } else { units };
    }
    homes.into_iter().map(|(n, without)| (n > 0.0).then(|| without / n)).collect()
}

#[derive(Clone, Copy)]
pub struct Stall {
    pub at: Vec2,
    pub heading: Vec2,
    pub marked: bool,
    out: Vec2,
    room: f32,
}

const PASS_M: f32 = 2.9;
const STALL_W: f32 = 2.5;
const STALL_L: f32 = 5.0;
const AISLE_M: f32 = 6.0;
const KERB_STALL_L: f32 = 5.6;

pub fn stalls(m: &MapData) -> Vec<Stall> {
    let mut out: Vec<Stall> = Vec::new();
    for a in m.areas.iter().filter(|a| matches!(a.kind, AreaKind::Bay | AreaKind::CarPark)) {
        let (center, u, n, long, deep) = obb_axes(&a.polygon);
        let at = |s: f32, t: f32| center + u * s + n * t;
        let bay = a.kind == AreaKind::Bay;
        let parallel = bay && deep < 3.6;
        let pitch = if parallel { KERB_STALL_L } else { STALL_W };
        let rows: Vec<f32> = if bay && deep < 8.0 { vec![0.0] } else {
            let mut rows = Vec::new();
            let mut t = -deep * 0.5 + STALL_L * 0.5 + 0.2;
            while t + STALL_L * 0.5 <= deep * 0.5 { rows.push(t); t += if rows.len() % 2 == 1 { STALL_L + AISLE_M } else { STALL_L }; }
            rows
        };
        let count = (long / pitch).floor().max(1.0);
        for t in rows {
            for k in 0..count as usize {
                let c = at(-count * pitch * 0.5 + (k as f32 + 0.5) * pitch, t);
                let heading = if parallel { u } else { n };
                let o = rectangle(c, heading, CAR_LEN_M, CAR_W_M);
                let cover = m.footing(c).cover;
                let fits = a.contains(c) && (matches!(cover, sim::map::Cover::Bay | sim::map::Cover::Paved | sim::map::Cover::Drive) || cover.carriageway())
                    && o.iter().all(|p| m.in_bounds(*p) && (a.contains(*p) || a.edge_distance(*p) < if bay { 0.6 } else { 0.1 }));
                let clear = !m.buildings.iter().any(|b| overlaps(&o, &b.footprint)) && (bay || !m.roads.iter().chain(&m.alleys).any(|w| o.iter().any(|p| sim::map::dist_to_way(*p, w) < w.width * 0.5 + 0.2)))
                    && !m.props.iter().any(|p| p.kind != PropKind::Fixture(area::FixtureKind::Manhole) && (point_in_polygon(p.pos, &o) || sim::map::dist_to_boundary(&o, p.pos) < 0.35));
                if fits && clear { out.push(Stall { at: c, heading, marked: !parallel, out: Vec2::ZERO, room: STALL_ROOM_M }); }
            }
        }
    }
    out
}

fn fill_stalls(m: &mut MapData, rng: &mut Rng) {
    let stalls = stalls(m);
    for s in &stalls {
        if s.marked {
            let n = s.heading.perp();
            for k in [-0.5, 0.5] {
                let (a, b) = (s.at + n * (STALL_W * k) - s.heading * (STALL_L * 0.5), s.at + n * (STALL_W * k) + s.heading * (STALL_L * 0.5));
                if m.in_bounds(a) && m.in_bounds(b) && !m.marks.iter().any(|q| q.a.lerp(q.b, 0.5).dist(a.lerp(b, 0.5)) < 0.2) { m.marks.push(Mark { a, b, width: 0.08 }); }
            }
        }
        let bay = m.areas.iter().any(|a| a.kind == AreaKind::Bay && a.contains(s.at));
        if rng.unit_f32() >= if bay { 0.6 } else { 0.35 } { continue }
        let c = car(m, s);
        let cov = m.footing(s.at).cover;
        let valid_cover = matches!(cov, sim::map::Cover::Bay | sim::map::Cover::Paved | sim::map::Cover::Drive)
            || c.outline.iter().all(|p| m.footing(*p).cover.carriageway());
        let blocked = m.yard_objects.iter().any(|y| !matches!(y.kind, YardKind::Driveway | YardKind::Patio | YardKind::Bay) && overlaps(&c.outline, &y.outline));
        if c.outline.iter().all(|p| m.in_bounds(*p)) && valid_cover && !blocked {
            m.yard_objects.push(c);
        }
    }
}

pub const STALL_ROOM_M: f32 = 5.1;
pub const KERB_ROOM_M: f32 = 5.4;

fn car(m: &MapData, s: &Stall) -> YardObject {
    let (long, wide) = sim::map::car_sized(sim::map::country(m), s.room, sim::map::vary(s.at.x, s.at.y, 7));
    let over = (wide - CAR_W_M).max(0.0) * 0.5;
    let at = s.at - s.out * over;
    YardObject { colour: None, surface: None, kind: YardKind::Car, outline: rectangle(at, s.heading, long, wide), height_m: YardKind::Car.default_height_m(), source: Source::Generated }
}

pub fn park(m: &mut MapData, seed: u64) {
    m.build_index();
    let mut rng = Rng::new(seed ^ SALT);
    let demand = kerbside_demand(m);
    let na = crate::streets::america(m);
    for (w, &fronted) in m.roads.iter_mut().zip(&demand) {
        if !w.drawn || matches!(w.class, Some(StreetClass::Motorway | StreetClass::Track)) || w.service { (w.parking_left, w.parking_right) = (Some(ParkingKind::None), Some(ParkingKind::None)); continue }
        let need = fronted.unwrap_or(0.3);
        let through = matches!(w.class, Some(StreetClass::Arterial)) || w.center_marking == Some(true);
        if need < 0.5 && through || through && !na || fronted.is_none() && w.oneway == Some(true) { continue }
        let candidates = [w.parking_left, w.parking_right];
        let (width, one_way) = (w.width, w.oneway == Some(true));
        let busy = need >= 0.5;
        let both = if busy { PARK_BUSY_BOTH_M } else { PARK_BOTH_M };
        let one = if one_way { 5.2 } else if busy { PARK_BUSY_ONE_M } else { PARK_ONE_M };
        let fallback = |left: bool| (width >= both || (left && width >= one)).then_some(ParkingKind::Parallel);
        w.parking_left = w.parking_left.or_else(|| fallback(true));
        w.parking_right = w.parking_right.or_else(|| fallback(false));
        let (low, high) = w.travel_bounds();
        if high - low < clear(w) {
            w.parking_left = candidates[0];
            w.parking_right = candidates[1];
        }
    }
    let found = kerb(m, &mut |wi| rng.unit_f32() < TAKEN + TAKEN_NO_DRIVE * demand[wi].unwrap_or(0.3));
    let cars: Vec<YardObject> = found
        .iter()
        .map(|s| car(m, s))
        .filter(|c| c.outline.iter().all(|p| m.in_bounds(*p) && m.footing(*p).cover.carriageway()))
        .collect();
    m.yard_objects.extend(cars);
    fill_stalls(m, &mut rng);
}

fn clear(w: &sim::map::Way) -> f32 {
    if w.center_marking == Some(true) || w.cycle_lane_sides.is_some() { w.lanes.map_or(2.6, |n| n.max(1) as f32 * 2.6) } else { 3.2 }
}

pub fn kerb(m: &MapData, take: &mut dyn FnMut(usize) -> bool) -> Vec<Stall> {
    let mut out = Vec::new();
    let roads = &m.roads;
    let drives: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| y.outline.clone()).collect();
    let crossings: Vec<Vec<Vec2>> = m.crossings.iter().map(|c| rectangle(c.at, c.along, 11.0, c.width + 1.0)).collect();
    let mut cars: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Car).map(|y| y.outline.clone()).collect();
    for (wi, w) in roads.iter().enumerate().filter(|(_, w)| w.drawn) {
        let sides: Vec<_> = [(1.0, w.parking_left), (-1.0, w.parking_right)].into_iter()
            .filter_map(|(side, kind)| kind.filter(|k| *k != ParkingKind::None).map(|k| (side, k))).collect();
        let (low, high) = w.travel_bounds();
        if high - low < clear(w) { continue; }
        let total = w.along_to(w.points.len() - 1);
        for &(side, kind) in &sides {
            let angle = angle(kind) * side;
            let across = CAR_W_M * angle.cos().abs() + CAR_LEN_M * angle.sin().abs();
            let along = CAR_LEN_M * angle.cos().abs() + CAR_W_M * angle.sin().abs();
            let cycle = w.cycle_width(side > 0.0);
            let off = w.width * 0.5 - across * 0.5 - 0.25;
            let mut s = 1.0 + along * 0.5;
            while s + along * 0.5 < total - 1.0 {
                let (q, u) = w.at(s);
                let n = u.perp();
                let heading = u.rot(angle);
                let c = q + n * (side * off);
                s += along + 1.4;
                if !take(wi) { continue }
                let junction = roads.iter().enumerate().any(|(k, o)| k != wi && o.points.windows(2).any(|p| {
                    let d = p[1] - p[0];
                    u.cross(d).abs() > 0.15 * d.len() && dist_seg(c, p[0], p[1]) < 11.0_f32.max(o.width * 0.5 + 3.0)
                })) || m.alleys.iter().any(|o| o.points.windows(2).any(|p| dist_seg(c, p[0], p[1]) < o.width * 0.5 + 3.5));
                let room = if kind == ParkingKind::Parallel { KERB_ROOM_M } else { CAR_LEN_M };
                let stall = Stall { at: c, heading, marked: false, out: n * side, room };
                let body = car(m, &stall).outline;
                let body_c = centroid(&body);
                let body_w = body[1].dist(body[2]).max(CAR_W_M);
                let clearance = rectangle(body_c, heading, CAR_LEN_M + 0.8, body_w + 0.4);
                let access = rectangle(c + n * side, u, along + 1.0, across + 2.0 + cycle);
                let off_road = !m.footing(body_c).cover.carriageway() || body.iter().any(|p| !m.footing(*p).cover.carriageway());
                let across_drive = drives.iter().any(|d| overlaps(&access, d) || body.iter().any(|p| point_in_polygon(*p, d) || sim::map::dist_to_boundary(d, *p) < 0.25));
                let taken = cars.iter().any(|o| overlaps(&clearance, o));
                let obstructed = crossings.iter().any(|x| overlaps(&clearance, x))
                    || m.buildings.iter().any(|b| overlaps(&clearance, &b.footprint))
                    || m.paths.iter().any(|p| p.foot_access != Some(sim::map::FootAccess::Private) && p.points.iter().any(|q| point_in_polygon(*q, &access)))
                    || m.props.iter().enumerate().any(|(pi, p)| match p.kind {
                        PropKind::Hydrant => p.pos.dist(body_c) < CAR_LEN_M * 0.5 + 4.0,
                        PropKind::Fixture(area::FixtureKind::BusStop | area::FixtureKind::Shelter) => p.pos.dist(body_c) < 14.0,
                        PropKind::Fixture(area::FixtureKind::Manhole) => false,
                        PropKind::Tree => point_in_polygon(p.pos, &body) || sim::map::dist_to_boundary(&body, p.pos) < 0.8,
                        _ if m.prop_size(pi).is_some() => point_in_polygon(p.pos, &body) || sim::map::dist_to_boundary(&body, p.pos) < 0.35,
                        _ => false,
                    });
                let inb = |p: Vec2| p.x > 1.0 && p.y > 1.0 && p.x < m.width - 1.0 && p.y < m.height - 1.0;
                let elsewhere = roads.iter().enumerate().any(|(k, o)| k != wi && o.drawn && body.iter().any(|p| sim::map::dist_to_way(*p, o) < o.width * 0.5 - 0.1));
                let tight = [-CAR_LEN_M * 0.5, 0.0, CAR_LEN_M * 0.5].iter().any(|d| {
                    let at = |t: f32| q + u * *d + n * t;
                    let (mut free, mut best, mut t) = (0.0_f32, 0.0_f32, -w.width * 0.5);
                    while t <= w.width * 0.5 {
                        if point_in_polygon(at(t), &body) || cars.iter().any(|c| point_in_polygon(at(t), c)) { free = 0.0 } else { free += 0.2; best = best.max(free) }
                        t += 0.2;
                    }
                    best < PASS_M
                });
                let median = w.oneway == Some(true) && roads.iter().enumerate().any(|(k, o)| {
                    k != wi && o.drawn && o.oneway == Some(true) && o.points.windows(2).any(|s| {
                        let opp = u.dot((s[1] - s[0]).norm()) < -0.7;
                        let side_of = (s[0] - q).dot(n * side);
                        opp && side_of > 0.0 && side_of < w.width * 0.5 + o.width * 0.5 + 8.0 && dist_seg(c, s[0], s[1]) < o.width * 0.5 + 8.0
                    })
                });
                let kerb_d = m.kerb_edge(body_c);
                let min_kerb = -(across.max(body_w) * 0.5 + 0.08);
                let in_cycle = cycle > 0.0 && body.iter().any(|&p| (p - q).dot(n) * side < w.width * 0.5 - across - 0.26);
                let floating = kerb_d < -(across + 0.85) || kerb_d > min_kerb || in_cycle;
                if off_road || floating || median || elsewhere || tight || junction || across_drive || taken || obstructed || m.spawn.dist(body_c) < 4.0 || !body.iter().all(|p| inb(*p)) {
                    continue;
                }
                cars.push(body);
                out.push(stall);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_and_driveway_clearance() {
        let mut m = sim::map::test_map();
        m.width = 140.0;
        m.height = 80.0;
        m.roads = vec![sim::map::Way::new(vec![Vec2::new(5.0, 40.0), Vec2::new(135.0, 40.0)], 10.0)];
        m.buildings.clear();
        m.props.clear();
        m.paths.clear();
        m.yard_objects = vec![YardObject { colour: None, surface: None, kind: YardKind::Driveway, outline: rectangle(Vec2::new(80.0, 48.0), Vec2::new(0.0, 1.0), 10.0, 3.0), height_m: 0.02, source: Source::Lidar }];
        m.crossings = vec![sim::map::Crossing { at: Vec2::new(40.0, 40.0), along: Vec2::new(1.0, 0.0), width: 10.0, marks: Some(sim::map::CrossingMarkings::Zebra), signals: false, island: false, tactile: false, kerb: None }];
        for seed in 0..16 {
            let mut trial = m.clone();
            park(&mut trial, seed);
            let cars: Vec<_> = trial.yard_objects.iter().filter(|o| o.kind == YardKind::Car).collect();
            assert!(!cars.is_empty());
            assert!(cars.iter().all(|o| !overlaps(&o.outline, &rectangle(m.crossings[0].at, m.crossings[0].along, 6.0, 11.0)) && !overlaps(&o.outline, &m.yard_objects[0].outline)));
        }
    }

    #[test]
    fn explicit_no_parking_overrides_width_prior() {
        let mut m = sim::map::test_map();
        m.roads = vec![sim::map::Way::new(vec![Vec2::new(5.0, 40.0), Vec2::new(95.0, 40.0)], 14.0)];
        m.roads[0].parking_left = Some(ParkingKind::None);
        m.roads[0].parking_right = Some(ParkingKind::None);
        m.yard_objects.clear();
        park(&mut m, 1);
        assert!(!m.yard_objects.iter().any(|o| o.kind == YardKind::Car));
    }

    #[test]
    fn inferred_parking_updates_shared_road_space_and_preserves_cycle_clearance() {
        let mut m = sim::map::test_map();
        m.width = 140.0;
        m.buildings.clear(); m.props.clear(); m.paths.clear(); m.yard_objects.clear(); m.crossings.clear();
        let mut road = sim::map::Way::new(vec![Vec2::new(5.0, 40.0), Vec2::new(135.0, 40.0)], 13.0);
        road.lanes = Some(2);
        road.cycle_lane_sides = Some(sim::map::Sides::Both);
        m.roads = vec![road.clone()];
        park(&mut m, 1);
        assert_eq!(m.roads[0].parking_left, Some(ParkingKind::Parallel));
        assert_eq!(m.roads[0].parking_right, Some(ParkingKind::Parallel));
        let (low, high) = m.roads[0].travel_bounds();
        assert!(high - low >= 5.2);
        assert!(m.yard_objects.iter().filter(|o| o.kind == YardKind::Car).all(|o| o.outline.iter().all(|p| p.y < 40.0 + low - sim::map::CYCLE_LANE_WIDTH_M || p.y > 40.0 + high + sim::map::CYCLE_LANE_WIDTH_M)));
        road.width = 12.0;
        m.roads = vec![road];
        m.yard_objects.clear();
        park(&mut m, 1);
        assert_eq!(m.roads[0].parking_left, None);
        assert_eq!(m.roads[0].parking_right, None);
        assert!(!m.yard_objects.iter().any(|o| o.kind == YardKind::Car));
    }
}
