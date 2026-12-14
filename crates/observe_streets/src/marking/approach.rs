//! Lines and arrows on a junction's approaches. A stop or give-way line stands across the lanes
//! that bring traffic in, on the side traffic keeps to, where a mapped stop sign, give-way sign or
//! signal head serves that approach: solid for stop and signals, broken for give way, set back from
//! the junction past a crosswalk there. Where the orthophoto shows a bright bar across those lanes
//! near that place, the line stands on it (observed); else it is inferred. Turn arrows stand in each
//! lane a street's `turn:lanes` states, a cited distance before the line (inferred).

use super::Def as MDef;
use map::gx::{self, P};
use map::schema::{Marking, Prop};
use observe::world::World;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// prop kinds that stop traffic (solid line) and that make it give way (broken line)
    stop: Vec<String>,
    give_way: Vec<String>,
    /// a sign or head serves the approach whose junction end is within this (m)
    reach: f64,
    stop_width: f64,
    give_way_width: f64,
    give_way_dash: [f64; 2],
    /// the line stands this far (m) before the junction's edge, plus a crosswalk's width where one is
    setback: f64,
    /// a bright bar is looked for this far (m) either side of the place
    search: f64,
    search_step: f64,
    /// share of the lanes' width the bar must cover, brighter than the road by `lines.white_step`
    bar_share: f64,
    arrow_back: f64,
    arrow_length: f64,
    arrow_width: f64,
}

pub fn run(w: &mut World, md: &MDef, props: &[Prop], rgb: &dyn Fn(P) -> Option<[f64; 3]>, crossings: &[Marking], out: &mut Vec<Marking>) {
    let d = &md.approach;
    let side = w.map.meta.driving_side.clone();
    if side.is_empty() {
        w.ledger.gap("stop lines and arrows", "the side traffic keeps to is not known here");
        return;
    }
    let right = side == "right";
    let edges = &w.net.edges;
    let lum = |q: P| rgb(q).map(|c| super::luma(&c));
    let (mut seen, mut inferred, mut arrows) = (0, 0, 0);
    let at_junction = |ei: usize, end: P| edges.iter().enumerate().any(|(j, e)| j != ei && (gx::dist(e.pts[0], end) <= md.lines.junction_margin || gx::dist(e.pts[e.pts.len() - 1], end) <= md.lines.junction_margin));
    // approaches: (edge, at its start, the line's kind if a sign or signal serves it)
    let mut todo: Vec<(usize, bool, Option<bool>)> = vec![];
    for o in props.iter().filter(|o| d.stop.contains(&o.kind) || d.give_way.contains(&o.kind)) {
        let p = P { x: o.p[0], y: o.p[1] };
        // traffic it serves comes toward its face: the sign faces against the traffic
        let toward = P { x: -o.yaw.sin(), y: -o.yaw.cos() };
        let best = edges.iter().enumerate().flat_map(|(ei, e)| {
            let n = e.pts.len();
            [(ei, true, e.pts[0], e.pts[1]), (ei, false, e.pts[n - 1], e.pts[n - 2])]
        }).filter(|(_, _, end, next)| gx::dist(*end, p) <= d.reach && gx::dot(gx::norm(gx::sub(*end, *next)), toward) > 0.0).min_by(|a, b| gx::dist(a.2, p).total_cmp(&gx::dist(b.2, p)));
        let Some((ei, at_start, end, _)) = best else { continue };
        if todo.iter().any(|t| (t.0, t.1) == (ei, at_start)) || !at_junction(ei, end) {
            continue;
        }
        todo.push((ei, at_start, Some(d.give_way.contains(&o.kind))));
    }
    // a street stating turn lanes: its arrows before the junction it runs into (lines run the way
    // traffic does; turn:lanes is the forward direction's)
    for (ei, e) in edges.iter().enumerate() {
        if w.map.streets[e.street].attrs.contains_key("turn_lanes") && !todo.iter().any(|t| (t.0, t.1) == (ei, false)) && at_junction(ei, e.pts[e.pts.len() - 1]) {
            todo.push((ei, false, None));
        }
    }
    for (ei, at_start, line_kind) in todo {
        let e = &edges[ei];
        let end = if at_start { e.pts[0] } else { e.pts[e.pts.len() - 1] };
        let len = gx::length(&e.pts);
        // the junction's edge: the widest other street there, then a crosswalk's width if one lies there
        let other = edges.iter().enumerate().filter(|(j, x)| *j != ei && (gx::dist(x.pts[0], end) <= md.lines.junction_margin || gx::dist(x.pts[x.pts.len() - 1], end) <= md.lines.junction_margin)).map(|(_, x)| x.hw[0].max(x.hw[1])).fold(0.0, f64::max);
        let cw = crossings.iter().any(|m| m.line.iter().any(|q| gx::dist(P { x: q[0], y: q[1] }, end) <= other + md.crossing_width()));
        let back = other + d.setback + if cw { md.crossing_width() } else { 0.0 };
        if back >= len {
            continue;
        }
        let s0 = if at_start { back } else { len - back };
        // into the junction, and the lanes on the driving side of that travel
        let (_, t) = gx::along(&e.pts, s0);
        let into = if at_start { gx::mul(t, -1.0) } else { t };
        let n = gx::perp(into);
        // half-widths right and left of travel into the junction
        let (keep_hw, other_hw) = if at_start { (e.hw[0], e.hw[1]) } else { (e.hw[1], e.hw[0]) };
        let oneway = w.map.streets[e.street].oneway;
        // across the lanes coming in: the whole carriageway when one-way, else the driving half
        let (from, to) = if oneway { (-keep_hw, other_hw) } else if right { (-keep_hw, 0.0) } else { (0.0, other_hw) };
        let at_s = |s: f64| -> (P, P) {
            let (c, _) = gx::along(&e.pts, s.clamp(0.0, len));
            (gx::add(c, gx::mul(n, from)), gx::add(c, gx::mul(n, to)))
        };
        // a bright bar across the lanes near there
        let bar = |s: f64| -> bool {
            let (a, b) = at_s(s);
            let k = (gx::dist(a, b) / md.lines.across).ceil() as usize;
            // the road before it (away from the junction), past the search
            let away = if at_start { 1.0 } else { -1.0 };
            let (c, _) = gx::along(&e.pts, (s + away * 2.0 * d.search).clamp(0.0, len));
            let base: Vec<f64> = (0..=k).filter_map(|i| lum(gx::add(c, gx::mul(n, from + i as f64 * md.lines.across)))).collect();
            let mut base = base;
            base.sort_by(|x, y| x.total_cmp(y));
            let Some(m) = base.get(base.len() / 2).copied() else { return false };
            let lit = (0..=k).filter(|i| lum(gx::lerp(a, b, *i as f64 / k.max(1) as f64)).is_some_and(|l| l >= m + md.lines.white_step)).count();
            lit as f64 >= d.bar_share * (k + 1) as f64
        };
        let steps = (d.search / d.search_step) as i64;
        let found = line_kind.and_then(|_| (-steps..=steps).map(|k| s0 + k as f64 * d.search_step).find(|s| bar(*s)));
        let s = found.unwrap_or(s0);
        let (a, b) = at_s(s);
        if let Some(give) = line_kind {
            out.push(Marking {
                kind: if give { "give_way_line".into() } else { "stop_line".into() },
                line: vec![gx::round_pt(a), gx::round_pt(b)],
                width: if give { d.give_way_width } else { d.stop_width },
                dash: if give { d.give_way_dash } else { [0.0, 0.0] },
                color: "white".into(),
                inferred: found.is_none(),
                filled_by: String::new(),
                attrs: BTreeMap::new(),
            });
            if found.is_some() {
                seen += 1;
            } else {
                inferred += 1;
            }
        }
        // turn arrows in each stated lane, before the line (lanes listed left to right of travel)
        let Some(tl) = w.map.streets[e.street].attrs.get("turn_lanes") else { continue };
        let lanes: Vec<&str> = tl.split('|').collect();
        let width = to - from;
        let sa = if at_start { s + d.arrow_back } else { s - d.arrow_back };
        if !(0.0..=len).contains(&sa) || (!oneway && at_start) {
            continue;
        }
        let (c, _) = gx::along(&e.pts, sa);
        for (i, turn) in lanes.iter().enumerate() {
            if turn.is_empty() || *turn == "none" {
                continue;
            }
            // lane i from the left of travel: left of travel is +n
            let off = to - (i as f64 + 0.5) * width / lanes.len() as f64;
            let q = gx::add(c, gx::mul(n, off));
            let mut attrs = BTreeMap::new();
            attrs.insert("turn".to_string(), turn.to_string());
            out.push(Marking { kind: "arrow".into(), line: vec![gx::round_pt(gx::sub(q, gx::mul(into, d.arrow_length / 2.0))), gx::round_pt(gx::add(q, gx::mul(into, d.arrow_length / 2.0)))], width: d.arrow_width, dash: [0.0, 0.0], color: "white".into(), inferred: true, filled_by: String::new(), attrs });
            arrows += 1;
        }
    }
    w.ledger.observe("stop and give-way lines on a bright bar the orthophoto shows", seen);
    w.ledger.infer("stop and give-way lines set back from the junction (no bar seen)", inferred);
    w.ledger.infer("turn arrows in the lanes turn:lanes states", arrows);
}
