//! The manifests as data: each parses, records its licence (D7), and has a sample point inside its
//! own boxes where `mapmaker probe --all` checks it answers (D6); sources left out are listed with
//! why, and the written ones wait in sources/blocked/.

use serde::Deserialize;
use sources::manifest::load_all;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LeftOut {
    source: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct Entry {
    id: String,
    host: String,
    kind: String,
    reason: String,
    reply: String,
    checked: String,
    written: bool,
}

#[test]
fn manifests_have_licences_and_samples_in_their_boxes() {
    map::defs::init(&map::defs::test_root());
    let root = map::defs::root().join("sources");
    let mut bad = vec![];
    for dir in [root.clone(), root.join("blocked")] {
        for m in load_all(&dir).unwrap() {
            if m.license.trim().is_empty() {
                bad.push(format!("{}: no licence", m.id));
            }
            if m.sample.is_none() {
                bad.push(format!("{}: no sample point (D6: every manifest, live or blocked, is probed at one)", m.id));
            } else if !m.sample_in_boxes() {
                bad.push(format!("{}: sample {:?} outside its coverage boxes", m.id, m.sample));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn left_out_sources_are_listed_and_not_live() {
    map::defs::init(&map::defs::test_root());
    let lo: LeftOut = map::defs::load("sources_left_out").unwrap();
    let root = map::defs::root().join("sources");
    let live: Vec<String> = load_all(&root).unwrap().into_iter().map(|m| m.id).collect();
    let blocked: Vec<String> = load_all(&root.join("blocked")).unwrap().into_iter().map(|m| m.id).collect();
    let mut bad = vec![];
    for e in &lo.source {
        if live.contains(&e.id) {
            bad.push(format!("{} is left out and also live", e.id));
        }
        if e.written != blocked.contains(&e.id) {
            bad.push(format!("{}: written = {} but sources/blocked/ {}", e.id, e.written, if blocked.contains(&e.id) { "has it" } else { "does not" }));
        }
        if !["keyed", "refused", "licence", "no_service"].contains(&e.kind.as_str()) {
            bad.push(format!("{}: kind {}", e.id, e.kind));
        }
    }
    for b in &blocked {
        if !lo.source.iter().any(|e| &e.id == b) {
            bad.push(format!("sources/blocked/{b}.json is not in defs/sources_left_out.toml"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
