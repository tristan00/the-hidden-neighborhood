//! Building a map: sources -> claims -> facts and evidence -> concepts in pipeline order -> map.

use map::defs;
use crate::fuse;
use map::ledger::Ledger;
use map::proj::Proj;
use crate::world::{Place, World};
use sources;
use anyhow::{anyhow, bail, Result};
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
    /// run by crates/fill and crates/game
    #[serde(default)]
    pub fill: Vec<String>,
    #[serde(default)]
    pub game: Vec<String>,
}

/// Runs the concept a pipeline names, or None if no concept has that name (crates/concepts).
pub type Concepts = dyn Fn(&str, &mut World) -> Option<Result<()>> + Sync;

pub fn build(place: Place, ledger: Ledger, concepts: &Concepts) -> (Result<map::schema::Map>, Ledger) {
    build_with(place, ledger, concepts, |_| {})
}

/// Build, letting `adjust` change what the sources delivered before anything uses it (held-out
/// verification withholds data this way).
pub fn build_with(place: Place, ledger: Ledger, concepts: &Concepts, adjust: impl FnOnce(&mut sources::Fetched)) -> (Result<map::schema::Map>, Ledger) {
    let mut ledger = ledger;
    let res = (|| -> Result<World> {
        let d: BuildDef = defs::load("build")?;
        let t = Instant::now();
        let proj = Proj::new(place.lat, place.lon);
        let mut fetched = sources::fetch_all(&defs::root().join("sources"), &proj, place.half + d.margin, &mut ledger)?;
        adjust(&mut fetched);
        ledger.stage("sources", t);
        assemble(place, fetched, std::mem::take(&mut ledger), concepts)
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
pub fn assemble(place: Place, fetched: sources::Fetched, ledger: Ledger, concepts: &Concepts) -> Result<World> {
    assemble_until(place, fetched, ledger, None, concepts)
}

/// As `assemble`, stopping after the concept `until` (held-out checks of what earlier concepts make
/// need not run the rest).
pub fn assemble_until(place: Place, mut fetched: sources::Fetched, mut ledger: Ledger, until: Option<&str>, concepts: &Concepts) -> Result<World> {
    // registration first: rasters onto their references, then each vector source as a whole onto
    // the lidar or another kind, so fusion and every concept read registered data
    let t = Instant::now();
    crate::register::run(&mut fetched.rasters, place.half, &mut ledger)?;
    crate::register_vector::run(&mut fetched.facts, &fetched.rasters, place.half, &mut ledger)?;
    ledger.stage("registration", t);
    let t = Instant::now();
    let facts = fuse::fuse(fetched.facts, &fetched.authority, &mut ledger);
    ledger.stage("fusion", t);
    let mut w = World::new(place, facts, fetched.evidence, ledger);
    w.rasters = fetched.rasters;
    w.map.meta.attribution = fetched.attribution;
    w.map.meta.known = fetched.complete;
    transit(&mut w)?;
    // a trained model's rates for the whole place (sources::trained site_rate claims)
    for c in w.facts.get("site_rate") {
        for (k, v) in c.attrs.iter().filter(|(k, _)| !k.ends_with(":inferred")) {
            if let Some(x) = v.as_f64() {
                let by = c.attrs.get(&format!("{k}:inferred")).and_then(|b| b.as_str()).unwrap_or(&c.source).to_string();
                w.map.meta.rates.insert(k.clone(), (x, by));
            }
        }
    }
    census_rates(&mut w);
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
        concepts(name, &mut w).unwrap_or_else(|| Err(anyhow!("pipeline names concept {name:?}, which does not exist")))?;
        w.ledger.stage(name, t);
        if until == Some(name.as_str()) {
            break;
        }
    }
    crate::features::dump(&w)?;
    finish(&mut w);
    if until.is_none() {
        crate::survival::run(&mut w)?;
    }
    Ok(w)
}

/// Keep buildings reaching into the square, renumber them, and write the lots.
fn census_rates(w: &mut World) {
    let cells: Vec<&map::claims::Claim> = w.facts.get("census_cell").iter().chain(w.evidence.get("census_cell")).collect();
    if cells.is_empty() {
        return;
    }
    let src = cells[0].source.clone();
    let wmean = |pick: &dyn Fn(&map::claims::Claim) -> Option<(f64, f64)>| -> Option<f64> {
        let (mut num, mut den) = (0.0, 0.0);
        for c in &cells {
            if let Some((v, wt)) = pick(c) {
                if v.is_finite() && wt.is_finite() && wt > 0.0 {
                    num += v * wt;
                    den += wt;
                }
            }
        }
        (den > 0.0).then(|| num / den)
    };
    let pop = |c: &map::claims::Claim| c.f("population").filter(|x| *x > 0.0);
    let hh = |c: &map::claims::Claim| c.f("households").filter(|x| *x > 0.0).or_else(|| pop(c));
    let mut added = 0usize;
    for (key, val) in [
        ("household_size", wmean(&|c| c.f("household_size").filter(|x| *x > 0.0).map(|v| (v, hh(c).unwrap_or(1.0))).or_else(|| Some((pop(c)? / c.f("households").filter(|x| *x > 0.0)?, c.f("households")?))))),
        ("children_share", wmean(&|c| Some((c.f("share_age_0_17")?.clamp(0.0, 1.0), pop(c)?)))),
        ("seniors_share", wmean(&|c| Some((c.f("share_age_65_plus")?.clamp(0.0, 1.0), pop(c)?)))),
        ("owner_share", wmean(&|c| c.f("owner_share").map(|v| (v.clamp(0.0, 1.0), hh(c).unwrap_or(1.0))).or_else(|| Some(((c.f("households_owner")? / c.f("households").filter(|x| *x > 0.0)?).clamp(0.0, 1.0), c.f("households")?))))),
        ("dwelling_m2", wmean(&|c| Some((c.f("dwelling_m2").filter(|x| *x > 0.0)?, hh(c).unwrap_or(1.0))))),
    ] {
        if let Some(v) = val {
            w.map.meta.rates.insert(key.to_string(), (v, src.clone()));
            added += 1;
        }
    }
    w.ledger.observe("census grid cells aggregated into local demographic rates", cells.len());
    w.ledger.observe("local demographic rates from census grid cells", added);
}

fn finish(w: &mut World) {
    let mut remap = vec![usize::MAX; w.bld.len()];
    for (i, b) in w.bld.iter().enumerate() {
        // a building reaching into the square is in the map whole (a share rule would drop a large one on the edge)
        if b.poly.intersection(&w.bounds).unsigned_area() > map::gx::gd().sliver_area {
            remap[i] = w.map.buildings.len();
            let mut rec = b.b.clone();
            rec.id = w.map.buildings.len();
            w.map.buildings.push(rec);
        }
    }
    let keep = |i: &usize| (remap[*i] != usize::MAX).then(|| remap[*i]);
    // a building attached to another refers to it by its index while the map is built
    for b in w.map.buildings.iter_mut() {
        b.attached_to = b.attached_to.and_then(|i| keep(&i));
    }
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

#[derive(serde::Deserialize)]
struct Periods {
    period: Vec<Period>,
}

#[derive(serde::Deserialize)]
struct Period {
    name: String,
    from_h: f64,
    to_h: f64,
}

/// the timetable sources' stops on the map, with their headways per period (defs/transit.toml)
fn transit(w: &mut World) -> anyhow::Result<()> {
    let d: Periods = map::defs::load("transit")?;
    let mut out = vec![];
    for c in w.facts.get("transit_stop") {
        let Some(p) = c.point() else { continue };
        if !w.in_bounds(p) {
            continue;
        }
        let hw = c.attrs.get("headway_s").and_then(|v| v.as_object());
        let headways = d.period.iter().filter_map(|q| hw.and_then(|h| h.get(&q.name)).and_then(|v| v.as_f64()).map(|s| [q.from_h, q.to_h, s])).collect();
        out.push(map::schema::TransitStop { p: [p.x, p.y], name: c.s("name").unwrap_or("").into(), mode: c.s("mode").unwrap_or("").into(), routes: c.s("routes").unwrap_or("").into(), headways, source: c.source.clone() });
    }
    w.ledger.observe("transit stops with a timetable", out.len());
    w.map.transit = out;
    Ok(())
}

