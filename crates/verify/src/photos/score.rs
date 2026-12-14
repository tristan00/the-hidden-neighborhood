//! What the photos show and how far it agrees with the map: segmentation by the street model,
//! label resizing, and intersection over union on the pose groups.

use crate::view::UNKNOWN;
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

/// agreement on the pose groups: per group, intersection and union over pixels both sides can speak for
pub(super) fn iou_parts(map: &[u8], photo: &[u8], gs: &[Vec<u8>], ignore: &[bool]) -> Vec<(u64, u64)> {
    let mut out = vec![(0u64, 0u64); gs.len()];
    for (&m, &p) in map.iter().zip(photo) {
        if m == UNKNOWN || ignore[p as usize] {
            continue;
        }
        for (k, g) in gs.iter().enumerate() {
            let (a, b) = (g.contains(&m), g.contains(&p));
            out[k].0 += (a && b) as u64;
            out[k].1 += (a || b) as u64;
        }
    }
    out
}

/// mean agreement over the pose groups present
pub(super) fn mean_iou(parts: &[(u64, u64)]) -> f64 {
    let v: Vec<f64> = parts.iter().filter(|(_, u)| *u > 0).map(|(i, u)| *i as f64 / *u as f64).collect();
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

pub(super) fn add_parts(a: &mut [(u64, u64)], b: &[(u64, u64)]) {
    for (x, y) in a.iter_mut().zip(b) {
        x.0 += y.0;
        x.1 += y.1;
    }
}
