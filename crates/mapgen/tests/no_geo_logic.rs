use std::fs;
use std::path::{Path, PathBuf};

const ALLOW_FILES: &[&str] = &[
    "crates/mapgen/src/interior_model.rs",
    "crates/client/src/menu/mod.rs",
    "crates/client/src/menu/state.rs",
    "crates/client/src/sandbox/hud.rs",
];

const FORBIDDEN_TOKENS: &[&str] = &[
    "country_at(",
    "region_code(",
    "sim::map::country",
    "sim::map::land",
    "america(",
    "streets::wide(",
    "fn wide(",
    "enum Land",
    "Land::Us",
    "Land::Gb",
    "Land::Nl",
    "Land::De",
    "Land::Fr",
    "\"na_east\"",
    "\"na_west\"",
    "\"uk_ireland\"",
    "\"europe_central\"",
    "\"au_east\"",
    "\"au_south\"",
    "regional_priors.json",
    "households.ron",
    "vernacular.json",
];

const ISO_CODES: &[&str] = &[
    "US", "CA", "GB", "IE", "NL", "BE", "DE", "AT", "CH", "FR", "AU", "NZ", "ES", "IT", "PT", "PL", "CZ",
];

fn walk_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_rs(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn has_map_geo_field(line: &str) -> bool {
    let bytes = line.as_bytes();
    for pat in ["m.country", "map.country", "m.region", "map.region"] {
        let mut start = 0;
        while let Some(pos) = line[start..].find(pat) {
            let idx = start + pos;
            let before_ok = idx == 0 || !is_ident(bytes[idx - 1]);
            let end = idx + pat.len();
            let after_ok = end == bytes.len() || !is_ident(bytes[end]);
            if before_ok && after_ok {
                return true;
            }
            start = idx + 1;
        }
    }
    false
}

fn has_country_pair_match(line: &str) -> bool {
    for a in ISO_CODES {
        let needle = format!("\"{a}\"");
        let mut start = 0;
        while let Some(pos) = line[start..].find(&needle) {
            let rest = line[start + pos + needle.len()..].trim_start();
            if let Some(after_bar) = rest.strip_prefix('|') {
                let after = after_bar.trim_start();
                if ISO_CODES.iter().any(|b| after.starts_with(&format!("\"{b}\""))) {
                    return true;
                }
            }
            start += pos + 1;
        }
    }
    false
}

#[test]
fn downstream_crates_have_no_non_model_geography_logic() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("workspace root")
        .to_path_buf();

    for legacy in [
        "crates/mapgen/models/regional_priors.json",
        "assets/data/households.ron",
        "assets/data/vernacular.json",
    ] {
        assert!(!root.join(legacy).exists(), "legacy regional file still present: {legacy}");
    }

    let mut violations = Vec::new();
    for crate_name in ["sim", "mapgen", "client"] {
        let mut files = Vec::new();
        walk_rs(&root.join("crates").join(crate_name).join("src"), &mut files);
        files.sort();
        for path in files {
            let rel = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
            if ALLOW_FILES.contains(&rel.as_str()) || path.file_name().and_then(|n| n.to_str()) == Some("tests.rs") {
                continue;
            }
            let text = fs::read_to_string(&path).expect("read source file");
            for (idx, line) in text.lines().enumerate() {
                if line.contains("#[cfg(test)]") {
                    break;
                }
                let hit = FORBIDDEN_TOKENS
                    .iter()
                    .copied()
                    .find(|tok| line.contains(tok))
                    .or_else(|| has_map_geo_field(line).then_some("map_geo_field"))
                    .or_else(|| has_country_pair_match(line).then_some("country_pair_match"));
                if let Some(reason) = hit {
                    violations.push(format!("{rel}:{}: {reason}: {}", idx + 1, line.trim()));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "found {} geography-boundary violation(s):\n{}",
        violations.len(),
        violations.join("\n")
    );
}
