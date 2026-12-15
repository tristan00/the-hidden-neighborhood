//! Cutting a floor into rooms (in a plan frame: x along the front wall, y into the building). The
//! floor is laid out along its long axis: a corridor down the middle with a strip of rooms either
//! side when it is deep enough, a corridor along one side when it is not, else one row of rooms.
//! The front door opens into an entry hall cut across its strip; fixed pieces (a stair hall) are
//! taken out first. Each strip's rooms are cut across it, each to its share of the strip's area, in
//! the order the definitions give; a strip by the front wall takes the rooms asked for at the front,
//! the other the rooms asked for at the back.

use super::geom::{area, band, bbox, cut_at_area};
use super::programme::{Def, Side, Want};
use geo::MultiPolygon;
use map::gx;
use map::schema::Pt;

/// the sizes a plan is cut to (m)
#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// corridor width
    pub corridor: f64,
    /// the least depth of a room off a corridor
    pub depth: f64,
    /// the width of an entry hall
    pub entry: f64,
    /// no cut is closer than this to an edge or another cut
    pub sliver: f64,
    /// the deepest a room off a corridor gets: a deeper floor is parted into wings first
    pub max_depth: f64,
    /// a floor filling less of its bounding rectangle than this is parted into wings at a corner
    pub rect_fill: f64,
}

#[derive(Clone, Debug)]
pub struct Piece {
    pub kind: String,
    pub poly: MultiPolygon,
    pub unit: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Double,
    Single,
    Row,
}

/// how a floor is laid out: the axis rooms are cut along, and the corridor's band across it
#[derive(Clone, Copy, Debug)]
pub struct Skeleton {
    pub axis: usize,
    pub mode: Mode,
    pub corridor: Option<(f64, f64)>,
    /// laid out as one row cut front to back
    pub depth_row: bool,
}

const INF: f64 = f64::INFINITY;

fn span(b: &[f64; 4], axis: usize) -> (f64, f64) {
    (b[axis], b[axis + 2])
}

/// the layout of a floor for `n` rooms entered at `entry`; `depth_row` lays it out as one row cut
/// front to back
pub fn skeleton(floor: &MultiPolygon, entry: Option<Pt>, n: usize, p: &Params, depth_row: bool) -> Skeleton {
    let b = bbox(floor);
    if depth_row {
        return Skeleton { axis: 1, mode: Mode::Row, corridor: None, depth_row };
    }
    let axis = if b[2] - b[0] >= b[3] - b[1] { 0 } else { 1 };
    let across = 1 - axis;
    let (b0, b1) = span(&b, across);
    let (a0, a1) = span(&b, axis);
    let deep = b1 - b0;
    let cw = p.corridor;
    let few = n < 3;
    if !few && deep >= 2.0 * p.depth + cw {
        // centred, or in line with a door in an end wall
        let mut c = (b0 + b1) / 2.0;
        if let Some(e) = entry {
            let at_end = (e[axis] - a0).abs() < cw || (e[axis] - a1).abs() < cw;
            if at_end {
                c = e[across].clamp(b0 + p.depth + cw / 2.0, b1 - p.depth - cw / 2.0);
            }
        }
        return Skeleton { axis, mode: Mode::Double, corridor: Some((c - cw / 2.0, c + cw / 2.0)), depth_row };
    }
    if !few && deep >= p.depth + cw {
        // along the side nearer the door (the front wall when there is none)
        let near_low = entry.is_none_or(|e| e[across] - b0 <= b1 - e[across]);
        let c = if near_low { (b0, b0 + cw) } else { (b1 - cw, b1) };
        return Skeleton { axis, mode: Mode::Single, corridor: Some(c), depth_row };
    }
    Skeleton { axis, mode: Mode::Row, corridor: None, depth_row }
}

/// the strips of rooms a skeleton leaves of `rest`, and its corridor
fn strips(rest: &MultiPolygon, sk: &Skeleton) -> (Vec<MultiPolygon>, Option<MultiPolygon>) {
    let across = 1 - sk.axis;
    match sk.corridor {
        None => (vec![rest.clone()], None),
        Some((lo, hi)) => {
            let s: Vec<MultiPolygon> = [band(rest, across, -INF, lo), band(rest, across, hi, INF)].into_iter().filter(|m| !m.0.is_empty()).collect();
            (s, Some(band(rest, across, lo, hi)))
        }
    }
}

/// the strip a point belongs to: the one whose band across the axis is nearest
fn strip_of(strips: &[MultiPolygon], axis: usize, e: Pt) -> Option<usize> {
    let across = 1 - axis;
    let gap = |m: &MultiPolygon| {
        let (lo, hi) = span(&bbox(m), across);
        (lo - e[across]).max(e[across] - hi).max(0.0)
    };
    (0..strips.len()).min_by(|a, b| gap(&strips[*a]).total_cmp(&gap(&strips[*b])))
}

/// whether a floor is too deep for one corridor with a room either side
fn too_deep(floor: &MultiPolygon, sk: &Skeleton, p: &Params) -> bool {
    let (b0, b1) = span(&bbox(floor), 1 - sk.axis);
    sk.mode == Mode::Double && b1 - b0 > 2.0 * p.max_depth + p.corridor
}

/// cut a floor into rooms, as `cut` does; a floor too deep for one corridor is first parted into
/// wings, each as deep as one corridor serves, joined by a corridor across them through the door
/// (or the middle), and each wing is cut on its own
#[allow(clippy::too_many_arguments)]
pub fn plan(floor: &MultiPolygon, sk: Skeleton, entry: Option<Pt>, entry_hall: bool, fixed: Vec<Piece>, wants: Vec<Want>, p: &Params, d: &Def, hall: &str) -> (Vec<Piece>, Vec<Want>) {
    if let Some(parts) = wings(floor, p) {
        return by_wing(parts, &sk, entry, entry_hall, fixed, wants, p, d, hall);
    }
    if !too_deep(floor, &sk, p) {
        return cut(floor, &sk, entry, entry_hall, fixed, wants, p, d, hall);
    }
    let (ax, across) = (sk.axis, 1 - sk.axis);
    let b = bbox(floor);
    let (a0, a1) = span(&b, ax);
    let (b0, b1) = span(&b, across);
    let x = entry.map_or((a0 + a1) / 2.0, |e| e[ax]).clamp(a0 + p.corridor, a1 - p.corridor);
    let unit = wants.first().and_then(|w| w.unit).filter(|_| wants.iter().all(|w| w.unit == wants[0].unit));
    let mut out: Vec<Piece> = vec![];
    let mut rest = floor.clone();
    for f in fixed {
        rest = gx::minus(&rest, &f.poly);
        out.push(f);
    }
    let spine = band(&rest, ax, x - p.corridor / 2.0, x + p.corridor / 2.0);
    rest = gx::minus(&rest, &spine);
    out.push(Piece { kind: hall.into(), poly: spine, unit });
    let n = ((b1 - b0) / (2.0 * p.max_depth + p.corridor)).ceil().max(1.0) as usize;
    let wings: Vec<MultiPolygon> = (0..n).map(|k| band(&rest, across, b0 + k as f64 * (b1 - b0) / n as f64, b0 + (k + 1) as f64 * (b1 - b0) / n as f64)).filter(|m| !m.0.is_empty()).collect();
    // the rooms to the wings by floor area, the largest first to the wing with the most left
    let caps: Vec<f64> = wings.iter().map(area).collect();
    let mut load = vec![0.0; wings.len()];
    let mut put: Vec<Vec<Want>> = vec![vec![]; wings.len()];
    let mut wants = wants;
    wants.sort_by(|a, c| c.area.total_cmp(&a.area));
    for w in wants {
        if let Some(i) = (0..wings.len()).max_by(|a, c| (caps[*a] - load[*a]).total_cmp(&(caps[*c] - load[*c]))) {
            load[i] += w.area;
            put[i].push(w);
        }
    }
    let mut left = vec![];
    for (wing, ws) in wings.into_iter().zip(put) {
        let wsk = skeleton(&wing, None, ws.len(), p, sk.depth_row);
        let (pcs, l) = plan(&wing, wsk, None, false, vec![], ws, p, d, hall);
        out.extend(pcs);
        left.extend(l);
    }
    (out, left)
}

/// the wings of a floor that fills too little of its bounding rectangle: cut across an axis at
/// one of its corners, the cut leaving the parts that fill their own rectangles best
fn wings(floor: &MultiPolygon, p: &Params) -> Option<Vec<MultiPolygon>> {
    let fill = |m: &MultiPolygon| {
        let b = bbox(m);
        area(m) / ((b[2] - b[0]) * (b[3] - b[1])).max(f64::MIN_POSITIVE)
    };
    let own = fill(floor);
    if own >= p.rect_fill {
        return None;
    }
    let b = bbox(floor);
    let floor_area = area(floor);
    let min_wing_area = p.depth * p.depth;
    let mut best: Option<(f64, Vec<MultiPolygon>)> = None;
    // step candidate cuts by at least `p.sliver` (cuts closer than a sliver cannot separate distinct
    // wings and would otherwise trigger thousands of boolean clips on dense/curved footprints)
    let min_step = p.sliver.max(gx::gd().eps_len);
    for axis in 0..2 {
        let mut cuts: Vec<f64> = floor
            .0
            .iter()
            .flat_map(|q| q.exterior().0.iter().chain(q.interiors().iter().flat_map(|r| r.0.iter())))
            .map(|c| if axis == 0 { c.x } else { c.y })
            .filter(|&v| v - b[axis] >= p.depth && b[axis + 2] - v >= p.depth)
            .collect();
        cuts.sort_by(f64::total_cmp);
        let mut prev = f64::NEG_INFINITY;
        for v in cuts {
            if v - prev < min_step {
                continue;
            }
            prev = v;
            let a_lo = super::geom::area_below(floor, axis, v);
            if a_lo < min_wing_area || floor_area - a_lo < min_wing_area {
                continue;
            }
            let parts: Vec<MultiPolygon> = [band(floor, axis, -INF, v), band(floor, axis, v, INF)].into_iter().flat_map(|m| m.0.into_iter().map(gx::mp)).collect();
            // each wing at least a room deep both ways
            let thin = |m: &MultiPolygon| {
                let b = bbox(m);
                (b[2] - b[0]).min(b[3] - b[1]) < p.depth
            };
            if parts.iter().any(thin) {
                continue;
            }
            let score = parts.iter().map(|m| area(m) * fill(m)).sum::<f64>() / floor_area;
            if score > own && best.as_ref().is_none_or(|(s, _)| score > *s) {
                best = Some((score, parts));
            }
        }
    }
    best.map(|(_, v)| v)
}

/// a floor parted into wings: the rooms to the wings by their floor, the door's wing entered by it,
/// each wing cut on its own
#[allow(clippy::too_many_arguments)]
fn by_wing(parts: Vec<MultiPolygon>, sk: &Skeleton, entry: Option<Pt>, entry_hall: bool, fixed: Vec<Piece>, wants: Vec<Want>, p: &Params, d: &Def, hall: &str) -> (Vec<Piece>, Vec<Want>) {
    use geo::{Distance, Euclidean, Point};
    let caps: Vec<f64> = parts.iter().map(area).collect();
    let mut load = vec![0.0; parts.len()];
    let mut put: Vec<Vec<Want>> = vec![vec![]; parts.len()];
    let mut wants = wants;
    wants.sort_by(|a, c| c.area.total_cmp(&a.area));
    for w in wants {
        if let Some(i) = (0..parts.len()).max_by(|a, c| (caps[*a] - load[*a]).total_cmp(&(caps[*c] - load[*c]))) {
            load[i] += w.area;
            put[i].push(w);
        }
    }
    let door_wing = entry.and_then(|e| (0..parts.len()).min_by(|a, c| Euclidean.distance(&parts[*a], &Point::new(e[0], e[1])).total_cmp(&Euclidean.distance(&parts[*c], &Point::new(e[0], e[1])))));
    let (mut out, mut left) = (vec![], vec![]);
    for (i, (part, ws)) in parts.into_iter().zip(put).enumerate() {
        let e = entry.filter(|_| door_wing == Some(i));
        let fx: Vec<Piece> = fixed.iter().map(|f| Piece { poly: gx::inter(&f.poly, &part), ..f.clone() }).filter(|f| area(&f.poly) > p.sliver * p.sliver).collect();
        let wsk = skeleton(&part, e, ws.len(), p, sk.depth_row);
        let (pcs, l) = plan(&part, wsk, e, entry_hall && e.is_some(), fx, ws, p, d, hall);
        out.extend(pcs);
        left.extend(l);
    }
    (out, left)
}

/// a stair hall `len` long across the strip the door is in, beside the entry hall (or at the
/// strip's start when there is no door)
pub fn core(floor: &MultiPolygon, sk: &Skeleton, entry: Option<Pt>, len: f64, p: &Params) -> Option<MultiPolygon> {
    let (st, _) = strips(floor, sk);
    let i = entry.and_then(|e| strip_of(&st, sk.axis, e)).unwrap_or(0);
    let s = st.get(i)?;
    let (a0, a1) = span(&bbox(s), sk.axis);
    let candidates = match entry {
        Some(e) => {
            let x = e[sk.axis];
            vec![(x + p.entry / 2.0, x + p.entry / 2.0 + len), (x - p.entry / 2.0 - len, x - p.entry / 2.0)]
        }
        None => vec![(a0, a0 + len)],
    };
    let (lo, hi) = candidates.into_iter().find(|(lo, hi)| *lo >= a0 && *hi <= a1)?;
    let mut c = band(s, sk.axis, lo, hi);
    // no deeper than a room off the corridor (on a floor parted into wings the strip is deeper)
    if let Some((clo, chi)) = sk.corridor {
        c = band(&c, 1 - sk.axis, clo - p.max_depth, chi + p.max_depth);
    }
    (!c.0.is_empty()).then_some(c)
}

/// cut a floor into rooms: `fixed` pieces first, then the corridor, the entry hall (when
/// `entry_hall` and there is a door), and the wanted rooms in the strips. Returns the pieces and
/// the rooms there was no room for.
pub fn cut(floor: &MultiPolygon, sk: &Skeleton, entry: Option<Pt>, entry_hall: bool, fixed: Vec<Piece>, wants: Vec<Want>, p: &Params, d: &Def, hall: &str) -> (Vec<Piece>, Vec<Want>) {
    let mut out: Vec<Piece> = vec![];
    let mut rest = floor.clone();
    for f in fixed {
        rest = gx::minus(&rest, &f.poly);
        out.push(f);
    }
    let unit = wants.first().and_then(|w| w.unit).filter(|_| wants.iter().all(|w| w.unit == wants[0].unit));
    let (mut st, corr) = strips(&rest, sk);
    if let Some(c) = corr.filter(|c| !c.0.is_empty()) {
        out.push(Piece { kind: hall.into(), poly: c, unit });
    }
    // the entry hall: across the door's strip, unless the door opens into the corridor
    if let (Some(e), true) = (entry, entry_hall) {
        let in_corridor = sk.corridor.is_some_and(|(lo, hi)| e[1 - sk.axis] >= lo - p.sliver && e[1 - sk.axis] <= hi + p.sliver);
        if let (false, Some(i)) = (in_corridor, strip_of(&st, sk.axis, e)) {
            let s = st.remove(i);
            let (a0, a1) = span(&bbox(&s), sk.axis);
            let x = e[sk.axis];
            let mut lo = x - p.entry / 2.0;
            let mut hi = x + p.entry / 2.0;
            if lo - a0 < p.sliver {
                lo = a0 - 1.0;
            }
            if a1 - hi < p.sliver {
                hi = a1 + 1.0;
            }
            out.push(Piece { kind: hall.into(), poly: band(&s, sk.axis, lo, hi), unit });
            st.extend([band(&s, sk.axis, -INF, lo), band(&s, sk.axis, hi, INF)].into_iter().filter(|m| !m.0.is_empty()));
        }
    }
    // each strip's side: by the front wall (low y) or away from it, when the corridor runs along
    // the front wall; strips either side of a corridor running in from the front are on neither
    let fy = (bbox(floor)[1] + bbox(floor)[3]) / 2.0;
    let sides: Vec<Side> = st
        .iter()
        .map(|s| {
            let b = bbox(s);
            if sk.mode == Mode::Row || sk.axis == 1 {
                Side::Any
            } else if (b[1] + b[3]) / 2.0 < fy {
                Side::Front
            } else {
                Side::Back
            }
        })
        .collect();
    // the wanted rooms to strips, the largest first: to a strip of its side while one has floor
    // left for it, else to the strip with the most floor left
    let mut wants = wants;
    wants.sort_by(|a, b| b.area.total_cmp(&a.area));
    let caps: Vec<f64> = st.iter().map(area).collect();
    let mut load = vec![0.0; st.len()];
    let mut put: Vec<Vec<Want>> = vec![vec![]; st.len()];
    let mut left = vec![];
    for w in wants {
        let free = |i: usize, load: &[f64]| caps[i] - load[i];
        let most = |c: &mut dyn Iterator<Item = usize>, load: &[f64]| c.max_by(|a, b| free(*a, load).total_cmp(&free(*b, load)));
        let sided = most(&mut (0..st.len()).filter(|i| w.side != Side::Any && sides[*i] == w.side && free(*i, &load) >= w.area), &load);
        match sided.or_else(|| most(&mut (0..st.len()), &load)) {
            Some(i) => {
                load[i] += w.area;
                put[i].push(w);
            }
            None => left.push(w),
        }
    }
    for (s, mut ws) in st.into_iter().zip(put) {
        if ws.is_empty() {
            out.push(Piece { kind: hall.into(), poly: s, unit });
            continue;
        }
        let front_first = |w: &Want| match w.side {
            Side::Front => 0,
            Side::Any => 1,
            Side::Back => 2,
        };
        if sk.mode == Mode::Row && sk.axis == 1 {
            ws.sort_by_key(front_first);
        } else {
            ws.sort_by_key(|w| d.rank(&w.kind));
        }
        slice(&s, sk.axis, ws, p, hall, &mut out);
    }
    (out, left)
}

/// cut a strip across `axis` into the wanted rooms in order, each to its share of the strip
fn slice(s: &MultiPolygon, axis: usize, mut ws: Vec<Want>, p: &Params, hall: &str, out: &mut Vec<Piece>) {
    // a room is at least its least side wide across the strip: a small room in a deep strip takes
    // that much
    let (lo, hi) = span(&bbox(s), 1 - axis);
    for w in &mut ws {
        w.area = w.area.max(w.min_side * (hi - lo));
    }
    let total: f64 = ws.iter().map(|w| w.area).sum();
    let floor = area(s);
    let mut rest = s.clone();
    let n = ws.len();
    let mut carry = 0.0;
    for (k, w) in ws.into_iter().enumerate() {
        let (lo, hi) = span(&bbox(&rest), axis);
        let mine = if k + 1 == n { rest.clone() } else {
            let c = cut_at_area(&rest, axis, (w.area + carry) * floor / total);
            // a cut that leaves a sliver on either side is not made: the room joins the next one
            if c - lo < p.sliver || hi - c < p.sliver {
                carry += w.area;
                continue;
            }
            let m = band(&rest, axis, -INF, c);
            rest = band(&rest, axis, c, INF);
            m
        };
        carry = 0.0;
        // a cut through a bent strip can leave a room in several parts: the largest is the room,
        // the others its closets
        let mut parts: Vec<MultiPolygon> = mine.0.into_iter().map(gx::mp).collect();
        parts.sort_by(|a, b| area(b).total_cmp(&area(a)));
        for (j, part) in parts.into_iter().enumerate() {
            if j == 0 {
                out.push(Piece { kind: w.kind.clone(), poly: part, unit: w.unit });
            } else if w.kind == "unit" {
                // a bent strip cut into dwellings must never split one dwelling across a gap;
                // detached fragments stay unassigned so access/cleanup can absorb them cleanly
                out.push(Piece { kind: hall.into(), poly: part, unit: None });
            } else {
                out.push(Piece { kind: "store".into(), poly: part, unit: w.unit });
            }
        }
    }
}
