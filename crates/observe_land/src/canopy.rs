//! Canopy: the height of vegetation over the ground, as one raster (`canopy`, band `height`) for the
//! concepts that read crowns and hedges. The first source in the definition's order that the place
//! has is used. A source with a vegetation band (the share of returns above ground from pulses with
//! several returns, which foliage gives and roofs do not) keeps height only where that share holds,
//! opened so the one-cell rims of roofs (where pulses split on the edge) drop out.

use map::gx::{self, P};
use map::raster::Band;
use observe::world::World;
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
    /// the source sees young, small trees (a satellite canopy model does not)
    sees_small_trees: bool,
    /// cells green in the near infrared of an image are vegetation too: dense evergreen crowns and
    /// palm fronds return single pulses, like roofs
    #[serde(default)]
    green: Option<Green>,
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

/// the cut on a value best splitting class a (above) from class b (below): least balanced error
/// (mean of the two misclassified shares); None with too few samples
fn split(a: &[f64], b: &[f64]) -> Option<(f64, f64)> {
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    out: String,
    from: Vec<From>,
}

/// erode (grow = false) or dilate a row-major mask by a square of radius r cells
fn morph(m: &[bool], w: usize, h: usize, r: usize, grow: bool) -> Vec<bool> {
    let pass = |src: &[bool], horiz: bool| -> Vec<bool> {
        let mut out = vec![false; src.len()];
        for y in 0..h {
            for x in 0..w {
                let (lo, hi) = if horiz { (x.saturating_sub(r), (x + r).min(w - 1)) } else { (y.saturating_sub(r), (y + r).min(h - 1)) };
                let mut v = !grow;
                for k in lo..=hi {
                    let s = if horiz { src[y * w + k] } else { src[k * w + x] };
                    if grow { v |= s } else { v &= s }
                }
                out[y * w + x] = v;
            }
        }
        out
    };
    let a = pass(m, true);
    pass(&a, false)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("canopy")?;
    for f in &d.from {
        let Some(r) = w.raster(&f.raster) else { continue };
        let hb = r.band(&f.band).with_context(|| format!("{} has no band {}", f.raster, f.band))?;
        let mut v: Vec<f32> = (0..r.w * r.h).map(|i| r.data[hb].get(i)).collect();
        let mut note = format!("{}.{}", f.raster, f.band);
        if let Some(vb) = &f.veg_band {
            note += &format!(" where {vb} >= {}", f.veg_min);
            let b = r.band(vb).with_context(|| format!("{} has no band {vb}", f.raster))?;
            let mut mask: Vec<bool> = (0..r.w * r.h).map(|i| r.data[b].get(i) as f64 >= f.veg_min).collect();
            if let Some(g) = &f.green {
                if let Some(img) = w.raster(&g.raster) {
                    let (ni, ri) = (img.band(&g.nir).with_context(|| format!("{} has no band {}", g.raster, g.nir))?, img.band(&g.red).with_context(|| format!("{} has no band {}", g.raster, g.red))?);
                    let ratio: Vec<Option<f64>> = (0..r.w * r.h)
                        .map(|i| {
                            let p = r.at_px((i % r.w) as f64, (i / r.w) as f64);
                            match (img.at(ni, p), img.at(ri, p)) {
                                (Some(nv), Some(rv)) if nv + rv > 0.0 => Some((nv as f64 - rv as f64) / (nv as f64 + rv as f64)),
                                _ => None,
                            }
                        })
                        .collect();
                    // the cut is learnt here: standing cells with several returns are foliage,
                    // standing cells under mapped footprints are roofs; the cut is the ratio that
                    // splits the two with the least balanced error (an image's raw values differ)
                    let mut roof = vec![false; r.w * r.h];
                    for c in w.facts.get(&g.roofs) {
                        if let Some(a) = c.area() {
                            let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(a).iter().map(|ring| ring.iter().map(|q| r.px(P { x: q[0], y: q[1] })).collect()).collect();
                            map::scan::scan_fill(&rings, r.w as i64, r.h as i64, |x, y| roof[y as usize * r.w + x as usize] = true);
                        }
                    }
                    let mut fol: Vec<f64> = vec![];
                    let mut rf: Vec<f64> = vec![];
                    for i in 0..r.w * r.h {
                        if let (Some(q), true) = (ratio[i], v[i] > 0.0) {
                            if roof[i] && !mask[i] {
                                rf.push(q);
                            } else if mask[i] && !roof[i] {
                                fol.push(q);
                            }
                        }
                    }
                    if let Some(cut) = split(&fol, &rf).filter(|_| fol.len() >= g.min_cells && rf.len() >= g.min_cells) {
                        let mut n = 0;
                        for (i, m) in mask.iter_mut().enumerate() {
                            // only cells standing over the ground: thin standing things (poles,
                            // wires) over green ground stay one cell wide and the opening takes them
                            if !*m && v[i] > 0.0 && ratio[i].is_some_and(|q| q >= cut.0) {
                                *m = true;
                                n += 1;
                            }
                        }
                        note += &format!(" or green in {} (near-infrared ratio >= {:.2}, learnt from {} foliage and {} roof cells with balanced error {:.2}; {n} cells)", g.raster, cut.0, fol.len(), rf.len(), cut.1);
                    } else {
                        note += &format!(" (green in {} not used: too few foliage or roof cells to learn a cut)", g.raster);
                    }
                }
            }
            let opened = morph(&morph(&mask, r.w, r.h, f.open_cells, false), r.w, r.h, f.open_cells, true);
            for (x, keep) in v.iter_mut().zip(&opened) {
                if !keep {
                    *x = 0.0;
                }
            }
        }
        let mut out = r.clone();
        out.source = d.out.clone();
        out.bands = vec!["height".into()];
        out.data = vec![Band::F32(v)];
        w.rasters.retain(|x| x.source != d.out);
        w.rasters.push(out);
        w.canopy_sees_small_trees = f.sees_small_trees;
        w.ledger.observe(&format!("canopy height from {note}"), 1);
        return Ok(());
    }
    w.ledger.gap("canopy height", "no canopy source here");
    Ok(())
}
