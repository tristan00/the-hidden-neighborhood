//! Road markings seen in the orthophoto. At stations along each street edge, the carriageway is
//! read across for thin painted runs: yellow (red and green well above blue) or white (much
//! brighter than the carriageway around it, with little colour). Runs are followed from station to
//! station: a run continues the line of its colour nearest in offset, within a pixel plus the
//! drift a mapped centreline has from the paint; a line ends where paint is missing longer than a
//! broken line's gap. A followed line long enough and painted on enough of its stations is a
//! marking, drawn along the paint's own (smoothed) offset. Its colour and width are the runs', and
//! whether it is solid or dashed (with its dash and gap) comes from how the paint runs along it. A line near the
//! carriageway's edge is an edge line, one near its middle a centre line, others lane lines, whatever
//! their colour (colour conventions differ by country).

use map::gx::{self, P};
use map::schema::Marking;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    image: String,
    step: f64,
    end_skip: f64,
    /// a station within another street's carriageway plus this, with streets on both sides, is in
    /// a junction and not read
    junction_margin: f64,
    /// an edge meeting another at an end, turning less than this (degrees), continues it
    continue_turn: f64,
    across: f64,
    /// painted runs this wide (m) count; wider ones are patches, crossings or cars
    run_width: [f64; 2],
    /// yellow: (r + g) / 2 - b above the station's carriageway median by this
    yellow_step: f64,
    /// white: brighter than the station's carriageway median by this, and r, g, b within `white_spread`
    white_step: f64,
    white_spread: f64,
    /// how far (m per m along) the paint's offset may wander from a mapped centreline between two
    /// stations with paint, on top of a pixel of the image
    drift: f64,
    /// a line ends where it shows no paint for longer than this (m)
    max_gap: f64,
    /// a marking line spans this many stations and has paint on this share of them
    min_share: f64,
    min_stations: usize,
    /// solid when paint covers this share of stations along the line, or its runs are irregular
    solid_share: f64,
    /// dashed needs this many dashes and gaps, each of lengths varying by at most this share
    min_cycles: usize,
    max_cv: f64,
    /// lines this close to the carriageway's edge are edge lines
    edge_reach: f64,
    /// lines this close to the carriageway's middle are centre lines (others are lane lines)
    centre_reach: f64,
    crossing: Crossing,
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

fn carriage_has(m: &geo::MultiPolygon, p: P) -> bool {
    use geo::Contains;
    m.contains(&geo::Point(p))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Crossing {
    kind: String,
    line_kind: String,
    /// attribute patterns meaning paint (any), and meaning none (any, overriding)
    marked: BTreeMap<String, String>,
    unmarked: BTreeMap<String, String>,
    /// attribute patterns meaning stripes along the traffic (zebra, ladder); others are two lines
    stripes: BTreeMap<String, String>,
    /// the crosswalk's extent along the street, its stripe and gap, and the line width of a two-line one
    width: f64,
    stripe: [f64; 2],
    line_width: f64,
    /// two crossings closer than this are one
    merge: f64,
    /// paint seen when this share of the crossing is brighter than this quantile of the street beside it
    paint_share: f64,
    beside_quantile: f64,
    /// the street beside a crossing is sampled in a band of the crossing's width centred this many widths from its middle
    beside_offset: f64,
    /// a crossing whose middle turns from paint to road this often (across the street) is striped
    stripe_changes: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Paint {
    Yellow,
    White,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("marking")?;
    let cont_cos = d.continue_turn.to_radians().cos();
    let Some(img) = w.raster(&d.image).cloned() else {
        w.ledger.gap("road markings", format!("no {} raster here", d.image));
        return Ok(());
    };
    let (Some(ri), Some(gi), Some(bi)) = (img.band("red"), img.band("green"), img.band("blue")) else {
        w.ledger.gap("road markings", format!("{} has no red, green and blue bands", d.image));
        return Ok(());
    };
    let rgb = |p: P| -> Option<[f64; 3]> { Some([img.at(ri, p)? as f64, img.at(gi, p)? as f64, img.at(bi, p)? as f64]) };
    let pixel = img.pixel_m();
    let mut out: Vec<Marking> = vec![];
    // centrelines of every edge, to tell junctions: a station is in a junction when another
    // street's carriageway (centreline within its half-width) covers it
    let mut centre = gx::SegIndex::new();
    for (i, e) in w.net.edges.iter().enumerate() {
        centre.add_line(&e.pts, i);
    }
    let edges = w.net.edges.clone();
    let reach = w.net.edges.iter().map(|e| e.hw[0].max(e.hw[1])).fold(0.0, f64::max);
    let (mut yellow_n, mut white_n, mut edges_read) = (0, 0, 0);
    for (ei, e) in edges.iter().enumerate() {
        let total = gx::length(&e.pts);
        // a street with no traffic lanes has no lane paint
        if e.shared || total < 2.0 * d.end_skip + d.step * d.min_stations as f64 {
            continue;
        }
        // per station: painted runs (offset, width, paint)
        let mut stations: Vec<Vec<(f64, f64, Paint)>> = vec![];
        let mut at: Vec<f64> = vec![];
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
            let px: Vec<Option<[f64; 3]>> = (0..=k).map(|i| rgb(gx::add(p, gx::mul(n, lo + i as f64 * d.across)))).collect();
            let yel = |c: &[f64; 3]| (c[0] + c[1]) / 2.0 - c[2];
            let mut lum: Vec<f64> = px.iter().flatten().map(|c| (c[0] + c[1] + c[2]) / 3.0).collect();
            let mut ys: Vec<f64> = px.iter().flatten().map(yel).collect();
            if lum.len() < k / 2 {
                continue;
            }
            lum.sort_by(|a, b| a.total_cmp(b));
            ys.sort_by(|a, b| a.total_cmp(b));
            let base = lum[lum.len() / 2];
            let ybase = ys[ys.len() / 2];
            let class = |c: &[f64; 3]| -> Option<Paint> {
                let l = (c[0] + c[1] + c[2]) / 3.0;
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
        }
        if stations.len() < d.min_stations {
            continue;
        }
        edges_read += 1;
        // follow each colour's runs along the street
        for paint in [Paint::Yellow, Paint::White] {
            // lines as (station, offset, width) hits
            let mut open: Vec<Vec<(usize, f64, f64)>> = vec![];
            let mut lines: Vec<Vec<(usize, f64, f64)>> = vec![];
            for (si, st) in stations.iter().enumerate() {
                let (ended, kept): (Vec<_>, Vec<_>) = open.into_iter().partition(|l| at[si] - at[l[l.len() - 1].0] > d.max_gap);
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
                let span = last - first + 1;
                if span < d.min_stations || (hits.len() as f64) < d.min_share * span as f64 {
                    continue;
                }
                let cover = hits.len() as f64 / span as f64;
                let mut widths: Vec<f64> = hits.iter().map(|h| h.2).collect();
                widths.sort_by(|a, b| a.total_cmp(b));
                let width = widths[widths.len() / 2];
                let painted: Vec<bool> = (first..=last).map(|i| hits.iter().any(|h| h.0 == i)).collect();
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
                let inner: Vec<P> = (first..=last).map(|i| { let (p, t) = gx::along(&e.pts, at[i]); gx::add(p, gx::mul(gx::perp(t), offset_at(i))) }).collect();
                match paint {
                    Paint::Yellow => yellow_n += 1,
                    Paint::White => white_n += 1,
                }
                out.push(Marking { kind: kind.into(), line: gx::line_of(&inner), width, dash, color: if paint == Paint::Yellow { "yellow".into() } else { "white".into() }, inferred: false, filled_by: String::new(), attrs: Default::default() });
            }
        }
    }
    // crosswalks where a source marks a painted crossing: across the carriageway of the street it
    // lies on, as stripes (zebra, ladder) or two lines; whether the orthophoto shows paint there is
    // recorded
    let (mut cw, mut cw_seen) = (0, 0);
    let any = |c: &map::claims::Claim, m: &BTreeMap<String, String>| m.iter().any(|(k, pat)| map::claims::matches(c.s(k), pat));
    // (point, marked, stripes)
    let mut crossings: Vec<(P, bool, bool)> = vec![];
    for c in w.facts.get(&d.crossing.kind) {
        if let Some(p) = c.point() {
            crossings.push((p, any(c, &d.crossing.marked) && !any(c, &d.crossing.unmarked), any(c, &d.crossing.stripes)));
        }
    }
    for c in w.facts.get(&d.crossing.line_kind) {
        if let Some(l) = c.line() {
            // the crossing line's middle inside a carriageway
            if let Some(pair) = l.windows(2).find(|s| carriage_has(&w.net.carriage, gx::lerp(s[0], s[1], 0.5))) {
                crossings.push((gx::lerp(pair[0], pair[1], 0.5), any(c, &d.crossing.marked) && !any(c, &d.crossing.unmarked), any(c, &d.crossing.stripes)));
            }
        }
    }
    let mut placed: Vec<P> = vec![];
    let mut stripes_read = 0;
    let mut crossings_drawn: Vec<(Vec<[f64; 2]>, P, P, P, bool, Option<bool>)> = vec![];
    for (p, marked, stripes) in crossings {
        if !w.in_bounds(p) || !marked {
            continue;
        }
        if placed.iter().any(|q| gx::dist(*q, p) < d.crossing.merge) {
            continue;
        }
        let Some(ei) = centre.tags_near(p, reach).into_iter().filter(|&j| gx::line_dist(p, &edges[j].pts) <= edges[j].hw[0].max(edges[j].hw[1])).min_by(|&a, &b| gx::line_dist(p, &edges[a].pts).total_cmp(&gx::line_dist(p, &edges[b].pts))) else { continue };
        let e = &edges[ei];
        let s = gx::line_closest(p, &e.pts).1;
        let (c0, t) = gx::along(&e.pts, s);
        let n = gx::perp(t);
        let a = gx::add(c0, gx::mul(n, -e.hw[1]));
        let b = gx::add(c0, gx::mul(n, e.hw[0]));
        // paint in the orthophoto: share of bright cells in the crossing against the street beside it
        let bright = |q: P| rgb(q).map(|c| (c[0] + c[1] + c[2]) / 3.0);
        let sample = |off: f64| -> Vec<f64> {
            let mut v = vec![];
            let k = ((e.hw[0] + e.hw[1]) / d.across).ceil() as usize;
            for i in 0..=k {
                for jj in 0..=(d.crossing.width / d.across) as usize {
                    let along = off - d.crossing.width / 2.0 + jj as f64 * d.across;
                    let (cc, tt) = gx::along(&e.pts, (s + along).clamp(0.0, gx::length(&e.pts)));
                    if let Some(l) = bright(gx::add(cc, gx::mul(gx::perp(tt), -e.hw[1] + i as f64 * d.across))) {
                        v.push(l);
                    }
                }
            }
            v
        };
        let mut beside = sample(d.crossing.width * d.crossing.beside_offset);
        beside.extend(sample(-d.crossing.width * d.crossing.beside_offset));
        beside.sort_by(|x, y| x.total_cmp(y));
        let inside = sample(0.0);
        let seen = !beside.is_empty() && !inside.is_empty() && {
            let top = beside[((beside.len() - 1) as f64 * d.crossing.beside_quantile) as usize];
            inside.iter().filter(|l| **l > top).count() as f64 / inside.len() as f64 >= d.crossing.paint_share
        };
        cw += 1;
        cw_seen += seen as usize;
        placed.push(p);
        let line = vec![gx::round_pt(a), gx::round_pt(b)];
        // the pattern a source does not state is read from the paint: along the crossing's middle,
        // stripes alternate bright and dark; two lines leave the middle unpainted
        let stated = stripes;
        let stripes = stripes || {
            let top = beside.get(((beside.len().max(1) - 1) as f64 * d.crossing.beside_quantile) as usize).copied();
            let k = ((e.hw[0] + e.hw[1]) / d.across).ceil() as usize;
            let prof: Vec<bool> = (0..=k).filter_map(|i| bright(gx::add(a, gx::mul(n, i as f64 * d.across))).zip(top).map(|(l, t)| l > t)).collect();
            let changes = prof.windows(2).filter(|w| w[0] != w[1]).count();
            let lit = prof.iter().filter(|x| **x).count() as f64 / prof.len().max(1) as f64;
            let read = seen && changes >= d.crossing.stripe_changes && lit >= d.crossing.paint_share;
            stripes_read += read as usize;
            read
        };
        // known: stated by a source, or paint seen in the imagery (striped or not)
        let known = if stated || seen { Some(stripes) } else { None };
        crossings_drawn.push((line, a, b, t, seen, known));
    }
    // a crossing whose pattern is neither stated nor seen takes the pattern most of this place's
    // known crossings have
    let (ks, kl) = crossings_drawn.iter().fold((0, 0), |(s_, l), c| match c.5 {
        Some(true) => (s_ + 1, l),
        Some(false) => (s_, l + 1),
        None => (s_, l),
    });
    let local_stripes = ks > kl;
    let unknown = crossings_drawn.iter().filter(|c| c.5.is_none()).count();
    w.ledger.infer(&format!("crosswalk patterns taken from this place's known crossings ({ks} striped, {kl} lined)"), unknown);
    for (line, a, b, t, seen, known) in crossings_drawn {
        if known.unwrap_or(local_stripes) {
            out.push(Marking { kind: "crosswalk".into(), line, width: d.crossing.width, dash: d.crossing.stripe, color: "white".into(), inferred: !seen, filled_by: String::new(), attrs: Default::default() });
        } else {
            for side in [-1.0, 1.0] {
                let o = gx::mul(t, side * (d.crossing.width - d.crossing.line_width) / 2.0);
                out.push(Marking { kind: "crosswalk".into(), line: vec![gx::round_pt(gx::add(a, o)), gx::round_pt(gx::add(b, o))], width: d.crossing.line_width, dash: [0.0, 0.0], color: "white".into(), inferred: !seen, filled_by: String::new(), attrs: Default::default() });
            }
        }
    }
    w.ledger.observe("crosswalks a source marks as painted", cw);
    w.ledger.observe("crosswalks whose stripes the orthophoto shows (no source states the pattern)", stripes_read);
    w.ledger.observe("of those, paint seen in the orthophoto", cw_seen);
    w.ledger.observe("street edges read for markings", edges_read);
    w.ledger.observe("yellow marking lines seen in the orthophoto", yellow_n);
    w.ledger.observe("white marking lines seen in the orthophoto", white_n);
    w.map.markings = out;
    Ok(())
}
