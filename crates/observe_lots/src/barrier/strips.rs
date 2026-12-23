use super::def::{Hedge, Strip};
use map::grid::Mask;
use map::gx::{self, P};
use observe::world::World;
use geo::Contains;

pub(super) type Found = (Vec<P>, f64);

pub(super) fn along_lots(w: &World, d: &Hedge, taken: &[Vec<P>], blocked: &geo::MultiPolygon) -> Option<Vec<Found>> {
    let r = w.raster(&d.canopy)?;
    let cov = w.cover.as_ref()?;
    let band = r.band(&d.band).unwrap_or(0);
    let pm = r.pixel_m();
    let near_taken = |p: P| taken.iter().any(|l| gx::line_dist(p, l) < d.reach);
    let hedge_at = |p: P, n: P| -> bool {
        let ok = |q: P| r.at(band, q).is_some_and(|h| (h as f64) >= d.height[0] && (h as f64) < d.height[1]) && cov.at(q).is_some_and(|c| c == d.vegetation_class || c == "tree");
        let k = (d.reach / pm).ceil() as i64;
        let found = (-k..=k).any(|dy| (-k..=k).any(|dx| ok(P { x: p.x + dx as f64 * pm, y: p.y + dy as f64 * pm })));
        let c = (d.clear / pm).ceil() as i64;
        let no_tall = !(-c..=c).any(|dy| (-c..=c).any(|dx| (dx * dx + dy * dy) as f64 * pm * pm <= d.clear * d.clear && r.at(band, P { x: p.x + dx as f64 * pm, y: p.y + dy as f64 * pm }).is_some_and(|h| (h as f64) >= d.height[1])));
        let side_clear = |sgn: f64| r.at(band, gx::add(p, gx::mul(n, sgn * d.clear))).is_none_or(|h| (h as f64) < d.height[0]);
        found && no_tall && (side_clear(1.0) || side_clear(-1.0))
    };
    let eps = gx::gd().eps_len.sqrt();
    let mut done: Vec<(P, P)> = vec![];
    let mut out = vec![];
    for li in 0..w.lots.len() {
        if w.lots[li].rec.dwelling == Some(false) {
            continue;
        }
        for poly in &w.lots[li].poly.0 {
            let ring = &poly.exterior().0;
            let mut cur: Vec<P> = vec![];
            let mut runs: Vec<Vec<P>> = vec![];
            for s in ring.windows(2) {
                if done.iter().any(|(a, b)| gx::dist(*a, s[1]) < eps && gx::dist(*b, s[0]) < eps) {
                    if cur.len() >= 2 {
                        runs.push(std::mem::take(&mut cur));
                    }
                    cur.clear();
                    continue;
                }
                done.push((s[0], s[1]));
                let slen = gx::dist(s[0], s[1]);
                if slen < eps {
                    continue;
                }
                let perp = gx::perp(gx::mul(gx::sub(s[1], s[0]), 1.0 / slen));
                let n = (slen / d.sample).ceil().max(1.0) as usize;
                for k in 0..n {
                    let (a, b) = (gx::lerp(s[0], s[1], k as f64 / n as f64), gx::lerp(s[0], s[1], (k + 1) as f64 / n as f64));
                    let m = gx::lerp(a, b, 0.5);
                    if w.in_bounds(m) && hedge_at(m, perp) && !near_taken(m) && !blocked.contains(&geo::Point(m)) {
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
            for run in runs.into_iter().filter(|r| gx::length(r) >= d.min_len) {
                let h = run.iter().filter_map(|p| r.at(band, *p)).map(|x| x as f64).filter(|x| *x >= d.height[0]).fold(0.0, f64::max);
                let on_front = !w.lots[li].front.is_empty() && run.iter().filter(|p| w.lots[li].front.iter().any(|(a, b)| gx::seg_dist(**p, *a, *b) <= 1.0)).count() * 2 > run.len();
                if on_front && h > 1.8 {
                    continue;
                }
                out.push((run, h));
            }
        }
    }
    Some(out)
}

pub(super) fn strip_line(d: &Strip, area: f64, cells: &geo::MultiPolygon) -> Option<(Vec<P>, f64)> {
    let (c, u, hl, hw) = gx::obb(cells)?;
    let len = 2.0 * hl;
    if len <= 0.0 {
        return None;
    }
    let width = area / len;
    let fill = area / (len * 2.0 * hw).max(f64::EPSILON);
    (width <= d.max_width && len >= d.min_len && len >= d.elongation * width && fill >= d.fill).then(|| (vec![gx::sub(c, gx::mul(u, hl)), gx::add(c, gx::mul(u, hl))], width))
}

pub(super) fn strips(w: &World, d: &Strip, keep_out: &geo::MultiPolygon) -> Option<Vec<Found>> {
    let (r, band) = d.canopy.iter().find_map(|(r, b)| w.raster(r).and_then(|r| Some((r, r.band(b)?))))?;
    let cov = w.cover.as_ref()?;
    let classes: Vec<&str> = d.classes.iter().map(String::as_str).collect();
    use rayon::prelude::*;
    let veg = cov.mask(&classes, &w.bounds, 0.0);
    let xs: Vec<Option<usize>> = (0..veg.nx).map(|i| r.col_x(veg.x0 + (i as f64 + 0.5) * veg.cell)).collect();
    let mut m = Mask::like(&veg);
    let nx = m.nx;
    m.v.par_chunks_mut(nx).enumerate().for_each(|(j, row)| {
        let Some(iy) = r.row_y(m.y0 + (j as f64 + 0.5) * m.cell) else { return };
        let vrow = &veg.v[j * nx..(j + 1) * nx];
        for i in 0..nx {
            if !vrow[i] {
                continue;
            }
            if let Some(ix) = xs[i] {
                let h = r.get(band, ix, iy) as f64;
                row[i] = h >= d.height[0] && h <= d.height[1];
            }
        }
    });
    let out_mask = Mask::of(&m, keep_out);
    let m = Mask { v: m.v.iter().zip(&out_mask.v).map(|(a, b)| *a && !*b).collect(), ..m };
    let mut out = vec![];
    for part in m.parts() {
        let area = part.len() as f64 * m.cell * m.cell;
        if area < d.min_len * m.cell {
            continue;
        }
        let poly = Mask::cells_polys(&m, &part, 0.0);
        let Some((line, _)) = strip_line(d, area, &poly) else { continue };
        if !line.iter().all(|p| w.in_bounds(*p)) {
            continue;
        }
        let mut hs: Vec<f64> = part.iter().filter_map(|&k| r.at(band, P { x: m.x0 + ((k % m.nx) as f64 + 0.5) * m.cell, y: m.y0 + ((k / m.nx) as f64 + 0.5) * m.cell })).map(|h| h as f64).collect();
        hs.sort_by(|a, b| a.total_cmp(b));
        let h = hs.get(hs.len() / 2).copied().unwrap_or(0.0);
        out.push((line, h));
    }
    Some(out)
}
