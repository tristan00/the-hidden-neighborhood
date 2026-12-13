//! Street cross-sections measured in the imagery. Across each street edge, at stations along it,
//! the aerial cover is read outward on each side: carriageway pavement from the centre is the
//! carriageway, unless the run's brightness steps up near its outer end: a brighter band of sidewalk
//! width there is a sidewalk against the curb (concrete beside asphalt); otherwise open ground is the
//! verge, then a paved band of sidewalk width is the sidewalk. Stations where a
//! crown or roof hides the ground are not read. Where enough stations agree, the measured values
//! replace the guessed ones (a stated tag is kept, and a disagreement is logged). Where both sides
//! are measured and add up to a stated width, the width stands where the imagery puts it (a mapped
//! centreline is often off the middle of the carriageway).

use crate::core::gx;
use crate::core::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// classes of pavement
    paved: Vec<String>,
    /// cover layer of brightness, and the least step up (in its units) from carriageway to a sidewalk against it
    brightness: String,
    min_step: f64,
    /// classes of carriageway pavement and of a sidewalk against the curb (where the cover splits them)
    carriage_class: String,
    walk_class: String,
    /// ground a paved run may legitimately end at; any other class hides the ground
    open: Vec<String>,
    /// classes that hide the ground but may stand in a verge (crowns): read past, never a "no sidewalk" vote
    hiding: Vec<String>,
    step: f64,
    /// stations this close to an end of the edge are inside a junction: not read
    end_skip: f64,
    max_out: f64,
    half_valid: [f64; 2],
    walk_valid: [f64; 2],
    /// open ground this wide beside the carriageway with no pavement means no sidewalk here
    absent_reach: f64,
    min_stations: usize,
    /// a side has a sidewalk when this share of its votes saw one, none when this share saw none
    decide_share: f64,
    /// a stated width differing from the imagery by more than this is logged
    conflict_m: f64,
    /// a carriageway is at most this much wider (m, per side) than its lanes: parking and turn
    /// lanes; a paved run reaching further is a lot or forecourt beside the street, not read
    max_extra: f64,
    /// ends of edges this close (m) are joined: an unmeasured edge takes the measured profile of
    /// the nearest edge of the same street (name and class) it continues into
    join_m: f64,
}

#[derive(Default)]
struct Side {
    half: Vec<f64>,
    walk: Vec<(f64, f64)>,
    none: usize,
    read: usize,
}

/// the first place outward where a paved run's brightness steps up by `min_step` over the
/// carriageway inside it and stays up for at least a sidewalk's width: the carriageway ends there.
/// Returns (carriageway cells, sidewalk cells if the bright band is no wider than a sidewalk; a
/// wider one is a bright lot or forecourt starting at the curb).
fn step_split(lum: &[Option<f64>], dr: f64, d: &Def) -> Option<(usize, Option<usize>)> {
    let k0 = ((d.half_valid[0] / dr).ceil() as usize).max(1);
    let (wmin, wmax) = ((d.walk_valid[0] / dr).ceil() as usize, (d.walk_valid[1] / dr).floor() as usize);
    let mut sum = 0.0;
    for k in 0..lum.len() {
        let v = lum[k]?;
        if k >= k0 {
            let inner = sum / k as f64;
            let run = lum[k..].iter().take_while(|x| x.is_some_and(|x| x >= inner + d.min_step / 2.0)).count();
            if run >= wmin {
                let mb = lum[k..k + run].iter().map(|x| x.unwrap()).sum::<f64>() / run as f64;
                if mb - inner >= d.min_step {
                    return Some((k, (run <= wmax).then_some(run)));
                }
            }
        }
        sum += v;
    }
    None
}

/// the first place outward where the carriageway's class gives way to the sidewalk's class for at
/// least a sidewalk's width, after carriageway class up to there: (carriageway cells, sidewalk cells
/// if the band is no wider than a sidewalk)
fn class_split(cls: &[bool], carriage: &[bool], dr: f64, d: &Def) -> Option<(usize, Option<usize>)> {
    let k0 = ((d.half_valid[0] / dr).ceil() as usize).max(1);
    let (wmin, wmax) = ((d.walk_valid[0] / dr).ceil() as usize, (d.walk_valid[1] / dr).floor() as usize);
    for k in k0..cls.len() {
        if !cls[k] {
            continue;
        }
        if carriage[..k].iter().filter(|x| **x).count() * 2 < k {
            return None;
        }
        let run = cls[k..].iter().take_while(|x| **x).count();
        return (run >= wmin).then_some((k, (run <= wmax).then_some(run)));
    }
    None
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("street_profile")?;
    let Some(cov) = w.cover.clone() else {
        w.ledger.gap("street cross-sections from imagery", "no aerial cover here");
        return Ok(());
    };
    let is = |p: gx::P, set: &[String]| cov.at(p).is_some_and(|c| set.iter().any(|x| x == c));
    let dr = cov.cell;
    let (mut widths, mut walks, mut nones, mut conflicts, mut capped, mut rejected, mut moved) = (0, 0, 0, 0, 0, 0, 0);
    // per edge and side: carriageway width measured here, sidewalk and verge decided here
    let ne = w.net.edges.len();
    let mut got_w = vec![[false; 2]; ne];
    let mut got_p = vec![[false; 2]; ne];
    for ei in 0..w.net.edges.len() {
        let e = &w.net.edges[ei];
        let total = gx::length(&e.pts);
        if total < 2.0 * d.end_skip + d.step {
            continue;
        }
        let mut sides = [Side::default(), Side::default()];
        let mut s = d.end_skip;
        while s <= total - d.end_skip {
            let (p, t) = gx::along(&e.pts, s);
            s += d.step;
            if !w.in_bounds(p) || !is(p, &d.paved) {
                continue;
            }
            for (k, side) in sides.iter_mut().enumerate() {
                let n = if k == 0 { gx::perp(t) } else { gx::mul(gx::perp(t), -1.0) };
                let at = |x: f64| gx::add(p, gx::mul(n, x));
                let mut x = 0.0;
                let mut lum = vec![];
                let (mut wc, mut cc) = (vec![], vec![]);
                while x < d.max_out && is(at(x), &d.paved) {
                    lum.push(cov.layer(&d.brightness, at(x)).map(|v| v as f64));
                    wc.push(cov.at(at(x)).is_some_and(|c| c == d.walk_class));
                    cc.push(cov.at(at(x)).is_some_and(|c| c == d.carriage_class));
                    x += dr;
                }
                // a step up in brightness: a sidewalk against the curb
                let reach = e.min_hw + d.max_extra;
                if let Some((k, wk)) = step_split(&lum, dr, &d).or_else(|| class_split(&wc, &cc, dr, &d)) {
                    if k as f64 * dr > reach {
                        continue;
                    }
                    side.read += 1;
                    side.half.push(k as f64 * dr);
                    if let Some(wk) = wk {
                        side.walk.push((0.0, wk as f64 * dr));
                    }
                    continue;
                }
                let half = x;
                // the carriageway ends at open ground; pavement running under a crown ends where the
                // ground is hidden, which is not its edge
                if x >= d.max_out || half > reach || !(is(at(x), &d.open) || is(at(x), &d.hiding)) {
                    continue;
                }
                side.read += 1;
                side.half.push(half);
                let mut hidden = false;
                while x < d.max_out && (is(at(x), &d.open) || is(at(x), &d.hiding)) {
                    hidden |= is(at(x), &d.hiding);
                    x += dr;
                }
                let verge_end = x;
                if verge_end - half >= d.absent_reach {
                    if !hidden {
                        side.none += 1;
                    }
                    continue;
                }
                if !is(at(x), &d.paved) {
                    continue;
                }
                while x < d.max_out && is(at(x), &d.paved) {
                    x += dr;
                }
                let walk = x - verge_end;
                if walk >= d.walk_valid[0] && walk <= d.walk_valid[1] {
                    side.walk.push((verge_end - half, walk));
                }
            }
        }
        let st = &mut w.map.streets[e.street];
        let e = &mut w.net.edges[ei];
        // the carriageway's half-width measured on each side
        let mut meas = [None, None];
        for (k, side) in sides.iter_mut().enumerate() {
            if side.read < d.min_stations {
                continue;
            }
            let mut half = median(&mut side.half);
            // a median outside the plausible range is no measurement (the guess stands)
            if half < d.half_valid[0] || half > d.half_valid[1] {
                rejected += 1;
                continue;
            }
            // a mapped sidewalk line beside the street: the carriageway ends before its inner edge
            // (pavement read past it is the sidewalk and whatever lies beyond)
            if let Some(o) = e.walk_line[k] {
                let inner = o - e.walk[k] / 2.0;
                if half > inner && inner >= d.half_valid[0] {
                    half = inner;
                    capped += 1;
                }
            }
            meas[k] = Some(half);
        }
        // a stated width the imagery measures across both sides: it stands where the imagery puts it
        let placed = !e.width_inferred && matches!(meas, [Some(a), Some(b)] if ((a + b) - (e.hw[0] + e.hw[1])).abs() <= d.conflict_m);
        for (k, side) in sides.iter_mut().enumerate() {
            let name = if k == 0 { "left" } else { "right" };
            if side.read < d.min_stations {
                continue;
            }
            let Some(half) = meas[k] else { continue };
            if e.width_inferred || placed {
                if placed && (e.hw[k] - half).abs() > d.conflict_m {
                    moved += 1;
                }
                e.hw[k] = half;
                widths += 1;
                got_w[ei][k] = true;
            } else if (e.hw[k] - half).abs() > d.conflict_m {
                w.ledger.conflicts.push(format!("street {} ({}) {name}: stated half-width {:.1} m, imagery {:.1} m; the stated value is kept", st.id, st.name, e.hw[k], half));
                conflicts += 1;
            }
            let guessed_walk = st.inferred.iter().any(|x| *x == format!("sidewalk_{name}"));
            let guessed_verge = st.inferred.iter().any(|x| *x == format!("verge_{name}"));
            // decided among the stations that voted (a sidewalk seen, or open ground seen where one would be)
            let votes = side.walk.len() + side.none;
            let share_yes = if votes >= d.min_stations { side.walk.len() as f64 / votes as f64 } else { 0.0 };
            let share_no = if votes >= d.min_stations { side.none as f64 / votes as f64 } else { 0.0 };
            if guessed_walk && share_yes >= d.decide_share {
                let mut vs: Vec<f64> = side.walk.iter().map(|x| x.0).collect();
                let mut ws: Vec<f64> = side.walk.iter().map(|x| x.1).collect();
                e.walk[k] = median(&mut ws);
                e.verge[k] = median(&mut vs);
                st.inferred.retain(|x| *x != format!("sidewalk_{name}") && *x != format!("verge_{name}"));
                walks += 1;
                got_p[ei][k] = true;
            } else if guessed_walk && share_no >= d.decide_share {
                e.walk[k] = 0.0;
                e.verge[k] = 0.0;
                st.inferred.retain(|x| *x != format!("sidewalk_{name}") && *x != format!("verge_{name}"));
                nones += 1;
                got_p[ei][k] = true;
            } else if let Some(o) = e.walk_line[k] {
                // the sidewalk line places the sidewalk: the verge is what lies between
                e.verge[k] = (o - e.walk[k] / 2.0 - e.hw[k]).max(0.0);
            } else if guessed_verge && e.walk[k] > 0.0 && share_yes >= d.decide_share {
                let mut vs: Vec<f64> = side.walk.iter().map(|x| x.0).collect();
                e.verge[k] = median(&mut vs);
                st.inferred.retain(|x| *x != format!("verge_{name}"));
                got_p[ei][k] = true;
            }
        }
        if e.width_inferred && sides.iter().all(|s| s.read >= d.min_stations) {
            e.width_inferred = false;
            st.inferred.retain(|x| x != "width");
        }
        st.half = e.hw;
        st.verge = e.verge;
        st.sidewalk = e.walk;
    }
    // edges too short to measure take the profile of the street they continue: the nearest measured
    // edge of the same name and class through joined ends (sides swapped where it runs the other way)
    let ends = |e: &crate::core::world::Edge| (e.pts[0], *e.pts.last().unwrap());
    let same = |a: usize, b: usize| {
        let (sa, sb) = (&w.map.streets[w.net.edges[a].street], &w.map.streets[w.net.edges[b].street]);
        !sa.name.is_empty() && sa.name == sb.name && sa.class == sb.class
    };
    let joined = |a: usize, b: usize| -> Option<bool> {
        // Some(flipped): b continues a, running the other way when flipped
        let ((a0, a1), (b0, b1)) = (ends(&w.net.edges[a]), ends(&w.net.edges[b]));
        let j = |p: gx::P, q: gx::P| gx::dist(p, q) <= d.join_m;
        if j(a1, b0) || j(a0, b1) {
            Some(false)
        } else if j(a1, b1) || j(a0, b0) {
            Some(true)
        } else {
            None
        }
    };
    let mut copied_w = 0;
    let mut copied_p = 0;
    let mut updates: Vec<(usize, usize, Option<f64>, Option<(f64, f64)>)> = vec![];
    for ei in 0..ne {
        for k in 0..2 {
            let need_w = !got_w[ei][k] && w.net.edges[ei].width_inferred;
            let need_p = !got_p[ei][k] && {
                let name = if k == 0 { "left" } else { "right" };
                let st = &w.map.streets[w.net.edges[ei].street];
                st.inferred.iter().any(|x| *x == format!("sidewalk_{name}") || *x == format!("verge_{name}"))
            };
            if !need_w && !need_p {
                continue;
            }
            // breadth-first along the street, carrying which side of each edge is side k of this one
            let mut seen = vec![false; ne];
            seen[ei] = true;
            let mut q = std::collections::VecDeque::from([(ei, k)]);
            let (mut fw, mut fp) = (None, None);
            while let Some((a, ka)) = q.pop_front() {
                if need_w && fw.is_none() && a != ei && got_w[a][ka] {
                    fw = Some(w.net.edges[a].hw[ka]);
                }
                if need_p && fp.is_none() && a != ei && got_p[a][ka] {
                    fp = Some((w.net.edges[a].verge[ka], w.net.edges[a].walk[ka]));
                }
                if (fw.is_some() || !need_w) && (fp.is_some() || !need_p) {
                    break;
                }
                for b in 0..ne {
                    if seen[b] || !same(a, b) {
                        continue;
                    }
                    if let Some(flip) = joined(a, b) {
                        seen[b] = true;
                        q.push_back((b, if flip { 1 - ka } else { ka }));
                    }
                }
            }
            if fw.is_some() || fp.is_some() {
                updates.push((ei, k, fw, fp));
            }
        }
    }
    // an edge whose both sides took a measured width no longer has a guessed one
    let both_w: Vec<usize> = (0..ne).filter(|&ei| (0..2).all(|k| got_w[ei][k] || updates.iter().any(|u| u.0 == ei && u.1 == k && u.2.is_some()))).collect();
    for (ei, k, fw, fp) in updates {
        let name = if k == 0 { "left" } else { "right" };
        let e = &mut w.net.edges[ei];
        let st = &mut w.map.streets[e.street];
        if let Some(h) = fw {
            e.hw[k] = h;
            copied_w += 1;
            if !st.inferred.iter().any(|x| x == "width_from_continuing_street") {
                st.inferred.push("width_from_continuing_street".into());
            }
            if both_w.contains(&ei) {
                st.inferred.retain(|x| x != "width");
                e.width_inferred = false;
            }
        }
        if let Some((v, wk)) = fp {
            e.verge[k] = v;
            e.walk[k] = wk;
            copied_p += 1;
            st.inferred.retain(|x| *x != format!("sidewalk_{name}") && *x != format!("verge_{name}"));
            st.inferred.push(format!("profile_{name}_from_continuing_street"));
        }
        st.half = e.hw;
        st.verge = e.verge;
        st.sidewalk = e.walk;
    }
    w.ledger.infer("street sides given the measured width of the street they continue", copied_w);
    w.ledger.infer("street sides given the measured sidewalk and verge of the street they continue", copied_p);
    w.ledger.observe("street sides whose measured carriageway width was outside the plausible range (guess kept)", rejected);
    w.ledger.observe("street sides whose carriageway width was measured in the imagery", widths);
    w.ledger.observe("street sides with a sidewalk seen in the imagery", walks);
    w.ledger.observe("street sides seen in the imagery to have no sidewalk", nones);
    w.ledger.observe("stated street widths the imagery disagrees with", conflicts);
    w.ledger.observe("street sides of a stated width the imagery moves by more than the conflict margin", moved);
    w.ledger.observe("street sides whose imagery width was cut back to a mapped sidewalk line", capped);
    Ok(())
}
