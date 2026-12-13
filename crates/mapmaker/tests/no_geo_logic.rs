//! The user's rules, checked on the sources: no geography-locked logic (no country switches, no
//! city or region names, no country codes, no coordinates in code) anywhere in mapmaker or tools/;
//! no magic numbers in concept code (crates/mapmaker/src/concepts): every value a concept uses is
//! in defs/concepts/*.toml with a comment saying where it comes from. Port of the idea of the
//! earlier mapgen test crates/mapgen/tests/no_geo_logic.rs. The scanner is tests/geo_scan.

mod geo_scan;

use geo_scan::{geo_words, root, scan_file, stale, walk, Allow, Scan};

/// Literals in concept code that are not values of the world. Each entry: file, literal, text on
/// its line, and why it is allowed. Keep this short: a new entry needs a reason a reviewer accepts.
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
];

#[test]
fn no_geography_locked_logic_and_no_magic_numbers_in_concepts() {
    let root = root();
    let geo = geo_words();
    let mut violations = vec![];
    let mut concepts = vec![];
    walk(&root.join("crates/mapmaker/src/concepts"), "rs", &mut concepts);
    let mut rest = vec![];
    for d in ["core", "sources", "verify", "render"] {
        walk(&root.join("crates/mapmaker/src").join(d), "rs", &mut rest);
    }
    rest.push(root.join("crates/mapmaker/src/main.rs"));
    let mut tools = vec![];
    walk(&root.join("tools"), "py", &mut tools);
    for p in &concepts {
        violations.extend(scan_file(p, &Scan { geo: &geo, numbers: true, allow: ALLOW }));
    }
    for p in rest.iter().chain(&tools) {
        violations.extend(scan_file(p, &Scan { geo: &geo, numbers: false, allow: ALLOW }));
    }
    violations.extend(stale(ALLOW, &concepts));
    assert!(violations.is_empty(), "{} violation(s) of the no-geography / no-magic-number rules:\n{}", violations.len(), violations.join("\n"));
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
