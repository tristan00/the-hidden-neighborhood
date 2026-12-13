//! Source scanner behind the no-geography / no-magic-number tests (the user's rules: no
//! geography-locked logic, no magic numbers in code; every value lives in defs with its source).
//! Shared by crates/mapmaker/tests/no_geo_logic.rs and crates/viewer/tests/no_geo_logic.rs.
//!
//! What it reads: Rust and Python sources with comments, doc comments and test modules left out
//! (a Rust file is read up to its first `#[cfg(test)]`; Python triple-quoted strings are read as
//! documentation). defs/ and sources/ are data and are never scanned; the geographic words come
//! from them, so a new country or test place in defs is checked without editing this file.
//!
//! What it flags:
//! - `geo name`: a country, state, region or test-place name inside a string literal, or as a
//!   word of an identifier (`in_france`, `OHIO_WIDTH`);
//! - `iso code`: a string literal that is a country code ("US", "FRA"), or an identifier such as
//!   `is_us` / `in_fra` / `USA` (a capitalised code such as `Pt` is a common type name, not flagged);
//! - `region comparison`: a country/region/state field compared with a literal or tested for
//!   membership in a list (`p.country == ...`, `s["country"] in na`, `match p.region ...`);
//! - `lat/lon literal`: a decimal number with three or more decimals between 1 and 180, the shape
//!   of a coordinate;
//! - `magic number` (only where `numbers` is asked for): any numeric literal other than the
//!   structural constants in STRUCTURAL, unless an allowlist entry names it with a reason.

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

/// Literals that are structure, not values: none, one, two (pairs, halves, doubling, midpoints),
/// three and four (x/y/z and r/g/b, quads and 4x4 matrices, the four digits of a year, triangles),
/// and one half (midpoints, rounding). A value of the world (a width, a share, a distance) is never
/// one of these by intent; when it happens to be, review catches it, not this test.
pub const STRUCTURAL: &[&str] = &["0", "1", "2", "3", "4", "0.0", "0.5", "1.0", "2.0"];

/// ISO 3166-1 alpha-2 codes of the countries in defs/sites.toml (that file names countries by
/// Natural Earth ADM0_A3 only), plus "UK", which is not ISO but is how code often writes it.
pub const ISO2: &[&str] = &[
    "US", "CA", "GB", "UK", "FR", "DE", "ES", "IT", "NL", "BE", "CH", "AT", "IE", "PT", "DK", "SE", "NO", "FI", "JP", "AU", "KR", "NZ",
    "PL", "CZ", "EE", "IL", "SG", "TW",
];

/// US states: the test places are in the US and France and defs/sites.toml samples the US by census
/// region, so state names are listed nowhere in defs; they are listed here.
pub const US_STATES: &[&str] = &[
    "Alabama", "Alaska", "Arizona", "Arkansas", "California", "Colorado", "Connecticut", "Delaware", "Florida", "Georgia", "Hawaii",
    "Idaho", "Illinois", "Indiana", "Iowa", "Kansas", "Kentucky", "Louisiana", "Maine", "Maryland", "Massachusetts", "Michigan",
    "Minnesota", "Mississippi", "Missouri", "Montana", "Nebraska", "Nevada", "New Hampshire", "New Jersey", "New Mexico", "New York",
    "North Carolina", "North Dakota", "Ohio", "Oklahoma", "Oregon", "Pennsylvania", "Rhode Island", "South Carolina", "South Dakota",
    "Tennessee", "Texas", "Utah", "Vermont", "Virginia", "Washington", "West Virginia", "Wisconsin", "Wyoming",
];

/// Words that name a place-dependent field; compared with a literal they make geography-locked logic.
const GEO_FIELDS: &[&str] = &["country", "countries", "region", "province", "state", "county", "city"];

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).expect("workspace root").to_path_buf()
}

pub struct Geo {
    /// names, matched case-insensitively as whole words in strings and as words of identifiers
    pub names: Vec<String>,
    /// country codes (upper case)
    pub codes: Vec<String>,
}

/// The geographic words: country names and codes (defs/sites.toml [country]), admin-1 region names
/// of its sampling units, the test places' ids and cities (defs/places.toml), and the lists above.
pub fn geo_words() -> Geo {
    let root = root();
    let read = |p: &str| -> toml::Value { toml::from_str(&fs::read_to_string(root.join(p)).expect(p)).expect(p) };
    let sites = read("defs/sites.toml");
    let places = read("defs/places.toml");
    let mut names: Vec<String> = US_STATES.iter().map(|s| s.to_string()).collect();
    let mut codes: Vec<String> = ISO2.iter().map(|s| s.to_string()).collect();
    for (code, c) in sites["country"].as_table().expect("[country]") {
        codes.push(code.clone());
        names.push(c["name"].as_str().expect("country name").into());
    }
    for u in sites["unit"].as_array().expect("[[unit]]") {
        // US census regions (Northeast, Midwest, South, West) are compass words that geometry code
        // uses for directions; the states and countries inside them are listed instead.
        if u.get("admin1_field").and_then(|f| f.as_str()) == Some("region") {
            continue;
        }
        for v in u.get("admin1_values").and_then(|v| v.as_array()).into_iter().flatten() {
            names.push(v.as_str().expect("admin1 value").into());
        }
    }
    for p in places["place"].as_array().expect("[[place]]") {
        names.push(p["id"].as_str().expect("place id").replace('_', " "));
        for part in p["city"].as_str().expect("place city").split(',') {
            names.push(part.trim().into());
        }
    }
    names.sort();
    names.dedup();
    codes.sort();
    codes.dedup();
    Geo { names, codes }
}

/// One source line, read: `code` has comments removed and every string literal's content blanked
/// (quotes kept); `strings` holds the contents of the literals on it; `raw` is the line as written.
pub struct Line {
    pub no: usize,
    pub code: String,
    pub strings: Vec<String>,
    pub raw: String,
}

fn lines_of(src: &str, code: &str, strings: Vec<(usize, String)>) -> Vec<Line> {
    let raw: Vec<&str> = src.lines().collect();
    let mut out: Vec<Line> =
        code.split('\n').enumerate().map(|(i, c)| Line { no: i + 1, code: c.trim_end_matches('\r').into(), strings: vec![], raw: raw.get(i).unwrap_or(&"").to_string() }).collect();
    for (l, s) in strings {
        if let Some(line) = out.get_mut(l) {
            line.strings.push(s);
        }
    }
    out
}

/// Rust source, read up to `#[cfg(test)]` (test modules sit at the end of a file here).
pub fn read_rust(src: &str) -> Vec<Line> {
    let src = match src.find("#[cfg(test)]") {
        Some(i) => &src[..i],
        None => src,
    };
    let b: Vec<char> = src.chars().collect();
    let (mut code, mut strings, mut line, mut i) = (String::new(), vec![], 0usize, 0usize);
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < b.len() {
        let c = b[i];
        let next = b.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            loop {
                if i >= b.len() {
                    break;
                }
                if b[i] == '/' && b.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == '*' && b.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if b[i] == '\n' {
                        line += 1;
                        code.push('\n');
                    }
                    i += 1;
                }
            }
        } else if (c == 'r' || (c == 'b' && next == Some('r'))) && {
            // raw string r"..", r#".."#, br".."
            let mut j = i + if c == 'b' { 2 } else { 1 };
            while b.get(j) == Some(&'#') {
                j += 1;
            }
            b.get(j) == Some(&'"') && (i == 0 || !(b[i - 1].is_alphanumeric() || b[i - 1] == '_'))
        } {
            let mut j = i + if c == 'b' { 2 } else { 1 };
            let mut hashes = 0;
            while b[j] == '#' {
                hashes += 1;
                j += 1;
            }
            j += 1;
            let (start_line, mut s) = (line, String::new());
            code.push('"');
            while j < b.len() && !(b[j] == '"' && (1..=hashes).all(|k| b.get(j + k) == Some(&'#'))) {
                s.push(b[j]);
                if b[j] == '\n' {
                    line += 1;
                }
                code.push(blank(b[j]));
                j += 1;
            }
            code.push('"');
            strings.push((start_line, s));
            i = j + 1 + hashes;
        } else if c == '"' {
            let (start_line, mut s, mut j) = (line, String::new(), i + 1);
            code.push('"');
            while j < b.len() && b[j] != '"' {
                if b[j] == '\\' && j + 1 < b.len() {
                    s.push(b[j + 1]);
                    code.push(' ');
                    code.push(blank(b[j + 1]));
                    if b[j + 1] == '\n' {
                        line += 1;
                    }
                    j += 2;
                    continue;
                }
                s.push(b[j]);
                if b[j] == '\n' {
                    line += 1;
                }
                code.push(blank(b[j]));
                j += 1;
            }
            code.push('"');
            strings.push((start_line, s));
            i = j + 1;
        } else if c == '\'' {
            // a char literal ('a', '\n', '\u{..}') or a lifetime ('a)
            let close = if next == Some('\\') { (i + 2..b.len().min(i + 12)).find(|&k| b[k] == '\'') } else if b.get(i + 2) == Some(&'\'') { Some(i + 2) } else { None };
            match close {
                Some(k) => {
                    code.push_str(&" ".repeat(k - i + 1));
                    i = k + 1;
                }
                None => {
                    code.push(c);
                    i += 1;
                }
            }
        } else {
            if c == '\n' {
                line += 1;
            }
            code.push(c);
            i += 1;
        }
    }
    lines_of(src, &code, strings)
}

/// Python source: `#` comments removed; triple-quoted strings are documentation here and are
/// blanked without being read as literals.
pub fn read_python(src: &str) -> Vec<Line> {
    let b: Vec<char> = src.chars().collect();
    let (mut code, mut strings, mut line, mut i) = (String::new(), vec![], 0usize, 0usize);
    let blank = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < b.len() {
        let c = b[i];
        if c == '#' {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '"' || c == '\'' {
            let triple = b.get(i + 1) == Some(&c) && b.get(i + 2) == Some(&c);
            let (start_line, mut s) = (line, String::new());
            let mut j = i + if triple { 3 } else { 1 };
            code.push('"');
            loop {
                if j >= b.len() {
                    break;
                }
                if b[j] == '\\' && j + 1 < b.len() {
                    s.push(b[j + 1]);
                    code.push(' ');
                    code.push(blank(b[j + 1]));
                    if b[j + 1] == '\n' {
                        line += 1;
                    }
                    j += 2;
                    continue;
                }
                if b[j] == c && (!triple || (b.get(j + 1) == Some(&c) && b.get(j + 2) == Some(&c))) {
                    j += if triple { 3 } else { 1 };
                    break;
                }
                if b[j] == '\n' {
                    line += 1;
                    if !triple {
                        break;
                    }
                }
                s.push(b[j]);
                code.push(blank(b[j]));
                j += 1;
            }
            code.push('"');
            if !triple {
                strings.push((start_line, s));
            }
            i = j;
        } else {
            if c == '\n' {
                line += 1;
            }
            code.push(c);
            i += 1;
        }
    }
    lines_of(src, &code, strings)
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// identifiers on a code line (string contents are already blanked)
fn identifiers(code: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut start = None;
    for (i, c) in code.char_indices() {
        match (start, is_ident(c)) {
            (None, true) => start = Some(i),
            (Some(s), false) => {
                out.push(&code[s..i]);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push(&code[s..]);
    }
    out.into_iter().filter(|w| !w.starts_with(|c: char| c.is_ascii_digit())).collect()
}

/// `needle` (lower case) in `hay` (lower case) with no letter or digit on either side
fn has_word(hay: &str, needle: &str, sep: impl Fn(char) -> bool) -> bool {
    let mut from = 0;
    while let Some(p) = hay[from..].find(needle) {
        let at = from + p;
        let before = hay[..at].chars().next_back().is_none_or(&sep);
        let after = hay[at + needle.len()..].chars().next().is_none_or(&sep);
        if before && after {
            return true;
        }
        from = at + needle.len().max(1);
    }
    false
}

/// A numeric literal as written (underscores and type suffix removed), e.g. "0.5", "1e-9", "255".
pub fn numbers(code: &str) -> Vec<String> {
    let b: Vec<char> = code.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let prev = if i > 0 { Some(b[i - 1]) } else { None };
        if c.is_ascii_digit() && !prev.is_some_and(|p| is_ident(p) || p == '.') {
            let mut s = String::new();
            let mut j = i;
            if c == '0' && matches!(b.get(i + 1), Some('x') | Some('b') | Some('o')) {
                j += 2;
                s.push_str("0");
                s.push(b[i + 1]);
                while j < b.len() && (b[j].is_ascii_hexdigit() || b[j] == '_') {
                    if b[j] != '_' {
                        s.push(b[j]);
                    }
                    j += 1;
                }
            } else {
                while j < b.len() && (b[j].is_ascii_digit() || b[j] == '_') {
                    if b[j] != '_' {
                        s.push(b[j]);
                    }
                    j += 1;
                }
                if b.get(j) == Some(&'.') && b.get(j + 1).is_some_and(|d| d.is_ascii_digit()) {
                    s.push('.');
                    j += 1;
                    while j < b.len() && (b[j].is_ascii_digit() || b[j] == '_') {
                        if b[j] != '_' {
                            s.push(b[j]);
                        }
                        j += 1;
                    }
                } else if b.get(j) == Some(&'.') && !b.get(j + 1).is_some_and(|d| *d == '.' || is_ident(*d)) {
                    // `1.` is the float 1.0
                    s.push_str(".0");
                    j += 1;
                }
                if matches!(b.get(j), Some('e') | Some('E')) && b.get(j + 1).is_some_and(|d| d.is_ascii_digit() || *d == '-' || *d == '+') {
                    s.push('e');
                    j += 1;
                    while j < b.len() && (b[j].is_ascii_digit() || b[j] == '-' || b[j] == '+') {
                        s.push(b[j]);
                        j += 1;
                    }
                }
            }
            // type suffix (f64, usize, ...): an integer literal with a float suffix is that float
            let suffix_start = j;
            while j < b.len() && (is_ident(b[j])) {
                j += 1;
            }
            let suffix: String = b[suffix_start..j].iter().collect::<String>().trim_start_matches('_').into();
            if suffix.starts_with('f') && !s.contains('.') && !s.contains('e') && !s.starts_with("0x") {
                s.push_str(".0");
            }
            out.push(s);
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn lat_lon_like(n: &str) -> bool {
    let Some((int, frac)) = n.split_once('.') else { return false };
    let Ok(v) = n.parse::<f64>() else { return false };
    !int.is_empty() && frac.len() >= 3 && frac.chars().all(|c| c.is_ascii_digit()) && (1.0..=180.0).contains(&v.abs())
}

/// a place-dependent field compared with a literal or tested against a list. `with` is the code
/// line with its literals back in; `in_str[i]` tells whether byte i lies inside a literal.
fn region_comparison(with: &str, in_str: &[bool], python: bool) -> bool {
    let l = with.to_lowercase();
    if l.len() != with.len() {
        return false; // non-ASCII case folding moved bytes; such lines hold no field names in code
    }
    let lb = l.as_bytes();
    let alnum = |i: usize| lb.get(i).is_some_and(|c| c.is_ascii_alphanumeric());
    for f in GEO_FIELDS {
        let mut from = 0;
        while let Some(p) = l[from..].find(f) {
            let at = from + p;
            from = at + f.len();
            // a whole word of an identifier (`country`, `p.region`, `country_code`), not part of one (`stated`)
            if (at > 0 && alnum(at - 1)) || alnum(at + f.len()) {
                continue;
            }
            let mut start = at;
            while start > 0 && is_ident(lb[start - 1] as char) {
                start -= 1;
            }
            let mut end = at + f.len();
            while end < lb.len() && is_ident(lb[end] as char) {
                end += 1;
            }
            if in_str[at] {
                // only a whole literal used as a key: `s["country"]`, `p.get("country")`
                let key = start > 0 && matches!(lb[start - 1], b'"' | b'\'') && lb.get(end) == Some(&lb[start - 1]);
                let pre = l[..start.saturating_sub(1)].trim_end();
                if !(key && (pre.ends_with('[') || pre.ends_with("get("))) {
                    continue;
                }
                end += 1;
            }
            let after = l[end..].trim_start_matches(|c: char| c == ']' || c == ')' || c == ' ');
            let after = after.strip_prefix(".as_str()").or(after.strip_prefix(".as_deref()")).unwrap_or(after).trim_start();
            let literal_follows = |a: &str| {
                let a = a.trim_start().trim_start_matches('&');
                a.starts_with('"') || a.starts_with('\'') || a.starts_with('[') || a.starts_with('{')
            };
            if let Some(a) = after.strip_prefix("==").or(after.strip_prefix("!=")) {
                if literal_follows(a) {
                    return true;
                }
            }
            for m in [".starts_with(", ".ends_with(", ".eq(", ".eq_ignore_ascii_case(", ".startswith(", ".endswith("] {
                if after.starts_with(m) && literal_follows(&after[m.len()..]) {
                    return true;
                }
            }
            // Python membership: `s["country"] in na`, `region not in (...)` (a `for .. in` loop is not one)
            let head = l[..start].trim_start();
            if python && (after.starts_with("in ") || after.starts_with("not in ")) && !head.starts_with("for ") && !l[..start].contains(" for ") {
                return true;
            }
            // a literal before the field: `"FRA" == country`
            let before = l[..start].trim_end_matches(|c: char| c == '.' || c == '&' || c == '*' || c == '"' || c == '\'' || c == '[').trim_end();
            if (before.ends_with("==") || before.ends_with("!=")) && before[..before.len() - 2].trim_end().ends_with(['"', '\'']) {
                return true;
            }
            // `match p.country {` / `match region.as_str() {`
            let lead = l[..start].trim_end_matches(|c: char| is_ident(c) || c == '.' || c == '&' || c == '*');
            if lead.trim_end().ends_with("match") {
                return true;
            }
        }
    }
    false
}

/// An allowed literal: (path suffix or "*", literal, text on the raw line, why).
pub type Allow = (&'static str, &'static str, &'static str, &'static str);

pub struct Scan<'a> {
    pub geo: &'a Geo,
    /// flag numeric literals outside STRUCTURAL
    pub numbers: bool,
    pub allow: &'a [Allow],
}

fn allowed(allow: &[Allow], rel: &str, lit: &str, raw: &str) -> bool {
    allow.iter().any(|(f, l, snip, _)| (*f == "*" || rel.ends_with(f)) && (*l == "*" || *l == lit) && raw.contains(snip))
}

/// violations in one file, as "path:line: what: source line"
pub fn scan_file(path: &Path, s: &Scan) -> Vec<String> {
    let root = root();
    let rel = path.strip_prefix(&root).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let src = fs::read_to_string(path).expect("read source");
    let python = path.extension().is_some_and(|e| e == "py");
    let lines = if python { read_python(&src) } else { read_rust(&src) };
    let names: Vec<(String, String)> = s.geo.names.iter().map(|n| (n.to_lowercase(), n.to_lowercase().replace([' ', '-'], "_"))).collect();
    let mut out = vec![];
    for l in &lines {
        if l.code.trim_start().starts_with("#[") || l.code.trim_start().starts_with("#![") {
            continue;
        }
        let mut hits: Vec<String> = vec![];
        for st in &l.strings {
            let low = st.to_lowercase();
            if let Some((n, _)) = names.iter().find(|(n, _)| has_word(&low, n, |c: char| !c.is_alphanumeric())) {
                hits.push(format!("geo name '{n}' in a string"));
            }
            if s.geo.codes.iter().any(|c| st.trim() == c) {
                hits.push(format!("iso code \"{}\" in a string", st.trim()));
            }
        }
        for id in identifiers(&l.code) {
            let low = id.to_lowercase();
            if let Some((_, n)) = names.iter().find(|(_, n)| n.len() >= 4 && has_word(&low, n, |c: char| c == '_')) {
                hits.push(format!("geo name '{n}' in identifier {id}"));
            }
            if s.geo.codes.iter().any(|c| id == c || low == format!("in_{}", c.to_lowercase()) || low == format!("is_{}", c.to_lowercase())) {
                hits.push(format!("iso code identifier {id}"));
            }
        }
        // the line with its literals back in, for comparisons
        let mut with = String::new();
        let mut in_str: Vec<bool> = vec![];
        let mut it = l.strings.iter();
        let mut open = false;
        for c in l.code.chars() {
            if c == '"' {
                with.push('"');
                in_str.push(false);
                if !open {
                    let st = it.next().map(|s| s.replace(['\n', '\r'], " ")).unwrap_or_default();
                    with.push_str(&st);
                    in_str.extend(std::iter::repeat_n(true, st.len()));
                }
                open = !open;
            } else if !open {
                with.push(c);
                in_str.extend(std::iter::repeat_n(false, c.len_utf8()));
            }
        }
        if region_comparison(&with, &in_str, python) {
            hits.push("region comparison".into());
        }
        for n in numbers(&l.code) {
            if lat_lon_like(&n) && !allowed(s.allow, &rel, &n, &l.raw) {
                hits.push(format!("lat/lon literal {n}"));
            } else if s.numbers && !python && !STRUCTURAL.contains(&n.as_str()) && !allowed(s.allow, &rel, &n, &l.raw) {
                hits.push(format!("magic number {n}"));
            }
        }
        for h in hits {
            out.push(format!("{rel}:{}: {h}: {}", l.no, l.raw.trim()));
        }
    }
    out
}

pub fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
    out.sort();
}

/// Every allowlist entry must still match a line, so the list never outlives the code it excuses.
pub fn stale(allow: &[Allow], files: &[PathBuf]) -> Vec<String> {
    let root = root();
    allow
        .iter()
        .filter(|(f, _, snip, _)| {
            !files.iter().any(|p| {
                let rel = p.strip_prefix(&root).unwrap_or(p).to_string_lossy().replace('\\', "/");
                (*f == "*" || rel.ends_with(f)) && fs::read_to_string(p).is_ok_and(|t| t.contains(snip))
            })
        })
        .map(|(f, l, snip, _)| format!("allowlist entry matches nothing: {f} {l} '{snip}'"))
        .collect()
}
