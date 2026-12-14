//! Street cross-sections observed in mapped kerbs, then measured in the imagery.
//!
//! Mapped kerbs come first: a kerb line (`barrier=kerb`) or the outline of a mapped carriageway
//! area (`area:highway` of a road class) running beside an edge is its carriageway's edge; across
//! the edge at stations, the nearest such line on each side, where enough stations agree, is the
//! observed half-width (stated: imagery and walls do not change it). A mapped sidewalk area
//! (`area:highway=footway`) beside the kerb gives the sidewalk's width and the verge before it.
//!
//! Then the imagery. A street with no traffic lanes (pedestrian, shared) is paved to its edge: its
//! half-width on each side is the paved run from its line. Across each other street edge, at stations along it,
//! the aerial cover is read outward on each side: carriageway pavement from the centre is the
//! carriageway, unless the run's brightness steps up near its outer end: a brighter band of sidewalk
//! width there is a sidewalk against the curb (concrete beside asphalt); otherwise open ground is the
//! verge, then a paved band of sidewalk width is the sidewalk. Stations where a
//! crown or roof hides the ground are not read. Where enough stations agree, the measured values
//! replace the guessed ones (a stated tag is kept, and a disagreement is logged). Where both sides
//! are measured and add up to a stated width, the width stands where the imagery puts it (a mapped
//! centreline is often off the middle of the carriageway).

use map::gx;
use observe::world::World;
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
    /// classes of carriageway pavement and of a sidewalk against the curb (where the cover splits
    /// them; alternatives by |)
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
    kerb: Kerb,
}

/// mapped kerbs and street areas
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kerb {
    /// barrier lines that are kerbs
    lines: String,
    /// kerb lines a trained model marks on the imagery (the yard model's kerb band, STR219), read
    /// where no kerb is mapped as mapped ones are
    marks: observe::marks::Marks,
    /// claim kind of mapped street areas, and their types that are carriageway or sidewalk
    area_kind: String,
    carriage_types: String,
    walk_types: String,
    /// a kerb runs within this cosine of parallel to the edge
    parallel_cos: f64,
    /// a station's reading counts when within this share of the side's median (or `agree_min` m)
    agree_share: f64,
    agree_min: f64,
    /// a mapped sidewalk area starts at most this far (m) beyond the kerb
    walk_gap: f64,
}

/// distance along the ray p + t·n to the first segment crossing it that runs within `cos` of
/// parallel to `t`, and the segment's tag; segments entering and leaving areas both count
fn first_cross(p: gx::P, n: gx::P, t: gx::P, max: f64, cos: f64, segs: &[(gx::P, gx::P, usize)], from: f64) -> Option<(f64, usize)> {
    let q = gx::add(p, gx::mul(n, max));
    segs.iter()
        .filter(|(a, b, _)| gx::dot(gx::norm(gx::sub(*b, *a)), t).abs() >= cos)
        .filter_map(|(a, b, tag)| gx::seg_cross(p, q, *a, *b).map(|(u, _)| (u * max, *tag)))
        .filter(|x| x.0 > from)
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

/// the median of readings when enough of them agree with it
fn agreed(v: &mut Vec<f64>, d: &Def) -> Option<f64> {
    if v.len() < d.min_stations {
        return None;
    }
    let m = median(v);
    let ok = v.iter().filter(|x| (**x - m).abs() <= (m * d.kerb.agree_share).max(d.kerb.agree_min)).count();
    (ok as f64 >= d.decide_share * v.len() as f64).then_some(m)
}

/// mapped kerb lines and street areas: observed half-widths, and sidewalks from sidewalk areas.
/// Returns per edge and side whether the width (and the sidewalk) was observed.
fn from_kerbs(w: &mut World, d: &Def) -> (Vec<[bool; 2]>, Vec<[bool; 2]>) {
    use map::claims::matches;
    let ne = w.net.edges.len();
    let (mut got_w, mut got_p) = (vec![[false; 2]; ne], vec![[false; 2]; ne]);
    // carriageway edges: kerb lines and carriageway area outlines (tag 0); sidewalk area outlines (tag 1)
    let mut segs: Vec<(gx::P, gx::P, usize)> = vec![];
    let mut walk_areas: Vec<geo::MultiPolygon> = vec![];
    let push_ring = |segs: &mut Vec<(gx::P, gx::P, usize)>, r: &geo::LineString, tag: usize| {
        for s in r.0.windows(2) {
            segs.push((s[0], s[1], tag));
        }
    };
    let (mut kerb_lines, mut carriage_areas) = (0, 0);
    for c in w.facts.get("barrier") {
        if matches(c.s("type"), &d.kerb.lines) {
            if let Some(l) = c.line() {
                kerb_lines += 1;
                for s in l.windows(2) {
                    segs.push((s[0], s[1], 0));
                }
            }
        }
    }
    for c in w.facts.get(&d.kerb.area_kind) {
        let Some(a) = c.area() else { continue };
        let carriage = matches(c.s("type"), &d.kerb.carriage_types);
        let walk = matches(c.s("type"), &d.kerb.walk_types);
        if !carriage && !walk {
            continue;
        }
        carriage_areas += carriage as usize;
        if walk {
            walk_areas.push(a.clone());
        }
        for p in &a.0 {
            for r in std::iter::once(p.exterior()).chain(p.interiors()) {
                push_ring(&mut segs, r, if carriage { 0 } else { 1 });
            }
        }
    }
    if kerb_lines == 0 {
        match observe::marks::marks(w, &d.kerb.marks) {
            Ok(found) => {
                w.ledger.observe("kerb lines the yard model marks", found.len());
                for (_, l, _) in found {
                    for s in l.windows(2) {
                        segs.push((s[0], s[1], 0));
                    }
                }
            }
            Err(why) => w.ledger.gap("street_profile: kerbs from imagery", why),
        }
    }
    w.ledger.observe("kerb lines mapped", kerb_lines);
    w.ledger.observe("carriageway areas mapped (area:highway)", carriage_areas);
    w.ledger.observe("sidewalk areas mapped (area:highway)", walk_areas.len());
    if segs.is_empty() {
        return (got_w, got_p);
    }
    let walks = gx::union_all(&walk_areas);
    let (mut widths, mut walks_n, mut conflicts) = (0, 0, 0);
    for ei in 0..ne {
        let e = &w.net.edges[ei];
        let total = gx::length(&e.pts);
        if total < 2.0 * d.end_skip + d.step {
            continue;
        }
        let reach = d.half_valid[1];
        let (lo, hi) = e.pts.iter().fold((gx::P { x: f64::MAX, y: f64::MAX }, gx::P { x: f64::MIN, y: f64::MIN }), |(lo, hi), p| {
            (gx::P { x: lo.x.min(p.x), y: lo.y.min(p.y) }, gx::P { x: hi.x.max(p.x), y: hi.y.max(p.y) })
        });
        let far = reach + d.max_out;
        let mine: Vec<(gx::P, gx::P, usize)> = segs
            .iter()
            .filter(|(a, b, _)| a.x.max(b.x) >= lo.x - far && a.x.min(b.x) <= hi.x + far && a.y.max(b.y) >= lo.y - far && a.y.min(b.y) <= hi.y + far)
            .copied()
            .collect();
        if !mine.iter().any(|s| s.2 == 0) {
            continue;
        }
        let kerbs: Vec<_> = mine.iter().filter(|s| s.2 == 0).copied().collect();
        let walk_segs: Vec<_> = mine.iter().filter(|s| s.2 == 1).copied().collect();
        let mut half: [Vec<f64>; 2] = [vec![], vec![]];
        let mut walk: [Vec<(f64, f64)>; 2] = [vec![], vec![]];
        let mut s = d.end_skip;
        while s <= total - d.end_skip {
            let (p, t) = gx::along(&e.pts, s);
            s += d.step;
            for k in 0..2 {
                let n = if k == 0 { gx::perp(t) } else { gx::mul(gx::perp(t), -1.0) };
                let Some((h, _)) = first_cross(p, n, t, reach, d.kerb.parallel_cos, &kerbs, 0.0) else { continue };
                half[k].push(h);
                // a sidewalk area beside the kerb: where the ray enters it and where it leaves
                if let Some((a, _)) = first_cross(p, n, t, h + d.kerb.walk_gap, d.kerb.parallel_cos, &walk_segs, h - d.kerb.walk_gap) {
                    let inside = geo::Contains::contains(&walks, &geo::Point(gx::add(p, gx::mul(n, a + gx::gd().eps_len.sqrt()))));
                    if inside {
                        if let Some((b, _)) = first_cross(p, n, t, a + d.walk_valid[1] + d.step, d.kerb.parallel_cos, &walk_segs, a + gx::gd().eps_len.sqrt()) {
                            walk[k].push(((a - h).max(0.0), b - a));
                        }
                    }
                }
            }
        }
        let st = &mut w.map.streets[e.street];
        let e = &mut w.net.edges[ei];
        for k in 0..2 {
            let name = if k == 0 { "left" } else { "right" };
            if let Some(h) = agreed(&mut half[k], d).filter(|h| *h >= d.half_valid[0] && *h <= d.half_valid[1]) {
                if !e.width_inferred && (e.hw[k] - h).abs() > d.conflict_m {
                    w.ledger.conflicts.push(format!("street {} ({}) {name}: stated half-width {:.1} m, mapped kerb {:.1} m; the kerb is kept", st.id, st.name, e.hw[k], h));
                    conflicts += 1;
                }
                e.hw[k] = h;
                e.kerb_seen[k] = true;
                got_w[ei][k] = true;
                widths += 1;
                if let Some(x) = st.inferred.iter().position(|x| x == "width") {
                    if got_w[ei][1 - k] || !e.width_inferred {
                        st.inferred.remove(x);
                    }
                }
            }
            let mut ws: Vec<f64> = walk[k].iter().map(|x| x.1).collect();
            if let Some(wk) = agreed(&mut ws, d).filter(|x| *x >= d.walk_valid[0] && *x <= d.walk_valid[1]) {
                let mut vs: Vec<f64> = walk[k].iter().map(|x| x.0).collect();
                e.walk[k] = wk;
                e.verge[k] = median(&mut vs);
                st.inferred.retain(|x| *x != format!("sidewalk_{name}") && *x != format!("verge_{name}"));
                got_p[ei][k] = true;
                walks_n += 1;
            }
        }
        if got_w[ei][0] && got_w[ei][1] {
            e.width_inferred = false;
        }
        if got_w[ei][0] || got_w[ei][1] {
            e.width_stated = !e.width_inferred;
        }
        st.half = e.hw;
        st.verge = e.verge;
        st.sidewalk = e.walk;
    }
    w.ledger.observe("street sides whose carriageway edge is a mapped kerb or carriageway area", widths);
    w.ledger.observe("street sides whose sidewalk is a mapped sidewalk area", walks_n);
    w.ledger.observe("stated street widths a mapped kerb disagrees with (the kerb kept)", conflicts);
    (got_w, got_p)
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
    // mapped kerbs first: what they show is observed and the imagery does not change it
    let (kerb_w, kerb_p) = from_kerbs(w, &d);
    let Some(cov) = w.cover.clone() else {
        w.ledger.gap("street cross-sections from imagery", "no aerial cover here");
        return Ok(());
    };
    let is = |p: gx::P, set: &[String]| cov.at(p).is_some_and(|c| set.iter().any(|x| x == c));
    let dr = cov.cell;
    let (mut widths, mut walks, mut nones, mut conflicts, mut capped, mut rejected, mut moved) = (0, 0, 0, 0, 0, 0, 0);
    // per edge and side: carriageway width measured here, sidewalk and verge decided here
    let ne = w.net.edges.len();
    let mut got_w = kerb_w.clone();
    let mut got_p = kerb_p.clone();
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
                // a street with no traffic lanes is paved to its edge, often wall to wall: its half
                // is the paved run from its line, whatever ends it
                if e.shared {
                    let mut x = 0.0;
                    while x < d.max_out && is(at(x), &d.paved) {
                        x += dr;
                    }
                    if x < d.max_out {
                        side.read += 1;
                        side.half.push(x);
                    }
                    continue;
                }
                let mut x = 0.0;
                let mut lum = vec![];
                let (mut wc, mut cc) = (vec![], vec![]);
                while x < d.max_out && is(at(x), &d.paved) {
                    lum.push(cov.layer(&d.brightness, at(x)).map(|v| v as f64));
                    wc.push(cov.at(at(x)).is_some_and(|c| d.walk_class.split('|').any(|k| k == c)));
                    cc.push(cov.at(at(x)).is_some_and(|c| d.carriage_class.split('|').any(|k| k == c)));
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
        let placed = !e.width_inferred && !kerb_w[ei][0] && !kerb_w[ei][1] && matches!(meas, [Some(a), Some(b)] if ((a + b) - (e.hw[0] + e.hw[1])).abs() <= d.conflict_m);
        for (k, side) in sides.iter_mut().enumerate() {
            let name = if k == 0 { "left" } else { "right" };
            if side.read < d.min_stations {
                continue;
            }
            // a side whose kerb is mapped keeps it (a sidewalk area mapped beside it is no longer a guess)
            let Some(half) = meas[k].filter(|_| !kerb_w[ei][k]) else { continue };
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
    let ends = |e: &observe::world::Edge| (e.pts[0], *e.pts.last().unwrap());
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
