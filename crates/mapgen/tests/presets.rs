//! Offline tests: every bundled extract builds a valid `MapData` with buildings and streets,
//! and building the same place twice gives an identical map hash. No network is used.

use mapgen::{build_from_overpass_json, fetch, load_bundled, presets, OSM_ATTRIBUTION};
use sim::map::{AreaKind, BuildingKind};
use std::collections::BTreeSet;

#[test]
fn at_least_five_presets_in_different_regions() {
    assert!(presets::PRESETS.len() >= 5);
    let regions: BTreeSet<String> =
        presets::PRESETS.iter().map(|p| load_bundled(p.name).unwrap().region).collect();
    assert!(regions.len() >= 5, "regions: {regions:?}");
    assert!(!regions.contains("ZZ"));
}

#[test]
fn every_bundled_extract_builds_a_map_with_buildings_and_streets() {
    for p in presets::PRESETS {
        let m = load_bundled(p.name).unwrap_or_else(|e| panic!("{}: {e}", p.name));
        m.validate().unwrap_or_else(|e| panic!("{}: {e:?}", p.name));
        assert_eq!(m.name, p.name);
        assert_eq!((m.width, m.height), (600.0, 600.0));
        assert!(m.buildings.len() >= 100, "{}: only {} buildings", p.name, m.buildings.len());
        assert!(m.roads.len() >= 10, "{}: only {} roads", p.name, m.roads.len());
        assert!(!m.paths.is_empty(), "{}: no footpaths", p.name);
        assert!(m.attribution.contains("OpenStreetMap") && m.attribution.contains("ODbL"));
        assert!(!m.region.is_empty());
        // Residential kinds are classified, not everything "Other".
        let residential = m
            .buildings
            .iter()
            .filter(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments))
            .count();
        assert!(residential * 2 > m.buildings.len(), "{}: only {residential} residential", p.name);
        assert!(!m.is_blocked(m.spawn));
    }
}

#[test]
fn presets_cover_each_feature_class_somewhere() {
    let maps: Vec<_> = presets::PRESETS.iter().map(|p| load_bundled(p.name).unwrap()).collect();
    assert!(maps.iter().any(|m| !m.alleys.is_empty()), "no alleys in any preset");
    assert!(maps.iter().any(|m| !m.railways.is_empty()), "no railways in any preset");
    assert!(maps.iter().any(|m| m.areas.iter().any(|a| a.kind == AreaKind::Park)), "no parks");
    assert!(maps.iter().any(|m| m.areas.iter().any(|a| a.kind == AreaKind::Water)), "no water");
    for kind in [BuildingKind::House, BuildingKind::Apartments, BuildingKind::Shop] {
        assert!(maps.iter().any(|m| m.buildings.iter().any(|b| b.kind == kind)), "no {kind:?}");
    }
}

#[test]
fn same_place_gives_identical_map_hash() {
    for p in presets::PRESETS {
        let a = load_bundled(p.name).unwrap();
        let b = load_bundled(p.name).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.content_hash(), b.content_hash(), "{}", p.name);
    }
    let hashes: BTreeSet<u64> =
        presets::PRESETS.iter().map(|p| load_bundled(p.name).unwrap().content_hash()).collect();
    assert_eq!(hashes.len(), presets::PRESETS.len(), "different places must hash differently");
}

#[test]
fn cached_latlon_path_is_offline_and_matches_bundled() {
    // A cache hit must not touch the network and must give the same hash as the bundled build.
    let p = &presets::PRESETS[0];
    let dir = std::env::temp_dir().join("mapgen-itest-cache");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(fetch::cache_path(&dir, p.lat, p.lon), p.data).unwrap();
    let from_cache = mapgen::map_for_latlon(p.lat, p.lon, &dir).unwrap();
    let (bundled, _) = build_from_overpass_json(&from_cache.name, p.lat, p.lon, p.data).unwrap();
    assert_eq!(from_cache.content_hash(), bundled.content_hash());
    assert_eq!(from_cache.attribution, OSM_ATTRIBUTION);
}

#[test]
fn attribution_file_credits_osm_under_odbl() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../ATTRIBUTION.md")).unwrap();
    assert!(text.contains("OpenStreetMap contributors"));
    assert!(text.contains("ODbL"));
    assert!(text.contains("openstreetmap.org/copyright"));
}
