use map::gx::{self, P};
use observe::world::World;
use super::def::LotLidar;
use observe::trace::simplify;

pub(super) fn lot_line_fences(w: &World, d: &LotLidar, blds: &geo::MultiPolygon, taken: &[Vec<P>]) -> Option<(Vec<(Vec<P>, f64)>, f64, usize)> {
    let r = w.raster(&d.raster)?;
    let (mb, vb, hb) = (r.band(&d.mid_band)?, r.band(&d.veg_band)?, r.band(&d.height_band)?);
    let pm = r.pixel_m();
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
        let e: Vec<Option<Option<f64>>> = c.iter().map(|&(p, n)| if usable(p) { let (seen, hit) = window(p, n, 0.0); seen.then_some(hit) } else { None }).collect();
        let mut todo = vec![(0usize, e.len())];
        while let Some((lo, hi)) = todo.pop() {
            let (mut best, mut cur, mut start, mut span) = (0.0, 0.0, lo, (lo, lo));
            for i in lo..hi {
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
                let mut offs: Vec<f64> = seen.iter().flatten().copied().collect();
                offs.sort_by(|a, b| a.total_cmp(b));
                let off = Some(offs[offs.len() / 2]).filter(|o| (span.0..span.1).all(|i| usable(gx::add(c[i].0, gx::mul(c[i].1, *o))))).unwrap_or(0.0);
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
