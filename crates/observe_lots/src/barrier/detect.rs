//! Barriers no source maps, seen in the lidar: fences along lot lines (returns at fence height
//! more often than in the yards beside them) and thin standing lines anywhere.

use map::gx::{self, P};
use observe::world::World;
use geo::{Contains, Distance};
use super::{Lidar, LotLidar};

/// (polyline, height) of fences along lot lines, and the yards' hit rate
pub(super) fn lot_line_fences(w: &World, d: &LotLidar, blds: &geo::MultiPolygon, taken: &[Vec<P>]) -> Option<(Vec<(Vec<P>, f64)>, f64, usize)> {
    let r = w.raster(&d.raster)?;
    let (mb, vb, hb) = (r.band(&d.mid_band)?, r.band(&d.veg_band)?, r.band(&d.height_band)?);
    let pm = r.pixel_m();
    // where no fence is looked for, as a mask on the raster: the carriageway, the walls of
    // buildings, and mapped barriers
    let mut blocked = vec![false; r.w * r.h];
    let taken_mp: Vec<geo::MultiPolygon> = taken.iter().filter(|l| l.len() >= 2).map(|l| geo::Buffer::buffer(&geo::LineString::new(l.clone()), d.reach)).collect();
    for m in [w.net.carriage.clone(), geo::Buffer::buffer(blds, d.building_gap)].iter().chain(taken_mp.iter()) {
        let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(m).iter().map(|ring| ring.iter().map(|q| r.px(P { x: q[0], y: q[1] })).collect()).collect();
        map::scan::scan_fill(&rings, r.w as i64, r.h as i64, |x, y| blocked[y as usize * r.w + x as usize] = true);
    }
    let free = |p: P| {
        let (x, y) = r.px(p);
        x >= 0.0 && y >= 0.0 && (x as usize) < r.w && (y as usize) < r.h && !blocked[y as usize * r.w + x as usize]
    };
    // a return at fence height not under a crown, somewhere across the window centred `off` from p
    let window = |p: P, n: P, off: f64| -> (bool, Option<f64>) {
        let k = (d.reach / pm).ceil() as i64;
        let mut seen = false;
        let mut best: Option<f64> = None;
        for j in -k..=k {
            let o = off + j as f64 * pm;
            let q = gx::add(p, gx::mul(n, o));
            let (Some(m), Some(v)) = (r.at(mb, q), r.at(vb, q)) else { continue };
            if (v as f64) >= d.veg_min {
                continue;
            }
            seen = true;
            if (m as f64) >= d.min_hits && best.is_none_or(|b: f64| (o - off).abs() < (b - off).abs()) {
                best = Some(o);
            }
        }
        (seen, best)
    };
    let usable = |p: P| w.in_bounds(p) && free(p);
    // lot lines once each, as chains of samples: (point, unit normal)
    let mut done: Vec<(P, P)> = vec![];
    let mut chains: Vec<Vec<(P, P)>> = vec![];
    let eps = gx::gd().eps_len.sqrt();
    for lot in &w.lots {
        for poly in &lot.poly.0 {
            let mut cur: Vec<(P, P)> = vec![];
            for s in poly.exterior().0.windows(2) {
                if done.iter().any(|(a, b)| (gx::dist(*a, s[1]) < eps && gx::dist(*b, s[0]) < eps) || (gx::dist(*a, s[0]) < eps && gx::dist(*b, s[1]) < eps)) {
                    if !cur.is_empty() {
                        chains.push(std::mem::take(&mut cur));
                    }
                    continue;
                }
                done.push((s[0], s[1]));
                let len = gx::dist(s[0], s[1]);
                if len < eps {
                    continue;
                }
                let t = gx::mul(gx::sub(s[1], s[0]), 1.0 / len);
                let n = P { x: -t.y, y: t.x };
                let k = (len / d.sample).ceil().max(1.0) as usize;
                for i in 0..k {
                    cur.push((gx::lerp(s[0], s[1], (i as f64 + 0.5) / k as f64), n));
                }
            }
            if !cur.is_empty() {
                chains.push(cur);
            }
        }
    }
    // the yards' rate, pooled
    let (mut bh, mut bn) = (0usize, 0usize);
    for c in &chains {
        for &(p, n) in c {
            if !usable(p) {
                continue;
            }
            for off in [-d.probe, d.probe] {
                let q = gx::add(p, gx::mul(n, off));
                if !usable(q) {
                    continue;
                }
                let (seen, hit) = window(p, n, off);
                if seen {
                    bn += 1;
                    bh += usize::from(hit.is_some());
                }
            }
        }
    }
    if bn == 0 {
        return Some((vec![], 0.0, 0));
    }
    let b = bh as f64 / bn as f64;
    let mut out = vec![];
    for c in &chains {
        // per sample: None unseen, Some(None) miss, Some(Some(offset)) hit
        let e: Vec<Option<Option<f64>>> = c.iter().map(|&(p, n)| if usable(p) { let (seen, hit) = window(p, n, 0.0); seen.then_some(hit) } else { None }).collect();
        // runs: the best-scoring stretch (hits minus the yards' rate), then the parts either side
        let mut todo = vec![(0usize, e.len())];
        while let Some((lo, hi)) = todo.pop() {
            let (mut best, mut cur, mut start, mut span) = (0.0, 0.0, lo, (lo, lo));
            for i in lo..hi {
                // an unusable sample (a building, the road, a mapped barrier) ends a run
                let Some(x) = e[i] else {
                    cur = 0.0;
                    start = i + 1;
                    continue;
                };
                let s = if x.is_some() { 1.0 - b } else { -b };
                if cur <= 0.0 {
                    cur = 0.0;
                    start = i;
                }
                cur += s;
                if cur > best {
                    best = cur;
                    span = (start, i + 1);
                }
            }
            if span.1 <= span.0 {
                continue;
            }
            let seen: Vec<Option<f64>> = e[span.0..span.1].iter().flatten().copied().collect();
            let (n, k) = (seen.len() as f64, seen.iter().filter(|x| x.is_some()).count() as f64);
            let len = (span.1 - span.0) as f64 * d.sample;
            let z = (k - n * b) / (n * b * (1.0 - b)).sqrt().max(f64::EPSILON);
            if len >= d.min_len && z >= d.z {
                // the fence stands where its returns are: the line moved by their median offset
                let mut offs: Vec<f64> = seen.iter().flatten().copied().collect();
                offs.sort_by(|a, b| a.total_cmp(b));
                // not moved onto the road, a wall or a mapped barrier
                let off = Some(offs[offs.len() / 2]).filter(|o| (span.0..span.1).all(|i| usable(gx::add(c[i].0, gx::mul(c[i].1, *o))))).unwrap_or(0.0);
                // a chain turns at lot corners: every sample's moved point, simplified
                let pts: Vec<P> = (span.0..span.1).map(|i| gx::add(c[i].0, gx::mul(c[i].1, off))).collect();
                let mut hs: Vec<f64> = (span.0..span.1).filter_map(|i| r.at(hb, gx::add(c[i].0, gx::mul(c[i].1, off)))).map(|h| h as f64).filter(|h| *h >= d.height[0] && *h <= d.height[1]).collect();
                hs.sort_by(|a, b| a.total_cmp(b));
                let h = hs.get(hs.len() / 2).copied().unwrap_or(0.0);
                out.push((simplify(&pts, d.sample / 2.0), h));
                todo.push((lo, span.0));
                todo.push((span.1, hi));
            }
        }
    }
    Some((out, b, bn))
}

/// thin standing lines in the lidar: (polyline, median height)
pub(super) fn lidar_lines(w: &World, d: &Lidar, blds: &geo::MultiPolygon) -> Option<Vec<(Vec<P>, f64)>> {
    let r = w.raster(&d.raster)?;
    let b = r.band(&d.band)?;
    let (nx, ny) = (r.w, r.h);
    let hv = |i: usize| r.data[b].get(i) as f64;
    // standing at fence height: returns in the band's height range (even under a crown)
    let mb = r.band(&d.mid_band)?;
    let vb = r.band(&d.veg_band)?;
    // roofs: cells above roof height whose returns are single (foliage splits pulses); a facade's
    // returns at fence height beside them are walls, not fences
    let roof: Vec<bool> = (0..nx * ny).map(|i| hv(i) >= d.roof_height && (r.data[vb].get(i) as f64) < d.veg_min).collect();
    let rk = (d.roof_gap / r.pixel_m()).ceil() as i64;
    let near_roof = |i: usize| -> bool {
        let (x, y) = ((i % nx) as i64, (i / nx) as i64);
        (-rk..=rk).any(|dy| (-rk..=rk).any(|dx| {
            let (u, t) = (x + dx, y + dy);
            u >= 0 && t >= 0 && (u as usize) < nx && (t as usize) < ny && roof[t as usize * nx + u as usize]
        }))
    };
    // returns at fence height count under open sky or a roof edge, not under a crown, where
    // trunks, branches and shrubs give them too
    let m: Vec<bool> = (0..nx * ny)
        .map(|i| {
            let v = hv(i);
            let under_crown = (r.data[vb].get(i) as f64) >= d.veg_min;
            ((v >= d.height[0] && v <= d.height[1]) || (r.data[mb].get(i) as f64 >= d.mid_min && !under_crown)) && !roof[i]
        })
        .collect();
    // opening by a 3x3 square: erode then dilate
    let morph = |src: &[bool], grow: bool| -> Vec<bool> {
        let mut out = vec![false; src.len()];
        for y in 0..ny {
            for x in 0..nx {
                let mut v = !grow;
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let (u, t) = (x as i64 + dx, y as i64 + dy);
                        let s = u >= 0 && t >= 0 && (u as usize) < nx && (t as usize) < ny && src[t as usize * nx + u as usize];
                        if grow { v |= s } else { v &= s }
                    }
                }
                out[y * nx + x] = v;
            }
        }
        out
    };
    let opened = morph(&morph(&m, false), true);
    // on a carriageway, low thin returns are vehicles and road furniture, not fences
    let carriage = &w.net.carriage;
    let thin: Vec<bool> = (0..nx * ny).map(|i| m[i] && !opened[i] && !near_roof(i) && !carriage.contains(&geo::Point(r.at_px((i % nx) as f64, (i / nx) as f64)))).collect();
    let pm = r.pixel_m();
    let nb = |i: usize| -> Vec<usize> {
        let (x, y) = ((i % nx) as i64, (i / nx) as i64);
        let mut v = vec![];
        for dy in -1i64..=1 {
            for dx in -1i64..=1 {
                let (u, t) = (x + dx, y + dy);
                if (dx, dy) != (0, 0) && u >= 0 && t >= 0 && (u as usize) < nx && (t as usize) < ny {
                    v.push(t as usize * nx + u as usize);
                }
            }
        }
        v
    };
    let mut seen = vec![false; nx * ny];
    let mut out = vec![];
    for start in 0..nx * ny {
        if !thin[start] || seen[start] {
            continue;
        }
        // the component
        let mut comp = vec![start];
        seen[start] = true;
        let mut k = 0;
        while k < comp.len() {
            for j in nb(comp[k]) {
                if thin[j] && !seen[j] {
                    seen[j] = true;
                    comp.push(j);
                }
            }
            k += 1;
        }
        if (comp.len() as f64) * pm < d.min_len {
            continue;
        }
        // trace: the farthest cell from any cell, then the farthest from that, and the path between
        let inc: std::collections::HashSet<usize> = comp.iter().copied().collect();
        let bfs = |from: usize| -> (usize, std::collections::HashMap<usize, usize>) {
            let mut prev = std::collections::HashMap::new();
            prev.insert(from, from);
            let mut q = std::collections::VecDeque::from([from]);
            let mut last = from;
            while let Some(c) = q.pop_front() {
                last = c;
                for j in nb(c) {
                    if inc.contains(&j) && !prev.contains_key(&j) {
                        prev.insert(j, c);
                        q.push_back(j);
                    }
                }
            }
            (last, prev)
        };
        let (a, _) = bfs(comp[0]);
        let (bend, prev) = bfs(a);
        let mut path = vec![bend];
        while *path.last().unwrap() != a {
            path.push(prev[path.last().unwrap()]);
        }
        let pts: Vec<P> = path.iter().map(|&i| r.at_px((i % nx) as f64, (i / nx) as f64)).collect();
        if comp.len() as f64 * pm * pm / gx::length(&pts).max(pm) > d.max_width {
            continue;
        }
        let line = simplify(&pts, d.simplify);
        if gx::length(&line) < d.min_len || !line.iter().all(|p| w.in_bounds(*p)) {
            continue;
        }
        if line.iter().any(|p| blds.contains(&geo::Point(*p)) || geo::Euclidean.distance(&geo::Point(*p), blds) < d.building_gap) {
            continue;
        }
        let mut hs: Vec<f64> = comp.iter().map(|&i| hv(i).min(d.height[1])).collect();
        hs.sort_by(|x, y| x.total_cmp(y));
        out.push((line, hs[hs.len() / 2]));
    }
    Some(out)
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
