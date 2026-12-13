//! The user's rules on the viewer's sources: no geography-locked logic and no magic numbers (every
//! value the viewer uses is in defs/viewer.toml). Same scanner as crates/mapmaker/tests/no_geo_logic.rs.

#[path = "../../mapmaker/tests/geo_scan/mod.rs"]
mod geo_scan;

use geo_scan::{geo_words, root, scan_file, stale, walk, Allow, Scan};

/// Literals that are not values of the world. Each entry: file, literal, text on its line, and why.
const ALLOW: &[Allow] = &[
    // unit and format conversions: fixed by definition
    ("viewer/src/app.rs", "360.0", "rem_euclid(360.0)", "degrees in a turn"),
    ("viewer/src/main.rs", "360.0", "rem_euclid(360.0)", "degrees in a turn"),
    ("viewer/src/cfg.rs", "255.0", "v as f32 / 255.0", "the largest 8-bit channel value"),
    ("viewer/src/main.rs", "255", "row[k + 2], 255]", "opaque alpha in an 8-bit RGBA image"),
    // the sRGB transfer function (IEC 61966-2-1): a standard's formula, not a value to tune
    ("viewer/src/cfg.rs", "0.04045", "s <= 0.04045", "sRGB to linear, IEC 61966-2-1"),
    ("viewer/src/cfg.rs", "12.92", "s / 12.92", "sRGB to linear, IEC 61966-2-1"),
    ("viewer/src/cfg.rs", "0.055", "(s + 0.055)", "sRGB to linear, IEC 61966-2-1"),
    ("viewer/src/cfg.rs", "1.055", "/ 1.055)", "sRGB to linear, IEC 61966-2-1"),
    ("viewer/src/cfg.rs", "2.4", "powf(2.4)", "sRGB to linear, IEC 61966-2-1"),
    // geometry formulas and numerical guards
    ("viewer/src/gpu.rs", "0.99", "s[2].abs() < 0.99", "sun view: another up vector when the sun is near the zenith (a look-at guard)"),
    ("viewer/src/mesh.rs", "4.0", "4.0 * area / per", "hydraulic width of a courtyard ring: 4 x area / perimeter"),
    ("viewer/src/mesh/fence.rs", "0.25", "> pitch * 0.25)", "drawing guard: no extra end post where a regular post already stands within a quarter pitch of the run's end"),
];

#[test]
fn viewer_has_no_geography_locked_logic_and_no_magic_numbers() {
    let root = root();
    let geo = geo_words();
    let mut files = vec![];
    walk(&root.join("crates/viewer/src"), "rs", &mut files);
    let mut violations = vec![];
    for p in &files {
        violations.extend(scan_file(p, &Scan { geo: &geo, numbers: true, allow: ALLOW }));
    }
    violations.extend(stale(ALLOW, &files));
    assert!(violations.is_empty(), "{} violation(s) of the no-geography / no-magic-number rules:\n{}", violations.len(), violations.join("\n"));
}
