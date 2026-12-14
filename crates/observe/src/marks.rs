//! Lines a trained model marks on the imagery (sources::trained: a probability band per mark):
//! each band thresholded, thinned to strokes, strokes meeting in line joined, simplified, with the
//! surface's height along each. Barriers read the yard model's fence, hedge and wall marks
//! (observe_lots barrier, LOT52); street profiles its kerb marks (observe_streets, STR219).

use crate::trace;
use crate::world::World;
use map::grid::Mask;
use map::gx::{self, P};
use serde::Deserialize;

/// marks a model draws on the imagery: which band is which kind, and how lines are traced
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marks {
    pub raster: String,
    /// kind -> the model's band
    pub classes: Vec<(String, String)>,
    pub threshold: f64,
    pub join_gap: f64,
    pub join_cos: f64,
    pub simplify: f64,
    pub min_len: f64,
    pub height_raster: String,
    pub height_band: String,
    pub q_height: f64,
}

/// the marks of a model's raster as lines: each mark class thresholded, thinned to
/// strokes, strokes that meet in line joined, simplified; the height is the surface's along it.
/// (kind, line, height or 0); Err(why) where the model's raster is missing
pub fn marks(w: &World, d: &Marks) -> Result<Vec<(String, Vec<P>, f64)>, String> {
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

/// the points a model marks in one band of its raster: cells over `threshold`, strongest first, at
/// most one within `spacing` (m); Err(why) where the raster or band is missing
pub fn points(w: &World, raster: &str, band: &str, threshold: f64, spacing: f64) -> Result<Vec<P>, String> {
    let r = w.raster(raster).ok_or_else(|| format!("no {raster} raster here: the model is trained by tools/setup.py (not set up yet)"))?;
    let b = r.band(band).ok_or_else(|| format!("the {raster} raster has no band {band}"))?;
    let mut cells: Vec<(f32, P)> = vec![];
    for j in 0..r.h {
        for i in 0..r.w {
            let v = r.get(b, i, j);
            if f64::from(v) >= threshold {
                cells.push((v, r.at_px(i as f64 + 0.5, j as f64 + 0.5)));
            }
        }
    }
    cells.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut kept: Vec<P> = vec![];
    for (_, p) in cells {
        if w.in_bounds(p) && !kept.iter().any(|q| gx::dist(*q, p) < spacing) {
            kept.push(p);
        }
    }
    Ok(kept)
}
