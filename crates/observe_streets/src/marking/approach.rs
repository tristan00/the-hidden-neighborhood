use map::area::{ObservedMarking, ObservedProp};
use map::gx::{self, P};
use observe::world::World;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Def {
    stop: Vec<String>,
    give_way: Vec<String>,
    reach: f64,
    stop_width: f64,
    give_way_width: f64,
    give_way_dash: [f64; 2],
    setback: f64,
    search: f64,
    search_step: f64,
    bar_share: f64,
}

pub fn run(w: &mut World, md: &super::Def, props: &[ObservedProp], rgb: &dyn Fn(P) -> Option<[f64; 3]>, crossings: &[ObservedMarking], out: &mut Vec<ObservedMarking>) {
    let d = &md.approach;
    let Some(side) = w.area.meta.driving_side.clone() else {
        w.ledger.gap("stop lines and arrows", "the side traffic keeps to is not known here");
        return;
    };
    let right = side == "right";
    let edges = &w.net.edges;
    let lum = |q: P| rgb(q).map(|c| super::luma(&c));
    let mut seen = 0;
    let at_junction = |ei: usize, end: P| edges.iter().enumerate().any(|(j, e)| j != ei && (gx::dist(e.pts[0], end) <= md.lines.junction_margin || gx::dist(e.pts[e.pts.len() - 1], end) <= md.lines.junction_margin));
    let mut todo: Vec<(usize, bool, bool)> = vec![];
    for o in props.iter().filter(|o| d.stop.contains(&o.kind) || d.give_way.contains(&o.kind)) {
        let p = P { x: o.p[0], y: o.p[1] };
        let Some(yaw) = o.yaw else { continue };
        let toward = P { x: -yaw.sin(), y: -yaw.cos() };
        let best = edges.iter().enumerate().flat_map(|(ei, e)| {
            let n = e.pts.len();
            [(ei, true, e.pts[0], e.pts[1]), (ei, false, e.pts[n - 1], e.pts[n - 2])]
        }).filter(|(_, _, end, next)| gx::dist(*end, p) <= d.reach && gx::dot(gx::norm(gx::sub(*end, *next)), toward) > 0.0).min_by(|a, b| gx::dist(a.2, p).total_cmp(&gx::dist(b.2, p)));
        let Some((ei, at_start, end, _)) = best else { continue };
        if todo.iter().any(|t| (t.0, t.1) == (ei, at_start)) || !at_junction(ei, end) {
            continue;
        }
        todo.push((ei, at_start, d.give_way.contains(&o.kind)));
    }
    for (ei, at_start, give) in todo {
        let e = &edges[ei];
        let (Some(hw0), Some(hw1)) = (e.hw[0], e.hw[1]) else { continue };
        let end = if at_start { e.pts[0] } else { e.pts[e.pts.len() - 1] };
        let len = gx::length(&e.pts);
        let other = edges.iter().enumerate().filter(|(j, x)| *j != ei && (gx::dist(x.pts[0], end) <= md.lines.junction_margin || gx::dist(x.pts[x.pts.len() - 1], end) <= md.lines.junction_margin)).filter_map(|(_, x)| Some(x.hw[0]?.max(x.hw[1]?))).fold(0.0, f64::max);
        let cw = crossings.iter().any(|m| m.line.iter().any(|q| gx::dist(P { x: q[0], y: q[1] }, end) <= other + md.crossing_width()));
        let back = other + d.setback + if cw { md.crossing_width() } else { 0.0 };
        if back >= len {
            continue;
        }
        let s0 = if at_start { back } else { len - back };
        let (_, t) = gx::along(&e.pts, s0);
        let into = if at_start { gx::mul(t, -1.0) } else { t };
        let n = gx::perp(into);
        let (keep_hw, other_hw) = if at_start { (hw0, hw1) } else { (hw1, hw0) };
        let oneway = w.area.streets[e.street].oneway == Some(true);
        let (from, to) = if oneway { (-keep_hw, other_hw) } else if right { (-keep_hw, 0.0) } else { (0.0, other_hw) };
        let at_s = |s: f64| -> (P, P) {
            let (c, _) = gx::along(&e.pts, s.clamp(0.0, len));
            (gx::add(c, gx::mul(n, from)), gx::add(c, gx::mul(n, to)))
        };
        let bar = |s: f64| -> bool {
            let (a, b) = at_s(s);
            let k = (gx::dist(a, b) / md.lines.across).ceil() as usize;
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
        let Some(s) = (-steps..=steps).map(|k| s0 + k as f64 * d.search_step).find(|s| bar(*s)) else { continue };
        let (a, b) = at_s(s);
        out.push(ObservedMarking {
            kind: if give { "give_way_line".into() } else { "stop_line".into() },
            line: vec![gx::round_pt(a), gx::round_pt(b)],
            width: Some(if give { d.give_way_width } else { d.stop_width }),
            dash: give.then_some(d.give_way_dash),
            color: Some("white".into()),
            source: "orthophoto".into(),
            attrs: BTreeMap::new(),
        });
        seen += 1;
    }
    w.ledger.observe("stop and give-way lines on a bright bar the orthophoto shows", seen);
}
