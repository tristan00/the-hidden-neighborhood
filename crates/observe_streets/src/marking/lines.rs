use map::area::ObservedMarking;
use map::gx::{self, P};
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub image: String,
    pub step: f64,
    pub end_skip: f64,
    pub junction_margin: f64,
    pub continue_turn: f64,
    pub across: f64,
    pub run_width: [f64; 2],
    pub yellow_step: f64,
    pub white_step: f64,
    pub white_spread: f64,
    pub drift: f64,
    pub max_gap: f64,
    pub min_share: f64,
    pub min_stations: usize,
    pub solid_share: f64,
    pub min_cycles: usize,
    pub max_cv: f64,
    pub edge_reach: f64,
    pub centre_reach: f64,
    pub hidden: String,
    pub probes: usize,
    pub no_markings: String,
}

fn continues(a: &observe::world::Edge, b: &observe::world::Edge, lim: f64) -> bool {
    let ends = |e: &observe::world::Edge| -> [(P, P); 2] {
        let n = e.pts.len();
        [(e.pts[0], gx::norm(gx::sub(e.pts[0], e.pts[1]))), (e.pts[n - 1], gx::norm(gx::sub(e.pts[n - 1], e.pts[n - 2])))]
    };
    for (pa, da) in ends(a) {
        for (pb, db) in ends(b) {
            if gx::dist(pa, pb) <= gx::gd().eps_len && -(da.x * db.x + da.y * db.y) >= lim {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, Copy, PartialEq)]
enum Paint {
    Yellow,
    White,
}

pub fn run(w: &mut World, d: &Def, rgb: &(dyn Fn(P) -> Option<[f64; 3]> + Sync), pixel: f64, out: &mut Vec<ObservedMarking>) {
    use rayon::prelude::*;
    let cont_cos = d.continue_turn.to_radians().cos();
    let hidden_at = |p: P| w.cover.as_ref().and_then(|c| c.at(p)).is_some_and(|k| map::claims::matches(Some(k), &d.hidden));
    let mut centre = gx::SegIndex::new();
    for (i, e) in w.net.edges.iter().enumerate() {
        if e.hw[0].is_some() && e.hw[1].is_some() {
            centre.add_line(&e.pts, i);
        }
    }
    let edges = &w.net.edges;
    let reach = edges.iter().filter_map(|e| Some(e.hw[0]?.max(e.hw[1]?))).fold(0.0, f64::max);
    let driving_side = w.area.meta.driving_side.as_deref();
    let per_edge: Vec<(Vec<ObservedMarking>, usize, usize, usize)> = edges
        .par_iter()
        .enumerate()
        .map(|(ei, e)| {
            let mut local_out = vec![];
            let (mut yellow_n, mut white_n, mut edges_read) = (0, 0, 0);
            let total = gx::length(&e.pts);
            let (Some(hw0), Some(hw1)) = (e.hw[0], e.hw[1]) else {
                return (local_out, 0, 0, 0);
            };
            let st = &w.area.streets[e.street];
            if e.shared || st.bridge || st.context || total < 2.0 * d.end_skip + d.step * d.min_stations as f64 || st.attrs.get("lane_markings").is_some_and(|v| map::claims::matches(Some(v), &d.no_markings)) {
                return (local_out, 0, 0, 0);
            }
            let oneway = st.oneway == Some(true);
            let mut stations: Vec<Vec<(f64, f64, Paint)>> = vec![];
            let mut at: Vec<f64> = vec![];
            let mut hid: Vec<bool> = vec![];
            let mut seen_at: Vec<f64> = vec![];
            let mut seen_len = 0.0;
            let mut s = d.end_skip;
            while s <= total - d.end_skip {
                let (p, t) = gx::along(&e.pts, s);
                s += d.step;
                if !w.in_bounds(p) {
                    continue;
                }
                let mut sides = [false; 2];
                let n0 = gx::perp(t);
                for j in centre.tags_near(p, reach + d.junction_margin) {
                    let o = &edges[j];
                    let Some(ohw) = o.hw[0].zip(o.hw[1]).map(|(a, b)| a.max(b)) else { continue };
                    if j == ei || gx::line_dist(p, &o.pts) > ohw + d.junction_margin || continues(e, o, cont_cos) {
                        continue;
                    }
                    for q in [o.pts[0], o.pts[o.pts.len() - 1]] {
                        let side = gx::sub(q, p).x * n0.x + gx::sub(q, p).y * n0.y;
                        if side.abs() > d.junction_margin {
                            sides[(side > 0.0) as usize] = true;
                        }
                    }
                }
                if sides[0] && sides[1] {
                    continue;
                }
                let n = gx::perp(t);
                let inset = pixel.max(0.25);
                let lo = -hw1 + inset;
                let hi = hw0 - inset;
                if hi <= lo + d.across {
                    continue;
                }
                let k = ((hi - lo) / d.across).floor() as usize;
                let probe: Vec<usize> = (0..=k).step_by((k / d.probes).max(1)).collect();
                let under = probe.iter().filter(|i| hidden_at(gx::add(p, gx::mul(n, lo + **i as f64 * d.across)))).count();
                if 2 * under > probe.len() {
                    stations.push(vec![]);
                    at.push(s - d.step);
                    hid.push(true);
                    seen_at.push(seen_len);
                    continue;
                }
                let px: Vec<Option<[f64; 3]>> = (0..=k).map(|i| rgb(gx::add(p, gx::mul(n, lo + i as f64 * d.across)))).collect();
                let yel = |c: &[f64; 3]| (c[0] + c[1]) / 2.0 - c[2];
                let mut lum: Vec<f64> = px.iter().flatten().map(super::luma).collect();
                let mut ys: Vec<f64> = px.iter().flatten().map(yel).collect();
                if lum.len() < k / 2 {
                    continue;
                }
                lum.sort_by(|a, b| a.total_cmp(b));
                ys.sort_by(|a, b| a.total_cmp(b));
                let base = lum[lum.len() / 2];
                let ybase = ys[ys.len() / 2];
                let y_step = d.yellow_step.max(14.0);
                let class = |c: &[f64; 3]| -> Option<Paint> {
                    let l = super::luma(c);
                    let max_c = c[0].max(c[1]).max(c[2]);
                    let min_c = c[0].min(c[1]).min(c[2]);
                    if l >= base + 12.0
                        && yel(c) >= y_step
                        && yel(c) >= ybase + y_step
                        && c[0] > 105.0
                        && c[1] > 92.0
                        && (c[0] - c[2]) >= y_step
                        && (c[1] - c[2]) >= y_step * 0.6
                        && (c[0] - c[1]).abs() <= 0.45 * (c[0] - c[2]).max(1.0)
                        && (c[0] - c[2]) > 0.28 * (l - base).max(1.0)
                    {
                        Some(Paint::Yellow)
                    } else if l >= base + d.white_step && max_c - min_c <= d.white_spread {
                        Some(Paint::White)
                    } else {
                        None
                    }
                };
                let cls: Vec<Option<Paint>> = px.iter().map(|c| c.as_ref().and_then(class)).collect();
                let mut runs = vec![];
                let mut i = 0;
                while i < cls.len() {
                    if let Some(pt) = cls[i] {
                        let j = (i..cls.len()).take_while(|&j| cls[j] == Some(pt)).count() + i;
                        let width = (j - i) as f64 * d.across;
                        if width >= d.run_width[0] && width <= d.run_width[1] {
                            runs.push((lo + (i + j - 1) as f64 / 2.0 * d.across, width, pt));
                        }
                        i = j;
                    } else {
                        i += 1;
                    }
                }
                stations.push(runs);
                at.push(s - d.step);
                hid.push(false);
                seen_len += d.step;
                seen_at.push(seen_len);
            }
            if stations.len() < d.min_stations {
                return (local_out, 0, 0, 0);
            }
            edges_read += 1;
            let gap_lim = d.max_gap.max(13.0);
            let edge_tol = d.edge_reach.min(0.75);
            let centre_tol = d.centre_reach.min(hw0.min(hw1) * 0.45);
            let mut obs_offsets: Vec<(String, f64, Option<[f64; 2]>)> = vec![];
            for paint in [Paint::Yellow, Paint::White] {
                let mut open: Vec<Vec<(usize, f64, f64)>> = vec![];
                let mut lines: Vec<Vec<(usize, f64, f64)>> = vec![];
                for (si, st_runs) in stations.iter().enumerate() {
                    let (ended, kept): (Vec<_>, Vec<_>) = open.into_iter().partition(|l| seen_at[si] - seen_at[l[l.len() - 1].0] > gap_lim);
                    lines.extend(ended);
                    open = kept;
                    let mut taken = vec![false; open.len()];
                    for &(o, wd, pt) in st_runs {
                        if pt != paint {
                            continue;
                        }
                        let near = (0..open.len())
                            .filter(|&k| !taken[k])
                            .map(|k| {
                                let last = open[k][open[k].len() - 1];
                                (k, (o - last.1).abs(), pixel + d.drift * (at[si] - at[last.0]).min(6.0))
                            })
                            .filter(|&(_, dist, tol)| dist <= tol)
                            .min_by(|a, b| a.1.total_cmp(&b.1));
                        match near {
                            Some((k, _, _)) => {
                                open[k].push((si, o, wd));
                                taken[k] = true;
                            }
                            None => {
                                open.push(vec![(si, o, wd)]);
                                taken.push(true);
                            }
                        }
                    }
                }
                lines.extend(open);
                for hits in lines {
                    let (first, last) = (hits[0].0, hits[hits.len() - 1].0);
                    let span = (first..=last).filter(|i| !hid[*i]).count();
                    if span < d.min_stations {
                        continue;
                    }
                    let cover = hits.len() as f64 / span as f64;
                    let painted: Vec<bool> = (first..=last).filter(|i| !hid[*i]).map(|i| hits.iter().any(|h| h.0 == i)).collect();
                    let (mut on, mut off, mut cur, mut len) = (vec![], vec![], None, 0usize);
                    for &v in &painted {
                        if Some(v) == cur {
                            len += 1;
                        } else {
                            if let Some(c) = cur {
                                if c { on.push(len) } else { off.push(len) }
                            }
                            cur = Some(v);
                            len = 1;
                        }
                    }
                    if let Some(c) = cur {
                        if c { on.push(len) } else { off.push(len) }
                    }
                    let dashed_cand = on.len() >= 2 && off.len() >= 2 && cover >= 0.16;
                    if cover < d.min_share && !dashed_cand {
                        continue;
                    }
                    let mut all: Vec<f64> = hits.iter().map(|h| h.1).collect();
                    all.sort_by(|a, b| a.total_cmp(b));
                    let o = all[all.len() / 2];
                    let mut devs: Vec<f64> = hits.iter().map(|h| (h.1 - o).abs()).collect();
                    devs.sort_by(|a, b| a.total_cmp(b));
                    if devs[devs.len() / 2] > 0.28 {
                        continue;
                    }
                    let mut widths: Vec<f64> = hits.iter().map(|h| h.2).collect();
                    widths.sort_by(|a, b| a.total_cmp(b));
                    let width = widths[widths.len() / 2];
                    let kind = if !oneway && o.abs() <= centre_tol {
                        "centre"
                    } else if (hw0 - o).abs() <= edge_tol || (o + hw1).abs() <= edge_tol {
                        "edge"
                    } else {
                        "lane"
                    };
                    if paint == Paint::White && obs_offsets.iter().any(|(k, xo, _)| k == kind && (*xo - o).abs() <= 0.45) {
                        continue;
                    }
                    if paint == Paint::Yellow {
                        if kind == "lane" {
                            continue;
                        }
                        if kind == "edge" {
                            if !oneway {
                                continue;
                            }
                            if let Some(ds) = driving_side {
                                if (ds == "right" && o < 0.0) || (ds == "left" && o > 0.0) {
                                    continue;
                                }
                            }
                        }
                    }
                    let cv = |v: &[usize]| -> f64 {
                        let m = v.iter().sum::<usize>() as f64 / v.len().max(1) as f64;
                        (v.iter().map(|x| (*x as f64 - m).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt() / m.max(1e-9)
                    };
                    let med = |v: &mut Vec<usize>| {
                        v.sort();
                        v[v.len() / 2] as f64 * d.step
                    };
                    let regular = on.len() >= d.min_cycles && off.len() >= d.min_cycles && cv(&on) <= d.max_cv && cv(&off) <= d.max_cv;
                    let dash = if cover >= d.solid_share {
                        [0.0, 0.0]
                    } else if regular {
                        [med(&mut on), med(&mut off)]
                    } else if on.len() >= 2 && !off.is_empty() && cover < 0.60 {
                        [med(&mut on).clamp(1.0, 4.5), med(&mut off).clamp(2.0, 12.0)]
                    } else if cover < 0.55 && kind != "edge" {
                        [3.0, 6.0]
                    } else {
                        [0.0, 0.0]
                    };
                    let s_mid = 0.5 * (at[first] + at[last]);
                    let mut num = 0.0;
                    let mut den = 0.0;
                    for h in &hits {
                        if (h.1 - o).abs() <= 0.35 {
                            let ds = at[h.0] - s_mid;
                            num += ds * (h.1 - o);
                            den += ds * ds;
                        }
                    }
                    let slope = if den > 1.0 { (num / den).clamp(-0.02, 0.02) } else { 0.0 };
                    let off_at = |k: usize| o + (slope * (at[k] - s_mid)).clamp(-0.15, 0.15);
                    match paint {
                        Paint::Yellow => yellow_n += 1,
                        Paint::White => white_n += 1,
                    }
                    obs_offsets.push((kind.to_string(), o, (dash != [0.0, 0.0]).then_some(dash)));
                    let mut i = first;
                    while i <= last {
                        let h = hid[i];
                        let mut j = i;
                        while j < last && hid[j + 1] == h {
                            j += 1;
                        }
                        if !h {
                            let (a, b) = (if i > first { i - 1 } else { i }, j);
                            let inner: Vec<P> = (a..=b).map(|k| {
                                let (p, t) = gx::along(&e.pts, at[k]);
                                gx::add(p, gx::mul(gx::perp(t), off_at(k)))
                            }).collect();
                            let mut seg_start = 0usize;
                            while seg_start < inner.len() {
                                while seg_start < inner.len() && !geo::Contains::contains(&w.net.carriage, &geo::Point(inner[seg_start])) {
                                    seg_start += 1;
                                }
                                let mut seg_end = seg_start;
                                while seg_end < inner.len() && geo::Contains::contains(&w.net.carriage, &geo::Point(inner[seg_end])) {
                                    seg_end += 1;
                                }
                                if seg_end - seg_start >= 2 {
                                    local_out.push(ObservedMarking {
                                        kind: kind.into(),
                                        line: gx::line_of(&inner[seg_start..seg_end]),
                                        width: Some(width),
                                        dash: (dash != [0.0, 0.0]).then_some(dash),
                                        color: Some(if paint == Paint::Yellow { "yellow" } else { "white" }.into()),
                                        source: "orthophoto".into(),
                                        attrs: Default::default(),
                                    });
                                }
                                seg_start = seg_end;
                            }
                        }
                        i = j + 1;
                    }
                }
            }
            let marked_cls = matches!(st.class.as_str(), "motorway" | "trunk" | "primary" | "secondary" | "tertiary" | "unclassified" | "link") || st.class.ends_with("_link");
            if marked_cls && !at.is_empty() {
                let n_lanes = st.lanes.unwrap_or_else(|| {
                    let w_tot = hw0 + hw1;
                    if oneway && w_tot >= 6.4 {
                        (w_tot / 3.4).round() as u32
                    } else if !oneway && matches!(st.class.as_str(), "motorway" | "trunk" | "primary" | "secondary") && w_tot >= 12.0 {
                        ((w_tot / 3.4).round() as u32).max(4)
                    } else {
                        0
                    }
                });
                let mut want_offs = vec![];
                if oneway && n_lanes >= 2 {
                    let lw = (hw0 + hw1) / n_lanes as f64;
                    if (2.4..=5.0).contains(&lw) {
                        for idx in 1..n_lanes {
                            let o = -hw1 + idx as f64 * lw;
                            if o > -hw1 + 1.1 && o < hw0 - 1.1 {
                                want_offs.push(o);
                            }
                        }
                    }
                } else if !oneway && n_lanes >= 4 {
                    let n_each = n_lanes / 2;
                    let c_off = obs_offsets.iter().find(|(k, _, _)| k == "centre").map(|x| x.1).unwrap_or(0.0);
                    let lw0 = (hw0 - c_off) / n_each as f64;
                    let lw1 = (hw1 + c_off) / n_each as f64;
                    if (2.4..=5.0).contains(&lw0) {
                        for idx in 1..n_each {
                            let o = c_off + idx as f64 * lw0;
                            if o < hw0 - 1.1 {
                                want_offs.push(o);
                            }
                        }
                    }
                    if (2.4..=5.0).contains(&lw1) {
                        for idx in 1..n_each {
                            let o = c_off - idx as f64 * lw1;
                            if o > -hw1 + 1.1 {
                                want_offs.push(o);
                            }
                        }
                    }
                }
                let lane_dash = obs_offsets
                    .iter()
                    .find_map(|(k, _, d)| (k == "lane").then_some(*d).flatten())
                    .unwrap_or([3.0, 6.0]);
                for o in want_offs {
                    if obs_offsets.iter().any(|(k, xo, _)| (k == "lane" || k == "centre") && (*xo - o).abs() <= 1.2) {
                        continue;
                    }
                    let mut i = 0;
                    while i < at.len() {
                        while i < at.len() && hid[i] {
                            i += 1;
                        }
                        let mut j = i;
                        while j < at.len() && !hid[j] {
                            j += 1;
                        }
                        if j - i >= 2 {
                            let pts: Vec<P> = (i..j).map(|k| {
                                let (p, t) = gx::along(&e.pts, at[k]);
                                gx::add(p, gx::mul(gx::perp(t), o))
                            }).collect();
                            let mut seg_start = 0usize;
                            while seg_start < pts.len() {
                                while seg_start < pts.len() && !geo::Contains::contains(&w.net.carriage, &geo::Point(pts[seg_start])) {
                                    seg_start += 1;
                                }
                                let mut seg_end = seg_start;
                                while seg_end < pts.len() && geo::Contains::contains(&w.net.carriage, &geo::Point(pts[seg_end])) {
                                    seg_end += 1;
                                }
                                if seg_end - seg_start >= 2 {
                                    local_out.push(ObservedMarking {
                                        kind: "lane".into(),
                                        line: gx::line_of(&pts[seg_start..seg_end]),
                                        width: Some(0.12),
                                        dash: Some(lane_dash),
                                        color: Some("white".into()),
                                        source: "inferred_lanes".into(),
                                        attrs: Default::default(),
                                    });
                                }
                                seg_start = seg_end;
                            }
                        }
                        i = j;
                    }
                }
            }
            (local_out, yellow_n, white_n, edges_read)
        })
        .collect();
    let (mut yellow_n, mut white_n, mut edges_read) = (0, 0, 0);
    for (m, yn, wn, er) in per_edge {
        out.extend(m);
        yellow_n += yn;
        white_n += wn;
        edges_read += er;
    }
    w.ledger.observe("street edges read for markings", edges_read);
    w.ledger.observe("yellow marking lines seen in the orthophoto", yellow_n);
    w.ledger.observe("white marking lines seen in the orthophoto", white_n);
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::ObservedStreet;
    use map::claims::ByKind;
    use map::ledger::Ledger;
    use observe::world::{Edge, Place};

    #[test]
    fn infers_clean_multilane_dividers_without_spurious_yellow() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 80.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        let pts = vec![P { x: 0.0, y: -60.0 }, P { x: 0.0, y: 60.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "primary".into(), lanes: Some(4), oneway: Some(false), line: gx::line_of(&pts), half: [Some(7.0), Some(7.0)], ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: pts.clone(), hw: [Some(7.0), Some(7.0)], verge: [None; 2], walk: [None; 2], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.carriage = gx::strip(&pts, 7.0, 7.0);
        let d: crate::marking::Def = w.def("marking").unwrap();
        let warm_concrete = |_: P| Some([138.0, 134.0, 120.0]);
        let mut out = vec![];
        run(&mut w, &d.lines, &warm_concrete, 0.2, &mut out);
        assert!(out.iter().all(|m| m.color.as_deref() != Some("yellow")));
        let lane_lines: Vec<_> = out.iter().filter(|m| m.kind == "lane").collect();
        assert_eq!(lane_lines.len(), 2);
        assert!(lane_lines.iter().all(|m| m.dash.is_some()));
    }

    #[test]
    fn faded_yellow_centre_is_not_misclassified_as_white() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 80.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        let pts = vec![P { x: 0.0, y: -60.0 }, P { x: 0.0, y: 60.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "primary".into(), lanes: Some(2), oneway: Some(false), line: gx::line_of(&pts), half: [Some(4.0), Some(4.0)], ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: pts.clone(), hw: [Some(4.0), Some(4.0)], verge: [None; 2], walk: [None; 2], bridge: false, kerb_seen: [false; 2], curbed: None, shared: false, walk_line: [None; 2] });
        w.net.carriage = gx::strip(&pts, 4.0, 4.0);
        let d: crate::marking::Def = w.def("marking").unwrap();
        let faded_yellow = |p: P| {
            if p.x.abs() <= 0.12 {
                Some([155.0, 144.0, 122.0])
            } else {
                Some([78.0, 78.0, 78.0])
            }
        };
        let mut out = vec![];
        run(&mut w, &d.lines, &faded_yellow, 0.2, &mut out);
        let centres: Vec<_> = out.iter().filter(|m| m.kind == "centre").collect();
        assert!(!centres.is_empty());
        assert!(centres.iter().all(|m| m.color.as_deref() == Some("yellow")));
    }
}
