//! A model trained by tools/setup.py (defs/models/<model>.toml) run over the place: the place's
//! rasters and claims are written as the trainer's dump (sources::dump) and the runner
//! (tools/infer.py) reads them. An image model's planes come back as one raster: a class model
//! gives the class index ("class") and one probability band per mark, a partition model its three
//! probabilities (0-1). A tabular model's predictions come back as claims: on each object it
//! predicts for, an attribute-only claim that fusion adds where no source states the attribute
//! (`<attr>:inferred` names the model); for the whole place, a `site_rate` claim. A model setup has not trained is an error naming the setup
//! command (D3: never a fallback); the ledger records it and the concept reading the raster reports a
//! gap.

use anyhow::{bail, Context, Result};
use map::claims::Claim;
use map::gx::P;
use map::proj::{merc, Proj};
use map::raster::{Band, Raster};
use serde::Deserialize;
use sources_core::manifest::Manifest;
use sources_core::{net, Got};
use std::process::Command;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// the model's file in defs/models
    model: String,
    /// its grid cell (the model file's px)
    px: f64,
    /// "raster" (an image model) or "claims" (a tabular model)
    output: String,
    /// the runner script, relative to the repository, and its interpreter and packages
    script: String,
    python: String,
    packages: Vec<(String, String)>,
}

/// a probability plane is written as a byte (probability x 255: tools/infer.py BYTE)
const BYTE: f32 = u8::MAX as f32;
/// the runner's exit status for a place the model does not serve (tools/infer.py NOT_HERE: its
/// photo is coarser than the model reads; another tier serves it)
const NOT_HERE: i32 = 3;

/// the trained models' index tools/trainlib/export.py writes in models_dir
const INDEX: &str = "index.json";

#[derive(Deserialize)]
struct Setup {
    models_dir: String,
}

/// Why the model a manifest runs cannot run, read from disk without starting Python: its weights
/// are not in the index or the file is gone, or it was trained only on the --tiny check subset
/// (tools/trainlib/export.py require). None when the weights are there; a model trained from an
/// older model file is still refused by tools/infer.py.
pub fn untrained(m: &Manifest) -> Result<Option<String>> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let s: Setup = map::defs::load("models/setup")?;
    let dir = map::defs::root().join(&s.models_dir);
    let idx: serde_json::Value = match std::fs::read(dir.join(INDEX)) {
        Ok(b) => serde_json::from_slice(&b).with_context(|| format!("parsing {}", dir.join(INDEX).display()))?,
        Err(_) => serde_json::Value::Null,
    };
    let e = &idx[&p.model];
    let setup = format!("run `python tools/setup.py --model {}`", p.model);
    let on_disk = e.get("file").and_then(|f| f.as_str()).is_some_and(|f| dir.join(f).exists());
    Ok(if !on_disk {
        Some(format!("model {:?} is not trained (missing setup): {setup}", p.model))
    } else if e.get("tiny").and_then(|t| t.as_bool()).unwrap_or(false) {
        Some(format!("model {:?} was trained only on the --tiny check subset: {setup}", p.model))
    } else {
        None
    })
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64, rasters: &[Raster], claims: &[Claim]) -> Result<Got> {
    if let Some(why) = untrained(m)? {
        bail!("{why}");
    }
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let model = map::defs::root().join("defs").join("models").join(format!("{}.toml", p.model));
    let n = (2.0 * half / p.px).round() as usize;
    let half = n as f64 * p.px / 2.0;
    // the place, the model's own file and the trained weights' stamp name the output
    let stamp = std::fs::metadata(&model).and_then(|x| x.modified()).map(|t| format!("{t:?}")).unwrap_or_default();
    let key = net::hash8(&format!("{} {} {} {} {stamp} {}", proj.lat0, proj.lon0, half, p.px, rasters.iter().map(|r| format!("{}:{}x{}", r.source, r.w, r.h)).collect::<Vec<_>>().join(",")));
    let dir = net::cache_root().join(&m.id).join(&key);
    let out = dir.join("planes.u8");
    let names_path = dir.join("planes.json");
    let hit = out.exists() && names_path.exists();
    if !hit {
        sources_core::python::ensure(&p.python, &p.packages)?;
        std::fs::create_dir_all(&dir)?;
        let all: Vec<&Claim> = claims.iter().collect();
        crate::dump::write(&dir, rasters, &all, half, p.px, n)?;
        std::fs::write(dir.join("place.json"), serde_json::to_vec(&serde_json::json!({"lat": proj.lat0, "lon": proj.lon0, "half": half, "px": p.px, "n": n}))?)?;
        let script = map::defs::root().join(&p.script);
        let o = Command::new(&p.python).arg(&script).arg(&p.model).arg(&dir).arg(&out).env("MAPMAKER_ROOT", map::defs::root()).output().with_context(|| format!("running {}", script.display()))?;
        if o.status.code() == Some(NOT_HERE) {
            return Ok(Got::Nothing(String::from_utf8_lossy(&o.stderr).trim().to_string()));
        }
        if !o.status.success() {
            let _ = std::fs::remove_file(&out);
            bail!("{} {}: {}", p.script, p.model, String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
        }
        let said = String::from_utf8_lossy(&o.stdout);
        // the names line: the first JSON list the runner prints
        let first = said.lines().find(|l| l.starts_with('[')).context("the runner named no planes")?;
        std::fs::write(&names_path, first)?;
    }
    if p.output == "claims" {
        return Ok(Got::Claims(predictions(m, &p.model, &std::fs::read_to_string(&out)?, claims)?, hit, format!("{} on the place", p.model)));
    }
    let names: Vec<String> = serde_json::from_str(&std::fs::read_to_string(&names_path)?)?;
    let bytes = std::fs::read(&out)?;
    if bytes.len() != names.len() * n * n {
        bail!("{}: the runner gave {} bytes for {} planes of {n} x {n}", m.id, bytes.len(), names.len());
    }
    let data = bytes
        .chunks_exact(n * n)
        .zip(&names)
        .map(|(b, name)| if name == "class" { Band::U8(b.to_vec()) } else { Band::F32(b.iter().map(|&v| f32::from(v) / BYTE).collect()) })
        .collect();
    let (s, w, nn, e) = proj.bbox(half);
    let (mw, ms) = merc(s, w);
    let (me, mn) = merc(nn, e);
    Ok(Got::Raster(Raster { source: m.raster_name(), bands: names, w: n, h: n, data, merc: [mw, ms, me, mn], proj: *proj, shift: P { x: 0.0, y: 0.0 } }, hit, format!("{} run on {n} x {n} cells of {} m", p.model, p.px)))
}

/// the runner's JSON lines as claims: an attribute on the object it was predicted for (found among
/// the place's claims by source and id), or a rate for the whole place
fn predictions(m: &Manifest, model: &str, text: &str, claims: &[Claim]) -> Result<Vec<Claim>> {
    let by: std::collections::BTreeMap<(&str, &str), &Claim> = claims.iter().map(|c| ((c.source.as_str(), c.fid.as_str()), c)).collect();
    let mut out = vec![];
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let v: serde_json::Value = serde_json::from_str(line).with_context(|| format!("{}: line {}", m.id, i + 1))?;
        let attr = v["attr"].as_str().context("prediction without attr")?.to_string();
        let mut attrs = std::collections::BTreeMap::new();
        attrs.insert(attr.clone(), v["value"].clone());
        attrs.insert(format!("{attr}:inferred"), serde_json::json!(format!("model {model}")));
        if v["site"].as_bool() == Some(true) {
            out.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: attr, kind: SITE_RATE.into(), geom: map::claims::Geom::Point(P { x: 0.0, y: 0.0 }), attrs, priority: m.priority, attrs_only: false });
            continue;
        }
        let (Some(src), Some(fid)) = (v["source"].as_str(), v["fid"].as_str()) else { bail!("{}: line {} names no object", m.id, i + 1) };
        let Some(c) = by.get(&(src, fid)) else { continue };
        out.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: format!("{src}/{fid}"), kind: c.kind.clone(), geom: c.geom.clone(), attrs, priority: m.priority, attrs_only: true });
    }
    Ok(out)
}

/// the kind of a claim that holds a rate for the whole place (a household size, inlets per km)
pub const SITE_RATE: &str = "site_rate";
