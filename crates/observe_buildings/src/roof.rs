use map::claims::matches;
use map::gx;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Def {
    pub sloped: String,
    pub level_height: f64,
    pub min_storey_eave: f64,
    pub min_rise: f64,
    pub width_step: f64,
    pub width_cells: usize,
    pub generic: String,
    pub compass: Vec<String>,
    across: String,
    pub aerial: crate::ridge_aerial::Def,
}

pub fn normalize_shape(s: &str) -> String {
    let lower = s.trim().to_lowercase().replace('-', "_");
    match lower.as_str() {
        "gable" | "pitched_gable" | "sawtooth" | "butterfly" => "gabled".into(),
        "hip" => "hipped".into(),
        "half_hipped" | "side_hipped" | "halfhip" | "clipped_gable" => "half-hipped".into(),
        "pyramid" => "pyramidal".into(),
        "lean_to" | "shed" | "mono_pitch" | "monopitch" => "skillion".into(),
        "barrel" | "arch" | "vault" | "arched" => "round".into(),
        "domed" => "dome".into(),
        "conical" => "cone".into(),
        "many" | "various" | "complex" | "mixed" | "cross_gabled" | "cross_hipped" | "hip_and_valley" | "t_shaped" | "l_shaped" => "sloped".into(),
        _ => s.trim().to_lowercase(),
    }
}

pub fn bearing(v: &serde_json::Value, compass: &[String]) -> Option<f64> {
    if let Some(x) = v.as_f64() {
        return Some(x);
    }
    let s = v.as_str()?.trim();
    if let Ok(x) = s.parse::<f64>() {
        return Some(x);
    }
    let i = compass.iter().position(|c| c.eq_ignore_ascii_case(s))?;
    Some(i as f64 / compass.len() as f64 * std::f64::consts::TAU.to_degrees())
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof")?;
    let (mut stated, mut across, mut words) = (0, 0, 0);
    let ridges = crate::ridge_aerial::Rule::learn(w, &d);
    for b in w.bld.iter_mut() {
        let c = &b.claim;
        let (_, axis, _, half_short) = gx::obb(&b.poly).unwrap_or((gx::P { x: 0.0, y: 0.0 }, gx::P { x: 1.0, y: 0.0 }, 0.0, 0.0));
        let wing = std::cell::OnceCell::new();
        let half_wing = || *wing.get_or_init(|| wing_half_width(&b.poly, half_short, d.width_step, d.width_cells));
        if let Some(s) = c.s("roof_shape").map(normalize_shape) {
            if !b.b.attr_sources.contains_key("roof") {
                b.b.attr_sources.insert("roof".into(), c.source.clone());
            }
            b.b.roof = Some(s);
            stated += 1;
        }
        if let Some(m) = c.s("roof_material").map(|m| m.to_lowercase()) {
            b.b.roof_material = Some(m);
            b.b.attr_sources.insert("roof_material".into(), c.source.clone());
        } else if b.b.roof_material.is_none() {
            if let Some(m) = c.s("facade_roof_cue").and_then(crate::walls::normalize_roof_tag) {
                b.b.roof_material = Some(m);
                b.b.attr_sources.insert("roof_material".into(), "street_read".into());
            }
        }
        let stated_dir = c.attrs.get("roof_direction").and_then(|v| bearing(v, &d.compass));
        words += (stated_dir.is_some() && c.f("roof_direction").is_none()) as usize;
        if let Some(deg) = stated_dir {
            let a = deg.to_radians();
            b.b.roof_dir = Some([a.sin(), a.cos()]);
            b.b.attr_sources.insert("roof_dir".into(), c.source.clone());
        } else if c.s("roof_orientation").is_some_and(|o| o.eq_ignore_ascii_case(&d.across)) {
            across += 1;
            b.b.roof_dir = Some([-axis.y, axis.x]);
            b.b.attr_sources.insert("roof_dir".into(), c.source.clone());
        } else if let Some(u) = ridges.as_ref().and_then(|r| r.axis(&b.poly)) {
            b.b.roof_dir = Some([u.x, u.y]);
            b.b.attr_sources.insert("roof_dir".into(), "ridge_aerial".into());
        }
        let shape_ref = b.b.roof.as_deref();
        let flat_shape = shape_ref.is_some_and(|s| !matches(Some(s), &d.sloped));
        let sloped_shape = shape_ref.is_some_and(|s| matches(Some(s), &d.sloped));
        let tall_roof = matches!(
            b.b.kind.as_deref(),
            Some("church" | "cathedral" | "chapel" | "basilica" | "mosque" | "synagogue" | "temple" | "pagoda" | "tower" | "bell_tower" | "spire" | "minaret" | "lighthouse" | "windmill" | "silo" | "water_tower" | "castle")
        ) || matches!(shape_ref, Some("dome" | "onion" | "cone"));
        let measured_roof = b.b.attr_sources.get("roof").is_some_and(|s| s == "lidar" || s == "citygml") || !b.b.roof_faces.is_empty();
        let max_rise = if tall_roof || measured_roof {
            f64::INFINITY
        } else {
            (half_wing().min(7.0) * 55.0_f64.to_radians().tan()).clamp(d.min_rise, 10.0)
        };
        let base = b.b.base.unwrap_or(0.0);
        if flat_shape {
            if let Some(top) = b.b.ridge.or(b.b.eave) {
                b.b.eave = Some(top);
                b.b.ridge = Some(top);
            }
        } else if matches!((b.b.eave, b.b.ridge), (Some(e), Some(r)) if r > e + 1e-3) {
            let e = b.b.eave.unwrap();
            let r = b.b.ridge.unwrap();
            let capped = r.min(e + max_rise);
            let clamped = if sloped_shape { capped.max(e + d.min_rise) } else { capped };
            b.b.ridge = Some(clamped);
        } else {
            let roof_h = if let Some(h) = c.f("roof_height").filter(|h| *h > 0.0) {
                Some((h.min(max_rise), false))
            } else if let Some(l) = c.f("roof_levels").filter(|l| *l > 0.0) {
                Some(((l * d.level_height).min(max_rise), true))
            } else if let Some(a) = c.f("roof_angle").filter(|a| *a > 0.0 && *a < std::f64::consts::FRAC_PI_2.to_degrees()) {
                Some(((half_wing() * a.to_radians().tan()).min(max_rise), false))
            } else {
                None
            };
            if let Some((rh, from_levels)) = roof_h {
                let measured_total = b.b.attr_sources.get("ridge").is_some_and(|s| s.starts_with("lidar") || s.starts_with("dem")) && b.b.eave == b.b.ridge;
                if c.f("height").is_some() || measured_total {
                    if let Some(top) = b.b.ridge.or(b.b.eave) {
                        b.b.ridge = Some(top);
                        let total_h = (top - base).max(0.0);
                        let min_eave_h = match b.b.levels {
                            Some(lv) if lv >= 1.0 && from_levels => (lv * d.min_storey_eave).max(total_h * 0.5),
                            Some(lv) if lv >= 1.0 => lv * d.min_storey_eave,
                            _ if from_levels => (total_h * 0.5).max(d.min_storey_eave.min(total_h * 0.75)),
                            _ => d.min_storey_eave.min(total_h * 0.75),
                        };
                        let max_eave = if sloped_shape { (top - d.min_rise).max(base) } else { top };
                        let eave = (top - rh).max(base + min_eave_h).min(max_eave);
                        b.b.eave = Some(eave);
                    }
                } else if let Some(eave) = b.b.eave {
                    b.b.ridge = Some(eave + rh);
                }
            }
        }
        if b.b.levels.is_some_and(|lv| lv <= 1.0) {
            let tall_single = matches!(b.b.class.as_deref(), Some("industrial" | "outbuilding"))
                || matches!(
                    b.b.kind.as_deref(),
                    Some("church" | "cathedral" | "chapel" | "basilica" | "mosque" | "synagogue" | "temple" | "pagoda" | "tower" | "bell_tower" | "spire" | "minaret" | "lighthouse" | "windmill" | "silo" | "water_tower" | "sports_hall" | "stadium" | "train_station" | "transportation" | "warehouse" | "hangar" | "barn" | "bungalow")
                );
            if !tall_single {
                if let Some(eave) = b.b.eave {
                    let wall_h = eave - base;
                    if wall_h >= 6.0 {
                        w.ledger.conflicts.push(format!("building {}: levels 1 ignored (wall height {:.1} m implies multi-storey)", b.claim.key(), wall_h));
                        b.b.levels = None;
                        b.b.attr_sources.remove("levels");
                    }
                }
            }
        }
    }
    w.ledger.observe("roof shapes stated by a source or measured", stated);
    w.ledger.observe("ridges across the footprint (roof:orientation=across)", across);
    w.ledger.observe("roof directions stated as compass words", words);
    Ok(())
}

pub fn wing_half_width(poly: &geo::MultiPolygon, half_short: f64, step: f64, max_cells: usize) -> f64 {
    let Some(r) = geo::BoundingRect::bounding_rect(poly) else { return half_short };
    let (wd, ht) = (r.width(), r.height());
    let s = step.min(half_short / 2.0).max((wd * ht / max_cells as f64).sqrt());
    if s <= 0.0 {
        return half_short;
    }
    let (nx, ny) = ((wd / s).ceil() as usize + 1, (ht / s).ceil() as usize + 1);
    let segs: Vec<(gx::P, gx::P)> = poly
        .0
        .iter()
        .flat_map(|p| std::iter::once(p.exterior()).chain(p.interiors()))
        .flat_map(|l| l.0.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>())
        .collect();
    let mut dist = vec![0f64; nx * ny];
    for j in 0..ny {
        for i in 0..nx {
            let p = gx::P { x: r.min().x + i as f64 * s, y: r.min().y + j as f64 * s };
            if geo::Contains::contains(poly, &geo::Point(p)) {
                dist[j * nx + i] = segs.iter().map(|(a, b)| gx::seg_dist(p, *a, *b)).fold(f64::INFINITY, f64::min);
            }
        }
    }
    let mut ridge: Vec<f64> = vec![];
    for j in 0..ny {
        for i in 0..nx {
            let v = dist[j * nx + i];
            if v <= 0.0 {
                continue;
            }
            let top = (-1i64..=1).flat_map(|dj| (-1i64..=1).map(move |di| (di, dj))).all(|(di, dj)| {
                let (a, b) = (i as i64 + di, j as i64 + dj);
                a < 0 || b < 0 || a as usize >= nx || b as usize >= ny || dist[b as usize * nx + a as usize] <= v
            });
            if top {
                ridge.push(v);
            }
        }
    }
    if ridge.is_empty() {
        return half_short;
    }
    ridge.sort_by(|a, b| a.total_cmp(b));
    ridge[ridge.len() / 2]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn roof_levels_clamped_above_min_storey_and_fr_sentinel_and_spikes_guarded() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let poly = gx::mp(gx::rect_poly(-5.0, -5.0, 5.0, 5.0));
        let mk = |src: &str, fid: &str, attrs: Vec<(&str, serde_json::Value)>, class: &str, levels: Option<f64>, eave: Option<f64>, ridge: Option<f64>, roof: Option<&str>| {
            let mut amap = BTreeMap::new();
            for (k, v) in attrs {
                amap.insert(k.into(), v);
            }
            let claim = map::claims::Claim {
                source: src.into(),
                unit: src.into(),
                fid: fid.into(),
                kind: "building".into(),
                geom: map::claims::Geom::Area(poly.clone()),
                attrs: amap,
                priority: 50,
                attrs_only: false,
            };
            observe::world::Bld {
                b: map::area::ObservedBuilding {
                    class: Some(class.into()),
                    levels,
                    base: Some(0.0),
                    eave,
                    ridge,
                    roof: roof.map(String::from),
                    ..Default::default()
                },
                poly: poly.clone(),
                claim,
            }
        };
        let b_dk = mk(
            "osm",
            "dk1",
            vec![("height", serde_json::json!(7.21)), ("roof_levels", serde_json::json!(2))],
            "house",
            Some(2.0),
            Some(7.21),
            Some(7.21),
            Some("gabled"),
        );
        let b_fr = mk(
            "buildings_fr",
            "fr1",
            vec![("height", serde_json::json!(25.9)), ("eave_height", serde_json::json!(12.0)), ("roof_height", serde_json::json!(13.9))],
            "apartments",
            Some(1.0),
            Some(12.0),
            Some(25.9),
            None,
        );
        let mut w = World::new(
            observe::world::Place { lat: 0.0, lon: 0.0, half: 40.0, label: "t".into() },
            map::claims::ByKind::new(vec![]),
            vec![],
            map::ledger::Ledger::default(),
        );
        w.bld = vec![b_dk, b_fr];
        run(&mut w).expect("roof succeeds");
        assert!(w.bld[0].b.eave.unwrap() >= 4.268, "dk roof_levels subtraction shrank eave too low: {:?}", w.bld[0].b.eave);
        assert_eq!(w.bld[0].b.ridge, Some(7.21));
        assert_eq!(w.bld[1].b.eave, Some(12.0));
        assert!(w.bld[1].b.ridge.unwrap() - 12.0 <= 10.0, "fr 13.9m roof spike not clamped: {:?}", w.bld[1].b.ridge);
        assert!(w.bld[1].b.levels.is_none(), "fr sentinel levels=1 should be cleared on 12m building");
    }
}
