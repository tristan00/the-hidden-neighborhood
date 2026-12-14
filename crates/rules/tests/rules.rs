//! The user's rules, checked on every source file in the workspace:
//! - no geography-dependent logic (country switches, region names, country codes, coordinates) in
//!   any crate or in tools/;
//! - no magic numbers in any crate: every value lives in defs/ with where it comes from;
//! - size limits: a crate at most CRATE_LINES lines of code, a file at most FILE_LINES. A crate or
//!   file at its limit is redesigned (split by concept), never given a higher limit.
//! The scanner is this crate's lib.

use rules::{geo_words, root, scan_file, stale, walk, Allow, Scan};
use std::path::PathBuf;

/// A crate in the tens of thousands of lines means the design is wrong.
const CRATE_LINES: usize = 10_000;
/// One file is one idea that can be read whole.
const FILE_LINES: usize = 800;

/// Literals that are not values of the world. Each entry: file, literal, text on its line, and why
/// it is allowed. Keep this short: a new entry needs a reason a reviewer accepts.
const ALLOW: &[Allow] = &[
    // unit and format conversions: fixed by definition, nothing to measure
    ("concepts/aerial_cover.rs", "3.0", "b(\"blue\")?) / 3.0", "luma: the mean of the three colour channels"),
    ("concepts/marking.rs", "3.0", "c[2]) / 3.0", "brightness: the mean of the three colour channels"),
    ("concepts/building_check.rs", "100.0", "* 100.0", "shares written as percentages in a ledger message"),
    ("concepts/roof_lidar.rs", "360.0", "rem_euclid(360.0)", "degrees in a turn (compass bearing 0-360)"),
    // numerical guards, not values
    ("concepts/marking.rs", "1e-9", "m.max(1e-9)", "guard against division by a zero mean"),
    // not fixed here: tree.rs is being edited on another branch (reported)
    ("concepts/tree.rs", "1000.0", "(v * 1000.0) as i64", "NOT FIXED: orders heights by millimetres; f64::total_cmp would need no constant"),
    ("concepts/tree.rs", "12", "u.iter().take(12)", "NOT FIXED: examples listed in a ledger gap; core::ledger::examples (defs/ledger.toml) does this"),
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
    ("render_buildings/src/roof.rs", "4.0", "4.0 * area / per", "hydraulic width of a courtyard ring: 4 x area / perimeter"),
    ("viewer/src/mesh/fence.rs", "0.25", "> pitch * 0.25)", "drawing guard: no extra end post where a regular post already stands within a quarter pitch of the run's end"),
];

/// every Rust and shader source under crates/<name>/src, by crate
fn crates() -> Vec<(String, Vec<PathBuf>)> {
    let root = root();
    let mut out = vec![];
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root.join("crates")).unwrap().flatten().map(|e| e.path()).filter(|p| p.join("Cargo.toml").exists()).collect();
    dirs.sort();
    for d in dirs {
        let mut files = vec![];
        for ext in ["rs", "wgsl", "wesl"] {
            walk(&d.join("src"), ext, &mut files);
        }
        out.push((d.file_name().unwrap().to_string_lossy().into_owned(), files));
    }
    out
}

#[test]
fn no_geography_dependent_logic_and_no_magic_numbers() {
    let geo = geo_words();
    let mut violations = vec![];
    let mut code = vec![];
    for (_, files) in crates() {
        code.extend(files.into_iter().filter(|p| p.extension().is_some_and(|e| e == "rs")));
    }
    let mut tools = vec![];
    walk(&root().join("tools"), "py", &mut tools);
    for p in &code {
        violations.extend(scan_file(p, &Scan { geo: &geo, numbers: true, allow: ALLOW }));
    }
    for p in &tools {
        violations.extend(scan_file(p, &Scan { geo: &geo, numbers: false, allow: ALLOW }));
    }
    violations.extend(stale(ALLOW, &code));
    assert!(violations.is_empty(), "{} violation(s) of the no-geography / no-magic-number rules:\n{}", violations.len(), violations.join("\n"));
}

#[test]
fn crates_and_files_stay_small() {
    let root = root();
    let mut over = vec![];
    for (name, files) in crates() {
        let mut total = 0;
        for p in &files {
            let n = std::fs::read_to_string(p).unwrap().lines().count();
            total += n;
            if n > FILE_LINES {
                over.push(format!("{}: {n} lines (limit {FILE_LINES})", p.strip_prefix(&root).unwrap().display()));
            }
        }
        if total > CRATE_LINES {
            over.push(format!("crate {name}: {total} lines (limit {CRATE_LINES})"));
        }
    }
    assert!(over.is_empty(), "over the size limits; redesign, do not raise the limit:\n{}", over.join("\n"));
}

/// The scanner itself: each kind of violation is caught, and comments, docs and defs-driven code are not.
#[test]
fn the_scanner_catches_what_it_should() {
    use std::io::Write;
    let geo = geo_words();
    let dir = std::env::temp_dir().join(format!("no_geo_logic_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let check = |name: &str, src: &str, numbers: bool| -> Vec<String> {
        let p = dir.join(name);
        std::fs::File::create(&p).unwrap().write_all(src.as_bytes()).unwrap();
        scan_file(&p, &Scan { geo: &geo, numbers, allow: &[] })
    };
    let bad_rs = [
        "let w = if p.country == \"France\" { a } else { b };",
        "if c == \"US\" { }",
        "match p.region.as_str() { _ => {} }",
        "fn in_us() {}",
        "if \"FRA\" == place.country { }",
        "let ohio_width = w;",
        "let centre = (40.0491, -83.0182);",
        "let x = s * 1.5;",
        "const W: f64 = 0.3;",
    ];
    for b in bad_rs {
        assert!(!check("bad.rs", b, true).is_empty(), "not caught: {b}");
    }
    let good_rs = [
        "// in France the kerb is 0.15 m high (comment)",
        "/// doc: Columbus, Ohio 40.049",
        "let v = if m.countries.iter().any(|x| x == c) { a[0] } else { a[1] * 0.5 };",
        "let n = [0f64; 3]; let m = v.0 + v.1; for i in 0..=4 {}",
        "let s = r#\"no place here\"#; let c = 'x';",
        "#[cfg(test)]\nmod t { const X: f64 = 0.3; }",
        "for (lot, region) in regions { let l = match stated_levels { _ => 0 }; }",
        "w.ledger.gap(\"colours stated in a form not read\", s);",
        "pub type Pt = [f64; 2];",
    ];
    for g in good_rs {
        assert!(check("good.rs", g, true).is_empty(), "false alarm: {g}: {:?}", check("good.rs", g, true));
    }
    let bad_py = ["na = {\"United States\", \"Canada\"}", "if s[\"country\"] in na: pass", "x = 'Sacramento'"];
    for b in bad_py {
        assert!(!check("bad.py", b, false).is_empty(), "not caught: {b}");
    }
    let good_py = [
        "# France and Canada\nx = 1",
        "for region in regions: pass",
        "if \"admin1_field\" not in u: pass",
        "if str(rec[u[\"admin1_field\"]]) in u[\"admin1_values\"]: pass",
        "\"\"\"docs: Ohio\"\"\"\ny = d[\"country\"][code][\"name\"]",
    ];
    for g in good_py {
        assert!(check("good.py", g, false).is_empty(), "false alarm: {g}: {:?}", check("good.py", g, false));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
