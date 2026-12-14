//! Signal heads. A mapped signals node at a junction controls every arm that brings traffic into
//! it: a head stands at the kerb of each such arm, on the side traffic keeps to, at the junction's
//! edge, facing the traffic coming. A signals node between junctions has a head for each direction
//! its way carries (one stating its direction has that one); a crossing with signals and no signals
//! node near it is a signals node there. Each head is inferred and counted; it carries the
//! node's source, and the node's own prop gives way to its heads.

use super::{at, bearing, Def as PropDef};
use map::claims::matches;
use map::gx::{self, P};
use map::schema::Prop;
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// the prop kind of signals, and crossing claims stating signals (attribute patterns, any)
    kind: String,
    height: f64,
    crossing_kind: String,
    crossing_signals: std::collections::BTreeMap<String, String>,
    /// a node within this (m) of a junction point controls it; a crossing this close to a signal
    /// node is that node's
    junction_reach: f64,
    /// a node's own prop is the one standing within this (m) of it
    node_snap: f64,
}

/// (arm end at the junction, direction of traffic into the junction, half-width on the arm's
/// driving-side kerb, the arm's street is one-way away from the junction)
fn arms(w: &World, p: P, d: &Def) -> Vec<(P, P, [f64; 2], bool)> {
    let mut out = vec![];
    for e in &w.net.edges {
        let n = e.pts.len();
        for (end, next, at_start) in [(e.pts[0], e.pts[1], true), (e.pts[n - 1], e.pts[n - 2], false)] {
            if gx::dist(end, p) > d.junction_reach {
                continue;
            }
            // into the junction runs from `next` toward `end`
            let into = gx::norm(gx::sub(end, next));
            let oneway = w.map.streets[e.street].oneway;
            // an edge's direction is its traffic's when one-way: an arm leaving from its start carries none in
            let away_only = oneway && at_start;
            // half-widths left and right of the direction into the junction
            let hw = if at_start { [e.hw[1], e.hw[0]] } else { e.hw };
            out.push((end, into, hw, away_only));
        }
    }
    out
}

pub fn run(w: &mut World, pd: &PropDef, props: &mut Vec<Prop>) {
    let d = &pd.signals;
    let side = w.map.meta.driving_side.clone();
    if side.is_empty() {
        w.ledger.gap("signal heads per approach", "the side traffic keeps to is not known here: one prop per mapped node");
        return;
    }
    let right = side == "right";
    // signals nodes, and crossings stating signals with no node near
    let mut nodes: Vec<(P, String, String)> = props.iter().filter(|o| o.kind == d.kind).map(|o| (at(o), o.attrs.get("direction").cloned().unwrap_or_default(), o.source.clone())).collect();
    let mut from_crossings = 0;
    for c in w.facts.get(&d.crossing_kind) {
        let Some(p) = c.point() else { continue };
        if w.in_bounds(p) && d.crossing_signals.iter().any(|(k, pat)| matches(c.s(k), pat)) && nodes.iter().all(|n| gx::dist(n.0, p) > d.junction_reach) {
            nodes.push((p, String::new(), c.source.clone()));
            from_crossings += 1;
        }
    }
    let mut heads: Vec<Prop> = vec![];
    let head = |p: P, into: P, hw: [f64; 2], src: &str| -> Prop {
        // the kerb on the traffic's driving side, facing it
        let n = if right { gx::mul(gx::perp(into), -1.0) } else { gx::perp(into) };
        let off = if right { hw[1] } else { hw[0] };
        let q = gx::add(p, gx::mul(n, off + pd.setback));
        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert("head".to_string(), "vehicle".to_string());
        Prop { kind: d.kind.clone(), p: gx::round_pt(q), yaw: bearing(q, gx::sub(q, into)), height: d.height, text: String::new(), source: src.to_string(), inferred: true, attrs, filled_by: String::new() }
    };
    let (mut junctions, mut midblock) = (0, 0);
    for (p, dir, src) in &nodes {
        let a = arms(w, *p, d);
        if a.len() >= 3 {
            junctions += 1;
            for (end, into, hw, away) in a {
                if !away {
                    heads.push(head(end, into, hw, src));
                }
            }
            continue;
        }
        // between junctions: each direction the way carries
        let Some((ei, along)) = w.net.edges.iter().enumerate().map(|(i, e)| (i, gx::line_closest(*p, &e.pts))).filter(|(_, c)| gx::dist(c.0, *p) <= d.junction_reach).min_by(|a, b| gx::dist(a.1 .0, *p).total_cmp(&gx::dist(b.1 .0, *p))).map(|(i, c)| (i, c.1)) else { continue };
        let e = &w.net.edges[ei];
        let (q, t) = gx::along(&e.pts, along);
        let oneway = w.map.streets[e.street].oneway;
        let dirs: Vec<P> = match dir.as_str() {
            "forward" => vec![t],
            "backward" => vec![gx::mul(t, -1.0)],
            _ if oneway => vec![t],
            _ => vec![t, gx::mul(t, -1.0)],
        };
        for into in dirs {
            let hw = if gx::dot(into, t) > 0.0 { e.hw } else { [e.hw[1], e.hw[0]] };
            heads.push(head(q, into, hw, src));
            midblock += 1;
        }
    }
    // the node's own prop is replaced where heads now stand for it
    let n_heads = heads.len();
    let done: Vec<P> = nodes.iter().map(|n| n.0).collect();
    props.retain(|o| !(o.kind == d.kind && !o.inferred && done.iter().any(|q| gx::dist(*q, at(o)) <= d.node_snap)));
    props.extend(heads);
    w.ledger.observe("crossings stating signals with no signals node near (heads set there)", from_crossings);
    w.ledger.observe("signals nodes at junctions", junctions);
    w.ledger.infer("signal heads set at the kerb of each approach (inferred from the node)", n_heads);
    w.ledger.infer("of those, heads between junctions (one per direction)", midblock);
}
