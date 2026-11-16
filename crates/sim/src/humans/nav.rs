//! Geometry and path finding for walkers: segment tests, nearest points and a small
//! visibility-graph shortest path around buildings and water. Deterministic (no unordered
//! collections; ties broken by index).

use crate::map::{AreaKind, MapData, Vec2};

pub fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

pub fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f32;
    Vec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

fn cross(o: Vec2, a: Vec2, b: Vec2) -> f32 {
    (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x)
}

/// Proper crossing of segments ab and cd.
pub fn segments_intersect(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    d1 != 0.0 && d2 != 0.0 && d3 != 0.0 && d4 != 0.0 && (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0)
}

pub fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn segment_crosses_polygon(a: Vec2, b: Vec2, poly: &[Vec2]) -> bool {
    if point_in_polygon(a, poly) || point_in_polygon(b, poly) {
        return true;
    }
    (0..poly.len()).any(|i| segments_intersect(a, b, poly[i], poly[(i + 1) % poly.len()]))
}

/// Closest point to `p` on the segment ab.
pub fn nearest_on_segment(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    if l2 <= f32::EPSILON {
        return a;
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0);
    Vec2::new(a.x + dx * t, a.y + dy * t)
}

/// Closest point to `p` on an open polyline (or closed ring if `closed`); `None` if empty.
pub fn nearest_on_polyline(p: Vec2, pts: &[Vec2], closed: bool) -> Option<Vec2> {
    let n = pts.len();
    if n == 0 {
        return None;
    }
    if n == 1 {
        return Some(pts[0]);
    }
    let segs = if closed { n } else { n - 1 };
    let mut best: Option<(f32, Vec2)> = None;
    for i in 0..segs {
        let q = nearest_on_segment(p, pts[i], pts[(i + 1) % n]);
        let d = dist(p, q);
        if best.map_or(true, |(bd, _)| d < bd) {
            best = Some((d, q));
        }
    }
    best.map(|(_, q)| q)
}

/// Obstacle polygons for walkers: buildings and water.
fn obstacles(map: &MapData) -> impl Iterator<Item = &[Vec2]> {
    map.buildings
        .iter()
        .map(|b| b.footprint.as_slice())
        .chain(map.areas.iter().filter(|a| a.kind == AreaKind::Water).map(|a| a.polygon.as_slice()))
}

/// Straight segment is walkable: both ends free and no obstacle crossed.
pub fn clear_segment(map: &MapData, a: Vec2, b: Vec2) -> bool {
    !map.is_blocked(a) && !map.is_blocked(b) && !obstacles(map).any(|p| segment_crosses_polygon(a, b, p))
}

/// Whether a building blocks sight between a and b (water does not).
pub fn sight_blocked(map: &MapData, a: Vec2, b: Vec2) -> bool {
    map.buildings.iter().any(|bd| segment_crosses_polygon(a, b, &bd.footprint))
}

/// Corners of an obstacle pushed `margin` metres outward from its centroid.
fn inflated_corners(poly: &[Vec2], margin: f32) -> Vec<Vec2> {
    let c = centroid(poly);
    poly.iter()
        .map(|p| {
            let (dx, dy) = (p.x - c.x, p.y - c.y);
            let l = (dx * dx + dy * dy).sqrt().max(1e-3);
            Vec2::new(p.x + dx / l * margin, p.y + dy / l * margin)
        })
        .collect()
}

/// An obstacle polygon with its bounding box, for cheap rejection.
struct Obstacle<'a> {
    poly: &'a [Vec2],
    min: Vec2,
    max: Vec2,
}

impl Obstacle<'_> {
    /// Whether the segment ab can possibly touch this obstacle (bounding boxes overlap).
    fn near_segment(&self, a: Vec2, b: Vec2) -> bool {
        a.x.max(b.x) >= self.min.x && a.x.min(b.x) <= self.max.x && a.y.max(b.y) >= self.min.y && a.y.min(b.y) <= self.max.y
    }
}

/// Obstacles whose bounding box touches the box `[minx,maxx] x [miny,maxy]`. A segment or point inside the
/// box can only meet these, so path finding checks this short list instead of every building on the map.
fn obstacles_in(map: &MapData, minx: f32, maxx: f32, miny: f32, maxy: f32) -> Vec<Obstacle<'_>> {
    obstacles(map)
        .filter_map(|poly| {
            let (mut min, mut max) = (Vec2::new(f32::INFINITY, f32::INFINITY), Vec2::new(f32::NEG_INFINITY, f32::NEG_INFINITY));
            for p in poly.iter() {
                min = Vec2::new(min.x.min(p.x), min.y.min(p.y));
                max = Vec2::new(max.x.max(p.x), max.y.max(p.y));
            }
            (max.x >= minx && min.x <= maxx && max.y >= miny && min.y <= maxy).then_some(Obstacle { poly, min, max })
        })
        .collect()
}

/// `MapData::is_blocked` restricted to the obstacles in `local` (valid for points inside their box).
fn blocked_local(map: &MapData, local: &[Obstacle], p: Vec2) -> bool {
    !map.in_bounds(p) || local.iter().any(|o| p.x >= o.min.x && p.x <= o.max.x && p.y >= o.min.y && p.y <= o.max.y && point_in_polygon(p, o.poly))
}

/// Straight segment between two points already known to be free: no obstacle edge is crossed.
fn clear_between_free(local: &[Obstacle], a: Vec2, b: Vec2) -> bool {
    !local.iter().any(|o| {
        o.near_segment(a, b) && (0..o.poly.len()).any(|i| segments_intersect(a, b, o.poly[i], o.poly[(i + 1) % o.poly.len()]))
    })
}

/// Shortest walkable route from `a` to `b` as waypoints (excluding `a`, including `b`).
/// `None` if no route exists or an end is blocked. A single waypoint when the line is clear.
///
/// Short routes are searched exactly among the obstacles within 20 m of the box spanned by `a` and `b`; a route
/// that leaves that box is planned on a 1 m grid over a 150 m margin. Either way the cost does not grow with the
/// size of the map.
pub fn find_path(map: &MapData, a: Vec2, b: Vec2) -> Option<Vec<Vec2>> {
    // The visibility search is exact and cheap for the usual short routes. A route that has to leave its small
    // box (round a long block) is found by a grid search over a wider box instead, which costs the same
    // wherever the walls are.
    find_path_within(map, a, b, 20.0).or_else(|| grid_path(map, a, b, GRID_MARGIN_M))
}

/// Margin (metres around the box spanned by both ends) of the grid search behind [`find_path`].
const GRID_MARGIN_M: f32 = 150.0;

/// Shortest route over 1 m cells (4-neighbour; each step is checked for thin walls), straightened wherever the
/// way is clear. Waypoints exclude `a` and end at `b`. `None` when walled off within the box. Deterministic:
/// integer costs, ties broken by cell index.
fn grid_path(map: &MapData, a: Vec2, b: Vec2, margin: f32) -> Option<Vec<Vec2>> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    if map.is_blocked(a) || map.is_blocked(b) {
        return None;
    }
    let x0 = ((a.x.min(b.x) - margin).floor() as i32).max(0);
    let y0 = ((a.y.min(b.y) - margin).floor() as i32).max(0);
    let x1 = ((a.x.max(b.x) + margin).ceil() as i32).min(map.width.ceil() as i32 - 1);
    let y1 = ((a.y.max(b.y) + margin).ceil() as i32).min(map.height.ceil() as i32 - 1);
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    if w <= 0 || h <= 0 {
        return None;
    }
    let local = obstacles_in(map, x0 as f32, (x1 + 1) as f32, y0 as f32, (y1 + 1) as f32);
    let centre = |c: (i32, i32)| Vec2::new(c.0 as f32 + 0.5, c.1 as f32 + 0.5);
    let cell_of = |p: Vec2| ((p.x.floor() as i32).clamp(x0, x1), (p.y.floor() as i32).clamp(y0, y1));
    let idx = |c: (i32, i32)| ((c.1 - y0) * w + (c.0 - x0)) as usize;
    // A cell centre that is itself blocked (an end standing on a sliver) cannot start or finish the grid walk:
    // use the nearest free centre in sight instead.
    let free_near = |p: Vec2| -> Option<(i32, i32)> {
        let c = cell_of(p);
        let mut best: Option<(f32, (i32, i32))> = None;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let n = (c.0 + dx, c.1 + dy);
                if n.0 < x0 || n.0 > x1 || n.1 < y0 || n.1 > y1 || map.is_blocked(centre(n)) || !clear_between_free(&local, p, centre(n)) {
                    continue;
                }
                let d = dist(p, centre(n));
                if best.map_or(true, |(bd, _)| d < bd) {
                    best = Some((d, n));
                }
            }
        }
        best.map(|(_, n)| n)
    };
    let (start, goal) = (free_near(a)?, free_near(b)?);
    let mut g = vec![u32::MAX; (w * h) as usize];
    let mut prev = vec![u32::MAX; (w * h) as usize];
    let mut heap = BinaryHeap::new();
    let hcost = |c: (i32, i32)| ((c.0 - goal.0).abs() + (c.1 - goal.1).abs()) as u32 * 100;
    g[idx(start)] = 0;
    heap.push(Reverse((hcost(start), idx(start) as u32, start)));
    let mut found = false;
    while let Some(Reverse((_, _, c))) = heap.pop() {
        if c == goal {
            found = true;
            break;
        }
        let gc = g[idx(c)];
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let n = (c.0 + dx, c.1 + dy);
            if n.0 < x0 || n.0 > x1 || n.1 < y0 || n.1 > y1 || g[idx(n)] <= gc + 100 {
                continue;
            }
            if map.is_blocked(centre(n)) || !clear_between_free(&local, centre(c), centre(n)) {
                continue;
            }
            g[idx(n)] = gc + 100;
            prev[idx(n)] = idx(c) as u32;
            heap.push(Reverse((gc + 100 + hcost(n), idx(n) as u32, n)));
        }
    }
    if !found {
        return None;
    }
    let mut cells = vec![goal];
    let mut cur = idx(goal);
    while prev[cur] != u32::MAX {
        cur = prev[cur] as usize;
        cells.push(((cur as i32) % w + x0, (cur as i32) / w + y0));
    }
    cells.reverse();
    // Straighten: from each waypoint jump to the furthest later one that is in clear sight (exact edge tests: a
    // sampled test misses slivers of wall thinner than its step and would wedge the walker against them).

    let mut pts = vec![a];
    pts.extend(cells.iter().map(|&c| centre(c)));
    pts.push(b);
    let mut out = Vec::new();
    let mut i = 0;
    while i < pts.len() - 1 {
        let mut j = pts.len() - 1;
        while j > i + 1 && !clear_between_free(&local, pts[i], pts[j]) {
            j -= 1;
        }
        out.push(pts[j]);
        i = j;
    }
    Some(out)
}

fn find_path_within(map: &MapData, a: Vec2, b: Vec2, margin: f32) -> Option<Vec<Vec2>> {
    let (minx, maxx) = (a.x.min(b.x) - margin, a.x.max(b.x) + margin);
    let (miny, maxy) = (a.y.min(b.y) - margin, a.y.max(b.y) + margin);
    let local = obstacles_in(map, minx, maxx, miny, maxy);
    if blocked_local(map, &local, a) || blocked_local(map, &local, b) {
        return None;
    }
    if clear_between_free(&local, a, b) {
        return Some(vec![b]);
    }
    let mut nodes = vec![a, b];
    for o in &local {
        for c in inflated_corners(o.poly, 0.8) {
            if c.x >= minx && c.x <= maxx && c.y >= miny && c.y <= maxy && !blocked_local(map, &local, c) {
                nodes.push(c);
            }
        }
    }
    let n = nodes.len();
    let mut best = vec![f32::INFINITY; n];
    let mut prev = vec![usize::MAX; n];
    let mut done = vec![false; n];
    best[0] = 0.0;
    loop {
        let mut u = usize::MAX;
        for i in 0..n {
            // A*: the straight-line distance to `b` never overestimates, so the first time `b` is
            // reached the route is a shortest one, with far fewer visibility tests than plain Dijkstra.
            if !done[i] && best[i].is_finite() && (u == usize::MAX || best[i] + dist(nodes[i], b) < best[u] + dist(nodes[u], b)) {
                u = i;
            }
        }
        if u == usize::MAX || u == 1 {
            break;
        }
        done[u] = true;
        for v in 0..n {
            if done[v] {
                continue;
            }
            let d = best[u] + dist(nodes[u], nodes[v]);
            if d < best[v] && clear_between_free(&local, nodes[u], nodes[v]) {
                best[v] = d;
                prev[v] = u;
            }
        }
    }
    if !best[1].is_finite() {
        return None;
    }
    let mut path = vec![b];
    let mut cur = prev[1];
    while cur != 0 {
        path.push(nodes[cur]);
        cur = prev[cur];
    }
    path.reverse();
    Some(path)
}

/// Move `pos` toward `target` by at most `step` metres, sliding along obstacles.
/// Returns the new position and whether it moved.
pub fn step_toward(map: &MapData, pos: Vec2, target: Vec2, step: f32) -> (Vec2, bool) {
    let d = dist(pos, target);
    if d <= 1e-4 {
        return (pos, false);
    }
    let k = (step / d).min(1.0);
    let full = Vec2::new(pos.x + (target.x - pos.x) * k, pos.y + (target.y - pos.y) * k);
    for p in [full, Vec2::new(full.x, pos.y), Vec2::new(pos.x, full.y)] {
        if p != pos && !map.is_blocked(p) {
            return (p, true);
        }
    }
    (pos, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::test_map;

    #[test]
    fn routes_around_a_house() {
        let m = test_map();
        let a = Vec2::new(27.0, 90.0);
        let b = Vec2::new(27.0, 60.0);
        assert!(!clear_segment(&m, a, b));
        let p = find_path(&m, a, b).expect("route exists");
        assert!(p.len() >= 2);
        let mut cur = a;
        for w in &p {
            assert!(clear_segment(&m, cur, *w));
            cur = *w;
        }
        assert_eq!(cur, b);
    }

    #[test]
    fn blocked_end_has_no_route() {
        let m = test_map();
        assert!(find_path(&m, Vec2::new(27.0, 77.0), Vec2::new(27.0, 60.0)).is_none());
    }

    #[test]
    fn sight_blocked_by_building_not_by_open_ground() {
        let m = test_map();
        assert!(sight_blocked(&m, Vec2::new(27.0, 90.0), Vec2::new(27.0, 60.0)));
        assert!(!sight_blocked(&m, Vec2::new(50.0, 100.0), Vec2::new(70.0, 100.0)));
    }

    /// The original whole-map Dijkstra, kept as the reference the local A* must match in route length.
    fn reference_path(map: &MapData, a: Vec2, b: Vec2) -> Option<Vec<Vec2>> {
        if map.is_blocked_scan(a) || map.is_blocked_scan(b) {
            return None;
        }
        if clear_segment(map, a, b) {
            return Some(vec![b]);
        }
        let (minx, maxx) = (a.x.min(b.x) - 20.0, a.x.max(b.x) + 20.0);
        let (miny, maxy) = (a.y.min(b.y) - 20.0, a.y.max(b.y) + 20.0);
        let mut nodes = vec![a, b];
        for poly in obstacles(map) {
            for c in inflated_corners(poly, 0.8) {
                if c.x >= minx && c.x <= maxx && c.y >= miny && c.y <= maxy && !map.is_blocked_scan(c) {
                    nodes.push(c);
                }
            }
        }
        let n = nodes.len();
        let mut best = vec![f32::INFINITY; n];
        let mut prev = vec![usize::MAX; n];
        let mut done = vec![false; n];
        best[0] = 0.0;
        loop {
            let mut u = usize::MAX;
            for i in 0..n {
                if !done[i] && best[i].is_finite() && (u == usize::MAX || best[i] < best[u]) {
                    u = i;
                }
            }
            if u == usize::MAX || u == 1 {
                break;
            }
            done[u] = true;
            for v in 0..n {
                if !done[v] && best[u] + dist(nodes[u], nodes[v]) < best[v] && clear_segment(map, nodes[u], nodes[v]) {
                    best[v] = best[u] + dist(nodes[u], nodes[v]);
                    prev[v] = u;
                }
            }
        }
        if !best[1].is_finite() {
            return None;
        }
        let mut path = vec![b];
        let mut cur = prev[1];
        while cur != 0 {
            path.push(nodes[cur]);
            cur = prev[cur];
        }
        path.reverse();
        Some(path)
    }

    fn length(a: Vec2, p: &[Vec2]) -> f32 {
        let mut cur = a;
        let mut total = 0.0;
        for w in p {
            total += dist(cur, *w);
            cur = *w;
        }
        total
    }

    #[test]
    fn local_search_finds_routes_as_short_as_the_whole_map_search() {
        let mut m = test_map();
        let plain = m.clone();
        m.build_index();
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |scale: f32| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 11) as f32 / (1u64 << 53) as f32 * scale
        };
        let mut routed = 0;
        for _ in 0..600 {
            let (a, b) = (Vec2::new(next(200.0), next(200.0)), Vec2::new(next(200.0), next(200.0)));
            let (got, want) = (find_path(&m, a, b), reference_path(&plain, a, b));
            assert_eq!(got.is_some(), want.is_some(), "reachability differs for {a:?} -> {b:?}");
            if let (Some(g), Some(w)) = (got, want) {
                assert!((length(a, &g) - length(a, &w)).abs() < 1e-2, "{a:?} -> {b:?}: {} vs {}", length(a, &g), length(a, &w));
                routed += g.len().min(2);
            }
        }
        assert!(routed > 200, "too few real routes tested: {routed}");
    }
}

