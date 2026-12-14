//! Probing sources: one source at one place, alone (what it gives there, for writing a manifest),
//! and every source at its own sample point (D6: each manifest is checked to answer inside its own
//! coverage, wherever the test places are), with a report of which answered and which did not.

use crate::{countries, fetch_one, Got};
use anyhow::{Context, Result};
use map::proj::Proj;
use sources_core::manifest::{load_all, Manifest};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

/// how `probe` summarises what a source gives (`defs/probe.toml`)
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeDef {
    /// half-size of the square asked at a sample point (m)
    sample_half: f64,
    /// sources probed at once by `probe --all` (each host keeps its own limit, defs/net.toml)
    parallel: usize,
    /// characters of a note kept in the report
    note_chars: usize,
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
    let country = if m.countries.is_empty() { None } else { sources_core::countries::at((s + n) / 2.0, (w + e) / 2.0)? };
    if !m.covers(s, w, n, e, country.as_deref()) {
        return Ok(format!("{id}: out of coverage here"));
    }
    let t = Instant::now();
    let given = read_claims(&ms, m, proj, half)?;
    let got = fetch_one(m, proj, half, &[], &given)?;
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


/// the half-size of the square a source is asked over at a sample point (defs/probe.toml)
pub fn sample_half() -> Result<f64> {
    Ok(map::defs::load::<ProbeDef>("probe")?.sample_half)
}

/// one source's answer at its sample point
pub struct Probed {
    pub id: String,
    pub sample: Option<[f64; 2]>,
    /// answered (claims or a raster), nothing (answered with nothing there), failed, out_of_coverage
    /// (the sample is outside its countries), no_sample, model (reads other sources' rasters)
    pub outcome: &'static str,
    pub count: usize,
    pub secs: f64,
    pub note: String,
}

/// Every manifest in `dir` whose id starts with one of `only` (all when empty), asked at its sample
/// point in parallel. A source that fails is reported with the host's reply, never counted as working.
pub fn probe_all(dir: &Path, only: &[String]) -> Result<Vec<Probed>> {
    let pd: ProbeDef = map::defs::load("probe")?;
    let ms: Vec<Manifest> = load_all(dir)?.into_iter().filter(|m| only.is_empty() || only.iter().any(|o| m.id.starts_with(o.as_str()))).collect();
    let queue = Mutex::new(ms.iter().collect::<Vec<_>>());
    let out = Mutex::new(vec![]);
    std::thread::scope(|sc| {
        for _ in 0..pd.parallel.max(1) {
            sc.spawn(|| loop {
                let Some(m) = queue.lock().unwrap_or_else(|e| e.into_inner()).pop() else { break };
                let r = probe_one(dir, m, &pd);
                out.lock().unwrap_or_else(|e| e.into_inner()).push(r);
            });
        }
    });
    let mut v = out.into_inner().unwrap_or_else(|e| e.into_inner());
    v.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(v)
}

/// the claims of the sources `m` reads, each fetched here as a build would (a source out of
/// coverage gives none; one that fails fails the probe)
fn read_claims(ms: &[Manifest], m: &Manifest, proj: &Proj, half: f64) -> Result<Vec<map::claims::Claim>> {
    let mut out = vec![];
    for r in &m.reads {
        let o = ms.iter().find(|x| &x.id == r).with_context(|| format!("{}: reads {r}, which is not a manifest", m.id))?;
        let (s, w, n, e) = proj.bbox(o.radius_m.unwrap_or(half));
        let country = if o.countries.is_empty() { None } else { countries::at((s + n) / 2.0, (w + e) / 2.0)? };
        if !o.covers(s, w, n, e, country.as_deref()) {
            continue;
        }
        if let Got::Claims(c, ..) = fetch_one(o, proj, half, &[], &[]).with_context(|| format!("{r}, read by {}", m.id))? {
            out.extend(c);
        }
    }
    Ok(out)
}

fn probe_one(dir: &Path, m: &Manifest, pd: &ProbeDef) -> Probed {
    let t = Instant::now();
    let mut p = Probed { id: m.id.clone(), sample: m.sample, outcome: "failed", count: 0, secs: 0.0, note: String::new() };
    let Some([lat, lon]) = m.sample else {
        p.outcome = "no_sample";
        return p;
    };
    if m.adapter == "model" {
        p.outcome = "model";
        p.note = "reads other sources' rasters: checked by a build".into();
        return p;
    }
    let proj = Proj::new(lat, lon);
    let half = m.radius_m.unwrap_or(pd.sample_half);
    let r = (|| -> Result<Got> {
        let country = if m.countries.is_empty() { None } else { countries::at(lat, lon)? };
        let (s, w, n, e) = proj.bbox(half);
        if !m.covers(s, w, n, e, country.as_deref()) {
            return Ok(Got::Nothing(format!("out_of_coverage: the sample is in {}", country.unwrap_or_default())));
        }
        let given = read_claims(&load_all(dir)?, m, &proj, half)?;
        fetch_one(m, &proj, half, &[], &given)
    })();
    p.secs = t.elapsed().as_secs_f64();
    let clip = |s: String| s.replace(['\t', '\n'], " ").chars().take(pd.note_chars).collect::<String>();
    match r {
        Ok(Got::Claims(c, _, note)) => {
            p.count = c.len();
            p.outcome = if c.is_empty() { "nothing" } else { "answered" };
            p.note = clip(note);
        }
        Ok(Got::Raster(r, _, note)) => {
            p.count = r.w * r.h;
            p.outcome = "answered";
            p.note = clip(format!("{}x{} px, {:.3} m/px. {note}", r.w, r.h, r.pixel_m()));
        }
        Ok(Got::Nothing(why)) => {
            p.outcome = if why.starts_with("out_of_coverage") { "out_of_coverage" } else { "nothing" };
            p.note = clip(why);
        }
        Err(e) => p.note = clip(format!("{e:#}")),
    }
    p
}
