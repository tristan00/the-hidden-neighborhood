pub mod aspect;
pub mod faces;
pub mod objects;
pub mod planes;
pub mod sample;
pub mod shape;

use map::claims::matches;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use sample::Lidar;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Parapet {
    pub ring: f64,
    pub q: f64,
    pub min_samples: usize,
    pub range: [f64; 2],
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub lidar: sample::Bands,
    pub sample: sample::SampleDef,
    pub planes: planes::PlaneDef,
    pub shape: shape::ShapeDef,
    pub faces: faces::FaceDef,
    pub aspect: aspect::AspectDef,
    pub objects: objects::ObjectDef,
    pub parapet: Parapet,
    pub generic: String,
    pub summary: [String; 4],
}

fn extent(poly: &geo::MultiPolygon, bearing: f64) -> f64 {
    let a = bearing.to_radians();
    let u = P { x: a.sin(), y: a.cos() };
    let v: Vec<f64> = poly.0.iter().flat_map(|p| p.exterior().0.iter()).map(|c| gx::dot(*c, u)).collect();
    v.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - v.iter().cloned().fold(f64::INFINITY, f64::min)
}

pub struct Measured {
    pub shape: String,
    pub complex: bool,
    pub rise: f64,
    pub dir: f64,
    pub pitch: Option<f64>,
    pub top: Option<f64>,
}

pub struct Read {
    pub m: Measured,
    pub by_planes: bool,
    pub fit: planes::Fit,
    pub faces: Vec<map::schema::RoofFace>,
    pub parapet: Option<f64>,
    pub objects: Vec<map::layers::Element>,
}

pub fn slope_rise(s: &str, dir: f64, pitch: f64, poly: &geo::MultiPolygon, pts: &[[f64; 3]], d: &Def, width_step: f64, width_cells: usize) -> f64 {
    if s == "flat" {
        return 0.0;
    }
    let tan = pitch.to_radians().tan();
    let raw = match s {
        "skillion" => tan * extent(poly, dir),
        _ => {
            let half = extent(poly, dir + std::f64::consts::FRAC_PI_2.to_degrees()) / 2.0;
            tan * crate::roof::wing_half_width(poly, half, width_step, width_cells)
        }
    };
    let mut zs: Vec<f64> = pts.iter().map(|p| p[2]).collect();
    if zs.is_empty() {
        return raw;
    }
    let (qe, qr) = (map::quantile(&mut zs, d.shape.eave_q).unwrap_or(f64::NAN), map::quantile(&mut zs, d.shape.ridge_q).unwrap_or(f64::NAN));
    let span = (qr - qe + d.sample.inset * tan).max(0.0);
    let cap = if qr > d.aspect.eave_floor { span.min(qr - d.aspect.eave_floor) } else { span };
    raw.min(cap).max(0.0)
}

pub fn read(l: &Lidar, poly: &geo::MultiPolygon, roof: &sample::Roof, d: &Def, rd: &crate::roof::Def) -> std::result::Result<Read, &'static str> {
    if roof.cover < d.sample.min_cover {
        return Err("crowns or open ground cover too much of the footprint");
    }
    let f = planes::fit(&roof.pts, &d.planes);
    let corners: Vec<P> = poly.0.iter().flat_map(|p| p.exterior().0.iter().copied()).collect();
    let summary = |sides: usize| d.summary[sides.min(d.summary.len() - 1)].clone();
    if f.fitted >= d.planes.fitted_share {
        if let Some(t) = shape::tell(&f.planes, &roof.pts, &corners, d.sample.inset, d.planes.tol, d.aspect.eave_floor, &d.shape) {
            let flat = t.shape == "flat";
            let mut faces = faces::faces(&roof.pts, &f, poly, d.sample.step, d.sample.inset, d.planes.tol, &d.faces);
            let fp_area = geo::Area::unsigned_area(poly);
            if !faces.is_empty() && fp_area > 1.0 {
                let face_mps: Vec<geo::MultiPolygon> = faces
                    .iter()
                    .map(|rf| gx::mp(gx::poly(rf.ring.iter().map(|v| P { x: v[0], y: v[1] }).collect())))
                    .collect();
                let cov = geo::Area::unsigned_area(&geo::BooleanOps::intersection(&gx::union_all(&face_mps), poly));
                if cov / fp_area < 0.92 {
                    faces.clear();
                }
            }
            let major: Vec<&planes::Pl> = f.planes.iter().filter(|p| p.share >= d.shape.major_share && (flat || p.slope >= d.shape.level_deg)).collect();
            let objects = objects::objects(&roof.pts, &major, flat, poly, d.sample.step, &d.objects);
            let parapet = if flat {
                let ring = gx::minus(poly, &geo::Buffer::buffer(poly, -d.parapet.ring));
                let mut edge: Vec<f64> = sample::grid(&ring, d.sample.step).into_iter().filter_map(|p| l.surface(p)).map(|z| z - roof.ground).collect();
                (edge.len() >= d.parapet.min_samples).then(|| map::quantile(&mut edge, d.parapet.q).unwrap_or(f64::NAN) - t.eave).filter(|r| *r >= d.parapet.range[0] && *r <= d.parapet.range[1])
            } else {
                None
            };
            let complex = t.shape == "complex";
            let m = Measured { shape: if complex { summary(t.sides) } else { t.shape.clone() }, complex, rise: t.ridge - t.eave, dir: t.dir, pitch: t.pitch, top: Some(t.ridge) };
            return Ok(Read { m, by_planes: true, fit: f, faces, parapet, objects });
        }
    }
    let (s, dir, pitch) = aspect::tell(l, &roof.pts, &d.aspect)?;
    let complex = s == "complex";
    let shape = if complex { summary(d.summary.len() - 1) } else { s.clone() };
    let even = (s != "flat").then(|| aspect::band(&roof.pts, &d.aspect)).flatten();
    if let Some((eave, ridge)) = even {
        return Ok(Read { m: Measured { shape, complex, rise: ridge - eave, dir, pitch: Some(pitch), top: Some(ridge) }, by_planes: false, fit: f, faces: vec![], parapet: None, objects: vec![] });
    }
    let rise = slope_rise(&s, dir, pitch, poly, &roof.pts, d, rd.width_step, rd.width_cells);
    Ok(Read { m: Measured { shape, complex, rise, dir, pitch: (s != "flat").then_some(pitch), top: None }, by_planes: false, fit: f, faces: vec![], parapet: None, objects: vec![] })
}

fn citygml_faces(w: &mut World, d: &Def, rd: &crate::roof::Def) -> Vec<bool> {
    use geo::{Area, BooleanOps, BoundingRect, Intersects};
    let mut locked = vec![false; w.bld.len()];
    let claims = w.facts.get("roof_face");
    if claims.is_empty() {
        return locked;
    }
    let dec = map::units::decimal_scale(gx::gd().decimals);
    let mut id_map: std::collections::BTreeMap<String, usize> = Default::default();
    let mut bld_bbs: Vec<Option<geo::Rect>> = Vec::with_capacity(w.bld.len());
    for (bi, b) in w.bld.iter().enumerate() {
        for key in ["object_id", "id"] {
            if let Some(id) = b.claim.s(key) {
                id_map.insert(id.to_string(), bi);
            }
        }
        bld_bbs.push(b.poly.bounding_rect());
    }
    struct FaceInfo {
        face: map::schema::RoofFace,
        area: f64,
        slope: f64,
        aspect: Option<f64>,
        z_min: f64,
        z_max: f64,
    }
    let mut by_bld: Vec<Vec<FaceInfo>> = (0..w.bld.len()).map(|_| Vec::new()).collect();
    for rf in claims {
        let Some(area_poly) = rf.area() else { continue };
        let rf_area = area_poly.unsigned_area();
        if rf_area <= 0.1 {
            continue;
        }
        let Some(rbb) = area_poly.bounding_rect() else { continue };
        let bi_id = rf.s("building").and_then(|id| id_map.get(id).copied()).filter(|&bi| bld_bbs[bi].is_some_and(|bb| bb.intersects(&rbb)));
        let bi = bi_id.or_else(|| {
            bld_bbs
                .iter()
                .enumerate()
                .filter_map(|(i, bb)| {
                    if !bb.is_some_and(|x| x.intersects(&rbb)) {
                        return None;
                    }
                    let ov = area_poly.intersection(&w.bld[i].poly).unsigned_area();
                    (ov >= 0.35 * rf_area).then_some((i, ov))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        });
        let Some(bi) = bi else { continue };
        let b = &w.bld[bi];
        let slope = rf.f("slope_deg").unwrap_or(0.0).clamp(0.0, 85.0);
        let aspect = rf.f("aspect_deg");
        let eave_fallback = b.b.eave.map(|e| (e - b.b.base.unwrap_or(0.0)).max(0.0)).unwrap_or(0.0);
        let z_min = rf.f("z_min").unwrap_or(eave_fallback);
        let z_max = rf.f("z_max").unwrap_or(z_min).max(z_min);
        let clipped = if b.poly.intersection(area_poly).unsigned_area() >= 0.90 * rf_area {
            area_poly.clone()
        } else {
            gx::inter(area_poly, &geo::Buffer::buffer(&b.poly, 0.8))
        };
        for pg in &clipped.0 {
            let pa = pg.unsigned_area();
            if pa < d.faces.min_area.min(0.4) {
                continue;
            }
            let ext = &pg.exterior().0;
            if ext.len() < 4 {
                continue;
            }
            let mut ring: Vec<[f64; 3]> = Vec::with_capacity(ext.len());
            if slope <= 0.5 || aspect.is_none() || (z_max - z_min) <= 0.02 {
                let z = ((0.5 * (z_min + z_max)) * dec).round() / dec;
                for c in ext {
                    let q = gx::round_pt(*c);
                    ring.push([q[0], q[1], z]);
                }
            } else {
                let a = aspect.unwrap().to_radians();
                let u = P { x: a.sin(), y: a.cos() };
                let tan_s = slope.to_radians().tan();
                let (mut p_min, mut p_max) = (f64::INFINITY, f64::NEG_INFINITY);
                for c in ext {
                    let proj = gx::dot(*c, u);
                    p_min = p_min.min(proj);
                    p_max = p_max.max(proj);
                }
                let p_mid = 0.5 * (p_min + p_max);
                let z_mid = 0.5 * (z_min + z_max);
                for c in ext {
                    let q = gx::round_pt(*c);
                    let z = (z_mid - tan_s * (gx::dot(*c, u) - p_mid)).clamp(z_min, z_max);
                    ring.push([q[0], q[1], (z * dec).round() / dec]);
                }
            }
            by_bld[bi].push(FaceInfo {
                face: map::schema::RoofFace { ring, source: rf.source.clone(), inferred: false },
                area: pa,
                slope,
                aspect,
                z_min,
                z_max,
            });
        }
    }
    let mut face_count = 0usize;
    let mut bld_count = 0usize;
    for (bi, infos) in by_bld.into_iter().enumerate() {
        if infos.is_empty() {
            continue;
        }
        let fp_area = w.bld[bi].poly.unsigned_area();
        let face_mps: Vec<geo::MultiPolygon> = infos
            .iter()
            .map(|i| gx::mp(gx::poly(i.face.ring.iter().map(|v| P { x: v[0], y: v[1] }).collect())))
            .collect();
        let union_area = gx::union_all(&face_mps).intersection(&w.bld[bi].poly).unsigned_area();
        let cover: f64 = infos.iter().map(|i| i.area).sum();
        if fp_area > 1.0 && (union_area < 0.92 * fp_area || cover < 0.92 * fp_area) {
            continue;
        }
        let sloped: Vec<&FaceInfo> = infos.iter().filter(|i| i.slope > d.shape.level_deg && i.aspect.is_some()).collect();
        let (z_lo, z_hi) = if sloped.is_empty() {
            let z = infos.iter().map(|i| i.z_max).fold(0.0f64, f64::max);
            (z, z)
        } else {
            (
                sloped.iter().map(|i| i.z_min).fold(f64::INFINITY, f64::min),
                sloped.iter().map(|i| i.z_max).fold(f64::NEG_INFINITY, f64::max),
            )
        };
        let mut groups: Vec<(f64, f64)> = vec![];
        for i in &sloped {
            let az = i.aspect.unwrap();
            if let Some(g) = groups.iter_mut().find(|(a, _)| planes::ang(*a, az) <= d.shape.az_tol) {
                g.1 += i.area;
            } else {
                groups.push((az, i.area));
            }
        }
        groups.sort_by(|a, b| b.1.total_cmp(&a.1));
        let opp = |a: f64, b: f64| planes::ang(a, b) >= 180.0 - d.shape.az_tol;
        let derived_shape = if sloped.is_empty() || cover <= 0.0 {
            "flat"
        } else {
            let sloped_area: f64 = sloped.iter().map(|i| i.area).sum();
            if sloped_area / cover < 0.25 {
                "flat"
            } else if groups.len() == 1 {
                "skillion"
            } else if groups.len() == 2 && opp(groups[0].0, groups[1].0) {
                "gabled"
            } else {
                "hipped"
            }
        };
        let b = &mut w.bld[bi];
        face_count += infos.len();
        bld_count += 1;
        b.b.roof_faces = infos.into_iter().map(|i| i.face).collect();
        locked[bi] = true;
        let stated = b.claim.s("roof_shape").map(crate::roof::normalize_shape);
        if stated.as_ref().is_none_or(|s| matches(Some(s), &rd.generic)) {
            b.claim.attrs.insert("roof_shape".into(), json!(derived_shape));
        }
        if derived_shape != "flat" {
            let rise = (z_hi - z_lo).max(0.0);
            if rise > 0.0 && b.claim.f("roof_height").is_none() {
                b.claim.attrs.insert("roof_height".into(), json!((rise * dec).round() / dec));
            }
            if let Some((az, _)) = groups.first() {
                let dir_deg = if derived_shape == "skillion" { *az } else { (*az + 90.0).rem_euclid(360.0) };
                if b.claim.attrs.get("roof_direction").is_none() {
                    b.claim.attrs.insert("roof_direction".into(), json!((dir_deg * dec).round() / dec));
                }
            }
        }
        if z_hi > 0.0 && b.claim.f("height").is_none() {
            b.claim.attrs.insert("height".into(), json!((z_hi * dec).round() / dec));
            let base = b.b.base.unwrap_or(0.0);
            b.b.eave = Some(base + z_hi);
            b.b.ridge = b.b.eave;
            b.b.attr_sources.insert("eave".into(), "citygml".into());
            b.b.attr_sources.insert("ridge".into(), "citygml".into());
        }
    }
    if face_count > 0 {
        w.ledger.observe("roof faces wired from CityGML", face_count);
        w.ledger.observe("buildings with CityGML roof faces", bld_count);
    }
    locked
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_lidar")?;
    let rd: crate::roof::Def = w.def("roof")?;
    let locked = citygml_faces(w, &d, &rd);
    let l = match Lidar::of(w, &d.lidar) {
        Ok(l) => l,
        Err(why) => {
            w.ledger.gap("roofs measured in the lidar", why);
            return Ok(());
        }
    };
    let datum = w.area.terrain.as_ref().map(|t| t.datum);
    let dec = map::units::decimal_scale(gx::gd().decimals);
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    let mut count = |k: String| *counts.entry(k).or_default() += 1;
    let (mut medians, mut rmss, mut closes, mut fitted) = (vec![], vec![], vec![], vec![]);
    let (mut ground_seen, mut ground_under) = (0, 0);
    let mut conflicts = vec![];
    use rayon::prelude::*;
    let per_bld: Vec<(Option<(f64, bool)>, Option<Result<Read, &'static str>>)> = w
        .bld
        .par_iter()
        .map(|b| {
            let gr = l.ground_of(&b.poly, &d.sample);
            let res = gr.and_then(|(g, obs)| l.roof(&b.poly, &d.sample, g, obs)).map(|roof| read(&l, &b.poly, &roof, &d, &rd));
            (gr, res)
        })
        .collect();
    for (bi, (b, (gr, res))) in w.bld.iter_mut().zip(per_bld).enumerate() {
        if let (Some((g, seen)), Some(datum)) = (gr, datum) {
            if seen {
                b.b.ground = Some(((g - datum) * dec).round() / dec);
                b.b.attr_sources.insert("ground".into(), "lidar".into());
                ground_seen += 1;
            } else {
                ground_under += 1;
            }
        }
        let Some(res) = res else { continue };
        let r = match res {
            Ok(r) => r,
            Err(why) => {
                count(format!("not told ({why})"));
                continue;
            }
        };
        medians.push(r.fit.median);
        rmss.push(r.fit.rms);
        closes.push(r.fit.close);
        fitted.push(r.fit.fitted);
        let m = &r.m;
        count(format!("{} by {}", if m.complex { "complex" } else { m.shape.as_str() }, if r.by_planes { "planes" } else { "slopes" }));
        if !locked[bi] {
            b.b.roof_faces = r.faces;
        }
        b.b.parapet = r.parapet.map(|p| (p * dec).round() / dec);
        b.b.elements.extend(r.objects);
        if locked[bi] {
            continue;
        }
        let stated = b.claim.s("roof_shape").map(|s| s.to_lowercase());
        let refines = stated.as_ref().is_some_and(|s| matches(Some(s), &d.generic)) && m.shape != "flat";
        if let Some(s) = stated.as_ref().filter(|_| !refines) {
            if *s != m.shape && !(m.complex && r.by_planes) {
                conflicts.push(format!("building {}: roof {s} stated, {} measured (stated kept)", b.claim.key(), m.shape));
            }
            continue;
        }
        if m.complex {
            b.b.attrs.insert("roof_measured".into(), "complex".into());
        }
        let c = &mut b.claim.attrs;
        c.insert("roof_shape".into(), json!(m.shape));
        if m.shape == "flat" || m.rise > 0.0 {
            c.insert("roof_height".into(), json!(m.rise));
        }
        c.insert("roof_direction".into(), json!(m.dir));
        if let Some(p) = m.pitch {
            c.insert("roof_angle".into(), json!(p));
        }
        if let Some(top) = m.top {
            c.insert("height".into(), json!(top));
            let base = b.b.base.unwrap_or(0.0);
            b.b.eave = Some(base + top);
            b.b.ridge = b.b.eave;
            b.b.attr_sources.insert("eave".into(), "lidar".into());
            b.b.attr_sources.insert("ridge".into(), "lidar".into());
        }
    }
    for (k, v) in counts {
        w.ledger.observe(&format!("roofs measured in the lidar: {k}"), v);
    }
    let n = medians.len();
    let med = |v: &mut Vec<f64>| json!((map::quantile(v, 0.5).unwrap_or(f64::NAN) * dec).round() / dec);
    w.ledger.param("roof_lidar.fit.median_residual_m", med(&mut medians), true, n);
    w.ledger.param("roof_lidar.fit.rms_m", med(&mut rmss), true, n);
    w.ledger.param("roof_lidar.fit.share_within", med(&mut closes), true, n);
    w.ledger.param("roof_lidar.fit.plane_cover", med(&mut fitted), true, n);
    w.ledger.observe("building ground seen around the walls in the lidar", ground_seen);
    w.ledger.infer("building ground from the terrain model under the footprint (no ground seen around it)", ground_under);
    w.ledger.observe("roof faces measured in the lidar", w.bld.iter().map(|b| b.b.roof_faces.len()).sum());
    w.ledger.observe("flat-roof parapets measured in the lidar", w.bld.iter().filter(|b| b.b.parapet.is_some()).count());
    for k in ["rooftop_unit", "dormer", "chimney"] {
        w.ledger.observe(&format!("roof objects measured in the lidar: {k}"), w.bld.iter().flat_map(|b| &b.b.elements).filter(|e| e.kind == k && e.source == "lidar").count());
    }
    w.ledger.observe("stated roof shapes the lidar disagrees with (stated kept)", conflicts.len());
    w.ledger.conflicts.extend(conflicts);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use geo::{LineString, MultiPolygon, Polygon};

    #[test]
    fn slope_rise_is_bounded_by_observed_span_and_eave_floor() {
        let d = Def {
            lidar: sample::Bands { raster: "lidar".into(), dsm: "dsm".into(), dtm: "dtm".into(), ground: "ground".into(), veg: "multi".into(), veg_min: 0.3 },
            sample: sample::SampleDef { inset: 0.75, step: 0.5, min_samples: 30, ground_ring: [1.0, 3.0], ground_min: 4, min_height: 2.0, min_cover: 0.6 },
            planes: planes::PlaneDef { tol: 0.15, tries: 250, min_points: 16, min_share: 0.03, max_planes: 6, fitted_share: 0.7, within: 0.3, range_q: [0.05, 0.95] },
            shape: shape::ShapeDef { level_deg: 6.5, major_share: 0.08, az_tol: 35.0, flat_share: 0.72, complex_level: 0.35, break_deg: 45.0, break_diff: 15.0, half_hip: 0.3, fit_q: 0.9, fit_m: 0.35, eave_q: 0.05, ridge_q: 0.95 },
            faces: faces::FaceDef { simplify: 0.5, min_area: 1.0, max_slope: 67.0 },
            aspect: aspect::AspectDef { slope_reach: 0.5, pitch: [10.0, 60.0], decide_share: 0.6, sectors: 8, sector_share: 0.12, half_hip: 0.3, low_q: 0.05, band_q: [0.1, 0.5, 0.9], even_tol: 0.1, eave_floor: 2.0 },
            objects: objects::ObjectDef { above: [0.55, 2.6], area: [1.5, 25.0], edge: 1.5, dormer_area: 2.5, chimney_max: [1.1, 0.9, 1.4], chimney_max_span: 2.2, dormer_max: [3.2, 3.2, 2.4], dormer_max_area: 9.0, dormer_min_height: 0.85, height_q: 0.9 },
            parapet: Parapet { ring: 0.8, q: 0.9, min_samples: 8, range: [0.25, 1.5] },
            generic: "sloped".into(),
            summary: ["flat".into(), "skillion".into(), "gabled".into(), "hipped".into()],
        };
        let poly = MultiPolygon(vec![Polygon::new(LineString::from(vec![(0.0, 0.0), (24.0, 0.0), (24.0, 24.0), (0.0, 24.0), (0.0, 0.0)]), vec![])]);
        let pts: Vec<[f64; 3]> = (0..100).map(|i| [12.0, 12.0, 9.0 + 3.0 * (i as f64 / 99.0)]).collect();
        let rise = slope_rise("hipped", 0.0, 50.0, &poly, &pts, &d, 0.5, 4000);
        assert!(rise > 2.5 && rise <= 4.0, "expected bounded rise near 3-4 m, got {rise:.2}");
        assert!(12.0 - rise >= d.aspect.eave_floor);
    }
}
