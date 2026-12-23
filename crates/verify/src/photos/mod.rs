use map::defs;
use map::schema::Map;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub const UNKNOWN: u8 = u8::MAX;
pub const LISTING_WIDEN: f64 = std::f64::consts::SQRT_2;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct SceneDef {
    pub cell: f64,
    pub reach: f64,
    pub surface: BTreeMap<String, String>,
    pub barrier: BTreeMap<String, String>,
    pub barrier_form: BTreeMap<String, String>,
    pub building: String,
    pub tree: String,
    pub shrub: String,
    pub marking: String,
    pub sky: String,
    pub trunk_radius: f64,
    pub barrier_width: BTreeMap<String, f64>,
    pub hipped: String,
    pub prop: BTreeMap<String, (String, f64)>,
}

pub fn barrier_group<'a>(d: &'a SceneDef, b: &map::schema::Barrier) -> Option<&'a str> {
    d.barrier_form.get(&b.form).or_else(|| d.barrier.get(&b.kind)).map(String::as_str)
}

pub mod accuracy;
mod check;
mod colour;
mod commons;
mod compare;
mod facade;
mod fetch;
mod pose;
pub mod probe;
mod quality;
mod scene3d;
mod score;
pub mod sheet;
pub mod views;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    id: String,
    kind: String,
    #[serde(default, rename = "notes")]
    _notes: serde::de::IgnoredAny,
    camera_height: f64,
    #[serde(default)]
    near: String,
    #[serde(default)]
    sequence: String,
    #[serde(default)]
    per_page: usize,
    max_pages: usize,
    #[serde(default)]
    max_drives: usize,
    #[serde(default)]
    window: i64,
    #[serde(default)]
    max_photos: Option<usize>,
    image: String,
    #[serde(default)]
    position: Vec<[String; 2]>,
    #[serde(default)]
    search: String,
    #[serde(default)]
    info: String,
    #[serde(default)]
    limit: usize,
    #[serde(default)]
    crop: Option<Crop>,
    attribution: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Crop {
    hfov: f64,
    size: [u32; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    script: String,
    python: String,
    packages: Vec<(String, String)>,
    params: Value,
}

#[derive(Deserialize)]
pub(crate) struct Def {
    services: Vec<String>,
    model: Model,
    spacing: f64,
    max_photos: usize,
    fetch_budget_s: f64,
    min_sun_elev_deg: f64,
    sun_bands: Vec<f64>,
    out_size: [usize; 2],
    thin: Vec<String>,
    photo: Vec<(String, String)>,
    scene: SceneDef,
    ground: Ground,
    colour: BTreeMap<String, [u8; 3]>,
    unknown_colour: [u8; 3],
    pano_min_fov: f64,
    error_lines: usize,
    track: Track,
    pub(crate) pose: PoseDef,
    measured: Measured,
    quality: quality::QualityDef,
    pub(crate) sample: sheet::SampleDef,
    pub(crate) accuracy: accuracy::AccuracyDef,
    views: views::ViewsDef,
    boundary: compare::BoundaryDef,
    difference: colour::DifferenceDef,
    facade: facade::FacadeDef,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct PoseDef {
    pub road_groups: Vec<String>,
    pub bin_deg: f64,
    pub plateau_deg: f64,
    pub narrow_deg: f64,
    pub side_deg: f64,
    pub drop_deg: f64,
    pub horizon_deg: f64,
    pub edge_tol_deg: f64,
    pub pitch_range: [f64; 3],
    pub roll_range: [f64; 3],
    pub hfov_range: [f64; 3],
    pub hfov_contrast: f64,
    pub heading_agree: f64,
    pub edge_width: u32,
}

#[derive(Deserialize)]
struct Measured {
    yaw_median_deg: f64,
    pitch_median_deg: f64,
    yaw_p90_deg: f64,
    pitch_p90_deg: f64,
    position_p90_m: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Track {
    pub photos: usize,
    pub radius: f64,
    pub bend: f64,
    pub min_span: f64,
}

#[derive(Deserialize)]
struct Ground {
    groups: Vec<String>,
    cell: f64,
    reach: f64,
    min_obs: usize,
    majority: f64,
    px_per_m: f64,
    dim: f64,
    standing: Vec<(String, f64)>,
    min_base_px: u32,
    base_reach: f64,
}

const GROUP_IDS: usize = u8::MAX as usize + 1;

#[derive(Clone, Debug, Serialize)]
struct Photo {
    id: String,
    seq: String,
    idx: i64,
    lat: f64,
    lon: f64,
    time: String,
    url: String,
    heading: Option<f64>,
    fov: f64,
    azimuth: Option<f64>,
    tilt: Option<[f64; 2]>,
}

fn quantile(v: &[f64], q: f64) -> Option<f64> {
    map::quantile(&mut v.to_vec(), q)
}

fn load_services(d: &Def) -> Result<Vec<Service>> {
    d.services.iter().map(|path| Ok(serde_json::from_slice(&std::fs::read(defs::root().join(path)).with_context(|| path.clone())?)?)).collect()
}

fn summarize_service_results(svcs: &[Service], results: Vec<Result<Option<String>>>) -> Result<()> {
    let mut first_err = None;
    let mut ok_count = 0usize;
    for (svc, r) in svcs.iter().zip(results) {
        match r {
            Ok(Some(line)) => {
                ok_count += 1;
                println!("{line}");
            }
            Ok(None) => {
                ok_count += 1;
                println!("{}: no daylight photos inside this square fetched in this run", svc.id);
            }
            Err(e) => {
                eprintln!("{}: warning: {e:#}", svc.id);
                first_err.get_or_insert(e);
            }
        }
    }
    if ok_count > 0 {
        return Ok(());
    }
    first_err.map_or(Ok(()), Err)
}

pub fn run(map_dir: &Path) -> Result<()> {
    let d: Def = defs::load("photos")?;
    let map: Map = serde_json::from_slice(&std::fs::read(map_dir.join("map.json")).context("map.json")?)?;
    let svcs = load_services(&d)?;
    let results: Vec<Result<Option<String>>> = std::thread::scope(|sc| {
        let hs: Vec<_> = svcs.iter().map(|svc| sc.spawn(|| check::run_service(map_dir, &d, svc, &map))).collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("photo service thread panicked")))).collect()
    });
    summarize_service_results(&svcs, results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn photos_toml_covers_all_prop_kinds() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        defs::init(&root);
        let def: Def = defs::load("photos").expect("defs/photos.toml loads");
        let mapped: BTreeSet<&str> = def.scene.prop.keys().map(String::as_str).collect();
        let mut required: BTreeSet<String> = BTreeSet::new();

        let place: Value = defs::load("fill/place").expect("defs/fill/place.toml");
        if let Some(rows) = place.get("row").and_then(Value::as_array) {
            for r in rows {
                if r.get("emit").and_then(Value::as_str) == Some("prop") {
                    if let Some(ks) = r.get("kinds").and_then(Value::as_array) {
                        for k in ks.iter().filter_map(Value::as_str) {
                            required.insert(k.to_string());
                        }
                    } else if let Some(n) = r.get("name").and_then(Value::as_str) {
                        required.insert(n.to_string());
                    }
                }
            }
        }

        let prop_def: Value = defs::load("concepts/prop").expect("defs/concepts/prop.toml");
        fn collect_props(v: &Value, out: &mut BTreeSet<String>) {
            match v {
                Value::Object(m) => {
                    if let Some(p) = m.get("prop").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                        out.insert(p.to_string());
                    }
                    for val in m.values() {
                        collect_props(val, out);
                    }
                }
                Value::Array(a) => a.iter().for_each(|x| collect_props(x, out)),
                _ => {}
            }
        }
        collect_props(&prop_def, &mut required);

        let path_def: Value = defs::load("concepts/path").expect("defs/concepts/path.toml");
        if let Some(pitch) = path_def.get("pitch") {
            if let Some(ks) = pitch.get("mapped").and_then(Value::as_array) {
                for k in ks.iter().filter_map(Value::as_str) {
                    required.insert(k.to_string());
                }
            }
            if let Some(sports) = pitch.get("sport").and_then(Value::as_object) {
                for s in sports.values() {
                    if let Some(eq) = s.get("equipment").and_then(Value::as_str).filter(|e| !e.is_empty()) {
                        required.insert(eq.to_string());
                    }
                }
            }
        }

        let struct_def: Value = defs::load("concepts/structure").expect("defs/concepts/structure.toml");
        if let Some(mp) = struct_def.get("catenary").and_then(|c| c.get("mast_prop")).and_then(Value::as_str) {
            required.insert(mp.to_string());
        }

        let det_def: Value = defs::load("concepts/detected").expect("defs/concepts/detected.toml");
        if let Some(emits) = det_def.get("emit").and_then(Value::as_object) {
            for (k, v) in emits {
                if v.as_str() == Some("prop") {
                    required.insert(k.clone());
                }
            }
        }

        let things_def: Value = defs::load("game/things").expect("defs/game/things.toml");
        if let Some(kinds) = things_def.get("kind").and_then(Value::as_object) {
            for k in kinds.values() {
                if let Some(ps) = k.get("props").and_then(Value::as_array) {
                    for p in ps.iter().filter_map(Value::as_str) {
                        required.insert(p.to_string());
                    }
                }
            }
        }

        let missing: Vec<String> = required.into_iter().filter(|k| !mapped.contains(k.as_str())).collect();
        assert!(missing.is_empty(), "missing prop kinds in defs/photos.toml [scene.prop]: {missing:?}");
    }

    #[test]
    fn summarize_service_results_succeeds_if_any_service_succeeds() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        defs::init(&root);
        let d: Def = defs::load("photos").unwrap();
        let svcs = load_services(&d).unwrap();
        assert!(svcs.len() >= 2);
        let partial_ok = vec![
            Ok(None),
            Ok(Some("panoramax: 2 posed".into())),
            Err(anyhow::anyhow!("GET commons.wikimedia.org: status 429")),
        ];
        assert!(summarize_service_results(&svcs[..3], partial_ok).is_ok());

        let all_err = vec![
            Err(anyhow::anyhow!("fail 1")),
            Err(anyhow::anyhow!("fail 2")),
            Err(anyhow::anyhow!("fail 3")),
        ];
        assert!(summarize_service_results(&svcs[..3], all_err).is_err());
    }
}
