//! Retaining walls no source maps, where the lidar's ground steps (LOT56, VEG119): cells where the
//! ground rises steeply between two flat terraces, thinned to the steepest cell across the step,
//! chained along it, fitted with a straight line. The wall's height is the median drop; its high
//! side is recorded. Only where the survey is dense enough that the ground between returns is not
//! interpolated over the step.

use super::def::Steps;
use map::gx::{self, P};
use observe::world::World;

/// a retaining wall seen in the ground: its line, height and whether the high ground is on the left
/// of the line's direction
#[derive(Debug, Clone)]
pub(super) struct Step {
    pub line: Vec<P>,
    pub height: f64,
    pub high_left: bool,
}

/// the ground grid the detector reads: elevation where a ground return fell (None elsewhere)
pub(super) struct Ground<'a> {
    pub nx: usize,
    pub ny: usize,
    pub cell: f64,
    pub z: &'a dyn Fn(usize, usize) -> Option<f64>,
    pub centre: &'a dyn Fn(usize, usize) -> P,
}

/// the steps in a ground grid
pub(super) fn find(d: &Steps, g: &Ground) -> Vec<Step> {
    let (w, h) = (g.nx, g.ny);
    let at = |x: f64, y: f64| -> Option<f64> {
        let (i, j) = (x.round(), y.round());
        if i < 0.0 || j < 0.0 || i as usize >= w || j as usize >= h {
            return None;
        }
        (g.z)(i as usize, j as usize)
    };
    let (near, far) = (d.near / g.cell, d.far / g.cell);
    let mut grad = vec![0.0f64; w * h];
    let mut drop = vec![0.0f64; w * h];
    let mut dir = vec![P { x: 0.0, y: 0.0 }; w * h];
    for j in 0..h {
        for i in 0..w {
            let (x, y) = (i as f64, j as f64);
            let (Some(xm), Some(xp), Some(ym), Some(yp)) = (at(x - 1.0, y), at(x + 1.0, y), at(x, y - 1.0), at(x, y + 1.0)) else { continue };
            // rise per metre across the cell
            let (gx_, gy_) = ((xp - xm) / (2.0 * g.cell), (yp - ym) / (2.0 * g.cell));
            let mag = gx_.hypot(gy_);
            if mag < d.grad[0] || mag > d.grad[1] {
                continue;
            }
            let u = P { x: gx_ / mag, y: gy_ / mag };
            let (Some(hi1), Some(hi2), Some(lo1), Some(lo2)) = (at(x + u.x * near, y + u.y * near), at(x + u.x * far, y + u.y * far), at(x - u.x * near, y - u.y * near), at(x - u.x * far, y - u.y * far)) else { continue };
            let dz = hi1 - lo1;
            // a step between two flat terraces, not a slope
            if dz >= d.drop[0] && dz <= d.drop[1] && (hi2 - hi1).abs() < d.flat * dz && (lo1 - lo2).abs() < d.flat * dz {
                grad[j * w + i] = mag;
                drop[j * w + i] = dz;
                dir[j * w + i] = u;
            }
        }
    }
    // the steepest cell across the step
    let mut ridge = vec![false; w * h];
    for j in 1..h.saturating_sub(1) {
        for i in 1..w.saturating_sub(1) {
            let c = j * w + i;
            if grad[c] <= 0.0 {
                continue;
            }
            let (di, dj) = (dir[c].x.round() as i64, dir[c].y.round() as i64);
            let a = (j as i64 + dj) as usize * w + (i as i64 + di) as usize;
            let b = (j as i64 - dj) as usize * w + (i as i64 - di) as usize;
            ridge[c] = grad[c] >= grad[a] && grad[c] > grad[b];
        }
    }
    let mut seen = vec![false; w * h];
    let mut out = vec![];
    for s in 0..w * h {
        if !ridge[s] || seen[s] {
            continue;
        }
        let mut stack = vec![s];
        let mut comp = vec![];
        seen[s] = true;
        let d0 = dir[s];
        while let Some(c) = stack.pop() {
            comp.push(c);
            let (i, j) = ((c % w) as i64, (c / w) as i64);
            for dj in -1i64..=1 {
                for di in -1i64..=1 {
                    let (u, t) = (i + di, j + dj);
                    if (di, dj) == (0, 0) || u < 0 || t < 0 || u as usize >= w || t as usize >= h {
                        continue;
                    }
                    let nb = t as usize * w + u as usize;
                    if ridge[nb] && !seen[nb] && gx::dot(d0, dir[nb]) > d.dir_cos {
                        seen[nb] = true;
                        stack.push(nb);
                    }
                }
            }
        }
        if comp.len() < d.min_cells {
            continue;
        }
        let pts: Vec<P> = comp.iter().map(|&c| (g.centre)(c % w, c / w)).collect();
        let n = pts.len() as f64;
        let mean = P { x: pts.iter().map(|p| p.x).sum::<f64>() / n, y: pts.iter().map(|p| p.y).sum::<f64>() / n };
        let (sxx, sxy, syy) = pts.iter().fold((0.0, 0.0, 0.0), |a, p| {
            let (dx, dy) = (p.x - mean.x, p.y - mean.y);
            (a.0 + dx * dx, a.1 + dx * dy, a.2 + dy * dy)
        });
        let th = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        let u = P { x: th.cos(), y: th.sin() };
        let ts: Vec<f64> = pts.iter().map(|p| gx::dot(gx::sub(*p, mean), u)).collect();
        let (t0, t1) = (ts.iter().cloned().fold(f64::MAX, f64::min), ts.iter().cloned().fold(f64::MIN, f64::max));
        let rms = (pts.iter().map(|p| gx::dot(gx::sub(*p, mean), gx::perp(u)).powi(2)).sum::<f64>() / n).sqrt();
        if t1 - t0 < d.min_len || rms > d.max_rms {
            continue;
        }
        let mut hs: Vec<f64> = comp.iter().map(|&c| drop[c]).collect();
        hs.sort_by(|a, b| a.total_cmp(b));
        let up = comp.iter().fold(P { x: 0.0, y: 0.0 }, |a, &c| gx::add(a, dir[c]));
        // the raster's rows may run south: the uphill direction is taken in map coordinates
        let (a, b) = (gx::add(mean, gx::mul(u, t0)), gx::add(mean, gx::mul(u, t1)));
        out.push(Step { line: vec![a, b], height: hs[hs.len() / 2], high_left: gx::cross(u, up) > 0.0 });
    }
    out
}

/// the steps in a place's lidar; Err(why) where the survey cannot show them
pub(super) fn retaining_walls(w: &World, d: &Steps, blocked: &dyn Fn(P) -> bool) -> Result<Vec<Step>, String> {
    let r = w.raster(&d.raster).ok_or(format!("no {} raster here", d.raster))?;
    let (zb, gb, db) = match (r.band(&d.dtm_band), r.band(&d.ground_band), r.band(&d.density_band)) {
        (Some(a), Some(b), Some(c)) => (a, b, c),
        _ => return Err(format!("no {} raster with bands {}, {}, {} here", d.raster, d.dtm_band, d.ground_band, d.density_band)),
    };
    let pm = r.pixel_m();
    let dens: Vec<f64> = (0..r.w * r.h).map(|i| r.data[db].get(i) as f64).filter(|v| *v > 0.0).collect();
    let density = dens.iter().sum::<f64>() / dens.len().max(1) as f64 / (pm * pm);
    if density < d.min_density {
        return Err(format!("the survey has {density:.1} returns/m2, under {} (the ground between returns is interpolated over steps)", d.min_density));
    }
    // map coordinates, south row first, so the uphill direction is the map's
    let z = |i: usize, j: usize| -> Option<f64> {
        let y = r.h - 1 - j;
        let p = r.at_px(i as f64, y as f64);
        (r.get(gb, i, y) > 0.0 && !blocked(p)).then(|| r.get(zb, i, y) as f64).filter(|v| v.is_finite())
    };
    let centre = |i: usize, j: usize| r.at_px(i as f64, (r.h - 1 - j) as f64);
    let g = Ground { nx: r.w, ny: r.h, cell: pm, z: &z, centre: &centre };
    Ok(find(d, &g).into_iter().filter(|s| s.line.iter().all(|p| w.in_bounds(*p))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::barrier::def::Def;

    #[test]
    fn a_terrace_step_is_a_wall_and_a_slope_is_not() {
        let d: Def = crate::test_def("barrier");
        let d = d.steps;
        let (nx, ny, cell) = (60, 60, 0.5);
        // ground 1.5 m higher north of y = 15 m, flat either side
        let step = |_: usize, j: usize| Some(if j as f64 * cell >= 15.0 { 1.5 } else { 0.0 });
        let centre = |i: usize, j: usize| P { x: i as f64 * cell, y: j as f64 * cell };
        let s = find(&d, &Ground { nx, ny, cell, z: &step, centre: &centre });
        assert_eq!(s.len(), 1, "{s:?}");
        assert!((s[0].height - 1.5).abs() < 0.01);
        assert!(gx::length(&s[0].line) > 20.0);
        let (a, b) = (s[0].line[0], s[0].line[1]);
        // the high ground (north) is on the left of a line running east, on the right of one west
        assert_eq!(s[0].high_left, b.x > a.x);
        // an even slope of the same rise is no step
        let slope = |_: usize, j: usize| Some(j as f64 * cell * 0.1);
        assert!(find(&d, &Ground { nx, ny, cell, z: &slope, centre: &centre }).is_empty());
    }
}
