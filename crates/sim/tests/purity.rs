//! Guards the determinism rules: no dependencies, no wall clock, no OS randomness,
//! no hash-map iteration in sim sources.

use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn sim_has_no_dependencies() {
    let manifest = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    let deps = manifest.split("[dependencies]").nth(1).expect("has [dependencies] section");
    let body: Vec<&str> = deps
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    assert!(body.is_empty(), "sim must have no dependencies, found {body:?}");
}

#[test]
fn sim_sources_avoid_forbidden_apis() {
    let mut files = Vec::new();
    rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    assert!(!files.is_empty());
    let forbidden = [
        "SystemTime", "Instant", "thread_rng", "getrandom", "OsRng", "RandomState",
        "HashMap", "HashSet", "bevy", "std::thread", "std::fs", "std::env",
    ];
    for f in files {
        let text = fs::read_to_string(&f).unwrap();
        for word in forbidden {
            assert!(!text.contains(word), "{} uses forbidden '{word}'", f.display());
        }
    }
}
