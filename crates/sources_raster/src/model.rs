//! Models as sources: a model reads another source's raster and produces a raster (for example
//! land-cover classes from an orthophoto). The manifest names the model on its hub, the runner
//! script and its pinned packages; everything is fetched and installed by code into the cache.
//! Outputs are cached by the input's contents, so rebuilding needs no inference.

use sources_core::Got;
use sources_core::manifest::Manifest;
use sources_core::net;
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
    /// more planes after them, each another source's band sampled at the input's pixel centres
    /// (near infrared, a height model): its values from lo to hi scaled to 0-255, and where
    /// `presence` a plane after it, 255 where that source has a value and 0 where it has none (so
    /// the model can tell a missing raster from a zero)
    #[serde(default)]
    planes: Vec<Plane>,
    /// runner script, relative to the repository
    script: String,
    /// model id on the hub and anything else the runner needs
    model: serde_json::Value,
    /// pinned packages: import name -> pip requirement
    packages: Vec<(String, String)>,
    /// names of the output classes, in index order
    classes: Vec<String>,
    /// coarsest input pixel size (m/px) this model can read reliably; coarser inputs return Nothing
    #[serde(default)]
    max_pixel_m: Option<f64>,
    python: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plane {
    source: String,
    band: String,
    range: [f32; 2],
    #[serde(default)]
    presence: bool,
}

pub use sources_core::python::ensure;

/// the bytes of each extra plane at the input's pixels (and its presence plane), in order
fn planes(inp: &Raster, planes: &[Plane], rasters: &[Raster]) -> Vec<Vec<u8>> {
    let mut out = vec![];
    for pl in planes {
        let r = rasters.iter().find(|r| r.source == pl.source);
        let b = r.and_then(|r| r.band(&pl.band).map(|b| (r, b)));
        let (mut v, mut has) = (vec![0u8; inp.w * inp.h], vec![0u8; inp.w * inp.h]);
        if let Some((r, b)) = b {
            for y in 0..inp.h {
                for x in 0..inp.w {
                    if let Some(z) = r.at(b, inp.at_px(x as f64 + 0.5, y as f64 + 0.5)).filter(|z| z.is_finite()) {
                        let t = ((z - pl.range[0]) / (pl.range[1] - pl.range[0])).clamp(0.0, 1.0);
                        v[y * inp.w + x] = (t * f32::from(u8::MAX)).round() as u8;
                        has[y * inp.w + x] = u8::MAX;
                    }
                }
            }
        }
        out.push(v);
        if pl.presence {
            out.push(has);
        }
    }
    out
}


pub fn fetch(m: &Manifest, _proj: &Proj, _half: f64, rasters: &[Raster]) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let Some(inp) = rasters.iter().find(|r| r.source == p.input) else {
        return Ok(Got::Nothing(format!("input {} has no raster here", p.input)));
    };
    if let Some(max_m) = p.max_pixel_m {
        if inp.pixel_m() > max_m {
            return Ok(Got::Nothing(format!("input {} is {:.3} m/px, coarser than this model's {:.2} m/px limit", p.input, inp.pixel_m(), max_m)));
        }
    }
    let idx: Vec<usize> = p.input_bands.iter().map(|b| inp.band(b).with_context(|| format!("input band {b}"))).collect::<Result<_>>()?;
    // the input's contents name the output
    let extra = planes(inp, &p.planes, rasters);
    let mut bytes = Vec::with_capacity(inp.w * inp.h * (idx.len() + extra.len()));
    for i in 0..inp.w * inp.h {
        for &b in &idx {
            bytes.push(inp.data[b].get(i).clamp(0.0, f32::from(u8::MAX)) as u8);
        }
        bytes.extend(extra.iter().map(|e| e[i]));
    }
    let h = net::hash8(&format!("{}x{} {} {}", inp.w, inp.h, serde_json::to_string(&p.model)?, net::hash_bytes(&bytes)));
    let dir = net::cache_root().join(&m.id);
    let out_path = dir.join(format!("{h}.bin"));
    let (out, hit) = net::cached_derived(&out_path, || {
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
            // the input's Web Mercator bounds (minx, miny, maxx, maxy), for a model that reads its
            // own imagery over the same grid
            .arg(serde_json::to_string(&inp.merc)?)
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

#[cfg(test)]
mod tests {
    use super::*;
    use map::gx::P;

    #[test]
    fn skips_input_coarser_than_max_pixel_m() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("sources/seg_ortho.json")).unwrap()).unwrap();
        let proj = Proj::new(35.72776, 139.88384);
        let (mx, my) = map::proj::merc(35.72776, 139.88384);
        // 100 px spanning 60 Mercator m at 35.7 N (~0.49 m/px on the ground > 0.22 m/px limit)
        let r = Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: 100,
            h: 100,
            data: vec![Band::U8(vec![0; 10_000]); 3],
            merc: [mx - 30.0, my - 30.0, mx + 30.0, my + 30.0],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        };
        assert!(r.pixel_m() > 0.22);
        match fetch(&m, &proj, 250.0, &[r]).unwrap() {
            Got::Nothing(why) => assert!(why.contains("coarser than"), "{why}"),
            _ => panic!("expected seg_ortho to skip coarse ortho"),
        }
    }
}

