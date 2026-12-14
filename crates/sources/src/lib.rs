//! Sources: every manifest that covers the place is fetched, in parallel. A source that fails fails
//! the build and is named; what was fetched stays cached, so a rerun asks only for what is missing.

pub mod arcgis;
pub mod countries;
pub mod manifest;
pub mod net;
pub mod copc;
pub mod ept;
pub mod features;
pub mod gbif;
mod wms;
mod xyz;
pub mod geocode;
pub mod geojsonl;
pub mod gml;
pub mod image;
pub mod las_tiles;
pub mod model;
pub mod mvt;
pub mod osm;
pub mod pmtiles;
pub mod protobuf;
pub mod stac;
pub mod strip_tiff;
mod terrarium;
pub mod tiles;

use map::claims::Claim;
use map::ledger::{Ledger, Status};
use crate::manifest::{load_all, Manifest};
use map::proj::Proj;
use map::raster::Raster;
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
}

/// what a source delivered: claims or a raster, whether it all came from the cache, and a note for
/// the ledger (e.g. discovery candidates that could not be reached)
pub enum Got {
    Claims(Vec<Claim>, bool, String),
    Raster(Raster, bool, String),
    /// the source has nothing for this place, and says so (not a failure)
    Nothing(String),
}

/// fetch one manifest for a place; `half` is the half-size of the fetch square in metres
fn fetch_one(m: &Manifest, proj: &Proj, half: f64, rasters: &[Raster]) -> Result<Got> {
    let half = m.radius_m.unwrap_or(half);
    match m.adapter.as_str() {
        "osm" => osm::fetch(m, proj, half),
        "arcgis_discover" => arcgis::fetch(m, proj, half),
        "geojsonl_quadkey" => geojsonl::fetch(m, proj, half),
        "arcgis_image" => image::fetch(m, proj, half),
        "tiff_strips" => strip_tiff::fetch(m, proj, half),
        "arcgis_tiles_discover" => tiles::fetch(m, proj, half),
        "model" => model::fetch(m, proj, half, rasters),
        "ept" => ept::fetch(m, proj, half),
        "copc_index" => copc::fetch(m, proj, half),
        "las_tiles" => las_tiles::fetch(m, proj, half),
        "features" => features::fetch(m, proj, half),
        "gbif_facets" => gbif::fetch(m, proj, half),
        "gbif_species" => gbif::fetch_species(m, proj, half),
        "xyz" => xyz::fetch(m, proj, half),
        "wms" => wms::fetch(m, proj, half),
        "pmtiles" => pmtiles::fetch(m, proj, half),
        "terrarium" => terrarium::fetch(m, proj, half),
        "gml_wfs" => gml::fetch(m, proj, half),
        "stac_cog" => stac::fetch(m, proj, half),
        a => bail!("{}: unknown adapter {a}", m.id),
    }
}

/// how `probe` summarises what a source gives (`defs/probe.toml`)
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeDef {
    /// every this-many-th pixel of a raster band is read for its percentiles
    sample_stride: usize,
    /// example values listed per attribute of a claim kind
    examples: usize,
}

/// the percentiles shown per raster band, each with the label it is printed under
const PERCENTILES: [(&str, f64); 3] = [("p5", 0.05), ("p50", 0.5), ("p95", 0.95)];

/// One source at one place, alone: what it gives there, for writing and testing a manifest.
/// Raster model sources (which read other rasters) are given none.
pub fn probe(dir: &Path, id: &str, proj: &Proj, half: f64) -> Result<String> {
    let pd: ProbeDef = map::defs::load("probe")?;
    let ms = load_all(dir)?;
    let m = ms.iter().find(|m| m.id == id).with_context(|| format!("no source {id} in {}", dir.display()))?;
    let (s, w, n, e) = proj.bbox(m.radius_m.unwrap_or(half));
    let country = if m.countries.is_empty() { None } else { crate::countries::at((s + n) / 2.0, (w + e) / 2.0)? };
    if !m.covers(s, w, n, e, country.as_deref()) {
        return Ok(format!("{id}: out of coverage here"));
    }
    let t = Instant::now();
    let got = fetch_one(m, proj, half, &[])?;
    let secs = t.elapsed().as_secs_f64();
    Ok(match got {
        Got::Nothing(why) => format!("{id}: nothing here ({secs:.1}s): {why}"),
        Got::Raster(r, hit, note) => {
            let stats: Vec<String> = (0..r.bands.len())
                .map(|b| {
                    let mut v: Vec<f64> = (0..r.w * r.h).step_by(pd.sample_stride).map(|i| r.data[b].get(i) as f64).filter(|x| x.is_finite()).collect();
                    v.sort_by(|a, b| a.total_cmp(b));
                    let q = |f: f64| v.get(((v.len() as f64 - 1.0) * f) as usize).copied().unwrap_or(f64::NAN);
                    let shown: Vec<String> = PERCENTILES.iter().map(|(label, f)| format!("{label} {:.2}", q(*f))).collect();
                    format!("{} {}", r.bands[b], shown.join(" "))
                })
                .collect();
            format!("{id}: raster {} ({}x{} px, {:.3} m/px, {}, {secs:.1}s) {note}\n  {}", r.source, r.w, r.h, r.pixel_m(), if hit { "cached" } else { "fetched" }, stats.join("\n  "))
        }
        Got::Claims(c, hit, note) => {
            let mut by: std::collections::BTreeMap<String, (usize, std::collections::BTreeMap<String, usize>, Vec<String>)> = Default::default();
            for x in &c {
                let e = by.entry(x.kind.clone()).or_default();
                e.0 += 1;
                for (k, v) in &x.attrs {
                    *e.1.entry(k.clone()).or_default() += 1;
                    if e.2.len() < pd.examples && !e.2.iter().any(|s| s.starts_with(&format!("{k}="))) {
                        e.2.push(format!("{k}={v}"));
                    }
                }
            }
            let mut out = format!("{id}: {} claims ({}, {secs:.1}s) {note}", c.len(), if hit { "cached" } else { "fetched" });
            for (k, (n, attrs, ex)) in by {
                out += &format!("\n  {k}: {n}; attributes present: {attrs:?}\n    e.g. {}", ex.join(", "));
            }
            out
        }
    })
}

/// The game layer's sources (role "game") that cover the place, one after another: their claims.
/// A source that fails fails the game layer, like any source fails a build.
pub fn fetch_game(dir: &Path, proj: &Proj, half: f64, ledger: &mut Ledger) -> Result<Vec<Claim>> {
    let ms: Vec<Manifest> = load_all(dir)?.into_iter().filter(|m| m.role == "game").collect();
    let (s, w, n, e) = proj.bbox(half);
    let country = if ms.iter().any(|m| !m.countries.is_empty()) { crate::countries::at((s + n) / 2.0, (w + e) / 2.0)? } else { None };
    let mut out = vec![];
    for m in ms {
        if !m.covers(s, w, n, e, country.as_deref()) {
            ledger.source(&m.id, Status::OutOfCoverage, 0, std::time::Duration::ZERO, "");
            continue;
        }
        let t = Instant::now();
        match fetch_one(&m, proj, half, &[]).with_context(|| format!("game source {}", m.id))? {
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

pub fn fetch_all(dir: &Path, proj: &Proj, half: f64, ledger: &mut Ledger) -> Result<Fetched> {
    let ms: Vec<Manifest> = load_all(dir)?.into_iter().filter(|m| m.role != "verification" && m.role != "game").collect();
    let (s, w, n, e) = proj.bbox(half);
    // the place's country, looked up only when some manifest names countries
    let country = if ms.iter().any(|m| !m.countries.is_empty()) { crate::countries::at((s + n) / 2.0, (w + e) / 2.0)? } else { None };
    if let Some(c) = &country {
        ledger.param("place.country", serde_json::json!(c), true, 1);
    }
    let (cover, out): (Vec<Manifest>, Vec<Manifest>) = ms.into_iter().partition(|m| m.covers(s, w, n, e, country.as_deref()));
    for m in &out {
        ledger.source(&m.id, Status::OutOfCoverage, 0, std::time::Duration::ZERO, "");
    }
    // model sources read other sources' rasters, so they run after the others
    let (models, plain): (Vec<Manifest>, Vec<Manifest>) = cover.into_iter().partition(|m| m.adapter == "model");
    // a source that another's raster makes unneeded waits for the first round
    let (later, plain): (Vec<Manifest>, Vec<Manifest>) = plain.into_iter().partition(|m| !m.unless.is_empty());
    let results: Mutex<Vec<(Manifest, Result<Got>, std::time::Duration)>> = Mutex::new(vec![]);
    let run = |ms: &[Manifest]| {
        std::thread::scope(|sc| {
            for m in ms {
                let results = &results;
                sc.spawn(move || {
                    let t = Instant::now();
                    let r = fetch_one(m, proj, half, &[]);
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
    let mut f = Fetched { facts: vec![], evidence: vec![], rasters: vec![], attribution: vec![] };
    let mut failed: Vec<String> = vec![];
    // each raster's source priority, in the order of f.rasters
    let mut prio: Vec<i64> = vec![];
    let take = |f: &mut Fetched, prio: &mut Vec<i64>, ledger: &mut Ledger, failed: &mut Vec<String>, m: Manifest, r: Result<Got>, t: std::time::Duration| match r {
        Ok(Got::Claims(c, hit, note)) => {
            ledger.source(&m.id, if hit { Status::Cached } else { Status::Fetched }, c.len(), t, note);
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
    for m in models {
        // a model another source's raster makes unneeded (its `unless`) is not run
        let by: Vec<&String> = m.unless.iter().filter(|u| f.rasters.iter().any(|r| &r.source == *u)).collect();
        if !by.is_empty() {
            ledger.source(&m.id, Status::Empty, 0, std::time::Duration::ZERO, format!("not run: {by:?} given here by other sources"));
            continue;
        }
        let t = Instant::now();
        let r = fetch_one(&m, proj, half, &f.rasters);
        take(&mut f, &mut prio, ledger, &mut failed, m, r, t.elapsed());
    }
    if !failed.is_empty() {
        failed.sort();
        bail!("{} source(s) failed; rerun when they answer (fetched data is cached):\n{}", failed.len(), failed.join("\n"));
    }
    f.attribution.sort();
    Ok(f)
}
