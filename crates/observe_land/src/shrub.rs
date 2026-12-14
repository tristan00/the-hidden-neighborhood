//! Shrubs: low woody vegetation (bushes, shrub beds, unclipped hedges) seen in a lidar raster as
//! a surface between shrub heights over the ground. Under a crown nothing tells shrubs from the
//! trunk and low limbs (both return at shrub height), so shrubs there are a gap. Kept only on soft ground (not on paving, where
//! low returns are cars), away from buildings, and as bodies wide enough not to be a fence, a pole
//! or a trunk (an opening by `open_m`). Above `veg_above` a cell must have the split returns of
//! foliage (a shed roof has none). No shrub is assumed: where the raster is missing this is a gap.

use map::claims::matches;
use map::gx::{self, P};
use map::schema::Shrub;
use observe::world::World;
use anyhow::Result;
use geo::{Area, Buffer, Contains};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    raster: String,
    height_band: String,
    /// share of split returns above `veg_above`, and the share foliage reaches
    veg_band: String,
    veg_above: f64,
    veg_min: f64,
    /// shrub heights over the ground (m)
    height: [f64; 2],
    /// surfaces shrubs may stand on (cells with no surface may hold them too)
    on: String,
    /// clearance from building footprints (m)
    building_gap: f64,
    /// opening radius (m): narrower bodies are fences, poles, trunks
    open_m: f64,
    min_area: f64,
    /// half width (m) kept clear around barrier lines
    barrier_gap: f64,

}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("shrub")?;
    let Some(r) = w.raster(&d.raster).cloned() else {
        w.ledger.gap("shrubs", format!("no {} raster here", d.raster));
        return Ok(());
    };
    let (Some(hb), Some(vb)) = (r.band(&d.height_band), r.band(&d.veg_band)) else {
        // a surface model without returns (no vegetation band) cannot tell shrubs from walls
        w.ledger.gap("shrubs from lidar", format!("{} has no {} and {} bands", d.raster, d.height_band, d.veg_band));
        return Ok(());
    };
    let half = w.half;
    let cell = r.pixel_m();
    let n = (2.0 * half / cell).ceil() as usize;
    let centre = |i: usize, j: usize| P { x: -half + (i as f64 + 0.5) * cell, y: -half + (j as f64 + 0.5) * cell };
    // where shrubs may stand: soft or unsurfaced ground, off the carriageway, clear of buildings
    let hard: Vec<geo::MultiPolygon> = w.map.surfaces.iter().filter(|s| !matches(Some(&s.kind), &d.on)).map(|s| gx::poly_of(&s.rings)).collect();
    let hard = gx::union_all(&hard);
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let near_blds = gx::close(&blds, 0.0).buffer(d.building_gap);
    // barriers already drawn (a board fence two cells thick is no shrub)
    let fences: Vec<geo::MultiPolygon> = w.map.barriers.iter().map(|b| {
        let l: Vec<P> = b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
        gx::strip(&l, d.barrier_gap, d.barrier_gap)
    }).collect();
    let blocked = gx::union_all(&[hard, w.net.carriage.clone(), near_blds, gx::union_all(&fences)]);

    let mut mask = vec![false; n * n];
    for j in 0..n {
        for i in 0..n {
            let p = centre(i, j);
            let (Some(h), Some(v)) = (r.at(hb, p), r.at(vb, p)) else { continue };
            let (h, v) = (h as f64, v as f64);
            mask[j * n + i] = h >= d.height[0] && h <= d.height[1] && (h < d.veg_above || v >= d.veg_min);
        }
    }
    let shrubs_raw = gx::grid_region(n, n, -half, -half, cell, |i, j| mask[j * n + i]);
    let shrubs = gx::minus(&gx::open(&shrubs_raw, d.open_m), &blocked);
    // height: the median surface height of a body's cells
    let open_h = |p: P| r.at(hb, p).map(|h| h as f64).filter(|h| *h >= d.height[0] && *h <= d.height[1]);
    let mut bodies: Vec<(geo::Polygon, Vec<f64>)> = vec![];
    for poly in shrubs.0 {
        if poly.unsigned_area() < d.min_area {
            continue;
        }
        // height: the median surface height inside, capped at the shrub range
        let mut hs = vec![];
        let bb = geo::BoundingRect::bounding_rect(&poly).unwrap();
        let (i0, i1) = (((bb.min().x + half) / cell) as usize, (((bb.max().x + half) / cell) as usize).min(n - 1));
        let (j0, j1) = (((bb.min().y + half) / cell) as usize, (((bb.max().y + half) / cell) as usize).min(n - 1));
        for j in j0..=j1 {
            for i in i0..=i1 {
                let p = centre(i, j);
                if poly.contains(&geo::Point(p)) {
                    if let Some(h) = open_h(p) {
                        hs.push(h);
                    }
                }
            }
        }
        bodies.push((poly, hs));
    }
    let mut out = vec![];
    for (poly, mut hs) in bodies {
        if hs.is_empty() {
            continue;
        }
        hs.sort_by(|a, b| a.total_cmp(b));
        out.push(Shrub { rings: gx::rings_of(&gx::mp(poly)), height: hs[hs.len() / 2], source: d.raster.clone(), filled_by: String::new() });
    }
    w.ledger.observe("shrub bodies seen in the lidar", out.len());
    w.ledger.gap("shrubs under tree crowns", "trunks and low limbs return at shrub height too");
    w.map.shrubs = out;
    Ok(())
}
