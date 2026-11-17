//! Generated maps are full of routes: every garden and house is reachable by some roster individual, every
//! garden has two or more entrances, and the same seed gives the same features.

mod common;

use mapgen::features::{yard_entrances, MIN_ENTRANCES};
use mapgen::{fill::DEFAULT_SEED, load_bundled_seeded, map_for_latlon, presets};
use sim::map::{AreaKind, MapData};
use std::path::Path;
use traverse::{coverage, roster, Traits};

/// A fetched place whose Overpass answer is committed in `cache/` (never the network).
const FIXTURE: (f64, f64) = (37.2871, -121.9449);

fn roster_traits() -> Vec<Traits> {
    roster().iter().map(|i| common::traits_of(&i.name)).collect()
}

fn maps() -> Vec<(String, MapData)> {
    let mut out: Vec<(String, MapData)> = presets::PRESETS.iter().map(|p| (p.name.to_string(), load_bundled_seeded(p.name, DEFAULT_SEED).unwrap())).collect();
    let fixture = map_for_latlon(FIXTURE.0, FIXTURE.1, Path::new("../../cache")).expect("cached fixture loads");
    out.push(("fetched-place fixture".to_string(), fixture));
    out
}

#[test]
fn every_garden_and_house_is_reachable_and_every_garden_has_two_entrances() {
    let who = roster_traits();
    for (name, map) in maps() {
        let cov = coverage(&map, &who);
        let (gardens, houses) = (cov.gardens.len(), cov.houses.len());
        eprintln!("{name}: {gardens} gardens, {houses} houses, per individual (cells, gardens, houses): {:?}", cov.per_individual);
        assert!(gardens > 0 && houses > 0, "{name}: no gardens or houses to test");
        assert!(cov.unreached_gardens().is_empty(), "{name}: gardens no roster individual reaches: {:?}", cov.unreached_gardens());
        assert!(cov.unreached_houses().is_empty(), "{name}: houses no roster individual reaches: {:?}", cov.unreached_houses());
        let mut m = map.clone();
        m.build_index();
        let few: Vec<(usize, usize)> = (0..m.areas.len())
            .filter(|&i| m.areas[i].kind == AreaKind::Yard)
            .map(|i| (i, yard_entrances(&m, i)))
            .filter(|&(_, n)| n < MIN_ENTRANCES)
            .collect();
        assert!(few.is_empty(), "{name}: gardens with fewer than {MIN_ENTRANCES} entrances (area, count): {few:?}");
    }
}

#[test]
fn the_same_seed_gives_the_same_features_and_another_seed_different_ones() {
    let features = |m: &MapData| (m.openings.clone(), m.drainpipes.clone(), m.trees.clone(), m.roof_links.clone());
    let name = "london-hackney";
    let (a, b) = (load_bundled_seeded(name, 11).unwrap(), load_bundled_seeded(name, 11).unwrap());
    let c = load_bundled_seeded(name, 12).unwrap();
    assert!(!a.openings.is_empty() && !a.drainpipes.is_empty() && !a.trees.is_empty() && !a.roof_links.is_empty(), "the map has features");
    assert_eq!(features(&a), features(&b), "same seed, same features");
    assert_eq!(a.content_hash(), b.content_hash());
    assert_ne!(features(&a), features(&c), "another seed, other features");
    assert_ne!(a.openings, c.openings);
}
