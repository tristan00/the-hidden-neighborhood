//! Building a map: sources -> claims -> facts and evidence -> concepts in pipeline order -> map.

use crate::concepts;
use crate::core::defs;
use crate::core::fuse;
use crate::core::ledger::Ledger;
use crate::core::proj::Proj;
use crate::core::world::{Place, World};
use crate::sources;
use anyhow::{bail, Result};
use geo::{Area, BooleanOps};
use serde::Deserialize;
use std::time::Instant;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildDef {
    /// default half-size of the map square, metres
    pub half: f64,
    /// data is fetched this far beyond the square, so edges are built from real context
    pub margin: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pipeline {
    pub build: Vec<String>,
}

pub fn build(place: Place, ledger: Ledger) -> (Result<crate::core::map::Map>, Ledger) {
    build_with(place, ledger, |_| {})
}

/// Build, letting `adjust` change what the sources delivered before anything uses it (held-out
/// verification withholds data this way).
pub fn build_with(place: Place, ledger: Ledger, adjust: impl FnOnce(&mut sources::Fetched)) -> (Result<crate::core::map::Map>, Ledger) {
    let mut ledger = ledger;
    let res = (|| -> Result<World> {
        let d: BuildDef = defs::load("build")?;
        let t = Instant::now();
        let proj = Proj::new(place.lat, place.lon);
        let mut fetched = sources::fetch_all(&defs::root().join("sources"), &proj, place.half + d.margin, &mut ledger)?;
        adjust(&mut fetched);
        ledger.stage("sources", t);
        assemble(place, fetched, std::mem::take(&mut ledger))
    })();
    match res {
        Ok(mut w) => {
            let map = std::mem::take(&mut w.map);
            (Ok(map), std::mem::take(&mut w.ledger))
        }
        Err(e) => (Err(e), ledger),
    }
}

/// Fuse what the sources delivered and run every concept in pipeline order.
pub fn assemble(place: Place, fetched: sources::Fetched, ledger: Ledger) -> Result<World> {
    assemble_until(place, fetched, ledger, None)
}

/// As `assemble`, stopping after the concept `until` (held-out checks of what earlier concepts make
/// need not run the rest).
pub fn assemble_until(place: Place, fetched: sources::Fetched, mut ledger: Ledger, until: Option<&str>) -> Result<World> {
    let t = Instant::now();
    let facts = fuse::fuse(fetched.facts, &mut ledger);
    ledger.stage("fusion", t);
    if facts.get("road").is_empty() {
        bail!("no source produced any road for this place; refusing to build a map without streets");
    }
    let mut w = World::new(place, facts, fetched.evidence, ledger);
    w.rasters = fetched.rasters;
    let t = Instant::now();
    crate::core::register::run(&mut w.rasters, w.half, &mut w.ledger)?;
    w.ledger.stage("registration", t);
    w.map.meta.attribution = fetched.attribution;
    if let Some(dir) = std::env::var_os("MAPMAKER_DUMP_RASTERS") {
        std::fs::create_dir_all(&dir)?;
        for r in &w.rasters {
            r.dump(std::path::Path::new(&dir))?;
        }
    }
    let p: Pipeline = defs::load("pipeline")?;
    if let Some(u) = until.filter(|u| !p.build.iter().any(|n| n == u)) {
        bail!("no concept {u} in defs/pipeline.toml");
    }
    for name in &p.build {
        let t = Instant::now();
        concepts::run(name, &mut w)?;
        w.ledger.stage(name, t);
        if until == Some(name.as_str()) {
            break;
        }
    }
    finish(&mut w);
    Ok(w)
}

/// Keep buildings reaching into the square, renumber them, and write the lots.
fn finish(w: &mut World) {
    let mut remap = vec![usize::MAX; w.bld.len()];
    for (i, b) in w.bld.iter().enumerate() {
        // a building reaching into the square is in the map whole (a share rule would drop a large one on the edge)
        if b.poly.intersection(&w.bounds).unsigned_area() > crate::core::gx::gd().sliver_area {
            remap[i] = w.map.buildings.len();
            let mut rec = b.b.clone();
            rec.id = w.map.buildings.len();
            w.map.buildings.push(rec);
        }
    }
    let keep = |i: &usize| (remap[*i] != usize::MAX).then(|| remap[*i]);
    w.map.lots = w
        .lots
        .iter()
        .map(|l| {
            let mut r = l.rec.clone();
            r.house = l.house.and_then(|i| keep(&i));
            r.buildings = r.buildings.iter().filter_map(keep).collect();
            r
        })
        .collect();
    let m = &mut w.map.meta;
    m.lat = w.place.lat;
    m.lon = w.place.lon;
    m.half_size = w.half;
    m.label = w.place.label.clone();
    m.generated_by = format!("mapmaker {}", env!("CARGO_PKG_VERSION"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::claims::{Claim, Geom};
    use geo::{Coord, LineString, MultiPolygon, Polygon};
    use serde_json::{json, Value};
    use std::collections::BTreeMap;

    fn claim(kind: &str, fid: &str, geom: Geom, attrs: &[(&str, Value)]) -> Claim {
        Claim {
            source: "test".into(),
            unit: format!("test-{kind}"),
            fid: fid.into(),
            kind: kind.into(),
            geom,
            attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<BTreeMap<_, _>>(),
            priority: 0,
            attrs_only: false,
        }
    }
    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Geom {
        let r = vec![Coord { x: x0, y: y0 }, Coord { x: x1, y: y0 }, Coord { x: x1, y: y1 }, Coord { x: x0, y: y1 }, Coord { x: x0, y: y0 }];
        Geom::Area(MultiPolygon::new(vec![Polygon::new(LineString::new(r), vec![])]))
    }
    fn line(p: &[(f64, f64)]) -> Geom {
        Geom::Line(p.iter().map(|&(x, y)| Coord { x, y }).collect())
    }

    /// A synthetic block, built with no network through the whole pipeline: every coherence check
    /// passes, and nothing is assumed (no fence, no gate, no tree, no prop without a source).
    #[test]
    fn synthetic_block_is_coherent_and_assumes_nothing() {
        defs::init(&defs::test_root());
        let mut facts = vec![
            claim("road", "r1", line(&[(-120.0, 0.0), (120.0, 0.0)]), &[("class", json!("residential")), ("name", json!("First Street"))]),
            claim("road", "r2", line(&[(0.0, 0.0), (0.0, 120.0)]), &[("class", json!("residential")), ("name", json!("Cross Street"))]),
        ];
        // two rows of parcels north of First Street, either side of Cross Street, each with a house
        let mut n = 0;
        for (x0, x1) in [(-90.0, -60.0), (-60.0, -30.0), (-30.0, -8.0), (8.0, 30.0), (30.0, 60.0), (60.0, 90.0)] {
            n += 1;
            facts.push(claim("parcel", &format!("p{n}"), rect(x0, 8.0, x1, 48.0), &[("use", json!("single family dwelling"))]));
            let (cx, w) = ((x0 + x1) / 2.0, ((x1 - x0) * 0.5f64).min(12.0));
            facts.push(claim("building", &format!("b{n}"), rect(cx - w / 2.0, 18.0, cx + w / 2.0, 28.0), &[("building", json!("house")), ("height", json!(7.0))]));
        }
        let fetched = sources::Fetched { facts: facts.clone(), evidence: vec![], rasters: vec![], attribution: vec![] };
        let place = Place { lat: 40.0, lon: -83.0, half: 100.0, label: "synthetic".into() };
        let w = assemble(place, fetched, Ledger::default()).expect("the synthetic block builds");
        let m = &w.map;
        assert!(m.streets.len() >= 2, "streets: {}", m.streets.len());
        assert_eq!(m.buildings.len(), 6);
        assert!(m.lots.len() >= 6, "lots: {}", m.lots.len());
        assert!(!m.surfaces.is_empty());
        // nothing assumed: no source gave barriers, trees, props or shrubs
        assert!(m.barriers.is_empty(), "barriers assumed: {}", m.barriers.len());
        assert!(m.trees.is_empty(), "trees assumed: {}", m.trees.len());
        assert!(m.props.is_empty(), "props assumed: {}", m.props.len());
        assert!(m.shrubs.is_empty(), "shrubs assumed: {}", m.shrubs.len());
        // no driveway, gate or front walk without a source or imagery that shows one
        assert!(m.surfaces.iter().all(|s| s.kind != "driveway"), "driveways assumed: {:?}", m.surfaces.iter().map(|s| s.kind.clone()).collect::<Vec<_>>());
        assert!(m.barriers.iter().all(|b| b.gates.is_empty()));
        let checks = crate::verify::coherence::check_map(m).unwrap();
        for c in &checks {
            assert!(c.failed.is_empty(), "{}: {:?}", c.name, c.failed);
        }
        // sources that disagree with the street: a tree mapped in the road is left out, one in a yard
        // kept; a fence mapped across the road keeps only its parts off the carriageway
        facts.push(claim("tree", "t_road", Geom::Point(Coord { x: 40.0, y: 0.5 }), &[]));
        facts.push(claim("tree", "t_yard", Geom::Point(Coord { x: 45.0, y: 40.0 }), &[]));
        facts.push(claim("barrier", "f_cross", line(&[(70.0, 30.0), (70.0, -30.0)]), &[("type", json!("fence"))]));
        let fetched = sources::Fetched { facts, evidence: vec![], rasters: vec![], attribution: vec![] };
        let place = Place { lat: 40.0, lon: -83.0, half: 100.0, label: "synthetic".into() };
        let w = assemble(place, fetched, Ledger::default()).expect("the block with conflicts builds");
        let m = &w.map;
        assert_eq!(m.trees.len(), 1, "trees: {:?}", m.trees.iter().map(|t| t.p).collect::<Vec<_>>());
        assert!((m.trees[0].p[1] - 40.0).abs() < 0.01);
        assert!(m.barriers.len() >= 1 && m.barriers.iter().all(|b| b.line.iter().all(|p| p[1].abs() > 2.0)), "fence pieces: {:?}", m.barriers.iter().map(|b| b.line.clone()).collect::<Vec<_>>());
        for c in crate::verify::coherence::check_map(m).unwrap() {
            assert!(c.failed.is_empty(), "{}: {:?}", c.name, c.failed);
        }
        // the checks looked at the block: its streets, lots and houses
        let tested = |name: &str| checks.iter().find(|c| c.name == name).map(|c| c.tested).unwrap_or(0);
        assert!(tested("streets run on their carriageway") >= 2);
        assert!(tested("lots reach a street") >= 6);
        assert_eq!(tested("buildings clear of carriageways"), 6);
    }
}
