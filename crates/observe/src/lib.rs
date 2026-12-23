pub mod build;
pub mod cover;
pub mod est;
pub mod features;
pub mod fuse;
pub mod register;
pub mod register_vector;
pub mod survival;
pub mod trace;
pub mod world;

#[cfg(test)]
mod contract_tests {
    use serde::Deserialize;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};

    #[derive(Deserialize)]
    struct AreaSchema {
        fabric: BTreeMap<String, Vec<String>>,
        entities: BTreeMap<String, Vec<String>>,
        rasters: BTreeMap<String, RasterSchema>,
        kinds: BTreeMap<String, KindSchema>,
    }

    #[derive(Deserialize)]
    struct RasterSchema {
        bands: Vec<String>,
    }

    #[derive(Deserialize)]
    struct KindSchema {
        attrs: Vec<String>,
    }

    #[derive(Deserialize)]
    struct UnwiredSources {
        kinds: BTreeMap<String, UnwiredKind>,
    }

    #[derive(Deserialize)]
    struct UnwiredKind {
        attrs: Vec<String>,
        reason: String,
    }

    fn collect_rs_toml(dir: &Path, exts: &[&str], out: &mut String) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                collect_rs_toml(&p, exts, out);
            } else if p.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.contains(&e)) {
                if let Ok(txt) = std::fs::read_to_string(&p) {
                    out.push_str(&txt);
                    out.push('\n');
                }
            }
        }
    }

    fn contains_attr_usage(haystack: &str, attr: &str) -> bool {
        if haystack.contains(&format!("\"{attr}\"")) || haystack.contains(&format!("{attr} =")) {
            return true;
        }
        if let Some(stem) = attr.strip_prefix("building_") {
            if haystack.contains(&format!("\"{stem}\"")) {
                return true;
            }
        }
        if ["cycleway_left", "cycleway_left_width", "cycleway_right", "cycleway_right_width", "parking_left", "parking_left_orientation", "parking_right", "parking_right_orientation", "sidewalk_left_width", "sidewalk_right_width"].contains(&attr) {
            return haystack.contains("cycleway_{}_width") || haystack.contains("parking_{}") || haystack.contains("sidewalk_{}_width");
        }
        false
    }

    #[test]
    fn stage1_source_to_consumer_contract_links_without_orphans() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let schema: AreaSchema = toml::from_str(&std::fs::read_to_string(root.join("defs/area_schema.toml")).expect("read area_schema.toml")).expect("parse area_schema.toml");
        let unwired: UnwiredSources = toml::from_str(&std::fs::read_to_string(root.join("defs/unwired_sources.toml")).expect("read unwired_sources.toml")).expect("parse unwired_sources.toml");

        for k in ["wall_regime", "roof_regime", "demographic_regime", "frontage_enclosure", "era_regime", "climate_biome", "utility_overhead", "marking_convention"] {
            assert!(!schema.fabric.get(k).map(Vec::is_empty).unwrap_or(true), "missing fabric.{k} in area_schema.toml");
        }
        assert!(schema.entities.contains_key("building"));
        assert!(schema.entities.contains_key("tree"));
        assert!(schema.entities.contains_key("street"));

        let manifests = sources::manifest::load_all_dirs(&[&root.join("sources"), &root.join("defs/models")]).expect("load manifests");
        let mut produced_rasters: BTreeSet<String> = ["canopy", "aerial_cover"].into_iter().map(str::to_string).collect();
        let mut produced_kinds: BTreeSet<String> = ["climate", "street_photo", "street_photo_raw", "facade"].into_iter().map(str::to_string).collect();
        let mut emitted: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

        for m in &manifests {
            if matches!(m.role.as_str(), "verification" | "game") {
                continue;
            }
            if m.role == "raster" {
                produced_rasters.insert(m.raster_name());
                let rs = schema.rasters.get(&m.raster_name()).unwrap_or_else(|| panic!("raster {} missing from defs/area_schema.toml", m.raster_name()));
                assert!(!rs.bands.is_empty(), "raster {} declares empty bands in defs/area_schema.toml", m.raster_name());
            }
            for r in &m.rules {
                produced_kinds.insert(r.kind.clone());
                let entry = emitted.entry(r.kind.clone()).or_default();
                entry.extend(r.attrs.keys().cloned());
                entry.extend(r.set.keys().cloned());
                entry.extend(r.derive.keys().cloned());
            }
        }

        for (kind, attrs) in &emitted {
            let wired_attrs: BTreeSet<&str> = schema.kinds.get(kind).map(|k| k.attrs.iter().map(String::as_str).collect()).unwrap_or_default();
            let unwired_attrs: BTreeSet<&str> = unwired.kinds.get(kind).map(|k| k.attrs.iter().map(String::as_str).collect()).unwrap_or_default();
            let both: Vec<&&str> = wired_attrs.intersection(&unwired_attrs).collect();
            assert!(both.is_empty(), "kind {kind} lists attrs in both area_schema and unwired_sources: {both:?}");
            for attr in attrs {
                assert!(
                    wired_attrs.contains(attr.as_str()) || unwired_attrs.contains(attr.as_str()),
                    "emitted ({kind}, {attr}) is neither wired in defs/area_schema.toml nor listed in defs/unwired_sources.toml"
                );
            }
        }

        for (kind, uk) in &unwired.kinds {
            assert!(!uk.reason.trim().is_empty(), "unwired_sources.kinds.{kind} needs non-empty reason");
        }

        let mut consumer_text = String::new();
        for crate_dir in ["observe", "observe_buildings", "observe_land", "observe_lots", "observe_streets"] {
            collect_rs_toml(&root.join("crates").join(crate_dir).join("src"), &["rs"], &mut consumer_text);
        }
        collect_rs_toml(&root.join("defs/concepts"), &["toml"], &mut consumer_text);
        collect_rs_toml(&root.join("crates/sources/src"), &["rs"], &mut consumer_text);
        if let Ok(fusion) = std::fs::read_to_string(root.join("defs/fusion.toml")) {
            consumer_text.push_str(&fusion);
        }

        for (kind, ks) in &schema.kinds {
            assert!(produced_kinds.contains(kind), "area_schema.kinds.{kind} has no active producer");
            assert!(contains_attr_usage(&consumer_text, kind), "area_schema kind {kind} has no consumer reference");
            for attr in &ks.attrs {
                assert!(contains_attr_usage(&consumer_text, attr), "wired ({kind}, {attr}) is not referenced by Stage 1 consumer code");
            }
        }

        for entry in std::fs::read_dir(root.join("defs/concepts")).unwrap().flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let val: toml::Value = toml::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
            let check_raster = |r: &str| {
                assert!(produced_rasters.contains(r), "{} expects raster {r:?} which has no active producer", p.display());
            };
            if let Some(r) = val.get("raster").and_then(|x| x.as_str()) {
                check_raster(r);
            }
            if let Some(layers) = val.get("layer").and_then(|x| x.as_array()) {
                for l in layers {
                    if let Some(r) = l.get("raster").and_then(|x| x.as_str()) {
                        check_raster(r);
                    }
                }
            }
            if let Some(tbl) = val.as_table() {
                for (k, v) in tbl {
                    if let Some(sub) = v.as_table() {
                        if let Some(r) = sub.get("raster").and_then(|x| x.as_str()) {
                            check_raster(r);
                        }
                    }
                    if matches!(k.as_str(), "facade_kind" | "parcel_kind") {
                        if let Some(kind_name) = v.as_str() {
                            assert!(produced_kinds.contains(kind_name), "{} expects {k}={kind_name:?} which has no active producer", p.display());
                        }
                    }
                }
            }
        }

        let walls_def = std::fs::read_to_string(root.join("defs/concepts/walls.toml")).unwrap();
        assert!(!walls_def.contains("building_model"), "walls.toml must not reference unwired building_model");
        assert!(produced_kinds.contains("facade"));
        assert!(produced_rasters.contains("owl_ortho"));
    }
}
