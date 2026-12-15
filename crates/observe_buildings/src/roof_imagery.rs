//! Roof shapes read in the orthophoto by an imagery model (BLD112), for footprints neither a
//! source nor the lidar tells: the model's roof classes (sources/roof_class_owl.json, zero-shot
//! boxes burnt into a class raster) are sampled over each footprint, and a shape holding at least
//! `share` of at least `min_px` voting pixels goes on the footprint's claim, marked inferred; the
//! roof concept then reads it as it reads a stated one. Where a shape is told (stated or measured),
//! the vote is only compared: against the told shape, beside two baselines the ledger reports with
//! it: always the place's commonest told shape, and the roof concept's own rule (class and width,
//! no height). Values in defs/concepts/roof_imagery.toml.

use crate::roof;
use anyhow::Result;
use map::gx;
use observe::world::World;
use rayon::prelude::*;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// the class raster, its band and its classes in order (the manifest's), and the shape each
    /// class stands for (classes not listed vote for nothing)
    raster: String,
    band: String,
    classes: Vec<String>,
    shapes: BTreeMap<String, String>,
    /// a shape needs this many voting pixels and this share of them
    min_px: usize,
    share: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_imagery")?;
    let Some(img) = w.raster(&d.raster).cloned() else {
        w.ledger.gap("roof shapes from imagery", format!("no {} raster here", d.raster));
        return Ok(());
    };
    let Some(band) = img.band(&d.band) else {
        w.ledger.gap("roof shapes from imagery", format!("{} has no {} band", d.raster, d.band));
        return Ok(());
    };
    let rd: roof::Def = w.def("roof")?;
    let (learnt, _) = roof::learnt_shapes(&w.bld, &rd);
    // the place's commonest told shape (the always-majority baseline)
    let mut told: BTreeMap<String, usize> = BTreeMap::new();
    for b in &w.bld {
        if let Some(s) = b.claim.s("roof_shape") {
            *told.entry(s.to_lowercase()).or_default() += 1;
        }
    }
    let majority = told.iter().max_by_key(|(_, c)| **c).map(|(s, _)| s.clone());
    // map each class id directly to a sorted shape index so voting does zero String clones per pixel
    let mut shape_names: Vec<&str> = d.shapes.values().map(String::as_str).collect();
    shape_names.sort_unstable();
    shape_names.dedup();
    let class_to_shape: Vec<Option<usize>> = d
        .classes
        .iter()
        .map(|c| d.shapes.get(c).and_then(|s| shape_names.binary_search(&s.as_str()).ok()))
        .collect();
    let step = img.pixel_m();
    let votes: Vec<Option<String>> = w
        .bld
        .par_iter()
        .map(|b| {
            let bb = geo::BoundingRect::bounding_rect(&b.poly)?;
            let x0 = (bb.min().x / step).floor() * step;
            let y0 = (bb.min().y / step).floor() * step;
            let nx = (((bb.max().x - x0) / step).ceil().max(0.0)) as usize;
            let ny = (((bb.max().y - y0) / step).ceil().max(0.0)) as usize;
            let mut counts = vec![0usize; shape_names.len()];
            let mut last_j = usize::MAX;
            let mut cached_iy: Option<usize> = None;
            map::scan::scan_mp(&b.poly, x0, y0, step, nx, ny, |i, j| {
                let x = x0 + (i as f64 + 0.5) * step;
                let y = y0 + (j as f64 + 0.5) * step;
                if x >= bb.max().x || y >= bb.max().y {
                    return;
                }
                if j != last_j {
                    last_j = j;
                    cached_iy = img.row_y(y);
                }
                let Some(iy) = cached_iy else { return };
                let Some(ix) = img.col_x(x) else { return };
                let v = img.get(band, ix, iy);
                if let Some(Some(si)) = class_to_shape.get(v as usize) {
                    counts[*si] += 1;
                }
            });
            let n: usize = counts.iter().sum();
            let mut best: Option<(usize, usize)> = None;
            for (si, &c) in counts.iter().enumerate() {
                if c > 0 && best.is_none_or(|(_, bc)| c >= bc) {
                    best = Some((si, c));
                }
            }
            let (si, c) = best?;
            (n >= d.min_px && c as f64 >= d.share * n as f64).then(|| shape_names[si].to_string())
        })
        .collect();
    let (mut set, mut compared, mut model_agree, mut majority_agree, mut rule_agree) = (0, 0, 0, 0, 0);
    for (b, shape) in w.bld.iter_mut().zip(votes) {
        let Some(shape) = shape else { continue };
        match b.claim.s("roof_shape").map(str::to_lowercase) {
            Some(t) => {
                compared += 1;
                model_agree += (shape == t) as usize;
                majority_agree += (majority.as_deref() == Some(t.as_str())) as usize;
                let half_short = gx::obb(&b.poly).map_or(0.0, |(_, _, _, hs)| hs);
                rule_agree += (roof::guess_shape(&rd, &learnt, &b.b.class, half_short) == t) as usize;
            }
            None => {
                b.claim.attrs.insert("roof_shape".into(), json!(shape));
                b.b.inferred.push("roof_shape".into());
                set += 1;
            }
        }
    }
    w.ledger.infer("roof shapes read by the imagery model where none is told", set);
    w.ledger.output.insert(
        "roof_imagery".into(),
        json!({"compared_with_told": compared, "model_agrees": model_agree, "always_majority_agrees": majority_agree, "majority_shape": majority, "rule_without_height_agrees": rule_agree,
               "note": "told shapes are stated or lidar-measured; the model reads no height; a self-check of the place's own data, not a held-out accuracy"}),
    );
    Ok(())
}
