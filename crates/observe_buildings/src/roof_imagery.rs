//! Roof shapes read in the orthophoto by an imagery model (BLD112), for footprints neither a
//! source nor the lidar tells: the model's roof classes (sources/roof_class_owl.json, zero-shot
//! boxes burnt into a class raster) are sampled over each footprint, and a shape holding at least
//! `share` of at least `min_px` voting pixels goes on the footprint's claim, marked inferred; the
//! roof concept then reads it as it reads a stated one. Where a shape is told (stated or measured),
//! the vote is only compared: against the told shape, beside two baselines the ledger reports with
//! it: always the place's commonest told shape, and the roof concept's own rule (class and width,
//! no height). Values in defs/concepts/roof_imagery.toml.

use crate::roof;
use crate::roof_lidar::sample;
use anyhow::Result;
use map::gx;
use observe::world::World;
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

/// the winning shape of a footprint's votes, if it wins clearly
fn vote(counts: &BTreeMap<String, usize>, d: &Def) -> Option<String> {
    let n: usize = counts.values().sum();
    let (s, c) = counts.iter().max_by_key(|(_, c)| **c)?;
    (n >= d.min_px && *c as f64 >= d.share * n as f64).then(|| s.clone())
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
    let (mut set, mut compared, mut model_agree, mut majority_agree, mut rule_agree) = (0, 0, 0, 0, 0);
    for b in w.bld.iter_mut() {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for p in sample::grid(&b.poly, img.pixel_m()) {
            let Some(v) = img.at(band, p) else { continue };
            if let Some(shape) = d.classes.get(v as usize).and_then(|c| d.shapes.get(c)) {
                *counts.entry(shape.clone()).or_default() += 1;
            }
        }
        let Some(shape) = vote(&counts, &d) else { continue };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_split_or_thin_vote_says_nothing() {
        let d = Def { raster: String::new(), band: String::new(), classes: vec![], shapes: BTreeMap::new(), min_px: 10, share: 0.6 };
        let v = |a: usize, b: usize| vote(&[("gabled".to_string(), a), ("flat".to_string(), b)].into_iter().collect(), &d);
        assert_eq!(v(8, 2).as_deref(), Some("gabled"));
        assert_eq!(v(5, 5), None);
        assert_eq!(v(3, 1), None);
    }
}
