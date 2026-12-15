use super::view::SceneDef;
use map::defs;
use map::schema::Map;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

pub const LISTING_WIDEN: f64 = std::f64::consts::SQRT_2;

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
mod score;
pub mod sheet;
pub mod views;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    id: String,
    kind: String,
    #[serde(default)]
    #[allow(dead_code)]
    notes: Vec<String>,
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
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    (!v.is_empty()).then(|| v[((v.len() - 1) as f64 * q).round() as usize])
}

fn load_services(d: &Def) -> Result<Vec<Service>> {
    d.services.iter().map(|path| Ok(serde_json::from_slice(&std::fs::read(defs::root().join(path)).with_context(|| path.clone())?)?)).collect()
}

pub fn run(map_dir: &Path) -> Result<()> {
    let d: Def = defs::load("photos")?;
    let map: Map = serde_json::from_slice(&std::fs::read(map_dir.join("map.json")).context("map.json")?)?;
    let svcs = load_services(&d)?;
    let results: Vec<Result<Option<String>>> = std::thread::scope(|sc| {
        let hs: Vec<_> = svcs.iter().map(|svc| sc.spawn(|| check::run_service(map_dir, &d, svc, &map))).collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("photo service thread panicked")))).collect()
    });
    let mut first_err = None;
    for (svc, r) in svcs.iter().zip(results) {
        match r {
            Ok(Some(line)) => println!("{line}"),
            Ok(None) => println!("{}: no daylight photos inside this square fetched in this run", svc.id),
            Err(e) => {
                println!("{}: {e:#}", svc.id);
                first_err.get_or_insert(e);
            }
        }
    }
    first_err.map_or(Ok(()), Err)
}
