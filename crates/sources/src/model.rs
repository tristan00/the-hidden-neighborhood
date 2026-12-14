//! Models as sources: a model reads another source's raster and produces a raster (for example
//! land-cover classes from an orthophoto). The manifest names the model on its hub, the runner
//! script and its pinned packages; everything is fetched and installed by code into the cache.
//! Outputs are cached by the input's contents, so rebuilding needs no inference.

use super::Got;
use crate::manifest::Manifest;
use crate::net;
use map::proj::Proj;
use map::raster::{Band, Raster};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::io::Write;
use std::process::Command;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// the raster source the model reads
    input: String,
    /// bands of the input passed to the model, in order
    input_bands: Vec<String>,
    /// runner script, relative to the repository
    script: String,
    /// model id on the hub and anything else the runner needs
    model: serde_json::Value,
    /// pinned packages: import name -> pip requirement
    packages: Vec<(String, String)>,
    /// names of the output classes, in index order
    classes: Vec<String>,
    python: String,
}

/// install pinned packages the python cannot import yet
pub fn ensure(python: &str, packages: &[(String, String)]) -> Result<()> {
    for (module, req) in packages {
        let ok = Command::new(python).args(["-c", &format!("import {module}")]).output().with_context(|| format!("running {python}"))?.status.success();
        if !ok {
            if net::offline() {
                bail!("python package {module} missing and offline");
            }
            let o = Command::new(python).args(["-m", "pip", "install", "--user", req]).output()?;
            if !o.status.success() {
                bail!("installing {req} failed: {}", String::from_utf8_lossy(&o.stderr).lines().last().unwrap_or(""));
            }
        }
    }
    Ok(())
}

pub fn fetch(m: &Manifest, _proj: &Proj, _half: f64, rasters: &[Raster]) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let Some(inp) = rasters.iter().find(|r| r.source == p.input) else {
        return Ok(Got::Nothing(format!("input {} has no raster here", p.input)));
    };
    let idx: Vec<usize> = p.input_bands.iter().map(|b| inp.band(b).with_context(|| format!("input band {b}"))).collect::<Result<_>>()?;
    // the input's contents name the output
    let mut bytes = Vec::with_capacity(inp.w * inp.h * idx.len());
    for i in 0..inp.w * inp.h {
        for &b in &idx {
            bytes.push(inp.data[b].get(i).clamp(0.0, f32::from(u8::MAX)) as u8);
        }
    }
    let h = net::hash8(&format!("{}x{} {} {}", inp.w, inp.h, serde_json::to_string(&p.model)?, net::hash_bytes(&bytes)));
    let dir = net::cache_root().join(&m.id);
    let out_path = dir.join(format!("{h}.bin"));
    let (out, hit) = net::cached_bytes(&out_path, || {
        if net::offline() {
            bail!("{}: model output not cached and offline", m.id);
        }
        ensure(&p.python, &p.packages)?;
        std::fs::create_dir_all(&dir)?;
        let in_path = dir.join(format!("{h}.in"));
        std::fs::File::create(&in_path)?.write_all(&bytes)?;
        let script = map::defs::root().join(&p.script);
        let o = Command::new(&p.python)
            .arg(&script)
            .arg(&in_path)
            .arg(dir.join(format!("{h}.out")))
            .arg(inp.w.to_string())
            .arg(inp.h.to_string())
            .arg(format!("{}", inp.pixel_m()))
            .arg(serde_json::to_string(&p.model)?)
            .env("HF_HOME", net::cache_root().join("hub"))
            .output()
            .with_context(|| format!("running {}", script.display()))?;
        let _ = std::fs::remove_file(&in_path);
        if !o.status.success() {
            bail!("{} failed: {}", p.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
        }
        let b = std::fs::read(dir.join(format!("{h}.out")))?;
        let _ = std::fs::remove_file(dir.join(format!("{h}.out")));
        Ok(b)
    })?;
    if out.len() != inp.w * inp.h {
        bail!("{}: model output has {} pixels, input {}", m.id, out.len(), inp.w * inp.h);
    }
    if let Some(bad) = out.iter().find(|c| **c as usize >= p.classes.len()) {
        bail!("{}: class {bad} beyond the {} declared", m.id, p.classes.len());
    }
    let mut r = inp.clone();
    r.source = m.id.clone();
    r.bands = vec!["class".into()];
    r.data = vec![Band::U8(out)];
    Ok(Got::Raster(r, hit, String::new()))
}

