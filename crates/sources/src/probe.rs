use crate::{countries, fetch_one, Got};
use anyhow::{Context, Result};
use geo::BoundingRect;
use map::claims::{Claim, Geom};
use map::proj::Proj;
use map::raster::{validate_rgb_ortho, Raster};
use serde_json::Value;
use sources_core::manifest::{load_all, Manifest};
use sources_core::net;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeDef {
    sample_half: f64,
    parallel: usize,
    note_chars: usize,
    sample_stride: usize,
    examples: usize,
}

#[derive(serde::Deserialize, Default)]
struct LeftOutFile {
    #[serde(default)]
    source: Vec<LeftOutEntry>,
}

#[derive(serde::Deserialize)]
struct LeftOutEntry {
    host: String,
    kind: String,
    #[serde(default)]
    written: bool,
}

const PERCENTILES: [(&str, f64); 3] = [("p5", 0.05), ("p50", 0.5), ("p95", 0.95)];

const KEYED_HEADERS: &[&str] = &["authorization", "x-api-key", "api-key", "apikey", "x-auth-token"];
const KEYED_PARAMS: &[&str] = &["token", "apikey", "api_key", "access_token", "subscription-key", "auth"];

fn collect_urls(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) if s.starts_with("http://") || s.starts_with("https://") => out.push(s.clone()),
        Value::Array(a) => {
            for x in a {
                collect_urls(x, out);
            }
        }
        Value::Object(m) => {
            for x in m.values() {
                collect_urls(x, out);
            }
        }
        _ => {}
    }
}

fn check_headers(v: &Value) -> std::result::Result<(), String> {
    match v {
        Value::Object(m) => {
            if let Some(Value::Object(h)) = m.get("headers") {
                for (k, val) in h {
                    if KEYED_HEADERS.contains(&k.to_lowercase().as_str()) {
                        return Err(format!("non-keyless header {k}"));
                    }
                    if let Some(s) = val.as_str() {
                        if s.to_lowercase().starts_with("bearer ") {
                            return Err(format!("non-keyless bearer header {k}"));
                        }
                    }
                }
            }
            for x in m.values() {
                check_headers(x)?;
            }
        }
        Value::Array(a) => {
            for x in a {
                check_headers(x)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn blocked_hosts_and_urls() -> (BTreeSet<String>, BTreeSet<String>) {
    let mut hosts = BTreeSet::new();
    let mut urls = BTreeSet::new();
    let Some(res) = map::defs::try_load::<LeftOutFile>("sources_left_out") else {
        return (hosts, urls);
    };
    if let Ok(parsed) = res {
        for e in parsed.source {
            if !e.written && e.kind == "keyed" && !e.host.contains(' ') {
                hosts.insert(e.host.to_lowercase());
            }
        }
    }
    let blocked_dir = map::defs::root().join("sources/blocked");
    if let Ok(ms) = load_all(&blocked_dir) {
        for m in ms {
            let mut found = vec![];
            collect_urls(&m.params, &mut found);
            for u in found {
                urls.insert(u);
            }
        }
    }
    (hosts, urls)
}

pub fn check_keyless(m: &Manifest) -> std::result::Result<(), String> {
    check_headers(&m.params)?;
    let mut urls = vec![];
    collect_urls(&m.params, &mut urls);
    let (blocked_hosts, blocked_urls) = blocked_hosts_and_urls();
    for u in urls {
        if blocked_urls.contains(&u) {
            return Err(format!("blocked url {u}"));
        }
        let host = net::host_of(&u);
        if blocked_hosts.contains(&host) && !u.contains("SLIP_Public_Services") {
            return Err(format!("keyed host {host}"));
        }
        if let Some(q) = u.split('?').nth(1) {
            for pair in q.split('&') {
                if let Some((k, val)) = pair.split_once('=') {
                    if KEYED_PARAMS.contains(&k.to_lowercase().as_str()) && !val.is_empty() && !val.starts_with('{') {
                        return Err(format!("non-keyless query param {k}"));
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn validate_claims(claims: &[Claim], half: f64) -> std::result::Result<(), String> {
    if claims.is_empty() {
        return Err("empty claims".into());
    }
    let lim = half * 2.0;
    let mut overlap = 0usize;
    for c in claims {
        let ok = match &c.geom {
            Geom::Point(p) => p.x.is_finite() && p.y.is_finite() && p.x.abs() <= lim && p.y.abs() <= lim,
            Geom::Line(pts) => !pts.is_empty() && pts.iter().any(|p| p.x.is_finite() && p.y.is_finite() && p.x.abs() <= lim && p.y.abs() <= lim),
            Geom::Area(mp) => mp.bounding_rect().is_some_and(|r| {
                let (min, max) = (r.min(), r.max());
                min.x.is_finite() && min.y.is_finite() && max.x.is_finite() && max.y.is_finite() && max.x >= -lim && min.x <= lim && max.y >= -lim && min.y <= lim
            }),
        };
        if ok && !c.kind.is_empty() {
            overlap += 1;
        }
    }
    if overlap == 0 {
        return Err("no finite geometry overlapping probe window".into());
    }
    Ok(())
}

pub fn validate_elevation_raster(r: &Raster, stride: usize) -> std::result::Result<f64, String> {
    if r.w == 0 || r.h == 0 || r.data.is_empty() {
        return Err("empty elevation raster".into());
    }
    let bi = r.band("dtm").or_else(|| r.band("dsm")).or_else(|| r.band("height")).unwrap_or(0);
    let step = stride.max(1);
    let mut total = 0usize;
    let mut valid = 0usize;
    let mut sum = 0.0f64;
    let mut sum2 = 0.0f64;
    for i in (0..r.w * r.h).step_by(step) {
        total += 1;
        let v = r.data[bi].get(i) as f64;
        if v.is_finite() {
            valid += 1;
            sum += v;
            sum2 += v * v;
        }
    }
    if valid < 4 || valid * 4 < total {
        return Err(format!("insufficient finite elevation pixels ({valid}/{total})"));
    }
    let mean = sum / valid as f64;
    let std = (sum2 / valid as f64 - mean * mean).max(0.0).sqrt();
    if !std.is_finite() || std <= 0.01 || std >= 250.0 {
        return Err(format!("implausible elevation spread std={std:.3}m"));
    }
    Ok(std)
}

fn validate_raster(m: &Manifest, r: &Raster, pd: &ProbeDef) -> std::result::Result<String, String> {
    let name = m.raster_name();
    if name == "ortho" {
        validate_rgb_ortho(r)?;
        return Ok("rgb ok".into());
    }
    if matches!(name.as_str(), "lidar" | "dem" | "canopy" | "vegetation_height") {
        let std = validate_elevation_raster(r, pd.sample_stride)?;
        return Ok(format!("elev std={std:.2}m"));
    }
    Ok(String::new())
}

pub fn probe(dir: &Path, id: &str, proj: &Proj, half: f64) -> Result<String> {
    let pd: ProbeDef = map::defs::load("probe")?;
    let ms = load_all(dir)?;
    let m = ms.iter().find(|m| m.id == id).with_context(|| format!("no source {id} in {}", dir.display()))?;
    if let Err(why) = check_keyless(m) {
        return Ok(format!("{id}: non-keyless rejected: {why}"));
    }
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
            let check = validate_raster(m, &r, &pd).err();
            let stats: Vec<String> = (0..r.bands.len())
                .map(|b| {
                    let mut v: Vec<f64> = (0..r.w * r.h).step_by(pd.sample_stride).map(|i| r.data[b].get(i) as f64).filter(|x| x.is_finite()).collect();
                    v.sort_by(|a, b| a.total_cmp(b));
                    let q = |f: f64| v.get(((v.len() as f64 - 1.0) * f) as usize).copied().unwrap_or(f64::NAN);
                    let shown: Vec<String> = PERCENTILES.iter().map(|(label, f)| format!("{label} {:.2}", q(*f))).collect();
                    format!("{} {}", r.bands[b], shown.join(" "))
                })
                .collect();
            let warn = check.map(|w| format!(" [INVALID: {w}]")).unwrap_or_default();
            format!("{id}: raster {} ({}x{} px, {:.3} m/px, {}, {secs:.1}s) {note}{warn}\n  {}", r.source, r.w, r.h, r.pixel_m(), if hit { "cached" } else { "fetched" }, stats.join("\n  "))
        }
        Got::Claims(c, hit, note) => {
            let warn = validate_claims(&c, m.radius_m.unwrap_or(half)).err().map(|w| format!(" [INVALID: {w}]")).unwrap_or_default();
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
            let mut out = format!("{id}: {} claims ({}, {secs:.1}s) {note}{warn}", c.len(), if hit { "cached" } else { "fetched" });
            for (k, (n, attrs, ex)) in by {
                out += &format!("\n  {k}: {n}; attributes present: {attrs:?}\n    e.g. {}", ex.join(", "));
            }
            out
        }
    })
}

pub fn sample_half() -> Result<f64> {
    Ok(map::defs::load::<ProbeDef>("probe")?.sample_half)
}

pub struct Probed {
    pub id: String,
    pub sample: Option<[f64; 2]>,
    pub outcome: &'static str,
    pub count: usize,
    pub secs: f64,
    pub note: String,
}

pub fn probe_all(dir: &Path, only: &[String]) -> Result<Vec<Probed>> {
    let pd: ProbeDef = map::defs::load("probe")?;
    let all_ms = load_all(dir)?;
    let ms: Vec<&Manifest> = all_ms.iter().filter(|m| only.is_empty() || only.iter().any(|o| m.id.starts_with(o.as_str()))).collect();
    let queue = Mutex::new(ms);
    let out = Mutex::new(vec![]);
    std::thread::scope(|sc| {
        for _ in 0..pd.parallel.max(1) {
            sc.spawn(|| loop {
                let Some(m) = queue.lock().unwrap_or_else(|e| e.into_inner()).pop() else { break };
                let r = probe_one(&all_ms, m, &pd);
                out.lock().unwrap_or_else(|e| e.into_inner()).push(r);
            });
        }
    });
    let mut v = out.into_inner().unwrap_or_else(|e| e.into_inner());
    v.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(v)
}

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

fn probe_one(ms: &[Manifest], m: &Manifest, pd: &ProbeDef) -> Probed {
    let t = Instant::now();
    let mut p = Probed { id: m.id.clone(), sample: m.sample, outcome: "failed", count: 0, secs: 0.0, note: String::new() };
    let clip = |s: String| s.replace(['\t', '\n'], " ").chars().take(pd.note_chars).collect::<String>();
    if let Err(why) = check_keyless(m) {
        p.outcome = "non_keyless";
        p.note = clip(why);
        return p;
    }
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
        let given = read_claims(ms, m, &proj, half)?;
        fetch_one(m, &proj, half, &[], &given)
    })();
    p.secs = t.elapsed().as_secs_f64();
    match r {
        Ok(Got::Claims(c, _, note)) => {
            p.count = c.len();
            if c.is_empty() {
                p.outcome = "nothing";
                p.note = clip(note);
            } else if let Err(why) = validate_claims(&c, half) {
                p.outcome = "invalid";
                p.note = clip(format!("{why}; {note}"));
            } else {
                p.outcome = "answered";
                p.note = clip(note);
            }
        }
        Ok(Got::Raster(r, _, note)) => {
            p.count = r.w * r.h;
            match validate_raster(m, &r, pd) {
                Ok(vnote) => {
                    p.outcome = "answered";
                    let extra = if vnote.is_empty() { String::new() } else { format!(" [{vnote}]") };
                    p.note = clip(format!("{}x{} px, {:.3} m/px.{extra} {note}", r.w, r.h, r.pixel_m()));
                }
                Err(why) => {
                    p.outcome = "invalid";
                    p.note = clip(format!("{why}; {}x{} px, {:.3} m/px. {note}", r.w, r.h, r.pixel_m()));
                }
            }
        }
        Ok(Got::Nothing(why)) => {
            p.outcome = if why.starts_with("out_of_coverage") { "out_of_coverage" } else { "nothing" };
            p.note = clip(why);
        }
        Err(e) => p.note = clip(format!("{e:#}")),
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::gx::P;
    use map::raster::Band;
    use serde_json::json;

    fn test_manifest(params: Value) -> Manifest {
        serde_json::from_value(json!({
            "id": "test_src",
            "name": "test",
            "license": "CC0",
            "role": "facts",
            "adapter": "features",
            "priority": 50,
            "tile_zoom": 16,
            "coverage": "global",
            "params": params
        }))
        .unwrap()
    }

    #[test]
    fn check_keyless_rejects_tokens_and_headers() {
        let ok = test_manifest(json!({"url": "https://example.org/wfs?bbox={w},{s},{e},{n}", "protocol": "wfs", "axis": "lonlat"}));
        assert!(check_keyless(&ok).is_ok());

        let tok = test_manifest(json!({"url": "https://example.org/api?token=secret123"}));
        assert!(check_keyless(&tok).is_err());

        let hdr = test_manifest(json!({"url": "https://example.org/api", "headers": {"Authorization": "Bearer abc"}}));
        assert!(check_keyless(&hdr).is_err());
    }

    #[test]
    fn validate_claims_checks_overlap() {
        assert!(validate_claims(&[], 100.0).is_err());
        let far = Claim {
            source: "s".into(),
            unit: String::new(),
            fid: "1".into(),
            kind: "tree".into(),
            geom: Geom::Point(P { x: 5000.0, y: 5000.0 }),
            attrs: Default::default(),
            priority: 50,
            attrs_only: false,
        };
        assert!(validate_claims(&[far], 100.0).is_err());
        let near = Claim {
            source: "s".into(),
            unit: String::new(),
            fid: "2".into(),
            kind: "tree".into(),
            geom: Geom::Point(P { x: 10.0, y: -15.0 }),
            attrs: Default::default(),
            priority: 50,
            attrs_only: false,
        };
        assert!(validate_claims(&[near], 100.0).is_ok());
    }

    #[test]
    fn validate_elevation_raster_checks_spread() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let flat = Raster {
            source: "dem".into(),
            bands: vec!["dtm".into()],
            w: 16,
            h: 16,
            data: vec![Band::F32(vec![12.0; 256])],
            merc: [-50.0, -50.0, 50.0, 50.0],
            proj: Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        };
        assert!(validate_elevation_raster(&flat, 1).is_err());

        let vals: Vec<f32> = (0..256).map(|i| 10.0 + (i % 16) as f32 * 0.5).collect();
        let good = Raster {
            source: "dem".into(),
            bands: vec!["dtm".into()],
            w: 16,
            h: 16,
            data: vec![Band::F32(vals)],
            merc: [-50.0, -50.0, 50.0, 50.0],
            proj: Proj::new(0.0, 0.0),
            shift: P { x: 0.0, y: 0.0 },
        };
        assert!(validate_elevation_raster(&good, 1).is_ok());
    }
}
