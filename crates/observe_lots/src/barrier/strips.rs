//! Hedges seen from above: vegetation of hedge height in the canopy model and the aerial cover.
//! Along lot lines, a run of lot line with such vegetation within reach (and nothing of tree
//! height close by: a crown's tapering edge is no hedge). Anywhere, a narrow, long, well-filled
//! strip of it (LOT44, VEG75): its long axis is the hedge, its height the canopy's along it.

use super::def::{Hedge, Marks, Strip};
use super::trace;
use map::grid::Mask;
use map::gx::{self, P};
use observe::world::World;
use geo::Contains;

/// (line, height or 0 when unseen, lot)
pub(super) type Found = (Vec<P>, f64, Option<usize>);

/// hedges along lot lines; None without a canopy raster or aerial cover
pub(super) fn along_lots(w: &World, d: &Hedge, taken: &[Vec<P>]) -> Option<Vec<Found>> {
    let r = w.raster(&d.canopy)?;
    let cov = w.cover.as_ref()?;
    let band = r.band(&d.band).unwrap_or(0);
    let pm = r.pixel_m();
    let near_taken = |p: P| taken.iter().any(|l| gx::line_dist(p, l) < d.reach);
    let hedge_at = |p: P| -> bool {
        let ok = |q: P| r.at(band, q).is_some_and(|h| (h as f64) >= d.height[0] && (h as f64) < d.height[1]) && cov.at(q).is_some_and(|c| c == d.vegetation_class || c == "tree");
        let k = (d.reach / pm).ceil() as i64;
        let found = (-k..=k).any(|dy| (-k..=k).any(|dx| ok(P { x: p.x + dx as f64 * pm, y: p.y + dy as f64 * pm })));
        let c = (d.clear / pm).ceil() as i64;
        found && !(-c..=c).any(|dy| (-c..=c).any(|dx| (dx * dx + dy * dy) as f64 * pm * pm <= d.clear * d.clear && r.at(band, P { x: p.x + dx as f64 * pm, y: p.y + dy as f64 * pm }).is_some_and(|h| (h as f64) >= d.height[1])))
    };
    let eps = gx::gd().eps_len.sqrt();
    let mut done: Vec<(P, P)> = vec![];
    let mut out = vec![];
    for li in 0..w.lots.len() {
        for poly in &w.lots[li].poly.0 {
            let ring = &poly.exterior().0;
            let mut cur: Vec<P> = vec![];
            let mut runs: Vec<Vec<P>> = vec![];
            for s in ring.windows(2) {
                // each shared lot line once
                if done.iter().any(|(a, b)| gx::dist(*a, s[1]) < eps && gx::dist(*b, s[0]) < eps) {
                    if cur.len() >= 2 {
                        runs.push(std::mem::take(&mut cur));
                    }
                    cur.clear();
                    continue;
                }
                done.push((s[0], s[1]));
                let n = (gx::dist(s[0], s[1]) / d.sample).ceil().max(1.0) as usize;
                for k in 0..n {
                    let (a, b) = (gx::lerp(s[0], s[1], k as f64 / n as f64), gx::lerp(s[0], s[1], (k + 1) as f64 / n as f64));
                    let m = gx::lerp(a, b, 0.5);
                    // vegetation over the carriageway is a crown over the road, not a hedge
                    if w.in_bounds(m) && hedge_at(m) && !near_taken(m) && !w.net.carriage.contains(&geo::Point(m)) {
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
                out.push((run, h, Some(li)));
            }
        }
    }
    Some(out)
}

/// what a strip of cells is: (centreline, mean width) when it is narrow, long and well filled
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

/// hedges from narrow strips of hedge-high vegetation; None without the canopy raster or the cover
pub(super) fn strips(w: &World, d: &Strip, keep_out: &geo::MultiPolygon) -> Option<Vec<Found>> {
    let (r, band) = d.canopy.iter().find_map(|(r, b)| w.raster(r).and_then(|r| Some((r, r.band(b)?))))?;
    let cov = w.cover.as_ref()?;
    let classes: Vec<&str> = d.classes.iter().map(String::as_str).collect();
    let veg = cov.mask(&classes, &w.bounds, 0.0);
    let mut m = Mask::like(&veg);
    for j in 0..m.ny {
        for i in 0..m.nx {
            let k = j * m.nx + i;
            if !veg.v[k] {
                continue;
            }
            let p = P { x: m.x0 + (i as f64 + 0.5) * m.cell, y: m.y0 + (j as f64 + 0.5) * m.cell };
            m.v[k] = r.at(band, p).is_some_and(|h| (h as f64) >= d.height[0] && (h as f64) <= d.height[1]);
        }
    }
    let out_mask = Mask::of(&m, keep_out);
    let m = Mask { v: m.v.iter().zip(&out_mask.v).map(|(a, b)| *a && !*b).collect(), ..m };
    let mut out = vec![];
    for part in m.parts() {
        let area = part.len() as f64 * m.cell * m.cell;
        if area < d.min_len * m.cell {
            continue;
        }
        let poly = Mask::from_cells(&m, &part).polys(0.0);
        let Some((line, _)) = strip_line(d, area, &poly) else { continue };
        if !line.iter().all(|p| w.in_bounds(*p)) {
            continue;
        }
        let mut hs: Vec<f64> = part.iter().filter_map(|&k| r.at(band, P { x: m.x0 + ((k % m.nx) as f64 + 0.5) * m.cell, y: m.y0 + ((k / m.nx) as f64 + 0.5) * m.cell })).map(|h| h as f64).collect();
        hs.sort_by(|a, b| a.total_cmp(b));
        let h = hs.get(hs.len() / 2).copied().unwrap_or(0.0);
        let mid = gx::lerp(line[0], line[1], 0.5);
        let lot = w.lots.iter().position(|l| l.poly.contains(&geo::Point(mid)));
        out.push((line, h, lot));
    }
    Some(out)
}

/// barrier marks a yard model draws on the imagery (LOT52): each mark class thresholded, thinned to
/// strokes, strokes that meet in line joined, simplified; the height is the surface's along it.
/// (kind, line, height or 0); Err(why) where the model's raster is missing
pub(super) fn marks(w: &World, d: &Marks) -> Result<Vec<(String, Vec<P>, f64)>, String> {
    let r = w.raster(&d.raster).ok_or_else(|| format!("no {} raster here: the yard model is trained by tools/setup.py (not set up yet)", d.raster))?;
    let ndsm = w.raster(&d.height_raster).and_then(|h| Some((h, h.band(&d.height_band)?)));
    let pm = r.pixel_m();
    let mut out = vec![];
    for (kind, band) in &d.classes {
        let b = r.band(band).ok_or_else(|| format!("the {} raster has no band {band}", d.raster))?;
        // the model's grid as a mask, in map coordinates (rows south first)
        let p0 = r.at_px(0.0, (r.h - 1) as f64);
        let mut m = Mask::empty(r.w, r.h, p0.x - pm / 2.0, p0.y - pm / 2.0, pm);
        for j in 0..r.h {
            for i in 0..r.w {
                m.v[j * r.w + i] = r.get(b, i, r.h - 1 - j) as f64 >= d.threshold;
            }
        }
        let lines = trace::join(trace::strokes(&trace::thin(&m)), d.join_gap, d.join_cos);
        for l in lines {
            let l = trace::simplify(&l, d.simplify);
            if gx::length(&l) < d.min_len || !l.iter().all(|p| w.in_bounds(*p)) {
                continue;
            }
            let mut hs: Vec<f64> = match ndsm {
                Some((h, hb)) => trace_samples(&l, pm).iter().filter_map(|p| h.at(hb, *p)).map(|v| v as f64).collect(),
                None => vec![],
            };
            hs.sort_by(|a, b| a.total_cmp(b));
            let top = hs.get(((hs.len() as f64 - 1.0) * d.q_height).round().max(0.0) as usize).copied().unwrap_or(0.0);
            out.push((kind.clone(), l, top));
        }
    }
    Ok(out)
}

fn trace_samples(l: &[P], step: f64) -> Vec<P> {
    let len = gx::length(l);
    let n = (len / step).ceil().max(1.0) as usize;
    (0..=n).map(|k| gx::along(l, len * k as f64 / n as f64).0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::barrier::def::Def;
    use geo::Area;

    #[test]
    fn a_narrow_long_strip_is_a_hedge_a_bed_is_not() {
        let d: Def = crate::test_def("barrier");
        let s = &d.strip;
        let strip = gx::mp(gx::rect_poly(0.0, 0.0, 12.0, 1.2));
        let (l, wd) = strip_line(s, 12.0 * 1.2, &strip).unwrap();
        assert!((gx::length(&l) - 12.0).abs() < 1e-6 && (wd - 1.2).abs() < 1e-6);
        let bed = gx::mp(gx::rect_poly(0.0, 0.0, 6.0, 4.0));
        assert!(strip_line(s, 24.0, &bed).is_none());
        // an L of two arms fills its box badly
        let l_shape = gx::union_all(&[gx::mp(gx::rect_poly(0.0, 0.0, 12.0, 1.0)), gx::mp(gx::rect_poly(0.0, 0.0, 1.0, 12.0))]);
        assert!(strip_line(s, l_shape.unsigned_area(), &l_shape).is_none());
    }
}
