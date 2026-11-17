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
    // Six places: the two North American / two continental ones share a species region.
    assert!(regions.len() >= 4, "regions: {regions:?}");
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

fn species_db() -> sim::species::SpeciesDb {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/data/species.ron")).unwrap();
    sim::species::SpeciesDb::load(&text).unwrap()
}

#[test]
fn every_map_region_is_defined_in_species_ron() {
    let db = species_db();
    for p in presets::PRESETS {
        let m = load_bundled(p.name).unwrap();
        assert!(db.has_region(&m.region), "{}: region '{}' is not in species.ron", p.name, m.region);
        assert!(db.eligible(&m.region).is_ok());
    }
    // The coordinate -> region function only ever returns defined codes, and covers all seven.
    let mut seen = BTreeSet::new();
    for lat in (-60..=70).step_by(2) {
        for lon in (-180..=180).step_by(3) {
            let c = mapgen::region::region_code(lat as f64, lon as f64);
            assert!(db.has_region(c), "region_code({lat},{lon}) = '{c}'");
            seen.insert(c);
        }
    }
    for c in mapgen::region::REGION_CODES {
        assert!(db.has_region(c));
        assert!(seen.contains(c), "{c} is never produced");
    }
    assert_eq!(db.regions.len(), mapgen::region::REGION_CODES.len());
}

#[test]
fn fill_adds_yards_bins_sheds_or_decks_drains_and_streetlights_to_every_preset() {
    use sim::map::PropKind;
    for p in presets::PRESETS {
        let m = load_bundled(p.name).unwrap();
        let has = |k: PropKind| m.props.iter().any(|q| q.kind == k);
        assert!(m.areas.iter().any(|a| a.kind == AreaKind::Yard), "{}: no yards", p.name);
        assert!(has(PropKind::Bin), "{}: no bins", p.name);
        assert!(
            has(PropKind::Deck) || m.buildings.iter().any(|b| b.kind == BuildingKind::Shed),
            "{}: no sheds or decks", p.name
        );
        assert!(has(PropKind::Drain), "{}: no drains", p.name);
        assert!(has(PropKind::Streetlamp), "{}: no streetlights", p.name);
        assert!(has(PropKind::Tree) && !m.fences.is_empty(), "{}: no trees/fences", p.name);
        // Placed things never sit in a building or water, and the fill left the spawn free.
        for q in m.props.iter().filter(|q| matches!(q.kind, PropKind::Bin | PropKind::Dumpster | PropKind::Tree | PropKind::Streetlamp | PropKind::Compost)) {
            assert!(!m.is_blocked(q.pos), "{}: {:?} at {:?} is blocked", p.name, q.kind, q.pos);
        }
        assert!(!m.is_blocked(m.spawn));
    }
}

#[test]
fn same_place_and_seed_give_identical_hash_and_other_seeds_differ() {
    for p in presets::PRESETS {
        let a = mapgen::load_bundled_seeded(p.name, 42).unwrap();
        let b = mapgen::load_bundled_seeded(p.name, 42).unwrap();
        assert_eq!(a.content_hash(), b.content_hash(), "{}", p.name);
        let c = mapgen::load_bundled_seeded(p.name, 43).unwrap();
        assert_ne!(a.content_hash(), c.content_hash(), "{}: seed has no effect", p.name);
    }
}

#[test]
fn committed_previews_exist_and_are_current() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/maps");
    for p in presets::PRESETS {
        let on_disk = std::fs::read(format!("{dir}/{}.png", p.name)).unwrap_or_else(|_| panic!("missing docs/maps/{}.png", p.name));
        let fresh = mapgen::png::preview_png(&load_bundled(p.name).unwrap());
        assert!(on_disk == fresh, "docs/maps/{}.png is stale: run `cargo run -p mapgen -- preview-all docs/maps`", p.name);
    }
}

/// Maps cropped from the bundled extracts at every audited size are valid and the right size (400 m and
/// 500 m used to fail validation: the fill left a yard corner at x = -1e-16 on the map edge).
#[test]
fn cropped_sizes_are_valid() {
    for p in presets::PRESETS {
        for size in [200.0, 300.0, 400.0, 500.0, 600.0] {
            let m = mapgen::load_bundled_sized(p.name, 1, size, std::path::Path::new("cache"))
                .unwrap_or_else(|e| panic!("{} at {size} m: {e}", p.name));
            assert_eq!((m.width, m.height), (size as f32, size as f32), "{}", p.name);
            m.validate().unwrap_or_else(|e| panic!("{} at {size} m: {e:?}", p.name));
        }
    }
}
