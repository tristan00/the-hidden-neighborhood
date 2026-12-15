use map::gx::{self, P};
use observe::world::{Frame, World};
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    reach: f64,
    sample: f64,
    min_len: f64,
    access_reach: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("frontage")?;
    let mut outer = gx::SegIndex::new();
    outer.add_mp(&w.net.outer, 0);
    let mut edges = gx::SegIndex::new();
    for (ei, e) in w.net.edges.iter().enumerate() {
        edges.add_line(&e.pts, ei);
    }
    let mut walls = gx::SegIndex::new();
    for (li, l) in w.lots.iter().enumerate() {
        walls.add_mp(&l.poly, li);
    }
    let bld_tag = usize::MAX;
    for b in &w.bld {
        walls.add_mp(&b.poly, bld_tag);
    }
    let (mut fronted, mut landlocked) = (0, 0);
    for li in 0..w.lots.len() {
        let mut runs: Vec<Vec<P>> = vec![];
        for poly in &w.lots[li].poly.0 {
            let ring = &poly.exterior().0;
            let mut cur: Vec<P> = vec![];
            for s in ring.windows(2) {
                let n = (gx::dist(s[0], s[1]) / d.sample).ceil().max(1.0) as usize;
                for k in 0..n {
                    let (a, b) = (gx::lerp(s[0], s[1], k as f64 / n as f64), gx::lerp(s[0], s[1], (k + 1) as f64 / n as f64));
                    let m = gx::lerp(a, b, 0.5);
                    let on = outer.near(m, d.reach).is_some_and(|(q, dist, _)| {
                        let dir = gx::norm(gx::sub(q, m));
                        dist <= gx::gd().eps_len || walls.ray(gx::add(m, gx::mul(dir, gx::gd().eps_len.sqrt())), dir, dist).is_none_or(|(_, t)| t == li)
                    });
                    if on {
                        if cur.is_empty() {
                            cur.push(a);
                        }
                        cur.push(b);
                    } else if !cur.is_empty() {
                        runs.push(std::mem::take(&mut cur));
                    }
                }
            }
            if !cur.is_empty() {
                if let Some(first) = runs.first_mut().filter(|f| gx::dist(f[0], *cur.last().unwrap()) < gx::gd().eps_len.sqrt()) {
                    cur.extend(first.iter().skip(1));
                    *first = cur;
                } else {
                    runs.push(cur);
                }
            }
        }
        runs.retain(|r| gx::length(r) >= d.min_len);
        runs.iter_mut().for_each(|r| r.dedup_by(|a, b| gx::dist(*a, *b) < gx::gd().eps_len));
        let lot = &mut w.lots[li];
        lot.front = runs.iter().flat_map(|r| r.windows(2).map(|s| (s[0], s[1]))).collect();
        lot.rec.frontage = runs.iter().map(|r| gx::line_of(r)).collect();
        let longest = runs.iter().max_by(|a, b| gx::length(a).total_cmp(&gx::length(b)));
        let probe = match longest {
            Some(r) => Some(gx::along(r, gx::length(r) / 2.0).0),
            None => {
                landlocked += 1;
                lot.flag("no_frontage");
                let c = geo::Centroid::centroid(&lot.poly).map(|p| p.0);
                c.and_then(|c| outer.near(c, d.access_reach).map(|(q, _, _)| q)).inspect(|q| lot.access = Some(*q))
            }
        };
        if !runs.is_empty() {
            fronted += 1;
        }
        lot.rec.street = probe.and_then(|p| edges.near(p, d.access_reach)).map(|(_, _, ei)| w.net.edges[ei].street);
        if let (Some(h), Some(target)) = (lot.house, probe) {
            if let Some((c, u, a, b)) = gx::obb(&w.bld[h].poly) {
                let v = gx::norm(gx::sub(target, c));
                let cands = [(u, a), (gx::mul(u, -1.0), a), (gx::perp(u), b), (gx::mul(gx::perp(u), -1.0), b)];
                let (n, ext) = cands.iter().copied().max_by(|x, y| gx::dot(x.0, v).total_cmp(&gx::dot(y.0, v))).unwrap();
                lot.frame = Some(Frame { c, n, d_front: ext });
            }
        }
    }
    w.ledger.observe("lots with street frontage", fronted);
    w.ledger.observe("lots with no frontage (reached across neighbouring land)", landlocked);
    Ok(())
}
