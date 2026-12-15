//! Plants: the canopy height, single crowns and their measured geometry, trees (mapped and seen),
//! the habit of each genus measured at the place, woods, shrubs and the season.

pub mod canopy;
pub mod crowns;
pub mod forms;
pub mod habit;
pub mod photo_kind;
pub mod season;
pub mod shrub;
pub mod tree;
pub mod tree_name;
pub mod trunk;
pub mod woods;

/// the cut on a value best splitting class a (above) from class b (below): least balanced error
/// (mean of the two misclassified shares); None with no samples of either
pub fn split(a: &[f64], b: &[f64]) -> Option<(f64, f64)> {
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let mut all: Vec<(f64, bool)> = a.iter().map(|x| (*x, true)).chain(b.iter().map(|x| (*x, false))).collect();
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    let (na, nb) = (a.len() as f64, b.len() as f64);
    // cut below index k: b's below it are right, a's below it are wrong
    let (mut a_below, mut b_below) = (0.0, 0.0);
    let mut best: Option<(f64, f64)> = None;
    for k in 0..all.len() {
        if k == 0 || all[k].0 > all[k - 1].0 {
            let err = 0.5 * (a_below / na + (nb - b_below) / nb);
            if best.is_none_or(|b| err < b.1) {
                best = Some((all[k].0, err));
            }
        }
        if all[k].1 {
            a_below += 1.0;
        } else {
            b_below += 1.0;
        }
    }
    best
}

/// erode (grow = false) or dilate a row-major mask by a square of radius r cells (O(w*h) sliding count)
pub fn morph(m: &[bool], w: usize, h: usize, r: usize, grow: bool) -> Vec<bool> {
    if w == 0 || h == 0 || r == 0 {
        return m.to_vec();
    }
    use rayon::prelude::*;
    let target = grow;
    let mut horiz = vec![false; m.len()];
    horiz.par_chunks_mut(w).enumerate().for_each(|(y, out)| {
        let row = &m[y * w..(y + 1) * w];
        let mut count = 0usize;
        let init_hi = r.min(w - 1);
        for &b in &row[..=init_hi] {
            count += usize::from(b == target);
        }
        for x in 0..w {
            out[x] = if target { count > 0 } else { count == 0 };
            if x >= r {
                count -= usize::from(row[x - r] == target);
            }
            if x + r + 1 < w {
                count += usize::from(row[x + r + 1] == target);
            }
        }
    });
    let mut out = vec![false; m.len()];
    // vertical pass in parallel over columns
    let cols: Vec<Vec<bool>> = (0..w)
        .into_par_iter()
        .map(|x| {
            let mut col = vec![false; h];
            let mut count = 0usize;
            let init_hi = r.min(h - 1);
            for y in 0..=init_hi {
                count += usize::from(horiz[y * w + x] == target);
            }
            for y in 0..h {
                col[y] = if target { count > 0 } else { count == 0 };
                if y >= r {
                    count -= usize::from(horiz[(y - r) * w + x] == target);
                }
                if y + r + 1 < h {
                    count += usize::from(horiz[(y + r + 1) * w + x] == target);
                }
            }
            col
        })
        .collect();
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, col) in cols.iter().enumerate() {
            row[x] = col[y];
        }
    });
    out
}

/// distance (in cells) from every set cell to the nearest unset cell (or the raster's edge), by
/// the two-pass chamfer transform with steps 1 and the square root of 2 (Borgefors 1986)
pub fn distance(m: &[bool], w: usize, h: usize) -> Vec<f64> {
    let diag = std::f64::consts::SQRT_2;
    let mut d: Vec<f64> = m.iter().map(|&x| if x { f64::INFINITY } else { 0.0 }).collect();
    let at = |d: &Vec<f64>, x: i64, y: i64| if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 { 0.0 } else { d[y as usize * w + x as usize] };
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let k = y as usize * w + x as usize;
            if d[k] > 0.0 {
                let v = [at(&d, x - 1, y) + 1.0, at(&d, x, y - 1) + 1.0, at(&d, x - 1, y - 1) + diag, at(&d, x + 1, y - 1) + diag];
                d[k] = v.iter().fold(d[k], |a, b| a.min(*b));
            }
        }
    }
    for y in (0..h as i64).rev() {
        for x in (0..w as i64).rev() {
            let k = y as usize * w + x as usize;
            if d[k] > 0.0 {
                let v = [at(&d, x + 1, y) + 1.0, at(&d, x, y + 1) + 1.0, at(&d, x + 1, y + 1) + diag, at(&d, x - 1, y + 1) + diag];
                d[k] = v.iter().fold(d[k], |a, b| a.min(*b));
            }
        }
    }
    d
}

/// the median of a list (None when empty)
pub fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    Some(v[v.len() / 2])
}
