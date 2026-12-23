use map::area::{ObservedProp, ObservedShrub};
use map::claims::matches;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use geo::{Area, Buffer, Contains};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    raster: String,
    height_band: String,
    veg_band: String,
    veg_above: f64,
    veg_min: f64,
    height: [f64; 2],
    on: String,
    building_gap: f64,
    open_m: f64,
    min_area: f64,
    barrier_gap: f64,
    green: Vec<String>,
    mapped: String,
    default_height: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("shrub")?;
    let _ = &d.default_height;
    let Some(r) = w.raster(&d.raster) else {
        w.ledger.gap("shrubs", format!("no {} raster here", d.raster));
        mapped(w, &d, &gx::PolyBoxes::from_iter(std::iter::empty()), &mut vec![]);
        return Ok(());
    };
    let (Some(hb), Some(vb)) = (r.band(&d.height_band), r.band(&d.veg_band)) else {
        w.ledger.gap("shrubs from lidar", format!("{} has no {} and {} bands", d.raster, d.height_band, d.veg_band));
        return Ok(());
    };
    use rayon::prelude::*;
    let half = w.half;
    let cell = r.pixel_m();
    let n = (2.0 * half / cell).ceil() as usize;
    let centre = |i: usize, j: usize| P { x: -half + (i as f64 + 0.5) * cell, y: -half + (j as f64 + 0.5) * cell };
    let ((hard_polys, fence_polys), (near_blds, clear_polys)) = rayon::join(
        || {
            rayon::join(
                || {
                    w.area
                        .surfaces
                        .iter()
                        .filter(|s| !matches(Some(&s.kind), &d.on))
                        .map(|s| gx::poly_of(&s.rings))
                        .collect::<Vec<_>>()
                },
                || {
                    w.area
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
            rayon::join(
                || {
                    w.bld
                        .par_iter()
                        .map(|b| gx::close(&b.poly, 0.0).buffer(d.building_gap))
                        .collect::<Vec<_>>()
                },
                || {
                    let mut clear = Vec::new();
                    for e in &w.net.edges {
                        if e.bridge {
                            continue;
                        }
                        for s in 0..2 {
                            if let Some(wk) = e.walk[s].filter(|&v| v > 0.0) {
                                let hw = e.hw[s].unwrap_or(0.0);
                                let vg = e.verge[s].unwrap_or(0.0);
                                let from = hw + vg - 0.15;
                                let to = hw + vg + wk + 0.35;
                                let strip = if s == 0 { gx::strip(&e.pts, to, -from) } else { gx::strip(&e.pts, -from, to) };
                                clear.push(strip);
                            }
                        }
                    }
                    for b in &w.bld {
                        for dr in &b.b.doors {
                            let p = P { x: dr.p[0], y: dr.p[1] };
                            let dir = gx::norm(P { x: dr.dir[0], y: dr.dir[1] });
                            let lat = gx::perp(dir);
                        let width = dr.width.unwrap_or(1.0);
                        let (hw, depth) = if b.b.shop {
                            ((width * 0.5 + 3.0).max(3.5), 4.0)
                        } else {
                            (width * 0.5 + 1.0, 2.4)
                        };
                            let a = gx::sub(p, gx::mul(lat, hw));
                            let c = gx::add(p, gx::mul(lat, hw));
                            let d_pt = gx::add(c, gx::mul(dir, depth));
                            let e_pt = gx::add(a, gx::mul(dir, depth));
                            clear.push(gx::mp(gx::poly(vec![a, c, d_pt, e_pt, a])));
                        }
                    }
                    clear
                },
            )
        },
    );
    let mut near = map::grid::Mask::empty(n, n, -half, -half, cell);
    for nb in &near_blds {
        near.fill(nb, true);
    }
    let road_pad = geo::Buffer::buffer(&w.net.carriage, 0.45);
    let bld_polys: Vec<geo::Polygon> = w.bld.iter().flat_map(|b| b.poly.0.iter().cloned()).collect();
    let blocked_idx = gx::PolyBoxes::from_iter(
        road_pad
            .0
            .iter()
            .chain(bld_polys.iter())
            .chain(hard_polys.iter().flat_map(|m| m.0.iter()))
            .chain(fence_polys.iter().flat_map(|m| m.0.iter()))
            .chain(clear_polys.iter().flat_map(|m| m.0.iter())),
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
            if ok && near_row[i] {
                let p = P { x: -half + (i as f64 + 0.5) * cell, y };
                ok = cover.and_then(|c| c.at(p)).is_some_and(|k| green.contains(&k));
            }
            row[i] = ok;
        }
    });
    let shrubs_raw = gx::grid_region(n, n, -half, -half, cell, |i, j| mask[j * n + i]);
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
        out.push(ObservedShrub {
            rings: gx::rings_of(&gx::mp(poly)),
            height: Some(hs[hs.len() / 2]),
            source: d.raster.clone(),
            species: None,
            form: None,
        });
    }
    w.ledger.observe("shrub bodies seen in the lidar", out.len());
    w.ledger.gap("shrubs under tree crowns", "trunks and low limbs return at shrub height too");
    mapped(w, &d, &blocked_idx, &mut out);
    w.area.shrubs.extend(out);
    Ok(())
}

fn mapped(w: &mut World, d: &Def, blocked_idx: &gx::PolyBoxes, out: &mut Vec<ObservedShrub>) {
    use geo::{BoundingRect, Intersects};
    let mut polys: Vec<(Option<geo::Rect>, geo::MultiPolygon)> = out
        .iter()
        .map(|s| {
            let mp = gx::poly_of(&s.rings);
            (mp.bounding_rect(), mp)
        })
        .collect();
    let (mut held, mut drawn, mut points) = (0, 0, 0);
    for c in w.facts.get(&d.mapped).to_vec() {
        let height = c.f("height");
        let species = c.s("species").or(c.s("genus")).map(str::to_string);
        let form = c.s("form").or(c.s("leaf_cycle")).map(str::to_string);
        if let Some(a) = c.area() {
            let clipped = blocked_idx.subtract_from(gx::inter(a, &w.bounds));
            if !clipped.0.is_empty() {
                out.push(ObservedShrub { rings: gx::rings_of(&clipped), height, source: c.source.clone(), species, form });
                polys.push((clipped.bounding_rect(), clipped));
                drawn += 1;
            }
            continue;
        }
        let Some(p) = c.point() else { continue };
        if !w.in_bounds(p) {
            continue;
        }
        let pt = geo::Point(p);
        if polys.iter().any(|(bb, mp)| bb.is_some_and(|r| r.intersects(&pt)) && mp.contains(&pt)) {
            held += 1;
            continue;
        }
        if let Some(crown) = c.f("crown").filter(|x| *x > 0.0) {
            let disc = blocked_idx.subtract_from(pt.buffer(crown / 2.0));
            let keep: Vec<geo::Polygon> = disc.0.into_iter().filter(|poly| poly.unsigned_area() >= d.min_area.min(0.15)).collect();
            if keep.is_empty() {
                continue;
            }
            let clipped = geo::MultiPolygon::new(keep);
            out.push(ObservedShrub { rings: gx::rings_of(&clipped), height, source: c.source.clone(), species, form });
            polys.push((clipped.bounding_rect(), clipped));
            drawn += 1;
        } else {
            let mut attrs = BTreeMap::new();
            if let Some(sp) = species {
                attrs.insert("species".into(), sp);
            }
            if let Some(fm) = form {
                attrs.insert("form".into(), fm);
            }
            w.area.props.push(ObservedProp { kind: d.mapped.clone(), p: gx::round_pt(p), yaw: None, height, text: None, source: c.source.clone(), attrs });
            points += 1;
        }
    }
    w.ledger.observe("mapped shrubs seen in the lidar", held);
    w.ledger.observe("mapped shrubs with stated extent", drawn);
    w.ledger.observe("mapped point shrubs without stated crown (kept as props)", points);
}
