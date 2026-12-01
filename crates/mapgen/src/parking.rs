
use sim::core::rng::Rng;
use sim::map::{BuildingKind, dist_seg, longest_edge_dir, parking_angle as angle, point_in_polygon, AreaKind, MapData, Mark, ParkingKind, PropKind, StreetClass, Source, Vec2, YardKind, YardObject, PARKED_CAR_LENGTH_M as CAR_LEN_M, PARKED_CAR_WIDTH_M as CAR_W_M};

pub const PARK_BOTH_M: f32 = 9.5;
pub const PARK_ONE_M: f32 = 7.2;
pub const JUNCTION_M: f32 = 11.0;
const TAKEN: f32 = 0.08;
const TAKEN_NO_DRIVE: f32 = 0.62;
pub const PARK_BUSY_BOTH_M: f32 = 8.0;
pub const PARK_BUSY_ONE_M: f32 = 6.0;
const SALT: u64 = 0x57EE_7000_0000_0005;

fn overlaps(a: &[Vec2], b: &[Vec2]) -> bool {
    a.iter().any(|p| point_in_polygon(*p, b)) || b.iter().any(|p| point_in_polygon(*p, a))
        || (0..a.len()).any(|i| (0..b.len()).any(|j| crate::gamify::drivable::seg_cross(a[i], a[(i + 1) % a.len()], b[j], b[(j + 1) % b.len()]).is_some()))
}

pub(crate) fn rectangle(c: Vec2, u: Vec2, length: f32, width: f32) -> Vec<Vec2> {
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter()
        .map(|(a, b)| Vec2::new(c.x + u.x * a * length * 0.5 - u.y * b * width * 0.5, c.y + u.y * a * length * 0.5 + u.x * b * width * 0.5)).collect()
}

fn kerbside_demand(m: &MapData) -> Vec<Option<f32>> {
    let mut homes = vec![(0.0f32, 0.0f32); m.roads.len()];
    for b in m.buildings.iter().filter(|b| !crate::plots::outbuilding(b)) {
        let c = b.footprint.iter().fold(Vec2::new(0.0, 0.0), |a, p| Vec2::new(a.x + p.x / b.footprint.len() as f32, a.y + p.y / b.footprint.len() as f32));
        let Some((ri, d)) = m.roads.iter().enumerate().filter(|(_, w)| !w.service).map(|(i, w)| (i, sim::map::dist_to_way(c, w))).min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        if d > 40.0 {
            continue;
        }
        let near = |o: &[Vec2], r: f32| o.iter().any(|p| point_in_polygon(*p, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, *p) < r);
        let off_street = b.kind == BuildingKind::House && (m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && near(&y.outline, 6.0)) || m.buildings.iter().any(|g| g.kind == BuildingKind::Garage && near(&g.footprint, 8.0)));
        let units = if b.kind == BuildingKind::Apartments { b.storeys.max(2.0) * 2.0 } else { 1.0 };
        homes[ri].0 += units;
        homes[ri].1 += if off_street { 0.0 } else { units };
    }
    homes.into_iter().map(|(n, without)| if n > 0.0 { Some(without / n) } else { None }).collect()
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
        let u = longest_edge_dir(&a.polygon);
        let n = Vec2::new(-u.y, u.x);
        let span = |d: Vec2| a.polygon.iter().map(|p| p.x * d.x + p.y * d.y).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let ((s0, s1), (t0, t1)) = (span(u), span(n));
        let at = |s: f32, t: f32| Vec2::new(u.x * s + n.x * t, u.y * s + n.y * t);
        let (long, deep) = (s1 - s0, t1 - t0);
        let bay = a.kind == AreaKind::Bay;
        let parallel = bay && deep < 3.6;
        let pitch = if parallel { KERB_STALL_L } else { STALL_W };
        let rows: Vec<f32> = if bay && deep < 8.0 { vec![(t0 + t1) * 0.5] } else {
            let mut rows = Vec::new();
            let mut t = t0 + STALL_L * 0.5 + 0.2;
            while t + STALL_L * 0.5 <= t1 { rows.push(t); t += if rows.len() % 2 == 1 { STALL_L + AISLE_M } else { STALL_L }; }
            rows
        };
        let count = (long / pitch).floor().max(1.0);
        for t in rows {
            for k in 0..count as usize {
                let c = at(s0 + (long - count * pitch) * 0.5 + (k as f32 + 0.5) * pitch, t);
                let heading = if parallel { u } else { n };
                let o = rectangle(c, heading, CAR_LEN_M, CAR_W_M);
                let cover = m.footing(c).cover;
                let fits = a.contains(c) && (matches!(cover, sim::map::Cover::Bay | sim::map::Cover::Paved | sim::map::Cover::Drive) || cover.carriageway())
                    && o.iter().all(|p| m.in_bounds(*p) && (a.contains(*p) || a.edge_distance(*p) < if bay { 0.6 } else { 0.1 }));
                let clear = !m.buildings.iter().any(|b| overlaps(&o, &b.footprint)) && (bay || !m.roads.iter().chain(&m.alleys).any(|w| o.iter().any(|p| sim::map::dist_to_way(*p, w) < w.width * 0.5 + 0.2)))
                    && !m.props.iter().any(|p| !matches!(p.kind, PropKind::Drain | PropKind::Fixture(area::FixtureKind::Manhole)) && (point_in_polygon(p.pos, &o) || sim::map::dist_to_boundary(&o, p.pos) < 0.3));
                if fits && clear { out.push(Stall { at: c, heading, marked: !parallel, out: Vec2::new(0.0, 0.0), room: STALL_ROOM_M }); }
            }
        }
    }
    out
}

fn fill_stalls(m: &mut MapData, rng: &mut Rng) {
    let stalls = stalls(m);
    for s in &stalls {
        if s.marked {
            let n = Vec2::new(-s.heading.y, s.heading.x);
            for k in [-0.5, 0.5] {
                let e = |d: f32| Vec2::new(s.at.x + n.x * STALL_W * k + s.heading.x * d, s.at.y + n.y * STALL_W * k + s.heading.y * d);
                let (a, b) = (e(-STALL_L * 0.5), e(STALL_L * 0.5));
                if !m.marks.iter().any(|q| ((q.a.x + q.b.x - a.x - b.x) * 0.5).hypot((q.a.y + q.b.y - a.y - b.y) * 0.5) < 0.2) { m.marks.push(Mark { a, b, width: 0.08 }); }
            }
        }
        let bay = m.areas.iter().any(|a| a.kind == AreaKind::Bay && a.contains(s.at));
        if rng.unit_f32() >= if bay { 0.6 } else { 0.35 } { continue }
        m.yard_objects.push(car(m, s));
    }
}

pub const STALL_ROOM_M: f32 = 5.1;
pub const KERB_ROOM_M: f32 = 5.4;

fn car(m: &MapData, s: &Stall) -> YardObject {
    let (long, wide) = sim::map::car_sized(sim::map::country(m), s.room, sim::map::vary(s.at.x, s.at.y, 7));
    let over = (wide - CAR_W_M).max(0.0) * 0.5;
    let at = Vec2::new(s.at.x + s.out.x * over, s.at.y + s.out.y * over);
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
    let cars: Vec<YardObject> = found.iter().map(|s| car(m, s)).collect();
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
                let n = Vec2::new(-u.y, u.x);
                let heading = Vec2::new(u.x * angle.cos() - u.y * angle.sin(), u.x * angle.sin() + u.y * angle.cos());
                let c = Vec2::new(q.x + n.x * side * off, q.y + n.y * side * off);
                s += along + 1.4;
                if !take(wi) { continue }
                let junction = roads.iter().enumerate().any(|(k, o)| k != wi && o.points.windows(2).any(|p| {
                    let dx = p[1].x - p[0].x;
                    let dy = p[1].y - p[0].y;
                    (u.x * dy - u.y * dx).abs() > 0.3 * dx.hypot(dy) && dist_seg(c, p[0], p[1]) < JUNCTION_M.max(o.width * 0.5 + 3.0)
                }));
                let outline = rectangle(c, heading, CAR_LEN_M, CAR_W_M);
                let clearance = rectangle(c, heading, CAR_LEN_M + 0.8, CAR_W_M + 0.4);
                let access = rectangle(Vec2::new(c.x + n.x * side, c.y + n.y * side), u, along + 1.0, across + 2.0 + cycle);
                let room = if kind == ParkingKind::Parallel { KERB_ROOM_M } else { CAR_LEN_M };
                let stall = Stall { at: c, heading, marked: false, out: Vec2::new(n.x * side, n.y * side), room };
                let body = car(m, &stall).outline;
                let body_c = Vec2::new(body.iter().map(|p| p.x).sum::<f32>() * 0.25, body.iter().map(|p| p.y).sum::<f32>() * 0.25);
                let off_road = !m.footing(body_c).cover.carriageway();
                let across_drive = drives.iter().any(|d| overlaps(&access, d) || body.iter().any(|p| point_in_polygon(*p, d) || sim::map::dist_to_boundary(d, *p) < 0.25));
                let taken = cars.iter().any(|o| overlaps(&clearance, o));
                let obstructed = crossings.iter().any(|x| overlaps(&clearance, x))
                    || m.buildings.iter().any(|b| overlaps(&clearance, &b.footprint))
                    || m.paths.iter().any(|p| p.foot_access != Some(sim::map::FootAccess::Private) && p.points.iter().any(|q| point_in_polygon(*q, &access)))
                    || m.props.iter().any(|p| match p.kind { PropKind::Hydrant => dist_seg(p.pos, c, c) < CAR_LEN_M * 0.5 + 4.0, PropKind::Fixture(area::FixtureKind::BusStop | area::FixtureKind::Shelter) => dist_seg(p.pos, c, c) < 14.0, _ => false });
                let inb = |p: Vec2| p.x > 1.0 && p.y > 1.0 && p.x < m.width - 1.0 && p.y < m.height - 1.0;
                let elsewhere = roads.iter().enumerate().any(|(k, o)| k != wi && !o.service && o.drawn && outline.iter().any(|p| sim::map::dist_to_way(*p, o) < o.width * 0.5 - 0.1));
                let tight = [-CAR_LEN_M * 0.5, 0.0, CAR_LEN_M * 0.5].iter().any(|d| {
                    let at = |t: f32| Vec2::new(q.x + u.x * d + n.x * t, q.y + u.y * d + n.y * t);
                    let (mut free, mut best, mut t) = (0.0_f32, 0.0_f32, -w.width * 0.5);
                    while t <= w.width * 0.5 {
                        if point_in_polygon(at(t), &outline) || cars.iter().any(|c| point_in_polygon(at(t), c)) { free = 0.0 } else { free += 0.2; best = best.max(free) }
                        t += 0.2;
                    }
                    best < PASS_M
                });
                if off_road || elsewhere || tight || junction || across_drive || taken || obstructed || dist_seg(m.spawn, c, c) < 4.0 {
                    continue;
                }
                if !outline.iter().all(|p| inb(*p)) {
                    continue;
                }
                cars.push(outline);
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
        m.crossings = vec![sim::map::Crossing { at: Vec2::new(40.0, 40.0), along: Vec2::new(1.0, 0.0), width: 10.0, marks: Some(sim::map::CrossingMarkings::Zebra) }];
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
