use super::def::Steps;
use map::gx::{self, P};
use observe::world::World;

#[derive(Debug, Clone)]
pub(super) struct Step {
    pub line: Vec<P>,
    pub height: f64,
    pub high_left: bool,
}

pub(super) struct Ground<'a> {
    pub nx: usize,
    pub ny: usize,
    pub cell: f64,
    pub z: &'a dyn Fn(usize, usize) -> Option<f64>,
    pub centre: &'a dyn Fn(usize, usize) -> P,
}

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
            let (gx_, gy_) = ((xp - xm) / (2.0 * g.cell), (yp - ym) / (2.0 * g.cell));
            let mag = gx_.hypot(gy_);
            if mag < d.grad[0] || mag > d.grad[1] {
                continue;
            }
            let u = P { x: gx_ / mag, y: gy_ / mag };
            let (Some(hi1), Some(hi2), Some(lo1), Some(lo2)) = (at(x + u.x * near, y + u.y * near), at(x + u.x * far, y + u.y * far), at(x - u.x * near, y - u.y * near), at(x - u.x * far, y - u.y * far)) else { continue };
            let dz = hi1 - lo1;
            if dz >= d.drop[0] && dz <= d.drop[1] && (hi2 - hi1).abs() < d.flat * dz && (lo1 - lo2).abs() < d.flat * dz {
                grad[j * w + i] = mag;
                drop[j * w + i] = dz;
                dir[j * w + i] = u;
            }
        }
    }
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
        let (a, b) = (gx::add(mean, gx::mul(u, t0)), gx::add(mean, gx::mul(u, t1)));
        out.push(Step { line: vec![a, b], height: hs[hs.len() / 2], high_left: gx::cross(u, up) > 0.0 });
    }
    out
}

pub(super) fn retaining_walls(w: &World, d: &Steps, blocked: &(dyn Fn(P) -> bool + Sync)) -> Result<Vec<Step>, String> {
    use rayon::prelude::*;
    let r = w.raster(&d.raster).ok_or(format!("no {} raster here", d.raster))?;
    let (zb, gb, db) = match (r.band(&d.dtm_band), r.band(&d.ground_band), r.band(&d.density_band)) {
        (Some(a), Some(b), Some(c)) => (a, b, c),
        _ => return Err(format!("no {} raster with bands {}, {}, {} here", d.raster, d.dtm_band, d.ground_band, d.density_band)),
    };
    let pm = r.pixel_m();
    let (mut dsum, mut dcnt) = (0.0f64, 0usize);
    for i in 0..r.w * r.h {
        let v = r.data[db].get(i) as f64;
        if v > 0.0 {
            dsum += v;
            dcnt += 1;
        }
    }
    let density = dsum / dcnt.max(1) as f64 / (pm * pm);
    if density < d.min_density {
        return Err(format!("the survey has {density:.1} returns/m2, under {} (the ground between returns is interpolated over steps)", d.min_density));
    }
    let xs: Vec<f64> = (0..r.w).map(|i| r.at_px_x(i as f64)).collect();
    let ys: Vec<f64> = (0..r.h).map(|j| r.at_px_y((r.h - 1 - j) as f64)).collect();
    let mut z_grid = vec![f64::NAN; r.w * r.h];
    z_grid.par_chunks_mut(r.w).enumerate().for_each(|(j, row)| {
        let y = r.h - 1 - j;
        let py = ys[j];
        for i in 0..r.w {
            if r.get(gb, i, y) > 0.0 && !blocked(P { x: xs[i], y: py }) {
                let v = r.get(zb, i, y) as f64;
                if v.is_finite() {
                    row[i] = v;
                }
            }
        }
    });
    let z = |i: usize, j: usize| -> Option<f64> {
        let v = z_grid[j * r.w + i];
        v.is_finite().then_some(v)
    };
    let centre = |i: usize, j: usize| P { x: xs[i], y: ys[j] };
    let g = Ground { nx: r.w, ny: r.h, cell: pm, z: &z, centre: &centre };
    let built_lots: Vec<&geo::MultiPolygon> = w.lots.iter().filter(|l| !l.rec.buildings.is_empty()).map(|l| &l.poly).collect();
    let mut built_edges = gx::SegIndex::new();
    for poly in &built_lots {
        built_edges.add_mp(poly, 0);
    }
    for b in &w.bld {
        built_edges.add_mp(&b.poly, 0);
    }
    let park_polys: Vec<geo::MultiPolygon> = ["landuse", "leisure", "natural"]
        .into_iter()
        .flat_map(|k| w.facts.get(k).iter())
        .filter(|c| {
            let v = c.s("use").or_else(|| c.s("type")).or_else(|| c.s("leisure")).or_else(|| c.s("natural")).unwrap_or("");
            matches!(v, "park" | "forest" | "wood" | "woods" | "meadow" | "grass" | "recreation_ground" | "village_green" | "nature_reserve" | "scrub" | "heath" | "wetland" | "garden")
        })
        .filter_map(|c| c.area().cloned())
        .collect();
    let park_u = gx::union_all(&park_polys);
    let park_boxes = gx::PolyBoxes::of(&park_u);
    let built_u = gx::union_all(&built_lots.iter().map(|m| (*m).clone()).collect::<Vec<_>>());
    let built_boxes = gx::PolyBoxes::of(&built_u);
    let keep = |s: &Step| -> bool {
        if !s.line.iter().all(|p| w.in_bounds(*p)) {
            return false;
        }
        let samples = super::own::samples(&s.line, 0.5);
        if samples.is_empty() {
            return false;
        }
        let near_built = samples.iter().any(|(p, _)| built_boxes.contains_pt(*p) || built_edges.near(*p, 6.0).is_some());
        if !near_built {
            return false;
        }
        let in_park = samples.iter().filter(|(p, _)| park_boxes.contains_pt(*p)).count();
        if in_park * 2 >= samples.len() {
            return false;
        }
        if let Some(cov) = w.cover.as_ref() {
            let mut seen = 0usize;
            let mut green = 0usize;
            for (p, _) in &samples {
                if let Some(cls) = cov.at(*p) {
                    seen += 1;
                    if matches!(cls, "grass" | "vegetation" | "tree" | "wood" | "scrub" | "park") {
                        green += 1;
                    }
                }
            }
            if seen > 0 && (green as f64 / seen as f64) >= 0.65 {
                return false;
            }
        }
        true
    };
    Ok(find(d, &g).into_iter().filter(keep).collect())
}
