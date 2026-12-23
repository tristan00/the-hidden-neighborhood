pub mod address;
pub mod arcgis;
pub mod citygml;
pub mod area_table;
pub mod csv_points;
mod dist_table;
mod discover;
pub mod features;
pub mod climate;
pub mod gbif;
pub mod gbif_species;
pub mod gtfs;
pub mod json_records;
pub mod place;
pub use sources_core::net::hash_bytes;
pub mod wikidata;
pub mod geojsonl;
pub mod gml;
pub mod join;
pub mod mvt;
pub mod mvt_stitch;
pub mod ogr;
pub mod osm;
pub mod pmtiles;
pub mod probe;
pub mod street_photos;
pub mod street_read;
pub mod protobuf;

pub use probe::{probe, probe_all};

pub use sources_core::{cache, countries, geocode, manifest, net, Got};
pub use sources_points::{copc, ept, las_tiles};
pub use sources_raster::{ecw, image, model, stac, strip_tiff, terrarium, tiles, wms, xyz};

use map::claims::Claim;
use map::ledger::{Ledger, ProgressEvent, Status};
use sources_core::manifest::{load_all, Manifest};
use map::proj::Proj;
use map::raster::Raster;
use std::collections::BTreeMap;
use anyhow::{bail, Result};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone)]
pub struct Fetched {
    pub facts: Vec<Claim>,
    pub evidence: Vec<Claim>,
    pub rasters: Vec<Raster>,
    pub attribution: Vec<String>,
    pub complete: BTreeMap<String, Vec<String>>,
    pub authority: BTreeMap<String, BTreeMap<String, i64>>,
    pub ml_stats: BTreeMap<String, serde_json::Value>,
}

pub(crate) fn fetch_one_stats(m: &Manifest, proj: &Proj, half: f64, rasters: &[Raster], claims: &[Claim]) -> Result<(Got, Option<serde_json::Value>)> {
    let h = m.radius_m.unwrap_or(half);
    match m.adapter.as_str() {
        "model" => model::fetch_with_stats(m, proj, h, rasters),
        "street_read" => street_read::fetch_with_stats(m, proj, h, claims),
        _ => fetch_one(m, proj, half, rasters, claims).map(|g| (g, None)),
    }
}

pub(crate) fn fetch_one(m: &Manifest, proj: &Proj, half: f64, rasters: &[Raster], claims: &[Claim]) -> Result<Got> {
    let half = m.radius_m.unwrap_or(half);
    let got = match m.adapter.as_str() {
        "osm" => osm::fetch(m, proj, half),
        "citygml" => citygml::fetch(m, proj, half),
        "arcgis_discover" => arcgis::fetch(m, proj, half),
        "geojsonl_quadkey" => geojsonl::fetch(m, proj, half),
        "arcgis_image" => image::fetch(m, proj, half),
        "tiff_strips" => strip_tiff::fetch(m, proj, half),
        "arcgis_tiles_discover" => tiles::fetch(m, proj, half),
        "model" => model::fetch(m, proj, half, rasters),
        "ept" => ept::fetch(m, proj, half),
        "copc_index" => copc::fetch(m, proj, half),
        "las_tiles" => las_tiles::fetch(m, proj, half),
        "ecw_tiles" => ecw::fetch(m, proj, half),
        "features" => features::fetch(m, proj, half),
        "gbif_facets" => gbif::fetch(m, proj, half),
        "gbif_species" if m.role == "game" => gbif::fetch_species(m, proj, half),
        "xyz" => xyz::fetch(m, proj, half),
        "wms" => wms::fetch(m, proj, half),
        "pmtiles" => pmtiles::fetch(m, proj, half),
        "terrarium" => terrarium::fetch(m, proj, half),
        "gml_wfs" => gml::fetch(m, proj, half),
        "stac_cog" => stac::fetch(m, proj, half),
        "join" => join::fetch(m, proj, half),
        "wikidata" => wikidata::fetch(m, proj, half, claims),
        "place" => place::fetch(m, proj, half, claims),
        "climatology" => climate::fetch(m, proj, half),
        "gbif_species" => gbif_species::fetch(m, proj, half),
        "json_records" => json_records::fetch(m, proj, half),
        "csv_points" => csv_points::fetch(m, proj, half),
        "street_photos" => street_photos::fetch(m, proj, half),
        "street_read" => street_read::fetch(m, proj, half, claims),
        "gtfs" => gtfs::fetch(m, proj, half),
        "area_table" => area_table::fetch(m, proj, half),
        "dist_table" => dist_table::fetch(m, proj, half),
        "discover" => discover::fetch(m, proj, half),
        a => bail!("{}: unknown adapter {a}", m.id),
    }?;
    if m.role == "raster" && m.raster_name() == "ortho" {
        if let Got::Raster(ref r, _, _) = got {
            if let Err(why) = map::raster::validate_rgb_ortho(r) {
                return Ok(Got::Nothing(format!("invalid RGB ortho: {why}")));
            }
        }
    }
    Ok(got)
}

pub fn fetch_game(dir: &Path, proj: &Proj, half: f64, ledger: &mut Ledger) -> Result<Vec<Claim>> {
    let ms: Vec<Manifest> = load_all(dir)?.into_iter().filter(|m| m.role == "game").collect();
    let (s, w, n, e) = proj.bbox(half);
    let country = if ms.iter().any(|m| !m.countries.is_empty()) {
        sources_core::countries::at((s + n) / 2.0, (w + e) / 2.0).unwrap_or_else(|e| {
            eprintln!("country lookup failed ({e:#}); country-gated game sources skipped");
            None
        })
    } else {
        None
    };
    let mut out = vec![];
    for m in ms {
        if ledger.is_cancelled() {
            bail!("cancelled");
        }
        if !m.covers(s, w, n, e, country.as_deref()) {
            ledger.source(&m.id, Status::OutOfCoverage, 0, std::time::Duration::ZERO, "");
            continue;
        }
        ledger.emit(ProgressEvent::SourceStarted { id: m.id.clone() });
        let t = Instant::now();
        let got = match fetch_one(&m, proj, half, &[], &[]) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("game source {} failed and is left out: {e:#}", m.id);
                let took = t.elapsed();
                ledger.source(&m.id, Status::Failed, 0, took, format!("{e:#}"));
                ledger.emit(ProgressEvent::SourceDone { id: m.id.clone(), status: Status::Failed, claims: 0, secs: took.as_secs_f64() });
                continue;
            }
        };
        let took = t.elapsed();
        match got {
            Got::Claims(c, hit, note) => {
                let status = if hit { Status::Cached } else { Status::Fetched };
                let count = c.len();
                ledger.source(&m.id, status.clone(), count, took, note);
                ledger.emit(ProgressEvent::SourceDone { id: m.id.clone(), status, claims: count, secs: took.as_secs_f64() });
                out.extend(c);
            }
            Got::Nothing(why) => {
                ledger.source(&m.id, Status::Empty, 0, took, why);
                ledger.emit(ProgressEvent::SourceDone { id: m.id.clone(), status: Status::Empty, claims: 0, secs: took.as_secs_f64() });
            }
            Got::Raster(..) => bail!("{}: a game source gives claims, not a raster", m.id),
        }
    }
    Ok(out)
}

#[derive(serde::Deserialize)]
struct Workers {
    model_workers: usize,
}

pub fn fetch_all(dir: &Path, proj: &Proj, half: f64, ledger: &mut Ledger) -> Result<Fetched> {
    let models_dir = map::defs::root().join("defs/models");
    let loaded = if dir.file_name().and_then(|s| s.to_str()) == Some("sources") && models_dir.is_dir() {
        sources_core::manifest::load_all_dirs(&[dir, &models_dir])?
    } else {
        load_all(dir)?
    };
    let ms: Vec<Manifest> = loaded.into_iter().filter(|m| m.role != "verification" && m.role != "game").collect();
    let (s, w, n, e) = proj.bbox(half);
    let country = if ms.iter().any(|m| !m.countries.is_empty()) {
        match sources_core::countries::at((s + n) / 2.0, (w + e) / 2.0) {
            Ok(c) => c,
            Err(e) => {
                ledger.gap("country lookup", format!("country lookup failed ({e:#}); country-gated sources skipped"));
                None
            }
        }
    } else {
        None
    };
    if let Some(c) = &country {
        ledger.param("place.country", serde_json::json!(c), true, 1);
    }
    let (cover, out): (Vec<Manifest>, Vec<Manifest>) = ms.into_iter().partition(|m| m.covers(s, w, n, e, country.as_deref()));
    for m in &out {
        ledger.source(&m.id, Status::OutOfCoverage, 0, std::time::Duration::ZERO, "");
    }
    if ledger.is_cancelled() {
        bail!("cancelled");
    }
    ledger.emit(ProgressEvent::SourcesPlanned { total: cover.len() });
    let (joins, cover): (Vec<Manifest>, Vec<Manifest>) = cover.into_iter().partition(|m| m.adapter == "join");
    let (models, cover): (Vec<Manifest>, Vec<Manifest>) = cover.into_iter().partition(|m| m.adapter == "model" || m.adapter == "street_read");
    let (readers, direct): (Vec<Manifest>, Vec<Manifest>) = cover.into_iter().partition(|m| !m.reads.is_empty());
    let workers: Workers = map::defs::load("model_sources")?;
    let gives = |m: &Manifest| m.provides.clone().unwrap_or_else(|| m.id.clone());
    let needs = |m: &Manifest| -> Vec<String> {
        let mut v: Vec<String> = m.params.get("input").and_then(|x| x.as_str()).map(String::from).into_iter().collect();
        for pl in m.params.get("planes").and_then(|x| x.as_array()).into_iter().flatten() {
            if let Some(n) = pl.get("source").and_then(|x| x.as_str()) {
                v.push(n.to_string());
            }
        }
        v.extend(m.unless.iter().cloned());
        v
    };
    let all: Vec<Manifest> = direct.iter().chain(&models).cloned().collect();
    let providers = |m: &Manifest| -> Vec<String> {
        let need = needs(m);
        let mut wait: Vec<String> = all.iter().filter(|p| p.id != m.id && (need.contains(&gives(p)) || m.reads.contains(&p.id))).map(|p| p.id.clone()).collect();
        wait.sort();
        wait.dedup();
        wait
    };
    let mut left: Vec<&Manifest> = models.iter().collect();
    while !left.is_empty() {
        let ids: Vec<String> = left.iter().map(|m| m.id.clone()).collect();
        let before = left.len();
        left.retain(|m| providers(m).iter().any(|p| ids.contains(p)));
        if left.len() == before {
            bail!("model sources wait on each other in a loop: {:?}", ids);
        }
    }
    struct State {
        results: Vec<(Manifest, Result<(Got, Option<serde_json::Value>)>, std::time::Duration)>,
        finished: std::collections::BTreeSet<String>,
        skipped: Vec<(String, String)>,
        running: usize,
    }
    let given = |st: &State| -> std::collections::BTreeSet<String> {
        st.results.iter().filter_map(|(_, r, _)| match r {
            Ok((Got::Raster(r, ..), _)) => Some(r.source.clone()),
            _ => None,
        }).collect()
    };
    let st = Mutex::new(State { results: vec![], finished: Default::default(), skipped: vec![], running: 0 });
    let cv = std::sync::Condvar::new();
    let ledger_ref: &Ledger = &*ledger;
    std::thread::scope(|sc| {
        let (st, cv) = (&st, &cv);
        let done = move |m: &Manifest, r: Option<(Result<(Got, Option<serde_json::Value>)>, std::time::Duration)>, skip: Option<String>| {
            let ev = match (&r, &skip) {
                (Some((Ok((Got::Claims(c, hit, _), _)), t)), _) => ProgressEvent::SourceDone {
                    id: m.id.clone(),
                    status: if *hit { Status::Cached } else { Status::Fetched },
                    claims: c.len(),
                    secs: t.as_secs_f64(),
                },
                (Some((Ok((Got::Raster(_, hit, _), _)), t)), _) => ProgressEvent::SourceDone {
                    id: m.id.clone(),
                    status: if *hit { Status::Cached } else { Status::Fetched },
                    claims: 1,
                    secs: t.as_secs_f64(),
                },
                (Some((Ok((Got::Nothing(_), _)), t)), _) => ProgressEvent::SourceDone {
                    id: m.id.clone(),
                    status: Status::Empty,
                    claims: 0,
                    secs: t.as_secs_f64(),
                },
                (Some((Err(e), t)), _) => ProgressEvent::SourceDone {
                    id: m.id.clone(),
                    status: if sources_core::python::is_timeout(e) { Status::TimedOut } else { Status::Failed },
                    claims: 0,
                    secs: t.as_secs_f64(),
                },
                (None, _) => ProgressEvent::SourceDone {
                    id: m.id.clone(),
                    status: Status::Empty,
                    claims: 0,
                    secs: 0.0,
                },
            };
            ledger_ref.emit(ev);
            let mut g = st.lock().unwrap();
            match (r, skip) {
                (Some((r, t)), _) => g.results.push((m.clone(), r, t)),
                (None, Some(why)) => g.skipped.push((m.id.clone(), why)),
                (None, None) => {}
            }
            g.finished.insert(m.id.clone());
            cv.notify_all();
        };
        for m in &direct {
            let my_raster = (m.role == "raster").then(|| gives(m));
            let mut wait: Vec<String> = direct
                .iter()
                .filter(|p| {
                    p.id != m.id
                        && ((p.unless.is_empty() && m.unless.contains(&gives(p)))
                            || (my_raster.as_deref() == Some(gives(p).as_str())
                                && p.role == "raster"
                                && p.unless.is_empty()
                                && p.priority > m.priority))
                })
                .map(|p| p.id.clone())
                .collect();
            wait.sort();
            wait.dedup();
            let mut skip_if: Vec<String> = m.unless.clone();
            if let Some(ref rname) = my_raster {
                if direct.iter().any(|p| p.id != m.id && p.role == "raster" && p.unless.is_empty() && gives(p) == *rname && p.priority > m.priority) {
                    skip_if.push(rname.clone());
                }
            }
            sc.spawn(move || {
                if ledger_ref.is_cancelled() {
                    return done(m, None, Some("cancelled".into()));
                }
                if !wait.is_empty() {
                    let g = cv.wait_while(st.lock().unwrap(), |s| !ledger_ref.is_cancelled() && !wait.iter().all(|i| s.finished.contains(i))).unwrap();
                    if ledger_ref.is_cancelled() {
                        drop(g);
                        return done(m, None, Some("cancelled".into()));
                    }
                    let have = given(&g);
                    drop(g);
                    let by: Vec<&String> = skip_if.iter().filter(|u| have.contains(*u)).collect();
                    if !by.is_empty() {
                        return done(m, None, Some(format!("not fetched: {by:?} given here by higher-priority sources")));
                    }
                }
                if ledger_ref.is_cancelled() {
                    return done(m, None, Some("cancelled".into()));
                }
                ledger_ref.emit(ProgressEvent::SourceStarted { id: m.id.clone() });
                let t = Instant::now();
                let r = fetch_one_stats(m, proj, half, &[], &[]);
                done(m, Some((r, t.elapsed())), None);
            });
        }
        for m in &models {
            let (wait, need) = (providers(m), needs(m));
            let n = workers.model_workers.max(1);
            sc.spawn(move || {
                let mut g = cv.wait_while(st.lock().unwrap(), |s| !ledger_ref.is_cancelled() && (!wait.iter().all(|i| s.finished.contains(i)) || s.running >= n)).unwrap();
                if ledger_ref.is_cancelled() {
                    drop(g);
                    return done(m, None, Some("cancelled".into()));
                }
                let have = given(&g);
                let by: Vec<&String> = m.unless.iter().filter(|u| have.contains(*u)).collect();
                if !by.is_empty() {
                    drop(g);
                    return done(m, None, Some(format!("not run: {by:?} given here by other sources")));
                }
                let inputs: Vec<Raster> = need.iter().filter_map(|nm| {
                    g.results.iter().filter_map(|(p, r, _)| match r {
                        Ok((Got::Raster(r, ..), _)) if &r.source == nm => Some((p.priority, r)),
                        _ => None,
                    }).max_by(|a, b| a.0.cmp(&b.0).then(b.1.pixel_m().total_cmp(&a.1.pixel_m()))).map(|(_, r)| r.clone())
                }).collect();
                let given: Vec<Claim> = if m.reads.is_empty() {
                    vec![]
                } else {
                    g.results
                        .iter()
                        .filter(|(p, _, _)| m.reads.contains(&p.id))
                        .flat_map(|(_, r, _)| match r {
                            Ok((Got::Claims(cs, ..), _)) => cs.as_slice(),
                            _ => &[],
                        })
                        .cloned()
                        .collect()
                };
                g.running += 1;
                drop(g);
                ledger_ref.emit(ProgressEvent::SourceStarted { id: m.id.clone() });
                let t = Instant::now();
                let r = fetch_one_stats(m, proj, half, &inputs, &given);
                st.lock().unwrap().running -= 1;
                done(m, Some((r, t.elapsed())), None);
            });
        }
        let known_ids: std::collections::BTreeSet<&str> = all.iter().map(|p| p.id.as_str()).collect();
        for m in &readers {
            let wait: Vec<String> = m.reads.iter().filter(|id| known_ids.contains(id.as_str())).cloned().collect();
            sc.spawn(move || {
                let g = cv.wait_while(st.lock().unwrap(), |s| !ledger_ref.is_cancelled() && !wait.iter().all(|i| s.finished.contains(i))).unwrap();
                if ledger_ref.is_cancelled() {
                    drop(g);
                    return done(m, None, Some("cancelled".into()));
                }
                let given: Vec<Claim> = g
                    .results
                    .iter()
                    .filter(|(p, _, _)| m.reads.contains(&p.id))
                    .flat_map(|(_, r, _)| match r {
                        Ok((Got::Claims(cs, ..), _)) => cs.as_slice(),
                        _ => &[],
                    })
                    .cloned()
                    .collect();
                drop(g);
                ledger_ref.emit(ProgressEvent::SourceStarted { id: m.id.clone() });
                let t = Instant::now();
                let r = fetch_one_stats(m, proj, half, &[], &given);
                done(m, Some((r, t.elapsed())), None);
            });
        }
    });
    if ledger.is_cancelled() {
        bail!("cancelled");
    }
    let st = st.into_inner().unwrap();
    for (id, why) in &st.skipped {
        ledger.source(id, Status::Empty, 0, std::time::Duration::ZERO, why.clone());
    }
    let mut f = Fetched { facts: vec![], evidence: vec![], rasters: vec![], attribution: vec![], complete: BTreeMap::new(), authority: BTreeMap::new(), ml_stats: BTreeMap::new() };
    let mut failed: Vec<String> = vec![];
    let mut prio: Vec<i64> = vec![];
    let take = |f: &mut Fetched, prio: &mut Vec<i64>, ledger: &mut Ledger, failed: &mut Vec<String>, m: Manifest, r: Result<(Got, Option<serde_json::Value>)>, t: std::time::Duration| match r {
        Ok((got, stats)) => {
            if let Some(st) = stats {
                f.ml_stats.insert(m.id.clone(), st);
            }
            match got {
                Got::Claims(c, hit, note) => {
                    ledger.source(&m.id, if hit { Status::Cached } else { Status::Fetched }, c.len(), t, note);
                    ledger.keys(&m.id, c.iter().flat_map(|x| x.attrs.keys()).collect::<std::collections::BTreeSet<_>>().len());
                    if !m.authority.is_empty() {
                        f.authority.insert(m.id.clone(), m.authority.clone());
                    }
                    if !c.is_empty() {
                        for k in &m.complete {
                            f.complete.entry(k.clone()).or_default().push(m.id.clone());
                        }
                    }
                    if !c.is_empty() && m.role == "facts" {
                        f.attribution.push(format!("{} ({})", m.name, m.license));
                    }
                    if m.adapter == "street_read" {
                        for cl in c {
                            if cl.kind == "facade" {
                                f.facts.push(cl);
                            } else {
                                f.evidence.push(cl);
                            }
                        }
                    } else if m.role == "evidence" {
                        f.evidence.extend(c);
                    } else {
                        f.facts.extend(c);
                    }
                }
                Got::Raster(r, hit, note) => {
                    ledger.source(&m.id, if hit { Status::Cached } else { Status::Fetched }, 1, t, format!("{}x{} px, {:.3} m/px. {note}", r.w, r.h, r.pixel_m()));
                    f.attribution.push(format!("{} ({})", m.name, m.license));
                    f.rasters.push(r);
                    prio.push(m.priority);
                }
                Got::Nothing(why) => ledger.source(&m.id, Status::Empty, 0, t, why),
            }
        }
        Err(e) => {
            let status = if sources_core::python::is_timeout(&e) { Status::TimedOut } else { Status::Failed };
            ledger.source(&m.id, status, 0, t, format!("{e:#}"));
            failed.push(format!("  {}: {}", m.id, format!("{e:#}").lines().next().unwrap_or("")));
        }
    };
    let mut rs = st.results;
    rs.sort_by(|a, b| a.0.id.cmp(&b.0.id));
    for (m, r, t) in rs {
        take(&mut f, &mut prio, ledger, &mut failed, m, r, t);
    }
    let mut rp: Vec<(i64, Raster)> = std::mem::take(&mut prio).into_iter().zip(std::mem::take(&mut f.rasters)).collect();
    rp.sort_by(|a, b| a.1.source.cmp(&b.1.source).then(b.0.cmp(&a.0)).then(a.1.pixel_m().total_cmp(&b.1.pixel_m())));
    let before = rp.len();
    let mut dropped = vec![];
    rp.dedup_by(|later, kept| {
        let same = later.1.source == kept.1.source;
        if same {
            dropped.push(format!("{}: {:.3} m/px (priority {}) kept over {:.3} m/px (priority {})", kept.1.source, kept.1.pixel_m(), kept.0, later.1.pixel_m(), later.0));
        }
        same
    });
    f.rasters = rp.into_iter().map(|(_, r)| r).collect();
    if f.rasters.len() < before {
        ledger.gap("rasters given by more than one source (the higher priority, then the finest, kept)", dropped.join("; "));
    }
    for m in joins {
        if ledger.is_cancelled() {
            bail!("cancelled");
        }
        ledger.emit(ProgressEvent::SourceStarted { id: m.id.clone() });
        let t = Instant::now();
        let r = (|| -> Result<(usize, bool, String)> {
            let parent = join::joined_id(&m)?;
            let idx: Vec<(bool, usize)> = f
                .facts
                .iter()
                .enumerate()
                .filter(|(_, c)| c.source == parent)
                .map(|(i, _)| (true, i))
                .chain(f.evidence.iter().enumerate().filter(|(_, c)| c.source == parent).map(|(i, _)| (false, i)))
                .collect();
            if idx.is_empty() {
                return Ok((0, true, format!("{parent} gave no claims here")));
            }
            let parents: Vec<Claim> = idx
                .iter()
                .map(|&(in_facts, i)| if in_facts { f.facts[i].clone() } else { f.evidence[i].clone() })
                .collect();
            let (add, hit, note) = join::join(&m, &parents, proj, half)?;
            for (k, a) in &add {
                let (in_facts, i) = idx[*k];
                if in_facts {
                    join::merge(&mut f.facts[i], a);
                } else {
                    join::merge(&mut f.evidence[i], a);
                }
            }
            Ok((add.len(), hit, note))
        })();
        let took = t.elapsed();
        match r {
            Ok((0, _, note)) => {
                ledger.source(&m.id, Status::Empty, 0, took, note);
                ledger.emit(ProgressEvent::SourceDone { id: m.id.clone(), status: Status::Empty, claims: 0, secs: took.as_secs_f64() });
            }
            Ok((n, hit, note)) => {
                let status = if hit { Status::Cached } else { Status::Fetched };
                ledger.source(&m.id, status.clone(), n, took, note);
                ledger.emit(ProgressEvent::SourceDone { id: m.id.clone(), status, claims: n, secs: took.as_secs_f64() });
                f.attribution.push(format!("{} ({})", m.name, m.license));
            }
            Err(e) => {
                let status = if sources_core::python::is_timeout(&e) { Status::TimedOut } else { Status::Failed };
                ledger.source(&m.id, status.clone(), 0, took, format!("{e:#}"));
                ledger.emit(ProgressEvent::SourceDone { id: m.id.clone(), status, claims: 0, secs: took.as_secs_f64() });
                failed.push(format!("  {}: {}", m.id, format!("{e:#}").lines().next().unwrap_or("")));
            }
        }
    }
    if !failed.is_empty() {
        failed.sort();
        eprintln!("{} source(s) failed and are left out of this map (fetched data is cached):\n{}", failed.len(), failed.join("\n"));
    }
    f.attribution.sort();
    ledger.traffic = sources_core::net::traffic();
    if !f.ml_stats.is_empty() {
        ledger.output.insert("ml_stats".into(), serde_json::json!(&f.ml_stats));
    }
    Ok(f)
}
