//! Drives: the road network as a graph, a route from a home's road to the edge of the map (where the drive to work
//! leaves the map) and back, kept to the side of the road the region drives on, with speeds for straights, corners,
//! driveways and garages.

use std::collections::BTreeMap;

use sim::map::{MapData, Vec2};
use sim::town::RoutePoint;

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

pub struct RoadGraph {
    pub nodes: Vec<Vec2>,
    /// Neighbours with the distance.
    pub adj: Vec<Vec<(u32, f32)>>,
    /// Nodes at the edge of the map.
    pub exits: Vec<u32>,
    /// Drives on the left (Britain, Ireland, Australia, New Zealand).
    pub left: bool,
}

impl RoadGraph {
    pub fn build(map: &MapData) -> RoadGraph {
        let left = matches!(map.region.as_str(), "uk_ireland" | "au_east" | "au_south" | "nz");
        let mut key: BTreeMap<(i64, i64), u32> = BTreeMap::new();
        let mut nodes = Vec::new();
        let mut adj: Vec<Vec<(u32, f32)>> = Vec::new();
        let mut id = |p: Vec2, nodes: &mut Vec<Vec2>, adj: &mut Vec<Vec<(u32, f32)>>| -> u32 {
            let k = ((p.x * 2.0).round() as i64, (p.y * 2.0).round() as i64);
            *key.entry(k).or_insert_with(|| {
                nodes.push(p);
                adj.push(Vec::new());
                (nodes.len() - 1) as u32
            })
        };
        for r in &map.roads {
            for w in r.points.windows(2) {
                let (a, b) = (id(w[0], &mut nodes, &mut adj), id(w[1], &mut nodes, &mut adj));
                if a != b {
                    let d = dist(nodes[a as usize], nodes[b as usize]);
                    adj[a as usize].push((b, d));
                    adj[b as usize].push((a, d));
                }
            }
        }
        let exits = (0..nodes.len() as u32)
            .filter(|&i| {
                let p = nodes[i as usize];
                p.x < EDGE_M || p.y < EDGE_M || p.x > map.width - EDGE_M || p.y > map.height - EDGE_M
            })
            .collect();
        RoadGraph { nodes, adj, exits, left }
    }

    /// The nearest point on the network to `p`: (point, the two nodes of its segment).
    pub fn snap(&self, p: Vec2) -> Option<(Vec2, u32, u32)> {
        let mut best: Option<(f32, Vec2, u32, u32)> = None;
        for (a, ns) in self.adj.iter().enumerate() {
            for &(b, _) in ns {
                if (b as usize) < a {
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

    /// Shortest way from the point `from` (on the segment `a`-`b`) to the nearest exit: the centre-line points.
    pub fn to_exit(&self, from: Vec2, a: u32, b: u32) -> Option<Vec<Vec2>> {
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
            for &(j, w) in &self.adj[i as usize] {
                let nc = c + (w * 100.0) as u64;
                if nc < d[j as usize] {
                    d[j as usize] = nc;
                    prev[j as usize] = i;
                    heap.push(Reverse((nc, j)));
                }
            }
        }
        // The exit that is nearest by road, but not one right beside the start (that would be no drive at all).
        let exit = self.exits.iter().copied().filter(|&e| d[e as usize] != u64::MAX && dist(self.nodes[e as usize], from) > 40.0).min_by_key(|&e| (d[e as usize], e)).or_else(|| self.exits.iter().copied().filter(|&e| d[e as usize] != u64::MAX).min_by_key(|&e| (d[e as usize], e)))?;
        let mut pts = Vec::new();
        let mut i = exit;
        while i != u32::MAX {
            pts.push(self.nodes[i as usize]);
            i = prev[i as usize];
        }
        pts.reverse();
        let mut out = vec![from];
        out.extend(pts);
        Some(out)
    }

    /// Centre-line points to a route on the driving side, with speeds (slow at sharp corners).
    pub fn lane(&self, pts: &[Vec2]) -> Vec<RoutePoint> {
        let side = if self.left { 1.0 } else { -1.0 };
        let n = pts.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let din = if i > 0 { norm(Vec2::new(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y)) } else { norm(Vec2::new(pts[1.min(n - 1)].x - pts[0].x, pts[1.min(n - 1)].y - pts[0].y)) };
            let dout = if i + 1 < n { norm(Vec2::new(pts[i + 1].x - pts[i].x, pts[i + 1].y - pts[i].y)) } else { din };
            let d = norm(Vec2::new(din.x + dout.x, din.y + dout.y));
            // Left of the direction of travel is (-y, x).
            let off = Vec2::new(-d.y * side * LANE_M, d.x * side * LANE_M);
            let turn = (din.x * dout.x + din.y * dout.y).clamp(-1.0, 1.0).acos().to_degrees();
            out.push(RoutePoint { p: Vec2::new(pts[i].x + off.x, pts[i].y + off.y), v_max: if turn > 40.0 { CORNER_V } else { STREET_V } });
        }
        out
    }
}

/// A route reversed (the drive home along the drive out), with the lane on the other side of the road.
pub fn reversed(graph: &RoadGraph, centre: &[Vec2]) -> Vec<RoutePoint> {
    let mut r: Vec<Vec2> = centre.to_vec();
    r.reverse();
    graph.lane(&r)
}
