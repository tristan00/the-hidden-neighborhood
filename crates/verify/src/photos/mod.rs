//! Street-level check: open street photos inside the map square (service in `verify/*.json`,
//! settings in `defs/photos.toml`) are segmented by a street-scene model, and the map is ray cast
//! from each photo's position. The builder never reads the photos.
//!
//! Photo positions are the phone's own (never the service's position matched to a road line: those
//! lines are the map's own street input), and the camera's direction is its stated heading, or the
//! direction of travel along the drive where the stated one disagrees. Photos taken with the sun
//! below `min_sun_elev_deg` (from their UTC time and position) are left out and counted. Every
//! photo with a pose is compared; none is dropped for disagreeing with the map.
//!
//! What the photo's own data leave open, a pitch and a field of view per drive, is fitted on the
//! pose groups (road and buildings), which are therefore reported as "used for pose". With
//! `--fitted` the old per-photo fit (a yaw refinement and a sideways shift chosen by agreement with
//! the map) is run instead and written to `photos_fitted/`, labelled, for comparison only: it moves
//! each camera toward the map and so is not evidence about it. Every group is compared pixel by
//! pixel, as a confusion between what the map shows and what the photo shows, and per-group shares;
//! no score is made of them.

use super::view::{Pano, SceneDef};
use map::defs;
use map::schema::Map;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod check;
mod fetch;
mod pose;
mod score;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    id: String,
    /// "kartaview" (phone photos listed per drive) or "panoramax" (STAC search over a box)
    kind: String,
    #[serde(default)]
    #[allow(dead_code)]
    notes: Vec<String>,
    /// camera height above the ground, metres
    camera_height: f64,
    /// kartaview: photos near a point (one per drive), paged: {lat} {lon} {radius} {page}
    #[serde(default)]
    near: String,
    /// kartaview: every photo of a drive, paged: {id} {per_page} {page}
    #[serde(default)]
    sequence: String,
    #[serde(default)]
    per_page: usize,
    max_pages: usize,
    /// kartaview: drives fetched whole, nearest first (the near endpoint orders by distance);
    /// the rest are counted as left out
    #[serde(default)]
    max_drives: usize,
    /// kartaview: photos fetched each side of a drive's nearest photo (pages are in drive order):
    /// enough to cross the square, instead of the whole drive
    #[serde(default)]
    window: i64,
    /// most photos this service compares per run, where its images are slower than the defs' cap allows
    #[serde(default)]
    max_photos: Option<usize>,
    /// kartaview: field of a photo record holding the image url; panoramax: the asset key
    image: String,
    /// kartaview: fields of the position, best first (the phone's own: never one matched to a road line)
    #[serde(default)]
    position: Vec<[String; 2]>,
    /// panoramax: pictures over a box: {w} {s} {e} {n} {limit}; paged by the next link
    #[serde(default)]
    search: String,
    #[serde(default)]
    limit: usize,
    /// a 360-degree photo is cut to a perspective view this wide (degrees) and this size (px),
    /// looking along the drive: its camera is then known exactly (no pitch or field of view to fit)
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
struct Def {
    /// photo services, each checked on its own (verify/*.json)
    services: Vec<String>,
    model: Model,
    /// photos kept along a drive are at least this far apart, metres
    spacing: f64,
    /// most photos one service compares per run; more are thinned by an even stride
    max_photos: usize,
    /// seconds a run spends starting image downloads; photos not yet fetched then wait for the next
    /// run (images are cached, so each run adds to what the last fetched)
    fetch_budget_s: f64,
    /// photos taken with the sun lower than this (degrees above the horizon) are left out
    min_sun_elev_deg: f64,
    pano_deg: f64,
    pano_elev: [f64; 2],
    fit_size: [usize; 2],
    out_size: [usize; 2],
    /// sideways shifts of the stated position tried per photo: lo, hi, step (metres; GPS error)
    lateral: [f64; 3],
    /// rounds of (per-drive pitch and field of view, then per-photo yaw and shift)
    fit_rounds: usize,
    /// pitch: lo, hi, step (degrees)
    pitch: [f64; 3],
    /// horizontal field of view: lo, hi, step (degrees)
    hfov: [f64; 3],
    /// thin groups and the tolerance (degrees across) within which the other side must show them
    thin: Vec<(String, f64)>,
    /// a stated heading further than this from the direction of travel (degrees) is replaced by it
    heading_agree: f64,
    /// the direction of travel, from the drive's own positions
    track: Track,
    /// per-photo yaw around the stated heading: +- range, step (degrees)
    yaw_refine: [f64; 2],
    /// the parts the pose is fitted on (the mean of their agreements), each a set of groups taken
    /// as one (paint lies on the road)
    pose_groups: Vec<Vec<String>>,
    /// photo classes (patterns over the model's class names) -> group; "ignore" = never compared
    /// (cars, people: they hide what is behind them); a class matching nothing is "photo only"
    photo: Vec<(String, String)>,
    scene: SceneDef,
    ground: Ground,
    colour: BTreeMap<String, [u8; 3]>,
    /// the colour of a group with none in `colour`
    unknown_colour: [u8; 3],
    /// a photo whose field of view is at least this (degrees) is a panorama
    pano_min_fov: f64,
    /// lines of the street model's error output quoted when it fails
    error_lines: usize,
}

/// group ids are bytes: a table over every group id has this many entries
const GROUP_IDS: usize = u8::MAX as usize + 1;

/// the direction of travel at a photo: the main axis of the drive's positions around it
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    /// photos taken on each side of the photo, at most
    photos: usize,
    /// and no farther from it than this (m)
    radius: f64,
    /// a bend: the spread across the axis is more than this share of the spread along it
    bend: f64,
    /// the photos taken must span at least this along the axis (m)
    min_span: f64,
}

/// the ground seen in the photos, projected onto the plan
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ground {
    /// groups that lie on the ground
    groups: Vec<String>,
    cell: f64,
    /// farther than this from the camera a pixel covers too much ground to place
    reach: f64,
    /// a cell is drawn when this many pixels saw it and this share of them agree
    min_obs: usize,
    majority: f64,
    px_per_m: f64,
    /// the plan under the drawing is darkened to this share
    dim: f64,
    /// standing groups whose bases are placed on the plan, and how near the map's own must be (m)
    standing: Vec<(String, f64)>,
    /// a base cell counts when this many photo pixels put a base there
    min_base_px: u32,
    /// bases are placed only this close to the camera
    base_reach: f64,
    /// how far off the fitted pitch may be (degrees), for the tolerance of far bases
    pitch_error: f64,
}

#[derive(Clone, Debug, Serialize)]
struct Photo {
    id: String,
    seq: String,
    idx: i64,
    lat: f64,
    lon: f64,
    time: String,
    url: String,
    /// the camera's compass direction as the service states it
    heading: Option<f64>,
    /// the photo's field of view as the service states it (360: a panorama); 0 when not stated
    fov: f64,
    /// a panorama: the compass direction of its centre column
    azimuth: Option<f64>,
    /// a panorama: the camera's tilt as the service states it (degrees; pitch up, roll right)
    tilt: [f64; 2],
}

struct Shot {
    p: Photo,
    eye: [f64; 3],
    heading: f64,
    /// views from the stated position shifted sideways
    panos: Vec<(f64, Pano)>,
    /// photo groups at the fit size and at the output size
    fit: Vec<u8>,
    full: Vec<u8>,
    rgb: image::RgbImage,
    seg: PathBuf,
}

/// the q-quantile (nearest rank), None when empty
fn quantile(v: &[f64], q: f64) -> Option<f64> {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    (!v.is_empty()).then(|| v[((v.len() - 1) as f64 * q).round() as usize])
}

fn range(r: [f64; 3]) -> Vec<f64> {
    let n = ((r[1] - r[0]) / r[2]).round() as i64;
    (0..=n).map(|k| r[0] + k as f64 * r[2]).collect()
}

/// `fitted`: run the per-photo pose fit against the map (for comparison with the stated pose).
/// Each service is checked on its own (photos/<service>/); a service with no photos in the square
/// is reported, not a failure.
pub fn run(map_dir: &Path, fitted: bool) -> Result<()> {
    let d: Def = defs::load("photos")?;
    let map: Map = serde_json::from_slice(&std::fs::read(map_dir.join("map.json")).context("map.json")?)?;
    let svcs: Vec<Service> = d.services.iter().map(|path| Ok(serde_json::from_slice(&std::fs::read(defs::root().join(path)).with_context(|| path.clone())?)?)).collect::<Result<_>>()?;
    // the services are independent: each is checked at the same time as the others, so a slow one
    // does not hold the rest back
    let results: Vec<Result<Option<String>>> = std::thread::scope(|sc| {
        let hs: Vec<_> = svcs.iter().map(|svc| sc.spawn(|| check::run_service(map_dir, fitted, &d, svc, &map))).collect();
        hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("photo service thread panicked")))).collect()
    });
    let mut first_err = None;
    for (svc, r) in svcs.iter().zip(results) {
        match r {
            Ok(Some(line)) => println!("{line}"),
            Ok(None) => println!("{}: no daylight photos with a heading inside this square fetched in this run", svc.id),
            Err(e) => {
                println!("{}: {e:#}", svc.id);
                first_err.get_or_insert(e);
            }
        }
    }
    first_err.map_or(Ok(()), Err)
}
