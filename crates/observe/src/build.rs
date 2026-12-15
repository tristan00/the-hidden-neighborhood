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

/// Aggregate local census claims (`census_cell` preferred over `census_area`, then by priority)
/// into `map.meta.rates` so households and traffic use real local demographics instead of national averages.
fn census_rates(w: &mut World) {
    let cells: Vec<(bool, &map::claims::Claim)> = w
        .facts
        .get("census_cell")
        .iter()
        .chain(w.evidence.get("census_cell"))
        .map(|c| (true, c))
        .chain(w.facts.get("census_area").iter().chain(w.evidence.get("census_area")).map(|c| (false, c)))
        .collect();
    if cells.is_empty() {
        return;
    }
    // Prefer finer grid cells over area aggregates, and higher-priority claims within each tier,
    // per metric so a fine grid (e.g. Filosofi) wins where it publishes while a commune/region
    // table (e.g. INSEE RP vehicles) still fills metrics the grid omits.
    let wmean = |pick: &dyn Fn(&map::claims::Claim) -> Option<(f64, f64)>| -> Option<(f64, String)> {
        let mut best_rank: Option<(bool, i64)> = None;
        let (mut num, mut den) = (0.0, 0.0);
        let mut src = String::new();
        for &(is_cell, c) in &cells {
            if let Some((v, wt)) = pick(c) {
                if v.is_finite() && wt.is_finite() && wt > 0.0 {
                    let rank = (is_cell, c.priority);
                    if best_rank.is_none_or(|b| rank > b) {
                        best_rank = Some(rank);
                        num = v * wt;
                        den = wt;
                        src = c.source.clone();
                    } else if best_rank == Some(rank) {
                        num += v * wt;
                        den += wt;
                        if src.is_empty() {
                            src = c.source.clone();
                        }
                    }
                }
            }
        }
        (den > 0.0).then(|| (num / den, src))
    };
    let pos = |c: &map::claims::Claim, k: &str| c.f(k).filter(|x| *x >= 0.0);
    let pop = |c: &map::claims::Claim| c.f("population").filter(|x| *x > 0.0);
    let hh = |c: &map::claims::Claim| c.f("households").filter(|x| *x > 0.0).or_else(|| pop(c));
    // mean household size from 1..8+ person household buckets when no direct mean is published
    let hh_from_buckets = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        const BUCKETS: &[(&str, f64)] = &[
            ("households_1_person", 1.0),
            ("households_2_persons", 2.0),
            ("households_3_persons", 3.0),
            ("households_4_persons", 4.0),
            ("households_5_persons", 5.0),
            ("households_5_plus_persons", 5.4),
            ("households_6_persons", 6.0),
            ("households_6_plus_persons", 6.3),
            ("households_6_10_persons", 6.8),
            ("households_7_persons", 7.0),
            ("households_7_plus_persons", 7.3),
            ("households_8_plus_persons", 8.5),
            ("households_11_plus_persons", 12.0),
        ];
        let (mut people, mut total, mut hits) = (0.0, 0.0, 0usize);
        for (k, mult) in BUCKETS {
            if let Some(n) = pos(c, k) {
                people += n * mult;
                total += n;
                hits += 1;
            }
        }
        (hits >= 3 && total > 0.0).then(|| (people / total, total))
    };
    let owner_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let own = pos(c, "households_owner").or_else(|| Some(pos(c, "households_owned_outright")? + pos(c, "households_owned_mortgage")?))?;
        let tot = c
            .f("households")
            .filter(|x| *x > 0.0)
            .or_else(|| {
                let rent = pos(c, "households_rented").unwrap_or(0.0) + pos(c, "households_social_rented").unwrap_or(0.0) + pos(c, "households_private_rented").unwrap_or(0.0);
                (own + rent > 0.0).then_some(own + rent)
            })?;
        Some(((own / tot).clamp(0.0, 1.0), tot))
    };
    let no_car_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let z = pos(c, "households_0_vehicles")?;
        let tot = c.f("households").filter(|x| *x > 0.0)?;
        Some(((z / tot).clamp(0.0, 1.0), tot))
    };
    let two_cars_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let tot = c.f("households").filter(|x| *x > 0.0)?;
        if let (Some(z), Some(one)) = (pos(c, "households_0_vehicles"), pos(c, "households_1_vehicle")) {
            let unstated = pos(c, "households_vehicles_not_stated").unwrap_or(0.0);
            let stated = tot - unstated;
            if stated > 0.0 && stated >= z + one {
                return Some((((stated - z - one) / stated).clamp(0.0, 1.0), stated));
            }
        }
        let two_plus = pos(c, "households_2_plus_vehicles").or_else(|| {
            Some(pos(c, "households_2_vehicles")? + pos(c, "households_3_vehicles").unwrap_or(0.0) + pos(c, "households_3_plus_vehicles").unwrap_or(0.0) + pos(c, "households_4_plus_vehicles").unwrap_or(0.0))
        })?;
        Some(((two_plus / tot).clamp(0.0, 1.0), tot))
    };
    let children_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let tot = pop(c)?;
        if let Some(u18) = pos(c, "persons_0_17") {
            return Some(((u18 / tot).clamp(0.0, 1.0), tot));
        }
        // 5-year census age bands (e.g. UK ONS TS007A): 0-14 + 3/5 of 15-19 = ages 0-17
        let u18 = pos(c, "persons_0_4")? + pos(c, "persons_5_9")? + pos(c, "persons_10_14")? + 0.6 * pos(c, "persons_15_19")?;
        Some(((u18 / tot).clamp(0.0, 1.0), tot))
    };
    let seniors_from_counts = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        let tot = pop(c)?;
        if let Some(s65) = pos(c, "persons_65_plus") {
            return Some(((s65 / tot).clamp(0.0, 1.0), tot));
        }
        let s65 = pos(c, "persons_65_69")? + pos(c, "persons_70_74")? + pos(c, "persons_75_79")? + pos(c, "persons_80_84")? + pos(c, "persons_85_plus")?;
        Some(((s65 / tot).clamp(0.0, 1.0), tot))
    };
    // mean dwelling floor area (m2) from bracketed utility-area counts (e.g. SSB 06513)
    let area_from_buckets = |c: &map::claims::Claim| -> Option<(f64, f64)> {
        const BUCKETS: &[(&str, f64)] = &[
            ("dwellings_lt_30", 24.0),
            ("dwellings_30_39", 35.0),
            ("dwellings_40_49", 45.0),
            ("dwellings_50_59", 55.0),
            ("dwellings_60_79", 70.0),
            ("dwellings_80_99", 90.0),
            ("dwellings_100_119", 110.0),
            ("dwellings_120_139", 130.0),
            ("dwellings_140_159", 150.0),
            ("dwellings_160_179", 170.0),
            ("dwellings_180_199", 190.0),
            ("dwellings_200_249", 225.0),
            ("dwellings_250_299", 275.0),
            ("dwellings_300_plus", 330.0),
        ];
        let (mut area, mut total, mut hits) = (0.0, 0.0, 0usize);
        for (k, mid) in BUCKETS {
            if let Some(n) = pos(c, k) {
                area += n * mid;
                total += n;
                hits += 1;
            }
        }
        (hits >= 3 && total > 0.0).then(|| (area / total, total))
    };
    let mut added = 0usize;
    for (key, val) in [
        (
            "household_size",
            wmean(&|c| {
                c.f("household_size")
                    .filter(|x| *x > 0.0)
                    .map(|v| (v, hh(c).unwrap_or(1.0)))
                    .or_else(|| Some((pop(c)? / c.f("households").filter(|x| *x > 0.0)?, c.f("households")?)))
                    .or_else(|| hh_from_buckets(c))
            }),
        ),
        ("children_share", wmean(&|c| c.f("share_age_0_17").map(|v| (v.clamp(0.0, 1.0), pop(c).unwrap_or(1.0))).or_else(|| children_from_counts(c)))),
        ("seniors_share", wmean(&|c| c.f("share_age_65_plus").map(|v| (v.clamp(0.0, 1.0), pop(c).unwrap_or(1.0))).or_else(|| seniors_from_counts(c)))),
        (
            "owner_share",
            wmean(&|c| {
                c.f("owner_share")
                    .map(|v| (v.clamp(0.0, 1.0), hh(c).unwrap_or(1.0)))
                    .or_else(|| c.f("owner_pct").map(|v| ((v / 100.0).clamp(0.0, 1.0), hh(c).unwrap_or(1.0))))
                    .or_else(|| owner_from_counts(c))
            }),
        ),
        ("dwelling_m2", wmean(&|c| c.f("dwelling_m2").filter(|x| *x > 0.0).map(|v| (v, hh(c).unwrap_or(1.0))).or_else(|| area_from_buckets(c)))),
        ("no_car_share", wmean(&|c| c.f("no_car_share").map(|v| (v.clamp(0.0, 1.0), hh(c).unwrap_or(1.0))).or_else(|| no_car_from_counts(c)))),
        ("two_cars_share", wmean(&|c| c.f("two_cars_share").map(|v| (v.clamp(0.0, 1.0), hh(c).unwrap_or(1.0))).or_else(|| two_cars_from_counts(c)))),
    ] {
        if let Some((v, src)) = val {
            w.map.meta.rates.insert(key.to_string(), (v, src));
            added += 1;
        }
    }
    w.ledger.observe("census claims aggregated into local demographic rates", cells.len());
    w.ledger.observe("local demographic rates from census claims", added);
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

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::{ByKind, Claim, Geom};
    use serde_json::json;

    #[test]
    fn census_rates_aggregates_age_bands_and_dwelling_area_buckets() {
        let place = Place { lat: 59.89, lon: 10.76, half: 250.0, label: "test".into() };
        let claim = |src: &str, attrs: &[(&str, f64)]| Claim {
            source: src.into(),
            unit: src.into(),
            fid: "1".into(),
            kind: "census_area".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: attrs.iter().map(|(k, v)| ((*k).to_string(), json!(v))).collect(),
            priority: 0,
            attrs_only: false,
        };
        let ev = vec![
            claim("age_src", &[("population", 1000.0), ("persons_0_4", 50.0), ("persons_5_9", 60.0), ("persons_10_14", 60.0), ("persons_15_19", 50.0), ("persons_65_69", 50.0), ("persons_70_74", 40.0), ("persons_75_79", 30.0), ("persons_80_84", 20.0), ("persons_85_plus", 10.0)]),
            claim("area_src", &[("dwellings_30_39", 100.0), ("dwellings_60_79", 200.0), ("dwellings_80_99", 100.0)]),
        ];
        let mut w = World::new(place, ByKind::new(vec![]), ev, Ledger::default());
        census_rates(&mut w);
        let (ch, _) = w.map.meta.rates["children_share"];
        let (sr, _) = w.map.meta.rates["seniors_share"];
        let (m2, _) = w.map.meta.rates["dwelling_m2"];
        assert!((ch - 0.20).abs() < 1e-6, "expected 0.20 got {ch}");
        assert!((sr - 0.15).abs() < 1e-6, "expected 0.15 got {sr}");
        assert!((m2 - 66.25).abs() < 1e-6, "expected 66.25 got {m2}");
    }

    #[test]
    fn census_rates_prefers_higher_priority_and_reads_eurostat_and_owner_pct() {
        let place = Place { lat: 51.09, lon: 4.52, half: 250.0, label: "test".into() };
        let claim = |src: &str, prio: i64, attrs: &[(&str, f64)]| Claim {
            source: src.into(),
            unit: src.into(),
            fid: "1".into(),
            kind: "census_area".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: attrs.iter().map(|(k, v)| ((*k).to_string(), json!(v))).collect(),
            priority: prio,
            attrs_only: false,
        };
        let ev = vec![
            claim("eurostat_nuts3", -10, &[
                ("households", 100000.0),
                ("households_1_person", 30000.0),
                ("households_2_persons", 40000.0),
                ("households_3_persons", 15000.0),
                ("households_4_persons", 10000.0),
                ("households_5_persons", 3000.0),
                ("households_6_10_persons", 1900.0),
                ("households_11_plus_persons", 100.0),
                ("owner_pct", 68.0),
            ]),
            claim("local_muni", 0, &[("households", 5000.0), ("household_size", 2.8)]),
        ];
        let mut w = World::new(place, ByKind::new(vec![]), ev, Ledger::default());
        census_rates(&mut w);
        let (hh, src) = &w.map.meta.rates["household_size"];
        assert_eq!(src, "local_muni");
        assert!((*hh - 2.8).abs() < 1e-6);
        let (own, osrc) = &w.map.meta.rates["owner_share"];
        assert_eq!(osrc, "eurostat_nuts3");
        assert!((*own - 0.68).abs() < 1e-6);
    }

    #[test]
    fn census_cell_wins_shared_metrics_while_census_area_fills_missing_vehicles() {
        let place = Place { lat: 48.94, lon: 2.34, half: 250.0, label: "test".into() };
        let claim = |kind: &str, src: &str, attrs: &[(&str, f64)]| Claim {
            source: src.into(),
            unit: src.into(),
            fid: "1".into(),
            kind: kind.into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: attrs.iter().map(|(k, v)| ((*k).to_string(), json!(v))).collect(),
            priority: 0,
            attrs_only: false,
        };
        let ev = vec![
            claim("census_cell", "filosofi_200m", &[("population", 250.0), ("households", 100.0), ("households_owner", 30.0)]),
            claim("census_area", "insee_rp_vehicles", &[("households", 1000.0), ("households_0_vehicles", 530.0), ("households_1_vehicle", 380.0), ("households_2_plus_vehicles", 90.0)]),
        ];
        let mut w = World::new(place, ByKind::new(vec![]), ev, Ledger::default());
        census_rates(&mut w);
        assert_eq!(w.map.meta.rates["household_size"].1, "filosofi_200m");
        assert!((w.map.meta.rates["household_size"].0 - 2.5).abs() < 1e-6);
        assert_eq!(w.map.meta.rates["no_car_share"].1, "insee_rp_vehicles");
        assert!((w.map.meta.rates["no_car_share"].0 - 0.53).abs() < 1e-6);
        assert!((w.map.meta.rates["two_cars_share"].0 - 0.09).abs() < 1e-6);
    }
}

