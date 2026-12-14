//! Tuning kept apart from verification (EVL-089, EVL-090, EVL-027). Three guards, each failing the
//! run (never a warning):
//! - a test place (`defs/places.toml`) being verified has no development site (`defs/site_list.toml`,
//!   where values may be tuned) within `min_distance_m` of its square;
//! - a calibrated definition value records where it was measured under the `provenance_key`
//!   (`measured_on = ["<site id>", ...]`); every entry must be a development site that keeps that
//!   distance from every test place (a test place, or an unknown name, fails);
//! - no builder source (any manifest under `sources/` not of the verification role) reads a
//!   verification photo service (the hosts in `verify/*.json`), and a builder source reading street
//!   photos (an adapter in `photo_adapters`) covers no test place's square grown by the distance.

use anyhow::{bail, Result};
use map::places::{Site, TestPlace};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitDef {
    /// test places and development sites at least this far apart (m), between their squares
    pub min_distance_m: f64,
    /// half the side (m) of a development site's square, as drawn by the sampler
    pub site_half_m: f64,
    /// the key that records where a calibrated definition value was measured
    pub provenance_key: String,
    /// definition files that list places and sites rather than calibrate values
    pub lists: Vec<String>,
    /// source adapters that read street photos (a builder source using one is photo input)
    pub photo_adapters: Vec<String>,
}

/// the gap (m) between two squares of the given half-sizes centred at a and b (centre distance
/// less both half diagonals: zero or less when they may overlap)
fn gap(a: (f64, f64), half_a: f64, b: (f64, f64), half_b: f64) -> f64 {
    let p = Proj::new(a.0, a.1).fwd(b.0, b.1);
    (p.x * p.x + p.y * p.y).sqrt() - (half_a + half_b) * std::f64::consts::SQRT_2
}

/// development sites too near the test place at `at` (square half-size `half`)
pub fn sites_near(at: (f64, f64), half: f64, sites: &[Site], d: &SplitDef) -> Vec<String> {
    sites
        .iter()
        .filter_map(|s| {
            let g = gap(at, half, (s.lat, s.lon), d.site_half_m);
            (g < d.min_distance_m).then(|| format!("{} ({:.0} m)", s.id, g.max(0.0)))
        })
        .collect()
}

/// every `provenance_key` entry found in the definitions (file, path, entry) that is not a
/// development site kept apart from every test place
pub fn provenance(defs: &[(String, toml::Value)], places: &[TestPlace], sites: &[Site], half: f64, d: &SplitDef) -> (usize, Vec<String>) {
    fn walk(v: &toml::Value, path: &str, key: &str, out: &mut Vec<(String, String)>) {
        match v {
            toml::Value::Table(t) => {
                for (k, x) in t {
                    let p = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                    if k == key {
                        let entries: Vec<String> = match x {
                            toml::Value::String(s) => vec![s.clone()],
                            toml::Value::Array(a) => a.iter().map(|e| e.as_str().map_or_else(|| e.to_string(), str::to_string)).collect(),
                            other => vec![other.to_string()],
                        };
                        out.extend(entries.into_iter().map(|e| (p.clone(), e)));
                    } else {
                        walk(x, &p, key, out);
                    }
                }
            }
            toml::Value::Array(a) => {
                for (i, x) in a.iter().enumerate() {
                    walk(x, &format!("{path}[{i}]"), key, out);
                }
            }
            _ => {}
        }
    }
    let mut found = vec![];
    let mut bad = vec![];
    for (file, v) in defs {
        let mut here = vec![];
        walk(v, "", &d.provenance_key, &mut here);
        for (path, e) in here {
            found.push(e.clone());
            let why = if places.iter().any(|p| p.id == e) {
                Some("a test place".to_string())
            } else {
                match sites.iter().find(|s| s.id == e) {
                    None => Some("not a development site in defs/site_list.toml".to_string()),
                    Some(s) => places.iter().find(|p| gap((p.lat, p.lon), half, (s.lat, s.lon), d.site_half_m) < d.min_distance_m).map(|p| format!("a development site within {} m of test place {}", d.min_distance_m, p.id)),
                }
            };
            if let Some(w) = why {
                bad.push(format!("defs/{file}.toml {path}: {e} is {w}"));
            }
        }
    }
    (found.len(), bad)
}

/// the hosts of every URL in the text
fn hosts(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .split("://")
        .skip(1)
        .filter_map(|r| r.split(['/', '"', '?', ':']).next())
        .filter(|h| !h.is_empty() && !h.contains('{'))
        .map(str::to_string)
        .collect();
    out.sort();
    out.dedup();
    out
}

/// builder manifests (id, role, adapter, text, covers the grown square of some test place) that read
/// a verification photo host, or read street photos where a test place is
pub fn photo_inputs(manifests: &[(String, String, String, String, bool)], photo_hosts: &[String], d: &SplitDef) -> Vec<String> {
    manifests
        .iter()
        .filter(|(_, role, ..)| role != "verification")
        .filter_map(|(id, _, adapter, text, covers)| {
            let shared: Vec<&String> = photo_hosts.iter().filter(|h| text.contains(h.as_str())).collect();
            if !shared.is_empty() {
                Some(format!("source {id} reads the verification photo service {shared:?}"))
            } else if d.photo_adapters.contains(adapter) && *covers {
                Some(format!("source {id} reads street photos ({adapter}) within {} m of a test place", d.min_distance_m))
            } else {
                None
            }
        })
        .collect()
}

/// definition files as (name under defs/, parsed), every one except the lists of places
fn all_defs(root: &Path, d: &SplitDef) -> Result<Vec<(String, toml::Value)>> {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<()> {
        for e in std::fs::read_dir(dir)? {
            let p = e?.path();
            if p.is_dir() {
                walk(&p, out)?;
            } else if p.extension().is_some_and(|x| x == "toml") {
                out.push(p);
            }
        }
        Ok(())
    }
    let base = root.join("defs");
    let mut files = vec![];
    walk(&base, &mut files)?;
    files.sort();
    let mut out = vec![];
    for p in files {
        let name = p.strip_prefix(&base)?.with_extension("").to_string_lossy().replace('\\', "/");
        if d.lists.contains(&name) {
            continue;
        }
        out.push((name.clone(), map::defs::raw(&name)?));
    }
    Ok(out)
}

/// the hosts of the verification photo services (`verify/*.json`)
fn photo_hosts(root: &Path) -> Result<Vec<String>> {
    let mut out = vec![];
    for e in std::fs::read_dir(root.join("verify"))? {
        let p = e?.path();
        if p.extension().is_some_and(|x| x == "json") {
            out.extend(hosts(&std::fs::read_to_string(&p)?));
        }
    }
    Ok(out)
}

/// every manifest under `sources/` as (id, role, adapter, text, covers a test place's square grown
/// by the guard distance)
fn manifests(root: &Path, places: &[TestPlace], half: f64, d: &SplitDef) -> Result<Vec<(String, String, String, String, bool)>> {
    let mut out = vec![];
    let mut files: Vec<_> = std::fs::read_dir(root.join("sources"))?.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    for p in files {
        let text = std::fs::read_to_string(&p)?;
        let m: sources::manifest::Manifest = serde_json::from_str(&text).map_err(|e| anyhow::anyhow!("{}: {e}", p.display()))?;
        let covers = places.iter().any(|t| {
            let (s, w, n, e) = Proj::new(t.lat, t.lon).bbox(half + d.min_distance_m);
            m.covers(s, w, n, e, None)
        });
        out.push((m.id, m.role, m.adapter, text, covers));
    }
    Ok(out)
}

/// every guard, for the place being verified; fails the run on any violation
pub fn guard(place: &observe::world::Place, d: &SplitDef) -> Result<Value> {
    let root = map::defs::root();
    let places = map::places::all()?;
    let sites = map::places::sites()?;
    let test = places.iter().find(|p| p.lat == place.lat && p.lon == place.lon);
    let near = if test.is_some() { sites_near((place.lat, place.lon), place.half, &sites, d) } else { vec![] };
    let (checked, bad) = provenance(&all_defs(root, d)?, &places, &sites, place.half, d);
    let photo_hosts = photo_hosts(root)?;
    let ms = manifests(root, &places, place.half, d)?;
    let photos = photo_inputs(&ms, &photo_hosts, d);
    let report = json!({
        "test_place": test.map(|p| p.id.clone()),
        "min_distance_m": d.min_distance_m,
        "development_sites_too_near": near,
        "measured_on_entries": checked,
        "measured_on_violations": bad,
        "verification_photo_hosts": photo_hosts,
        "builder_photo_inputs": photos,
    });
    if !near.is_empty() || !bad.is_empty() || !photos.is_empty() {
        bail!("tuning and verification are not kept apart (EVL-089/090/027), so this verification would be against data tuned on or near it:\n{}", serde_json::to_string_pretty(&report)?);
    }
    Ok(report)
}

#[cfg(test)]
mod t {
    use super::*;

    fn def() -> &'static SplitDef {
        &super::super::def().split
    }
    fn site(id: &str, lat: f64, lon: f64) -> Site {
        Site { id: id.into(), country: String::new(), region: String::new(), kind: String::new(), lat, lon }
    }

    /// a development site a kilometre from a test place fails the guard; one a degree of latitude
    /// away (over 100 km) does not
    #[test]
    fn dev_sites_near_a_test_place_fail() {
        map::defs::init(&map::defs::test_root());
        let d = def();
        let near = sites_near((10.0, 20.0), 250.0, &[site("a", 10.009, 20.0), site("b", 11.0, 20.0)], d);
        assert_eq!(near.len(), 1, "{near:?}");
        assert!(near[0].starts_with("a "));
    }

    /// measured_on naming a test place, an unknown name, or a site near a test place is rejected;
    /// a far development site is accepted
    #[test]
    fn measured_on_rejects_test_places() {
        map::defs::init(&map::defs::test_root());
        let d = def();
        let places = map::places::all().unwrap();
        let p = &places[0];
        let sites = vec![site("far_site", p.lat + 1.0, p.lon), site("near_site", p.lat + 0.001, p.lon)];
        let defs: Vec<(String, toml::Value)> = vec![(
            "concepts/x".into(),
            toml::from_str(&format!("a = 1\nmeasured_on = [\"far_site\"]\n[t]\nb = 2\nmeasured_on = [\"{}\", \"nowhere\", \"near_site\"]\n", p.id)).unwrap(),
        )];
        let (n, bad) = provenance(&defs, &places, &sites, 250.0, d);
        assert_eq!(n, 4);
        assert_eq!(bad.len(), 3, "{bad:?}");
        assert!(bad.iter().all(|b| b.contains("t.measured_on")));
    }

    /// the definitions as they are: no calibrated value names a test place
    #[test]
    fn no_definition_value_is_measured_on_a_test_place() {
        map::defs::init(&map::defs::test_root());
        let d = def();
        let defs = all_defs(map::defs::root(), d).unwrap();
        let (_, bad) = provenance(&defs, &map::places::all().unwrap(), &map::places::sites().unwrap(), 0.0, d);
        assert!(bad.is_empty(), "{bad:?}");
    }

    /// a builder source on a verification photo host, or a photo adapter covering a test place,
    /// fails; a verification-role manifest on that host does not
    #[test]
    fn builder_photo_inputs_fail() {
        map::defs::init(&map::defs::test_root());
        let mut d = SplitDef { min_distance_m: 1.0, site_half_m: 1.0, provenance_key: String::new(), lists: vec![], photo_adapters: vec!["photos".into()] };
        let hosts = hosts(r#"{"near": "https://api.photos.example/2.0/photo/?lat={lat}", "x": "https://{tile}.cdn/"}"#);
        assert_eq!(hosts, vec!["api.photos.example".to_string()]);
        let m = |id: &str, role: &str, adapter: &str, text: &str, covers: bool| (id.to_string(), role.to_string(), adapter.to_string(), text.to_string(), covers);
        let ms = vec![m("a", "facts", "features", "https://api.photos.example/x", false), m("b", "verification", "features", "https://api.photos.example/x", true), m("c", "evidence", "photos", "", true), m("d", "evidence", "photos", "", false)];
        let bad = photo_inputs(&ms, &hosts, &d);
        assert_eq!(bad.len(), 2, "{bad:?}");
        d.photo_adapters.clear();
        assert_eq!(photo_inputs(&ms, &hosts, &d).len(), 1);
    }

    /// the sources as they are: the builder reads no verification photos
    #[test]
    fn the_builder_reads_no_verification_photos() {
        map::defs::init(&map::defs::test_root());
        let root = map::defs::root();
        let hosts = photo_hosts(root).unwrap();
        assert!(!hosts.is_empty());
        let ms = manifests(root, &map::places::all().unwrap(), 0.0, def()).unwrap();
        assert!(ms.len() > 1);
        let bad = photo_inputs(&ms, &hosts, def());
        assert!(bad.is_empty(), "{bad:?}");
    }
}
