//! Single crowns found in the canopy-height raster: tops are local maxima at least a tree tall (or,
//! where the canopy carries a `distance` band from a tree-cover mask, the peaks of the distance to
//! the mask's edge), apart by a radius growing with height; each crown floods from its top over
//! cells above a share of its height; canopy left over seeds further crowns (woods, merging crowns).
//! A region n times longer than wide is n crowns along its long axis.
//!
//! A crown's base is the median over its cells of the lowest return above the ground, counting a
//! cell only where pulses reach the ground there (where none do, the lowest return is only as low
//! as the pulses got, not the lowest foliage).

use map::gx::P;
use map::raster::Raster;
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct CrownDef {
    pub min_height: f64,
    /// a crown's edge: cells above this share of its top's height
    pub crown_share: f64,
    /// tops closer than this (m) are one crown; also the search window for a local maximum
    pub min_spacing: f64,
    pub max_crown: f64,
    /// tops are at least this share of their height apart (and at least min_spacing)
    pub spacing_per_height: f64,
    /// tops and crowns are found on the canopy averaged over a disc of this radius (m)
    pub smooth: f64,
    /// crowns narrower than this (m) are not trees (poles, posts)
    pub min_crown: f64,
    /// crowns narrower than this share of their height are not trees (spires, cranes, wall slivers)
    #[serde(default)]
    pub min_crown_per_height: f64,
    /// raster, band of each cell's lowest return over the ground, and band of its ground returns
    #[serde(default)]
    pub base: Option<(String, String, String)>,
    /// a crown base is measured when at least this share of its cells have pulses reaching the ground
    pub base_min_share: f64,
}

/// one crown found in the canopy
#[derive(Clone, Debug)]
pub struct Crown {
    pub p: P,
    /// its highest cell (m over the ground)
    pub height: f64,
    /// diameter (m) of the disc of its area
    pub crown: f64,
    /// measured base (m over the ground)
    pub base: Option<f64>,
    /// heights of its cells, and the cell size (m)
    pub cells: Vec<f32>,
    pub cell_m: f64,
}

/// a height that orders (by f64::total_cmp)
#[derive(PartialEq, PartialOrd)]
struct Ordered(f64);

impl Eq for Ordered {}

impl Ord for Ordered {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.0.total_cmp(&o.0)
    }
}

fn ordered(v: f64) -> Ordered {
    Ordered(v)
}

/// local maxima of the canopy over the map, with their crowns grown on the raster grid
pub fn find(r: &Raster, band: usize, d: &CrownDef, w: &World) -> Vec<Crown> {
    let pm = r.pixel_m();
    let rad = (d.min_spacing / pm).round().max(1.0) as i64;
    let (nx, ny) = (r.w as i64, r.h as i64);
    let raw = |x: i64, y: i64| if x < 0 || y < 0 || x >= nx || y >= ny { 0.0 } else { r.get(band, x as usize, y as usize) as f64 };
    // tops and crowns are found on the canopy smoothed by a disc of `smooth` metres (a single
    // crown's surface is rough at fine cells), or on the distance to a tree mask's edge where the
    // canopy has one; heights are the unsmoothed highest in each crown
    use rayon::prelude::*;
    let dist = r.band("distance");
    let sr = (d.smooth / pm).round() as i64;
    let mut sm = vec![0.0f64; (nx * ny) as usize];
    sm.par_chunks_mut(nx as usize).enumerate().for_each(|(y, row)| {
        let y = y as i64;
        for x in 0..nx {
            if raw(x, y) <= 0.0 {
                continue;
            }
            if let Some(db) = dist {
                row[x as usize] = r.get(db, x as usize, y as usize) as f64;
                continue;
            }
            let (mut t, mut c) = (0.0, 0.0);
            for dy in -sr..=sr {
                for dx in -sr..=sr {
                    if dx * dx + dy * dy <= sr * sr {
                        t += raw(x + dx, y + dy);
                        c += 1.0;
                    }
                }
            }
            row[x as usize] = t / c;
        }
    });
    let h = |x: i64, y: i64| if x < 0 || y < 0 || x >= nx || y >= ny { 0.0 } else { sm[(y * nx + x) as usize] };
    let canopy = |x: i64, y: i64| raw(x, y) >= d.min_height;
    let maxr = (d.max_crown / 2.0 / pm).ceil() as i64;
    let mut owner = vec![usize::MAX; (nx * ny) as usize];
    let mut tops: Vec<(i64, i64, f64)> = vec![];
    let free = |x: i64, y: i64, owner: &[usize]| x >= 0 && y >= 0 && x < nx && y < ny && owner[(y * nx + x) as usize] == usize::MAX && canopy(x, y);
    loop {
        let new: Vec<(i64, i64, f64)> = (0..ny)
            .into_par_iter()
            .flat_map(|y| {
                let mut row_peaks = vec![];
                for x in 0..nx {
                    if !free(x, y, &owner) {
                        continue;
                    }
                    let v = h(x, y);
                    // a top is the highest within a radius growing with its height (a tall tree's
                    // crown is wide and has several bumps)
                    let tall = if dist.is_some() { raw(x, y) } else { v };
                    let rad = rad.max((d.spacing_per_height * tall / pm).round() as i64);
                    let mut is_max = true;
                    'n: for dy in -rad..=rad {
                        for dx in -rad..=rad {
                            if (dx, dy) == (0, 0) || dx * dx + dy * dy > rad * rad || !free(x + dx, y + dy, &owner) {
                                continue;
                            }
                            let u = h(x + dx, y + dy);
                            // ties: the first in scan order wins
                            if u > v || (u == v && (dy < 0 || (dy == 0 && dx < 0))) {
                                is_max = false;
                                break 'n;
                            }
                        }
                    }
                    if is_max {
                        row_peaks.push((x, y, v));
                    }
                }
                row_peaks
            })
            .collect();
        if new.is_empty() {
            break;
        }
        let first = tops.len();
        let mut heap = std::collections::BinaryHeap::new();
        for (i, &(x, y, v)) in new.iter().enumerate() {
            owner[(y * nx + x) as usize] = first + i;
            heap.push((ordered(v), first + i, x, y));
        }
        tops.extend(new);
        while let Some((_, ti, x, y)) = heap.pop() {
            let (tx, ty, tv) = tops[ti];
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (u, v) = (x + dx, y + dy);
                // on heights, a crown takes cells above a share of its top; on distances, every
                // canopy cell downhill of its peak
                let low = dist.is_none() && h(u, v) < d.crown_share * tv;
                if !free(u, v, &owner) || (u - tx).pow(2) + (v - ty).pow(2) > maxr * maxr || low {
                    continue;
                }
                owner[(v * nx + u) as usize] = ti;
                heap.push((ordered(h(u, v)), ti, u, v));
            }
        }
    }
    let base = d.base.as_ref().and_then(|(rs, b, g)| w.raster(rs).and_then(|x| Some((x, x.band(b)?, x.band(g)?)))).filter(|(b, _, _)| b.w == r.w && b.h == r.h);
    let mut cells: Vec<Vec<(i64, i64)>> = vec![vec![]; tops.len()];
    for (k, &o) in owner.iter().enumerate() {
        if o != usize::MAX {
            cells[o].push((k as i64 % nx, k as i64 / nx));
        }
    }
    let mut out = vec![];
    for (ti, cs) in cells.iter().enumerate() {
        if cs.is_empty() {
            continue;
        }
        // a crown is round: a region n times longer than wide is n crowns along its long axis
        let n = cs.len() as f64;
        let (mx, my) = (cs.iter().map(|c| c.0 as f64).sum::<f64>() / n, cs.iter().map(|c| c.1 as f64).sum::<f64>() / n);
        let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
        for &(x, y) in cs {
            let (dx, dy) = (x as f64 - mx, y as f64 - my);
            sxx += dx * dx;
            syy += dy * dy;
            sxy += dx * dy;
        }
        let ang = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        let (ax, ay) = (ang.cos(), ang.sin());
        let along = |c: &(i64, i64)| (c.0 as f64 - mx) * ax + (c.1 as f64 - my) * ay;
        let across = |c: &(i64, i64)| -(c.0 as f64 - mx) * ay + (c.1 as f64 - my) * ax;
        let span = |f: &dyn Fn(&(i64, i64)) -> f64| {
            let v: Vec<f64> = cs.iter().map(f).collect();
            (v.iter().cloned().fold(f64::INFINITY, f64::min), v.iter().cloned().fold(f64::NEG_INFINITY, f64::max))
        };
        let (a0, a1) = span(&along);
        let (c0, c1) = span(&across);
        let (len, wid) = (a1 - a0 + 1.0, c1 - c0 + 1.0);
        let parts = (len / wid).round().max(1.0) as usize;
        let step = len / parts as f64;
        for i in 0..parts {
            let lo = a0 - 0.5 + i as f64 * step;
            let mine: Vec<&(i64, i64)> = cs.iter().filter(|c| {
                let t = along(c);
                t >= lo && (t < lo + step || i + 1 == parts)
            }).collect();
            if mine.is_empty() {
                continue;
            }
            // the trunk: a whole crown's at its top, a part's under its highest cell
            let hi = mine.iter().max_by(|p, q| raw(p.0, p.1).total_cmp(&raw(q.0, q.1)).then((q.1, q.0).cmp(&(p.1, p.0)))).unwrap();
            let at = if parts == 1 { (tops[ti].0, tops[ti].1) } else { **hi };
            let crown = 2.0 * ((mine.len() as f64 * pm * pm) / std::f64::consts::PI).sqrt();
            // the base: lowest returns of cells where pulses reach the ground
            let b = base.and_then(|(b, bi, gi)| {
                let mut l: Vec<f64> = mine.iter().map(|&&(x, y)| ((y * nx + x) as usize, x, y)).filter(|(k, _, _)| b.data[gi].get(*k) > 0.0).map(|(k, _, _)| b.data[bi].get(k) as f64).filter(|v| *v > 0.0).collect();
                (l.len() as f64 >= d.base_min_share * mine.len() as f64).then(|| super::median(&mut l)).flatten()
            });
            let heights: Vec<f32> = mine.iter().map(|c| raw(c.0, c.1) as f32).collect();
            out.push(Crown { p: r.at_px(at.0 as f64, at.1 as f64), height: raw(hi.0, hi.1), crown: crown.min(d.max_crown), base: b, cells: heights, cell_m: pm });
        }
    }
    out.into_iter().filter(|c| c.crown >= d.min_crown && c.crown >= d.min_crown_per_height * c.height).filter(|c| w.in_bounds(c.p)).collect()
}
