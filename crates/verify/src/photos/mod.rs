//! Street-level check: open street photos inside the map square (services in `verify/*.json`,
//! settings in `defs/photos.toml`) are segmented by a street-scene model, and the map is ray cast
//! from each photo's camera. The builder never reads the photos.
//!
//! Each camera comes from the photo alone (TASKS D9, `pose`): the phone's own position (never a
//! position matched to a road line: those lines are the map's own street input), the heading from
//! the drive's direction of travel turned by the road's vanishing direction in the photo, the pitch
//! from the road's far end and the photo's vertical edges, the field of view from metadata (else the
//! photo's geometry, else both ends of the plausible range). Nothing about the pose is fitted to the
//! map, and no photo is kept or dropped by how well the map agrees: photos are left out only on
//! grounds the photo itself gives (night by sun elevation, unreadable, too dark or blurred, no
//! heading), each counted. How accurate the photo-only pose is, is measured on views cut from
//! panoramas whose pose is known (`accuracy`), and those measured errors set every tolerance.

use super::view::SceneDef;
use map::defs;
use map::schema::Map;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// the check lists photos over the place's square widened by this, its half-size to its half
/// diagonal (a photo off a corner still looks in)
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
    /// "kartaview" (phone photos listed per drive), "panoramax" (STAC search over a box) or
    /// "commons" (Wikimedia Commons geosearch, EXIF per file)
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
    /// kartaview: photos fetched each side of a drive's nearest photo (pages are in drive order)
    #[serde(default)]
    window: i64,
    /// most photos this service compares per run, where its images are slower than the defs' cap allows
    #[serde(default)]
    max_photos: Option<usize>,
    /// kartaview: field of a photo record holding the image url; panoramax: the asset key;
    /// commons: the thumbnail width asked for (px)
    image: String,
    /// kartaview: fields of the position, best first (the phone's own: never one matched to a road line)
    #[serde(default)]
    position: Vec<[String; 2]>,
    /// panoramax: pictures over a box: {w} {s} {e} {n} {limit}; paged by the next link;
    /// commons: files around a point: {lat} {lon} {radius} {limit}
    #[serde(default)]
    search: String,
    /// commons: image facts (EXIF) of up to `limit` files: {titles} {width}
    #[serde(default)]
    info: String,
    #[serde(default)]
    limit: usize,
    /// a 360-degree photo is cut to a perspective view this wide (degrees) and this size (px),
    /// looking along the drive, level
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
    /// photo services, each checked on its own (verify/*.json)
    services: Vec<String>,
    model: Model,
    /// photos kept along a drive are at least this far apart, metres
    spacing: f64,
    /// most photos one service compares per run; more are thinned by an even stride
    max_photos: usize,
    /// seconds a run spends starting image downloads
    fetch_budget_s: f64,
    /// photos taken with the sun lower than this (degrees above the horizon) are left out
    min_sun_elev_deg: f64,
    /// shares are also reported per band of sun elevation (degrees, band edges)
    sun_bands: Vec<f64>,
    out_size: [usize; 2],
    /// thin groups: found when the other side shows them within the measured heading error
    thin: Vec<String>,
    /// photo classes (patterns over the model's class names) -> group; "ignore" = never compared
    photo: Vec<(String, String)>,
    scene: SceneDef,
    ground: Ground,
    colour: BTreeMap<String, [u8; 3]>,
    unknown_colour: [u8; 3],
    /// a photo whose field of view is at least this (degrees) is a panorama
    pano_min_fov: f64,
    error_lines: usize,
    track: Track,
    pub(crate) pose: PoseDef,
    /// the photo-only pose's errors as measured on views of known pose (`mapmaker photos-pose`)
    measured: Measured,
    quality: quality::QualityDef,
    pub(crate) sample: sheet::SampleDef,
    pub(crate) accuracy: accuracy::AccuracyDef,
    /// named viewpoints of a map (`views`)
    views: views::ViewsDef,
    /// per-column boundaries compared (`compare::boundaries`)
    boundary: compare::BoundaryDef,
    /// the facade colour difference on the side-by-side sheet (`colour`)
    difference: colour::DifferenceDef,
    /// facades read in the photos (`facade`)
    facade: facade::FacadeDef,
}

/// the photo-only pose (`pose`)
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct PoseDef {
    /// photo groups that are the road
    pub road_groups: Vec<String>,
    pub bin_deg: f64,
    pub plateau_deg: f64,
    pub narrow_deg: f64,
    pub side_deg: f64,
    pub drop_deg: f64,
    /// elevation of the road's far end seen by a level camera (degrees)
    pub horizon_deg: f64,
    /// an edge counts toward a vertical within this angle of it (degrees)
    pub edge_tol_deg: f64,
    /// search ranges: lo, hi, step (degrees)
    pub pitch_range: [f64; 3],
    pub roll_range: [f64; 3],
    pub hfov_range: [f64; 3],
    pub hfov_contrast: f64,
    /// a stated heading within this of the direction of travel agrees with it (degrees)
    pub heading_agree: f64,
    /// the grey image the vertical edges are read from is this wide (px)
    pub edge_width: u32,
}

/// measured pose errors (90th percentiles), the tolerances of every comparison
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Measured {
    yaw_median_deg: f64,
    pitch_median_deg: f64,
    yaw_p90_deg: f64,
    pitch_p90_deg: f64,
    position_p90_m: f64,
}

/// the direction of travel at a photo: the main axis of the drive's positions around it
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Track {
    pub photos: usize,
    pub radius: f64,
    pub bend: f64,
    pub min_span: f64,
}

/// the ground seen in the photos, projected onto the plan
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
    /// standing groups whose bases are placed on the plan, and how near the map's own must be (m)
    standing: Vec<(String, f64)>,
    min_base_px: u32,
    base_reach: f64,
}

/// group ids are bytes: a table over every group id has this many entries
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
    /// the camera's compass direction as the service states it
    heading: Option<f64>,
    /// the photo's field of view as the service states it (360: a panorama); 0 when not stated
    fov: f64,
    /// a panorama: the compass direction of its centre column
    azimuth: Option<f64>,
    /// a panorama: the camera's tilt as the service states it (degrees; pitch up, roll right);
    /// None when it states none (the panorama is then not known to be level)
    tilt: Option<[f64; 2]>,
}

/// the q-quantile (nearest rank), None when empty
fn quantile(v: &[f64], q: f64) -> Option<f64> {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    (!v.is_empty()).then(|| v[((v.len() - 1) as f64 * q).round() as usize])
}

fn load_services(d: &Def) -> Result<Vec<Service>> {
    d.services.iter().map(|path| Ok(serde_json::from_slice(&std::fs::read(defs::root().join(path)).with_context(|| path.clone())?)?)).collect()
}

/// Each service is checked on its own (photos/<service>/); a service with no photos in the square
/// is reported, not a failure.
pub fn run(map_dir: &Path) -> Result<()> {
    let d: Def = defs::load("photos")?;
    let map: Map = serde_json::from_slice(&std::fs::read(map_dir.join("map.json")).context("map.json")?)?;
    let svcs = load_services(&d)?;
    // the services are independent: each is checked at the same time as the others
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
