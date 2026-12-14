<<<<<<< HEAD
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
    ("observe_land/src/aerial_cover.rs", "3.0", "b(\"blue\")?) / 3.0", "luma: the mean of the three colour channels"),
    ("observe_streets/src/marking.rs", "3.0", "c[2]) / 3.0", "brightness: the mean of the three colour channels"),
    ("observe_buildings/src/building_check.rs", "100.0", "* 100.0", "shares written as percentages in a ledger message"),
    // numerical guards, not values
    ("observe_streets/src/marking.rs", "1e-9", "m.max(1e-9)", "guard against division by a zero mean"),
    // not fixed here: tree.rs is being edited on another branch (reported)
    ("observe_land/src/tree.rs", "1000.0", "(v * 1000.0) as i64", "NOT FIXED: orders heights by millimetres; f64::total_cmp would need no constant"),
    ("observe_land/src/tree.rs", "12", "u.iter().take(12)", "NOT FIXED: examples listed in a ledger gap; core::ledger::examples (defs/ledger.toml) does this"),
    // unit and format conversions: fixed by definition
    // the sRGB transfer function (IEC 61966-2-1): a standard's formula, not a value to tune
    // geometry formulas and numerical guards
    // units and conventions fixed by definition (map/src/units.rs): one named constant each
    ("map/src/units.rs", "360.0", "const DEG_TURN", "degrees in a turn (SI Brochure table 8)"),
    ("map/src/units.rs", "180.0", "const DEG_HALF_TURN", "degrees in half a turn (SI Brochure table 8)"),
    ("map/src/units.rs", "90.0", "const DEG_RIGHT", "degrees in a right angle (SI Brochure table 8)"),
    ("map/src/units.rs", "60.0", "const MIN_PER_HOUR", "minutes in an hour (SI Brochure table 8)"),
    ("map/src/units.rs", "24.0", "const HOURS_PER_DAY", "hours in a day (SI Brochure table 8)"),
    ("map/src/units.rs", "12.0", "const NOON_HOUR", "noon on the 24-hour clock (ISO 8601-1)"),
    ("map/src/units.rs", "86400000.0", "const MS_PER_DAY", "milliseconds in a day (SI Brochure table 8)"),
    ("map/src/units.rs", "16", "const HEX_RADIX", "hexadecimal notation is base sixteen"),
    ("map/src/units.rs", "540.0", "(a - b + 540.0)", "formula: a turn and a half lifts a bearing difference above zero before it is folded to -180..180"),
    ("map/src/units.rs", "10.0", "10f64.powi(decimals)", "decimal notation is base ten: 10^decimals moves that many decimal places"),
    ("map/src/colour.rs", "17", "const SHORT_HEX", "CSS Color 4, 5.2: a 3-digit hex colour doubles each digit (x 0x11)"),
    // the proleptic Gregorian calendar (ISO 8601-1) and Hinnant's civil_from_days (map/src/calendar.rs)
    ("map/src/calendar.rs", "*", "(y % 4 == 0 && y % 100 != 0) || y % 400 == 0", "the Gregorian leap-year rule"),
    ("map/src/calendar.rs", "*", "const COMMON_MONTH_DAYS", "days in the months of a common Gregorian year"),
    ("map/src/calendar.rs", "719468", "let z = days + 719_468;", "Hinnant civil_from_days: days from 0000-03-01 to 1970-01-01"),
    ("map/src/calendar.rs", "146097", "let era = z.div_euclid(146_097);", "Hinnant civil_from_days: days in a 400-year era"),
    ("map/src/calendar.rs", "146097", "let doe = z - era * 146_097;", "Hinnant civil_from_days: days in a 400-year era"),
    ("map/src/calendar.rs", "*", "let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;", "Hinnant civil_from_days: year of the era"),
    ("map/src/calendar.rs", "*", "let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);", "Hinnant civil_from_days: day of the March-based year"),
    ("map/src/calendar.rs", "*", "let mp = (5 * doy + 2) / 153;", "Hinnant civil_from_days: March-based month"),
    ("map/src/calendar.rs", "*", "yoe + era * 400 + if mp < 10 { 0 } else { 1 }", "Hinnant civil_from_days: January and February belong to the next civil year"),
    // published formulas whose coefficients are in defs/
    ("render/src/light/sky.rs", "*", "let (x, y) = (3.0 * u / (2.0 * u - 8.0 * v + 4.0), 2.0 * v / (2.0 * u - 8.0 * v + 4.0));", "CIE 15:2004 eq. 7.5: chromaticity x, y from the CIE 1960 u, v of the Planckian locus"),
    ("render/src/material/noise.rs", "*", "const LOWBIAS32: (u32, u32, u32, u32, u32) = (16, 0x7feb_352d, 15, 0x846c_a68b, 16);", "the lowbias32 integer hash (C. Wellons, hash-prospector): its published shifts and multipliers"),
    ("map/src/sun.rs", "5", "eqtime: [f64; 5],", "NOAA solar position: the equation of time has five terms (defs/sun.toml)"),
    ("map/src/sun.rs", "7", "decl: [f64; 7],", "NOAA solar position: the declination has seven terms (defs/sun.toml)"),
    ("map/src/sun.rs", "*", "let decl = c[0] + c[1] * g.cos()", "NOAA solar position: declination series to the third harmonic"),
    ("map/src/proj.rs", "4.0", "let mlat = g.lat[0]", "metres per degree of latitude: series in cos 2phi and cos 4phi (defs/geodesy.toml)"),
    ("map/src/proj.rs", "*", "let mlon = g.lon[0]", "metres per degree of longitude: series in cos phi, cos 3phi, cos 5phi (defs/geodesy.toml)"),
    ("verify/src/photos/pose.rs", "4.0", "let disc = (tr * tr / 4.0 - det)", "eigenvalues of a 2x2 matrix: tr/2 +- sqrt(tr^2/4 - det)"),
    // means of the three colour channels
    ("observe/src/register.rs", "3.0", "b(\"blue\")?) / 3.0", "luma: the mean of the three colour channels"),
    ("sources/src/tiles.rs", "3.0", "p[2] as f64) / 3.0", "luma: the mean of the three colour channels"),
    // numerical guards
    ("map/src/grid.rs", "1e20", "let inf = 1e20;", "guard: a finite stand-in for infinity in the Felzenszwalb-Huttenlocher distance transform"),
    ("sources/src/arcgis.rs", "1e-6", "map::gx::dist(*a, *b) < 1e-6", "guard: records at the same spot, up to float rounding"),
    ("sources/src/wms.rs", "1e-6", "(*x as f64 - nd).abs() < 1e-6", "guard: a value equal to the stated no-data value, up to float rounding"),
    ("sources/src/countries.rs", "0.01", ".cos().max(0.01)", "guard against division by cos(latitude) = 0 at the poles"),
    // geodesy and EPSG
    ("sources/src/countries.rs", "*", "const M_PER_DEG", "mean earth radius R1 of GRS 80 / WGS 84 (Moritz 1980), and degrees in half a turn"),
    ("sources/src/gml/reproject.rs", "4326", "const WGS84", "EPSG code of WGS 84 longitude/latitude"),
    ("sources/src/gml/reproject.rs", "16", "const BOX_RING_COORDS", "a box sent as its 4 corners and 4 edge midpoints, x and y each"),
    ("sources/src/ept.rs", "6", "type Cube = [f64; 6];", "EPT spec: ept.json bounds are 6 numbers"),
    // HTTP (RFC 9110) and FNV-1a
    ("sources/src/net.rs", "404", "const NOT_FOUND", "HTTP status 404 (RFC 9110, 15.5.5)"),
    ("sources/src/net.rs", "206", "const PARTIAL_CONTENT", "HTTP status 206 (RFC 9110, 15.3.7)"),
    ("sources/src/net.rs", "400", "const CLIENT_ERRORS", "HTTP 4xx class (RFC 9110, 15.5)"),
    ("sources/src/net.rs", "0xcbf29ce484222325", "const FNV_OFFSET", "FNV-1a 64-bit offset basis"),
    ("sources/src/net.rs", "0x100000001b3", "const FNV_PRIME", "FNV-1a 64-bit prime"),
    ("game/src/rng.rs", "0x9e3779b97f4a7c15", "const GAMMA", "SplitMix64 increment (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "0xbf58476d1ce4e5b9", "const MIX1", "SplitMix64 output mix multiplier (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "0x94d049bb133111eb", "const MIX2", "SplitMix64 output mix multiplier (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "30", "const SHIFT1", "SplitMix64 output mix shift (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "27", "const SHIFT2", "SplitMix64 output mix shift (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "31", "const SHIFT3", "SplitMix64 output mix shift (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "0xcbf29ce484222325", "const FNV_OFFSET", "FNV-1a 64-bit offset basis"),
    ("game/src/rng.rs", "0x0100000001b3", "const FNV_PRIME", "FNV-1a 64-bit prime"),
    ("game/src/plan.rs", "4", "const YEAR_DIGITS", "ISO 8601-1: a calendar date starts with a four-digit year"),
    ("game/src/body.rs", "100.0", "const CM", "centimetres in a metre (SI)"),
    ("game/src/wildlife/mod.rs", "10000.0", "const M2_PER_HA", "square metres in a hectare (SI Brochure table 8)"),
    // the protobuf wire format (protobuf.dev, "Encoding")
    ("sources/src/protobuf.rs", "0x7f", "const VARINT_PAYLOAD", "protobuf varint: 7 payload bits a byte"),
    ("sources/src/protobuf.rs", "0x80", "const VARINT_MORE", "protobuf varint: continuation bit"),
    ("sources/src/protobuf.rs", "7", "const VARINT_BITS", "protobuf varint: payload bits a byte"),
    ("sources/src/protobuf.rs", "7", "const WIRE_TYPE_MASK", "protobuf key: low 3 bits are the wire type"),
    ("sources/src/protobuf.rs", "5", "const I32", "protobuf wire type I32"),
    // Mapbox Vector Tile Specification 2.1
    ("sources/src/mvt.rs", "5", "const LAYER_EXTENT", "MVT 2.1 Layer.extent field number"),
    ("sources/src/mvt.rs", "4096", "const DEFAULT_EXTENT", "MVT 2.1 default Layer.extent"),
    ("sources/src/mvt.rs", "5", "const VALUE_UINT", "MVT 2.1 Value.uint_value field number"),
    ("sources/src/mvt.rs", "6", "const VALUE_SINT", "MVT 2.1 Value.sint_value field number"),
    ("sources/src/mvt.rs", "7", "const VALUE_BOOL", "MVT 2.1 Value.bool_value field number"),
    ("sources/src/mvt.rs", "7", "const CLOSE_PATH", "MVT 2.1, 4.3.3: ClosePath command id"),
    ("sources/src/mvt.rs", "7", "const COMMAND_ID_MASK", "MVT 2.1, 4.3.1: low 3 bits of a command integer are its id"),
    // PMTiles Version 3 Specification, section 3 (header)
    ("sources/src/pmtiles.rs", "127", "pub const LEN: usize = 127;", "PMTiles v3 header length"),
    ("sources/src/pmtiles.rs", "8", "const U64_FIELDS_AT", "PMTiles v3: u64 fields follow the 7-byte magic and the version byte"),
    ("sources/src/pmtiles.rs", "6", "const DATA_OFFSET", "PMTiles v3: tile data offset is the 7th u64 field"),
    ("sources/src/pmtiles.rs", "97", "const INTERNAL_COMPRESSION_AT", "PMTiles v3 header byte 97"),
    ("sources/src/pmtiles.rs", "98", "const TILE_COMPRESSION_AT", "PMTiles v3 header byte 98"),
    ("sources/src/pmtiles.rs", "99", "const TILE_TYPE_AT", "PMTiles v3 header byte 99"),
    // TIFF 6.0, BigTIFF and GeoTIFF 1.0 (sources/src/strip_tiff.rs, mod spec)
    ("sources/src/strip_tiff.rs", "43", "const BIGTIFF_VERSION", "BigTIFF header version"),
    ("sources/src/strip_tiff.rs", "*", "pub const CLASSIC: Layout", "TIFF 6.0 section 2: header and directory entry layout"),
    ("sources/src/strip_tiff.rs", "*", "pub const BIG: Layout", "BigTIFF: header and directory entry layout"),
    ("sources/src/strip_tiff.rs", "*", "const TYPE_BYTES", "TIFF 6.0 section 2 and BigTIFF: bytes per value of each field type"),
    ("sources/src/strip_tiff.rs", "12", "const DOUBLE", "TIFF 6.0 field type DOUBLE"),
    ("sources/src/strip_tiff.rs", "256", "const IMAGE_WIDTH", "TIFF tag ImageWidth"),
    ("sources/src/strip_tiff.rs", "257", "const IMAGE_LENGTH", "TIFF tag ImageLength"),
    ("sources/src/strip_tiff.rs", "258", "const BITS_PER_SAMPLE", "TIFF tag BitsPerSample"),
    ("sources/src/strip_tiff.rs", "259", "const COMPRESSION", "TIFF tag Compression"),
    ("sources/src/strip_tiff.rs", "273", "const STRIP_OFFSETS", "TIFF tag StripOffsets"),
    ("sources/src/strip_tiff.rs", "278", "const ROWS_PER_STRIP", "TIFF tag RowsPerStrip"),
    ("sources/src/strip_tiff.rs", "279", "const STRIP_BYTE_COUNTS", "TIFF tag StripByteCounts"),
    ("sources/src/strip_tiff.rs", "317", "const PREDICTOR", "TIFF tag Predictor"),
    ("sources/src/strip_tiff.rs", "322", "const TILE_WIDTH", "TIFF tag TileWidth"),
    ("sources/src/strip_tiff.rs", "323", "const TILE_LENGTH", "TIFF tag TileLength"),
    ("sources/src/strip_tiff.rs", "324", "const TILE_OFFSETS", "TIFF tag TileOffsets"),
    ("sources/src/strip_tiff.rs", "325", "const TILE_BYTE_COUNTS", "TIFF tag TileByteCounts"),
    ("sources/src/strip_tiff.rs", "339", "const SAMPLE_FORMAT", "TIFF tag SampleFormat"),
    ("sources/src/strip_tiff.rs", "33550", "const MODEL_PIXEL_SCALE", "GeoTIFF tag ModelPixelScale"),
    ("sources/src/strip_tiff.rs", "33922", "const MODEL_TIEPOINT", "GeoTIFF tag ModelTiepoint"),
    ("sources/src/strip_tiff.rs", "34735", "const GEO_KEY_DIRECTORY", "GeoTIFF tag GeoKeyDirectory"),
    ("sources/src/strip_tiff.rs", "3072", "const PROJECTED_CRS_KEY", "GeoTIFF key ProjectedCRSGeoKey"),
    ("sources/src/strip_tiff.rs", "2048", "const GEODETIC_CRS_KEY", "GeoTIFF key GeodeticCRSGeoKey"),
    ("sources/src/strip_tiff.rs", "8", "const DEFLATE", "TIFF Compression code Deflate"),
    ("sources/src/strip_tiff.rs", "32946", "const DEFLATE_OLD", "TIFF Compression code Deflate (old)"),
    // definitions of reported statistics
    ("sources/src/lib.rs", "*", "const PERCENTILES", "the percentiles probe prints, each fixed by its label (p5, p50, p95)"),
    ("verify/src/lib.rs", "0.9", "const P90", "the 90th percentile, as the report key p90 names it"),
    ("verify/src/scores.rs", "1.5", "const WITHIN_ONE", "\"within one\" level: levels are whole numbers, so under one and a half differs by at most one"),
    // geometry formulas
    ("fill/src/facade/mod.rs", "4.0", "4.0 * a / p", "hydraulic width of a courtyard ring: 4 x area / perimeter"),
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
=======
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
    ("observe_land/src/cover/aerial_cover.rs", "3.0", "b(\"blue\")?) / 3.0", "luma: the mean of the three colour channels"),
    ("observe_streets/src/marking/mod.rs", "3.0", "c[2]) / 3.0", "brightness: the mean of the three colour channels"),
    ("observe_buildings/src/building_check.rs", "100.0", "* 100.0", "shares written as percentages in a ledger message"),
    ("observe_buildings/src/roof_lidar.rs", "360.0", "rem_euclid(360.0)", "degrees in a turn (compass bearing 0-360)"),
    // numerical guards, not values
    ("observe_streets/src/marking/lines.rs", "1e-9", "m.max(1e-9)", "guard against division by a zero mean"),
    // unit and format conversions: fixed by definition
    // the sRGB transfer function (IEC 61966-2-1): a standard's formula, not a value to tune
    // geometry formulas and numerical guards
    // units and conventions fixed by definition (map/src/units.rs): one named constant each
    ("map/src/units.rs", "360.0", "const DEG_TURN", "degrees in a turn (SI Brochure table 8)"),
    ("map/src/units.rs", "180.0", "const DEG_HALF_TURN", "degrees in half a turn (SI Brochure table 8)"),
    ("map/src/units.rs", "90.0", "const DEG_RIGHT", "degrees in a right angle (SI Brochure table 8)"),
    ("map/src/units.rs", "60.0", "const MIN_PER_HOUR", "minutes in an hour (SI Brochure table 8)"),
    ("map/src/units.rs", "24.0", "const HOURS_PER_DAY", "hours in a day (SI Brochure table 8)"),
    ("map/src/units.rs", "12.0", "const NOON_HOUR", "noon on the 24-hour clock (ISO 8601-1)"),
    ("map/src/units.rs", "86400000.0", "const MS_PER_DAY", "milliseconds in a day (SI Brochure table 8)"),
    ("map/src/units.rs", "16", "const HEX_RADIX", "hexadecimal notation is base sixteen"),
    ("map/src/units.rs", "540.0", "(a - b + 540.0)", "formula: a turn and a half lifts a bearing difference above zero before it is folded to -180..180"),
    ("map/src/units.rs", "10.0", "10f64.powi(decimals)", "decimal notation is base ten: 10^decimals moves that many decimal places"),
    ("map/src/colour.rs", "17", "const SHORT_HEX", "CSS Color 4, 5.2: a 3-digit hex colour doubles each digit (x 0x11)"),
    // the proleptic Gregorian calendar (ISO 8601-1) and Hinnant's civil_from_days (map/src/calendar.rs)
    ("map/src/calendar.rs", "*", "(y % 4 == 0 && y % 100 != 0) || y % 400 == 0", "the Gregorian leap-year rule"),
    ("map/src/calendar.rs", "*", "const COMMON_MONTH_DAYS", "days in the months of a common Gregorian year"),
    ("map/src/calendar.rs", "719468", "let z = days + 719_468;", "Hinnant civil_from_days: days from 0000-03-01 to 1970-01-01"),
    ("map/src/calendar.rs", "146097", "let era = z.div_euclid(146_097);", "Hinnant civil_from_days: days in a 400-year era"),
    ("map/src/calendar.rs", "146097", "let doe = z - era * 146_097;", "Hinnant civil_from_days: days in a 400-year era"),
    ("map/src/calendar.rs", "*", "let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;", "Hinnant civil_from_days: year of the era"),
    ("map/src/calendar.rs", "*", "let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);", "Hinnant civil_from_days: day of the March-based year"),
    ("map/src/calendar.rs", "*", "let mp = (5 * doy + 2) / 153;", "Hinnant civil_from_days: March-based month"),
    ("map/src/calendar.rs", "*", "yoe + era * 400 + if mp < 10 { 0 } else { 1 }", "Hinnant civil_from_days: January and February belong to the next civil year"),
    // published formulas whose coefficients are in defs/
    ("render/src/light/sky.rs", "*", "let (x, y) = (3.0 * u / (2.0 * u - 8.0 * v + 4.0), 2.0 * v / (2.0 * u - 8.0 * v + 4.0));", "CIE 15:2004 eq. 7.5: chromaticity x, y from the CIE 1960 u, v of the Planckian locus"),
    ("render/src/material/noise.rs", "*", "const LOWBIAS32: (u32, u32, u32, u32, u32) = (16, 0x7feb_352d, 15, 0x846c_a68b, 16);", "the lowbias32 integer hash (C. Wellons, hash-prospector): its published shifts and multipliers"),
    ("map/src/sun.rs", "5", "eqtime: [f64; 5],", "NOAA solar position: the equation of time has five terms (defs/sun.toml)"),
    ("map/src/sun.rs", "7", "decl: [f64; 7],", "NOAA solar position: the declination has seven terms (defs/sun.toml)"),
    ("map/src/sun.rs", "*", "let decl = c[0] + c[1] * g.cos()", "NOAA solar position: declination series to the third harmonic"),
    ("map/src/proj.rs", "4.0", "let mlat = g.lat[0]", "metres per degree of latitude: series in cos 2phi and cos 4phi (defs/geodesy.toml)"),
    ("map/src/proj.rs", "*", "let mlon = g.lon[0]", "metres per degree of longitude: series in cos phi, cos 3phi, cos 5phi (defs/geodesy.toml)"),
    ("verify/src/photos/pose.rs", "4.0", "let disc = (tr * tr / 4.0 - det)", "eigenvalues of a 2x2 matrix: tr/2 +- sqrt(tr^2/4 - det)"),
    // means of the three colour channels
    ("observe/src/register.rs", "3.0", "b(\"blue\")?) / 3.0", "luma: the mean of the three colour channels"),
    ("sources/src/tiles.rs", "3.0", "p[2] as f64) / 3.0", "luma: the mean of the three colour channels"),
    // numerical guards
    ("map/src/grid.rs", "1e20", "let inf = 1e20;", "guard: a finite stand-in for infinity in the Felzenszwalb-Huttenlocher distance transform"),
    ("sources/src/arcgis.rs", "1e-6", "map::gx::dist(*a, *b) < 1e-6", "guard: records at the same spot, up to float rounding"),
    ("sources/src/wms.rs", "1e-6", "(*x as f64 - nd).abs() < 1e-6", "guard: a value equal to the stated no-data value, up to float rounding"),
    ("sources/src/countries.rs", "0.01", ".cos().max(0.01)", "guard against division by cos(latitude) = 0 at the poles"),
    // geodesy and EPSG
    ("sources/src/countries.rs", "*", "const M_PER_DEG", "mean earth radius R1 of GRS 80 / WGS 84 (Moritz 1980), and degrees in half a turn"),
    ("sources/src/gml/reproject.rs", "4326", "const WGS84", "EPSG code of WGS 84 longitude/latitude"),
    ("sources/src/gml/reproject.rs", "16", "const BOX_RING_COORDS", "a box sent as its 4 corners and 4 edge midpoints, x and y each"),
    ("sources/src/ept.rs", "6", "type Cube = [f64; 6];", "EPT spec: ept.json bounds are 6 numbers"),
    // HTTP (RFC 9110) and FNV-1a
    ("sources/src/net.rs", "404", "const NOT_FOUND", "HTTP status 404 (RFC 9110, 15.5.5)"),
    ("sources/src/net.rs", "206", "const PARTIAL_CONTENT", "HTTP status 206 (RFC 9110, 15.3.7)"),
    ("sources/src/net.rs", "400", "const CLIENT_ERRORS", "HTTP 4xx class (RFC 9110, 15.5)"),
    ("sources/src/net.rs", "0xcbf29ce484222325", "const FNV_OFFSET", "FNV-1a 64-bit offset basis"),
    ("sources/src/net.rs", "0x100000001b3", "const FNV_PRIME", "FNV-1a 64-bit prime"),
    ("game/src/rng.rs", "0x9e3779b97f4a7c15", "const GAMMA", "SplitMix64 increment (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "0xbf58476d1ce4e5b9", "const MIX1", "SplitMix64 output mix multiplier (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "0x94d049bb133111eb", "const MIX2", "SplitMix64 output mix multiplier (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "30", "const SHIFT1", "SplitMix64 output mix shift (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "27", "const SHIFT2", "SplitMix64 output mix shift (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "31", "const SHIFT3", "SplitMix64 output mix shift (Steele, Lea and Flood 2014)"),
    ("game/src/rng.rs", "0xcbf29ce484222325", "const FNV_OFFSET", "FNV-1a 64-bit offset basis"),
    ("game/src/rng.rs", "0x0100000001b3", "const FNV_PRIME", "FNV-1a 64-bit prime"),
    ("game/src/plan.rs", "4", "const YEAR_DIGITS", "ISO 8601-1: a calendar date starts with a four-digit year"),
    ("game/src/body.rs", "100.0", "const CM", "centimetres in a metre (SI)"),
    ("game/src/wildlife/mod.rs", "10000.0", "const M2_PER_HA", "square metres in a hectare (SI Brochure table 8)"),
    // the protobuf wire format (protobuf.dev, "Encoding")
    ("sources/src/protobuf.rs", "0x7f", "const VARINT_PAYLOAD", "protobuf varint: 7 payload bits a byte"),
    ("sources/src/protobuf.rs", "0x80", "const VARINT_MORE", "protobuf varint: continuation bit"),
    ("sources/src/protobuf.rs", "7", "const VARINT_BITS", "protobuf varint: payload bits a byte"),
    ("sources/src/protobuf.rs", "7", "const WIRE_TYPE_MASK", "protobuf key: low 3 bits are the wire type"),
    ("sources/src/protobuf.rs", "5", "const I32", "protobuf wire type I32"),
    // Mapbox Vector Tile Specification 2.1
    ("sources/src/mvt.rs", "5", "const LAYER_EXTENT", "MVT 2.1 Layer.extent field number"),
    ("sources/src/mvt.rs", "4096", "const DEFAULT_EXTENT", "MVT 2.1 default Layer.extent"),
    ("sources/src/mvt.rs", "5", "const VALUE_UINT", "MVT 2.1 Value.uint_value field number"),
    ("sources/src/mvt.rs", "6", "const VALUE_SINT", "MVT 2.1 Value.sint_value field number"),
    ("sources/src/mvt.rs", "7", "const VALUE_BOOL", "MVT 2.1 Value.bool_value field number"),
    ("sources/src/mvt.rs", "7", "const CLOSE_PATH", "MVT 2.1, 4.3.3: ClosePath command id"),
    ("sources/src/mvt.rs", "7", "const COMMAND_ID_MASK", "MVT 2.1, 4.3.1: low 3 bits of a command integer are its id"),
    // PMTiles Version 3 Specification, section 3 (header)
    ("sources/src/pmtiles.rs", "127", "pub const LEN: usize = 127;", "PMTiles v3 header length"),
    ("sources/src/pmtiles.rs", "8", "const U64_FIELDS_AT", "PMTiles v3: u64 fields follow the 7-byte magic and the version byte"),
    ("sources/src/pmtiles.rs", "6", "const DATA_OFFSET", "PMTiles v3: tile data offset is the 7th u64 field"),
    ("sources/src/pmtiles.rs", "97", "const INTERNAL_COMPRESSION_AT", "PMTiles v3 header byte 97"),
    ("sources/src/pmtiles.rs", "98", "const TILE_COMPRESSION_AT", "PMTiles v3 header byte 98"),
    ("sources/src/pmtiles.rs", "99", "const TILE_TYPE_AT", "PMTiles v3 header byte 99"),
    // TIFF 6.0, BigTIFF and GeoTIFF 1.0 (sources/src/strip_tiff.rs, mod spec)
    ("sources/src/strip_tiff.rs", "43", "const BIGTIFF_VERSION", "BigTIFF header version"),
    ("sources/src/strip_tiff.rs", "*", "pub const CLASSIC: Layout", "TIFF 6.0 section 2: header and directory entry layout"),
    ("sources/src/strip_tiff.rs", "*", "pub const BIG: Layout", "BigTIFF: header and directory entry layout"),
    ("sources/src/strip_tiff.rs", "*", "const TYPE_BYTES", "TIFF 6.0 section 2 and BigTIFF: bytes per value of each field type"),
    ("sources/src/strip_tiff.rs", "12", "const DOUBLE", "TIFF 6.0 field type DOUBLE"),
    ("sources/src/strip_tiff.rs", "256", "const IMAGE_WIDTH", "TIFF tag ImageWidth"),
    ("sources/src/strip_tiff.rs", "257", "const IMAGE_LENGTH", "TIFF tag ImageLength"),
    ("sources/src/strip_tiff.rs", "258", "const BITS_PER_SAMPLE", "TIFF tag BitsPerSample"),
    ("sources/src/strip_tiff.rs", "259", "const COMPRESSION", "TIFF tag Compression"),
    ("sources/src/strip_tiff.rs", "273", "const STRIP_OFFSETS", "TIFF tag StripOffsets"),
    ("sources/src/strip_tiff.rs", "278", "const ROWS_PER_STRIP", "TIFF tag RowsPerStrip"),
    ("sources/src/strip_tiff.rs", "279", "const STRIP_BYTE_COUNTS", "TIFF tag StripByteCounts"),
    ("sources/src/strip_tiff.rs", "317", "const PREDICTOR", "TIFF tag Predictor"),
    ("sources/src/strip_tiff.rs", "322", "const TILE_WIDTH", "TIFF tag TileWidth"),
    ("sources/src/strip_tiff.rs", "323", "const TILE_LENGTH", "TIFF tag TileLength"),
    ("sources/src/strip_tiff.rs", "324", "const TILE_OFFSETS", "TIFF tag TileOffsets"),
    ("sources/src/strip_tiff.rs", "325", "const TILE_BYTE_COUNTS", "TIFF tag TileByteCounts"),
    ("sources/src/strip_tiff.rs", "339", "const SAMPLE_FORMAT", "TIFF tag SampleFormat"),
    ("sources/src/strip_tiff.rs", "33550", "const MODEL_PIXEL_SCALE", "GeoTIFF tag ModelPixelScale"),
    ("sources/src/strip_tiff.rs", "33922", "const MODEL_TIEPOINT", "GeoTIFF tag ModelTiepoint"),
    ("sources/src/strip_tiff.rs", "34735", "const GEO_KEY_DIRECTORY", "GeoTIFF tag GeoKeyDirectory"),
    ("sources/src/strip_tiff.rs", "3072", "const PROJECTED_CRS_KEY", "GeoTIFF key ProjectedCRSGeoKey"),
    ("sources/src/strip_tiff.rs", "2048", "const GEODETIC_CRS_KEY", "GeoTIFF key GeodeticCRSGeoKey"),
    ("sources/src/strip_tiff.rs", "8", "const DEFLATE", "TIFF Compression code Deflate"),
    ("sources/src/strip_tiff.rs", "32946", "const DEFLATE_OLD", "TIFF Compression code Deflate (old)"),
    // definitions of reported statistics
    ("sources/src/lib.rs", "*", "const PERCENTILES", "the percentiles probe prints, each fixed by its label (p5, p50, p95)"),
    ("verify/src/lib.rs", "0.9", "const P90", "the 90th percentile, as the report key p90 names it"),
    ("verify/src/scores.rs", "1.5", "const WITHIN_ONE", "\"within one\" level: levels are whole numbers, so under one and a half differs by at most one"),
    // geometry formulas
    ("fill/src/facade/mod.rs", "4.0", "4.0 * a / p", "hydraulic width of a courtyard ring: 4 x area / perimeter"),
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
>>>>>>> main
