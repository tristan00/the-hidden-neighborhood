//! The road graph and walkways, made from the map's streets and never written back to them: nodes
//! where street ends meet, edges with lane centre lines on the side traffic keeps to (measured on
//! divided roads, else the country's side), speeds by class, dangling ends joined when nothing is
//! in the way (marked inferred), exits at the map's edge, edges a barrier closes; sidewalks beside
//! the carriageways and pedestrian ways on their centrelines. Routes to an exit and strolls.
//! Values: `defs/game/roads.toml`.

use crate::grid::raster::cells_on;
use crate::grid::VEHICLE_GATE;
use crate::rng::Rng;
use crate::{def, Ctx};
use anyhow::Result;
use map::game::{RoadEdge, Roads, Walkway};
use map::gx::{self, P};
use map::schema::{Map, Pt};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RoadsDef {
    pub snap: f64,
    pub join: f64,
    pub exit_margin: f64,
    pub exit_min: f64,
    pub speed: BTreeMap<String, f64>,
    pub corner_deg: f64,
    pub corner_speed: f64,
    pub sidewalk_min: f64,
    pub min_walkway: f64,
    pub walk_classes: Vec<String>,
    pub pair_gap: f64,
    pub pair_tol: f64,
    pub min_pairs: usize,
    pub left: Vec<String>,
}

fn p(q: Pt) -> P {
    P { x: q[0], y: q[1] }
}

/// a polyline moved sideways by `d` (left positive), its joins mitred
pub fn offset(line: &[Pt], d: f64) -> Vec<Pt> {
    let n = line.len();
    (0..n)
        .map(|i| {
            let a = if i > 0 { gx::norm(gx::sub(p(line[i]), p(line[i - 1]))) } else { gx::norm(gx::sub(p(line[1.min(n - 1)]), p(line[0]))) };
            let b = if i + 1 < n { gx::norm(gx::sub(p(line[i + 1]), p(line[i]))) } else { a };
            let m = gx::norm(gx::add(gx::perp(a), gx::perp(b)));
            let cos = gx::dot(m, gx::perp(b)).max(0.5);
            let q = gx::add(p(line[i]), gx::mul(m, d / cos));
            gx::round_pt(q)
        })
        .collect()
}

/// the side traffic keeps to: measured on divided roads, else the country's; and where from
fn side(map: &Map, d: &RoadsDef) -> Result<(String, String)> {
    let ones: Vec<(P, P)> = map
        .streets
        .iter()
        .filter(|s| s.oneway && s.line.len() >= 2)
        .map(|s| {
            let line: Vec<P> = s.line.iter().map(|q| p(*q)).collect();
            let l = gx::length(&line);
            let (m, _) = gx::along(&line, l * 0.5);
            (m, gx::norm(gx::sub(line[line.len() - 1], line[0])))
        })
        .collect();
    let (mut right, mut left) = (0, 0);
    for (i, (ma, da)) in ones.iter().enumerate() {
        for (mb, db) in ones.iter().skip(i + 1) {
            if gx::dot(*da, *db) > -d.pair_tol || gx::dist(*ma, *mb) > d.pair_gap {
                continue;
            }
            // under right-hand traffic the opposite carriageway lies on a driver's left
            if gx::cross(*da, gx::sub(*mb, *ma)) > 0.0 {
                right += 1;
            } else {
                left += 1;
            }
        }
    }
    if right + left >= d.min_pairs && right != left {
        let s = if right > left { "right" } else { "left" };
        return Ok((s.into(), format!("measured on {} divided-road pairs ({right} right, {left} left)", right + left)));
    }
    let c = sources::countries::at(map.meta.lat, map.meta.lon)?.unwrap_or_default();
    let s = if d.left.contains(&c) { "left" } else { "right" };
    Ok((s.into(), format!("the country's side ({c}): too few divided roads to measure")))
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: RoadsDef = def("roads")?;
    let map = c.map;
    let g = c.grid()?;
    let gd = crate::grid::gd()?;
    let (side, side_from) = side(map, &d)?;
    let keep_right = side == "right";
    let mut nodes: Vec<Pt> = vec![];
    let mut at: BTreeMap<(i64, i64), usize> = BTreeMap::new();
    let mut node = |q: Pt, nodes: &mut Vec<Pt>| {
        let key = ((q[0] / d.snap).round() as i64, (q[1] / d.snap).round() as i64);
        *at.entry(key).or_insert_with(|| {
            nodes.push(q);
            nodes.len() - 1
        })
    };
    let mut edges: Vec<RoadEdge> = vec![];
    for (si, s) in map.streets.iter().enumerate() {
        if !gd.drive_streets.contains(&s.class) || s.line.len() < 2 {
            continue;
        }
        let (a, b) = (node(s.line[0], &mut nodes), node(s.line[s.line.len() - 1], &mut nodes));
        let lanes = s.lanes.max(1) as usize;
        let (fw, bw) = if s.oneway { (lanes, 0) } else { (lanes.div_ceil(2), (lanes / 2).max(1)) };
        // lanes running with the line keep to its right under right-hand traffic
        let sgn = if keep_right { -1.0 } else { 1.0 };
        let (hf, hb) = if keep_right { (s.half[1], s.half[0]) } else { (s.half[0], s.half[1]) };
        let mut lines = vec![];
        for i in 0..fw {
            let off = if s.oneway { s.half[0] - (i as f64 + 0.5) / fw as f64 * (s.half[0] + s.half[1]) } else { sgn * (i as f64 + 0.5) / fw as f64 * hf };
            lines.push(offset(&s.line, off));
        }
        let rev: Vec<Pt> = s.line.iter().rev().copied().collect();
        for i in 0..bw {
            lines.push(offset(&rev, sgn * (i as f64 + 0.5) / bw as f64 * hb));
        }
        let mut blocked = false;
        cells_on(&g.f, &s.line, |k, _| blocked |= g.bar[k] != 0 && g.gate[k] != VEHICLE_GATE && !g.road[k]);
        edges.push(RoadEdge { a, b, street: Some(si), class: s.class.clone(), line: s.line.clone(), lanes: lines, forward: fw, speed: d.speed.get(&s.class).copied().unwrap_or(0.0), blocked, inferred: false });
    }
    let half = map.meta.half_size;
    let edge_of = |q: Pt| half - q[0].abs().max(q[1].abs());
    let mut degree = vec![0usize; nodes.len()];
    for e in &edges {
        degree[e.a] += 1;
        degree[e.b] += 1;
    }
    let exits: Vec<usize> = (0..nodes.len()).filter(|i| edge_of(nodes[*i]) <= d.exit_margin).collect();
    // dangling ends joined to the nearest other node when no building is in the way
    let mut joins = vec![];
    for i in 0..nodes.len() {
        if degree[i] != 1 || exits.contains(&i) {
            continue;
        }
        let best = (0..nodes.len()).filter(|j| *j != i).map(|j| (gx::dist(p(nodes[i]), p(nodes[j])), j)).filter(|(dd, _)| *dd <= d.join).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        if let Some((_, j)) = best {
            let mut clear = true;
            cells_on(&g.f, &[nodes[i], nodes[j]], |k, _| clear &= g.bld[k] == 0 && g.water[k] <= 0.0 && !g.rail[k]);
            if clear && !edges.iter().any(|e| (e.a == i && e.b == j) || (e.a == j && e.b == i)) {
                joins.push((i, j));
            }
        }
    }
    let njoin = joins.len();
    for (i, j) in joins {
        let line = vec![nodes[i], nodes[j]];
        edges.push(RoadEdge { a: i, b: j, street: None, class: "link".into(), lanes: vec![line.clone()], line, forward: 1, speed: d.corner_speed, blocked: false, inferred: true });
    }
    c.ledger.infer("game/roads: links joining dangling street ends", njoin);
    // walkways
    let mut walkways = vec![];
    for (si, s) in map.streets.iter().enumerate() {
        if s.line.len() < 2 {
            continue;
        }
        let len = gx::length(&s.line.iter().map(|q| p(*q)).collect::<Vec<_>>());
        if len < d.min_walkway {
            continue;
        }
        if d.walk_classes.contains(&s.class) {
            walkways.push(Walkway { kind: "pedestrian".into(), street: Some(si), line: s.line.clone(), width: s.half[0] + s.half[1] });
            continue;
        }
        for (side_i, sg) in [(0usize, 1.0), (1usize, -1.0)] {
            let w = s.sidewalk[side_i];
            if w <= 0.0 {
                continue;
            }
            let off = s.half[side_i] + s.verge[side_i] + (w * 0.5).max(d.sidewalk_min);
            walkways.push(Walkway { kind: "sidewalk".into(), street: Some(si), line: offset(&s.line, sg * off), width: w });
        }
    }
    c.layer.roads = Roads { side, side_from, corner_speed: d.corner_speed, corner_deg: d.corner_deg, nodes, edges, exits, walkways };
    Ok(())
}

/// the edges out of a node a car may take (not blocked; one-way edges only from their start)
fn out_edges(r: &Roads, n: usize) -> Vec<(usize, usize)> {
    r.edges
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.blocked)
        .filter_map(|(i, e)| {
            if e.a == n {
                Some((i, e.b))
            } else if e.b == n && e.lanes.len() > e.forward {
                Some((i, e.a))
            } else {
                None
            }
        })
        .collect()
}

/// the shortest drive from a node to an exit at least `min` metres away: the nodes on the way
pub fn to_exit(r: &Roads, from: usize, min: f64) -> Option<Vec<usize>> {
    let n = r.nodes.len();
    let mut dist = vec![f64::INFINITY; n];
    let mut prev = vec![usize::MAX; n];
    let mut done = vec![false; n];
    dist[from] = 0.0;
    loop {
        let u = (0..n).filter(|i| !done[*i] && dist[*i].is_finite()).min_by(|a, b| dist[*a].total_cmp(&dist[*b]).then(a.cmp(b)))?;
        done[u] = true;
        let far = gx::dist(p(r.nodes[u]), p(r.nodes[from])) >= min;
        if r.exits.contains(&u) && far {
            let mut path = vec![u];
            let mut c = u;
            while c != from {
                c = prev[c];
                path.push(c);
            }
            path.reverse();
            return Some(path);
        }
        for (ei, v) in out_edges(r, u) {
            let len = gx::length(&r.edges[ei].line.iter().map(|q| p(*q)).collect::<Vec<_>>());
            if dist[u] + len < dist[v] {
                dist[v] = dist[u] + len;
                prev[v] = u;
            }
        }
    }
}

/// a stroll of `steps` edges from a node, going as straight on as the roads allow at each node
/// (ties broken by the seed)
pub fn stroll(r: &Roads, from: usize, steps: usize, rng: &mut Rng) -> Vec<usize> {
    let mut path = vec![from];
    let mut heading: Option<P> = None;
    let mut cur = from;
    for _ in 0..steps {
        let mut opts = out_edges(r, cur);
        if opts.is_empty() {
            break;
        }
        rng.shuffle(&mut opts);
        let turn = |v: usize| {
            let dv = gx::norm(gx::sub(p(r.nodes[v]), p(r.nodes[cur])));
            heading.map(|h| -gx::dot(h, dv)).unwrap_or(0.0)
        };
        let (_, next) = opts.into_iter().min_by(|a, b| turn(a.1).total_cmp(&turn(b.1))).unwrap_or((0, cur));
        heading = Some(gx::norm(gx::sub(p(r.nodes[next]), p(r.nodes[cur]))));
        path.push(next);
        cur = next;
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exit_route_and_straight_stroll() {
        map::defs::init(&map::defs::test_root());
        let e = |a: usize, b: usize, nodes: &[Pt]| RoadEdge { a, b, line: vec![nodes[a], nodes[b]], lanes: vec![vec![], vec![]], forward: 1, ..Default::default() };
        let nodes = vec![[0.0, 0.0], [50.0, 0.0], [100.0, 0.0], [50.0, 30.0]];
        let edges = vec![e(0, 1, &nodes), e(1, 2, &nodes), e(1, 3, &nodes)];
        let r = Roads { nodes: nodes.clone(), edges, exits: vec![2, 3], ..Default::default() };
        assert_eq!(to_exit(&r, 0, 40.0), Some(vec![0, 1, 3]));
        let mut rng = Rng::new(1, "t");
        assert_eq!(stroll(&r, 0, 2, &mut rng), vec![0, 1, 2], "straight on at the junction");
    }
}
