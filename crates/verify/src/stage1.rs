use anyhow::{Context, Result};
use geo::Area;
use map::area::ObservedArea;
use map::claims::matches;
use map::gx;
use map::ledger::Ledger;
use observe::world::Place;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

fn pct(obs: usize, total: usize) -> Value {
    if total == 0 {
        json!({"observed": 0, "total": 0, "share": Value::Null})
    } else {
        json!({"observed": obs, "total": total, "share": (obs as f64 / total as f64 * 10000.0).round() / 10000.0})
    }
}

fn count_src<'a>(it: impl Iterator<Item = Option<&'a str>>, total: usize) -> Value {
    let mut obs = 0usize;
    let mut by_src: BTreeMap<String, usize> = BTreeMap::new();
    for s in it {
        if let Some(src) = s {
            obs += 1;
            *by_src.entry(if src.is_empty() { "observed".into() } else { src.to_string() }).or_default() += 1;
        }
    }
    let mut obj = pct(obs, total);
    if !by_src.is_empty() {
        obj["sources"] = json!(by_src);
    }
    obj
}

fn extract_holdout_metrics(raw: &Value) -> Value {
    let mut out = Map::new();
    for k in ["holdout", "withheld", "result", "needs", "no_map_building", "unobserved", "coverage", "found", "right", "precise", "exact", "within_one", "median_abs_error", "median_iou", "matched_share", "boundary_f1", "panoptic_quality", "median_offset_m"] {
        if let Some(v) = raw.get(k).filter(|v| !v.is_null()) {
            out.insert(k.into(), v.clone());
        }
    }
    if let Some(o) = raw.as_object() {
        for nested in ["height", "eave_height", "storeys", "shape", "kind", "material", "width", "sidewalk", "sidewalk_width", "objects", "map"] {
            if let Some(sub) = o.get(nested).and_then(Value::as_object) {
                for k in ["n", "found", "right", "exact", "within_one", "median_abs_error", "median_iou", "matched_share", "boundary_f1", "panoptic_quality"] {
                    if let Some(v) = sub.get(k).filter(|v| !v.is_null()) {
                        out.entry(k.to_string()).or_insert_with(|| v.clone());
                    }
                }
            }
        }
    }
    Value::Object(out)
}

pub fn load_or_build_area(place: &Place, out: &Path) -> Result<ObservedArea> {
    let area_path = out.join("area.json");
    if area_path.is_file() {
        let bytes = std::fs::read(&area_path).with_context(|| format!("reading {}", area_path.display()))?;
        return serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", area_path.display()));
    }
    let (res, ledger) = observe::build::build_area(place.clone(), Ledger::default(), &concepts::run);
    let area = res?;
    std::fs::create_dir_all(out)?;
    sources::cache::write_atomic(&area_path, &serde_json::to_vec(&area)?)?;
    sources::cache::write_atomic(&out.join("ledger.json"), &serde_json::to_vec_pretty(&ledger)?)?;
    Ok(area)
}

pub fn coverage(area: &ObservedArea) -> Value {
    let blds = &area.buildings;
    let bn = blds.len();
    let b_src = |present: &dyn Fn(&map::area::ObservedBuilding) -> Option<&str>, key: &str| {
        count_src(
            blds.iter().map(|b| present(b).map(|_| b.attr_sources.get(key).map(String::as_str).unwrap_or(b.source.as_str()))),
            bn,
        )
    };
    let buildings = json!({
        "count": bn,
        "class": b_src(&|b| b.class.as_deref(), "class"),
        "kind": b_src(&|b| b.kind.as_deref(), "kind"),
        "base": b_src(&|b| b.base.map(|_| ""), "base"),
        "eave": b_src(&|b| b.eave.map(|_| ""), "eave"),
        "ridge": b_src(&|b| b.ridge.map(|_| ""), "ridge"),
        "levels": b_src(&|b| b.levels.map(|_| ""), "levels"),
        "roof": b_src(&|b| b.roof.as_deref(), "roof"),
        "roof_dir": b_src(&|b| b.roof_dir.map(|_| ""), "roof_dir"),
        "roof_material": b_src(&|b| b.roof_material.as_deref(), "roof_material"),
        "roof_colour": b_src(&|b| b.roof_colour.map(|_| ""), "roof_colour"),
        "wall_material": b_src(&|b| b.wall_material.as_deref(), "wall_material"),
        "wall_colour": b_src(&|b| b.wall_colour.map(|_| ""), "wall_colour"),
        "year": b_src(&|b| b.year.map(|_| ""), "year"),
        "use": b_src(&|b| b.use_.as_deref(), "use"),
        "doors": pct(blds.iter().filter(|b| !b.doors.is_empty()).count(), bn),
        "parts": pct(blds.iter().filter(|b| !b.parts.is_empty()).count(), bn),
    });

    let sts = &area.streets;
    let sn = sts.len();
    let streets = json!({
        "count": sn,
        "name": pct(sts.iter().filter(|s| s.name.is_some()).count(), sn),
        "half_0": pct(sts.iter().filter(|s| s.half[0].is_some()).count(), sn),
        "half_1": pct(sts.iter().filter(|s| s.half[1].is_some()).count(), sn),
        "lanes": pct(sts.iter().filter(|s| s.lanes.is_some()).count(), sn),
        "oneway": pct(sts.iter().filter(|s| s.oneway.is_some()).count(), sn),
        "verge_0": pct(sts.iter().filter(|s| s.verge[0].is_some()).count(), sn),
        "verge_1": pct(sts.iter().filter(|s| s.verge[1].is_some()).count(), sn),
        "sidewalk_0": pct(sts.iter().filter(|s| s.sidewalk[0].is_some()).count(), sn),
        "sidewalk_1": pct(sts.iter().filter(|s| s.sidewalk[1].is_some()).count(), sn),
        "sidewalk_present": pct(sts.iter().filter(|s| s.sidewalk_present[0].is_some() || s.sidewalk_present[1].is_some()).count(), sn),
        "surface": pct(sts.iter().filter(|s| s.surface.is_some()).count(), sn),
        "curbed": pct(sts.iter().filter(|s| s.curbed.is_some()).count(), sn),
    });

    let brs = &area.barriers;
    let brn = brs.len();
    let barriers = json!({
        "count": brn,
        "height": pct(brs.iter().filter(|b| b.height.is_some()).count(), brn),
        "form": pct(brs.iter().filter(|b| b.form.is_some()).count(), brn),
        "material": pct(brs.iter().filter(|b| b.material.is_some()).count(), brn),
        "colour": pct(brs.iter().filter(|b| b.colour.is_some()).count(), brn),
        "lot": pct(brs.iter().filter(|b| b.lot.is_some()).count(), brn),
    });

    let lots = &area.lots;
    let ln = lots.len();
    let lots_cov = json!({
        "count": ln,
        "land_use": pct(lots.iter().filter(|l| l.land_use.is_some()).count(), ln),
        "dwelling": pct(lots.iter().filter(|l| l.dwelling.is_some()).count(), ln),
        "frontage": pct(lots.iter().filter(|l| !l.frontage.is_empty()).count(), ln),
        "buildings": pct(lots.iter().filter(|l| !l.buildings.is_empty()).count(), ln),
    });

    let trs = &area.trees;
    let tn = trs.len();
    let trees = json!({
        "count": tn,
        "height": pct(trs.iter().filter(|t| t.height.is_some()).count(), tn),
        "crown": pct(trs.iter().filter(|t| t.crown.is_some()).count(), tn),
        "crown_base": pct(trs.iter().filter(|t| t.crown_base.is_some()).count(), tn),
        "trunk": pct(trs.iter().filter(|t| t.trunk.is_some()).count(), tn),
        "genus": pct(trs.iter().filter(|t| t.genus.is_some()).count(), tn),
        "leaf": pct(trs.iter().filter(|t| t.leaf.is_some()).count(), tn),
        "leaf_cycle": pct(trs.iter().filter(|t| t.leaf_cycle.is_some()).count(), tn),
        "form": pct(trs.iter().filter(|t| t.form.is_some()).count(), tn),
    });

    let terrain = match &area.terrain {
        Some(t) => {
            let obs = t.z.iter().filter(|v| v.is_some()).count();
            let mut v = pct(obs, t.z.len());
            v["source"] = json!(t.source);
            v
        }
        None => json!({"observed": 0, "total": 0, "share": 0.0, "source": Value::Null}),
    };

    let drives: Vec<_> = area.surfaces.iter().filter(|s| s.kind == "driveway").collect();
    let mut prop_counts: BTreeMap<String, usize> = BTreeMap::new();
    for p in &area.props {
        *prop_counts.entry(p.kind.clone()).or_default() += 1;
    }

    let backdrop = match &area.backdrop {
        Some(bk) => json!({
            "buildings": pct(bk.buildings.iter().filter(|b| b.height.is_some()).count(), bk.buildings.len()),
            "roads": pct(bk.roads.iter().filter(|r| r.width.is_some()).count(), bk.roads.len()),
            "trees": bk.trees.len(),
            "horizon": bk.horizon.as_ref().map(|h| pct(h.z.iter().filter(|v| v.is_some()).count(), h.z.len())),
        }),
        None => Value::Null,
    };

    json!({
        "terrain": terrain,
        "buildings": buildings,
        "streets": streets,
        "barriers": barriers,
        "lots": lots_cov,
        "trees": trees,
        "shrubs": {
            "count": area.shrubs.len(),
            "height": pct(area.shrubs.iter().filter(|s| s.height.is_some()).count(), area.shrubs.len()),
        },
        "props": {
            "count": area.props.len(),
            "by_kind": prop_counts,
        },
        "surfaces": {
            "count": area.surfaces.len(),
            "driveway_material": pct(drives.iter().filter(|s| s.material.is_some()).count(), drives.len()),
        },
        "water": {
            "count": area.water.len(),
            "level": pct(area.water.iter().filter(|w| w.level.is_some()).count(), area.water.len()),
            "width_observed": pct(area.water.iter().filter(|w| w.width_observed).count(), area.water.len()),
        },
        "paths": area.paths.len(),
        "backdrop": backdrop,
    })
}

pub fn visual_gaps(area: &ObservedArea, out: &Path) -> Value {
    let mut missing_datasets = vec![];
    for (k, msg) in &area.meta.gaps {
        let lower = k.to_lowercase();
        if matches!(
            lower.as_str(),
            "terrain" | "canopy" | "trees from canopy height" | "ground cover from imagery" | "aerial cover" | "season" | "horizon" | "backdrop terrain"
        ) || msg.contains("no aerial cover")
            || msg.contains("no lidar")
            || msg.contains("no terrain")
            || msg.contains("no canopy")
            || msg.contains("no wide elevation")
        {
            missing_datasets.push(json!({"dataset": k, "reason": msg}));
        }
    }
    if area.terrain.is_none() && !missing_datasets.iter().any(|x| x["dataset"] == "terrain") {
        missing_datasets.push(json!({"dataset": "terrain", "reason": "area.terrain is None (no DEM/DTM observed)"}));
    }

    let square_m2 = (2.0 * area.meta.half_size).powi(2);
    let bld_m2: f64 = area.buildings.iter().map(|b| gx::poly_of(&b.rings).unsigned_area()).sum();
    let surf_m2: f64 = area.surfaces.iter().map(|s| gx::poly_of(&s.rings).unsigned_area()).sum();
    let open_m2 = (square_m2 - bld_m2).max(1.0);
    let surface_cover_share = (surf_m2 / open_m2).clamp(0.0, 1.0);

    let mut photo_untracked: BTreeMap<String, u64> = BTreeMap::new();
    let mut photo_services = 0usize;
    let mut photos_compared = 0u64;
    let photos_dir = out.join("photos");
    if photos_dir.is_dir() {
        if let Ok(entries) = std::fs::read_dir(&photos_dir) {
            for e in entries.flatten() {
                let rp = e.path().join("report.json");
                if let Ok(bytes) = std::fs::read(&rp) {
                    if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                        photo_services += 1;
                        photos_compared += v["compared"].as_u64().unwrap_or(0);
                        if let Some(m) = v["photo_classes_the_map_has_no_counterpart_for_px"].as_object() {
                            for (cls, px) in m {
                                *photo_untracked.entry(cls.clone()).or_default() += px.as_u64().unwrap_or(0);
                            }
                        }
                    }
                }
            }
        }
    }
    if photo_services == 0 {
        missing_datasets.push(json!({"dataset": "street_photos_report", "reason": "no photos/*/report.json under site output dir (run `mapmaker photos` for street-side pixel audit)"}));
    }

    let photo_px_matching = |pats: &[&str]| -> u64 {
        photo_untracked
            .iter()
            .filter(|(k, _)| {
                let kl = k.to_lowercase();
                pats.iter().any(|p| kl.contains(p))
            })
            .map(|(_, v)| *v)
            .sum()
    };

    let props_of = |pat: &str| -> usize {
        area.props.iter().filter(|p| matches(Some(&p.kind), pat)).count()
    };
    let storefronts_n = area.buildings.iter().filter(|b| b.shop || !b.business.is_empty()).count() + props_of("shop_sign|storefront");
    let patios_n = area.surfaces.iter().filter(|s| matches(Some(&s.kind), "patio|deck|terrace")).count()
        + area.yard_objects.iter().filter(|y| matches(Some(&y.kind), "patio|deck|terrace")).count();

    let untracked_specs: [(&str, usize, &[&str]); 7] = [
        ("mailboxes", props_of("post_box|mailbox|letter_box"), &["mailbox", "postbox"]),
        ("street_signs", props_of("street_sign|traffic_sign|sign"), &["traffic sign", "sign"]),
        ("storefronts", storefronts_n, &["shopwindow", "storefront", "awning"]),
        ("benches", props_of("bench"), &["bench"]),
        ("patios", patios_n, &["patio"]),
        ("drains", props_of("storm_inlet|curb_inlet|grate_inlet|drain|storm_drain|manhole|culvert"), &["manhole", "drain", "catch basin", "storm_inlet"]),
        ("lamps", props_of("street_lamp|lamp|light"), &["streetlight"]),
    ];

    let mut untracked_objects = Map::new();
    let mut flagged_categories = vec![];
    for (name, obs_cnt, photo_pats) in untracked_specs {
        let p_px = photo_px_matching(photo_pats);
        let flag = if obs_cnt == 0 && p_px > 0 {
            flagged_categories.push(format!("{name}: 0 observed in area.json but {p_px} px seen in street photos"));
            "UNTRACKED_IN_PHOTOS_AND_MISSING_IN_AREA"
        } else if obs_cnt == 0 {
            flagged_categories.push(format!("{name}: 0 observed in area.json (missing dataset or zero mapped features)"));
            "MISSING_IN_AREA"
        } else {
            "PRESENT"
        };
        untracked_objects.insert(
            name.into(),
            json!({
                "observed_in_area": obs_cnt,
                "photo_untracked_px": p_px,
                "status": flag,
            }),
        );
    }

    let untracked_total_px: u64 = photo_untracked.values().sum();
    json!({
        "missing_datasets": missing_datasets,
        "aerial_surface_cover_share": (surface_cover_share * 10000.0).round() / 10000.0,
        "aerial_open_ground_m2": open_m2.round(),
        "aerial_observed_surfaces_m2": surf_m2.round(),
        "photos_compared": photos_compared,
        "untracked_objects": untracked_objects,
        "photo_only_classes_px": photo_untracked,
        "untracked_total_px": untracked_total_px,
        "loud_alerts": flagged_categories,
    })
}

pub fn load_ledger_json(out: &Path) -> Option<Value> {
    let p = out.join("ledger.json");
    let bytes = std::fs::read(&p).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn source_health(ledger: Option<&Value>) -> Value {
    let mut fetched = 0usize;
    let mut cached = 0usize;
    let mut empty = 0usize;
    let mut failed = 0usize;
    let mut timed_out = 0usize;
    let mut out_of_coverage = 0usize;
    let mut total_claims = 0u64;
    let mut secs: Vec<f64> = vec![];
    let mut timed_out_sources: Vec<String> = vec![];
    let mut failed_sources: Vec<String> = vec![];
    let mut slow: Vec<(f64, String, String)> = vec![];

    if let Some(sources) = ledger.and_then(|l| l.get("sources")).and_then(Value::as_object) {
        for (id, rec) in sources {
            let st = rec.get("status").and_then(Value::as_str).unwrap_or("");
            match st {
                "fetched" => fetched += 1,
                "cached" => cached += 1,
                "empty" => empty += 1,
                "failed" => {
                    failed += 1;
                    failed_sources.push(id.clone());
                }
                "timed_out" => {
                    timed_out += 1;
                    timed_out_sources.push(id.clone());
                }
                "out_of_coverage" => out_of_coverage += 1,
                _ => {}
            }
            total_claims += rec.get("claims").and_then(Value::as_u64).unwrap_or(0);
            let s = rec.get("seconds").and_then(Value::as_f64).unwrap_or(0.0);
            if st != "out_of_coverage" {
                secs.push(s);
                slow.push((s, id.clone(), st.to_string()));
            }
        }
    }
    secs.sort_by(|a, b| a.total_cmp(b));
    let quantile = |q: f64| -> Value {
        if secs.is_empty() {
            Value::Null
        } else {
            let idx = ((secs.len() - 1) as f64 * q).round() as usize;
            json!((secs[idx] * 1000.0).round() / 1000.0)
        }
    };
    slow.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let top_slow: Vec<Value> = slow
        .into_iter()
        .take(5)
        .map(|(s, id, st)| json!({"id": id, "status": st, "seconds": (s * 1000.0).round() / 1000.0}))
        .collect();
    let total_sources = fetched + cached + empty + failed + timed_out + out_of_coverage;
    json!({
        "total_sources": total_sources,
        "total_claims": total_claims,
        "counts": {
            "fetched": fetched,
            "cached": cached,
            "empty": empty,
            "failed": failed,
            "timed_out": timed_out,
            "out_of_coverage": out_of_coverage,
        },
        "p50_seconds": quantile(0.5),
        "p95_seconds": quantile(0.95),
        "max_seconds": quantile(1.0),
        "timed_out_sources": timed_out_sources,
        "failed_sources": failed_sources,
        "top_slow_sources": top_slow,
    })
}

pub fn ml_stats_summary(ledger: Option<&Value>, area: &ObservedArea) -> Value {
    let raw = ledger
        .and_then(|l| l.get("output"))
        .and_then(|o| o.get("ml_stats"))
        .or_else(|| area.meta.params.get("ml.stats"));
    let Some(map) = raw.and_then(Value::as_object) else {
        return json!({
            "models_run": 0,
            "cache_hits": 0,
            "total_wall_s": 0.0,
            "total_infer_s": 0.0,
            "max_peak_vram_mb": 0.0,
            "models": {},
        });
    };
    let mut total_wall_s = 0.0;
    let mut total_infer_s = 0.0;
    let mut max_peak_vram_mb = 0.0f64;
    let mut cache_hits = 0usize;
    for st in map.values() {
        total_wall_s += st.get("wall_s").and_then(Value::as_f64).unwrap_or(0.0);
        total_infer_s += st.get("infer_s").and_then(Value::as_f64).unwrap_or(0.0);
        max_peak_vram_mb = max_peak_vram_mb.max(st.get("peak_vram_mb").and_then(Value::as_f64).unwrap_or(0.0));
        if st.get("cache_hit").and_then(Value::as_bool) == Some(true) {
            cache_hits += 1;
        }
    }
    json!({
        "models_run": map.len(),
        "cache_hits": cache_hits,
        "total_wall_s": (total_wall_s * 1000.0).round() / 1000.0,
        "total_infer_s": (total_infer_s * 1000.0).round() / 1000.0,
        "max_peak_vram_mb": (max_peak_vram_mb * 10.0).round() / 10.0,
        "models": map,
    })
}

fn cov_entry(cov: &Value, group: &str, field: Option<&str>) -> (Value, Value, Value) {
    let node = match field {
        Some(f) => &cov[group][f],
        None => &cov[group],
    };
    if let Some(share) = node.get("share") {
        return (share.clone(), node["observed"].clone(), node["total"].clone());
    }
    (Value::Null, node["count"].clone(), node["count"].clone())
}

pub fn coverage_accuracy_matrix(cov: &Value, raw_cases: &[Value]) -> Value {
    let mut rows = vec![];
    for c in raw_cases {
        let name = c.get("holdout").and_then(Value::as_str).unwrap_or("");
        let compare = c.get("compare").and_then(Value::as_str).unwrap_or("");
        if c.get("result").and_then(Value::as_str) == Some("no truth here") {
            continue;
        }
        let mut push_row = |field: &str, group: &str, cov_field: Option<&str>, acc_val: Value, acc_metric: &str| {
            let (cov_share, obs, tot) = cov_entry(cov, group, cov_field);
            rows.push(json!({
                "field": field,
                "holdout": name,
                "compare": compare,
                "coverage_share": cov_share,
                "observed": obs,
                "total": tot,
                "metric": acc_metric,
                "accuracy": acc_val,
            }));
        };
        match compare {
            "buildings" => push_row("building_footprint", "buildings", None, c["matched_share"].clone(), "matched_share"),
            "heights" => {
                let h_err = c.pointer("/eave_height/median_abs_error").or_else(|| c.pointer("/height/median_abs_error")).cloned().unwrap_or(Value::Null);
                let l_acc = c.pointer("/storeys/exact").cloned().unwrap_or(Value::Null);
                push_row("building_eave_height", "buildings", Some("eave"), h_err, "median_abs_error");
                push_row("building_levels", "buildings", Some("levels"), l_acc, "exact");
            }
            "materials" => {
                let field = if name.contains("roof") { "roof_material" } else { "wall_material" };
                push_row(field, "buildings", Some(field), c["exact"].clone(), "exact");
            }
            "roofs" | "roofs3d" => {
                let acc = c.get("exact").or_else(|| c.pointer("/shape/exact")).cloned().unwrap_or(Value::Null);
                push_row("roof_shape", "buildings", Some("roof"), acc, "exact");
            }
            "points" => {
                let (field, group, cf) = if name.contains("tree") {
                    ("tree_crown", "trees", Some("crown"))
                } else {
                    ("street_props", "props", None)
                };
                push_row(field, group, cf, c["matched_share"].clone(), "matched_share");
            }
            "lines" => push_row("barriers", "barriers", None, c["matched_share"].clone(), "matched_share"),
            "widths" => push_row("street_width", "streets", Some("half_0"), c["median_abs_error"].clone(), "median_abs_error"),
            "cross_section" => push_row("sidewalk_present", "streets", Some("sidewalk_present"), c.pointer("/sidewalk/exact").cloned().unwrap_or(Value::Null), "exact"),
            "lots" => push_row("lot_parcels", "lots", None, c["matched_share"].clone(), "matched_share"),
            "cover" => push_row("land_cover", "surfaces", None, c["exact"].clone(), "exact"),
            _ => {}
        }
    }
    Value::Array(rows)
}

pub fn run(place: Place, out: &Path, regime: Option<&str>, with_holdout: bool) -> Result<Value> {
    let area = load_or_build_area(&place, out)?;
    let ledger = load_ledger_json(out);
    let cov = coverage(&area);
    let vg = visual_gaps(&area, out);
    let sh = source_health(ledger.as_ref());
    let ml = ml_stats_summary(ledger.as_ref(), &area);
    let holdout = if with_holdout {
        let cases_raw = crate::heldout::evaluate(place.clone(), out, regime)?;
        let arr = cases_raw.as_array().cloned().unwrap_or_default();
        let cases: Vec<Value> = arr.iter().map(extract_holdout_metrics).collect();
        json!({"cases": cases, "raw": arr})
    } else {
        json!({"cases": [], "skipped": true})
    };
    let raw_arr = holdout["raw"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let matrix = coverage_accuracy_matrix(&cov, raw_arr);

    let scorecard = json!({
        "stage": "stage1_claim_aggregation",
        "site": area.meta.label,
        "regime": regime,
        "coverage": cov,
        "coverage_accuracy_matrix": matrix,
        "source_health": sh,
        "ml_stats": ml,
        "visual_gaps": vg,
        "holdout": holdout,
        "gaps_ledger": area.meta.gaps,
    });
    std::fs::create_dir_all(out)?;
    let file = out.join("stage1_scorecard.json");
    sources::cache::write_atomic(&file, &serde_json::to_vec_pretty(&scorecard)?)?;

    if let Some(ds) = scorecard["visual_gaps"]["missing_datasets"].as_array() {
        for item in ds {
            eprintln!("STAGE1 ALERT [missing dataset] {}: {}", item["dataset"].as_str().unwrap_or("?"), item["reason"].as_str().unwrap_or("?"));
        }
    }
    if let Some(alerts) = scorecard["visual_gaps"]["loud_alerts"].as_array() {
        for a in alerts {
            if let Some(msg) = a.as_str() {
                eprintln!("STAGE1 ALERT [untracked/missing object] {msg}");
            }
        }
    }
    eprintln!("stage1 scorecard -> {}", file.display());
    Ok(scorecard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_health_counts_all_six_statuses_and_quantiles() {
        let ledger = json!({
            "sources": {
                "osm": {"status": "fetched", "claims": 100, "seconds": 1.2},
                "dem": {"status": "cached", "claims": 1, "seconds": 0.1},
                "bad": {"status": "failed", "claims": 0, "seconds": 0.5},
                "hung": {"status": "timed_out", "claims": 0, "seconds": 75.0},
                "none": {"status": "empty", "claims": 0, "seconds": 0.3},
                "local_only": {"status": "out_of_coverage", "claims": 0, "seconds": 0.0}
            }
        });
        let sh = source_health(Some(&ledger));
        assert_eq!(sh["total_sources"], 6);
        assert_eq!(sh["total_claims"], 101);
        assert_eq!(sh["counts"]["fetched"], 1);
        assert_eq!(sh["counts"]["cached"], 1);
        assert_eq!(sh["counts"]["empty"], 1);
        assert_eq!(sh["counts"]["failed"], 1);
        assert_eq!(sh["counts"]["timed_out"], 1);
        assert_eq!(sh["counts"]["out_of_coverage"], 1);
        assert_eq!(sh["timed_out_sources"], json!(["hung"]));
        assert_eq!(sh["failed_sources"], json!(["bad"]));
        assert_eq!(sh["max_seconds"], json!(75.0));
    }

    #[test]
    fn ml_stats_and_coverage_accuracy_matrix_join_cleanly() {
        let mut area = ObservedArea::default();
        area.buildings.push(map::area::ObservedBuilding {
            id: 0,
            wall_material: Some("brick".into()),
            eave: Some(8.0),
            ..Default::default()
        });
        area.buildings.push(map::area::ObservedBuilding {
            id: 1,
            ..Default::default()
        });
        let cov = coverage(&area);
        let cases = vec![
            json!({"holdout": "OSM wall materials", "compare": "materials", "exact": 0.85}),
            json!({"holdout": "BD TOPO heights and storeys", "compare": "heights", "eave_height": {"median_abs_error": 1.2}, "storeys": {"exact": 0.7}}),
        ];
        let matrix = coverage_accuracy_matrix(&cov, &cases);
        let rows = matrix.as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["field"], "wall_material");
        assert_eq!(rows[0]["coverage_share"], 0.5);
        assert_eq!(rows[0]["accuracy"], 0.85);

        let ledger = json!({
            "output": {
                "ml_stats": {
                    "owl_ortho": {"wall_s": 4.2, "infer_s": 3.5, "peak_vram_mb": 1820.0, "tiles_or_photos": 12, "batch_size": 4, "cache_hit": false},
                    "seg_ortho": {"wall_s": 0.1, "infer_s": 1.0, "peak_vram_mb": 1200.0, "tiles_or_photos": 9, "batch_size": 16, "cache_hit": true}
                }
            }
        });
        let ml = ml_stats_summary(Some(&ledger), &area);
        assert_eq!(ml["models_run"], 2);
        assert_eq!(ml["cache_hits"], 1);
        assert_eq!(ml["max_peak_vram_mb"], 1820.0);
        assert_eq!(ml["total_wall_s"], 4.3);
    }

    #[test]
    fn visual_gaps_counts_storm_inlets_as_drains() {
        let mut area = ObservedArea::default();
        area.props.push(map::area::ObservedProp {
            kind: "storm_inlet".into(),
            p: [0.0, 0.0],
            ..Default::default()
        });
        let dir = std::env::temp_dir().join(format!("hk_stage1_drain_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let vg = visual_gaps(&area, &dir);
        assert_eq!(vg["untracked_objects"]["drains"]["observed_in_area"], 1);
        assert_eq!(vg["untracked_objects"]["drains"]["status"], "PRESENT");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
