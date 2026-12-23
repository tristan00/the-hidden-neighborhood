use anyhow::{bail, Context, Result};
use map::claims::Claim;
use map::proj::Proj;
use serde::Deserialize;
use serde_json::{json, Value};
use sources_core::manifest::Manifest;
use sources_core::{net, Got};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    script: String,
    python: String,
    packages: Vec<(String, String)>,
    reader: Value,
    #[serde(default)]
    timeout_s: Option<u64>,
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64, raw_claims: &[Claim]) -> Result<Got> {
    fetch_with_stats(m, proj, half, raw_claims).map(|(g, _)| g)
}

fn cap_photos<'a>(raw: Vec<&'a Claim>, cap: usize) -> Vec<&'a Claim> {
    if raw.len() <= cap {
        return raw;
    }
    let mut seen_bins: std::collections::BTreeSet<(i64, i64, i32)> = std::collections::BTreeSet::new();
    let mut kept = Vec::with_capacity(cap);
    let mut overflow = Vec::new();
    for c in raw {
        let Some(p) = c.point() else { continue };
        let hbin = c.f("heading").map(|h| (h.rem_euclid(360.0) / 45.0).floor() as i32).unwrap_or(-1);
        let key = ((p.x / 10.0).floor() as i64, (p.y / 10.0).floor() as i64, hbin);
        if seen_bins.insert(key) {
            kept.push(c);
            if kept.len() >= cap {
                return kept;
            }
        } else {
            overflow.push(c);
        }
    }
    for c in overflow {
        if kept.len() >= cap {
            break;
        }
        kept.push(c);
    }
    kept
}

pub fn fetch_with_stats(m: &Manifest, _proj: &Proj, _half: f64, raw_claims: &[Claim]) -> Result<(Got, Option<Value>)> {
    let t0 = Instant::now();
    let raw_photos: Vec<&Claim> = cap_photos(raw_claims.iter().filter(|c| c.kind == "street_photo_raw").collect(), 320);
    if raw_photos.is_empty() {
        return Ok((Got::Nothing("no street photos fetched here".into()), None));
    }
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{}: params", m.id))?;
    let cache = net::cache_root().join(&m.id);
    std::fs::create_dir_all(&cache)?;
    let script = map::defs::root().join(&p.script);
    let script_hash = net::hash_bytes(&std::fs::read(&script).with_context(|| format!("reading {}", p.script))?);
    let cfg_hash = net::hash8(&p.reader.to_string());
    let mut todo: Vec<[String; 2]> = vec![];
    let mut job_keys = Vec::with_capacity(raw_photos.len());
    for c in &raw_photos {
        let Some(img_path) = c.s("image_path") else {
            job_keys.push(None);
            continue;
        };
        let pid = c.s("photo_id").unwrap_or(&c.fid);
        let key = net::hash8(&format!("{}:{pid}:{script_hash}:{cfg_hash}", c.source));
        let out_path = cache.join(format!("{key}.json"));
        if !net::is_fresh(&out_path, net::Ttl::Derived) && std::path::Path::new(img_path).exists() {
            todo.push([img_path.to_string(), out_path.display().to_string()]);
        }
        job_keys.push(Some(out_path));
    }
    let all_hit = todo.is_empty();
    let mut ml_stats = if all_hit {
        json!({
            "wall_s": (t0.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
            "infer_s": 0.0,
            "peak_vram_mb": 0.0,
            "tiles_or_photos": raw_photos.len(),
            "batch_size": 0,
            "cache_hit": true
        })
    } else {
        json!({})
    };
    if !todo.is_empty() {
        if net::offline() {
            bail!("{}: street photo reads not cached and offline", m.id);
        }
        sources_core::python::ensure(&p.python, &p.packages)?;
        let lp = cache.join(format!("todo_{}.json", net::hash8(&serde_json::to_string(&todo)?)));
        net::write_atomic(&lp, serde_json::to_string(&todo)?.as_bytes())?;
        let tools_dir = script.parent().map(std::path::PathBuf::from).unwrap_or_else(|| map::defs::root().join("tools"));
        let mut cmd = std::process::Command::new(&p.python);
        cmd.arg(&script)
            .arg(&lp)
            .arg(p.reader.to_string())
            .env("HF_HOME", net::cache_root().join("hub"))
            .env("PYTHONPATH", tools_dir);
        let timeout = Duration::from_secs(p.timeout_s.unwrap_or_else(|| net::def().ml_timeout_s));
        let o = sources_core::python::run_command_timeout(&mut cmd, timeout, &format!("{} ({})", p.script, m.id));
        let _ = std::fs::remove_file(&lp);
        let o = o?;
        if !o.status.success() {
            bail!("{} failed: {}", p.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
        }
        for pair in &todo {
            let p = std::path::Path::new(&pair[1]);
            if p.exists() {
                net::mark_refreshed(p);
            }
        }
        if let Some(st) = sources_raster::model::parse_ml_stats(&o.stdout) {
            ml_stats = st;
        }
        if let Some(obj) = ml_stats.as_object_mut() {
            obj.insert("wall_s".into(), json!((t0.elapsed().as_secs_f64() * 1000.0).round() / 1000.0));
            obj.insert("cache_hit".into(), json!(false));
        }
    }
    let mut claims = vec![];
    for (c, out_opt) in raw_photos.iter().zip(job_keys) {
        let Some(rp) = out_opt else { continue };
        if !rp.exists() {
            continue;
        }
        let r: Value = serde_json::from_slice(&std::fs::read(&rp)?)?;
        claims.extend(claims_from_read(&m.id, m.priority, c, r));
    }
    if claims.is_empty() {
        return Ok((Got::Nothing("no picture could be read".into()), Some(ml_stats)));
    }
    let photos_n = claims.iter().filter(|c| c.kind == "street_photo").count();
    let facades_n = claims.iter().filter(|c| c.kind == "facade").count();
    Ok((Got::Claims(claims, all_hit, format!("{photos_n} pictures read, {facades_n} facade observations")), Some(ml_stats)))
}

fn claims_from_read(m_id: &str, priority: i64, c: &Claim, r: Value) -> Vec<Claim> {
    let Value::Object(mut read) = r else { return vec![] };
    if read.get("skip").and_then(|v| v.as_bool()) == Some(true) {
        return vec![];
    }
    let facades_val = read.remove("facades");
    let mut photo_attrs: BTreeMap<String, Value> = read.into_iter().collect();
    if let Some(day) = c.s("day") {
        photo_attrs.insert("day".into(), json!(day));
    }
    if let Some(drive) = c.s("drive") {
        photo_attrs.insert("drive".into(), json!(drive));
    }
    if let Some(h) = c.f("heading") {
        photo_attrs.insert("heading".into(), json!(h));
    }
    let top_roof_cue = photo_attrs.get("facade_roof_cue").and_then(|v| v.as_str()).map(String::from);
    let top_wall_mat = photo_attrs.get("facade_material").and_then(|v| v.as_str()).map(String::from);
    let top_colour = photo_attrs.get("facade_colour").and_then(|v| v.as_str()).map(String::from);
    let mut out = vec![Claim {
        source: c.source.clone(),
        unit: c.unit.clone(),
        fid: c.fid.clone(),
        kind: "street_photo".into(),
        geom: c.geom.clone(),
        attrs: photo_attrs,
        priority,
        attrs_only: false,
    }];
    let cam_heading = c.f("heading");
    if let Some(Value::Array(items)) = facades_val {
        for (idx, item) in items.into_iter().enumerate() {
            let Value::Object(mut obj) = item else { continue };
            let colour = obj.remove("colour").and_then(|v| v.as_str().map(String::from));
            let wall_material = obj.remove("wall_material").and_then(|v| v.as_str().map(String::from));
            let roof_material = obj.remove("roof_cue").and_then(|v| v.as_str().map(String::from));
            let doors = obj.remove("doors").filter(|v| v.as_array().is_some_and(|a| !a.is_empty()));
            if colour.is_none() && wall_material.is_none() && roof_material.is_none() && doors.is_none() {
                continue;
            }
            let cx = obj.remove("cx").and_then(|v| v.as_f64());
            let az_off = obj.remove("az_offset_deg").and_then(|v| v.as_f64());
            let area = obj.remove("area").and_then(|v| v.as_f64());
            let wall_px = obj.remove("wall_px").and_then(|v| v.as_u64());
            let mat_p = obj.remove("mat_p").and_then(|v| v.as_f64());
            let roof_cue_p = obj.remove("roof_cue_p").and_then(|v| v.as_f64());
            let mut f_attrs = BTreeMap::new();
            if let Some(col) = colour {
                f_attrs.insert("colour".into(), json!(col));
            }
            if let Some(mat) = wall_material {
                f_attrs.insert("wall_material".into(), json!(mat));
            }
            if let Some(rm) = roof_material {
                f_attrs.insert("roof_material".into(), json!(rm));
            }
            if let Some(ds) = doors {
                f_attrs.insert("doors".into(), ds);
            }
            if let Some(x) = cx {
                f_attrs.insert("cx".into(), json!(x));
            }
            if let Some(off) = az_off {
                f_attrs.insert("az_offset_deg".into(), json!(off));
            }
            if let Some(ar) = area {
                f_attrs.insert("area".into(), json!(ar));
            }
            if let Some(wp) = wall_px {
                f_attrs.insert("wall_px".into(), json!(wp));
            }
            if let Some(mp) = mat_p {
                f_attrs.insert("mat_p".into(), json!(mp));
            }
            if let Some(rp) = roof_cue_p {
                f_attrs.insert("roof_cue_p".into(), json!(rp));
            }
            if let Some(h) = cam_heading {
                f_attrs.insert("cam_heading".into(), json!(h));
                let adj = (h + az_off.unwrap_or(0.0)).rem_euclid(360.0);
                f_attrs.insert("heading".into(), json!((adj * 100.0).round() / 100.0));
            }
            out.push(Claim {
                source: m_id.to_string(),
                unit: m_id.to_string(),
                fid: format!("{}_facade_{idx}", c.fid),
                kind: "facade".into(),
                geom: c.geom.clone(),
                attrs: f_attrs,
                priority,
                attrs_only: false,
            });
        }
    } else if top_roof_cue.is_some() || top_wall_mat.is_some() || top_colour.is_some() {
        let mut f_attrs = BTreeMap::new();
        if let Some(col) = top_colour {
            f_attrs.insert("colour".into(), json!(col));
        }
        if let Some(mat) = top_wall_mat {
            f_attrs.insert("wall_material".into(), json!(mat));
        }
        if let Some(rm) = top_roof_cue {
            f_attrs.insert("facade_roof_cue".into(), json!(rm));
        }
        if let Some(h) = cam_heading {
            f_attrs.insert("heading".into(), json!(h));
        }
        out.push(Claim {
            source: m_id.to_string(),
            unit: m_id.to_string(),
            fid: format!("{}_facade_0", c.fid),
            kind: "facade".into(),
            geom: c.geom.clone(),
            attrs: f_attrs,
            priority,
            attrs_only: false,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::Geom;

    #[test]
    fn claims_from_read_emits_multi_facade_azimuths_and_roof_cue() {
        let raw = Claim {
            source: "street_photos".into(),
            unit: "street_photos".into(),
            fid: "p1".into(),
            kind: "street_photo_raw".into(),
            geom: Geom::Point(geo::Coord { x: 0.0, y: 0.0 }),
            attrs: [("heading".into(), json!(10.0)), ("day".into(), json!("2024-05-01"))].into(),
            priority: 0,
            attrs_only: false,
        };
        let read = json!({
            "aspect": 2.0,
            "is_pano": true,
            "facades": [
                {"colour": "#ccaa88", "wall_material": "brick", "roof_cue": "tile", "cx": 0.25, "az_offset_deg": -90.0},
                {"colour": "#ddddee", "wall_material": "render", "roof_cue": "shingle", "cx": 0.75, "az_offset_deg": 90.0}
            ]
        });
        let claims = claims_from_read("street_read", 0, &raw, read);
        assert_eq!(claims.len(), 3);
        assert_eq!(claims[0].kind, "street_photo");
        assert_eq!(claims[0].f("heading"), Some(10.0));
        assert!(claims[0].attrs.get("facades").is_none());
        assert_eq!(claims[1].kind, "facade");
        assert_eq!(claims[1].fid, "p1_facade_0");
        assert_eq!(claims[1].f("heading"), Some(280.0));
        assert_eq!(claims[1].s("roof_material"), Some("tile"));
        assert_eq!(claims[1].s("wall_material"), Some("brick"));
        assert_eq!(claims[2].fid, "p1_facade_1");
        assert_eq!(claims[2].f("heading"), Some(100.0));
        assert_eq!(claims[2].s("roof_material"), Some("shingle"));
    }
}
