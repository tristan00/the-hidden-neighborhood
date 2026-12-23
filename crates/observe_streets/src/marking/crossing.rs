use map::area::ObservedMarking;
use map::claims::{matches, Claim};
use map::gx::{self, P};
use observe::world::World;
use geo::Contains;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    kind: String,
    line_kind: String,
    marked: BTreeMap<String, String>,
    unmarked: BTreeMap<String, String>,
    signals: BTreeMap<String, String>,
    styles: Vec<(String, String)>,
    width: f64,
    stripe: [f64; 2],
    line_width: f64,
    dashes: [f64; 2],
    dots: [f64; 2],
    merge: f64,
    paint_share: f64,
    beside_quantile: f64,
    beside_offset: f64,
    stripe_changes: usize,
    search: f64,
    search_step: f64,
    junction_ends: usize,
    node_snap: f64,
    tactile: String,
    tactile_depth: f64,
    record: Vec<String>,
    kerb_kind: String,
    kerb_type: String,
}

impl Def {
    pub fn width(&self) -> f64 {
        self.width
    }
}

struct Cand {
    p: P,
    marked: Option<bool>,
    style: Option<String>,
    signals: bool,
    tactile: bool,
    tactile_colour: String,
    source: bool,
    record: BTreeMap<String, String>,
}

pub fn run(w: &mut World, md: &super::Def, rgb: &(dyn Fn(P) -> Option<[f64; 3]> + Sync), out: &mut Vec<ObservedMarking>) {
    let d = &md.crossing;
    let any = |c: &Claim, m: &BTreeMap<String, String>| m.iter().any(|(k, pat)| matches(c.s(k), pat));
    let style_of = |c: &Claim| c.s("markings").and_then(|v| d.styles.iter().find(|(pat, _)| matches(Some(v), pat)).map(|(_, s)| s.clone()));
    let record_of = |c: &Claim| -> BTreeMap<String, String> { d.record.iter().filter_map(|k| c.s(k).map(|v| (k.clone(), v.to_string()))).collect() };
    let marked_of = |c: &Claim| if any(c, &d.unmarked) { Some(false) } else if any(c, &d.marked) { Some(true) } else { None };
    let mut cands: Vec<Cand> = vec![];
    for c in w.facts.get(&d.kind) {
        if let Some(p) = c.point() {
            cands.push(Cand { p, marked: marked_of(c), style: style_of(c), signals: any(c, &d.signals), tactile: matches(c.s("tactile_paving"), &d.tactile), tactile_colour: c.s("tactile_paving_colour").unwrap_or("").to_string(), source: true, record: record_of(c) });
        }
    }
    for c in w.facts.get(&d.line_kind) {
        if let Some(l) = c.line() {
            if let Some(pair) = l.windows(2).find(|s| w.net.carriage.contains(&geo::Point(gx::lerp(s[0], s[1], 0.5)))) {
                cands.push(Cand { p: gx::lerp(pair[0], pair[1], 0.5), marked: marked_of(c), style: style_of(c), signals: any(c, &d.signals), tactile: matches(c.s("tactile_paving"), &d.tactile), tactile_colour: c.s("tactile_paving_colour").unwrap_or("").to_string(), source: true, record: record_of(c) });
            }
        }
    }
    let edges = &w.net.edges;
    let mut ends: BTreeMap<(i64, i64), Vec<(usize, bool)>> = BTreeMap::new();
    for (ei, e) in edges.iter().enumerate() {
        for (k, q) in [(true, e.pts[0]), (false, e.pts[e.pts.len() - 1])] {
            ends.entry(((q.x / d.node_snap).round() as i64, (q.y / d.node_snap).round() as i64)).or_default().push((ei, k));
        }
    }
    let mut arms: Vec<(usize, Vec<f64>)> = vec![];
    for es in ends.values().filter(|v| v.len() >= d.junction_ends) {
        let reach = es.iter().filter_map(|(i, _)| Some(edges[*i].hw[0]?.max(edges[*i].hw[1]?))).fold(0.0, f64::max);
        if reach <= 0.0 {
            continue;
        }
        for &(ei, at_start) in es {
            if edges[ei].hw[0].is_none() || edges[ei].hw[1].is_none() {
                continue;
            }
            let len = gx::length(&edges[ei].pts);
            let n = (d.search / d.search_step).ceil() as usize;
            let ss: Vec<f64> = (0..=n).map(|k| reach + d.width / 2.0 + k as f64 * d.search_step).filter(|s| *s < len / 2.0).map(|s| if at_start { s } else { len - s }).collect();
            arms.push((ei, ss));
        }
    }
    let mut centre = gx::SegIndex::new();
    for (i, e) in edges.iter().enumerate() {
        if e.hw[0].is_some() && e.hw[1].is_some() {
            centre.add_line(&e.pts, i);
        }
    }
    let reach = edges.iter().filter_map(|e| Some(e.hw[0]?.max(e.hw[1]?))).fold(0.0, f64::max);
    let lum = |q: P| rgb(q).map(|c| super::luma(&c));
    let read = |ei: usize, s: f64| -> (bool, bool, bool, P, P, P) {
        let e = &edges[ei];
        let (hw0, hw1) = (e.hw[0].unwrap_or(0.0), e.hw[1].unwrap_or(0.0));
        let (c0, t) = gx::along(&e.pts, s);
        let n = gx::perp(t);
        let a = gx::add(c0, gx::mul(n, -hw1));
        let b = gx::add(c0, gx::mul(n, hw0));
        let edge_len = gx::length(&e.pts);
        let k = ((hw0 + hw1) / md.lines.across).ceil() as usize;
        let sample = |off: f64| -> Vec<[f64; 3]> {
            let mut v = vec![];
            for jj in 0..=(d.width / md.lines.across) as usize {
                let along = off - d.width / 2.0 + jj as f64 * md.lines.across;
                let (cc, tt) = gx::along(&e.pts, (s + along).clamp(0.0, edge_len));
                let nn = gx::perp(tt);
                for i in 0..=k {
                    if let Some(c) = rgb(gx::add(cc, gx::mul(nn, -hw1 + i as f64 * md.lines.across))) {
                        v.push(c);
                    }
                }
            }
            v
        };
        let l3 = super::luma;
        let mut beside: Vec<[f64; 3]> = sample(d.width * d.beside_offset);
        beside.extend(sample(-d.width * d.beside_offset));
        let mut bl: Vec<f64> = beside.iter().map(l3).collect();
        bl.sort_by(|x, y| x.total_cmp(y));
        let inside = sample(0.0);
        if bl.is_empty() || inside.is_empty() {
            return (false, false, false, a, b, t);
        }
        let top = bl[((bl.len() - 1) as f64 * d.beside_quantile) as usize];
        let bright: Vec<&[f64; 3]> = inside.iter().filter(|c| l3(c) > top).collect();
        let seen = bright.len() as f64 / inside.len() as f64 >= d.paint_share;
        let prof: Vec<bool> = (0..=k).filter_map(|i| lum(gx::add(a, gx::mul(n, i as f64 * md.lines.across))).map(|l| l > top)).collect();
        let changes = prof.windows(2).filter(|w| w[0] != w[1]).count();
        let lit = prof.iter().filter(|x| **x).count() as f64 / prof.len().max(1) as f64;
        let striped = seen && changes >= d.stripe_changes && lit >= d.paint_share;
        let yel = |c: &[f64; 3]| (c[0] + c[1]) / 2.0 - c[2];
        let mut by: Vec<f64> = beside.iter().map(yel).collect();
        by.sort_by(|x, y| x.total_cmp(y));
        let py = bright.iter().map(|c| yel(c)).sum::<f64>() / bright.len().max(1) as f64;
        let yellow = seen && py >= by[by.len() / 2] + md.lines.yellow_step;
        (seen, striped, yellow, a, b, t)
    };
    let arm_hits: Vec<Option<f64>> = {
        use rayon::prelude::*;
        arms.par_iter()
            .map(|(ei, ss)| {
                if cands.iter().any(|c| gx::line_dist(c.p, &edges[*ei].pts) <= reach && ss.iter().any(|s| gx::dist(gx::along(&edges[*ei].pts, *s).0, c.p) <= d.search)) {
                    return None;
                }
                ss.iter().copied().find(|s| read(*ei, *s).1)
            })
            .collect()
    };
    let mut found = 0;
    let init_cands = cands.len();
    for ((ei, ss), hit) in arms.iter().zip(arm_hits) {
        let Some(s) = hit else { continue };
        if cands[init_cands..].iter().any(|c| gx::line_dist(c.p, &edges[*ei].pts) <= reach && ss.iter().any(|x| gx::dist(gx::along(&edges[*ei].pts, *x).0, c.p) <= d.search)) {
            continue;
        }
        cands.push(Cand { p: gx::along(&edges[*ei].pts, s).0, marked: Some(true), style: None, signals: false, tactile: false, tactile_colour: String::new(), source: false, record: BTreeMap::new() });
        found += 1;
    }
    let mut walk_parts = vec![w.net.shared.clone()];
    for e in edges {
        for (side, sgn) in [(0, 1.0), (1, -1.0)] {
            if let (Some(hw_s), Some(wk_s)) = (e.hw[side], e.walk[side]) {
                if wk_s > 0.0 {
                    let from = hw_s + e.verge[side].unwrap_or(0.0);
                    let to = from + wk_s;
                    if sgn > 0.0 {
                        walk_parts.push(gx::strip(&e.pts, to, -from));
                    } else {
                        walk_parts.push(gx::strip(&e.pts, -from, to));
                    }
                }
            }
        }
    }
    for c in w.facts.get("path") {
        if matches(c.s("class"), "footway|sidewalk|pedestrian|path|steps") {
            if let Some(a) = c.area() {
                walk_parts.push(a.clone());
            } else if let Some(l) = c.line() {
                walk_parts.push(gx::strip(l, 1.0, 1.0));
            }
        }
    }
    for kind in ["road", "area", "landuse", "leisure_area"] {
        for c in w.facts.get(kind) {
            if matches(c.s("class"), "pedestrian|footway|living_street") || matches(c.s("type"), "pedestrian|footway|plaza|square") || matches(c.s("use"), "pedestrian|plaza|square") || matches(c.s("place"), "square") {
                if let Some(a) = c.area() {
                    walk_parts.push(a.clone());
                }
            }
        }
    }
    let walk_areas = gx::union_all(&walk_parts);
    let mut drawn: Vec<(P, P, P, bool, Option<String>, bool, bool, bool, bool, String, BTreeMap<String, String>)> = vec![];
    let mut placed: Vec<P> = vec![];
    let (mut cw_seen, mut from_paint, mut unstated) = (0, 0, 0);
    for c in &cands {
        if !w.in_bounds(c.p) || c.marked == Some(false) || placed.iter().any(|q| gx::dist(*q, c.p) < d.merge) {
            continue;
        }
        let Some(ei) = centre.tags_near(c.p, reach).into_iter().filter(|&j| edges[j].hw[0].zip(edges[j].hw[1]).is_some_and(|(a, b)| gx::line_dist(c.p, &edges[j].pts) <= a.max(b))).min_by(|&a, &b| gx::line_dist(c.p, &edges[a].pts).total_cmp(&gx::line_dist(c.p, &edges[b].pts))) else { continue };
        let s = gx::line_closest(c.p, &edges[ei].pts).1;
        let (seen, striped, yellow, _, _, t) = read(ei, s);
        let (c0, _) = gx::along(&edges[ei].pts, s);
        let n = gx::perp(t);
        let landing = 0.915;
        let extend = |start: f64, dir: P| -> P {
            let mut off = start;
            let mut steps = 0;
            while steps < 24 && w.net.carriage.contains(&geo::Point(gx::add(c0, gx::mul(dir, off + landing)))) && w.net.carriage.contains(&geo::Point(gx::add(c0, gx::mul(dir, off + 0.25)))) {
                off += 0.25;
                steps += 1;
            }
            gx::add(c0, gx::mul(dir, off))
        };
        let a = extend(edges[ei].hw[1].unwrap_or(0.0), gx::mul(n, -1.0));
        let b = extend(edges[ei].hw[0].unwrap_or(0.0), n);
        let lands_on_walk = walk_areas.contains(&geo::Point(gx::sub(a, gx::mul(n, landing)))) && walk_areas.contains(&geo::Point(gx::add(b, gx::mul(n, landing))));
        let stated = c.source && c.marked == Some(true);
        if !stated && !lands_on_walk {
            continue;
        }
        if c.marked.is_none() {
            unstated += 1;
            if !seen {
                continue;
            }
            from_paint += 1;
        }
        placed.push(c.p);
        cw_seen += seen as usize;
        let style = c.style.clone().or_else(|| seen.then(|| if striped { "zebra".to_string() } else { "lines".to_string() }));
        drawn.push((a, b, t, seen, style, c.signals, yellow, stated, c.tactile, c.tactile_colour.clone(), c.record.clone()));
    }
    let _ = &drawn;
    for (a, b, t, seen, style, sig, yellow, stated, tactile, tactile_colour, record) in drawn {
        if !seen && !stated {
            continue;
        }
        let color = if yellow { "yellow" } else { "white" }.to_string();
        let mut attrs = record;
        if let Some(st) = &style {
            attrs.insert("style".to_string(), st.clone());
        }
        attrs.insert("signals".to_string(), if sig { "yes" } else { "no" }.to_string());
        attrs.insert("tactile".to_string(), if tactile { "yes" } else { "no" }.to_string());
        let line = |o: f64| vec![gx::round_pt(gx::add(a, gx::mul(t, o))), gx::round_pt(gx::add(b, gx::mul(t, o)))];
        let two = |dash: Option<[f64; 2]>, out: &mut Vec<ObservedMarking>| {
            for side in [-1.0, 1.0] {
                out.push(ObservedMarking { kind: "crosswalk".into(), line: line(side * (d.width - d.line_width) / 2.0), width: Some(d.line_width), dash, color: Some(color.clone()), source: if seen { "orthophoto" } else { "street" }.into(), attrs: attrs.clone() });
            }
        };
        match style.as_deref() {
            Some("zebra" | "ladder" | "surface") => {
                let st = style.as_deref().unwrap_or("");
                let dash = (st != "surface").then_some(d.stripe);
                out.push(ObservedMarking { kind: "crosswalk".into(), line: line(0.0), width: Some(d.width), dash, color: Some(color.clone()), source: if seen { "orthophoto" } else { "street" }.into(), attrs: attrs.clone() });
                if st == "ladder" {
                    two(None, out);
                }
            }
            Some("dashes") => two(Some(d.dashes), out),
            Some("dots") => two(Some(d.dots), out),
            _ => two(None, out),
        }
        if tactile {
            for (end, sgn) in [(a, -1.0), (b, 1.0)] {
                let n = gx::mul(gx::perp(t), sgn * d.tactile_depth / 2.0);
                let c = gx::add(end, n);
                out.push(ObservedMarking { kind: "tactile".into(), line: vec![gx::round_pt(gx::sub(c, gx::mul(t, d.width / 2.0))), gx::round_pt(gx::add(c, gx::mul(t, d.width / 2.0)))], width: Some(d.tactile_depth), dash: None, color: Some(tactile_colour.clone()), source: "street".into(), attrs: BTreeMap::new() });
            }
        }
    }
    let mut kerb_pads = 0;
    for c in w.facts.get(&d.kerb_kind).iter().filter(|c| matches(c.s("type"), &d.kerb_type) && matches(c.s("tactile_paving"), &d.tactile)) {
        let Some(p) = c.point() else { continue };
        if !w.in_bounds(p) {
            continue;
        }
        let Some((q, _, ei)) = centre.near(p, reach * 2.0) else { continue };
        let (_, t) = gx::along(&edges[ei].pts, gx::line_closest(q, &edges[ei].pts).1);
        out.push(ObservedMarking { kind: "tactile".into(), line: vec![gx::round_pt(gx::sub(p, gx::mul(t, d.width / 2.0))), gx::round_pt(gx::add(p, gx::mul(t, d.width / 2.0)))], width: Some(d.tactile_depth), dash: None, color: c.s("tactile_paving_colour").map(str::to_string), source: c.source.clone(), attrs: BTreeMap::new() });
        kerb_pads += 1;
    }
    w.ledger.observe("crosswalks drawn", placed.len());
    w.ledger.observe("of those, paint seen in the orthophoto", cw_seen);
    w.ledger.observe("crossings stating nothing about paint, drawn where the orthophoto shows it", from_paint);
    w.ledger.observe("crossings stating nothing about paint", unstated);
    w.ledger.observe("crosswalks no source maps, found in the orthophoto on junction arms", found);
    w.ledger.observe("tactile pads at mapped kerbs stating them", kerb_pads);
}
