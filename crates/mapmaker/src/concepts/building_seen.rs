//! Buildings no source maps but the imagery shows: roof cells in the aerial cover (which, where lidar
//! covers the place, already stand above the ground) outside every footprint, wide enough to be a
//! building and not a wall's top. Each becomes a building classed like a mapped one (land use, size);
//! its height comes from the building_height concept after it.

use crate::concepts::building;
use crate::core::claims::{Claim, Geom};
use crate::core::world::World;
use anyhow::Result;
use geo::Area;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    roof: String,
    /// roof cells this close (m) to a mapped footprint belong to it (outline error, eaves)
    footprint_gap: f64,
    /// parts narrower than twice this (m) are walls, ridges of fences, eaves: not buildings
    open_m: f64,
    /// smallest building seen (m2)
    min_area: f64,
    /// outline simplification (m)
    simplify: f64,
    /// the source name these buildings carry
    source: String,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_seen")?;
    let Some(cov) = w.cover.clone() else {
        w.ledger.gap("buildings seen in imagery", "no aerial cover here");
        return Ok(());
    };
    let bd: building::Def = w.def("building")?;
    let mut roof = cov.mask(&[d.roof.as_str()], &w.bounds, 0.0);
    for b in &w.bld {
        roof.fill(&geo::Buffer::buffer(&b.poly, d.footprint_gap), false);
    }
    let roof = roof.open(d.open_m);
    let mut n = 0;
    for (k, part) in roof.parts().into_iter().enumerate() {
        let poly = crate::core::grid::Mask::from_cells(&roof, &part).polys(d.simplify);
        if poly.unsigned_area() < d.min_area {
            continue;
        }
        let c = Claim { source: d.source.clone(), unit: d.source.clone(), fid: format!("{k}"), kind: "building".into(), geom: Geom::Area(poly), attrs: Default::default(), priority: i64::MIN, attrs_only: false };
        if let Some(mut b) = building::make(w, &bd, c) {
            b.b.inferred.push("footprint: seen in the imagery, no source maps it".into());
            w.bld.push(b);
            n += 1;
        }
    }
    w.ledger.observe("buildings seen in the imagery that no source maps", n);
    Ok(())
}
