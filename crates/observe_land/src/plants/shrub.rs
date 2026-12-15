//! Shrubs: low woody vegetation (bushes, shrub beds, unclipped hedges) seen in a lidar raster as
//! a surface between shrub heights over the ground. Under a crown nothing tells shrubs from the
//! trunk and low limbs (both return at shrub height), so shrubs there are a gap. Kept only on soft
//! ground (not on paving, where low returns are cars) and as bodies wide enough not to be a fence, a
//! pole or a trunk (an opening by `open_m`). Above `veg_above` a cell must have the split returns of
//! foliage (a shed roof has none). Next to a wall (within `building_gap`), where walls and eaves
//! return at shrub height too, a cell is a shrub only where the aerial cover sees vegetation there
//! (foundation plantings); elsewhere near walls it is not taken. No shrub is assumed: where the
//! raster is missing this is a gap.
//!
//! Mapped shrubs (points with a height): a lidar body holding one is that shrub; one no body holds
//! is drawn as a disc as wide as its stated crown, else as wide as it is tall, at its stated height,
//! else the place's median shrub height, marked inferred.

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
    /// aerial cover classes that are vegetation (a shrub next to a wall must be seen as one)
    green: Vec<String>,
    /// mapped shrubs: claim kind, and the height (m) of one when neither it nor the place's lidar says
    mapped: String,
    default_height: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("shrub")?;
    let Some(r) = w.raster(&d.raster) else {
        w.ledger.gap("shrubs", format!("no {} raster here", d.raster));
        return Ok(());
    };
    let (Some(hb), Some(vb)) = (r.band(&d.height_band), r.band(&d.veg_band)) else {
        // a surface model without returns (no vegetation band) cannot tell shrubs from walls
        w.ledger.gap("shrubs from lidar", format!("{} has no {} and {} bands", d.raster, d.height_band, d.veg_band));
        return Ok(());
    };
    use rayon::prelude::*;
    let half = w.half;
    let cell = r.pixel_m();
    let n = (2.0 * half / cell).ceil() as usize;
    let centre = |i: usize, j: usize| P { x: -half + (i as f64 + 0.5) * cell, y: -half + (j as f64 + 0.5) * cell };
    // where shrubs may stand: soft or unsurfaced ground, off the carriageway, clear of buildings
    // an inferred surface (ground hidden from the imagery, given what surrounds it) does not stop a
    // shrub the lidar sees
    let ((hard_polys, fence_polys), near_blds) = rayon::join(
        || {
            rayon::join(
                || {
                    w.map
                        .surfaces
                        .iter()
                        .filter(|s| !s.inferred && !matches(Some(&s.kind), &d.on))
                        .map(|s| gx::poly_of(&s.rings))
                        .collect::<Vec<_>>()
                },
                || {
                    w.map
                        .barriers
                        .par_iter()
                        .map(|b| {
                            let l: Vec<P> = b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
                            gx::strip(&l, d.barrier_gap, d.barrier_gap)
                        })
                        .collect::<Vec<_>>()
                },
            )
        },
        || {
            w.bld
                .par_iter()
                .map(|b| gx::close(&b.poly, 0.0).buffer(d.building_gap))
                .collect::<Vec<_>>()
        },
    );
    let mut near = map::grid::Mask::empty(n, n, -half, -half, cell);
    for nb in &near_blds {
        near.fill(nb, true);
    }
    let blocked_idx = gx::PolyBoxes::from_iter(
        w.net
            .carriage
            .0
            .iter()
            .chain(w.bld.iter().flat_map(|b| b.poly.0.iter()))
            .chain(hard_polys.iter().flat_map(|m| m.0.iter()))
            .chain(fence_polys.iter().flat_map(|m| m.0.iter())),
    );
    let green: Vec<&str> = d.green.iter().map(String::as_str).collect();
    let cover = w.cover.as_ref();

    let xs: Vec<Option<usize>> = (0..n).map(|i| r.col_x(-half + (i as f64 + 0.5) * cell)).collect();
    let mut mask = vec![false; n * n];
    mask.par_chunks_mut(n).enumerate().for_each(|(j, row)| {
        let y = -half + (j as f64 + 0.5) * cell;
        let Some(iy) = r.row_y(y) else { return };
        let near_row = &near.v[j * n..(j + 1) * n];
        for i in 0..n {
            let Some(ix) = xs[i] else { continue };
            let h = r.get(hb, ix, iy) as f64;
            let v = r.get(vb, ix, iy) as f64;
            let mut ok = h >= d.height[0] && h <= d.height[1] && (h < d.veg_above || v >= d.veg_min);
            // next to a wall: only where the imagery sees vegetation
            if ok && near_row[i] {
                let p = P { x: -half + (i as f64 + 0.5) * cell, y };
                ok = cover.and_then(|c| c.at(p)).is_some_and(|k| green.contains(&k));
            }
            row[i] = ok;
        }
    });
    let shrubs_raw = gx::grid_region(n, n, -half, -half, cell, |i, j| mask[j * n + i]);
    // by the isoperimetric inequality, no polygon with area < pi * r^2 can survive opening by radius r
    let open_min_area = std::f64::consts::PI * d.open_m * d.open_m * 0.99;
    let bodies: Vec<(geo::Polygon, Vec<f64>)> = shrubs_raw
        .0
        .into_par_iter()
        .filter(|poly| poly.unsigned_area() >= open_min_area)
        .flat_map_iter(|poly| {
            let opened = gx::open(&gx::mp(poly), d.open_m);
            if opened.0.is_empty() {
                return Vec::new().into_iter();
            }
            let cut = blocked_idx.subtract_from(opened);
            cut.0.into_iter()
        })
        .filter_map(|poly| {
            if poly.unsigned_area() < d.min_area {
                return None;
            }
            // height: the median surface height inside, capped at the shrub range
            let mut hs = vec![];
            let bb = geo::BoundingRect::bounding_rect(&poly)?;
            let (i0, i1) = (((bb.min().x + half) / cell) as usize, (((bb.max().x + half) / cell) as usize).min(n - 1));
            let (j0, j1) = (((bb.min().y + half) / cell) as usize, (((bb.max().y + half) / cell) as usize).min(n - 1));
            for j in j0..=j1 {
                let y = -half + (j as f64 + 0.5) * cell;
                let Some(iy) = r.row_y(y) else { continue };
                for i in i0..=i1 {
                    let Some(ix) = xs[i] else { continue };
                    let p = centre(i, j);
                    if poly.contains(&geo::Point(p)) {
                        let h = r.get(hb, ix, iy) as f64;
                        if h >= d.height[0] && h <= d.height[1] {
                            hs.push(h);
                        }
                    }
                }
            }
            Some((poly, hs))
        })
        .collect();
    let mut out = vec![];
    for (poly, mut hs) in bodies {
        if hs.is_empty() {
            continue;
        }
        hs.sort_by(|a, b| a.total_cmp(b));
        out.push(Shrub { rings: gx::rings_of(&gx::mp(poly)), height: hs[hs.len() / 2], source: d.raster.clone(), inferred: false, ..Default::default() });
    }
    w.ledger.observe("shrub bodies seen in the lidar", out.len());
    w.ledger.gap("shrubs under tree crowns", "trunks and low limbs return at shrub height too");
    let mut hs: Vec<f64> = out.iter().map(|s| s.height).collect();
    let median = super::median(&mut hs);
    mapped(w, &d, &mut out, median);
    w.map.shrubs.extend(out);
    Ok(())
}

/// mapped shrub points: a seen body holding one is that shrub; others are discs, marked inferred
fn mapped(w: &mut World, d: &Def, out: &mut Vec<Shrub>, median: Option<f64>) {
    use geo::{BoundingRect, Intersects};
    let mut polys: Vec<(Option<geo::Rect>, geo::MultiPolygon)> = out
        .iter()
        .map(|s| {
            let mp = gx::poly_of(&s.rings);
            (mp.bounding_rect(), mp)
        })
        .collect();
    let (mut held, mut drawn) = (0, 0);
    for c in w.facts.get(&d.mapped).to_vec() {
        let Some(p) = c.point() else { continue };
        if !w.in_bounds(p) {
            continue;
        }
        let pt = geo::Point(p);
        if polys.iter().any(|(bb, mp)| bb.is_some_and(|r| r.intersects(&pt)) && mp.contains(&pt)) {
            held += 1;
            continue;
        }
        let height = c.f("height").or(median).unwrap_or(d.default_height);
        let r = c.f("crown").unwrap_or(height) / 2.0;
        let disc = geo::Buffer::buffer(&pt, r);
        let species = c.s("species").or(c.s("genus")).unwrap_or("").to_string();
        let form = c.s("form").or(c.s("leaf_cycle")).unwrap_or("").to_string();
        out.push(Shrub { rings: gx::rings_of(&disc), height, source: c.source.clone(), inferred: true, species, form, ..Default::default() });
        polys.push((disc.bounding_rect(), disc));
        drawn += 1;
    }
    w.ledger.observe("mapped shrubs seen in the lidar", held);
    w.ledger.infer("mapped shrubs drawn as discs (a size not seen)", drawn);
}
