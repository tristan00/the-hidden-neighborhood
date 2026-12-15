//! Access on a storey of dwellings: every dwelling reached from the stair hall through shared halls
//! alone, never through another dwelling. The shared halls the stair hall's own hall joins are
//! the reached ones; a dwelling (or a shared hall) they do not touch along a door's width gets a
//! hall cut along the shortest way to them across the pieces between: a line through the middles of
//! the walls the way crosses, widened to a corridor. Detached fragments left by a cut are never
//! grouped into a disconnected hall piece; isolated unreachable hall fragments are absorbed into
//! an adjacent dwelling so no fake shared-hall islands remain trapped behind apartments.

use super::geom::{area, bbox};
use super::partition::Piece;
use geo::algorithm::buffer::{BufferStyle, LineCap, LineJoin};
use geo::{BooleanOps, Buffer, Euclidean, InterpolatableLine, Length, LineString, MultiLineString, MultiPolygon};
use map::gx;
use std::collections::{HashSet, VecDeque};

struct Prep {
    bb: [f64; 4],
    buf: MultiPolygon,
    edge: MultiLineString,
}

impl Prep {
    fn of(poly: &MultiPolygon, tol: f64) -> Prep {
        if poly.0.is_empty() {
            return Prep { bb: [0.0; 4], buf: MultiPolygon(vec![]), edge: MultiLineString(vec![]) };
        }
        Prep {
            bb: bbox(poly),
            buf: poly.buffer_with_style(BufferStyle::new(tol).line_join(LineJoin::Bevel)),
            edge: MultiLineString(poly.0.iter().flat_map(|q| std::iter::once(q.exterior().clone()).chain(q.interiors().iter().cloned())).collect()),
        }
    }
}

fn bb_near(a: &[f64; 4], b: &[f64; 4], tol: f64) -> bool {
    a[0] - tol <= b[2] && b[0] - tol <= a[2] && a[1] - tol <= b[3] && b[1] - tol <= a[3]
}

/// the longest stretch of `b`'s edge within `tol` of `a`: its length and middle
fn shared_prep(a: &Prep, b: &Prep, tol: f64) -> Option<(f64, geo::Coord)> {
    if a.buf.0.is_empty() || b.edge.0.is_empty() || !bb_near(&a.bb, &b.bb, tol) {
        return None;
    }
    let along = a.buf.clip(&b.edge, false);
    let best = along.0.iter().max_by(|x, y| Euclidean.length(*x).total_cmp(&Euclidean.length(*y)))?;
    let m = best.point_at_ratio_from_start(&Euclidean, 0.5)?;
    Some((Euclidean.length(best), m.0))
}

fn shared_halls_reached(pieces: &[Piece], adj: &[Vec<usize>], roots: &[usize]) -> Vec<bool> {
    let n = pieces.len();
    let mut reached = vec![false; n];
    let mut q = VecDeque::new();
    for &r in roots {
        if r < n && pieces[r].unit.is_none() && area(&pieces[r].poly) > 0.0 && !reached[r] {
            reached[r] = true;
            q.push_back(r);
        }
    }
    while let Some(i) = q.pop_front() {
        for &j in &adj[i] {
            if !reached[j] && pieces[j].unit.is_none() {
                reached[j] = true;
                q.push_back(j);
            }
        }
    }
    reached
}

/// join every dwelling and shared hall to the shared-hall pieces `roots` (indices into `pieces`);
/// `wid`: the width of a hall a door opens from; `tol`: how near two pieces' edges are to meet;
/// `miter`: the corridor's corners are mitred above this angle (radians). Returns the dwellings no
/// way reaches.
pub fn join(pieces: &mut Vec<Piece>, hall: &str, roots: &[usize], wid: f64, tol: f64, miter: f64) -> usize {
    if roots.is_empty() {
        return 0;
    }
    let mut prep: Vec<Prep> = pieces.iter().map(|pc| Prep::of(&pc.poly, tol)).collect();
    let n0 = pieces.len();
    let mut adj: Vec<Vec<usize>> = vec![vec![]; n0];
    let mut touch_adj: Vec<Vec<usize>> = vec![vec![]; n0];
    let touch_min = tol * 0.5;
    for i in 0..n0 {
        for j in (i + 1)..n0 {
            if let Some((l, _)) = shared_prep(&prep[i], &prep[j], tol) {
                if l >= wid {
                    adj[i].push(j);
                    adj[j].push(i);
                }
                if l > touch_min {
                    touch_adj[i].push(j);
                    touch_adj[j].push(i);
                }
            }
        }
    }
    let mut stuck = 0;
    let mut skip: Vec<bool> = vec![];
    let mut tried_pinch: HashSet<(usize, usize)> = HashSet::new();
    for _ in 0..pieces.len() * 2 {
        let n = pieces.len();
        let reached = shared_halls_reached(pieces, &adj, roots);
        skip.resize(n, false);
        let wants = |i: usize| !skip[i] && !reached[i] && (pieces[i].unit.is_none() || !adj[i].iter().any(|j| reached[*j])) && area(&pieces[i].poly) > 0.0;
        if !(0..n).any(wants) {
            break;
        }
        // the nearest piece that wants a way, across any touching pieces (even narrow touches,
        // since we are about to widen a corridor across the crossed pieces)
        let mut from: Vec<Option<usize>> = vec![None; n];
        let mut seen = reached.clone();
        let mut q: VecDeque<usize> = (0..n).filter(|i| reached[*i]).collect();
        let mut goal = None;
        while let Some(i) = q.pop_front() {
            if wants(i) {
                goal = Some(i);
                break;
            }
            for &j in &touch_adj[i] {
                if !seen[j] {
                    seen[j] = true;
                    from[j] = Some(i);
                    q.push_back(j);
                }
            }
        }
        let Some(goal) = goal else {
            stuck += (0..n).filter(|i| wants(*i) && pieces[*i].unit.is_some()).count();
            break;
        };
        let mut path = vec![goal];
        while let Some(p) = from[*path.last().unwrap_or(&goal)] {
            path.push(p);
        }
        path.reverse();
        let (band, crossed) = if path.len() < 3 {
            // goal touches a reached hall along an edge shorter than `wid` (a narrow pinch):
            // widen the pinch once by carving a vestibule disc of radius `wid * 0.85` out of the
            // dwelling(s) flanking the touch point `m`
            if !tried_pinch.insert((path[0], goal)) {
                stuck += pieces[goal].unit.is_some() as usize;
                skip[goal] = true;
                continue;
            }
            let Some((_, m)) = shared_prep(&prep[path[0]], &prep[goal], tol) else {
                stuck += pieces[goal].unit.is_some() as usize;
                skip[goal] = true;
                continue;
            };
            let b = geo::Point(m).buffer_with_style(BufferStyle::new(wid * 0.85).line_join(LineJoin::Bevel));
            let mut flank: Vec<usize> = (0..n)
                .filter(|&k| pieces[k].unit.is_some() && area(&pieces[k].poly) > 0.0 && bb_near(&prep[k].bb, &[m.x, m.y, m.x, m.y], wid))
                .collect();
            if flank.is_empty() && pieces[goal].unit.is_some() {
                flank.push(goal);
            }
            if flank.is_empty() {
                skip[goal] = true;
                continue;
            }
            (b, flank)
        } else {
            let mids: Vec<geo::Coord> = path.windows(2).filter_map(|w| shared_prep(&prep[w[0]], &prep[w[1]], tol).map(|s| s.1)).collect();
            if mids.len() < 2 {
                stuck += 1;
                skip[goal] = true;
                continue;
            }
            let r = wid * 0.72;
            let mut parts: Vec<MultiPolygon> = mids
                .iter()
                .map(|&m| geo::Point(m).buffer_with_style(BufferStyle::new(r).line_join(LineJoin::Bevel)))
                .collect();
            // only buffer segments with positive length (coincident midpoints at a corner are
            // already covered by the discs above)
            for w in mids.windows(2) {
                if (w[1].x - w[0].x).hypot(w[1].y - w[0].y) > tol * 0.25 {
                    parts.push(LineString(vec![w[0], w[1]]).buffer_with_style(BufferStyle::new(r).line_join(LineJoin::Miter(miter)).line_cap(LineCap::Square)));
                }
            }
            let b = gx::union_all(&parts);
            let mut cross: Vec<usize> = path[1..path.len() - 1].to_vec();
            // if the corridor crosses a corner pinch near `mids`, include any dwelling intersecting
            // the endpoint discs only when `goal` is a hall that needs full-width joining
            if pieces[goal].unit.is_none() {
                for &m in &[mids[0], *mids.last().unwrap()] {
                    for k in 0..n {
                        if pieces[k].unit.is_some() && !cross.contains(&k) && bb_near(&prep[k].bb, &[m.x, m.y, m.x, m.y], r) {
                            cross.push(k);
                        }
                    }
                }
            }
            (b, cross)
        };
        let mut cut = MultiPolygon(vec![]);
        let mut detached_bits: Vec<geo::Polygon> = vec![];
        for &i in &crossed {
            let take = gx::inter(&pieces[i].poly, &band);
            let mut left = gx::minus(&pieces[i].poly, &band);
            // a dwelling stays one connected polygon; any detached leftover bits are handled
            // individually so disconnected islands are never merged into one hall piece
            if left.0.len() > 1 {
                left.0.sort_by(|a, b| geo::Area::unsigned_area(b).total_cmp(&geo::Area::unsigned_area(a)));
                detached_bits.extend(left.0.split_off(1));
            }
            pieces[i].poly = left;
            cut = gx::union_all(&[cut, take]);
        }
        if area(&cut) <= 0.0 {
            stuck += pieces[goal].unit.is_some() as usize;
            skip[goal] = true;
            continue;
        }
        // Guard against repeating the exact same ineffective cut on `goal` if `path.len() < 3`
        let was_pinch = path.len() < 3;
        let mut dirty: HashSet<usize> = crossed.iter().copied().collect();
        // Each connected polygon of `cut` becomes its own Piece so `adj` always reflects true
        // geometric connectivity (never faking a connection across a gap).
        for poly in cut.0 {
            let mp = gx::mp(poly);
            if area(&mp) > 0.0 {
                let new_i = pieces.len();
                pieces.push(Piece { kind: hall.into(), poly: mp, unit: None });
                prep.push(Prep::of(&pieces[new_i].poly, tol));
                adj.push(vec![]);
                touch_adj.push(vec![]);
                dirty.insert(new_i);
            }
        }
        // Refresh crossed preps once before placing detached bits so contact checks are exact
        for &ci in &crossed {
            prep[ci] = Prep::of(&pieces[ci].poly, tol);
        }
        // Any detached bit from splitting a crossed piece: absorb into the touching piece with the
        // longest shared edge (preferring a touching hall, else any touching dwelling), otherwise
        // keep as its own separate hall piece.
        for bit in detached_bits {
            let bit_mp = gx::mp(bit);
            if area(&bit_mp) <= 0.0 {
                continue;
            }
            let bit_prep = Prep::of(&bit_mp, tol);
            let best_nb = (0..pieces.len())
                .filter(|&j| area(&pieces[j].poly) > 0.0)
                .filter_map(|j| shared_prep(&prep[j], &bit_prep, tol).map(|(l, _)| (j, pieces[j].unit.is_none(), l)))
                .max_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
                .map(|x| x.0);
            if let Some(j) = best_nb {
                let merged = gx::union_all(&[pieces[j].poly.clone(), bit_mp.clone()]);
                if merged.0.len() == 1 {
                    pieces[j].poly = merged;
                    prep[j] = Prep::of(&pieces[j].poly, tol);
                    dirty.insert(j);
                    continue;
                }
            }
            let new_i = pieces.len();
            pieces.push(Piece { kind: hall.into(), poly: bit_mp, unit: None });
            prep.push(bit_prep);
            adj.push(vec![]);
            touch_adj.push(vec![]);
            dirty.insert(new_i);
        }
        for &i in &dirty {
            prep[i] = Prep::of(&pieces[i].poly, tol);
        }
        let nn = pieces.len();
        for i in 0..nn {
            if dirty.contains(&i) {
                adj[i].clear();
                touch_adj[i].clear();
            } else {
                adj[i].retain(|j| !dirty.contains(j));
                touch_adj[i].retain(|j| !dirty.contains(j));
            }
        }
        let dirty_sorted: Vec<usize> = {
            let mut v: Vec<usize> = dirty.iter().copied().collect();
            v.sort_unstable();
            v
        };
        for &i in &dirty_sorted {
            for j in 0..nn {
                if j == i || (dirty.contains(&j) && j < i) {
                    continue;
                }
                if let Some((l, _)) = shared_prep(&prep[i], &prep[j], tol) {
                    if l >= wid {
                        adj[i].push(j);
                        adj[j].push(i);
                    }
                    if l > touch_min {
                        touch_adj[i].push(j);
                        touch_adj[j].push(i);
                    }
                }
            }
        }
        for i in 0..nn {
            adj[i].sort_unstable();
            touch_adj[i].sort_unstable();
        }
        if was_pinch {
            let now_reached = shared_halls_reached(pieces, &adj, roots);
            let satisfied = if pieces[goal].unit.is_none() {
                now_reached[goal]
            } else {
                adj[goal].iter().any(|&j| now_reached[j])
            };
            if !satisfied {
                skip[goal] = true;
            }
        }
    }

    // Absorb any unreached shared-hall pocket that touches only a single dwelling (a dead pocket
    // trapped behind one apartment, never a corridor serving multiple dwellings).
    loop {
        let reached = shared_halls_reached(pieces, &adj, roots);
        let isolated: Vec<usize> = (0..pieces.len())
            .filter(|&i| pieces[i].unit.is_none() && !reached[i] && area(&pieces[i].poly) > 0.0)
            .collect();
        if isolated.is_empty() {
            break;
        }
        let mut absorbed_any = false;
        for i in isolated {
            let touching: Vec<(usize, f64)> = (0..pieces.len())
                .filter(|&j| j != i && pieces[j].unit.is_some() && area(&pieces[j].poly) > 0.0)
                .filter_map(|j| shared_prep(&prep[j], &prep[i], tol).map(|(l, _)| (j, l)))
                .collect();
            if touching.len() == 1 {
                let j = touching[0].0;
                let merged = gx::union_all(&[pieces[j].poly.clone(), pieces[i].poly.clone()]);
                if merged.0.len() == 1 {
                    pieces[j].poly = merged;
                    pieces[i].poly = MultiPolygon(vec![]);
                    prep[j] = Prep::of(&pieces[j].poly, tol);
                    prep[i] = Prep::of(&pieces[i].poly, tol);
                    absorbed_any = true;
                }
            }
        }
        if !absorbed_any {
            break;
        }
    }
    pieces.retain(|pc| area(&pc.poly) > 0.0);
    stuck
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::Polygon;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> MultiPolygon {
        MultiPolygon(vec![Polygon::new(LineString::from(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]), vec![])])
    }

    #[test]
    fn stair_core_inside_donut_dwelling_connects_to_neighboring_dwelling() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let core = rect(3.0, 3.0, 6.0, 6.0);
        // Unit 0 wraps completely around `core` (making `core` an interior hole of unit 0)
        let u0 = gx::minus(&rect(0.0, 0.0, 9.0, 9.0), &core);
        // Unit 1 stands adjacent on the right side of unit 0
        let u1 = rect(9.0, 0.0, 16.0, 9.0);
        let mut pieces = vec![
            Piece { kind: "hall".into(), poly: core, unit: None },
            Piece { kind: "unit".into(), poly: u0, unit: Some(0) },
            Piece { kind: "unit".into(), poly: u1, unit: Some(1) },
        ];
        let stuck = join(&mut pieces, "hall", &[0], 1.13, 0.33, 0.5);
        assert_eq!(stuck, 0, "expected corridor to cut out of donut dwelling to reach unit 1");
        assert!(pieces.iter().filter(|p| p.unit.is_none()).count() >= 2, "expected new corridor piece connecting core to unit 1");
    }
}
