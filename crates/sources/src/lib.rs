//! Sources: every manifest that covers the place is fetched, in parallel. A source that fails fails
//! the build and is named; what was fetched stays cached, so a rerun asks only for what is missing.

pub mod arcgis;
pub mod citygml;
pub mod area_table;
mod dist_table;
mod discover;
pub mod features;
pub mod climate;
pub mod gbif;
pub mod gbif_species;
pub mod gtfs;
pub mod json_records;
pub mod place;
pub mod dump;
pub use sources_core::net::hash_bytes;
pub mod trained;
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
pub mod protobuf;

pub use probe::{probe, probe_all};

pub use sources_core::{countries, geocode, manifest, net, Got};
pub use sources_points::{copc, ept, las_tiles};
pub use sources_raster::{ecw, image, model, stac, strip_tiff, terrarium, tiles, wms, xyz};

use map::claims::Claim;
use map::ledger::{Ledger, Status};
use sources_core::manifest::{load_all, Manifest};
use map::proj::Proj;
use map::raster::Raster;
use std::collections::BTreeMap;
use anyhow::{bail, Context, Result};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Clone)]
pub struct Fetched {
    pub facts: Vec<Claim>,
    pub evidence: Vec<Claim>,
    pub rasters: Vec<Raster>,
    pub attribution: Vec<String>,
    /// claim kinds mapped completely by a source that answered, with those sources
    pub complete: BTreeMap<String, Vec<String>>,
    /// per-attribute priorities by source (manifest `authority`), for fusion
    pub authority: BTreeMap<String, BTreeMap<String, i64>>,
}


/// fetch one manifest for a place; `half` is the half-size of the fetch square in metres; `rasters`
/// are the other sources' rasters (for models), `claims` the claims of the sources it `reads`
pub(crate) fn fetch_one(m: &Manifest, proj: &Proj, half: f64, rasters: &[Raster], claims: &[Claim]) -> Result<Got> {
    let half = m.radius_m.unwrap_or(half);
    match m.adapter.as_str() {
        "osm" => osm::fetch(m, proj, half),
        "citygml" => citygml::fetch(m, proj, half),
        "arcgis_discover" => arcgis::fetch(m, proj, half),
        "geojsonl_quadkey" => geojsonl::fetch(m, proj, half),
        "arcgis_image" => image::fetch(m, proj, half),
        "tiff_strips" => strip_tiff::fetch(m, proj, half),
        "arcgis_tiles_discover" => tiles::fetch(m, proj, half),
        "model" => model::fetch(m, proj, half, rasters),
        "trained" => trained::fetch(m, proj, half, rasters, claims),
        "ept" => ept::fetch(m, proj, half),
        "copc_index" => copc::fetch(m, proj, half),
        "las_tiles" => las_tiles::fetch(m, proj, half),
        "ecw_tiles" => ecw::fetch(m, proj, half),
        "features" => features::fetch(m, proj, half),
        "gbif_facets" => gbif::fetch(m, proj, half),
        // two adapters answer to gbif_species: the game layer's (a species table) and the evidence groups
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
        "street_photos" => street_photos::fetch(m, proj, half),
        "gtfs" => gtfs::fetch(m, proj, half),
        "area_table" => area_table::fetch(m, proj, half),
        "dist_table" => dist_table::fetch(m, proj, half),
        "discover" => discover::fetch(m, proj, half),
        a => bail!("{}: unknown adapter {a}", m.id),
    }
}

/// The game layer's sources (role "game") that cover the place, one after another: their claims.
/// A source that fails fails the game layer, like any source fails a build.
pub fn fetch_game(dir: &Path, proj: &Proj, half: f64, ledger: &mut Ledger) -> Result<Vec<Claim>> {
    let ms: Vec<Manifest> = load_all(dir)?.into_iter().filter(|m| m.role == "game").collect();
    let (s, w, n, e) = proj.bbox(half);
    let country = if ms.iter().any(|m| !m.countries.is_empty()) { sources_core::countries::at((s + n) / 2.0, (w + e) / 2.0)? } else { None };
    let mut out = vec![];
    for m in ms {
        if !m.covers(s, w, n, e, country.as_deref()) {
            ledger.source(&m.id, Status::OutOfCoverage, 0, std::time::Duration::ZERO, "");
            continue;
        }
        let t = Instant::now();
        match fetch_one(&m, proj, half, &[], &[]).with_context(|| format!("game source {}", m.id))? {
            Got::Claims(c, hit, note) => {
                ledger.source(&m.id, if hit { Status::Cached } else { Status::Fetched }, c.len(), t.elapsed(), note);
                out.extend(c);
            }
            Got::Nothing(why) => ledger.source(&m.id, Status::Empty, 0, t.elapsed(), why),
            Got::Raster(..) => bail!("{}: a game source gives claims, not a raster", m.id),
        }
    }
    Ok(out)
}

/// how many model sources run at once (defs/models/setup.toml)
#[derive(serde::Deserialize)]
struct Workers {
    model_workers: usize,
}

pub fn fetch_all(dir: &Path, proj: &Proj, half: f64, ledger: &mut Ledger) -> Result<Fetched> {
    let ms: Vec<Manifest> = load_all(dir)?.into_iter().filter(|m| m.role != "verification" && m.role != "game").collect();
    let (s, w, n, e) = proj.bbox(half);
    // the place's country, looked up only when some manifest names countries
    let country = if ms.iter().any(|m| !m.countries.is_empty()) { sources_core::countries::at((s + n) / 2.0, (w + e) / 2.0)? } else { None };
    if let Some(c) = &country {
        ledger.param("place.country", serde_json::json!(c), true, 1);
    }
    let (cover, out): (Vec<Manifest>, Vec<Manifest>) = ms.into_iter().partition(|m| m.covers(s, w, n, e, country.as_deref()));
    for m in &out {
        ledger.source(&m.id, Status::OutOfCoverage, 0, std::time::Duration::ZERO, "");
    }
    // model sources read other sources' rasters, so they run after the others; joins add a table's
    // attributes to another source's claims, so they run after everything else
    let (joins, cover): (Vec<Manifest>, Vec<Manifest>) = cover.into_iter().partition(|m| m.adapter == "join");
    // sources that read other sources' claims run after the first rounds
    let (readers, cover): (Vec<Manifest>, Vec<Manifest>) = cover.into_iter().partition(|m| !m.reads.is_empty());
    // model sources read other sources' rasters, so they run after the others
    let (models, plain): (Vec<Manifest>, Vec<Manifest>) = cover.into_iter().partition(|m| m.adapter == "model" || m.adapter == "trained");
    // a trained model whose weights are not on disk fails the build now, before any fetch: a run
    // that cannot finish learns so in a second, not after minutes of fetching (a model another
    // source can make unneeded, its `unless`, is checked when its turn comes)
    let mut untrained: Vec<String> = vec![];
    for m in models.iter().filter(|m| m.adapter == "trained" && m.unless.is_empty()) {
        if let Some(why) = trained::untrained(m)? {
            ledger.source(&m.id, Status::Failed, 0, std::time::Duration::ZERO, why.clone());
            untrained.push(format!("  {}: {why}", m.id));
        }
    }
    if !untrained.is_empty() {
        bail!("{} model(s) not trained; nothing was fetched:\n{}", untrained.len(), untrained.join("\n"));
    }
    // a source that another's raster makes unneeded waits for the first round
    let (later, plain): (Vec<Manifest>, Vec<Manifest>) = plain.into_iter().partition(|m| !m.unless.is_empty());
    let results: Mutex<Vec<(Manifest, Result<Got>, std::time::Duration)>> = Mutex::new(vec![]);
    let run = |ms: &[Manifest]| {
        std::thread::scope(|sc| {
            for m in ms {
                let results = &results;
                sc.spawn(move || {
                    let t = Instant::now();
                    let r = fetch_one(m, proj, half, &[], &[]);
                    results.lock().unwrap().push((m.clone(), r, t.elapsed()));
                });
            }
        })
    };
    run(&plain);
    let given: std::collections::BTreeSet<String> = results.lock().unwrap().iter().filter_map(|(_, r, _)| match r {
        Ok(Got::Raster(r, ..)) => Some(r.source.clone()),
        _ => None,
    }).collect();
    let (skip, later): (Vec<Manifest>, Vec<Manifest>) = later.into_iter().partition(|m| m.unless.iter().any(|u| given.contains(u)));
    for m in &skip {
        let by: Vec<&String> = m.unless.iter().filter(|u| given.contains(*u)).collect();
        ledger.source(&m.id, Status::Empty, 0, std::time::Duration::ZERO, format!("not fetched: {by:?} given here by other sources"));
    }
    run(&later);
    let mut f = Fetched { facts: vec![], evidence: vec![], rasters: vec![], attribution: vec![], complete: BTreeMap::new(), authority: BTreeMap::new() };
    let mut failed: Vec<String> = vec![];
    // each raster's source priority, in the order of f.rasters
    let mut prio: Vec<i64> = vec![];
    let take = |f: &mut Fetched, prio: &mut Vec<i64>, ledger: &mut Ledger, failed: &mut Vec<String>, m: Manifest, r: Result<Got>, t: std::time::Duration| match r {
        Ok(Got::Claims(c, hit, note)) => {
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
            if m.role == "evidence" {
                f.evidence.extend(c);
            } else {
                f.facts.extend(c);
            }
        }
        Ok(Got::Raster(r, hit, note)) => {
            ledger.source(&m.id, if hit { Status::Cached } else { Status::Fetched }, 1, t, format!("{}x{} px, {:.3} m/px. {note}", r.w, r.h, r.pixel_m()));
            f.attribution.push(format!("{} ({})", m.name, m.license));
            f.rasters.push(r);
            prio.push(m.priority);
        }
        Ok(Got::Nothing(why)) => ledger.source(&m.id, Status::Empty, 0, t, why),
        Err(e) => {
            ledger.source(&m.id, Status::Failed, 0, t, format!("{e:#}"));
            failed.push(format!("  {}: {}", m.id, format!("{e:#}").lines().next().unwrap_or("")));
        }
    };
    let mut rs = results.into_inner().unwrap();
    rs.sort_by(|a, b| a.0.id.cmp(&b.0.id));
    for (m, r, t) in rs {
        take(&mut f, &mut prio, ledger, &mut failed, m, r, t);
    }
    // several sources may give the same raster here (a national service and one found by catalogue
    // search, a national survey and a global mosaic): the source of higher priority is kept (a
    // global mosaic resampled from coarser surveys ranks below a survey of the place, whatever
    // its pixel size), then the finest pixels; the choice is logged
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
    let read: Mutex<Vec<(Manifest, Result<Got>, std::time::Duration)>> = Mutex::new(vec![]);
    std::thread::scope(|sc| {
        for m in &readers {
            let (read, f) = (&read, &f);
            sc.spawn(move || {
                let t = Instant::now();
                let given: Vec<Claim> = f.facts.iter().chain(&f.evidence).filter(|c| m.reads.contains(&c.source)).cloned().collect();
                let r = fetch_one(m, proj, half, &[], &given);
                read.lock().unwrap().push((m.clone(), r, t.elapsed()));
            });
        }
    });
    let mut rs = read.into_inner().unwrap();
    rs.sort_by(|a, b| a.0.id.cmp(&b.0.id));
    for (m, r, t) in rs {
        take(&mut f, &mut prio, ledger, &mut failed, m, r, t);
    }
    // models read the place's own rasters, never each other's, so they run side by side, a few at a
    // time (defs/models/setup.toml model_workers); a model whose `unless` names another model waits
    // for that one's wave, then is not run if it gave its raster
    let workers: Workers = map::defs::load("models/setup")?;
    let pool = rayon::ThreadPoolBuilder::new().num_threads(workers.model_workers).build()?;
    // a trained model reads the place's claims too (the map's planes it learnt from)
    let all: Vec<Claim> = f.facts.iter().chain(&f.evidence).cloned().collect();
    let mut pending = models;
    while !pending.is_empty() {
        let waits = |m: &Manifest, pending: &[Manifest]| m.unless.iter().any(|u| pending.iter().any(|p| p.id != m.id && (&p.id == u || p.provides.as_ref() == Some(u))));
        let (wave, rest): (Vec<Manifest>, Vec<Manifest>) = pending.iter().cloned().partition(|m| !waits(m, &pending));
        if wave.is_empty() {
            bail!("model sources wait on each other in a loop: {:?}", rest.iter().map(|m| &m.id).collect::<Vec<_>>());
        }
        let (skip, wave): (Vec<Manifest>, Vec<Manifest>) = wave.into_iter().partition(|m| m.unless.iter().any(|u| f.rasters.iter().any(|r| &r.source == u)));
        for m in &skip {
            let by: Vec<&String> = m.unless.iter().filter(|u| f.rasters.iter().any(|r| &r.source == *u)).collect();
            ledger.source(&m.id, Status::Empty, 0, std::time::Duration::ZERO, format!("not run: {by:?} given here by other sources"));
        }
        let rasters = &f.rasters;
        let mut done: Vec<(Manifest, Result<Got>, std::time::Duration)> = pool.install(|| {
            use rayon::prelude::*;
            wave.into_par_iter().map(|m| {
                let t = Instant::now();
                let given: &[Claim] = if m.adapter == "trained" { &all } else { &[] };
                let r = fetch_one(&m, proj, half, rasters, given);
                (m, r, t.elapsed())
            }).collect()
        });
        done.sort_by(|a, b| a.0.id.cmp(&b.0.id));
        for (m, r, t) in done {
            take(&mut f, &mut prio, ledger, &mut failed, m, r, t);
        }
        pending = rest;
    }
    for m in joins {
        let t = Instant::now();
        let r = (|| -> Result<(usize, bool, String)> {
            let parent = join::joined_id(&m)?;
            let idx: Vec<usize> = f.facts.iter().enumerate().filter(|(_, c)| c.source == parent).map(|(i, _)| i).collect();
            if idx.is_empty() {
                return Ok((0, true, format!("{parent} gave no claims here")));
            }
            let parents: Vec<Claim> = idx.iter().map(|&i| f.facts[i].clone()).collect();
            let (add, hit, note) = join::join(&m, &parents, proj, half)?;
            for (k, a) in &add {
                join::merge(&mut f.facts[idx[*k]], a);
            }
            Ok((add.len(), hit, note))
        })();
        match r {
            Ok((0, _, note)) => ledger.source(&m.id, Status::Empty, 0, t.elapsed(), note),
            Ok((n, hit, note)) => {
                ledger.source(&m.id, if hit { Status::Cached } else { Status::Fetched }, n, t.elapsed(), note);
                f.attribution.push(format!("{} ({})", m.name, m.license));
            }
            Err(e) => {
                ledger.source(&m.id, Status::Failed, 0, t.elapsed(), format!("{e:#}"));
                failed.push(format!("  {}: {}", m.id, format!("{e:#}").lines().next().unwrap_or("")));
            }
        }
    }
    if !failed.is_empty() {
        failed.sort();
        bail!("{} source(s) failed; rerun when they answer (fetched data is cached):\n{}", failed.len(), failed.join("\n"));
    }
    f.attribution.sort();
    ledger.traffic = sources_core::net::traffic();
    Ok(f)
}
