//! Road markings seen in the orthophoto. At stations along each street edge, the carriageway is
//! read across for thin painted runs: yellow (red and green well above blue) or white (much
//! brighter than the carriageway around it, with little colour). Runs are followed from station to
//! station: a run continues the line of its colour nearest in offset, within a pixel plus the
//! drift a mapped centreline has from the paint; a line ends where paint is missing longer than a
//! broken line's gap over stations where the ground is seen (stations under crowns do not count:
//! a line runs on under a tree, and that stretch is drawn as inferred). A followed line long
//! enough and painted on enough of its stations is a marking, drawn along the paint's own
//! (smoothed) offset. Its colour and width are the runs', and whether it is solid or dashed (with
//! its dash and gap) comes from how the paint runs along it. A line near the carriageway's edge is
//! an edge line, one near its middle a centre line, others lane lines, whatever their colour
//! (colour conventions differ by country). A street stating it has no lane markings is not read.

use map::gx::{self, P};
use map::schema::Marking;
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub image: String,
    pub step: f64,
    pub end_skip: f64,
    /// a station within another street's carriageway plus this, with streets on both sides, is in
    /// a junction and not read
    pub junction_margin: f64,
    /// an edge meeting another at an end, turning less than this (degrees), continues it
    pub continue_turn: f64,
    pub across: f64,
    /// painted runs this wide (m) count; wider ones are patches, crossings or cars
    pub run_width: [f64; 2],
    /// yellow: (r + g) / 2 - b above the station's carriageway median by this
    pub yellow_step: f64,
    /// white: brighter than the station's carriageway median by this, and r, g, b within `white_spread`
    pub white_step: f64,
    pub white_spread: f64,
    /// how far (m per m along) the paint's offset may wander from a mapped centreline between two
    /// stations with paint, on top of a pixel of the image
    pub drift: f64,
    /// a line ends where it shows no paint for longer than this (m)
    pub max_gap: f64,
    /// a marking line spans this many stations and has paint on this share of them
    pub min_share: f64,
    pub min_stations: usize,
    /// solid when paint covers this share of stations along the line, or its runs are irregular
    pub solid_share: f64,
    /// dashed needs this many dashes and gaps, each of lengths varying by at most this share
    pub min_cycles: usize,
    pub max_cv: f64,
    /// lines this close to the carriageway's edge are edge lines
    pub edge_reach: f64,
    /// lines this close to the carriageway's middle are centre lines (others are lane lines)
    pub centre_reach: f64,
    /// cover classes hiding the ground (crowns): a station mostly under them is not read
    pub hidden: String,
    pub probes: usize,
    /// a street whose `lane_markings` attribute matches this has none
    pub no_markings: String,
}

/// whether two edges are one street split: they share an end and run on, turning at most acos(lim)
fn continues(a: &observe::world::Edge, b: &observe::world::Edge, lim: f64) -> bool {
    let ends = |e: &observe::world::Edge| -> [(P, P); 2] {
        let n = e.pts.len();
        [(e.pts[0], gx::norm(gx::sub(e.pts[0], e.pts[1]))), (e.pts[n - 1], gx::norm(gx::sub(e.pts[n - 1], e.pts[n - 2])))]
    };
    for (pa, da) in ends(a) {
        for (pb, db) in ends(b) {
            // ends meet, and the outward directions are opposite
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

pub fn run(w: &mut World, d: &Def, rgb: &(dyn Fn(P) -> Option<[f64; 3]> + Sync), pixel: f64, out: &mut Vec<Marking>) {
    use rayon::prelude::*;
    let cont_cos = d.continue_turn.to_radians().cos();
    let hidden_at = |p: P| w.cover.as_ref().and_then(|c| c.at(p)).is_some_and(|k| map::claims::matches(Some(k), &d.hidden));
    // centrelines of every edge, to tell junctions: a station is in a junction when another
    // street's carriageway (centreline within its half-width) covers it
    let mut centre = gx::SegIndex::new();
    for (i, e) in w.net.edges.iter().enumerate() {
        centre.add_line(&e.pts, i);
    }
    let edges = &w.net.edges;
    let reach = edges.iter().map(|e| e.hw[0].max(e.hw[1])).fold(0.0, f64::max);
    let per_edge: Vec<(Vec<Marking>, usize, usize, usize, usize)> = edges
        .par_iter()
        .enumerate()
        .map(|(ei, e)| {
            let mut local_out = vec![];
            let (mut yellow_n, mut white_n, mut edges_read, mut hidden_n) = (0, 0, 0, 0);
            let total = gx::length(&e.pts);
            // a street with no traffic lanes has no lane paint
            if e.shared || total < 2.0 * d.end_skip + d.step * d.min_stations as f64 || w.map.streets[e.street].attrs.get("lane_markings").is_some_and(|v| map::claims::matches(Some(v), &d.no_markings)) {
                return (local_out, 0, 0, 0, 0);
            }
        // per station: painted runs (offset, width, paint)
        let mut stations: Vec<Vec<(f64, f64, Paint)>> = vec![];
        let mut at: Vec<f64> = vec![];
        // per station: hidden under crowns, and the seen length up to it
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
            // a junction is where streets come in from both sides (paint runs on past a street
            // meeting from one side, as at a T)
            let mut sides = [false; 2];
            let n0 = gx::perp(t);
            for j in centre.tags_near(p, reach + d.junction_margin) {
                let o = &edges[j];
                if j == ei || gx::line_dist(p, &o.pts) > o.hw[0].max(o.hw[1]) + d.junction_margin || continues(e, o, cont_cos) {
                    continue;
                }
                for q in [o.pts[0], o.pts[o.pts.len() - 1]] {
                    let side = gx::sub(q, p).x * n0.x + gx::sub(q, p).y * n0.y;
                    if side.abs() > d.junction_margin {
                        sides[(side > 0.0) as usize] = true;
                    }
                }
            }
            let in_junction = sides[0] && sides[1];
            if in_junction {
                continue;
            }
            let n = gx::perp(t);
            let lo = -e.hw[1];
            let hi = e.hw[0];
            let k = ((hi - lo) / d.across).floor() as usize;
            // a few points across tell whether crowns hide the station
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
            let class = |c: &[f64; 3]| -> Option<Paint> {
                let l = super::luma(c);
                if l >= base + d.white_step && c.iter().cloned().fold(f64::MIN, f64::max) - c.iter().cloned().fold(f64::MAX, f64::min) <= d.white_spread {
                    Some(Paint::White)
                } else if yel(c) >= ybase + d.yellow_step {
                    Some(Paint::Yellow)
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
                return (local_out, 0, 0, 0, 0);
            }
        edges_read += 1;
        // follow each colour's runs along the street
        for paint in [Paint::Yellow, Paint::White] {
            // lines as (station, offset, width) hits
            let mut open: Vec<Vec<(usize, f64, f64)>> = vec![];
            let mut lines: Vec<Vec<(usize, f64, f64)>> = vec![];
            for (si, st) in stations.iter().enumerate() {
                // a gap counts the stations where the ground is seen
                let (ended, kept): (Vec<_>, Vec<_>) = open.into_iter().partition(|l| seen_at[si] - seen_at[l[l.len() - 1].0] > d.max_gap);
                lines.extend(ended);
                open = kept;
                let mut taken = vec![false; open.len()];
                for &(o, wd, pt) in st {
                    if pt != paint {
                        continue;
                    }
                    let near = (0..open.len())
                        .filter(|&k| !taken[k])
                        .map(|k| {
                            let last = open[k][open[k].len() - 1];
                            (k, (o - last.1).abs(), pixel + d.drift * (at[si] - at[last.0]))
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
                // stations under crowns are neither paint nor its absence
                let span = (first..=last).filter(|i| !hid[*i]).count();
                if span < d.min_stations || (hits.len() as f64) < d.min_share * span as f64 {
                    continue;
                }
                let cover = hits.len() as f64 / span as f64;
                let mut widths: Vec<f64> = hits.iter().map(|h| h.2).collect();
                widths.sort_by(|a, b| a.total_cmp(b));
                let width = widths[widths.len() / 2];
                let painted: Vec<bool> = (first..=last).filter(|i| !hid[*i]).map(|i| hits.iter().any(|h| h.0 == i)).collect();
                let dash = {
                    // dashed when painted and bare runs repeat regularly; a solid line worn in
                    // places has irregular gaps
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
                    let cv = |v: &[usize]| -> f64 {
                        let m = v.iter().sum::<usize>() as f64 / v.len().max(1) as f64;
                        (v.iter().map(|x| (*x as f64 - m).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt() / m.max(1e-9)
                    };
                    let regular = on.len() >= d.min_cycles && off.len() >= d.min_cycles && cv(&on) <= d.max_cv && cv(&off) <= d.max_cv;
                    if cover >= d.solid_share || !regular {
                        [0.0, 0.0]
                    } else {
                        let med = |v: &mut Vec<usize>| { v.sort(); v[v.len() / 2] as f64 * d.step };
                        [med(&mut on), med(&mut off)]
                    }
                };
                // the paint's offset at each station: the median of the hits within half a gap
                let offset_at = |i: usize| -> f64 {
                    let mut os: Vec<f64> = hits.iter().filter(|h| (at[h.0] - at[i]).abs() <= d.max_gap / 2.0).map(|h| h.1).collect();
                    if os.is_empty() {
                        // under a long stretch of crowns: the nearest paint's offset
                        return hits.iter().min_by(|a, b| (at[a.0] - at[i]).abs().total_cmp(&(at[b.0] - at[i]).abs())).map(|h| h.1).unwrap_or(0.0);
                    }
                    os.sort_by(|a, b| a.total_cmp(b));
                    os[os.len() / 2]
                };
                let mut all: Vec<f64> = hits.iter().map(|h| h.1).collect();
                all.sort_by(|a, b| a.total_cmp(b));
                let o = all[all.len() / 2];
                // the kind from where the line runs, not its colour: what a colour means differs by
                // country (yellow divides traffic in North America, marks kerbside restrictions in
                // much of Europe, and the edge in others)
                let kind = if (o - e.hw[0]).abs() <= d.edge_reach || (o + e.hw[1]).abs() <= d.edge_reach {
                    "edge"
                } else if o.abs() <= d.centre_reach {
                    "centre"
                } else {
                    "lane"
                };
                match paint {
                    Paint::Yellow => yellow_n += 1,
                    Paint::White => white_n += 1,
                }
                // the line in pieces: where the ground is seen (observed) and under crowns (inferred)
                let mut i = first;
                while i <= last {
                    let h = hid[i];
                    let mut j = i;
                    while j < last && hid[j + 1] == h {
                        j += 1;
                    }
                    // pieces join at their shared station
                    let (a, b) = (if i > first { i - 1 } else { i }, j);
                    let inner: Vec<P> = (a..=b).map(|k| { let (p, t) = gx::along(&e.pts, at[k]); gx::add(p, gx::mul(gx::perp(t), offset_at(k))) }).collect();
                    if inner.len() >= 2 {
                        hidden_n += h as usize;
                        local_out.push(Marking { kind: kind.into(), line: gx::line_of(&inner), width, dash, color: if paint == Paint::Yellow { "yellow".into() } else { "white".into() }, inferred: h, filled_by: String::new(), attrs: Default::default() });
                    }
                    i = j + 1;
                }
            }
        }
        (local_out, yellow_n, white_n, edges_read, hidden_n)
    })
    .collect();
    let (mut yellow_n, mut white_n, mut edges_read, mut hidden_n) = (0, 0, 0, 0);
    for (m, yn, wn, er, hn) in per_edge {
        out.extend(m);
        yellow_n += yn;
        white_n += wn;
        edges_read += er;
        hidden_n += hn;
    }
    w.ledger.observe("street edges read for markings", edges_read);
    w.ledger.infer("marking line pieces continued under crowns", hidden_n);
    w.ledger.observe("yellow marking lines seen in the orthophoto", yellow_n);
    w.ledger.observe("white marking lines seen in the orthophoto", white_n);
}
