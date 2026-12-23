use sources_core::Got;
use sources_core::manifest::Manifest;
use sources_core::net;
use map::proj::Proj;
use map::raster::{Band, Raster};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::io::Write;
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BandSpec {
    name: String,
    classes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    input: String,
    input_bands: Vec<String>,
    #[serde(default)]
    planes: Vec<Plane>,
    script: String,
    model: serde_json::Value,
    packages: Vec<(String, String)>,
    #[serde(default)]
    classes: Vec<String>,
    #[serde(default)]
    bands: Vec<BandSpec>,
    #[serde(default)]
    timeout_s: Option<u64>,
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

pub fn parse_ml_stats(stdout: &[u8]) -> Option<serde_json::Value> {
    String::from_utf8_lossy(stdout)
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("ML_STATS:"))
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64, rasters: &[Raster]) -> Result<Got> {
    fetch_with_stats(m, proj, half, rasters).map(|(g, _)| g)
}

pub fn fetch_with_stats(m: &Manifest, _proj: &Proj, _half: f64, rasters: &[Raster]) -> Result<(Got, Option<serde_json::Value>)> {
    let t0 = Instant::now();
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let band_specs: Vec<(String, Vec<String>)> = if p.bands.is_empty() {
        vec![("class".into(), p.classes.clone())]
    } else {
        p.bands.iter().map(|b| (b.name.clone(), b.classes.clone())).collect()
    };
    if band_specs.iter().any(|(_, c)| c.is_empty()) {
        bail!("{}: model bands must declare classes", m.id);
    }
    let Some(inp) = rasters.iter().find(|r| r.source == p.input) else {
        return Ok((Got::Nothing(format!("input {} has no raster here", p.input)), None));
    };
    if p.input == "ortho" {
        if let Err(why) = map::raster::validate_rgb_ortho(inp) {
            return Ok((Got::Nothing(format!("input {} failed validation: {why}", p.input)), None));
        }
    }
    let idx: Vec<usize> = p.input_bands.iter().map(|b| inp.band(b).with_context(|| format!("input band {b}"))).collect::<Result<_>>()?;
    let extra = planes(inp, &p.planes, rasters);
    let mut bytes = Vec::with_capacity(inp.w * inp.h * (idx.len() + extra.len()));
    for i in 0..inp.w * inp.h {
        for &b in &idx {
            bytes.push(inp.data[b].get(i).clamp(0.0, f32::from(u8::MAX)) as u8);
        }
        bytes.extend(extra.iter().map(|e| e[i]));
    }
    let model_json = serde_json::to_string(&p.model)?;
    let merc_json = serde_json::to_string(&inp.merc)?;
    let h = net::hash8(&format!("{}x{} {} {}", inp.w, inp.h, model_json, net::hash_bytes(&bytes)));
    let dir = net::cache_root().join(&m.id);
    let out_path = dir.join(format!("{h}.bin"));
    let stats_path = dir.join(format!("{h}.stats.json"));
    let timeout = Duration::from_secs(p.timeout_s.unwrap_or_else(|| net::def().ml_timeout_s));
    let (out, hit) = net::cached_derived(&out_path, || {
        if net::offline() {
            bail!("{}: model output not cached and offline", m.id);
        }
        ensure(&p.python, &p.packages)?;
        std::fs::create_dir_all(&dir)?;
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let pid = std::process::id();
        let in_path = dir.join(format!("{h}_{pid}_{seq}.in"));
        let tmp_out = dir.join(format!("{h}_{pid}_{seq}.out"));
        std::fs::File::create(&in_path)?.write_all(&bytes)?;
        let script = map::defs::root().join(&p.script);
        let tools_dir = script.parent().map(std::path::PathBuf::from).unwrap_or_else(|| map::defs::root().join("tools"));
        let mut cmd = Command::new(&p.python);
        cmd.arg(&script)
            .arg(&in_path)
            .arg(&tmp_out)
            .arg(inp.w.to_string())
            .arg(inp.h.to_string())
            .arg(format!("{}", inp.pixel_m()))
            .arg(&model_json)
            .arg(&merc_json)
            .env("HF_HOME", net::cache_root().join("hub"))
            .env("PYTHONPATH", tools_dir);
        let o = sources_core::python::run_command_timeout(&mut cmd, timeout, &format!("{} ({})", p.script, m.id));
        let _ = std::fs::remove_file(&in_path);
        let o = match o {
            Ok(o) => o,
            Err(err) => {
                let _ = std::fs::remove_file(&tmp_out);
                return Err(err);
            }
        };
        if !o.status.success() {
            let _ = std::fs::remove_file(&tmp_out);
            bail!("{} failed: {}", p.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
        }
        if let Some(st) = parse_ml_stats(&o.stdout) {
            let _ = net::write_atomic(&stats_path, serde_json::to_string(&st).unwrap_or_default().as_bytes());
        }
        let b = std::fs::read(&tmp_out);
        let _ = std::fs::remove_file(&tmp_out);
        Ok(b?)
    })?;
    let px = inp.w * inp.h;
    let nb = band_specs.len();
    if out.len() != px * nb {
        bail!("{}: model output has {} pixels, expected {} ({}x{} x {} bands)", m.id, out.len(), px * nb, inp.w, inp.h, nb);
    }
    let mut data = Vec::with_capacity(nb);
    let mut names = Vec::with_capacity(nb);
    for (bi, (bname, classes)) in band_specs.into_iter().enumerate() {
        let slice = out[bi * px..(bi + 1) * px].to_vec();
        if let Some(bad) = slice.iter().find(|c| **c as usize >= classes.len()) {
            bail!("{}: band {bname} class {bad} beyond the {} declared", m.id, classes.len());
        }
        names.push(bname);
        data.push(Band::U8(slice));
    }
    let mut r = inp.clone();
    r.source = m.id.clone();
    r.bands = names;
    r.data = data;
    let mut stats = std::fs::read(&stats_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if let Some(obj) = stats.as_object_mut() {
        obj.insert("cache_hit".into(), serde_json::json!(hit));
        obj.insert("wall_s".into(), serde_json::json!((t0.elapsed().as_secs_f64() * 1000.0).round() / 1000.0));
        obj.entry("infer_s").or_insert_with(|| serde_json::json!(0.0));
        obj.entry("peak_vram_mb").or_insert_with(|| serde_json::json!(0.0));
        obj.entry("tiles_or_photos").or_insert_with(|| serde_json::json!(0));
        obj.entry("batch_size").or_insert_with(|| serde_json::json!(0));
    }
    Ok((Got::Raster(r, hit, String::new()), Some(stats)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::gx::P;

    #[test]
    fn accepts_coarse_ortho_input() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("defs/models/seg_ortho.json")).unwrap()).unwrap();
        let p: Params = serde_json::from_value(m.params.clone()).unwrap();
        let proj = Proj::new(35.72776, 139.88384);
        let (mx, my) = map::proj::merc(35.72776, 139.88384);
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
        let idx: Vec<usize> = p.input_bands.iter().map(|b| r.band(b).unwrap()).collect();
        assert_eq!(idx.len(), p.input_bands.len());
    }

    #[test]
    fn owl_ortho_declares_class_band() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let m: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join("defs/models/owl_ortho.json")).unwrap()).unwrap();
        let p: Params = serde_json::from_value(m.params).unwrap();
        assert_eq!(p.bands.len(), 1);
        assert_eq!(p.bands[0].name, "class");
    }

    #[test]
    fn ortho_backed_models_skip_when_ortho_missing_or_invalid() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let proj = Proj::new(34.106, -118.152);
        let (mx, my) = map::proj::merc(34.106, -118.152);
        let bad_ortho = Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: 64,
            h: 64,
            data: vec![Band::U8(vec![0; 64 * 64]); 3],
            merc: [mx - 30.0, my - 30.0, mx + 30.0, my + 30.0],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        };
        for model_id in ["seg_ortho", "owl_ortho", "land_cover_flair", "tcd_trees"] {
            let m: Manifest = serde_json::from_str(&std::fs::read_to_string(root.join(format!("defs/models/{model_id}.json"))).unwrap()).unwrap();
            let got_missing = fetch(&m, &proj, 260.0, &[]).unwrap();
            assert!(matches!(got_missing, Got::Nothing(_)), "{model_id} did not skip missing ortho");
            let got_bad = fetch(&m, &proj, 260.0, std::slice::from_ref(&bad_ortho)).unwrap();
            assert!(matches!(got_bad, Got::Nothing(ref why) if why.contains("failed validation")), "{model_id} did not skip invalid ortho");
        }
    }
}
