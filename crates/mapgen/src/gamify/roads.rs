//! Drives and walks along the streets: the road and alley network as a graph (a way that ends within 4 m of
//! another way's side joins it there), a route from a home's road to the edge of the map (where the drive to work
//! leaves the map) and back, kept to the side of the road the region drives on, with speeds for straights, corners,
//! driveways and garages; a driveway's centre line; and walks on the sidewalk (to the edge of the map, or a stroll
//! out and back with the dog).

use std::collections::BTreeMap;

use sim::map::{MapData, Vec2};
use sim::humans::RoutePoint;

use super::homes::{dist, nearest_on_segment, norm};

/// Speeds, m/s: a residential street, a corner, a driveway, in and out of a garage.
pub const STREET_V: f32 = 8.5;
pub const CORNER_V: f32 = 3.5;
pub const DRIVEWAY_V: f32 = 2.2;
pub const GARAGE_V: f32 = 1.2;
/// How far from the road's centre line a car drives, metres.
const LANE_M: f32 = 1.6;
/// A node this close to the map's edge is a way off the map.
const EDGE_M: f32 = 4.0;
/// A way's free end this close to another way's side joins it.
const JOIN_M: f32 = 4.0;

pub struct RoadGraph {
    pub nodes: Vec<Vec2>,
    /// Neighbours with the distance, the way's sidewalk offset from its centre line (a road's kerb plus verge plus
    /// half its sidewalk; an alley's edge) and its lane offset (half a lane: 1.6 m, less on a narrow way).
    pub adj: Vec<Vec<(u32, f32, f32, f32)>>,
    /// Edges that are alleys (by node pair, smaller first).
    pub alley_edges: Vec<(u32, u32)>,
    /// Nodes at the edge of the map.
    pub exits: Vec<u32>,
    /// Drives on the left (Britain, Ireland, Australia, New Zealand).
    pub left: bool,
}

impl RoadGraph {
    /// Take out every edge `bad` says a car cannot use (a fence across the way, a link over a building).
    pub fn close_edges(&mut self, bad: impl Fn(Vec2, Vec2) -> bool) -> usize {
        let mut n = 0;
        for a in 0..self.adj.len() {
            let pa = self.nodes[a];
            let nodes = &self.nodes;
            let before = self.adj[a].len();
            self.adj[a].retain(|e| !bad(pa, nodes[e.0 as usize]));
            n += before - self.adj[a].len();
        }
        n / 2
    }
}

impl RoadGraph {
    pub fn build(map: &MapData) -> RoadGraph {
        let left = matches!(map.region.as_str(), "uk_ireland" | "au_east" | "au_south" | "nz");
        let mut key: BTreeMap<(i64, i64), u32> = BTreeMap::new();
        let mut nodes: Vec<Vec2> = Vec::new();
        let mut id = |p: Vec2, nodes: &mut Vec<Vec2>| -> u32 {
            let k = ((p.x * 2.0).round() as i64, (p.y * 2.0).round() as i64);
            *key.entry(k).or_insert_with(|| {
                nodes.push(p);
                (nodes.len() - 1) as u32
            })
        };
        // (a, b, sidewalk offset, lane offset, alley)
        let mut edges: Vec<(u32, u32, f32, f32, bool)> = Vec::new();
        for (ways, alley) in [(&map.roads, false), (&map.alleys, true)] {
            for r in ways.iter() {
                let off = if alley { r.width * 0.5 + 0.4 } else { r.width * 0.5 + r.verge_m + (r.walk_m * 0.5).max(0.6) };
                // One lane each way on a street; down the middle of an alley or a lane under 4.4 m.
                let lane = if alley || r.width < 4.4 { 0.0 } else { LANE_M.min(r.width * 0.25) };
                for w in r.points.windows(2) {
                    let (a, b) = (id(w[0], &mut nodes), id(w[1], &mut nodes));
                    if a != b {
                        edges.push((a, b, off, lane, alley));
                    }
                }
            }
        }
        // A way that ends at another's side (an alley meeting a street, a T-junction drawn short) joins it there.
        let mut degree = vec![0u32; nodes.len()];
        for e in &edges {
            degree[e.0 as usize] += 1;
            degree[e.1 as usize] += 1;
        }
        for n in 0..nodes.len() {
            if degree[n] != 1 {
                continue;
            }
            let p = nodes[n];
            let mut best: Option<(f32, usize, Vec2)> = None;
            for (ei, e) in edges.iter().enumerate() {
                if e.0 as usize == n || e.1 as usize == n {
                    continue;
                }
                let q = nearest_on_segment(p, nodes[e.0 as usize], nodes[e.1 as usize]);
                let d = dist(p, q);
                if d <= JOIN_M && d > 0.05 && best.is_none_or(|b| d < b.0) {
                    best = Some((d, ei, q));
                }
            }
            if let Some((_, ei, q)) = best {
                let (a, b, off, lane, alley) = edges[ei];
                let m = if dist(q, nodes[a as usize]) < 0.3 {
                    a
                } else if dist(q, nodes[b as usize]) < 0.3 {
                    b
                } else {
                    nodes.push(q);
                    degree.push(0);
                    let m = (nodes.len() - 1) as u32;
                    edges[ei] = (a, m, off, lane, alley);
                    edges.push((m, b, off, lane, alley));
                    m
                };
                let (_, _, off_n, lane_n, alley_n) = *edges.iter().find(|e| e.0 as usize == n || e.1 as usize == n).unwrap_or(&(0, 0, 2.0, 0.0, false));
                edges.push((n as u32, m, off_n, lane_n, alley_n));
            }
        }
        let mut adj: Vec<Vec<(u32, f32, f32, f32)>> = vec![Vec::new(); nodes.len()];
        let mut alley_edges = Vec::new();
        for &(a, b, off, lane, alley) in &edges {
            let d = dist(nodes[a as usize], nodes[b as usize]);
            adj[a as usize].push((b, d, off, lane));
            adj[b as usize].push((a, d, off, lane));
            if alley {
                alley_edges.push((a.min(b), a.max(b)));
            }
        }
        alley_edges.sort_unstable();
        let exits = (0..nodes.len() as u32)
            .filter(|&i| {
                let p = nodes[i as usize];
                p.x < EDGE_M || p.y < EDGE_M || p.x > map.width - EDGE_M || p.y > map.height - EDGE_M
            })
            .collect();
        RoadGraph { nodes, adj, alley_edges, exits, left }
    }

    fn is_alley(&self, a: u32, b: u32) -> bool {
        self.alley_edges.binary_search(&(a.min(b), a.max(b))).is_ok()
    }

    /// The nearest point on the network (roads and alleys) to `p`: (point, the two nodes of its segment).
    pub fn snap(&self, p: Vec2) -> Option<(Vec2, u32, u32)> {
        self.snap_where(p, |_, _| true)
    }

    /// The nearest point on a road (not an alley) to `p`.
    pub fn snap_road(&self, p: Vec2) -> Option<(Vec2, u32, u32)> {
        self.snap_where(p, |a, b| !self.is_alley(a, b))
    }

    fn snap_where(&self, p: Vec2, keep: impl Fn(u32, u32) -> bool) -> Option<(Vec2, u32, u32)> {
        let mut best: Option<(f32, Vec2, u32, u32)> = None;
        for (a, ns) in self.adj.iter().enumerate() {
            for &(b, ..) in ns {
                if (b as usize) < a || !keep(a as u32, b) {
                    continue;
                }
                let q = nearest_on_segment(p, self.nodes[a], self.nodes[b as usize]);
                let d = dist(p, q);
                if best.map_or(true, |x| d < x.0) {
                    best = Some((d, q, a as u32, b));
                }
            }
        }
        best.map(|b| (b.1, b.2, b.3))
    }

    /// The sidewalk offset of the edge a-b.
    fn offset(&self, a: u32, b: u32) -> f32 {
        self.adj[a as usize].iter().find(|e| e.0 == b).map_or(2.0, |e| e.2)
    }

    /// Shortest way from the point `from` (on the segment `a`-`b`) to the nearest exit: the centre-line points and,
    /// for each point, the sidewalk offset of the way leading into it.
    pub fn to_exit_with(&self, from: Vec2, a: u32, b: u32) -> Option<(Vec<Vec2>, Vec<f32>)> {
        let ids = self.exit_nodes(from, a, b)?;
        let first_off = self.offset(a, b);
        let mut pts = vec![from];
        let mut offs = vec![first_off];
        for (k, &i) in ids.iter().enumerate() {
            pts.push(self.nodes[i as usize]);
            offs.push(if k == 0 { first_off } else { self.offset(ids[k - 1], i) });
        }
        Some((pts, offs))
    }

    /// The nodes of the shortest way from `from` (on `a`-`b`) to the nearest exit.
    fn exit_nodes(&self, from: Vec2, a: u32, b: u32) -> Option<Vec<u32>> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let n = self.nodes.len();
        let mut d = vec![u64::MAX; n];
        let mut prev = vec![u32::MAX; n];
        let mut heap = BinaryHeap::new();
        for s in [a, b] {
            let c = (dist(from, self.nodes[s as usize]) * 100.0) as u64;
            if c < d[s as usize] {
                d[s as usize] = c;
                heap.push(Reverse((c, s)));
            }
        }
        while let Some(Reverse((c, i))) = heap.pop() {
            if c > d[i as usize] {
                continue;
            }
            for &(j, w, ..) in &self.adj[i as usize] {
                let nc = c + (w * 100.0) as u64;
                if nc < d[j as usize] {
                    d[j as usize] = nc;
                    prev[j as usize] = i;
                    heap.push(Reverse((nc, j)));
                }
            }
        }
        // The exit that is nearest by road, but not one right beside the start (that would be no drive at all).
        let exit = self
            .exits
            .iter()
            .copied()
            .filter(|&e| d[e as usize] != u64::MAX && dist(self.nodes[e as usize], from) > 40.0)
            .min_by_key(|&e| (d[e as usize], e))
            .or_else(|| self.exits.iter().copied().filter(|&e| d[e as usize] != u64::MAX).min_by_key(|&e| (d[e as usize], e)))?;
        let mut ids = Vec::new();
        let mut i = exit;
        while i != u32::MAX {
            ids.push(i);
            i = prev[i as usize];
        }
        ids.reverse();
        Some(ids)
    }

    /// As [`RoadGraph::to_exit_with`], for driving: the centre-line points and each segment's lane offset.
    pub fn to_exit(&self, from: Vec2, a: u32, b: u32) -> Option<Centre> {
        let ids = self.exit_nodes(from, a, b)?;
        let lane = |x: u32, y: u32| self.adj[x as usize].iter().find(|e| e.0 == y).map_or(LANE_M, |e| e.3);
        let mut pts = vec![from];
        // The first segment runs along a-b; then node to node.
        let mut lanes = Vec::with_capacity(ids.len());
        for (k, &i) in ids.iter().enumerate() {
            pts.push(self.nodes[i as usize]);
            lanes.push(if k == 0 { lane(a, b) } else { lane(ids[k - 1], i) });
        }
        Some(Centre { pts, lanes })
    }

    /// A stroll of about `len` metres along the network from `from` (on `a`-`b`), keeping as straight on as the ways
    /// allow and never back the way it came: the centre-line points and their sidewalk offsets.
    pub fn stroll(&self, from: Vec2, a: u32, b: u32, len: f32) -> (Vec<Vec2>, Vec<f32>) {
        let mut pts = vec![from];
        let mut offs = vec![self.offset(a, b)];
        let (mut prev, mut at) = if dist(from, self.nodes[b as usize]) >= dist(from, self.nodes[a as usize]) { (a, b) } else { (b, a) };
        let mut walked = dist(from, self.nodes[at as usize]);
        pts.push(self.nodes[at as usize]);
        offs.push(self.offset(prev, at));
        let mut seen = vec![prev, at];
        while walked < len {
            let dir = norm(Vec2::new(self.nodes[at as usize].x - self.nodes[prev as usize].x, self.nodes[at as usize].y - self.nodes[prev as usize].y));
            let next = self.adj[at as usize]
                .iter()
                .filter(|e| e.0 != prev && !seen.contains(&e.0))
                .max_by(|x, y| {
                    let dx = norm(Vec2::new(self.nodes[x.0 as usize].x - self.nodes[at as usize].x, self.nodes[x.0 as usize].y - self.nodes[at as usize].y));
                    let dy = norm(Vec2::new(self.nodes[y.0 as usize].x - self.nodes[at as usize].x, self.nodes[y.0 as usize].y - self.nodes[at as usize].y));
                    (dx.x * dir.x + dx.y * dir.y).total_cmp(&(dy.x * dir.x + dy.y * dir.y)).then(y.0.cmp(&x.0))
                })
                .copied();
            let Some((n, w, off, _)) = next else { break };
            walked += w;
            prev = at;
            at = n;
            seen.push(n);
            pts.push(self.nodes[n as usize]);
            offs.push(off);
        }
        (pts, offs)
    }

    /// A route's centre line to a route on the driving side (down the middle of an alley or a narrow lane), with
    /// speeds (slow at sharp corners).
    pub fn lane(&self, c: &Centre) -> Vec<RoutePoint> {
        let side = if self.left { 1.0 } else { -1.0 };
        let n = c.pts.len();
        let seg = |k: usize| c.lanes.get(k).copied().unwrap_or(LANE_M);
        let at = |i: usize| if i == 0 { seg(0) } else if i + 1 >= n { seg(n.saturating_sub(2)) } else { 0.5 * (seg(i - 1) + seg(i)) };
        offset_line(&c.pts, |i| side * at(i)).into_iter().zip(corner_speeds(&c.pts)).map(|(p, v)| RoutePoint { p, v_max: v }).collect()
    }
}

/// A drive's centre line through the network and each segment's lane offset.
#[derive(Clone, Debug)]
pub struct Centre {
    pub pts: Vec<Vec2>,
    pub lanes: Vec<f32>,
}

fn corner_speeds(pts: &[Vec2]) -> Vec<f32> {
    let n = pts.len();
    (0..n)
        .map(|i| {
            if i == 0 || i + 1 >= n {
                return STREET_V;
            }
            let din = norm(Vec2::new(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y));
            let dout = norm(Vec2::new(pts[i + 1].x - pts[i].x, pts[i + 1].y - pts[i].y));
            let turn = (din.x * dout.x + din.y * dout.y).clamp(-1.0, 1.0).acos().to_degrees();
            if turn > 40.0 { CORNER_V } else { STREET_V }
        })
        .collect()
}

/// A polyline moved sideways: `off(i)` metres to the left of the direction of travel at point `i` (negative: right).
pub fn offset_line(pts: &[Vec2], off: impl Fn(usize) -> f32) -> Vec<Vec2> {
    let n = pts.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let din = if i > 0 { norm(Vec2::new(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y)) } else { norm(Vec2::new(pts[1.min(n - 1)].x - pts[0].x, pts[1.min(n - 1)].y - pts[0].y)) };
        let dout = if i + 1 < n { norm(Vec2::new(pts[i + 1].x - pts[i].x, pts[i + 1].y - pts[i].y)) } else { din };
        let d = norm(Vec2::new(din.x + dout.x, din.y + dout.y));
        // Left of the direction of travel is (-y, x); at a corner the offset grows so the sides stay parallel.
        let cos = (d.x * din.x + d.y * din.y).max(0.5);
        let k = off(i) / cos;
        out.push(Vec2::new(pts[i].x - d.y * k, pts[i].y + d.x * k));
    }
    out
}

/// A walk on the sidewalk along centre-line points with their offsets, on the side of the first segment `toward`
/// lies (the home's side), from `start` (the kerb) on.
pub fn sidewalk(pts: &[Vec2], offs: &[f32], toward: Vec2, start: Vec2) -> Vec<Vec2> {
    if pts.len() < 2 {
        return vec![start];
    }
    let d = norm(Vec2::new(pts[1].x - pts[0].x, pts[1].y - pts[0].y));
    let left = (toward.x - pts[0].x) * -d.y + (toward.y - pts[0].y) * d.x >= 0.0;
    let s = if left { 1.0 } else { -1.0 };
    let mut out = vec![start];
    out.extend(offset_line(pts, |i| s * offs.get(i).copied().unwrap_or(2.0)).into_iter().skip(1));
    out
}

/// A route reversed (the drive home along the drive out), with the lane on the other side of the road.
pub fn reversed(graph: &RoadGraph, centre: &Centre) -> Vec<RoutePoint> {
    let mut pts = centre.pts.clone();
    pts.reverse();
    let mut lanes = centre.lanes.clone();
    lanes.reverse();
    graph.lane(&Centre { pts, lanes })
}

/// A driveway's centre line, from its end nearer `inner` (a garage door, the house) to the far end: the middle of
/// the outline across its long axis.
pub fn drive_line(outline: &[Vec2], inner: Vec2) -> (Vec2, Vec2) {
    let n = outline.len();
    let ax = (0..n)
        .map(|i| (outline[i], outline[(i + 1) % n]))
        .max_by(|a, b| dist(a.0, a.1).total_cmp(&dist(b.0, b.1)))
        .map_or(Vec2::new(1.0, 0.0), |(a, b)| norm(Vec2::new(b.x - a.x, b.y - a.y)));
    let side = Vec2::new(-ax.y, ax.x);
    let o = outline[0];
    let (mut s0, mut s1, mut t0, mut t1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for p in outline {
        let (s, t) = ((p.x - o.x) * ax.x + (p.y - o.y) * ax.y, (p.x - o.x) * side.x + (p.y - o.y) * side.y);
        s0 = s0.min(s);
        s1 = s1.max(s);
        t0 = t0.min(t);
        t1 = t1.max(t);
    }
    let tm = (t0 + t1) * 0.5;
    let at = |s: f32| Vec2::new(o.x + ax.x * s + side.x * tm, o.y + ax.y * s + side.y * tm);
    // Half a car in from each end.
    let inset = ((s1 - s0) * 0.5).min(1.2);
    let (e0, e1) = (at(s0 + inset), at(s1 - inset));
    if dist(e0, inner) <= dist(e1, inner) {
        (e0, e1)
    } else {
        (e1, e0)
    }
}
