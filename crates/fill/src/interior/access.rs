//! Access on a storey of dwellings: every dwelling reached from the stair hall through shared halls
//! alone, never through another dwelling. The shared halls the stair hall's own hall joins are
//! the reached ones; a dwelling (or a shared hall) they do not touch along a door's width gets a
//! hall cut along the shortest way to them across the pieces between: a line through the middles of
//! the walls the way crosses, widened to a corridor. What a cut leaves of a piece in bits goes to
//! the new hall, so each piece stays one floor.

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
            edge: MultiLineString(poly.0.iter().map(|q| q.exterior().clone()).collect()),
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

/// join every dwelling and shared hall to the hall piece `root` (an index into `pieces`); `wid`:
/// the width of a hall a door opens from; `tol`: how near two pieces' edges are to meet; `miter`:
/// the corridor's corners are mitred above this angle (radians). Returns
/// the dwellings no way reaches.
pub fn join(pieces: &mut Vec<Piece>, hall: &str, root: usize, wid: f64, tol: f64, miter: f64) -> usize {
    let meets = |a: &Prep, b: &Prep| shared_prep(a, b, tol).is_some_and(|(l, _)| l >= wid);
    let mut prep: Vec<Prep> = pieces.iter().map(|pc| Prep::of(&pc.poly, tol)).collect();
    let n0 = pieces.len();
    let mut adj: Vec<Vec<usize>> = (0..n0).map(|i| (0..n0).filter(|&j| j != i && meets(&prep[i], &prep[j])).collect()).collect();
    let mut stuck = 0;
    let mut skip: Vec<bool> = vec![];
    for _ in 0..pieces.len() * 2 {
        let n = pieces.len();
        // the shared halls reached from the root through shared halls
        let mut reached = vec![false; n];
        let mut q = VecDeque::from([root]);
        reached[root] = true;
        while let Some(i) = q.pop_front() {
            for &j in &adj[i] {
                if !reached[j] && pieces[j].unit.is_none() {
                    reached[j] = true;
                    q.push_back(j);
                }
            }
        }
        skip.resize(n, false);
        let wants = |i: usize| !skip[i] && !reached[i] && (pieces[i].unit.is_none() || !adj[i].iter().any(|j| reached[*j])) && area(&pieces[i].poly) > 0.0;
        if !(0..n).any(wants) {
            return stuck;
        }
        // the nearest piece that wants a way, across any pieces
        let mut from: Vec<Option<usize>> = vec![None; n];
        let mut seen = reached.clone();
        let mut q: VecDeque<usize> = (0..n).filter(|i| reached[*i]).collect();
        let mut goal = None;
        while let Some(i) = q.pop_front() {
            if wants(i) {
                goal = Some(i);
                break;
            }
            for &j in &adj[i] {
                if !seen[j] {
                    seen[j] = true;
                    from[j] = Some(i);
                    q.push_back(j);
                }
            }
        }
        let Some(goal) = goal else {
            return stuck + (0..n).filter(|i| wants(*i) && pieces[*i].unit.is_some()).count();
        };
        let mut path = vec![goal];
        while let Some(p) = from[*path.last().unwrap_or(&goal)] {
            path.push(p);
        }
        path.reverse();
        // path: a reached hall, the pieces crossed, the goal; a goal touching a reached hall too
        // little for a door has nothing to cut across: it is left, and counted
        if path.len() < 3 {
            stuck += pieces[goal].unit.is_some() as usize;
            skip[goal] = true;
            continue;
        }
        let mids: Vec<geo::Coord> = path.windows(2).filter_map(|w| shared_prep(&prep[w[0]], &prep[w[1]], tol).map(|s| s.1)).collect();
        if mids.len() < 2 {
            stuck += 1;
            skip[goal] = true;
            continue;
        }
        let line = LineString(mids);
        let band = line.buffer_with_style(BufferStyle::new(wid / 2.0).line_join(LineJoin::Miter(miter)).line_cap(LineCap::Butt));
        let crossed: Vec<usize> = path[1..path.len() - 1].to_vec();
        let mut cut = MultiPolygon(vec![]);
        for &i in &crossed {
            let take = gx::inter(&pieces[i].poly, &band);
            let mut left = gx::minus(&pieces[i].poly, &band);
            // bits a cut leaves go to the hall: the piece keeps its largest part
            if left.0.len() > 1 {
                left.0.sort_by(|a, b| geo::Area::unsigned_area(b).total_cmp(&geo::Area::unsigned_area(a)));
                let bits = MultiPolygon(left.0.split_off(1));
                cut = gx::union_all(&[cut, bits]);
            }
            pieces[i].poly = left;
            cut = gx::union_all(&[cut, take]);
        }
        if area(&cut) <= 0.0 {
            stuck += 1;
            skip[goal] = true;
            continue;
        }
        let new_i = pieces.len();
        pieces.push(Piece { kind: hall.into(), poly: cut, unit: None });
        // refresh only the modified pieces and the newly added hall
        let mut dirty: HashSet<usize> = crossed.iter().copied().collect();
        dirty.insert(new_i);
        for &i in &crossed {
            prep[i] = Prep::of(&pieces[i].poly, tol);
        }
        prep.push(Prep::of(&pieces[new_i].poly, tol));
        adj.push(vec![]);
        let nn = pieces.len();
        for i in 0..nn {
            if dirty.contains(&i) {
                adj[i] = (0..nn).filter(|&j| j != i && meets(&prep[i], &prep[j])).collect();
            } else {
                adj[i].retain(|j| !dirty.contains(j));
                for &j in &dirty {
                    if meets(&prep[i], &prep[j]) {
                        adj[i].push(j);
                    }
                }
                adj[i].sort_unstable();
            }
        }
    }
    stuck
}
