//! Building the traversal world at the sandbox's default map size must be quick.

use std::path::Path;
use std::time::Instant;
use traverse::World3D;

/// The sandbox default (`sandbox::DEFAULT_MAP_SIZE_M` in the client crate, which this crate cannot depend on).
const DEFAULT_MAP_SIZE_M: f64 = 800.0;

#[test]
fn default_size_matches_the_sandbox() {
    let src = include_str!("../../client/src/sandbox.rs");
    let want = format!("pub const DEFAULT_MAP_SIZE_M: f32 = {DEFAULT_MAP_SIZE_M:.1};");
    assert!(src.contains(&want), "the sandbox default map size changed: update DEFAULT_MAP_SIZE_M here ({want})");
}

#[test]
fn building_the_world_at_the_default_size_takes_under_a_second() {
    // Release builds must meet 1 s. Unoptimised test builds are several times slower and only get a sanity bound.
    let limit = if cfg!(debug_assertions) { 10.0 } else { 1.0 };
    for name in ["newyork-parkslope", "london-hackney"] {
        // Reads the committed Overpass extract in cache/; never the network.
        let map = mapgen::load_bundled_sized(name, 0x5EED_0001, DEFAULT_MAP_SIZE_M, Path::new("../../cache"))
            .unwrap_or_else(|e| panic!("{name} at {DEFAULT_MAP_SIZE_M} m: {e}"));
        assert_eq!(map.width as f64, DEFAULT_MAP_SIZE_M);
        let t0 = Instant::now();
        let w = World3D::build(&map);
        let secs = t0.elapsed().as_secs_f64();
        eprintln!("{name}: {} buildings, {} roof links, world built in {:.0} ms", map.buildings.len(), w.links().len(), secs * 1e3);
        assert!(!w.links().is_empty(), "{name}: roof links are derived");
        assert!(secs < limit, "{name}: building the world took {secs:.3} s (limit {limit} s)");
    }
}

/// The cold-load limit of the sandbox budget (`docs/sandbox/audit.md`, "Budget"): process start to frame 5 in
/// under 10 s. The whole map build (import, fill, passages, routes) plus the traversal world is only part of
/// that load, so it must fit in it by itself; the audit measured 6.2 s for the whole load before routes.
const AUDIT_LOAD_LIMIT_S: f64 = 10.0;

#[test]
fn map_plus_traversal_build_at_the_default_size_fits_the_audit_load_limit() {
    // Release builds must meet the limit. Unoptimised test builds are several times slower: sanity bound only.
    let limit = if cfg!(debug_assertions) { 10.0 * AUDIT_LOAD_LIMIT_S } else { AUDIT_LOAD_LIMIT_S };
    for name in ["newyork-parkslope", "london-hackney"] {
        let t0 = Instant::now();
        let map = mapgen::load_bundled_sized(name, 0x5EED_0001, DEFAULT_MAP_SIZE_M, Path::new("../../cache")).unwrap();
        let t_map = t0.elapsed().as_secs_f64();
        let t1 = Instant::now();
        let w = World3D::build(&map);
        let (t_world, total) = (t1.elapsed().as_secs_f64(), t0.elapsed().as_secs_f64());
        eprintln!(
            "{name}: map {t_map:.2} s + traversal world {t_world:.2} s = {total:.2} s ({} openings, {} pipes, {} roof links)",
            map.openings.len(),
            map.drainpipes.len(),
            w.links().len()
        );
        assert!(!map.openings.is_empty() && !map.drainpipes.is_empty(), "{name}: routes were generated");
        assert!(total < limit, "{name}: map plus traversal build took {total:.2} s (limit {limit} s)");
    }
}
