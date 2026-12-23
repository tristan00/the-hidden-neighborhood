use map::area::ObservedWater;
use map::claims::matches;
use map::gx::{self, P};
use map::raster::Raster;
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains, Intersects, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AreaRule {
    kind: String,
    #[serde(default)]
    when: BTreeMap<String, String>,
    #[serde(default)]
    kind_attr: String,
    water: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    kind: String,
    #[serde(default)]
    when: BTreeMap<String, String>,
    kind_attr: String,
    width_attr: String,
    width: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyDef {
    min_area: f64,
    tree_cover: String,
    veg_cover: String,
    impervious_cover: String,
    water_cover: String,
    canopy_height: f64,
    min_water_share: f64,
    max_non_water_share: f64,
    low_ndvi: f64,
    min_ndwi: f64,
    max_lidar_std_z: f64,
    min_lidar_spread_share: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    area: Vec<AreaRule>,
    line: Vec<Line>,
    lidar: String,
    dtm_band: String,
    density_band: String,
    rise: f64,
    step: f64,
    min_sections: usize,
    coast: String,
    coast_cell: f64,
    open_cells: usize,
    min_area: f64,
    imagery_layer: String,
    imagery_class: String,
    surface: String,
    verify: VerifyDef,
}

fn ground(w: &World, lidar: Option<(&Raster, usize)>, p: P) -> Option<f64> {
    let datum = w.area.terrain.as_ref().map(|t| t.datum)?;
    if let Some(v) = lidar.and_then(|(r, b)| r.at(b, p)).filter(|v| v.is_finite()) {
        return Some(v as f64 - datum);
    }
    w.area.terrain.as_ref().and_then(|t| t.at([p.x, p.y]))
}

fn is_flat_basin(w: &World, lidar: Option<(&Raster, usize)>, m: &MultiPolygon, step: f64) -> bool {
    let mut zs = vec![];
    for poly in &m.0 {
        for ring in std::iter::once(poly.exterior()).chain(poly.interiors()) {
            let l: Vec<P> = ring.0.clone();
            let len = gx::length(&l);
            let k = (len / step).ceil().max(1.0) as usize;
            for i in 0..k {
                if let Some(g) = ground(w, lidar, gx::along(&l, i as f64 * step).0) {
                    if g.is_finite() {
                        zs.push(g);
                    }
                }
            }
        }
    }
    if zs.len() < 3 {
        return true;
    }
    zs.sort_by(|a, b| a.total_cmp(b));
    let n = zs.len();
    let p10 = zs[n / 10];
    let p90 = zs[(n * 9).min(n - 1) / 10];
    let span = zs[n - 1] - zs[0];
    (p90 - p10) <= 0.65 && span <= 1.5
}

fn is_non_water_cover(name: &str) -> bool {
    matches!(
        name,
        "paved" | "impervious" | "built" | "building" | "road" | "asphalt" | "concrete" | "bare"
    )
}

fn flair_kind(cls: i64) -> u8 {
    match cls {
        4 | 12 => 1,
        5 | 6 | 7 | 8 | 9 | 10 | 15 | 16 => 2,
        0 | 2 | 17 => 3,
        _ => 0,
    }
}

fn lacks_water_evidence(
    w: &World,
    m: &MultiPolygon,
    d: &Def,
    lidar_r: Option<&Raster>,
    canopy: Option<(&Raster, usize)>,
    nir_ortho: Option<(&Raster, usize, usize, Option<usize>)>,
    flair_r: Option<(&Raster, usize)>,
) -> bool {
    let v = &d.verify;
    let area = m.unsigned_area();
    if area < v.min_area {
        return false;
    }
    let (mut water_share, mut cov_veg_tree_share, mut cov_imp_share) = (0.0, 0.0, 0.0);
    let (mut has_ndvi, mut ndvi_low, mut ndvi_n) = (false, 0usize, 0usize);
    let (mut has_ndwi, mut ndwi_pos, mut ndwi_n) = (false, 0usize, 0usize);
    let (mut has_flair, mut fl_water, mut fl_veg, mut fl_imp, mut fl_n) = (false, 0usize, 0usize, 0usize, 0usize);
    if let Some(cov) = w.cover.as_ref() {
        let (shares, tot) = cov.shares(m);
        if tot > 0 {
            for (name, share) in shares {
                if matches(Some(name.as_str()), &v.water_cover) {
                    water_share += share;
                }
                if matches(Some(name.as_str()), &v.tree_cover) || matches(Some(name.as_str()), &v.veg_cover) {
                    cov_veg_tree_share += share;
                }
                if matches(Some(name.as_str()), &v.impervious_cover) {
                    cov_imp_share += share;
                }
            }
        }
        let ndvi_layer = cov.layers.get("ndvi");
        let ndwi_layer = cov.layers.get("ndwi");
        let flair_layer = cov.layers.get("flair");
        if ndvi_layer.is_some() || ndwi_layer.is_some() || flair_layer.is_some() {
            map::scan::scan_mp(m, cov.x0, cov.y0, cov.cell, cov.nx, cov.ny, |i, j| {
                let k = j * cov.nx + i;
                let cname = cov.names.get(cov.class[k] as usize).map(String::as_str);
                let is_imp = matches(cname, &v.impervious_cover) || cname == Some("bare");
                if let Some(nv) = ndvi_layer {
                    let val = nv[k] as f64;
                    if val.is_finite() {
                        ndvi_n += 1;
                        if val < v.low_ndvi && !is_imp {
                            ndvi_low += 1;
                        }
                    }
                }
                if let Some(wv) = ndwi_layer {
                    let val = wv[k] as f64;
                    if val.is_finite() {
                        ndwi_n += 1;
                        if val >= v.min_ndwi {
                            ndwi_pos += 1;
                        }
                    }
                }
                if let Some(fl) = flair_layer {
                    let val = fl[k];
                    if val.is_finite() {
                        fl_n += 1;
                        match flair_kind(val.round() as i64) {
                            1 => fl_water += 1,
                            2 => fl_veg += 1,
                            3 => fl_imp += 1,
                            _ => {}
                        }
                    }
                }
            });
            has_ndvi = ndvi_n > 0;
            has_ndwi = ndwi_n > 0;
            has_flair = fl_n > 0;
        }
    }
    let step = (area / 400.0).sqrt().clamp(1.5, 4.0);
    let (mut has_canopy, mut canopy_tall, mut canopy_n) = (false, 0usize, 0usize);
    let mut total_pts = 0usize;
    let mut zs: Vec<f64> = vec![];
    let dtm_b = lidar_r.and_then(|r| r.band(&d.dtm_band));
    let lh_b = lidar_r.and_then(|r| r.band("height"));
    let dens_b = lidar_r.and_then(|r| r.band(&d.density_band));
    let cov_h = w.cover.as_ref().and_then(|c| c.layers.get("height"));
    if (canopy.is_some()
        || (nir_ortho.is_some() && (!has_ndvi || !has_ndwi))
        || (flair_r.is_some() && !has_flair)
        || dtm_b.is_some()
        || lh_b.is_some()
        || cov_h.is_some())
        && !m.0.is_empty()
    {
        if let Some(rb) = geo::BoundingRect::bounding_rect(m) {
            let nx = ((rb.width() / step).ceil().max(1.0) as usize).min(256);
            let ny = ((rb.height() / step).ceil().max(1.0) as usize).min(256);
            let need_nir_ndvi = !has_ndvi;
            let need_nir_ndwi = !has_ndwi;
            let need_flair = !has_flair;
            let (mut n_ndvi_low, mut n_ndvi_n, mut n_ndwi_pos, mut n_ndwi_n) = (0usize, 0usize, 0usize, 0usize);
            for j in 0..ny {
                let y = rb.min().y + (j as f64 + 0.5) * step;
                for i in 0..nx {
                    let p = P { x: rb.min().x + (i as f64 + 0.5) * step, y };
                    if !m.contains(&geo::Point(p)) {
                        continue;
                    }
                    total_pts += 1;
                    if let Some((cr, cb)) = canopy {
                        if let Some(h) = cr.at(cb, p).filter(|x| x.is_finite()) {
                            canopy_n += 1;
                            if h as f64 >= v.canopy_height {
                                canopy_tall += 1;
                            }
                        }
                    }
                    if let Some((fr, fb)) = flair_r {
                        if need_flair {
                            if let Some(fv) = fr.at(fb, p).filter(|x| x.is_finite()) {
                                fl_n += 1;
                                match flair_kind(fv.round() as i64) {
                                    1 => fl_water += 1,
                                    2 => fl_veg += 1,
                                    3 => fl_imp += 1,
                                    _ => {}
                                }
                            }
                        }
                    }
                    if let Some((nr, nb, rb_i, gb_opt)) = nir_ortho {
                        if need_nir_ndvi {
                            if let (Some(nv), Some(rv)) = (nr.at(nb, p), nr.at(rb_i, p)) {
                                let sum = nv as f64 + rv as f64;
                                if sum.abs() > 1e-3 {
                                    let idx = (nv as f64 - rv as f64) / sum;
                                    n_ndvi_n += 1;
                                    if idx < v.low_ndvi {
                                        n_ndvi_low += 1;
                                    }
                                }
                            }
                        }
                        if need_nir_ndwi {
                            if let (Some(nv), Some(gb_i)) = (nr.at(nb, p), gb_opt) {
                                if let Some(gv) = nr.at(gb_i, p) {
                                    let sum = gv as f64 + nv as f64;
                                    if sum.abs() > 1e-3 {
                                        let idx = (gv as f64 - nv as f64) / sum;
                                        n_ndwi_n += 1;
                                        if idx >= v.min_ndwi {
                                            n_ndwi_pos += 1;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(lr) = lidar_r {
                        let has_ret = dens_b.is_none_or(|db| lr.at(db, p).is_some_and(|dv| dv.is_finite() && dv > 0.0));
                        if has_ret {
                            let zv = match (dtm_b.and_then(|b| lr.at(b, p)), lh_b.and_then(|b| lr.at(b, p))) {
                                (Some(dt), Some(hv)) if dt.is_finite() && hv.is_finite() => Some(dt as f64 + (hv as f64).max(0.0)),
                                (Some(dt), _) if dt.is_finite() => Some(dt as f64),
                                (_, Some(hv)) if hv.is_finite() => Some(hv as f64),
                                _ => None,
                            };
                            if let Some(z) = zv {
                                zs.push(z);
                            }
                        }
                    } else if let Some(h) = w.cover.as_ref().and_then(|c| c.layer("height", p)).filter(|h| h.is_finite()) {
                        zs.push(h as f64);
                    }
                }
            }
            has_canopy = canopy_n > 0;
            if need_flair && fl_n > 0 {
                has_flair = true;
            }
            if need_nir_ndvi && n_ndvi_n > 0 {
                has_ndvi = true;
                ndvi_low = n_ndvi_low;
                ndvi_n = n_ndvi_n;
            }
            if need_nir_ndwi && n_ndwi_n > 0 {
                has_ndwi = true;
                ndwi_pos = n_ndwi_pos;
                ndwi_n = n_ndwi_n;
            }
        }
    }
    let canopy_share = if has_canopy { canopy_tall as f64 / canopy_n as f64 } else { 0.0 };
    let ndvi_low_share = if has_ndvi { ndvi_low as f64 / ndvi_n as f64 } else { 0.0 };
    let ndwi_pos_share = if has_ndwi { ndwi_pos as f64 / ndwi_n as f64 } else { 0.0 };
    let flair_water_share = if has_flair { fl_water as f64 / fl_n as f64 } else { 0.0 };
    let flair_veg_share = if has_flair { fl_veg as f64 / fl_n as f64 } else { 0.0 };
    let flair_imp_share = if has_flair { fl_imp as f64 / fl_n as f64 } else { 0.0 };
    let water_evidence_share = water_share
        .max(flair_water_share)
        .max(ndwi_pos_share)
        .max(if !has_ndwi { ndvi_low_share } else { 0.0 });
    let veg_or_tree_share = cov_veg_tree_share.max(flair_veg_share).max(canopy_share);
    let impervious_or_bld_share = cov_imp_share.max(flair_imp_share);
    let land_override = water_evidence_share < v.min_water_share && (veg_or_tree_share + impervious_or_bld_share >= v.max_non_water_share);
    let lidar_non_flat = if zs.len() >= 9 && total_pts > 0 && (zs.len() as f64 / total_pts as f64) >= v.min_lidar_spread_share {
        let mean = zs.iter().sum::<f64>() / zs.len() as f64;
        let std_z = (zs.iter().map(|z| (z - mean) * (z - mean)).sum::<f64>() / zs.len() as f64).sqrt();
        zs.sort_by(|a, b| a.total_cmp(b));
        let med_z = zs[zs.len() / 2];
        let deviate_share = zs.iter().filter(|z| (**z - med_z).abs() > v.max_lidar_std_z).count() as f64 / total_pts as f64;
        std_z > v.max_lidar_std_z && deviate_share >= v.min_lidar_spread_share
    } else {
        false
    };
    land_override || lidar_non_flat
}

fn shore(w: &World, lidar: Option<(&Raster, usize)>, m: &MultiPolygon, step: f64) -> Option<f64> {
    let mut v = vec![];
    for poly in &m.0 {
        for ring in std::iter::once(poly.exterior()).chain(poly.interiors()) {
            let l: Vec<P> = ring.0.clone();
            let len = gx::length(&l);
            let k = (len / step).ceil().max(1.0) as usize;
            for i in 0..k {
                if let Some(g) = ground(w, lidar, gx::along(&l, i as f64 * step).0) {
                    v.push(g);
                }
            }
        }
    }
    map::median(&mut v)
}

fn sections(w: &World, lidar: (&Raster, usize), l: &[P], width: f64, d: &Def) -> Option<(f64, f64, f64)> {
    let px = lidar.0.pixel_m();
    let search = 2.0 * width;
    let near = width / 2.0;
    let len = gx::length(l);
    let k = (len / d.step).floor() as usize;
    let (mut left, mut right, mut beds) = (vec![], vec![], vec![]);
    for i in 0..=k {
        let (p, dir) = gx::along(l, i as f64 * d.step);
        if !w.in_bounds(p) {
            continue;
        }
        let n = gx::perp(gx::norm(dir));
        let m = (search / px).ceil() as i64;
        let g: Vec<(f64, Option<f64>)> = (-m..=m).map(|s| {
            let t = s as f64 * px;
            (t, ground(w, Some(lidar), gx::add(p, gx::mul(n, t))))
        }).collect();
        let Some((tb, bed)) = g.iter().filter(|(t, _)| t.abs() <= near).filter_map(|(t, v)| v.map(|v| (*t, v))).min_by(|a, b| a.1.total_cmp(&b.1)) else { continue };
        let up = g.iter().filter(|(t, _)| *t > tb).find(|(_, v)| v.is_some_and(|v| v >= bed + d.rise)).map(|x| x.0);
        let down = g.iter().rev().filter(|(t, _)| *t < tb).find(|(_, v)| v.is_some_and(|v| v >= bed + d.rise)).map(|x| x.0);
        if let (Some(a), Some(b)) = (up, down) {
            left.push(a.max(0.0));
            right.push((-b).max(0.0));
            beds.push(bed);
        }
    }
    if beds.len() < d.min_sections {
        return None;
    }
    let med = map::median;
    Some((med(&mut left)?, med(&mut right)?, med(&mut beds)?))
}

fn sea(w: &World, lines: &[Vec<P>], cell: f64) -> MultiPolygon {
    use rayon::prelude::*;
    let segs: Vec<(P, P)> = lines.iter().flat_map(|l| l.windows(2).map(|s| (s[0], s[1]))).collect();
    if segs.is_empty() {
        return gx::empty();
    }
    let n = (2.0 * w.half / cell).ceil() as usize;
    let mut m = map::grid::Mask::empty(n, n, -w.half, -w.half, cell);
    let half = w.half;
    m.v.par_chunks_mut(n).enumerate().for_each(|(j, row)| {
        let y = -half + (j as f64 + 0.5) * cell;
        for (i, dst) in row.iter_mut().enumerate() {
            let p = P { x: -half + (i as f64 + 0.5) * cell, y };
            let mut best_d2 = f64::INFINITY;
            let mut best = (segs[0].0, segs[0].1);
            for &(a, b) in &segs {
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let l2 = dx * dx + dy * dy;
                let t = if l2 > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let (qx, qy) = (a.x + dx * t - p.x, a.y + dy * t - p.y);
                let d2 = qx * qx + qy * qy;
                if d2 < best_d2 {
                    best_d2 = d2;
                    best = (a, b);
                }
            }
            *dst = gx::cross(gx::sub(best.1, best.0), gx::sub(p, best.0)) < 0.0;
        }
    });
    m.polys(cell / 2.0)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("water")?;
    let mut blds_cache: Option<MultiPolygon> = None;
    let lidar_r = w.raster(&d.lidar).cloned();
    let lidar = lidar_r.as_ref().and_then(|r| Some((r, r.band(&d.dtm_band)?)));
    let canopy_r = w.raster("canopy").and_then(|cr| cr.band("height").map(|b| (cr, b)));
    let nir_ortho_r = w.raster("nir_ortho").and_then(|nr| Some((nr, nr.band("nir")?, nr.band("red")?, nr.band("green"))));
    let flair_r = w.raster("land_cover_flair").and_then(|fr| fr.band("class").map(|b| (fr, b)));
    let mut rejected_forest = 0usize;
    let mut bodies: Vec<(MultiPolygon, String, Option<f64>, &str, String, bool)> = vec![];
    for a in &d.area {
        for c in w.facts.get(&a.kind) {
            let Some(m) = c.area() else { continue };
            if !m.intersects(&w.bounds) || !a.when.iter().all(|(k, p)| matches(c.s(k), p)) {
                continue;
            }
            let blds = blds_cache.get_or_insert_with(|| gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>()));
            let kind = c.s(&a.kind_attr).unwrap_or(&a.water).to_string();
            let clipped = gx::minus(&gx::inter(m, &w.bounds), blds);
            if a.kind == "water" && kind != "pool" && lacks_water_evidence(w, &clipped, &d, lidar_r.as_ref(), canopy_r, nir_ortho_r, flair_r) {
                rejected_forest += 1;
                continue;
            }
            bodies.push((clipped, kind, None, "shore", c.source.clone(), false));
        }
    }
    if rejected_forest > 0 {
        w.ledger.observe("vector water polygons rejected as forested without water evidence", rejected_forest);
    }
    let mapped_areas = bodies.len();
    let mapped_water = gx::union_all(&bodies.iter().map(|b| b.0.clone()).collect::<Vec<_>>());
    let (mut measured, mut stated, mut defaulted) = (0, 0, 0);
    for ln in &d.line {
        for c in w.facts.get(&ln.kind) {
            let Some(l) = c.line() else { continue };
            if !ln.when.iter().all(|(k, p)| matches(c.s(k), p)) {
                continue;
            }
            let kind = c.s(&ln.kind_attr).unwrap_or("waterway").to_string();
            let (half, bed, inferred) = match (c.f(&ln.width_attr).filter(|v| *v > 0.0), lidar.and_then(|li| sections(w, li, l, ln.width, &d))) {
                (Some(s), m) => {
                    stated += 1;
                    ((s / 2.0, s / 2.0), m.map(|x| x.2), false)
                }
                (None, Some((a, b, bed))) => {
                    measured += 1;
                    ((a, b), Some(bed), false)
                }
                (None, None) => ((ln.width / 2.0, ln.width / 2.0), None, true),
            };
            let pieces: Vec<Vec<P>> = if inferred && !mapped_water.0.is_empty() {
                unmapped_line_pieces(l, &mapped_water)
            } else {
                vec![l.clone()]
            };
            if pieces.is_empty() {
                continue;
            }
            if inferred {
                defaulted += 1;
            }
            let strips: Vec<MultiPolygon> = pieces.iter().map(|pts| gx::strip(pts, half.0, half.1)).collect();
            let a = gx::minus(&gx::union_all(&strips), &w.net.carriage);
            if a.intersects(&w.bounds) {
                bodies.push((a, kind, bed, "bed", c.source.clone(), inferred));
            }
        }
    }
    w.ledger.observe("waterway widths measured across the lidar ground", measured);
    w.ledger.observe("waterway widths stated", stated);
    if defaulted > 0 {
        w.ledger.gap("waterway width", format!("{defaulted} waterways: no stated width and unmeasured in lidar"));
    }
    let coast: Vec<Vec<P>> = w.facts.get(&d.coast).iter().filter_map(|c| c.line().cloned()).collect();
    if !coast.is_empty() {
        let s = sea(w, &coast, d.coast_cell);
        if !s.0.is_empty() {
            bodies.push((s, "sea".into(), None, "shore", d.coast.clone(), false));
        }
    }
    let (mut unseen, mut dry, mut unconfirmed) = (0, 0, 0);
    if let Some(r) = &lidar_r {
        if let Some(db) = r.band(&d.density_band) {
            let empty: Vec<bool> = (0..r.w * r.h).map(|i| r.data[db].get(i) <= 0.0).collect();
            let open = crate::plants::morph(&crate::plants::morph(&empty, r.w, r.h, d.open_cells, false), r.w, r.h, d.open_cells, true);
            if open.iter().any(|&o| o) {
                let blds = blds_cache.get_or_insert_with(|| gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>()));
                let canopy = w.raster("canopy").and_then(|cr| cr.band("height").map(|b| (cr, b)));
                let plaza_or_built: Vec<MultiPolygon> = w
                    .facts
                    .get("landuse")
                    .iter()
                    .filter(|c| matches!(c.s("use"), Some("plaza" | "pedestrian" | "square" | "commercial" | "retail" | "residential" | "industrial" | "parking")))
                    .filter_map(|c| c.area().cloned())
                    .collect();
                let mut taken_parts = vec![blds.clone(), w.net.outer.clone()];
                taken_parts.extend(bodies.iter().map(|b| b.0.clone()));
                taken_parts.extend(plaza_or_built);
                let taken = gx::union_all(&taken_parts);
                let px = r.pixel_m();
                let mut cells = vec![];
                for (i, o) in open.iter().enumerate() {
                    if *o {
                        let p = r.at_px((i % r.w) as f64, (i / r.w) as f64);
                        let under_canopy = canopy.is_some_and(|(cr, cb)| cr.at(cb, p).is_some_and(|h| h >= 1.2));
                        if w.in_bounds(p) && !under_canopy && !taken.contains(&geo::Point(p)) {
                            cells.push(p);
                        }
                    }
                }
                if !cells.is_empty() {
                    let n = (2.0 * w.half / px).ceil() as usize;
                    let mut m = map::grid::Mask::empty(n, n, -w.half, -w.half, px);
                    for p in cells {
                        let (i, j) = (((p.x + w.half) / px) as usize, ((p.y + w.half) / px) as usize);
                        m.v[j.min(n - 1) * n + i.min(n - 1)] = true;
                    }
                    let min_lake = d.min_area.max(120.0);
                    let cover = w.cover.as_ref().filter(|c| c.layers.contains_key(&d.imagery_layer));
                    for poly in m.polys(px / 2.0).0 {
                        if poly.unsigned_area() < min_lake {
                            continue;
                        }
                        let poly = gx::mp(poly);
                        match cover.map(|c| c.shares(&poly).0.get(&d.imagery_class).copied().unwrap_or(0.0)) {
                            Some(s) if s >= 0.72 => {
                                unseen += 1;
                                bodies.push((poly, "water".into(), None, "shore", d.lidar.clone(), false));
                            }
                            Some(_) => dry += 1,
                            None => unconfirmed += 1,
                        }
                    }
                }
            }
        }
    }
    w.ledger.observe("water areas mapped", mapped_areas);
    w.ledger.observe("water areas no source maps: no lidar returns and water in the imagery", unseen);
    w.ledger.observe("lidar holes the imagery does not see as water (not drawn)", dry);
    if unconfirmed > 0 {
        w.ledger.gap("lidar holes as water", &format!("{unconfirmed} holes not drawn: no near-infrared image here to see water in"));
    }
    if let Some(cov) = w.cover.as_ref() {
        let min_lake = d.min_area.max(120.0);
        let water_id = cov.id(&d.imagery_class);
        let ndwi = cov.layers.get(&d.imagery_layer);
        let ndvi = cov.layers.get("ndvi");
        let height_layer = cov.layers.get("height");
        if water_id.is_some() || ndwi.is_some() {
            let blds = blds_cache.get_or_insert_with(|| gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>()));
            let canopy = w.raster("canopy").and_then(|cr| cr.band("height").map(|b| (cr, b)));
            let mut taken_parts = vec![blds.clone(), w.net.outer.clone(), w.mapped.clone()];
            taken_parts.extend(bodies.iter().map(|b| b.0.clone()));
            let taken = gx::union_all(&taken_parts);
            let taken_boxes = gx::PolyBoxes::of(&taken);
            let non_water_class: Vec<bool> = cov.names.iter().map(|s| is_non_water_cover(s)).collect();
            let step = cov.cell.max(1.0);
            let n = (2.0 * w.half / step).ceil() as usize;
            let mut m = map::grid::Mask::empty(n, n, -w.half, -w.half, step);
            for j in 0..n {
                let y = -w.half + (j as f64 + 0.5) * step;
                let cy = ((y - cov.y0) / cov.cell).floor();
                if cy < 0.0 || (cy as usize) >= cov.ny {
                    continue;
                }
                let cy = cy as usize;
                for i in 0..n {
                    let x = -w.half + (i as f64 + 0.5) * step;
                    let cx = ((x - cov.x0) / cov.cell).floor();
                    if cx < 0.0 || (cx as usize) >= cov.nx {
                        continue;
                    }
                    let k = cy * cov.nx + cx as usize;
                    if non_water_class.get(cov.class[k] as usize).copied().unwrap_or(false) {
                        continue;
                    }
                    let is_cov = water_id.is_some_and(|id| cov.class[k] == id);
                    let is_ndwi = ndwi.is_some_and(|v| {
                        let wv = v[k];
                        wv.is_finite() && wv >= 0.25 && ndvi.is_none_or(|nv| !nv[k].is_finite() || nv[k] < 0.15)
                    });
                    if !is_cov && !is_ndwi {
                        continue;
                    }
                    let p = P { x, y };
                    if !w.in_bounds(p) {
                        continue;
                    }
                    if canopy.is_some_and(|(cr, cb)| cr.at(cb, p).is_some_and(|h| h >= 1.2)) {
                        continue;
                    }
                    if height_layer.is_some_and(|hl| hl[k].is_finite() && hl[k] > 2.0) {
                        continue;
                    }
                    if taken_boxes.contains_pt(p) {
                        continue;
                    }
                    m.v[j * n + i] = true;
                }
            }
            let src = if ndwi.is_some() { d.imagery_layer.clone() } else { "aerial_cover".into() };
            let mut img_water = 0usize;
            for poly in m.polys(step / 2.0).0 {
                if poly.unsigned_area() < min_lake {
                    continue;
                }
                let clean = gx::clean(gx::minus(&gx::mp(poly), &taken));
                if clean.unsigned_area() >= min_lake && is_flat_basin(w, lidar, &clean, d.step) {
                    img_water += 1;
                    bodies.push((clean, "water".into(), None, "shore", src.clone(), false));
                }
            }
            if img_water > 0 {
                w.ledger.observe("water areas seen in aerial cover or NDWI", img_water);
            }
        }
    }
    let mut out = vec![];
    for (m, kind, bed, how, source, inferred) in bodies {
        let m = gx::clean(gx::minus(&gx::inter(&m, &w.bounds), &w.mapped));
        if m.0.is_empty() {
            continue;
        }
        let (level, level_from) = match (bed, shore(w, lidar, &m, d.step)) {
            (Some(b), _) => (Some(gx::round_pt(P { x: b, y: 0.0 })[0]), Some(how.into())),
            (None, Some(s)) => (Some(gx::round_pt(P { x: s, y: 0.0 })[0]), Some("shore".into())),
            (None, None) => (None, None),
        };
        w.surface(&d.surface.clone(), &m, None, &source);
        w.mapped = gx::union_all(&[w.mapped.clone(), m.clone()]);
        out.push(ObservedWater { rings: gx::rings_of(&m), kind, level, level_from, source, width_observed: !inferred });
    }
    w.ledger.observe("water bodies drawn flat at a measured level", out.iter().filter(|x| x.level.is_some()).count());
    w.area.water = out;
    Ok(())
}

fn unmapped_line_pieces(line: &[P], mapped_water: &MultiPolygon) -> Vec<Vec<P>> {
    let mls = geo::MultiLineString::new(vec![geo::LineString::new(line.to_vec())]);
    geo::BooleanOps::clip(mapped_water, &mls, true)
        .0
        .into_iter()
        .map(|ls| ls.0)
        .filter(|pts| pts.len() >= 2 && gx::length(pts) > gx::gd().eps_len)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waterway_centerline_inside_water_polygon_produces_no_outside_pieces() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let canal = gx::mp(gx::rect_poly(0.0, -3.0, 50.0, 3.0));
        let inside = vec![P { x: 2.0, y: 0.0 }, P { x: 48.0, y: 0.0 }];
        assert!(unmapped_line_pieces(&inside, &canal).is_empty());
        let extends = vec![P { x: 25.0, y: 0.0 }, P { x: 80.0, y: 0.0 }];
        let pieces = unmapped_line_pieces(&extends, &canal);
        assert_eq!(pieces.len(), 1);
        assert!((gx::length(&pieces[0]) - 30.0).abs() < 1e-6);
    }

    #[test]
    fn sentinel_ndwi_water_is_retained_without_lidar_or_osm() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut w = World::new(
            observe::world::Place { lat: 65.84, lon: 13.19, half: 50.0, label: "no_0003".into() },
            map::claims::ByKind::default(),
            vec![],
            map::ledger::Ledger::default(),
        );
        let n = 100usize;
        let mut class = vec![1u8; n * n];
        let mut ndwi = vec![-0.2f32; n * n];
        for j in 0..n {
            for i in 0..45 {
                class[j * n + i] = 0;
                ndwi[j * n + i] = 0.35;
            }
        }
        w.cover = Some(observe::cover::Cover {
            cell: 1.0,
            nx: n,
            ny: n,
            x0: -50.0,
            y0: -50.0,
            names: vec!["water".into(), "vegetation".into()],
            class,
            under: vec![1u8; n * n],
            layers: std::iter::once(("ndwi".to_string(), ndwi)).collect(),
        });
        run(&mut w).unwrap();
        assert!(!w.area.water.is_empty());
        assert!(w.area.surfaces.iter().any(|s| s.kind == "water"));
    }

    #[test]
    fn low_ndwi_shadow_and_sloped_hillside_are_rejected() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut w = World::new(
            observe::world::Place { lat: 49.92, lon: 2.18, half: 50.0, label: "fr_0033".into() },
            map::claims::ByKind::default(),
            vec![],
            map::ledger::Ledger::default(),
        );
        let n = 100usize;
        let class = vec![0u8; n * n];
        let ndwi = vec![0.12f32; n * n];
        w.cover = Some(observe::cover::Cover {
            cell: 1.0,
            nx: n,
            ny: n,
            x0: -50.0,
            y0: -50.0,
            names: vec!["vegetation".into()],
            class,
            under: vec![0u8; n * n],
            layers: std::iter::once(("ndwi".to_string(), ndwi)).collect(),
        });
        run(&mut w).unwrap();
        assert!(w.area.water.is_empty());

        let mut sloped = World::new(
            observe::world::Place { lat: 49.92, lon: 2.18, half: 50.0, label: "slope".into() },
            map::claims::ByKind::default(),
            vec![],
            map::ledger::Ledger::default(),
        );
        let mut z = vec![None; n * n];
        for j in 0..n {
            for i in 0..n {
                z[j * n + i] = Some((j as f32) * 0.15);
            }
        }
        sloped.area.terrain = Some(map::area::ObservedTerrain {
            x0: -50.0,
            y0: -50.0,
            cell: 1.0,
            nx: n,
            ny: n,
            datum: 0.0,
            z,
            source: "test".into(),
        });
        sloped.cover = Some(observe::cover::Cover {
            cell: 1.0,
            nx: n,
            ny: n,
            x0: -50.0,
            y0: -50.0,
            names: vec!["vegetation".into()],
            class: vec![0u8; n * n],
            under: vec![0u8; n * n],
            layers: std::iter::once(("ndwi".to_string(), vec![0.35f32; n * n])).collect(),
        });
        run(&mut sloped).unwrap();
        assert!(sloped.area.water.is_empty());
    }

    #[test]
    fn forested_vector_water_without_water_evidence_is_rejected_while_real_pond_kept() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mk_claim = |fid: &str, poly: MultiPolygon| map::claims::Claim {
            source: "planimetric".into(),
            unit: String::new(),
            fid: fid.into(),
            kind: "water".into(),
            geom: map::claims::Geom::Area(poly),
            attrs: [("water".into(), serde_json::json!("lake"))].into_iter().collect(),
            priority: 1,
            attrs_only: false,
        };
        let forest_lake = gx::mp(gx::rect_poly(-40.0, -40.0, -10.0, -10.0));
        let real_pond = gx::mp(gx::rect_poly(10.0, 10.0, 40.0, 40.0));
        let facts = map::claims::ByKind::new(vec![mk_claim("f1", forest_lake), mk_claim("p1", real_pond)]);
        let mut w = World::new(
            observe::world::Place { lat: 40.0, lon: -74.0, half: 50.0, label: "us_ne_0042".into() },
            facts,
            vec![],
            map::ledger::Ledger::default(),
        );
        let n = 100usize;
        let mut class = vec![0u8; n * n];
        let mut ndvi = vec![0.65f32; n * n];
        let mut ndwi = vec![-0.3f32; n * n];
        for j in 0..n {
            let y = -50.0 + (j as f64 + 0.5);
            for i in 0..n {
                let x = -50.0 + (i as f64 + 0.5);
                if (10.0..=40.0).contains(&x) && (10.0..=40.0).contains(&y) {
                    class[j * n + i] = 1;
                    ndvi[j * n + i] = -0.1;
                    ndwi[j * n + i] = 0.25;
                }
            }
        }
        let mut layers = std::collections::BTreeMap::new();
        layers.insert("ndvi".into(), ndvi);
        layers.insert("ndwi".into(), ndwi);
        w.cover = Some(observe::cover::Cover {
            cell: 1.0,
            nx: n,
            ny: n,
            x0: -50.0,
            y0: -50.0,
            names: vec!["broadleaf".into(), "water".into()],
            class,
            under: vec![0u8; n * n],
            layers,
        });
        run(&mut w).unwrap();
        assert_eq!(w.area.water.len(), 1);
        let pt = w.area.water[0].rings[0][0];
        assert!(pt[0] > 0.0 && pt[1] > 0.0);

        let marsh_claim = mk_claim("m1", gx::mp(gx::rect_poly(-40.0, -40.0, 40.0, 40.0)));
        let mut w_marsh = World::new(
            observe::world::Place { lat: 39.95, lon: -74.27, half: 50.0, label: "us_ne_0027".into() },
            map::claims::ByKind::new(vec![marsh_claim]),
            vec![],
            map::ledger::Ledger::default(),
        );
        let mut m_cls = vec![0u8; n * n];
        let m_ndvi = vec![0.10f32; n * n];
        let m_ndwi = vec![-0.25f32; n * n];
        for j in 0..n {
            for i in 0..n {
                m_cls[j * n + i] = if (i + j) % 5 == 0 { 1 } else { 0 };
            }
        }
        let mut m_layers = std::collections::BTreeMap::new();
        m_layers.insert("ndvi".into(), m_ndvi);
        m_layers.insert("ndwi".into(), m_ndwi);
        w_marsh.cover = Some(observe::cover::Cover {
            cell: 1.0,
            nx: n,
            ny: n,
            x0: -50.0,
            y0: -50.0,
            names: vec!["vegetation".into(), "paved".into(), "water".into()],
            class: m_cls,
            under: vec![0u8; n * n],
            layers: m_layers,
        });
        run(&mut w_marsh).unwrap();
        assert!(w_marsh.area.water.is_empty());

        let slope_claim = mk_claim("s1", gx::mp(gx::rect_poly(-40.0, -40.0, 40.0, 40.0)));
        let mut w_slope = World::new(
            observe::world::Place { lat: 39.95, lon: -74.27, half: 50.0, label: "us_ne_0027_lidar".into() },
            map::claims::ByKind::new(vec![slope_claim]),
            vec![],
            map::ledger::Ledger::default(),
        );
        let (mx, my) = map::proj::merc(39.95, -74.27);
        let mut dtm = vec![0.0f32; n * n];
        let dens = vec![4.0f32; n * n];
        for j in 0..n {
            for i in 0..n {
                dtm[j * n + i] = j as f32 * 0.08;
            }
        }
        w_slope.rasters.push(Raster {
            source: "lidar".into(),
            bands: vec!["dtm".into(), "density".into()],
            w: n,
            h: n,
            data: vec![map::raster::Band::F32(dtm), map::raster::Band::F32(dens)],
            merc: [mx - 50.0, my - 50.0, mx + 50.0, my + 50.0],
            proj: map::proj::Proj::new(39.95, -74.27),
            shift: P { x: 0.0, y: 0.0 },
        });
        run(&mut w_slope).unwrap();
        assert!(w_slope.area.water.is_empty());
    }
}
