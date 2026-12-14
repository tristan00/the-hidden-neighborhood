//! Lines out of cell masks: a mask thinned to one-cell strokes (Zhang and Suen, "A fast parallel
//! algorithm for thinning digital patterns", CACM 27(3), 1984), the strokes traced between their
//! ends and junctions, and simplified (Douglas-Peucker). Used for barriers drawn as polygons (their
//! centreline) and for barrier marks a model draws on the imagery.

use map::grid::Mask;
use map::gx::{self, P};

/// the mask thinned to strokes one cell wide (8-connected)
pub(super) fn thin(m: &Mask) -> Mask {
    let (nx, ny) = (m.nx, m.ny);
    let mut v = m.v.clone();
    let at = |v: &[bool], i: i64, j: i64| i >= 0 && j >= 0 && (i as usize) < nx && (j as usize) < ny && v[j as usize * nx + i as usize];
    loop {
        let mut changed = false;
        for pass in 0..2 {
            let mut del = vec![];
            for j in 0..ny as i64 {
                for i in 0..nx as i64 {
                    if !at(&v, i, j) {
                        continue;
                    }
                    // neighbours p2..p9 clockwise from north
                    let n = [at(&v, i, j + 1), at(&v, i + 1, j + 1), at(&v, i + 1, j), at(&v, i + 1, j - 1), at(&v, i, j - 1), at(&v, i - 1, j - 1), at(&v, i - 1, j), at(&v, i - 1, j + 1)];
                    let b = n.iter().filter(|x| **x).count();
                    let a = (0..n.len()).filter(|&k| !n[k] && n[(k + 1) % n.len()]).count();
                    // the four edge neighbours: north, east, south, west
                    let [p2, p4, p6, p8] = [n[0], n[2], n[4], n[n.len() - 2]];
                    let ok = if pass == 0 { !(p2 && p4 && p6) && !(p4 && p6 && p8) } else { !(p2 && p4 && p8) && !(p2 && p6 && p8) };
                    // two to six set neighbours: an edge cell, not an end, not inside
                    if b >= 2 && b <= n.len() - 2 && a == 1 && ok {
                        del.push(j as usize * nx + i as usize);
                    }
                }
            }
            changed |= !del.is_empty();
            for k in del {
                v[k] = false;
            }
        }
        if !changed {
            break;
        }
    }
    Mask { v, ..m.clone() }
}

fn nbrs(m: &Mask, k: usize) -> Vec<usize> {
    let (i, j) = ((k % m.nx) as i64, (k / m.nx) as i64);
    let mut out = vec![];
    for dj in -1i64..=1 {
        for di in -1i64..=1 {
            let (u, t) = (i + di, j + dj);
            if (di, dj) != (0, 0) && u >= 0 && t >= 0 && (u as usize) < m.nx && (t as usize) < m.ny && m.v[t as usize * m.nx + u as usize] {
                out.push(t as usize * m.nx + u as usize);
            }
        }
    }
    out
}

fn centre(m: &Mask, k: usize) -> P {
    P { x: m.x0 + ((k % m.nx) as f64 + 0.5) * m.cell, y: m.y0 + ((k / m.nx) as f64 + 0.5) * m.cell }
}

/// the longest path through each 8-connected part of a stroke mask (its two farthest cells and the
/// cells between): the part's centreline
pub(super) fn longest(m: &Mask) -> Vec<Vec<P>> {
    let mut seen = vec![false; m.v.len()];
    let mut out = vec![];
    for s in 0..m.v.len() {
        if !m.v[s] || seen[s] {
            continue;
        }
        let bfs = |from: usize| -> (usize, std::collections::HashMap<usize, usize>) {
            let mut prev = std::collections::HashMap::new();
            prev.insert(from, from);
            let mut q = std::collections::VecDeque::from([from]);
            let mut last = from;
            while let Some(c) = q.pop_front() {
                last = c;
                for j in nbrs(m, c) {
                    if let std::collections::hash_map::Entry::Vacant(e) = prev.entry(j) {
                        e.insert(c);
                        q.push_back(j);
                    }
                }
            }
            (last, prev)
        };
        let (a, prev0) = bfs(s);
        for k in prev0.keys() {
            seen[*k] = true;
        }
        let (b, prev) = bfs(a);
        let mut path = vec![b];
        while *path.last().unwrap() != a {
            path.push(prev[path.last().unwrap()]);
        }
        out.push(path.iter().map(|&k| centre(m, k)).collect());
    }
    out
}

/// every stroke of a stroke mask, from an end or junction to the next
pub(super) fn strokes(m: &Mask) -> Vec<Vec<P>> {
    let deg = |k: usize| nbrs(m, k).len();
    let node = |k: usize| deg(k) != 2;
    let mut used: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    let mut out = vec![];
    let starts: Vec<usize> = (0..m.v.len()).filter(|&k| m.v[k] && node(k)).collect();
    let mut walk = |start: usize, used: &mut std::collections::HashSet<(usize, usize)>| {
        for first in nbrs(m, start) {
            if used.contains(&(start.min(first), start.max(first))) {
                continue;
            }
            let mut path = vec![start, first];
            used.insert((start.min(first), start.max(first)));
            let mut cur = first;
            while !node(cur) && cur != start {
                let Some(next) = nbrs(m, cur).into_iter().find(|&n| !used.contains(&(cur.min(n), cur.max(n)))) else { break };
                used.insert((cur.min(next), cur.max(next)));
                path.push(next);
                cur = next;
            }
            out.push(path.iter().map(|&k| centre(m, k)).collect::<Vec<P>>());
        }
    };
    for s in starts {
        walk(s, &mut used);
    }
    // closed loops have no node: start anywhere on them
    for k in 0..m.v.len() {
        if m.v[k] && nbrs(m, k).iter().any(|&n| !used.contains(&(k.min(n), k.max(n)))) {
            walk(k, &mut used);
        }
    }
    out
}

/// Douglas-Peucker
pub(super) fn simplify(l: &[P], tol: f64) -> Vec<P> {
    if l.len() < 3 {
        return l.to_vec();
    }
    let (a, b) = (l[0], l[l.len() - 1]);
    let (k, dmax) = (1..l.len() - 1).map(|i| (i, gx::seg_dist(l[i], a, b))).fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
    if dmax <= tol {
        return vec![a, b];
    }
    let mut left = simplify(&l[..=k], tol);
    let right = simplify(&l[k..], tol);
    left.pop();
    left.extend(right);
    left
}

/// strokes whose ends meet (within `gap`) heading the same way (cosine at least `cos`) joined
pub(super) fn join(mut lines: Vec<Vec<P>>, gap: f64, cos: f64) -> Vec<Vec<P>> {
    let dir_end = |l: &[P]| gx::norm(gx::sub(l[l.len() - 1], l[l.len().saturating_sub(2)]));
    loop {
        let mut merged = false;
        'outer: for i in 0..lines.len() {
            for j in 0..lines.len() {
                if i == j || lines[i].len() < 2 || lines[j].len() < 2 {
                    continue;
                }
                for rev in [false, true] {
                    let mut b = lines[j].clone();
                    if rev {
                        b.reverse();
                    }
                    let a = &lines[i];
                    let (ea, sb) = (a[a.len() - 1], b[0]);
                    let d0 = dir_end(a);
                    let d1 = gx::norm(gx::sub(b[1], b[0]));
                    if gx::dist(ea, sb) <= gap && gx::dot(d0, d1) >= cos {
                        let mut a = a.clone();
                        a.extend(b);
                        let (hi, lo) = (i.max(j), i.min(j));
                        lines.remove(hi);
                        lines.remove(lo);
                        lines.push(a);
                        merged = true;
                        break 'outer;
                    }
                }
            }
        }
        if !merged {
            return lines;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_thins_to_its_centreline() {
        // a bar 3 cells thick, 40 long
        let mut m = Mask::empty(50, 9, 0.0, 0.0, 0.1);
        for j in 3..6 {
            for i in 5..45 {
                m.v[j * 50 + i] = true;
            }
        }
        let t = thin(&m);
        assert!(t.count() < m.count() / 2);
        let l = longest(&t);
        assert_eq!(l.len(), 1);
        let s = simplify(&l[0], 0.05);
        assert!(s.iter().all(|p| (p.y - 0.45).abs() < 0.11), "{s:?}");
        assert!(gx::length(&s) > 3.5);
        assert_eq!(strokes(&t).len(), 1);
    }

    #[test]
    fn collinear_strokes_join() {
        let a = vec![P { x: 0.0, y: 0.0 }, P { x: 5.0, y: 0.0 }];
        let b = vec![P { x: 9.0, y: 0.0 }, P { x: 5.5, y: 0.0 }];
        let c = vec![P { x: 5.0, y: 1.0 }, P { x: 5.0, y: 6.0 }];
        let j = join(vec![a, b, c], 1.0, 0.9);
        assert_eq!(j.len(), 2);
        assert!(j.iter().any(|l| gx::length(l) > 8.0));
    }
}
