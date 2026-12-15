//! Network: what joins things underground and overhead where no source shows it. Overhead: wires
//! between consecutive poles along a street where nothing could have seen wires, and service drops
//! from a wired pole to the buildings it can reach (no longer than the place's observed spans).
//! Drains: inlets at the kerb's low points, manholes at junctions and at the cited spacing along
//! streets, pipes along the streets joined into trees, each draining to its part's lowest node. Each
//! network goes to `map.networks`; the props and wires it adds are marked `filled_by = "network"`.
//! Values in `defs/fill/network.toml`.

use crate::anchor::{self, Args};
use crate::check::{Check, Fault};
use crate::common::{self, line, median, Cited, Near, Quota};
use crate::Ctx;
use anyhow::Result;
use map::defs;
use map::gx::{self, P};
use map::layers::{Link, Network, Node};
use map::schema::{Prop, Wire};
use serde::Deserialize;
use std::collections::{BTreeMap, BinaryHeap};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    pole_kinds: Vec<String>,
    wire_kind: String,
    drop_kind: String,
    /// wires are filled only where the observing stage logged these gaps
    wires_only_if_gap: Vec<String>,
    /// a pole this close (m) to a wire's end carries it
    pole_reach: f64,
    /// fewer observed spans than this and the span is not measured (no wires, no drops are filled)
    min_spans: usize,
    /// building classes that take a service drop
    drop_classes: Vec<String>,
    inlet_kind: String,
    manhole_kind: String,
    /// an observed inlet or manhole this close (m) to a site stands for it
    drain_reach: f64,
    /// kerb low points are looked for along kerbs sampled this far apart (m)
    kerb_sample: f64,
    /// street classes whose kerbs drain to inlets
    drain_classes: Vec<String>,
    /// fewer low points with observed inlets than this and the share is not measured
    min_inlets: usize,
    /// share of kerb low points with an inlet when not measured
    sag_share: Vec<Cited>,
    /// manhole spacing (m) along a street when not measured
    manhole_spacing: Vec<Cited>,
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: Def = defs::load("fill/network")?;
    overhead(c, &d);
    drains(c, &d)?;
    Ok(())
}

fn prop(kind: &str, q: P, yaw: f64, h: f64) -> Prop {
    Prop { kind: kind.into(), p: common::pt(q), yaw, height: h, text: String::new(), source: "fill".into(), inferred: false, attrs: Default::default(), filled_by: "network".into() }
}

fn overhead(c: &mut Ctx, d: &Def) {
    let poles: Vec<(P, f64)> = c.map.props.iter().filter(|o| d.pole_kinds.contains(&o.kind)).map(|o| (common::p(o.p), o.height)).collect();
    let spans: Vec<f64> = c.map.wires.iter().filter(|w| w.filled_by.is_empty()).map(|w| gx::length(&line(&w.line))).collect();
    let n = spans.len();
    let Some(span) = common::measured_or(c, "fill/network wires/span", spans.iter().copied().fold(None, |a: Option<f64>, x| Some(a.map_or(x, |a| a.max(x)))), n, d.min_spans, &[]) else {
        c.ledger.gap("fill/network wires and drops", format!("{n} observed spans (fewer than {}): no span length to join poles by", d.min_spans));
        return;
    };
    let drop_max = median(spans).unwrap_or(span);
    let m = &*c.map;
    let check = Check::new(m);
    let mut net = Network { kind: "power".into(), filled_by: "network".into(), ..Default::default() };
    for (q, h) in &poles {
        net.nodes.push(Node { kind: "pole".into(), p: common::pt(*q), z: *h });
    }
    let mut new_wires = vec![];
    // wires: consecutive poles along the same street and side
    if d.wires_only_if_gap.iter().all(|g| c.ledger.gaps.contains_key(g)) {
        let mut by: BTreeMap<(usize, usize), Vec<(f64, usize)>> = BTreeMap::new();
        for (i, (q, _)) in poles.iter().enumerate() {
            if let Some((si, _, _, side)) = common::nearest_street(m, *q) {
                let (_, along, _) = gx::line_closest(*q, &line(&m.streets[si].line));
                by.entry((si, side)).or_default().push((along, i));
            }
        }
        for v in by.values_mut() {
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            for w in v.windows(2) {
                let (a, b) = (poles[w[0].1], poles[w[1].1]);
                if gx::dist(a.0, b.0) <= span && check.line_fault(&[a.0, b.0], 0.0, d.pole_reach).is_none_or(|f| f != Fault::Building) {
                    new_wires.push(Wire { kind: d.wire_kind.clone(), line: vec![common::pt(a.0), common::pt(b.0)], height: a.1.min(b.1), source: "fill".into(), filled_by: "network".into() });
                    net.links.push(Link { a: w[0].1, b: w[1].1, size: 0.0 });
                }
            }
        }
    } else {
        c.ledger.observe("fill/network: wires not filled, the lidar looked for them", 1);
    }
    // service drops: from a wired pole to each building of the listed classes whose nearest wired pole it is
    let mut wired = Near::new(d.pole_reach);
    let ends: Vec<P> = m.wires.iter().chain(new_wires.iter()).filter(|w| w.kind != d.drop_kind).flat_map(|w| [w.line.first(), w.line.last()]).flatten().map(|q| common::p(*q)).collect();
    let mut wired_idx = vec![];
    for (i, (q, _)) in poles.iter().enumerate() {
        if ends.iter().any(|e| gx::dist(*e, *q) <= d.pole_reach) {
            wired.add(*q);
            wired_idx.push(i);
        }
    }
    let mut drops = 0;
    for b in m.buildings.iter().filter(|b| d.drop_classes.contains(&b.class)) {
        let r = common::outer(b);
        if r.len() < 4 {
            continue;
        }
        let c0 = common::centroid(&r);
        let Some((k, wall)) = wired.within(c0, drop_max + gx::dist(c0, r[0])).into_iter().map(|k| (k, gx::line_closest(wired.pts[k], &r).0)).filter(|(k, w)| gx::dist(wired.pts[*k], *w) <= drop_max).min_by(|a, b| gx::dist(wired.pts[a.0], a.1).total_cmp(&gx::dist(wired.pts[b.0], b.1))) else { continue };
        let pole = wired.pts[k];
        let towards = gx::norm(gx::sub(wall, pole));
        let short = gx::sub(wall, gx::mul(towards, crate::check::def().margin));
        if check.line_fault(&[pole, short], 0.0, d.pole_reach).is_some_and(|f| f == Fault::Building) {
            continue;
        }
        new_wires.push(Wire { kind: d.drop_kind.clone(), line: vec![common::pt(pole), common::pt(wall)], height: poles[wired_idx[k]].1.min(b.eave), source: "fill".into(), filled_by: "network".into() });
        net.nodes.push(Node { kind: "service".into(), p: common::pt(wall), z: b.eave });
        net.links.push(Link { a: wired_idx[k], b: net.nodes.len() - 1, size: 0.0 });
        drops += 1;
    }
    c.ledger.infer("fill/network: wires between consecutive poles", new_wires.len() - drops);
    c.ledger.infer("fill/network: service drops from a wired pole", drops);
    c.map.wires.extend(new_wires);
    if !net.links.is_empty() {
        c.map.networks.push(net);
    }
}

/// the map's rate the drainage model predicts (tools/infer.py names a site rate by its model)
const DRAINAGE_RATE: &str = "drainage";

fn drains(c: &mut Ctx, d: &Def) -> Result<()> {
    let opt = toml::Table::new();
    let half = c.map.meta.half_size;
    let in_map = |q: P| half <= 0.0 || (q.x.abs() <= half && q.y.abs() <= half);
    let lows = anchor::sites(c.map, &Args { name: "kerb_low", step: d.kerb_sample, offset: 0.0, opt: &opt, when: None, need_tags: true })?;
    let lows: Vec<_> = lows.list.into_iter().filter(|s| in_map(s.p) && s.tags.get("class").is_some_and(|k| d.drain_classes.contains(k))).collect();
    if lows.is_empty() {
        c.ledger.gap("fill/network drains", "no terrain, or no kerb low points on draining streets");
        return Ok(());
    }
    let observed = |kind: &str| -> Near {
        let mut n = Near::new(d.drain_reach);
        for o in c.map.props.iter().filter(|o| o.kind == kind) {
            n.add(common::p(o.p));
        }
        n
    };
    let inlets_seen = observed(&d.inlet_kind);
    let manholes_seen = observed(&d.manhole_kind);
    let with = lows.iter().filter(|s| !inlets_seen.within(s.p, d.drain_reach).is_empty()).count();
    // the drainage model's inlets per km of draining street (defs/models/drainage.toml, on the map's
    // meta) as the last default: the same count of inlets spread over the low points
    let mut defaults = d.sag_share.clone();
    if let Some((per_km, by)) = c.map.meta.rates.get(DRAINAGE_RATE) {
        let km: f64 = c.map.streets.iter().filter(|s| d.drain_classes.contains(&s.class)).map(|s| gx::length(&common::line(&s.line))).sum::<f64>() / map::units::decimal_scale(3);
        defaults.push(Cited { value: toml::Value::Float((per_km * km / lows.len() as f64).min(1.0)), source: format!("{by}: {per_km:.1} inlets per km of draining street"), coverage: vec![] });
    }
    // a source that maps inlets completely answered here (map meta known): the low points without
    // one have none (SRC121)
    let share = if let Some(by) = c.map.meta.known.get(&d.inlet_kind) {
        c.ledger.observe(&format!("fill/network inlets: none added, {} map them completely here", by.join(", ")), 1);
        None
    } else {
        common::measured_or(c, "fill/network inlets/share_of_low_points", Some(with as f64 / lows.len() as f64), with, d.min_inlets, &defaults)
    };
    let mut nodes: Vec<(P, &'static str, Option<usize>)> = vec![];
    let mut added = vec![];
    if let Some(share) = share {
        let mut q = Quota::default();
        for s in &lows {
            if inlets_seen.within(s.p, d.drain_reach).is_empty() && q.yes(share) {
                added.push(prop(&d.inlet_kind, s.p, common::yaw(gx::perp(s.dir)), 0.0));
                nodes.push((s.p, "inlet", Some(s.group)));
            }
        }
    }
    for q in &inlets_seen.pts {
        nodes.push((*q, "inlet", common::nearest_street(c.map, *q).map(|x| x.0)));
    }
    // manholes at junctions and along streets (inside the map square)
    let junctions: Vec<_> = crate::anchor::street::junctions(c.map).into_iter().filter(|(v, _)| in_map(*v)).collect();
    for (v, _) in &junctions {
        if manholes_seen.within(*v, d.drain_reach).is_empty() {
            added.push(prop(&d.manhole_kind, *v, 0.0, 0.0));
        }
        nodes.push((*v, "manhole", None));
    }
    let spacing = common::cited(c, &d.manhole_spacing).and_then(|x| common::num(&x.value));
    if let Some(sp) = spacing {
        for (si, s) in c.map.streets.iter().enumerate().filter(|(_, s)| d.drain_classes.contains(&s.class)) {
            let l = line(&s.line);
            let len = gx::length(&l);
            let n = (len / sp).floor() as usize;
            for k in 1..=n {
                let (q, _) = gx::along(&l, len * k as f64 / (n + 1) as f64);
                if in_map(q) && junctions.iter().all(|(v, _)| gx::dist(*v, q) > sp * 0.5) && manholes_seen.within(q, d.drain_reach).is_empty() {
                    added.push(prop(&d.manhole_kind, q, 0.0, 0.0));
                    nodes.push((q, "manhole", Some(si)));
                }
            }
        }
    }
    for q in &manholes_seen.pts {
        nodes.push((*q, "manhole", common::nearest_street(c.map, *q).map(|x| x.0)));
    }
    c.ledger.infer("fill/network: storm inlets at kerb low points", added.iter().filter(|p| p.kind == d.inlet_kind).count());
    c.ledger.infer("fill/network: manholes at junctions and along streets", added.iter().filter(|p| p.kind == d.manhole_kind).count());
    c.map.props.extend(added);
    // pipes: consecutive nodes along each street (junction manholes join every arm), then the
    // shortest-path tree to the lowest node, which is the outfall
    let mut on: BTreeMap<usize, Vec<(f64, usize)>> = BTreeMap::new();
    for (i, (q, _, st)) in nodes.iter().enumerate() {
        let streets: Vec<usize> = match st {
            Some(s) => vec![*s],
            None => junctions.iter().find(|(v, _)| gx::dist(*v, *q) < gx::gd().eps_len).map(|(_, arms)| arms.iter().map(|a| a.0).collect()).unwrap_or_default(),
        };
        for s in streets {
            let (_, along, _) = gx::line_closest(*q, &line(&c.map.streets[s].line));
            on.entry(s).or_default().push((along, i));
        }
    }
    let mut adj: Vec<Vec<(usize, f64)>> = vec![vec![]; nodes.len()];
    for v in on.values_mut() {
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        for w in v.windows(2) {
            let (a, b) = (w[0].1, w[1].1);
            let l = gx::dist(nodes[a].0, nodes[b].0);
            adj[a].push((b, l));
            adj[b].push((a, l));
        }
    }
    // an isolated inlet on a street with no other drain node connects to the nearest drain node
    if nodes.len() >= 2 {
        for i in 0..nodes.len() {
            if nodes[i].1 == "inlet" && adj[i].is_empty() {
                if let Some((j, l)) = (0..nodes.len()).filter(|&j| j != i).map(|j| (j, gx::dist(nodes[i].0, nodes[j].0))).min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0))) {
                    adj[i].push((j, l));
                    adj[j].push((i, l));
                }
            }
        }
    }
    // each connected part drains to its own lowest node, its outfall
    let z = |q: P| c.map.terrain.as_ref().map(|t| t.at([q.x, q.y])).unwrap_or(0.0);
    let mut part = vec![usize::MAX; nodes.len()];
    let mut outfalls = vec![];
    for start in 0..nodes.len() {
        if part[start] != usize::MAX {
            continue;
        }
        let (mut stack, mut members) = (vec![start], vec![]);
        part[start] = outfalls.len();
        while let Some(u) = stack.pop() {
            members.push(u);
            for &(v, _) in &adj[u] {
                if part[v] == usize::MAX {
                    part[v] = outfalls.len();
                    stack.push(v);
                }
            }
        }
        outfalls.push(members.into_iter().min_by(|&a, &b| z(nodes[a].0).total_cmp(&z(nodes[b].0)).then(a.cmp(&b))).expect("a part has its start"));
    }
    let mut net = Network { kind: "storm_drain".into(), filled_by: "network".into(), ..Default::default() };
    for (i, (q, kind, _)) in nodes.iter().enumerate() {
        let out = outfalls.contains(&i) && !adj[i].is_empty();
        net.nodes.push(Node { kind: if out { "outfall".into() } else { (*kind).into() }, p: common::pt(*q), z: 0.0 });
    }
    for &root in &outfalls {
        for (i, p) in shortest_tree(&adj, root).iter().enumerate() {
            if let Some(p) = p {
                net.links.push(Link { a: i, b: *p, size: 0.0 });
            }
        }
    }
    c.ledger.infer("fill/network: drain pipes along streets (tree to the lowest node)", net.links.len());
    c.ledger.gap("fill/network drain depths and pipe sizes", "no source or cited design value used here: node depths and pipe sizes are left 0 (unknown)");
    c.map.networks.push(net);
    Ok(())
}

/// Dijkstra from `root`: each reached node's next node towards the root
fn shortest_tree(adj: &[Vec<(usize, f64)>], root: usize) -> Vec<Option<usize>> {
    #[derive(PartialEq)]
    struct S(f64, usize);
    impl Eq for S {}
    impl PartialOrd for S {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    impl Ord for S {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering {
            o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
        }
    }
    let mut dist = vec![f64::INFINITY; adj.len()];
    let mut prev = vec![None; adj.len()];
    let mut h = BinaryHeap::new();
    dist[root] = 0.0;
    h.push(S(0.0, root));
    while let Some(S(dd, u)) = h.pop() {
        if dd > dist[u] {
            continue;
        }
        for &(v, w) in &adj[u] {
            if dd + w < dist[v] {
                dist[v] = dd + w;
                prev[v] = Some(u);
                h.push(S(dd + w, v));
            }
        }
    }
    prev
}
