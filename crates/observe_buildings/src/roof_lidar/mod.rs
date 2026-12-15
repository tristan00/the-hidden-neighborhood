//! Roofs measured in the lidar. For every footprint: the ground it stands on (seen around its walls,
//! `Building.ground`); its roof samples (crown cells left out) as heights over that ground; planes
//! fitted to them (deterministic RANSAC). Where the planes explain enough of the roof, the shape,
//! ridge bearing, pitch, eave and ridge come from them (`shape`), the roof's faces go into the map as
//! 3D polygons (`faces`), a flat roof's parapet is the rise of its edge over its surface, and what
//! stands above the faces is a rooftop object, dormer or chimney (`objects`). Where they explain too
//! little, the slopes alone tell the shape (`aspect`), and the ledger counts each way. A shape a
//! source states is kept (a disagreement is logged), except a generic one ("sloped": a register that
//! only says the roof is not flat), which the measured shape refines. Measured values go on the
//! footprint's claim, which the roof concept reads as it reads stated ones. The fit's integrity
//! against the samples that built it is written to the ledger (never an accuracy: it is a
//! self-comparison).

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
use sample::{quantile, Lidar};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Parapet {
    /// the edge: samples within this (m) of the walls
    pub ring: f64,
    /// the parapet's top is this quantile of the edge samples
    pub q: f64,
    pub min_samples: usize,
    /// a rise in this range (m) is a parapet (below: noise and coping; above: another storey)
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
    /// stated roof shapes that only say the roof is not flat: the measured shape refines them
    pub generic: String,
    /// a complex roof is summarised, for what draws one form per roof, by the number of ways its
    /// slopes fall: [none, one, two, three or more]
    pub summary: [String; 4],
}

/// the extent of an outline across a bearing (degrees): its width measured along that bearing
fn extent(poly: &geo::MultiPolygon, bearing: f64) -> f64 {
    let a = bearing.to_radians();
    let u = P { x: a.sin(), y: a.cos() };
    let v: Vec<f64> = poly.0.iter().flat_map(|p| p.exterior().0.iter()).map(|c| gx::dot(*c, u)).collect();
    v.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - v.iter().cloned().fold(f64::INFINITY, f64::min)
}

/// a measured roof: shape (a complex one by its summary), rise, bearing, pitch
pub struct Measured {
    pub shape: String,
    pub complex: bool,
    pub rise: f64,
    pub dir: f64,
    pub pitch: Option<f64>,
    /// the top over the ground, when the planes or an even height band give it
    pub top: Option<f64>,
}

/// a roof measured in its samples: by its planes when they explain enough of it (with its faces,
/// parapet and rooftop objects), else by its slopes
pub struct Read {
    pub m: Measured,
    pub by_planes: bool,
    pub fit: planes::Fit,
    pub faces: Vec<map::schema::RoofFace>,
    pub parapet: Option<f64>,
    pub objects: Vec<map::layers::Element>,
}

/// the rise of a sloped roof in the slope-only fallback: wing half-width (whole extent for a
/// skillion) at the measured pitch, bounded by the actual lidar height span and the eave floor
pub fn slope_rise(s: &str, dir: f64, pitch: f64, poly: &geo::MultiPolygon, pts: &[[f64; 3]], d: &Def, width_step: f64, width_cells: usize) -> f64 {
    if s == "flat" {
        return 0.0;
    }
    let tan = pitch.to_radians().tan();
    let raw = match s {
        // a skillion rises across its whole width along the way it falls
        "skillion" => tan * extent(poly, dir),
        // the others rise from each side to the ridge: half the wing width across it
        _ => {
            let half = extent(poly, dir + std::f64::consts::FRAC_PI_2.to_degrees()) / 2.0;
            tan * crate::roof::wing_half_width(poly, half, width_step, width_cells)
        }
    };
    let mut zs: Vec<f64> = pts.iter().map(|p| p[2]).collect();
    if zs.is_empty() {
        return raw;
    }
    let (qe, qr) = (quantile(&mut zs, d.shape.eave_q), quantile(&mut zs, d.shape.ridge_q));
    let span = (qr - qe + d.sample.inset * tan).max(0.0);
    let cap = if qr > d.aspect.eave_floor { span.min(qr - d.aspect.eave_floor) } else { span };
    raw.min(cap).max(0.0)
}

/// a roof read from its samples; Err says why it could not be
pub fn read(l: &Lidar, poly: &geo::MultiPolygon, roof: &sample::Roof, d: &Def, rd: &crate::roof::Def) -> std::result::Result<Read, &'static str> {
    if roof.cover < d.sample.min_cover {
        return Err("crowns or open ground cover too much of the footprint");
    }
    let f = planes::fit(&roof.pts, &d.planes);
    let corners: Vec<P> = poly.0.iter().flat_map(|p| p.exterior().0.iter().copied()).collect();
    let summary = |sides: usize| d.summary[sides.min(d.summary.len() - 1)].clone();
    if f.fitted >= d.planes.fitted_share {
        if let Some(t) = shape::tell(&f.planes, &roof.pts, &corners, d.sample.inset, d.planes.tol, &d.shape) {
            let flat = t.shape == "flat";
            let faces = faces::faces(&roof.pts, &f, poly, d.sample.step, d.sample.inset, d.planes.tol, &d.faces);
            let major: Vec<&planes::Pl> = f.planes.iter().filter(|p| p.share >= d.shape.major_share && (flat || p.slope >= d.shape.level_deg)).collect();
            let objects = objects::objects(&roof.pts, &major, flat, poly, d.sample.step, &d.objects);
            let parapet = if flat {
                let ring = gx::minus(poly, &geo::Buffer::buffer(poly, -d.parapet.ring));
                let mut edge: Vec<f64> = sample::grid(&ring, d.sample.step).into_iter().filter_map(|p| l.surface(p)).map(|z| z - roof.ground).collect();
                (edge.len() >= d.parapet.min_samples).then(|| quantile(&mut edge, d.parapet.q) - t.eave).filter(|r| *r >= d.parapet.range[0] && *r <= d.parapet.range[1])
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
    // a pitched roof whose heights spread evenly gives its eave and ridge from the band (BLD140)
    let even = (s != "flat").then(|| aspect::band(&roof.pts, &d.aspect)).flatten();
    if let Some((eave, ridge)) = even {
        return Ok(Read { m: Measured { shape, complex, rise: ridge - eave, dir, pitch: Some(pitch), top: Some(ridge) }, by_planes: false, fit: f, faces: vec![], parapet: None, objects: vec![] });
    }
    let rise = slope_rise(&s, dir, pitch, poly, &roof.pts, d, rd.width_step, rd.width_cells);
    Ok(Read { m: Measured { shape, complex, rise, dir, pitch: (s != "flat").then_some(pitch), top: None }, by_planes: false, fit: f, faces: vec![], parapet: None, objects: vec![] })
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_lidar")?;
    let rd: crate::roof::Def = w.def("roof")?;
    let l = match Lidar::of(w, &d.lidar) {
        Ok(l) => l,
        Err(why) => {
            w.ledger.gap("roofs measured in the lidar", why);
            return Ok(());
        }
    };
    let datum = w.map.terrain.as_ref().map(|t| t.datum);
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
    for (b, (gr, res)) in w.bld.iter_mut().zip(per_bld) {
        if let (Some((g, seen)), Some(datum)) = (gr, datum) {
            b.b.ground = Some(((g - datum) * dec).round() / dec);
            if seen {
                ground_seen += 1;
            } else {
                ground_under += 1;
                b.b.inferred.push("ground".into());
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
        b.b.roof_faces = r.faces;
        b.b.parapet = r.parapet.map(|p| (p * dec).round() / dec);
        b.b.elements.extend(r.objects);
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
            // the planes' top replaces the height quantile (which chimneys and parapets lift)
            c.insert("height".into(), json!(top));
            b.b.eave = b.b.base + top;
            b.b.ridge = b.b.eave;
            b.b.inferred.retain(|x| x != "height");
        }
    }
    for (k, v) in counts {
        w.ledger.observe(&format!("roofs measured in the lidar: {k}"), v);
    }
    let n = medians.len();
    let med = |v: &mut Vec<f64>| json!((quantile(v, 0.5) * dec).round() / dec);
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
            objects: objects::ObjectDef { above: [0.55, 2.6], area: [1.5, 25.0], edge: 1.5, dormer_area: 2.5, chimney_max: [1.1, 0.9, 1.4], chimney_max_span: 2.2, height_q: 0.9 },
            parapet: Parapet { ring: 0.8, q: 0.9, min_samples: 8, range: [0.25, 1.5] },
            generic: "sloped".into(),
            summary: ["flat".into(), "skillion".into(), "gabled".into(), "hipped".into()],
        };
        // 24 m wide civic footprint, lidar roof samples spanning 9.0..12.0 m, steep 50 deg pitch
        let poly = MultiPolygon(vec![Polygon::new(LineString::from(vec![(0.0, 0.0), (24.0, 0.0), (24.0, 24.0), (0.0, 24.0), (0.0, 0.0)]), vec![])]);
        let pts: Vec<[f64; 3]> = (0..100).map(|i| [12.0, 12.0, 9.0 + 3.0 * (i as f64 / 99.0)]).collect();
        let rise = slope_rise("hipped", 0.0, 50.0, &poly, &pts, &d, 0.5, 4000);
        // unconstrained tan(50) * 12 = 14.3 m would crush eave to 0 m; bounded rise stays near the 3 m span
        assert!(rise > 2.5 && rise <= 4.0, "expected bounded rise near 3-4 m, got {rise:.2}");
        assert!(12.0 - rise >= d.aspect.eave_floor);
    }
}
