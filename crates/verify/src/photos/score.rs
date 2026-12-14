//! What the photos show: segmentation by the street model, and label resizing.

use map::defs;
use sources::net;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;
use super::Def;

/// segment the photos that have no cached result; returns the model's class names
pub(super) fn segment(d: &Def, imgs: &[(PathBuf, PathBuf)], dir: &Path) -> Result<Vec<String>> {
    let names_path = dir.join("names.json");
    let todo: Vec<&(PathBuf, PathBuf)> = imgs.iter().filter(|(_, o)| !o.exists()).collect();
    if todo.is_empty() && names_path.exists() {
        return Ok(serde_json::from_slice(&std::fs::read(&names_path)?)?);
    }
    sources::model::ensure(&d.model.python, &d.model.packages)?;
    let list: Vec<[String; 2]> = todo.iter().map(|(i, o)| [i.display().to_string(), o.display().to_string()]).collect();
    let lp = dir.join("todo.json");
    net::write_atomic(&lp, serde_json::to_string(&list)?.as_bytes())?;
    let script = defs::root().join(&d.model.script);
    let o = Command::new(&d.model.python)
        .arg(&script)
        .arg(&lp)
        .arg(d.model.params.to_string())
        .env("HF_HOME", net::cache_root().join("hub"))
        .output()
        .with_context(|| format!("running {}", script.display()))?;
    if !o.status.success() {
        bail!("{} failed: {}", d.model.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(d.error_lines).collect::<Vec<_>>().join(" | "));
    }
    let out = String::from_utf8_lossy(&o.stdout);
    let names: Vec<String> = serde_json::from_str(out.lines().last().context("street model printed no class names")?)?;
    net::write_atomic(&names_path, serde_json::to_string(&names)?.as_bytes())?;
    Ok(names)
}

/// nearest-neighbour resize of a label image
pub(super) fn resize(v: &[u8], w: usize, h: usize, nw: usize, nh: usize) -> Vec<u8> {
    (0..nw * nh).map(|i| v[((i / nw) * h / nh) * w + (i % nw) * w / nw]).collect()
}
