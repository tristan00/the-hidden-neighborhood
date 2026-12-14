//! The year a detected object first shows in the satellite record (LOT110): a class layer whose
//! classes are years (sources/pools_sentinel2.json: the summer water index's first year over its
//! surroundings) tags each kept object of the kind with the commonest year under its outline. Cells
//! of the layer that no kept object covers are counted for the ledger: objects the satellite sees
//! and no detector drew (a pixel of 10 m cannot give their outline, so none is drawn).

use super::Found;
use geo::{BoundingRect, Contains};
use observe::world::World;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Since {
    layer: String,
    kind: String,
    /// the layer's classes in order; `none` is no year
    classes: Vec<String>,
    none: String,
}

pub(super) fn tag(w: &mut World, d: &Since, kept: &mut [Found]) {
    let Some(cv) = w.cover.as_ref() else { return };
    let Some(l) = cv.layers.get(&d.layer) else {
        w.ledger.gap(&format!("the year each {} first shows", d.kind), format!("no {} layer here", d.layer));
        return;
    };
    let at = |k: usize| geo::Point::new(cv.x0 + ((k % cv.nx) as f64 + 0.5) * cv.cell, cv.y0 + ((k / cv.nx) as f64 + 0.5) * cv.cell);
    let year = |v: f32| d.classes.get(v as usize).filter(|c| **c != d.none);
    let cells: Vec<usize> = (0..l.len()).filter(|&k| year(l[k]).is_some()).collect();
    let mut covered = vec![false; cells.len()];
    let mut tagged = 0;
    for f in kept.iter_mut().filter(|f| f.kind == d.kind) {
        let Some(r) = f.outline.bounding_rect() else { continue };
        let mut votes: BTreeMap<&String, usize> = BTreeMap::new();
        for (i, &k) in cells.iter().enumerate() {
            let p = at(k);
            if r.contains(&p) && f.outline.contains(&p) {
                covered[i] = true;
                if let Some(y) = year(l[k]) {
                    *votes.entry(y).or_default() += 1;
                }
            }
        }
        if let Some((y, _)) = votes.into_iter().max_by_key(|(_, n)| *n) {
            f.attrs.insert("since".into(), y.clone());
            tagged += 1;
        }
    }
    let unseen = covered.iter().filter(|c| !**c).count();
    w.ledger.observe(&format!("{} given the year they first show in the satellite record", d.kind), tagged);
    w.ledger.observe(&format!("{} layer cells under no detected {}", d.layer, d.kind), unseen);
}
