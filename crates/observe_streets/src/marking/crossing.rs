//! Crosswalks. Where a source marks a painted crossing, it is drawn across the carriageway of the
//! street it lies on, in its stated style (zebra, ladder, lines, dashes, dots, surface); a crossing
//! node stating nothing about paint is drawn where the orthophoto shows its stripes, and so is a
//! crossing no source maps, found in the orthophoto on a junction's arms (stripes across the
//! carriageway just outside the junction). Whether the orthophoto shows paint is recorded, and the
//! paint's colour is read there (white or yellow, by the same tests as line paint). A crossing whose
//! style is neither stated nor seen takes the style most of this place's crossings of its kind
//! (with or without signals) have. Tactile paving a crossing or kerb states is drawn at the kerb.

use super::Def as MDef;
use map::claims::{matches, Claim};
use map::gx::{self, P};
use map::schema::Marking;
use observe::world::World;
use geo::Contains;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    kind: String,
    line_kind: String,
    /// attribute patterns meaning paint (any), and meaning none (any, overriding)
    marked: BTreeMap<String, String>,
    unmarked: BTreeMap<String, String>,
    /// attribute patterns meaning signals
    signals: BTreeMap<String, String>,
    /// `markings` values -> drawn style (first match)
    styles: Vec<(String, String)>,
    /// the crosswalk's extent along the street, its stripe and gap, and the line width of a lined one
    width: f64,
    stripe: [f64; 2],
    line_width: f64,
    /// dash and gap of dashed and dotted lines
    dashes: [f64; 2],
    dots: [f64; 2],
    merge: f64,
    paint_share: f64,
    beside_quantile: f64,
    beside_offset: f64,
    stripe_changes: usize,
    /// a junction's arms are searched this far (m) beyond the crossing street's edge, every `search_step`
    search: f64,
    search_step: f64,
    /// a junction is where at least this many street ends meet
    junction_ends: usize,
    node_snap: f64,
    /// tactile paving: attribute patterns meaning pads, their depth from the kerb (m), and kerb claims
    tactile: String,
    tactile_depth: f64,
    /// crossing attributes recorded on its marking as stated (island, kerb, raised table; STR083)
    record: Vec<String>,
    kerb_kind: String,
    kerb_type: String,
}

impl Def {
    /// a crosswalk's extent along the street (m)
    pub fn width(&self) -> f64 {
        self.width
    }
}

struct Cand {
    p: P,
    /// paint stated (Some(true)), stated none (Some(false)), not stated (None)
    marked: Option<bool>,
    style: Option<String>,
    signals: bool,
    tactile: bool,
    tactile_colour: String,
    source: bool,
    /// the crossing's own attributes the map records (def `record`)
    record: BTreeMap<String, String>,
}

pub fn run(w: &mut World, md: &MDef, rgb: &(dyn Fn(P) -> Option<[f64; 3]> + Sync), out: &mut Vec<Marking>) {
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
    // junction arms: points just outside each junction along its arms, searched in the orthophoto
    let edges = &w.net.edges;
    let mut ends: BTreeMap<(i64, i64), Vec<(usize, bool)>> = BTreeMap::new();
    for (ei, e) in edges.iter().enumerate() {
        for (k, q) in [(true, e.pts[0]), (false, e.pts[e.pts.len() - 1])] {
            ends.entry(((q.x / d.node_snap).round() as i64, (q.y / d.node_snap).round() as i64)).or_default().push((ei, k));
        }
    }
    let mut arms: Vec<(usize, Vec<f64>)> = vec![];
    for es in ends.values().filter(|v| v.len() >= d.junction_ends) {
        let reach = es.iter().map(|(i, _)| edges[*i].hw[0].max(edges[*i].hw[1])).fold(0.0, f64::max);
        for &(ei, at_start) in es {
            let len = gx::length(&edges[ei].pts);
            let n = (d.search / d.search_step).ceil() as usize;
            let ss: Vec<f64> = (0..=n).map(|k| reach + d.width / 2.0 + k as f64 * d.search_step).filter(|s| *s < len / 2.0).map(|s| if at_start { s } else { len - s }).collect();
            arms.push((ei, ss));
        }
    }
    let mut centre = gx::SegIndex::new();
    for (i, e) in edges.iter().enumerate() {
        centre.add_line(&e.pts, i);
    }
    let reach = edges.iter().map(|e| e.hw[0].max(e.hw[1])).fold(0.0, f64::max);
    let lum = |q: P| rgb(q).map(|c| super::luma(&c));
    // the read of one place across one edge at s along it: (seen, striped, yellow, a, b, t)
    let read = |ei: usize, s: f64| -> (bool, bool, bool, P, P, P) {
        let e = &edges[ei];
        let (c0, t) = gx::along(&e.pts, s);
        let n = gx::perp(t);
        let a = gx::add(c0, gx::mul(n, -e.hw[1]));
        let b = gx::add(c0, gx::mul(n, e.hw[0]));
        let edge_len = gx::length(&e.pts);
        let k = ((e.hw[0] + e.hw[1]) / md.lines.across).ceil() as usize;
        let sample = |off: f64| -> Vec<[f64; 3]> {
            let mut v = vec![];
            for jj in 0..=(d.width / md.lines.across) as usize {
                let along = off - d.width / 2.0 + jj as f64 * md.lines.across;
                let (cc, tt) = gx::along(&e.pts, (s + along).clamp(0.0, edge_len));
                let nn = gx::perp(tt);
                for i in 0..=k {
                    if let Some(c) = rgb(gx::add(cc, gx::mul(nn, -e.hw[1] + i as f64 * md.lines.across))) {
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
        // the paint's colour: yellow when its yellowness stands above the street's like line paint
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
    // (line ends, a, b, t, seen, style known, signals, yellow, observed, tactile, tactile_colour, record)
    let mut drawn: Vec<(P, P, P, bool, Option<String>, bool, bool, bool, bool, String, BTreeMap<String, String>)> = vec![];
    let mut placed: Vec<P> = vec![];
    let (mut cw_seen, mut from_paint, mut unstated) = (0, 0, 0);
    for c in &cands {
        if !w.in_bounds(c.p) || c.marked == Some(false) || placed.iter().any(|q| gx::dist(*q, c.p) < d.merge) {
            continue;
        }
        let Some(ei) = centre.tags_near(c.p, reach).into_iter().filter(|&j| gx::line_dist(c.p, &edges[j].pts) <= edges[j].hw[0].max(edges[j].hw[1])).min_by(|&a, &b| gx::line_dist(c.p, &edges[a].pts).total_cmp(&gx::line_dist(c.p, &edges[b].pts))) else { continue };
        let s = gx::line_closest(c.p, &edges[ei].pts).1;
        let (seen, striped, yellow, a, b, t) = read(ei, s);
        // a crossing stating nothing about paint is drawn where the paint is seen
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
        drawn.push((a, b, t, seen, style, c.signals, yellow, c.source || seen, c.tactile, c.tactile_colour.clone(), c.record.clone()));
    }
    // a crossing of no known style takes the style most of this place's crossings of its kind have
    let mut votes: BTreeMap<(bool, String), usize> = BTreeMap::new();
    for x in &drawn {
        if let Some(s) = &x.4 {
            *votes.entry((x.5, s.clone())).or_default() += 1;
        }
    }
    let usual = |sig: bool| votes.iter().filter(|((g, _), _)| *g == sig).max_by_key(|x| x.1).map(|((_, s), _)| s.clone()).or_else(|| votes.iter().max_by_key(|x| x.1).map(|((_, s), _)| s.clone())).unwrap_or_else(|| "zebra".into());
    let mut by_usual = 0;
    for (a, b, t, seen, style, sig, yellow, _, tactile, tactile_colour, record) in drawn {
        let st = style.clone().unwrap_or_else(|| {
            by_usual += 1;
            usual(sig)
        });
        let color = if yellow { "yellow" } else { "white" }.to_string();
        let mut attrs = record;
        attrs.insert("style".to_string(), st.clone());
        attrs.insert("signals".to_string(), if sig { "yes" } else { "no" }.to_string());
        attrs.insert("tactile".to_string(), if tactile { "yes" } else { "no" }.to_string());
        if style.is_none() {
            attrs.insert("style_from".to_string(), "place".to_string());
        }
        let inferred = !seen;
        let line = |o: f64| vec![gx::round_pt(gx::add(a, gx::mul(t, o))), gx::round_pt(gx::add(b, gx::mul(t, o)))];
        let two = |dash: [f64; 2], out: &mut Vec<Marking>| {
            for side in [-1.0, 1.0] {
                out.push(Marking { kind: "crosswalk".into(), line: line(side * (d.width - d.line_width) / 2.0), width: d.line_width, dash, color: color.clone(), inferred, filled_by: String::new(), attrs: attrs.clone() });
            }
        };
        match st.as_str() {
            "zebra" | "ladder" | "surface" => {
                let dash = if st == "surface" { [0.0, 0.0] } else { d.stripe };
                out.push(Marking { kind: "crosswalk".into(), line: line(0.0), width: d.width, dash, color: color.clone(), inferred, filled_by: String::new(), attrs: attrs.clone() });
                if st == "ladder" {
                    two([0.0, 0.0], out);
                }
            }
            "dashes" => two(d.dashes, out),
            "dots" => two(d.dots, out),
            _ => two([0.0, 0.0], out),
        }
        if tactile {
            for (end, sgn) in [(a, -1.0), (b, 1.0)] {
                let n = gx::mul(gx::perp(t), sgn * d.tactile_depth / 2.0);
                let c = gx::add(end, n);
                out.push(Marking { kind: "tactile".into(), line: vec![gx::round_pt(gx::sub(c, gx::mul(t, d.width / 2.0))), gx::round_pt(gx::add(c, gx::mul(t, d.width / 2.0)))], width: d.tactile_depth, dash: [0.0, 0.0], color: tactile_colour.clone(), inferred: false, filled_by: String::new(), attrs: BTreeMap::new() });
            }
        }
    }
    // tactile pads at mapped kerbs stating them
    let mut kerb_pads = 0;
    for c in w.facts.get(&d.kerb_kind).iter().filter(|c| matches(c.s("type"), &d.kerb_type) && matches(c.s("tactile_paving"), &d.tactile)) {
        let Some(p) = c.point() else { continue };
        if !w.in_bounds(p) {
            continue;
        }
        let Some((q, _, ei)) = centre.near(p, reach * 2.0) else { continue };
        let (_, t) = gx::along(&edges[ei].pts, gx::line_closest(q, &edges[ei].pts).1);
        out.push(Marking { kind: "tactile".into(), line: vec![gx::round_pt(gx::sub(p, gx::mul(t, d.width / 2.0))), gx::round_pt(gx::add(p, gx::mul(t, d.width / 2.0)))], width: d.tactile_depth, dash: [0.0, 0.0], color: c.s("tactile_paving_colour").unwrap_or("").to_string(), inferred: false, filled_by: String::new(), attrs: BTreeMap::new() });
        kerb_pads += 1;
    }
    w.ledger.observe("crosswalks drawn", placed.len());
    w.ledger.observe("of those, paint seen in the orthophoto", cw_seen);
    w.ledger.observe("crossings stating nothing about paint, drawn where the orthophoto shows it", from_paint);
    w.ledger.observe("crossings stating nothing about paint", unstated);
    w.ledger.observe("crosswalks no source maps, found in the orthophoto on junction arms", found);
    w.ledger.infer("crosswalk styles taken from this place's crossings of their kind", by_usual);
    w.ledger.observe("tactile pads at mapped kerbs stating them", kerb_pads);
}
