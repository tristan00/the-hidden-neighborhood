use crate::map::{AreaKind, MapData, Vec2};
pub use area::geom::{centroid, nearest_on_segment, point_in_polygon};
use area::geom::{bbox, seg_intersect};

pub fn dist(a: Vec2, b: Vec2) -> f32 {
    a.dist(b)
}

pub fn segments_intersect(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    seg_intersect(a, b, c, d).is_some_and(|(t, u)| t > 0.0 && t < 1.0 && u > 0.0 && u < 1.0)
}

pub fn segment_crosses_polygon(a: Vec2, b: Vec2, poly: &[Vec2]) -> bool {
    point_in_polygon(a, poly)
        || point_in_polygon(b, poly)
        || (0..poly.len()).any(|i| segments_intersect(a, b, poly[i], poly[(i + 1) % poly.len()]))
}

pub fn nearest_on_polyline(p: Vec2, pts: &[Vec2], closed: bool) -> Option<Vec2> {
    match pts.len() {
        0 => None,
        1 => Some(pts[0]),
        n => (0..if closed { n } else { n - 1 })
            .map(|i| nearest_on_segment(p, pts[i], pts[(i + 1) % n]))
            .min_by(|a, b| p.dist(*a).total_cmp(&p.dist(*b))),
    }
}

fn obstacles(map: &MapData) -> impl Iterator<Item = &[Vec2]> {
    map.buildings
        .iter()
        .map(|b| b.footprint.as_slice())
        .chain(map.areas.iter().filter(|a| a.kind == AreaKind::Water).map(|a| a.polygon.as_slice()))
}

fn inflated_corners(poly: &[Vec2], margin: f32) -> Vec<Vec2> {
    let c = centroid(poly);
    poly.iter().map(|&p| {
        let d = p - c;
        p + d * (margin / d.len().max(1e-3))
    }).collect()
}

struct Obstacle<'a> {
    poly: &'a [Vec2],
    min: Vec2,
    max: Vec2,
}

impl Obstacle<'_> {
    fn near_segment(&self, a: Vec2, b: Vec2) -> bool {
        a.x.max(b.x) >= self.min.x && a.x.min(b.x) <= self.max.x && a.y.max(b.y) >= self.min.y && a.y.min(b.y) <= self.max.y
    }
}

fn obstacles_in(map: &MapData, minx: f32, maxx: f32, miny: f32, maxy: f32) -> Vec<Obstacle<'_>> {
    obstacles(map)
        .filter_map(|poly| {
            let (min, max) = bbox(poly);
            (max.x >= minx && min.x <= maxx && max.y >= miny && min.y <= maxy).then_some(Obstacle { poly, min, max })
        })
        .collect()
}

fn blocked_local(map: &MapData, local: &[Obstacle], p: Vec2) -> bool {
    !map.in_bounds(p) || local.iter().any(|o| p.x >= o.min.x && p.x <= o.max.x && p.y >= o.min.y && p.y <= o.max.y && point_in_polygon(p, o.poly))
}

fn clear_between_free(local: &[Obstacle], a: Vec2, b: Vec2) -> bool {
    !local.iter().any(|o| o.near_segment(a, b) && (0..o.poly.len()).any(|i| segments_intersect(a, b, o.poly[i], o.poly[(i + 1) % o.poly.len()])))
}

pub fn find_path(map: &MapData, a: Vec2, b: Vec2) -> Option<Vec<Vec2>> {
    find_path_within(map, a, b, 20.0).or_else(|| grid_path(map, a, b, GRID_MARGIN_M))
}

const GRID_MARGIN_M: f32 = 150.0;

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
    let free_near = |p: Vec2| -> Option<(i32, i32)> {
        let c = cell_of(p);
        (-1..=1)
            .flat_map(|dy| (-1..=1).map(move |dx| (c.0 + dx, c.1 + dy)))
            .filter(|&n| n.0 >= x0 && n.0 <= x1 && n.1 >= y0 && n.1 <= y1 && !map.is_blocked(centre(n)) && clear_between_free(&local, p, centre(n)))
            .min_by(|&u, &v| p.dist(centre(u)).total_cmp(&p.dist(centre(v))))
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
        let u = (0..n).filter(|&i| !done[i] && best[i].is_finite()).min_by(|&i, &j| (best[i] + nodes[i].dist(b)).total_cmp(&(best[j] + nodes[j].dist(b))));
        let Some(u) = u.filter(|&u| u != 1) else { break };
        done[u] = true;
        for v in 0..n {
            if !done[v] {
                let d = best[u] + nodes[u].dist(nodes[v]);
                if d < best[v] && clear_between_free(&local, nodes[u], nodes[v]) {
                    (best[v], prev[v]) = (d, u);
                }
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

pub fn step_toward(map: &MapData, pos: Vec2, target: Vec2, step: f32) -> (Vec2, bool) {
    let d = pos.dist(target);
    if d <= 1e-4 {
        return (pos, false);
    }
    let full = pos.lerp(target, (step / d).min(1.0));
    for p in [full, Vec2::new(full.x, pos.y), Vec2::new(pos.x, full.y)] {
        if p != pos && !map.is_blocked(p) {
            return (p, true);
        }
    }
    (pos, false)
}
