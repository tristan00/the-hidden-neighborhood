use anyhow::{bail, Context, Result};
use observe::world::World;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Write;
use std::process::Command;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    raster: String,
    weights: String,
    script: String,
    python: String,
    min_shape_conf: f64,
    min_mat_conf: f64,
    min_solar_conf: f64,
    #[serde(default)]
    min_edge_px: f64,
}

#[derive(Deserialize)]
struct Pred {
    i: usize,
    shape: String,
    shape_p: f64,
    material: String,
    mat_p: f64,
    solar_p: f64,
}

fn apply_predictions(w: &mut World, preds: &[Pred], min_shape_conf: f64, min_mat_conf: f64, min_solar_conf: f64) -> (usize, usize, usize, usize, usize, usize, usize, usize, Option<String>) {
    w.solar_candidates.clear();
    let mut told: BTreeMap<String, usize> = BTreeMap::new();
    for b in &w.bld {
        if let Some(s) = b.claim.s("roof_shape") {
            *told.entry(s.to_lowercase()).or_default() += 1;
        }
    }
    let majority = told.iter().max_by_key(|(_, c)| **c).map(|(s, _)| s.clone());
    let (mut shape_set, mut compared, mut model_agree, mut majority_agree) = (0usize, 0usize, 0usize, 0usize);
    let (mut mat_set, mut mat_compared, mut mat_agree, mut solar_candidates) = (0usize, 0usize, 0usize, 0usize);
    for p in preds {
        let Some(b) = w.bld.get_mut(p.i) else { continue };
        if b.b.open {
            continue;
        }
        if p.solar_p >= min_solar_conf {
            solar_candidates += 1;
            w.solar_candidates.push(observe::world::SolarCandidate { bld: p.i, prob: p.solar_p });
        }
        if p.shape_p >= min_shape_conf {
            let stated = b.claim.s("roof_shape").map(str::to_lowercase);
            match stated {
                Some(t) => {
                    compared += 1;
                    model_agree += (p.shape == t) as usize;
                    majority_agree += (majority.as_deref() == Some(t.as_str())) as usize;
                }
                None if b.b.roof.is_none() && b.b.roof_faces.is_empty() && !b.b.attr_sources.contains_key("roof") => {
                    b.b.roof = Some(p.shape.clone());
                    b.b.attr_sources.insert("roof".into(), "roof_imagery".into());
                    shape_set += 1;
                }
                None => {}
            }
        }
        if p.mat_p >= min_mat_conf {
            let stated_mat = b.b.roof_material.as_deref().map(str::to_lowercase).or_else(|| b.claim.s("roof_material").map(str::to_lowercase));
            match stated_mat {
                Some(t) => {
                    mat_compared += 1;
                    mat_agree += (p.material == t) as usize;
                }
                None if !b.b.attr_sources.contains_key("roof_material") => {
                    let is_flat = b.b.roof.as_deref().map(|s| s.eq_ignore_ascii_case("flat")).unwrap_or(false)
                        || b.claim.s("roof_shape").map(|s| s.eq_ignore_ascii_case("flat")).unwrap_or(false);
                    if !(is_flat && (p.material == "tile" || p.material == "slate")) {
                        b.b.roof_material = Some(p.material.clone());
                        b.b.attr_sources.insert("roof_material".into(), "roof_imagery".into());
                        mat_set += 1;
                    }
                }
                None => {}
            }
        }
    }
    (shape_set, compared, model_agree, majority_agree, mat_set, mat_compared, mat_agree, solar_candidates, majority)
}

fn run_infer(d: &Def, w: &World, img: &map::raster::Raster) -> Result<(Vec<Pred>, Option<serde_json::Value>)> {
    let t0 = std::time::Instant::now();
    let (Some(ri), Some(gi), Some(bi)) = (img.band("red"), img.band("green"), img.band("blue")) else {
        bail!("{} has no red/green/blue bands", d.raster);
    };
    let root = map::defs::root();
    let weights = root.join(&d.weights);
    if !weights.is_file() {
        bail!("weights missing at {}", weights.display());
    }
    let script = root.join(&d.script);
    if !script.is_file() {
        bail!("script missing at {}", script.display());
    }
    let n_px = img.w * img.h;
    let mut rgb = vec![0u8; n_px * 3];
    for i in 0..n_px {
        let j = i * 3;
        rgb[j] = img.data[ri].get(i).clamp(0.0, 255.0) as u8;
        rgb[j + 1] = img.data[gi].get(i).clamp(0.0, 255.0) as u8;
        rgb[j + 2] = img.data[bi].get(i).clamp(0.0, 255.0) as u8;
    }
    let pm = img.pixel_m();
    let min_edge_m = (if d.min_edge_px > 0.0 && pm > 0.0 { d.min_edge_px * pm } else { 0.0 }).max(2.5);
    let mut blds = Vec::with_capacity(w.bld.len());
    for (bi, b) in w.bld.iter().enumerate() {
        if b.b.open {
            continue;
        }
        if min_edge_m > 0.0 {
            let edge = map::gx::obb(&b.poly)
                .map(|(_, _, _, hs)| 2.0 * hs)
                .or_else(|| geo::BoundingRect::bounding_rect(&b.poly).map(|r| r.width().min(r.height())))
                .unwrap_or(0.0);
            if edge < min_edge_m {
                continue;
            }
        }
        let mut outer = Vec::new();
        let mut holes = Vec::new();
        for poly in &b.poly.0 {
            let ext: Vec<[f64; 2]> = poly.exterior().0.iter().map(|c| [c.x - img.shift.x, c.y - img.shift.y]).collect();
            if ext.len() >= 3 {
                outer.push(ext);
            }
            for ring in poly.interiors() {
                let hr: Vec<[f64; 2]> = ring.0.iter().map(|c| [c.x - img.shift.x, c.y - img.shift.y]).collect();
                if hr.len() >= 3 {
                    holes.push(hr);
                }
            }
        }
        if !outer.is_empty() {
            blds.push(json!({"i": bi, "outer": outer, "holes": holes}));
        }
    }
    if blds.is_empty() {
        return Ok((vec![], None));
    }
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tag = format!("hk_roof_{}_{}_{}", std::process::id(), w.bld.len(), seq);
    let tmp = std::env::temp_dir();
    let rgb_path = tmp.join(format!("{tag}.rgb"));
    let bld_path = tmp.join(format!("{tag}.bld.json"));
    let out_path = tmp.join(format!("{tag}.out.json"));
    std::fs::File::create(&rgb_path)?.write_all(&rgb)?;
    std::fs::write(&bld_path, serde_json::to_vec(&blds)?)?;
    let res = Command::new(&d.python)
        .arg(&script)
        .arg(&rgb_path)
        .arg(img.w.to_string())
        .arg(img.h.to_string())
        .arg(format!("{:.8}", img.proj.lat0))
        .arg(format!("{:.8}", img.proj.lon0))
        .arg(serde_json::to_string(&img.merc)?)
        .arg(&bld_path)
        .arg(&weights)
        .arg(&out_path)
        .output()
        .with_context(|| format!("running {}", script.display()));
    let _ = std::fs::remove_file(&rgb_path);
    let _ = std::fs::remove_file(&bld_path);
    let out = match res {
        Ok(o) => o,
        Err(e) => {
            let _ = std::fs::remove_file(&out_path);
            return Err(e);
        }
    };
    if !out.status.success() {
        let _ = std::fs::remove_file(&out_path);
        bail!("{} failed: {}", d.script, String::from_utf8_lossy(&out.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
    }
    let preds: Vec<Pred> = serde_json::from_slice(&std::fs::read(&out_path)?)?;
    let _ = std::fs::remove_file(&out_path);
    let mut ml_stats = sources_raster::model::parse_ml_stats(&out.stdout);
    if let Some(obj) = ml_stats.as_mut().and_then(|v| v.as_object_mut()) {
        obj.insert("wall_s".into(), json!((t0.elapsed().as_secs_f64() * 1000.0).round() / 1000.0));
        obj.insert("cache_hit".into(), json!(false));
    }
    Ok((preds, ml_stats))
}

fn record_ml_stats(w: &mut World, ml_stats: Option<serde_json::Value>) {
    let Some(st) = ml_stats else { return };
    let entry = w.ledger.output.entry("ml_stats".into()).or_insert_with(|| json!({}));
    if let Some(map) = entry.as_object_mut() {
        map.insert("roof_imagery".into(), st);
    }
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_imagery")?;
    let Some(img) = w.raster(&d.raster).cloned() else {
        w.ledger.gap("roof shapes from imagery", format!("no {} raster here", d.raster));
        return Ok(());
    };
    if map::raster::validate_rgb_ortho(&img).is_err() {
        w.ledger.gap("roof shapes from imagery", "the orthophoto is monochrome, low-variance, or mostly nodata");
        return Ok(());
    }
    if w.bld.is_empty() {
        return Ok(());
    }
    let root = map::defs::root();
    if !root.join(&d.weights).is_file() {
        w.ledger.gap("roof shapes from imagery", format!("model weights {} missing", d.weights));
        return Ok(());
    }
    let (preds, ml_stats) = run_infer(&d, w, &img)?;
    record_ml_stats(w, ml_stats);
    let (shape_set, compared, model_agree, majority_agree, mat_set, mat_compared, mat_agree, solar_candidates, majority) =
        apply_predictions(w, &preds, d.min_shape_conf, d.min_mat_conf, d.min_solar_conf);
    w.ledger.observe("roof shapes read by the imagery model where none is told", shape_set);
    w.ledger.observe("roof materials read by the imagery model where none is told", mat_set);
    w.ledger.output.insert(
        "roof_imagery".into(),
        json!({
            "compared_with_told": compared,
            "model_agrees": model_agree,
            "always_majority_agrees": majority_agree,
            "majority_shape": majority,
            "shape_set": shape_set,
            "mat_compared": mat_compared,
            "mat_agrees": mat_agree,
            "mat_set": mat_set,
            "solar_candidates": solar_candidates,
        }),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::ObservedBuilding;
    use map::claims::{ByKind, Claim, Geom};
    use map::gx;
    use map::ledger::Ledger;
    use observe::world::{Bld, Place};

    #[test]
    fn apply_predictions_preserves_told_and_fills_missing() {
        let poly = gx::mp(gx::rect_poly(-5.0, -5.0, 5.0, 5.0));
        let mk = |fid: &str, shape: Option<&str>, mat: Option<&str>| {
            let mut attrs = BTreeMap::new();
            if let Some(s) = shape {
                attrs.insert("roof_shape".into(), json!(s));
            }
            Bld {
                b: ObservedBuilding {
                    roof: shape.map(String::from),
                    roof_material: mat.map(String::from),
                    ..Default::default()
                },
                poly: poly.clone(),
                claim: Claim {
                    source: "osm".into(),
                    unit: "osm".into(),
                    fid: fid.into(),
                    kind: "building".into(),
                    geom: Geom::Area(poly.clone()),
                    attrs,
                    priority: 50,
                    attrs_only: false,
                },
            }
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 50.0, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w.bld = vec![mk("b0", Some("flat"), Some("metal")), mk("b1", None, None), mk("b2", None, None)];
        let preds = vec![
            Pred { i: 0, shape: "flat".into(), shape_p: 0.9, material: "tile".into(), mat_p: 0.8, solar_p: 0.7 },
            Pred { i: 1, shape: "gabled".into(), shape_p: 0.75, material: "tile".into(), mat_p: 0.65, solar_p: 0.1 },
            Pred { i: 2, shape: "hipped".into(), shape_p: 0.25, material: "slate".into(), mat_p: 0.2, solar_p: 0.8 },
        ];
        let (sset, cmp, agree, maj, mset, mcmp, magree, sol, _) = apply_predictions(&mut w, &preds, 0.4, 0.45, 0.6);
        assert_eq!((sset, cmp, agree, maj), (1, 1, 1, 1));
        assert_eq!((mset, mcmp, magree, sol), (1, 1, 0, 2));
        assert_eq!(w.bld[0].b.roof.as_deref(), Some("flat"));
        assert_eq!(w.bld[0].b.roof_material.as_deref(), Some("metal"));
        assert_eq!(w.bld[1].b.roof.as_deref(), Some("gabled"));
        assert_eq!(w.bld[1].b.roof_material.as_deref(), Some("tile"));
        assert_eq!(w.bld[1].b.attr_sources.get("roof").map(String::as_str), Some("roof_imagery"));
        assert_eq!(w.bld[1].b.attr_sources.get("roof_material").map(String::as_str), Some("roof_imagery"));
        assert!(w.bld[1].claim.s("roof_shape").is_none());
        assert!(w.bld[1].claim.s("roof_material").is_none());
        assert!(w.bld[2].b.roof.is_none());
        assert!(w.bld[2].b.roof_material.is_none());
    }

    #[test]
    fn apply_predictions_skips_lod2_and_claimed_roof_material() {
        let poly = gx::mp(gx::rect_poly(-5.0, -5.0, 5.0, 5.0));
        let mut attrs = BTreeMap::new();
        attrs.insert("roof_material".into(), json!("slate"));
        let b_lod2 = Bld {
            b: ObservedBuilding {
                roof_faces: vec![map::schema::RoofFace { ring: vec![[0.0, 0.0, 3.0], [1.0, 0.0, 3.0], [1.0, 1.0, 3.0]], source: "lod2".into(), inferred: false }],
                ..Default::default()
            },
            poly: poly.clone(),
            claim: Claim { source: "buildings_fr".into(), unit: "fr".into(), fid: "b0".into(), kind: "building".into(), geom: Geom::Area(poly), attrs, priority: 50, attrs_only: false },
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 50.0, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w.bld = vec![b_lod2];
        let preds = vec![Pred { i: 0, shape: "flat".into(), shape_p: 0.99, material: "tile".into(), mat_p: 0.99, solar_p: 0.1 }];
        let (sset, _, _, _, mset, mcmp, _, _, _) = apply_predictions(&mut w, &preds, 0.72, 0.75, 0.6);
        assert_eq!((sset, mset, mcmp), (0, 0, 1));
        assert!(w.bld[0].b.roof.is_none());
        assert!(w.bld[0].b.roof_material.is_none());
        assert!(w.bld[0].claim.s("roof_shape").is_none());
    }

    #[test]
    fn apply_predictions_rejects_tile_or_slate_on_flat_roof() {
        let poly = gx::mp(gx::rect_poly(-5.0, -5.0, 5.0, 5.0));
        let b_flat = Bld {
            b: ObservedBuilding {
                roof: Some("flat".into()),
                ..Default::default()
            },
            poly: poly.clone(),
            claim: Claim { source: "osm".into(), unit: "osm".into(), fid: "b0".into(), kind: "building".into(), geom: Geom::Area(poly), attrs: BTreeMap::new(), priority: 50, attrs_only: false },
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 50.0, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w.bld = vec![b_flat];
        let preds = vec![Pred { i: 0, shape: "flat".into(), shape_p: 0.9, material: "tile".into(), mat_p: 0.95, solar_p: 0.1 }];
        let (_, _, _, _, mset, _, _, _, _) = apply_predictions(&mut w, &preds, 0.72, 0.75, 0.6);
        assert_eq!(mset, 0);
        assert!(w.bld[0].b.roof_material.is_none());
    }

    #[test]
    fn record_ml_stats_merges_without_overwriting_other_models() {
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 50.0, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w.ledger.output.insert("ml_stats".into(), json!({
            "owl_ortho": {"wall_s": 2.1, "infer_s": 1.2, "cache_hit": false}
        }));
        let parsed = sources_raster::model::parse_ml_stats(b"ok\nML_STATS:{\"wall_s\":2.4,\"infer_s\":0.3,\"peak_vram_mb\":0.0,\"tiles_or_photos\":100,\"batch_size\":64,\"cache_hit\":false}\n");
        record_ml_stats(&mut w, parsed);
        let ml = w.ledger.output.get("ml_stats").and_then(|v| v.as_object()).unwrap();
        assert!(ml.contains_key("owl_ortho"));
        assert_eq!(ml["owl_ortho"]["infer_s"], json!(1.2));
        assert!(ml.contains_key("roof_imagery"));
        assert_eq!(ml["roof_imagery"]["infer_s"], json!(0.3));
    }
}
