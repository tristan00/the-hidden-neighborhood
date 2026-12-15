//! Canopy: the height of vegetation over the ground, as one raster (`canopy`, band `height`) for the
//! concepts that read crowns and hedges. The first source in the definition's order that the place
//! has is used.
//!
//! A lidar source keeps height only where its returns say foliage: the share of returns above the
//! ground from pulses with several returns (foliage splits pulses, roofs do not); cells green in the
//! near infrared of an image (dense evergreens and palms return single pulses), with the cut learnt
//! against mapped roofs; and the survey's own vegetation classes where they split foliage from roofs
//! at least as cleanly as the pulse test does (measured per cloud, never trusted by provider). The
//! mask is opened to drop the one-cell rims where pulses split on roof edges, but only next to a
//! standing structure: a narrow columnar crown standing free keeps its cells. Cells along a mapped
//! footprint's outline at the height of that roof (within the roof's own spread of heights) are the
//! roof's rim, not a crown.
//!
//! A source with a mask (a tree-cover model run on the orthophoto, where lidar is absent) keeps the
//! height of a canopy-height raster only where the mask shows trees, and adds a `distance` band (m
//! from each tree cell to the mask's edge) whose peaks are the crowns' centres.

use map::gx::{self, P};
use map::raster::{Band, Raster};
use observe::world::World;
use super::{distance, morph, split};
use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct From {
    raster: String,
    band: String,
    /// vegetation share band and the share it must reach
    #[serde(default)]
    veg_band: Option<String>,
    #[serde(default)]
    veg_min: f64,
    /// opening radius of the vegetation mask, cells
    #[serde(default)]
    open_cells: usize,
    /// a cell at least this tall (m) that is not foliage is a structure (roof, wall): the opening
    /// drops foliage cells only next to one
    #[serde(default)]
    structure_min: f64,
    /// the source sees young, small trees (a satellite canopy model does not)
    sees_small_trees: bool,
    #[serde(default)]
    green: Option<Green>,
    #[serde(default)]
    classes: Option<Classes>,
    /// claims of this kind are roofs whose outline cells at roof height are not foliage
    #[serde(default)]
    rims: Option<String>,
    /// cells where another raster has one of these classes (e.g. an orthophoto model's building
    /// class) are structures, not foliage
    #[serde(default)]
    exclude: Option<Exclude>,
    /// heights only where another raster's class is a tree
    #[serde(default)]
    mask: Option<MaskSrc>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exclude {
    raster: String,
    band: String,
    values: Vec<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Green {
    raster: String,
    nir: String,
    red: String,
    /// claims of this kind are roofs (the cut is learnt against them)
    roofs: String,
    /// fewest cells of each class to learn a cut from
    min_cells: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Classes {
    /// share of the returns above the ground the survey classifies as vegetation
    band: String,
    roofs: String,
    min_cells: usize,
    /// lowest vegetation return share accepted even when the learnt split falls below it
    #[serde(default)]
    min_share: f64,
    /// highest balanced error against multi-return foliage/roofs allowed to trust the classes
    #[serde(default)]
    max_err: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaskSrc {
    raster: String,
    band: String,
    /// the class value that is a tree
    value: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    out: String,
    from: Vec<From>,
}

/// cells of the raster under claims of `kind` (pixel space)
fn footprints(w: &World, r: &Raster, kind: &str) -> Vec<Vec<usize>> {
    let mut out = vec![];
    for c in w.facts.get(kind) {
        let Some(a) = c.area() else { continue };
        let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(a).iter().map(|ring| ring.iter().map(|q| r.px(P { x: q[0], y: q[1] })).collect()).collect();
        let mut cells = vec![];
        map::scan::scan_fill(&rings, r.w as i64, r.h as i64, |x, y| cells.push(y as usize * r.w + x as usize));
        if !cells.is_empty() {
            out.push(cells);
        }
    }
    out
}

/// a part is compact (a crown, not a wire or a rim): its box is at most twice as long as wide and
/// it fills at least half of it (a disc fills about four fifths of its box, a diagonal line little)
fn compact(part: &[usize], w: usize) -> bool {
    let (xs, ys): (Vec<usize>, Vec<usize>) = part.iter().map(|k| (k % w, k / w)).unzip();
    let bw = xs.iter().max().unwrap() - xs.iter().min().unwrap() + 1;
    let bh = ys.iter().max().unwrap() - ys.iter().min().unwrap() + 1;
    bw.max(bh) <= 2 * bw.min(bh) && part.len() as f64 >= 0.5 * (bw * bh) as f64
}

/// 8-connected parts of a mask
fn parts(m: &[bool], w: usize, h: usize) -> Vec<Vec<usize>> {
    let mut seen = vec![false; m.len()];
    let mut out = vec![];
    for s in 0..m.len() {
        if !m[s] || seen[s] {
            continue;
        }
        let (mut part, mut stack) = (vec![], vec![s]);
        seen[s] = true;
        while let Some(k) = stack.pop() {
            part.push(k);
            let (x, y) = ((k % w) as i64, (k / w) as i64);
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (u, v) = (x + dx, y + dy);
                    if u >= 0 && v >= 0 && (u as usize) < w && (v as usize) < h {
                        let n = v as usize * w + u as usize;
                        if m[n] && !seen[n] {
                            seen[n] = true;
                            stack.push(n);
                        }
                    }
                }
            }
        }
        out.push(part);
    }
    out
}

/// the vegetation mask of a lidar source, and a note of how it was made
fn lidar_mask(w: &mut World, f: &From, r: &Raster, v: &[f32], vb: &str) -> Result<(Vec<bool>, String)> {
    let n = r.w * r.h;
    let b = r.band(vb).with_context(|| format!("{} has no band {vb}", f.raster))?;
    let mut mask: Vec<bool> = (0..n).map(|i| r.data[b].get(i) as f64 >= f.veg_min).collect();
    let mut note = format!(" where {vb} >= {}", f.veg_min);
    let mut fp_cache: std::collections::BTreeMap<String, Vec<Vec<usize>>> = std::collections::BTreeMap::new();
    fn get_fps<'a>(cache: &'a mut std::collections::BTreeMap<String, Vec<Vec<usize>>>, w: &World, r: &Raster, kind: &str) -> &'a [Vec<usize>] {
        if !cache.contains_key(kind) {
            cache.insert(kind.to_string(), footprints(w, r, kind));
        }
        &cache[kind]
    }
    let roof_cells = |fps: &[Vec<usize>]| {
        let mut roof = vec![false; n];
        for cells in fps {
            for &k in cells {
                roof[k] = true;
            }
        }
        roof
    };
    if let Some(c) = &f.classes {
        match r.band(&c.band) {
            None => w.ledger.gap("canopy from the survey's vegetation classes", format!("{} has no {} band (share of the returns above the ground classed vegetation)", f.raster, c.band)),
            Some(cb) => {
                let roof = roof_cells(get_fps(&mut fp_cache, w, r, &c.roofs));
                let share = |i: usize| r.data[cb].get(i) as f64;
                let (mut fol, mut rf) = (vec![], vec![]);
                for i in (0..n).filter(|i| v[*i] > 0.0) {
                    if roof[i] && !mask[i] {
                        rf.push(share(i));
                    } else if mask[i] && !roof[i] {
                        fol.push(share(i));
                    }
                }
                // the pulse test's own error on roofs: the share of standing roof cells it calls
                // foliage; when the survey's own vegetation classes split foliage from roofs at
                // least as cleanly (and agree with multi-return foliage within max_err), they
                // replace the pulse mask so multi-return returns on classed building roofs/eaves
                // are not kept as foliage
                let roofs: Vec<usize> = (0..n).filter(|i| roof[*i] && v[*i] > 0.0).collect();
                let on_roofs = |f: &dyn Fn(usize) -> bool| roofs.iter().filter(|i| f(**i)).count() as f64 / roofs.len().max(1) as f64;
                let pulse_err = on_roofs(&|i| mask[i]);
                match split(&fol, &rf).filter(|_| fol.len() >= c.min_cells && rf.len() >= c.min_cells).map(|(cut, err)| (cut.max(c.min_share), err)) {
                    Some((cut, err)) if on_roofs(&|i| share(i) >= cut) <= pulse_err && (c.max_err == 0.0 || err <= c.max_err) => {
                        let cls_err = on_roofs(&|i| share(i) >= cut);
                        let mut k = 0;
                        for (i, m) in mask.iter_mut().enumerate() {
                            *m = v[i] > 0.0 && share(i) >= cut;
                            k += *m as usize;
                        }
                        note = format!(" classed vegetation by the survey (share >= {cut:.2}, balanced error {err:.2}; on roofs {cls_err:.2} vs pulse test's {pulse_err:.2}; {k} cells)");
                    }
                    other => {
                        let e = other.map(|x| format!("{:.2}", x.1)).unwrap_or_else(|| "unmeasured".into());
                        w.ledger.gap("canopy from the survey's vegetation classes", format!("not trusted in this cloud: balanced error {e}, calling more roof cells foliage than the pulse test ({pulse_err:.2})"));
                    }
                }
            }
        }
    }
    if let Some(g) = &f.green {
        if let Some(img) = w.raster(&g.raster) {
            let (ni, ri) = (img.band(&g.nir).with_context(|| format!("{} has no band {}", g.raster, g.nir))?, img.band(&g.red).with_context(|| format!("{} has no band {}", g.raster, g.red))?);
            use rayon::prelude::*;
            let xs: Vec<Option<usize>> = (0..r.w).map(|i| img.col_x(r.at_px_x(i as f64))).collect();
            let mut ratio: Vec<Option<f64>> = vec![None; n];
            ratio.par_chunks_mut(r.w).enumerate().for_each(|(j, row)| {
                let Some(iy) = img.row_y(r.at_px_y(j as f64)) else { return };
                for (i, dst) in row.iter_mut().enumerate() {
                    if let Some(ix) = xs[i] {
                        let nv = img.get(ni, ix, iy);
                        let rv = img.get(ri, ix, iy);
                        if nv + rv > 0.0 {
                            *dst = Some((nv as f64 - rv as f64) / (nv as f64 + rv as f64));
                        }
                    }
                }
            });
            // the cut is learnt here: standing cells with several returns are foliage, standing
            // cells under mapped footprints are roofs; the cut is the ratio that splits the two with
            // the least balanced error (an image's raw values differ)
            let roof = roof_cells(get_fps(&mut fp_cache, w, r, &g.roofs));
            let (mut fol, mut rf) = (vec![], vec![]);
            for i in 0..n {
                if let (Some(q), true) = (ratio[i], v[i] > 0.0) {
                    if roof[i] && !mask[i] {
                        rf.push(q);
                    } else if mask[i] && !roof[i] {
                        fol.push(q);
                    }
                }
            }
            if let Some(cut) = split(&fol, &rf).filter(|_| fol.len() >= g.min_cells && rf.len() >= g.min_cells) {
                let mut k = 0;
                for (i, m) in mask.iter_mut().enumerate() {
                    if !*m && v[i] > 0.0 && ratio[i].is_some_and(|q| q >= cut.0) {
                        *m = true;
                        k += 1;
                    }
                }
                note += &format!(" or green in {} (near-infrared ratio >= {:.2}, learnt from {} foliage and {} roof cells with balanced error {:.2}; {k} cells)", g.raster, cut.0, fol.len(), rf.len(), cut.1);
            } else {
                note += &format!(" (green in {} not used: too few foliage or roof cells to learn a cut)", g.raster);
            }
        }
    }
    if let Some(ex) = &f.exclude {
        if let Some(er) = w.raster(&ex.raster) {
            let eb = er.band(&ex.band).with_context(|| format!("{} has no band {}", ex.raster, ex.band))?;
            let mut dropped = 0;
            for (i, m) in mask.iter_mut().enumerate() {
                if *m && er.at(eb, r.at_px((i % r.w) as f64, (i / r.w) as f64)).is_some_and(|val| ex.values.iter().any(|&t| val == t as f32)) {
                    *m = false;
                    dropped += 1;
                }
            }
            note += &format!(", {dropped} cells excluded by {}.{}", ex.raster, ex.band);
        }
    }
    // the opening drops one-cell rims where pulses split on roof edges; a part it removes that
    // stands free of any structure and is compact (a narrow columnar crown) is kept
    let opened = morph(&morph(&mask, r.w, r.h, f.open_cells, false), r.w, r.h, f.open_cells, true);
    let roof = f.rims.as_deref().map(|k| roof_cells(get_fps(&mut fp_cache, w, r, k)));
    let structure: Vec<bool> = (0..n).map(|i| (!mask[i] && v[i] as f64 >= f.structure_min) || roof.as_ref().is_some_and(|rf| rf[i])).collect();
    let near = morph(&structure, r.w, r.h, f.open_cells + 1, true);
    let removed: Vec<bool> = (0..n).map(|i| mask[i] && !opened[i]).collect();
    let mut kept = opened;
    let mut free = 0;
    for part in parts(&removed, r.w, r.h) {
        if part.iter().all(|k| !near[*k]) && compact(&part, r.w) {
            free += 1;
            for k in part {
                kept[k] = true;
            }
        }
    }
    note += &format!(", opened by {} cells next to structures ({free} narrow crowns standing free kept)", f.open_cells);
    if let Some(kind) = &f.rims {
        let mut rim = 0;
        let fps = get_fps(&mut fp_cache, w, r, kind);
        let mut stamp = vec![0u32; n];
        let mut gen = 0u32;
        for cells in fps {
            let mut hs: Vec<f64> = cells.iter().filter(|k| !mask[**k] && v[**k] as f64 >= f.structure_min).map(|k| v[*k] as f64).collect();
            if hs.is_empty() {
                continue;
            }
            hs.sort_by(|a, b| a.total_cmp(b));
            // grazing wall and tower returns span from structure_min up to the roof's highest non-foliage cell
            let (lo, hi) = (f.structure_min, *hs.last().unwrap());
            gen += 1;
            for &k in cells {
                stamp[k] = gen;
            }
            for &k in cells {
                let (x, y) = (k % r.w, k / r.w);
                // outline cells of the footprint and the cells just outside it
                for (dx, dy) in [(0i64, 0i64), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (u, q) = (x as i64 + dx, y as i64 + dy);
                    if u < 0 || q < 0 || u as usize >= r.w || q as usize >= r.h {
                        continue;
                    }
                    let c = q as usize * r.w + u as usize;
                    if !kept[c] {
                        continue;
                    }
                    let h = v[c] as f64;
                    if h < lo || h > hi {
                        continue;
                    }
                    let edge = stamp[c] != gen || [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)].iter().any(|&(a, b)| {
                        let nu = (u + a).max(0) as usize;
                        let nq = (q + b).max(0) as usize;
                        let idx = nq * r.w + nu;
                        idx >= n || stamp[idx] != gen
                    });
                    if edge {
                        kept[c] = false;
                        rim += 1;
                    }
                }
            }
        }
        note += &format!(", {rim} cells on roof outlines at roof height dropped as rims");
    }
    Ok((kept, note))
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("canopy")?;
    for f in &d.from {
        let Some(r) = w.raster(&f.raster).cloned() else { continue };
        let mut tree_mask: Option<Vec<bool>> = None;
        if let Some(m) = &f.mask {
            let Some(mr) = w.raster(&m.raster) else { continue };
            let mb = mr.band(&m.band).with_context(|| format!("{} has no band {}", m.raster, m.band))?;
            tree_mask = Some((0..r.w * r.h).map(|i| mr.at(mb, r.at_px((i % r.w) as f64, (i / r.w) as f64)) == Some(m.value as f32)).collect());
        }
        let hb = r.band(&f.band).with_context(|| format!("{} has no band {}", f.raster, f.band))?;
        let mut v: Vec<f32> = (0..r.w * r.h).map(|i| r.data[hb].get(i)).collect();
        let mut note = format!("{}.{}", f.raster, f.band);
        let keep = match (&f.veg_band, &tree_mask) {
            (Some(vb), _) => {
                let (k, n) = lidar_mask(w, f, &r, &v, vb)?;
                note += &n;
                Some(k)
            }
            (None, Some(m)) => {
                note += &format!(" where {} shows trees", f.mask.as_ref().unwrap().raster);
                Some(m.clone())
            }
            _ => None,
        };
        if let Some(k) = &keep {
            for (x, keep) in v.iter_mut().zip(k) {
                if !keep {
                    *x = 0.0;
                }
            }
        }
        let mut out = r.clone();
        out.source = d.out.clone();
        out.bands = vec!["height".into()];
        out.data = vec![Band::F32(v)];
        if let Some(m) = &tree_mask {
            // crowns' centres are the peaks of the distance to the mask's edge (heights from a
            // coarse canopy model are too smooth to part crowns)
            let pm = r.pixel_m() as f32;
            out.bands.push("distance".into());
            out.data.push(Band::F32(distance(m, r.w, r.h).into_iter().map(|x| x as f32 * pm).collect()));
        }
        w.rasters.retain(|x| x.source != d.out);
        w.rasters.push(out);
        w.canopy_sees_small_trees = f.sees_small_trees;
        w.ledger.observe(&format!("canopy height from {note}"), 1);
        return Ok(());
    }
    w.ledger.gap("canopy height", "no canopy source here");
    Ok(())
}
