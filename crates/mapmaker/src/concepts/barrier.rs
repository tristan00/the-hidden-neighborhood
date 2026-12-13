//! Barriers: fences, walls and hedges, only where a source shows one. Mapped barrier lines (any
//! fact source) are drawn as mapped, with their stated material and height, else the place's
//! measured values for their kind. Hedges are also seen in the canopy height: vegetation between
//! hedge and tree height running along a lot line. Fences are also seen in lidar as thin standing
//! lines off the carriageway. No barrier is assumed.

use crate::core::claims::matches;
use crate::core::gx::{self, P};
use crate::core::map::Barrier;
use crate::core::world::World;
use anyhow::Result;
use geo::{Contains, Distance, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kind {
    height: f64,
    material: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hedge {
    canopy: String,
    band: String,
    vegetation_class: String,
    height: [f64; 2],
    /// a lot-line point has a hedge when such vegetation is this close
    reach: f64,
    /// no vegetation of tree height within this distance (a crown's tapering edge is not a hedge)
    clear: f64,
    sample: f64,
    min_len: f64,
}

/// barriers seen in a lidar raster: thin lines of cells standing between fence heights over the
/// ground (thin: gone after an opening by one cell, which keeps cars, shrubs and roofs), long and
/// mostly straight, away from buildings and from mapped barriers
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lidar {
    raster: String,
    band: String,
    /// band counting returns at fence height, and the count a cell needs
    mid_band: String,
    mid_min: f64,
    /// a cell over `roof_height` with a vegetation share under `veg_min` is roof; fence cells
    /// within `roof_gap` of a roof are its walls
    veg_band: String,
    veg_min: f64,
    roof_height: f64,
    roof_gap: f64,
    /// fence heights: the line's height is its cells' median surface height, capped at the top
    height: [f64; 2],
    /// a line traced end to end must make this length (m) ...
    min_len: f64,
    /// ... and its cells spread over it no wider than this on average (m; a blob's rim is wider)
    max_width: f64,
    /// lines this close to a building footprint (its rim) or to a mapped barrier are left out
    building_gap: f64,
    mapped_gap: f64,
    /// simplification tolerance of the traced line (m)
    simplify: f64,
    kind: String,
}

/// fences along lot lines, seen in the lidar: returns at fence height along a lot line more often
/// than in the yards beside it. Each sample along a lot line is a hit when a return at fence height
/// (not under a crown) lies within `reach` across the line; the yards' rate is the same test `probe`
/// metres to either side, pooled over the place. A run of a lot line is a fence when its hits beat
/// that rate by `z` standard deviations over at least `min_len`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LotLidar {
    raster: String,
    mid_band: String,
    veg_band: String,
    veg_min: f64,
    height_band: String,
    height: [f64; 2],
    reach: f64,
    probe: f64,
    sample: f64,
    z: f64,
    min_len: f64,
    building_gap: f64,
    kind: String,
}

/// (polyline, height) of fences along lot lines, and the yards' hit rate
fn lot_line_fences(w: &World, d: &LotLidar, blds: &geo::MultiPolygon, taken: &[Vec<P>]) -> Option<(Vec<(Vec<P>, f64)>, f64, usize)> {
    let r = w.raster(&d.raster)?;
    let (mb, vb, hb) = (r.band(&d.mid_band)?, r.band(&d.veg_band)?, r.band(&d.height_band)?);
    let pm = r.pixel_m();
    // where no fence is looked for, as a mask on the raster: the carriageway, the walls of
    // buildings, and mapped barriers
    let mut blocked = vec![false; r.w * r.h];
    let taken_mp: Vec<geo::MultiPolygon> = taken.iter().filter(|l| l.len() >= 2).map(|l| geo::Buffer::buffer(&geo::LineString::new(l.clone()), d.reach)).collect();
    for m in [w.net.carriage.clone(), geo::Buffer::buffer(blds, d.building_gap)].iter().chain(taken_mp.iter()) {
        let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(m).iter().map(|ring| ring.iter().map(|q| r.px(P { x: q[0], y: q[1] })).collect()).collect();
        crate::render::scan_fill(&rings, r.w as i64, r.h as i64, |x, y| blocked[y as usize * r.w + x as usize] = true);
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
            if m >= 1.0 && best.is_none_or(|b: f64| (o - off).abs() < (b - off).abs()) {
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
fn lidar_lines(w: &World, d: &Lidar, blds: &geo::MultiPolygon) -> Option<Vec<(Vec<P>, f64)>> {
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
fn simplify(l: &[P], tol: f64) -> Vec<P> {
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    lidar: Lidar,
    lot_lidar: LotLidar,
    kind: BTreeMap<String, Kind>,
    /// barrier types that may cross a carriageway (gates, bollards across a drive)
    on_road: String,
    /// pieces shorter than this (m) left after cutting at the carriageway are dropped
    clip_min: f64,
    /// barrier types drawn (others, like kerbs, belong to other concepts)
    types: String,
    hedge: Hedge,
    height_valid: [f64; 2],
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("barrier")?;
    let mut out: Vec<Barrier> = vec![];
    let lot_of = |w: &World, l: &[P]| -> Option<usize> {
        let m = gx::along(l, gx::length(l) / 2.0).0;
        // a barrier on a lot line belongs to the lot it bounds most: the one on its left at the middle
        let (_, t) = gx::along(l, gx::length(l) / 2.0);
        let probe = gx::add(m, gx::mul(gx::perp(t), 0.5));
        w.lots.iter().position(|lot| lot.poly.contains(&geo::Point(probe))).or_else(|| w.lots.iter().position(|lot| lot.poly.contains(&geo::Point(gx::sub(m, gx::mul(gx::perp(t), 0.5))))))
    };
    let mut clipped = 0;
    for c in w.facts.get("barrier") {
        let Some(l) = c.line() else { continue };
        let ty = c.s("type").unwrap_or("fence").to_lowercase();
        if !matches(Some(&ty), &d.types) || !geo::LineString::new(l.clone()).intersects(&w.bounds) {
            continue;
        }
        let k = d.kind.get(&ty).or_else(|| d.kind.get("fence")).unwrap();
        let mut inferred = false;
        let height = c.f("height").filter(|h| *h >= d.height_valid[0] && *h <= d.height_valid[1]).unwrap_or_else(|| {
            inferred = true;
            k.height
        });
        let material = c.s("material").map(|m| m.to_lowercase()).unwrap_or_else(|| k.material.clone());
        // a mapped barrier never runs in the carriageway (gates across a drive aside): where the two
        // disagree beyond what the walls already narrowed, the road keeps its lanes
        let line = geo::LineString::new(l.clone());
        let pieces: Vec<Vec<P>> = if matches(Some(&ty), &d.on_road) || !w.net.carriage.intersects(&line) {
            vec![l.clone()]
        } else {
            let outside = geo::BooleanOps::clip(&w.net.carriage, &geo::MultiLineString::new(vec![line]), true);
            // the clip returns pieces segment by segment: rejoin those that meet
            let mut joined: Vec<Vec<P>> = vec![];
            for q in outside.0 {
                let q = q.0;
                match joined.last_mut() {
                    Some(last) if gx::dist(*last.last().unwrap(), q[0]) < gx::gd().eps_len => last.extend_from_slice(&q[1..]),
                    _ => joined.push(q),
                }
            }
            if joined.iter().map(|q| gx::length(q)).sum::<f64>() + d.clip_min < gx::length(l) {
                clipped += 1;
                w.ledger.conflicts.push(format!("{} from {} runs into the carriageway near ({:.0}, {:.0}): the part inside left out", ty, c.source, l[0].x, l[0].y));
            }
            joined.into_iter().filter(|q| q.len() >= 2 && gx::length(q) >= d.clip_min).collect()
        };
        for l in &pieces {
            let lot = lot_of(w, l);
            out.push(Barrier { kind: ty.clone(), material: material.clone(), line: gx::line_of(l), height, gates: vec![], lot, inferred, source: c.source.clone() });
        }
    }
    w.ledger.observe("mapped barriers cut where they run into the carriageway", clipped);
    let mapped = out.len();
    // hedges along lot lines seen in the canopy height
    let mut hedges = 0;
    let canopy = w.raster(&d.hedge.canopy).cloned();
    if let (Some(r), Some(cov)) = (canopy, w.cover.clone()) {
        let band = r.band(&d.hedge.band).unwrap_or(0);
        let mapped_lines: Vec<Vec<P>> = out.iter().map(|b| b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect()).collect();
        let near_mapped = |p: P| mapped_lines.iter().any(|l| gx::line_dist(p, l) < d.hedge.reach);
        let hedge_at = |p: P| -> bool {
            let ok = |q: P| r.at(band, q).is_some_and(|h| (h as f64) >= d.hedge.height[0] && (h as f64) < d.hedge.height[1]) && cov.at(q).is_some_and(|c| c == d.hedge.vegetation_class || c == "tree");
            let k = (d.hedge.reach / r.pixel_m()).ceil() as i64;
            let found = (-k..=k).any(|dy| (-k..=k).any(|dx| ok(P { x: p.x + dx as f64 * r.pixel_m(), y: p.y + dy as f64 * r.pixel_m() })));
            // not the tapering edge of a tree crown: nothing of tree height close by
            let c = (d.hedge.clear / r.pixel_m()).ceil() as i64;
            found && !(-c..=c).any(|dy| (-c..=c).any(|dx| (dx * dx + dy * dy) as f64 * r.pixel_m().powi(2) <= d.hedge.clear.powi(2) && r.at(band, P { x: p.x + dx as f64 * r.pixel_m(), y: p.y + dy as f64 * r.pixel_m() }).is_some_and(|h| (h as f64) >= d.hedge.height[1])))
        };
        let mut done: Vec<(P, P)> = vec![];
        for li in 0..w.lots.len() {
            for poly in &w.lots[li].poly.0 {
                let ring = &poly.exterior().0;
                let mut cur: Vec<P> = vec![];
                let mut runs: Vec<Vec<P>> = vec![];
                for s in ring.windows(2) {
                    // each shared lot line once
                    if done.iter().any(|(a, b)| gx::dist(*a, s[1]) < gx::gd().eps_len.sqrt() && gx::dist(*b, s[0]) < gx::gd().eps_len.sqrt()) {
                        if cur.len() >= 2 {
                            runs.push(std::mem::take(&mut cur));
                        }
                        cur.clear();
                        continue;
                    }
                    done.push((s[0], s[1]));
                    let n = (gx::dist(s[0], s[1]) / d.hedge.sample).ceil().max(1.0) as usize;
                    for k in 0..n {
                        let (a, b) = (gx::lerp(s[0], s[1], k as f64 / n as f64), gx::lerp(s[0], s[1], (k + 1) as f64 / n as f64));
                        let m = gx::lerp(a, b, 0.5);
                        // vegetation over the carriageway is a crown over the road, not a hedge
                        if w.in_bounds(m) && hedge_at(m) && !near_mapped(m) && !w.net.carriage.contains(&geo::Point(m)) {
                            if cur.is_empty() {
                                cur.push(a);
                            }
                            cur.push(b);
                        } else if cur.len() >= 2 {
                            runs.push(std::mem::take(&mut cur));
                        } else {
                            cur.clear();
                        }
                    }
                }
                if cur.len() >= 2 {
                    runs.push(cur);
                }
                for run in runs.into_iter().filter(|r| gx::length(r) >= d.hedge.min_len) {
                    let h = run.iter().filter_map(|p| r.at(band, *p)).map(|x| x as f64).filter(|x| *x >= d.hedge.height[0]).fold(0.0, f64::max);
                    let k = d.kind.get("hedge").unwrap();
                    out.push(Barrier { kind: "hedge".into(), material: k.material.clone(), line: gx::line_of(&run), height: if h > 0.0 { h } else { k.height }, gates: vec![], lot: Some(li), inferred: false, source: d.hedge.canopy.clone() });
                    hedges += 1;
                }
            }
        }
    } else {
        w.ledger.gap("hedges from canopy height", "no canopy raster or aerial cover here");
    }
    // fences seen in the lidar, where nothing mapped stands: along lot lines, then anywhere
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let taken: Vec<Vec<P>> = out.iter().map(|b| b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect()).collect();
    match lot_line_fences(w, &d.lot_lidar, &blds, &taken) {
        Some((lines, rate, samples)) => {
            let k = d.kind.get(&d.lot_lidar.kind);
            let n = lines.len();
            for (line, h) in lines {
                let mid = gx::along(&line, gx::length(&line) / 2.0).0;
                let lot = w.lots.iter().position(|l| l.poly.contains(&geo::Point(mid)));
                let height = if h > 0.0 { h } else { k.map(|k| k.height).unwrap_or(h) };
                out.push(Barrier { kind: d.lot_lidar.kind.clone(), material: k.map(|k| k.material.clone()).unwrap_or_default(), line: gx::line_of(&line), height, gates: vec![], lot, inferred: false, source: d.lot_lidar.raster.clone() });
            }
            w.ledger.observe("fences along lot lines seen in the lidar", n);
            w.ledger.param("barrier.lot_lidar.yard_rate", serde_json::json!(rate), true, samples);
        }
        None => w.ledger.gap("fences along lot lines from lidar", format!("no {} raster with bands {}, {}, {} here", d.lot_lidar.raster, d.lot_lidar.mid_band, d.lot_lidar.veg_band, d.lot_lidar.height_band)),
    }
    match lidar_lines(w, &d.lidar, &blds) {
        Some(lines) => {
            let before: Vec<Vec<P>> = out.iter().map(|b| b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect()).collect();
            let mut n = 0;
            let k = d.kind.get(&d.lidar.kind);
            for (line, h) in lines {
                let mid = gx::along(&line, gx::length(&line) / 2.0).0;
                if before.iter().any(|l| gx::line_dist(mid, l) < d.lidar.mapped_gap) {
                    continue;
                }
                let lot = w.lots.iter().position(|l| l.poly.contains(&geo::Point(mid)));
                out.push(Barrier { kind: d.lidar.kind.clone(), material: k.map(|k| k.material.clone()).unwrap_or_default(), line: gx::line_of(&line), height: h, gates: vec![], lot, inferred: false, source: d.lidar.raster.clone() });
                n += 1;
            }
            w.ledger.observe("fences seen in the lidar (thin standing lines)", n);
        }
        None => w.ledger.gap("fences from lidar", format!("no {} raster with band {} here", d.lidar.raster, d.lidar.band)),
    }
    w.ledger.observe("barriers from a mapped line", mapped);
    w.ledger.observe("hedges along lot lines seen in the canopy height", hedges);
    for (i, b) in out.iter().enumerate() {
        if let Some(l) = b.lot {
            w.lots[l].rec.barriers.push(i);
        }
    }
    w.map.barriers = out;
    Ok(())
}
