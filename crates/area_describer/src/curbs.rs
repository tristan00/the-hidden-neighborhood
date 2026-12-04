use crate::authority::{SidewalkClaim, SourceKind};
use crate::found::Found;
use crate::reconcile::Cover;
use crate::scene::{Scene, Vec2, WalkSides, Way};
use crate::util::median;
use area::{GroundKind, ParkingKind, Sides};

fn cross(a: Vec2, b: Vec2) -> f32 { a.x * b.y - a.y * b.x }
fn sub(a: Vec2, b: Vec2) -> Vec2 { Vec2::new(a.x - b.x, a.y - b.y) }

fn station(q: Vec2, u: Vec2, edges: &[Vec<Vec2>], walks: bool) -> Option<f32> {
    let normal = Vec2::new(-u.y, u.x);
    let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
    for edge in edges {
        if walks && !area::geom::point_in_polygon(q, edge) { continue; }
        for segment in edge.windows(2) {
            let v = sub(segment[1], segment[0]);
            if (u.x * v.x + u.y * v.y).abs() < 0.75 * v.x.hypot(v.y) { continue; }
            let denominator = cross(normal, v);
            if denominator.abs() < 1e-6 { continue; }
            let delta = sub(segment[0], q);
            let (distance, along) = (cross(delta, v) / denominator, cross(delta, normal) / denominator);
            if !(0.0..=1.0).contains(&along) || !(if walks { 0.05..=8.0 } else { 0.5..=35.0 }).contains(&distance.abs()) { continue; }
            if distance > 0.0 { left = left.min(distance); } else { right = right.max(distance); }
        }
    }
    let width = left - right;
    let offset = (left + right) * 0.5;
    let centered = offset.abs() <= if walks { (width * 0.15).max(0.3) } else { (width * 0.2).max(2.0) };
    ((if walks { 0.5..=8.0 } else { 2.0..=50.0 }).contains(&width) && centered).then_some(width)
}

fn measure(way: &Way, others: &[Way], edges: &[Vec<Vec2>], walks: bool) -> Option<f32> {
    let mut widths = Vec::new();
    for segment in way.points.windows(2) {
        let v = sub(segment[1], segment[0]);
        let length = v.x.hypot(v.y);
        if length < 4.0 { continue; }
        let u = Vec2::new(v.x / length, v.y / length);
        let mut along = 2.0;
        while along <= length - 2.0 {
            let q = Vec2::new(segment[0].x + u.x * along, segment[0].y + u.y * along);
            along += 5.0;
            let junction = others.iter().flat_map(|w| w.points.windows(2)).any(|s| {
                let d = sub(s[1], s[0]);
                cross(u, d).abs() > 0.35 * d.x.hypot(d.y) && crate::scene::dist_seg(q, s[0], s[1]) < 10.0
            });
            if !junction { widths.extend(station(q, u, edges, walks)); }
        }
    }
    if widths.len() < 3 { return None; }
    let count = widths.len();
    let width = median(&mut widths);
    widths.retain(|w| (w - width).abs() <= (width * 0.08).max(0.6));
    (widths.len() >= 3 && widths.len() * 5 >= count * 3).then(|| median(&mut widths))
}

fn closed(ring: &[Vec2]) -> Vec<Vec2> {
    ring.iter().chain(ring.first()).copied().collect()
}

pub fn apply(scene: &mut Scene, layers: &[Found]) {
    let rings = |kind| layers.iter().flat_map(|l| &l.ground).filter(move |g| g.kind == kind).map(|g| closed(&g.outline));
    let kerbs: Vec<Vec<Vec2>> = layers.iter().flat_map(|l| &l.kerbs).map(|k| k.line.clone()).chain(rings(GroundKind::Carriageway)).collect();
    let walks: Vec<Vec<Vec2>> = rings(GroundKind::Footway).collect();
    let roads = scene.roads.clone();
    for (ways, edges, walk) in [(&mut scene.roads, &kerbs, false), (&mut scene.paths, &walks, true)] {
        for way in ways.iter_mut().filter(|w| !w.bridge) {
            if let Some(width) = measure(way, &roads, edges, walk).filter(|w| *w <= if walk { 8.0 } else if way.service { 12.0 } else { 30.0 }) {
                way.set_width(SourceKind::Register, (width * 100.0).round() / 100.0);
            }
        }
    }
}

fn paved_runs(c: Vec2, n: Vec2, paved: &dyn Fn(Vec2) -> bool) -> Option<(f32, f32, f32)> {
    const STEP: f32 = 0.5;
    let at = |k: usize| paved(Vec2::new(c.x + n.x * k as f32 * STEP, c.y + n.y * k as f32 * STEP));
    let mut edge = 0;
    while edge < 30 && (at(edge) || at(edge + 1)) {
        edge += 1;
    }
    if !(4..24).contains(&edge) {
        return None;
    }
    let walk = (edge..edge + 14).find(|&k| at(k));
    let Some(walk) = walk else { return Some((edge as f32 * STEP, 0.0, 0.0)) };
    let run = (walk..walk + 12).take_while(|&k| at(k)).count();
    let strip = (2..=6).contains(&run);
    Some((edge as f32 * STEP, if strip { (walk - edge) as f32 * STEP } else { 0.0 }, if strip { run as f32 * STEP } else { 0.0 }))
}

pub fn from_cover(scene: &mut Scene, paved: &dyn Fn(Vec2) -> bool) {
    let roads = scene.roads.clone();
    for (wi, way) in scene.roads.iter_mut().enumerate().filter(|(_, w)| !w.bridge && !w.service) {
        let mut sides: [Vec<(f32, f32, f32)>; 2] = [Vec::new(), Vec::new()];
        let mut stations = 0;
        for segment in roads[wi].points.windows(2) {
            let v = sub(segment[1], segment[0]);
            let length = v.x.hypot(v.y);
            let u = Vec2::new(v.x / length.max(0.01), v.y / length.max(0.01));
            let mut along = 2.0;
            while along < length {
                let c = Vec2::new(segment[0].x + u.x * along, segment[0].y + u.y * along);
                along += 4.0;
                if roads.iter().enumerate().any(|(k, o)| k != wi && crate::scene::dist_to_way(c, o) < 14.0) {
                    continue;
                }
                stations += 1;
                sides[0].extend(paved_runs(c, Vec2::new(-u.y, u.x), paved));
                sides[1].extend(paved_runs(c, Vec2::new(u.y, -u.x), paved));
            }
        }
        if sides.iter().any(|s| s.len() < 4 || s.len() * 2 < stations) {
            continue;
        }
        let edge = |s: &[(f32, f32, f32)]| {
            let mut edges: Vec<f32> = s.iter().map(|r| r.0).collect();
            let mid = median(&mut edges);
            (edges.iter().filter(|e| (**e - mid).abs() <= 1.0).count() * 5 >= edges.len() * 3).then_some(mid)
        };
        let (Some(left), Some(right)) = (edge(&sides[0]), edge(&sides[1])) else { continue };
        if (4.0..=24.0).contains(&(left + right)) {
            way.set_width(SourceKind::Sensor, left + right);
        }
        if way.width_claim.is_known() && (way.width - left - right).abs() > 2.0 {
            continue;
        }
        let walks: Vec<Option<(f32, f32)>> = sides.iter().map(|s| {
            let seen: Vec<_> = s.iter().filter(|r| r.2 > 0.0).collect();
            (seen.len() * 5 >= s.len() * 2).then(|| (median(&mut seen.iter().map(|r| r.1).collect::<Vec<_>>()), median(&mut seen.iter().map(|r| r.2).collect::<Vec<_>>())))
        }).collect();
        let seen: Vec<(f32, f32)> = walks.iter().flatten().copied().collect();
        if seen.is_empty() {
            continue;
        }
        let sides = match (walks[0], walks[1]) { (Some(_), None) => WalkSides::Left, (None, Some(_)) => WalkSides::Right, _ => WalkSides::Both };
        let verge_m = seen.iter().map(|s| s.0).sum::<f32>() / seen.len() as f32;
        let walk_m = seen.iter().map(|s| s.1).sum::<f32>() / seen.len() as f32;
        way.set_sidewalk(SourceKind::Sensor, SidewalkClaim::Present { walk_m: Some(walk_m), verge_m: Some(verge_m), sides });
    }
}

struct Side {
    verge: Vec<f32>,
    walk: Vec<f32>,
    bays: Vec<f32>,
    cycle: usize,
    stations: usize,
}

fn profile(cover: &Cover, c: Vec2, n: Vec2, side: &mut Side) {
    const STEP: f32 = 0.25;
    let kind = |d: f32| cover.at(Vec2::new(c.x + n.x * d, c.y + n.y * d));
    let road = |k: u16| k == GroundKind::Carriageway as u16 + 1 || k == GroundKind::SpeedHump as u16 + 1;
    let Some(edge) = (0..60).map(|k| k as f32 * STEP).find(|&d| !road(kind(d))).filter(|d| *d > 0.9) else { return };
    let (mut verge, mut walk, mut bays, mut cycle) = (0.0, 0.0, 0.0, 0.0);
    for k in 0..36 {
        let g = kind(edge + k as f32 * STEP);
        let is = |want: GroundKind| g == want as u16 + 1;
        if is(GroundKind::Footway) {
            walk += STEP;
        } else if walk > 0.0 {
            break;
        } else if is(GroundKind::ParkingBay) {
            bays += STEP;
        } else if is(GroundKind::Cycleway) {
            cycle += STEP;
        } else if is(GroundKind::Grass) || is(GroundKind::Planting) || is(GroundKind::Shrubs) {
            verge += STEP;
        } else {
            break;
        }
    }
    side.stations += 1;
    side.verge.push(if walk > 0.0 { verge } else { 0.0 });
    side.walk.push(walk);
    side.cycle += (cycle >= 1.0) as usize;
    if bays > 0.0 {
        side.bays.push(bays);
    }
}

pub fn sections(scene: &mut Scene, layers: &[Found]) {
    let mut street_layers: Vec<&Found> = layers.iter().filter(|l| l.street_surfaces && !l.source.is_modelled()).collect();
    if street_layers.is_empty() {
        return;
    }
    street_layers.sort_by_key(|l| crate::authority::rank(l.source, crate::authority::Attr::Geometry));
    let mut cover = Cover::new(scene.width, 0.25);
    for g in street_layers.into_iter().flat_map(|l| &l.ground) {
        cover.stamp(&g.outline, &g.holes, g.kind as u16 + 1);
    }
    let roads = scene.roads.clone();
    for (wi, way) in scene.roads.iter_mut().enumerate().filter(|(_, w)| !w.bridge) {
        let mut sides = [0, 1].map(|_| Side { verge: Vec::new(), walk: Vec::new(), bays: Vec::new(), cycle: 0, stations: 0 });
        for segment in roads[wi].points.windows(2) {
            let v = sub(segment[1], segment[0]);
            let length = v.x.hypot(v.y);
            let u = Vec2::new(v.x / length.max(0.01), v.y / length.max(0.01));
            let mut along = 2.0;
            while along < length {
                let c = Vec2::new(segment[0].x + u.x * along, segment[0].y + u.y * along);
                along += 4.0;
                if roads.iter().enumerate().any(|(k, o)| k != wi && crate::scene::dist_to_way(c, o) < 9.0) {
                    continue;
                }
                profile(&cover, c, Vec2::new(-u.y, u.x), &mut sides[0]);
                profile(&cover, c, Vec2::new(u.y, -u.x), &mut sides[1]);
            }
        }
        if sides.iter().any(|s| s.stations < 3) {
            continue;
        }
        let depth = |s: &mut Side| (s.bays.len() * 2 >= s.stations).then(|| median(&mut s.bays)).map(|d| if d < 3.4 { ParkingKind::Parallel } else { ParkingKind::Perpendicular });
        let [left, right] = &mut sides;
        way.parking_left = way.parking_left.or(depth(left));
        way.parking_right = way.parking_right.or(depth(right));
        let cycle = |s: &Side| s.cycle * 2 > s.stations;
        way.cycle_lane_sides = way.cycle_lane_sides.or(match (cycle(left), cycle(right)) { (true, true) => Some(Sides::Both), (true, false) => Some(Sides::Left), (false, true) => Some(Sides::Right), _ => None });
        let walks = |s: &mut Side| {
            let mut ws: Vec<f32> = s.walk.iter().copied().filter(|&w| w >= 0.7).collect();
            let mut vs: Vec<f32> = s.walk.iter().zip(&s.verge).filter(|&(w, _)| *w >= 0.7).map(|(_, &v)| v).collect();
            (ws.len() * 2 > s.stations).then(|| (median(&mut ws), median(&mut vs)))
        };
        let found = [walks(left), walks(right)];
        let seen: Vec<(f32, f32)> = found.into_iter().flatten().collect();
        let claim = if seen.is_empty() {
            SidewalkClaim::Absent
        } else {
            let sides = match found { [Some(_), None] => WalkSides::Left, [None, Some(_)] => WalkSides::Right, _ => WalkSides::Both };
            let mean = |f: fn(&(f32, f32)) -> f32| (seen.iter().map(f).sum::<f32>() / seen.len() as f32 * 10.0).round() / 10.0;
            SidewalkClaim::Present { walk_m: Some(mean(|s| s.0)), verge_m: Some(mean(|s| s.1)), sides }
        };
        way.set_sidewalk(SourceKind::Register, claim);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_curbs_preserve_full_paved_width_and_exclude_crossing_junctions() {
        let way = Way::new(vec![Vec2::new(0.0, 20.0), Vec2::new(100.0, 20.0)], 8.0);
        let curbs = vec![vec![Vec2::new(0.0, 13.0), Vec2::new(100.0, 13.0)], vec![Vec2::new(0.0, 27.0), Vec2::new(100.0, 27.0)]];
        let crossing = Way::new(vec![Vec2::new(50.0, 0.0), Vec2::new(50.0, 40.0)], 10.0);
        assert!((measure(&way, &[crossing], &curbs, false).unwrap() - 14.0).abs() < 0.001);
        assert!(measure(&way, &[], &curbs[..1], false).is_none());
    }

    #[test]
    fn registered_surfaces_give_the_side_strips_beyond_the_kerb() {
        let strip = |kind, lo: f32, hi: f32| area::Ground::new(kind, vec![Vec2::new(0.0, lo), Vec2::new(100.0, lo), Vec2::new(100.0, hi), Vec2::new(0.0, hi)]);
        let ground = vec![strip(GroundKind::Carriageway, 47.0, 53.0), strip(GroundKind::ParkingBay, 53.0, 55.0), strip(GroundKind::Footway, 55.0, 57.0), strip(GroundKind::Grass, 45.0, 47.0)];
        let layer = Found { ground, street_surfaces: true, ..Default::default() };
        let mut scene = Scene { width: 100.0, height: 100.0, roads: vec![Way::new(vec![Vec2::new(0.0, 50.0), Vec2::new(100.0, 50.0)], 6.0)], ..Default::default() };
        sections(&mut scene, &[layer]);
        let w = &scene.roads[0];
        assert_eq!((w.walk_m, w.walk_sides, w.parking_left, w.parking_right), (2.0, WalkSides::Left, Some(ParkingKind::Parallel), None));
    }

    #[test]
    fn a_cover_raster_gives_kerb_to_kerb_width_verge_and_sidewalk() {
        let mut scene = Scene { width: 200.0, height: 100.0, roads: vec![Way::new(vec![Vec2::new(0.0, 50.0), Vec2::new(200.0, 50.0)], 6.5)], ..Default::default() };
        from_cover(&mut scene, &|p| (45.0..55.0).contains(&p.y) || (58.0..60.0).contains(&p.y));
        let w = &scene.roads[0];
        assert!(w.width_claim.is_known() && (w.width - 10.0).abs() <= 1.0, "{}", w.width);
        assert!(w.walk_sides == WalkSides::Left && (w.verge_m - 3.0).abs() <= 1.0 && (w.walk_m - 2.0).abs() <= 1.0, "{} {}", w.verge_m, w.walk_m);
    }

    #[test]
    fn skewed_or_partial_curb_evidence_does_not_invent_width() {
        let way = Way::new(vec![Vec2::new(0.0, 20.0), Vec2::new(100.0, 20.0)], 8.0);
        let curbs = vec![vec![Vec2::new(0.0, 19.0), Vec2::new(100.0, 19.0)], vec![Vec2::new(0.0, 40.0), Vec2::new(100.0, 40.0)]];
        assert!(measure(&way, &[], &curbs, false).is_none());
    }

    #[test]
    fn sidewalk_width_requires_contained_centered_repeated_sections() {
        let way = Way::new(vec![Vec2::new(2.0, 20.0), Vec2::new(98.0, 20.0)], 1.5);
        let ring = |lo: f32, hi: f32| closed(&[Vec2::new(0.0, lo), Vec2::new(100.0, lo), Vec2::new(100.0, hi), Vec2::new(0.0, hi)]);
        assert!((measure(&way, &[], &[ring(18.5, 21.5)], true).unwrap() - 3.0).abs() < 0.001);
        assert!(measure(&way, &[], &[ring(22.0, 25.0)], true).is_none());
    }

    #[test]
    fn sections_ignores_non_street_surface_layers() {
        let strip = |kind, lo: f32, hi: f32| area::Ground::new(kind, vec![Vec2::new(0.0, lo), Vec2::new(100.0, lo), Vec2::new(100.0, hi), Vec2::new(0.0, hi)]);
        let street = Found {
            source: SourceKind::Register,
            street_surfaces: true,
            ground: vec![strip(GroundKind::Carriageway, 47.0, 53.0), strip(GroundKind::Footway, 53.0, 55.0)],
            ..Default::default()
        };
        let other = Found {
            source: SourceKind::Register,
            street_surfaces: false,
            ground: vec![strip(GroundKind::Park, 0.0, 100.0)],
            ..Default::default()
        };
        let mut scene = Scene { width: 100.0, height: 100.0, roads: vec![Way::new(vec![Vec2::new(0.0, 50.0), Vec2::new(100.0, 50.0)], 6.0)], ..Default::default() };
        sections(&mut scene, &[street, other]);
        assert_eq!((scene.roads[0].walk_m, scene.roads[0].walk_sides), (2.0, WalkSides::Left));
    }
}
