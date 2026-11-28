
use sim::core::rng::Rng;
use sim::map::{BuildingKind, dist_seg, parking_angle as angle, point_in_polygon, MapData, ParkingKind, Source, Vec2, YardKind, YardObject, PARKED_CAR_LENGTH_M as CAR_LEN_M, PARKED_CAR_WIDTH_M as CAR_W_M};

pub const PARK_BOTH_M: f32 = 9.5;
pub const PARK_ONE_M: f32 = 7.2;
pub const JUNCTION_M: f32 = 9.0;
pub const PARK_BUSY_BOTH_M: f32 = 8.0;
pub const PARK_BUSY_ONE_M: f32 = 6.0;
const SALT: u64 = 0x57EE_7000_0000_0005;

fn overlaps(a: &[Vec2], b: &[Vec2]) -> bool {
    a.iter().any(|p| point_in_polygon(*p, b)) || b.iter().any(|p| point_in_polygon(*p, a))
        || (0..a.len()).any(|i| (0..b.len()).any(|j| crate::gamify::drivable::seg_cross(a[i], a[(i + 1) % a.len()], b[j], b[(j + 1) % b.len()]).is_some()))
}

fn rectangle(c: Vec2, u: Vec2, length: f32, width: f32) -> Vec<Vec2> {
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter()
        .map(|(a, b)| Vec2::new(c.x + u.x * a * length * 0.5 - u.y * b * width * 0.5, c.y + u.y * a * length * 0.5 + u.x * b * width * 0.5)).collect()
}

fn kerbside_demand(m: &MapData) -> Vec<f32> {
    let mut homes = vec![(0.0f32, 0.0f32); m.roads.len()];
    for b in m.buildings.iter().filter(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments)) {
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
    homes.into_iter().map(|(n, without)| if n > 0.0 { without / n } else { 0.3 }).collect()
}

pub fn park(m: &mut MapData, seed: u64) {
    let mut rng = Rng::new(seed ^ SALT);
    let demand = kerbside_demand(m);
    for (w, &need) in m.roads.iter_mut().zip(&demand) {
        let candidates = [w.parking_left, w.parking_right];
        let (width, one_way) = (w.width, w.oneway == Some(true));
        let busy = need >= 0.5;
        let both = if busy { PARK_BUSY_BOTH_M } else { PARK_BOTH_M };
        let one = if one_way { 5.2 } else if busy { PARK_BUSY_ONE_M } else { PARK_ONE_M };
        let fallback = |left: bool| (width >= both || (left && width >= one)).then_some(ParkingKind::Parallel);
        w.parking_left = w.parking_left.or_else(|| fallback(true));
        w.parking_right = w.parking_right.or_else(|| fallback(false));
        let (low, high) = w.travel_bounds();
        if high - low < w.lanes.map_or(2.6, |n| n.max(1) as f32 * 2.6) {
            w.parking_left = candidates[0];
            w.parking_right = candidates[1];
        }
    }
    let roads = m.roads.clone();
    let drives: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| y.outline.clone()).collect();
    let crossings: Vec<Vec<Vec2>> = m.crossings.iter().map(|c| rectangle(c.at, c.along, 6.0, c.width + 1.0)).collect();
    let mut cars: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Car).map(|y| y.outline.clone()).collect();
    for (wi, w) in roads.iter().enumerate() {
        let sides: Vec<_> = [(1.0, w.parking_left), (-1.0, w.parking_right)].into_iter()
            .filter_map(|(side, kind)| kind.filter(|k| *k != ParkingKind::None).map(|k| (side, k))).collect();
        let (low, high) = w.travel_bounds();
        if high - low < w.lanes.map_or(2.6, |n| n.max(1) as f32 * 2.6) { continue; }
        for seg in w.points.windows(2) {
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            if len < CAR_LEN_M + 2.0 {
                continue;
            }
            let u = Vec2::new((seg[1].x - seg[0].x) / len, (seg[1].y - seg[0].y) / len);
            let n = Vec2::new(-u.y, u.x);
            for &(side, kind) in &sides {
                let angle = angle(kind) * side;
                let heading = Vec2::new(u.x * angle.cos() - u.y * angle.sin(), u.x * angle.sin() + u.y * angle.cos());
                let across = CAR_W_M * angle.cos().abs() + CAR_LEN_M * angle.sin().abs();
                let along = CAR_LEN_M * angle.cos().abs() + CAR_W_M * angle.sin().abs();
                let cycle = w.cycle_width(side > 0.0);
                let off = w.width * 0.5 - across * 0.5 - 0.25;
                let mut s = 1.0 + along * 0.5;
                while s + along * 0.5 < len - 1.0 {
                    let c = Vec2::new(seg[0].x + u.x * s + n.x * side * off, seg[0].y + u.y * s + n.y * side * off);
                    s += along + 1.4;
                    let take = rng.unit_f32() < 0.2 + 0.65 * demand[wi];
                    if !take {
                        continue;
                    }
                    let junction = roads.iter().enumerate().any(|(k, o)| k != wi && o.points.windows(2).any(|p| {
                        let dx = p[1].x - p[0].x;
                        let dy = p[1].y - p[0].y;
                        (u.x * dy - u.y * dx).abs() > 0.3 * dx.hypot(dy) && dist_seg(c, p[0], p[1]) < JUNCTION_M.max(o.width * 0.5 + 3.0)
                    }));
                    let outline = rectangle(c, heading, CAR_LEN_M, CAR_W_M);
                    let clearance = rectangle(c, heading, CAR_LEN_M + 0.8, CAR_W_M + 0.4);
                    let access = rectangle(Vec2::new(c.x + n.x * side, c.y + n.y * side), u, along + 1.0, across + 2.0 + cycle);
                    let across_drive = drives.iter().any(|d| overlaps(&access, d));
                    let taken = cars.iter().any(|o| overlaps(&clearance, o));
                    let obstructed = crossings.iter().any(|x| overlaps(&clearance, x))
                        || m.buildings.iter().any(|b| overlaps(&clearance, &b.footprint))
                        || m.paths.iter().any(|p| p.points.iter().any(|q| point_in_polygon(*q, &access)))
                        || m.props.iter().any(|p| matches!(p.kind, sim::map::PropKind::Hydrant) && dist_seg(p.pos, c, c) < CAR_LEN_M);
                    let inb = |p: Vec2| p.x > 1.0 && p.y > 1.0 && p.x < m.width - 1.0 && p.y < m.height - 1.0;
                    if junction || across_drive || taken || obstructed || dist_seg(m.spawn, c, c) < 4.0 {
                        continue;
                    }
                    if !outline.iter().all(|p| inb(*p)) {
                        continue;
                    }
                    cars.push(outline.clone());
                    m.yard_objects.push(YardObject { colour: None, kind: YardKind::Car, outline, height_m: YardKind::Car.default_height_m(), source: Source::Generated });
                }
            }
        }
    }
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
        m.yard_objects = vec![YardObject { colour: None, kind: YardKind::Driveway, outline: rectangle(Vec2::new(80.0, 48.0), Vec2::new(0.0, 1.0), 10.0, 3.0), height_m: 0.02, source: Source::Lidar }];
        m.crossings = vec![sim::map::Crossing { at: Vec2::new(40.0, 40.0), along: Vec2::new(1.0, 0.0), width: 10.0, zebra: true }];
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
