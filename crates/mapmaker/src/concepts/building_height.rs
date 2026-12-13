//! Building heights measured in a height raster (lidar): the top of a footprint is a high quantile
//! of the heights inside it, pulled in from the walls and with crown cells left out (a branch over a
//! roof is not the roof). A measured top replaces a stated or guessed one; a stated one that differs
//! by more than `conflict_m` is logged. The roof concept then takes its own height off the top.

use crate::core::gx::P;
use crate::core::world::World;
use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub raster: String,
    pub height_band: String,
    /// share of returns from multi-return pulses: crowns have many, a roof few
    pub veg_band: String,
    veg_min: f64,
    /// samples this far (m) inside the walls
    inset: f64,
    sample: f64,
    /// the top is this quantile of the samples (chimneys and antennas above it)
    quantile: f64,
    /// a footprint is measured with at least this many roof samples ...
    min_samples: usize,
    /// ... most of them standing at least this high (m): a crown-hidden or gone one is not measured
    min_height: f64,
    standing_share: f64,
    /// a stated height this far (m) from the measured one is logged
    pub conflict_m: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_height")?;
    let Some(r) = w.raster(&d.raster).cloned() else {
        w.ledger.gap("building heights from lidar", format!("no {} raster here", d.raster));
        return Ok(());
    };
    let (Some(hb), Some(vb)) = (r.band(&d.height_band), r.band(&d.veg_band)) else {
        w.ledger.gap("building heights from lidar", format!("{} has no {} and {} bands", d.raster, d.height_band, d.veg_band));
        return Ok(());
    };
    let (mut measured, mut conflicts) = (0, 0);
    for b in w.bld.iter_mut() {
        let Some(top) = top_in(&r, hb, vb, &b.poly, &d) else { continue };
        if let Some(stated) = b.claim.f("height") {
            if (stated - top).abs() > d.conflict_m {
                w.ledger.conflicts.push(format!("building {}: height {:.1} m stated, {:.1} m measured in the lidar (measured kept)", b.claim.key(), stated, top));
                conflicts += 1;
            }
        }
        b.claim.attrs.insert("height".into(), json!(top));
        b.b.eave = b.b.base + top;
        b.b.ridge = b.b.eave;
        b.b.inferred.retain(|x| x != "height");
        measured += 1;
    }
    w.ledger.observe("building heights measured in the lidar", measured);
    w.ledger.observe("stated building heights the lidar disagrees with", conflicts);
    Ok(())
}

/// the top of an outline in the height raster (bands `hb` height, `vb` multi-return share): a high
/// quantile of the roof samples inside it, crown cells left out; none when too few samples stand
pub fn top_in(r: &crate::core::raster::Raster, hb: usize, vb: usize, poly: &geo::MultiPolygon, d: &Def) -> Option<f64> {
    let inner = geo::Buffer::buffer(poly, -d.inset);
    let bb = geo::BoundingRect::bounding_rect(&inner)?;
    let mut hs: Vec<f64> = vec![];
    let mut y = bb.min().y + d.sample / 2.0;
    while y < bb.max().y {
        let mut x = bb.min().x + d.sample / 2.0;
        while x < bb.max().x {
            let p = P { x, y };
            if geo::Contains::contains(&inner, &geo::Point(p)) {
                if let (Some(h), Some(v)) = (r.at(hb, p), r.at(vb, p)) {
                    if (v as f64) < d.veg_min {
                        hs.push(h as f64);
                    }
                }
            }
            x += d.sample;
        }
        y += d.sample;
    }
    if hs.len() < d.min_samples || (hs.iter().filter(|h| **h >= d.min_height).count() as f64) < d.standing_share * hs.len() as f64 {
        return None;
    }
    hs.sort_by(|a, b| a.total_cmp(b));
    Some(hs[((hs.len() - 1) as f64 * d.quantile).round() as usize])
}
