//! Map generation: OpenStreetMap (Overpass, cached or bundled) -> `sim::map::MapData`.
//!
//! * [`load_bundled`] builds a map offline from a bundled extract (or the hand-made test map).
//! * [`map_for_latlon`] builds a ~600 m neighbourhood around any lat/lon, fetching from Overpass
//!   once and caching the response on disk.
//! * Building the same extract always yields the same `MapData::content_hash()`.
//!
//! After the import, [`fill::fill`] adds deterministic procedural fill where OSM runs out (yards,
//! fences, sheds, decks, bins, drains, streetlights, ...) from a seed; see `fill.rs`. Then
//! [`features::add_features`] adds the routes: fence gaps and holes, entrances to every garden, drainpipes,
//! tree records and roof-to-roof jumps.

pub mod aerial;
pub mod atp;
pub mod bays;
pub mod brands;
pub mod borders;
pub mod build;
pub mod city_points;
pub mod fr_buildings;
pub mod compare;
pub mod covariates;
pub mod de;
pub mod detect;
pub mod detect_fine;
pub mod elevation;
pub mod extra_sources;
pub mod features;
pub mod fill;
pub mod gamify;
pub mod passages;
pub mod fetch;
pub mod gather;
pub mod ign_lidar;
pub mod geocode;
pub mod imagery;
pub mod interior;
pub mod json;
pub mod lidar;
pub mod lots;
pub mod net;
pub mod osm;
pub mod overture;
pub mod ortho;
pub mod osmxml;
pub mod parcels;
pub mod place;
pub mod planting;
pub mod png;
pub mod porches;
pub mod presets;
pub mod real;
pub mod roof_homes;
pub mod region;
pub mod streets;
pub mod swiss;
pub mod survey;
pub mod survey_stats;
pub mod street_furniture;
pub mod tiles;
pub mod us_structures;
pub mod usfixtures;

use sim::map::MapData;
use std::fmt;
use std::path::{Path, PathBuf};

pub use build::{BuildReport, SIZE_M};

/// Side of the Overpass extracts bundled in the binary, metres.
pub const BUNDLED_SIZE_M: f64 = 600.0;
/// The smallest and largest map a request may ask for, metres.
pub const MIN_SIZE_M: f64 = 200.0;
pub const MAX_SIZE_M: f64 = 800.0;

pub const TEST_MAP_NAME: &str = "test-map";

/// Attribution string stored in every imported map and shown in-game.
pub const OSM_ATTRIBUTION: &str =
    "Map data \u{a9} OpenStreetMap contributors, available under the Open Database Licence (ODbL) - openstreetmap.org/copyright";

#[derive(Clone, Debug, PartialEq)]
pub enum MapgenError {
    /// No map is known by that name.
    UnknownMap(String),
    /// Bad lat/lon.
    BadPlace(String),
    /// The OSM data could not be parsed.
    Parse(String),
    /// Network / cache failure.
    Fetch(String),
    /// The generated map failed `MapData::validate`.
    Invalid(String),
}

impl fmt::Display for MapgenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MapgenError::UnknownMap(n) => {
                let names: Vec<&str> = presets::PRESETS.iter().map(|p| p.name).collect();
                write!(f, "unknown map '{n}' (available: {TEST_MAP_NAME}, {})", names.join(", "))
            }
            MapgenError::BadPlace(m) => write!(f, "bad place: {m}"),
            MapgenError::Parse(m) => write!(f, "cannot parse OSM data: {m}"),
            MapgenError::Fetch(m) => write!(f, "cannot fetch OSM data: {m}"),
            MapgenError::Invalid(m) => write!(f, "generated map is invalid: {m}"),
        }
    }
}
impl std::error::Error for MapgenError {}

/// Build a map from Overpass JSON text for the square centred on (lat, lon).
pub fn build_from_overpass_json(name: &str, lat: f64, lon: f64, json: &str) -> Result<(MapData, BuildReport), MapgenError> {
    build_from_overpass_json_seeded(name, lat, lon, json, fill::DEFAULT_SEED).map(|(m, r, _)| (m, r))
}

/// As [`build_from_overpass_json`] with an explicit fill seed; also returns what the fill added.
pub fn build_from_overpass_json_seeded(
    name: &str,
    lat: f64,
    lon: f64,
    json: &str,
    seed: u64,
) -> Result<(MapData, BuildReport, fill::FillReport), MapgenError> {
    build_from_overpass_json_sized(name, lat, lon, json, seed, SIZE_M)
}

/// As [`build_from_overpass_json_seeded`] for a square of `size` metres a side. Data larger than the
/// square is cropped to it; data smaller than it leaves the outer ring empty (then the fill covers it).
pub fn build_from_overpass_json_sized(
    name: &str,
    lat: f64,
    lon: f64,
    json: &str,
    seed: u64,
    size: f64,
) -> Result<(MapData, BuildReport, fill::FillReport), MapgenError> {
    if !(MIN_SIZE_M..=MAX_SIZE_M).contains(&size) {
        return Err(MapgenError::BadPlace(format!("map size {size} m is outside {MIN_SIZE_M}..{MAX_SIZE_M} m")));
    }
    if !(lat.is_finite() && lon.is_finite() && (-85.0..=85.0).contains(&lat) && (-180.0..=180.0).contains(&lon)) {
        return Err(MapgenError::BadPlace(format!("lat/lon out of range: {lat}, {lon}")));
    }
    build_from_overpass_json_places(name, lat, lon, json, None, seed, size)
}

/// As [`build_from_overpass_json_sized`] with the businesses of the square (an Overpass POI answer, see
/// [`brands::poi_query`]).
pub fn build_from_overpass_json_places(
    name: &str,
    lat: f64,
    lon: f64,
    json: &str,
    pois: Option<&str>,
    seed: u64,
    size: f64,
) -> Result<(MapData, BuildReport, fill::FillReport), MapgenError> {
    if !(MIN_SIZE_M..=MAX_SIZE_M).contains(&size) {
        return Err(MapgenError::BadPlace(format!("map size {size} m is outside {MIN_SIZE_M}..{MAX_SIZE_M} m")));
    }
    let places = match pois {
        Some(t) => Some(brands::parse_pois(t).map_err(MapgenError::Parse)?),
        None => None,
    };
    build_from_sources(name, lat, lon, size, seed, &Sources { overpass: json, parcels: None, aerial: None, lidar: None, fine: None, places: places.as_deref(), buildings: None, street_points: None, fr_buildings: None, ch: None, de: None })
        .map(|(m, r)| (m, r.build, r.fill))
}

/// Everything a map can be built from. Only the OSM extract is required.
pub struct Sources<'a> {
    /// Overpass JSON.
    pub overpass: &'a str,
    /// Tax parcels (lot lines, assessor storeys) from [`parcels::PROVIDERS`].
    pub parcels: Option<&'a [parcels::Parcel]>,
    /// An aerial photo of exactly the map square.
    pub aerial: Option<&'a aerial::Aerial>,
    /// A USGS 3DEP LiDAR point cloud of the square (map metres, already projected).
    pub lidar: Option<&'a lidar::Cloud>,
    /// A sharper (15 cm, leaf-off) photo of exactly the square, on the same grid as `aerial` (MassGIS).
    pub fine: Option<&'a aerial::Aerial>,
    /// Businesses: OSM shops, food and service amenities and branded places, plus chain points from other sources.
    pub places: Option<&'a [brands::Place]>,
    /// Building footprints from Overture (OSM conflated with ML footprints): the ones OSM lacks are added.
    pub buildings: Option<&'a [overture::Footprint]>,
    /// Street lights and hydrants a city records ([`city_points`]): they replace the generated ones of their kind.
    pub street_points: Option<&'a [(sim::map::PropKind, osm::LatLon)]>,
    /// France's building register (BD TOPO): walls, roofs, storeys, use ([`fr_buildings`]).
    pub fr_buildings: Option<&'a [fr_buildings::FrBuilding]>,
    /// Switzerland's cadastral survey and building register ([`swiss`]).
    pub ch: Option<&'a swiss::Registers>,
    /// Germany's cadastre (ALKIS vereinfacht: buildings with their function, land use) ([`de`]).
    pub de: Option<&'a de::Registers>,
}

/// What each stage of [`build_from_sources`] did.
#[derive(Clone, Debug, Default)]
pub struct SourcesReport {
    pub build: BuildReport,
    pub real: real::RealReport,
    pub fill: fill::FillReport,
    pub interior: interior::InteriorReport,
    pub streets: streets::StreetReport,
    pub porches: porches::PorchReport,
    pub brands: brands::BrandReport,
    /// Buildings added from Overture's footprints because OSM did not have them.
    pub overture_buildings_added: usize,
    /// Buildings outlined from LiDAR roofs that no map source had.
    pub roof_homes: roof_homes::RoofHomesReport,
    /// Bay windows built out from house fronts.
    pub bays: usize,
    /// Foundation shrubs and flower boxes.
    pub planting: planting::PlantingReport,
    /// Hydrants, mailboxes, post boxes, poles and signs.
    pub furniture: street_furniture::FurnitureReport,
}

/// The map as far as the sources show it, before anything is generated: the OSM import (with Overture's and the
/// LiDAR roofs' buildings), lot lines (real, or drawn from the street layout), what the photo shows in the yards,
/// what the LiDAR measured (roofs, storeys, trees, fences, hedges), and street widths. `survey` leaves out the
/// porches (partly generated); the map build adds them here so its order is unchanged.
pub struct Observed {
    pub map: MapData,
    /// The OSM extract with the added buildings (Overture's tagged `source=Overture (...)`, the LiDAR roofs'
    /// `source=LiDAR roof`), for the tags the map does not keep.
    pub osm: osm::Osm,
    pub proj: build::Projection,
    pub classes: Option<detect::ClassMap>,
    pub grids: Option<lidar::Grids>,
    crowns: Vec<(sim::map::Vec2, f32, f32)>,
    walled: bool,
    report: build::BuildReport,
    rr: real::RealReport,
    br: brands::BrandReport,
    pr: porches::PorchReport,
    pub streets: streets::StreetReport,
    overture_added: usize,
    pub roof_homes: roof_homes::RoofHomesReport,
    /// Lots from a parcel service: the first `real_lots` of `map.lots` (the rest are drawn from the street layout).
    pub real_lots: usize,
    /// Fences mapped in OSM: the first `osm_fences` of `map.fences` (the rest are the LiDAR's).
    pub osm_fences: usize,
    /// Where each tree prop came from, by position (OSM, the photo, the LiDAR); trees not listed are generated.
    pub tree_origins: Vec<(sim::map::Vec2, sim::map::Source)>,
}

/// See [`Observed`].
pub fn observe_sources(name: &str, lat: f64, lon: f64, size: f64, seed: u64, src: &Sources) -> Result<Observed, MapgenError> {
    stages(name, lat, lon, size, seed, src, true)
}

fn stages(name: &str, lat: f64, lon: f64, size: f64, seed: u64, src: &Sources, survey: bool) -> Result<Observed, MapgenError> {
    if !(MIN_SIZE_M..=MAX_SIZE_M).contains(&size) {
        return Err(MapgenError::BadPlace(format!("map size {size} m is outside {MIN_SIZE_M}..{MAX_SIZE_M} m")));
    }
    if !(lat.is_finite() && lon.is_finite() && (-85.0..=85.0).contains(&lat) && (-180.0..=180.0).contains(&lon)) {
        return Err(MapgenError::BadPlace(format!("lat/lon out of range: {lat}, {lon}")));
    }
    let mut osm = osm::parse(src.overpass).map_err(MapgenError::Parse)?;
    // Switzerland: the register's classes on OSM's buildings, then the survey's buildings OSM lacks (before
    // Overture's, which here are OSM's own).
    let ch = src.ch.map(|r| swiss::apply_to_osm(&mut osm, r)).unwrap_or_default();
    let av_added = src.ch.map_or(0, |r| overture::add_missing_buildings(&mut osm, &swiss::footprints(r)));
    // Germany: the cadastre's building functions and land use on the import, its buildings OSM lacks.
    let de_rep = src.de.map(|r| de::apply_to_osm(&mut osm, r)).unwrap_or_default();
    let alkis_added = src.de.map_or(0, |r| overture::add_missing_buildings(&mut osm, &de::footprints(r)));
    let overture_added = src.buildings.map_or(0, |fps| overture::add_missing_buildings(&mut osm, fps));
    let proj = build::Projection::with_size(lat, lon, size);
    // Roofs the elevation survey shows that neither OSM nor Overture has: buildings from the survey.
    // Not where a cadastre outlines every building (the Swiss AV, German ALKIS): the cloud's roofs add nothing there.
    let roof_homes = src
        .lidar
        .filter(|_| src.ch.is_none() && src.de.is_none())
        .map(|c| {
            let g = lidar::Grids::new(c);
            let veg = src.aerial.filter(|a| c.raster && (a.size - size).abs() < 0.5).map(|a| detect::veg_cells(&g, a));
            roof_homes::add_roof_homes(&mut osm, &g, &proj, region::region_code(lat, lon), veg.as_deref())
        })
        .unwrap_or_default();
    let mut attribution = OSM_ATTRIBUTION.to_string();
    if overture_added > 0 {
        attribution.push_str("; buildings OSM lacks: Overture Maps Foundation (ODbL; ML footprints from Microsoft and Google)");
    }
    if src.ch.is_some() {
        attribution.push_str("; buildings, pools and building classes: Amtliche Vermessung (geodienste.ch) and GWR (Federal Statistical Office)");
    }
    if src.de.is_some() {
        attribution.push_str("; buildings, parcels and land use: ALKIS, Geobasis NRW (dl-de/zero-2-0)");
    }
    if roof_homes.buildings > 0 {
        attribution.push_str("; buildings no map has: outlined from the elevation survey's roofs");
    }
    if let Some(p) = src.parcels.and_then(|v| v.first()) {
        attribution.push_str(&format!("; lot lines: {}", p.source));
    }
    if let Some(a) = src.aerial {
        // An orthophoto service names itself in `items`; NAIP items are tile ids.
        match imagery::PROVIDERS.iter().find(|p| p.name == a.items) {
            Some(p) => attribution.push_str(&format!("; yards from {} {}", p.attribution, a.date)),
            None => attribution.push_str(&format!("; yards from NAIP imagery {} (USDA FPAC, public domain)", a.date)),
        }
    }
    if let Some(f) = src.fine {
        attribution.push_str(&format!("; yard details from MassGIS 15 cm imagery {} (courtesy of MassGIS)", f.date));
    }
    if let Some(c) = src.lidar {
        match elevation::PROVIDERS.iter().find(|p| p.name == c.work_unit) {
            Some(p) => attribution.push_str(&format!("; roofs, trees and fences from {}", p.attribution)),
            None if c.work_unit == "IGN_LiDAR_HD" => attribution.push_str("; roofs, trees and fences from IGN LiDAR HD (Licence Ouverte 2.0)"),
            None if c.work_unit == "swissSURFACE3D" => attribution.push_str("; roofs, trees and fences from swissSURFACE3D, swisstopo (Open Government Data)"),
            None if c.work_unit == "NRW_3D_Messdaten" => attribution.push_str("; roofs, trees and fences from 3D-Messdaten, Geobasis NRW (dl-de/zero-2-0)"),
            None => attribution.push_str("; roofs, trees and fences from USGS 3DEP LiDAR (public domain)"),
        }
    }
    let (mut map, mut report) = build::build_map(name, &osm, &proj, region::region_code(lat, lon), &attribution);
    let duplicates = real::drop_duplicate_buildings(&mut map, &mut report.height_tagged);
    // Tree origins, by position: what each stage added (or moved) is that stage's.
    let tree_positions = |m: &MapData| -> Vec<sim::map::Vec2> { m.props.iter().filter(|p| p.kind == sim::map::PropKind::Tree).map(|p| p.pos).collect() };
    let mut tree_origins: Vec<(sim::map::Vec2, sim::map::Source)> = tree_positions(&map).into_iter().map(|p| (p, sim::map::Source::Osm)).collect();
    let note_new = |origins: &mut Vec<(sim::map::Vec2, sim::map::Source)>, now: Vec<sim::map::Vec2>, src: sim::map::Source| {
        let known = |p: &sim::map::Vec2| origins.iter().any(|(q, _)| (q.x - p.x).abs() < 0.01 && (q.y - p.y).abs() < 0.01);
        let fresh: Vec<sim::map::Vec2> = now.into_iter().filter(|p| !known(p)).collect();
        origins.extend(fresh.into_iter().map(|p| (p, src)));
    };
    let mut br = brands::BrandReport::default();
    if let Some(p) = src.places {
        brands::apply(&mut map, p, &proj, &mut br);
    }
    let mut rr = real::RealReport::default();
    rr.duplicate_buildings = duplicates;
    rr.ch = ch;
    rr.ch_buildings_added = av_added;
    rr.de = de_rep;
    rr.de_buildings_added = alkis_added;
    if let Some(p) = src.parcels {
        real::apply_lots(&mut map, p, &proj, &report.height_tagged, &mut rr);
        if let Some(c) = src.lidar {
            let n = map.lots.len();
            rr.lot_shift_m = real::register_lots(&mut map, n, c);
        }
        if let Some(fr) = src.fr_buildings {
            let n = map.lots.len();
            rr.fr = fr_buildings::apply(&mut map, fr, &proj, n);
        }
        if let Some(ch) = src.ch {
            let n = map.lots.len();
            rr.ch_lots_not_homes = swiss::mark_lots(&mut map, ch, &proj, n);
        }
        // Townhouse rows OSM maps as one footprint: one building per home (before LiDAR, so each gets its own roof).
        // Not where a cadastral survey outlines every building, each unit of a row its own (the Swiss AV): there a
        // footprint is one building, though it may span parcel lines (Bern: #97 and #100 cut into three "terraces").
        if src.ch.is_none() {
            rr.split = real::split_rows(&mut map, &mut report.height_tagged);
        }
        rr.halves_joined = real::join_home_halves(&mut map);
    }
    let real_lots = map.lots.len();
    // No parcel service here: lot lines from the street layout, so yards, fences and LiDAR fences have lines to follow.
    lots::synth_lots(&mut map);
    let (classes, mut crowns) = match src.aerial {
        Some(a) if (a.size - size).abs() < 0.5 => {
            let (c, t) = real::apply_aerial(&mut map, a, src.fine.filter(|f| (f.size - size).abs() < 0.5), build::tile_roofs_common(lat, lon), &mut rr);
            (Some(c), t)
        }
        _ => (None, Vec::new()),
    };
    note_new(&mut tree_origins, tree_positions(&map), sim::map::Source::Aerial);
    let walled = fill::walled_at(lat, lon);
    let fences_before_lidar = map.fences.len();
    let grids = src.lidar.map(|c| real::apply_lidar(&mut map, c, &report.height_tagged, &mut crowns, classes.as_ref(), &mut rr));
    rr.common_outbuildings = real::retype_common_outbuildings(&mut map);
    note_new(&mut tree_origins, tree_positions(&map), sim::map::Source::Lidar);
    if walled {
        // Where lots are walled, a line the cloud measured is a wall, not boards.
        // Low lines too: a garden wall, not chain link (Bordeaux audit).
        for f in map.fences[fences_before_lidar..].iter_mut().filter(|f| matches!(f.material, sim::map::FenceMaterial::Wood | sim::map::FenceMaterial::ChainLink)) {
            *f = sim::map::Fence::of(f.points.clone(), f.height, sim::map::FenceMaterial::Stone);
        }
    }
    let mut pr = porches::PorchReport::default();
    if !survey {
        porches::add_porches(&mut map, grids.as_ref(), seed, &mut pr);
    }
    let mut sr = streets::StreetReport::default();
    let mapped = streets::from_osm_sidewalks(&mut map, &mut sr);
    // Streets are measured on the leaf-off 15 cm photo where there is one (summer canopy hides them in NAIP).
    match (src.fine, rr.fine_shift_m, src.aerial, classes.as_ref()) {
        (Some(f), Some(shift), _, _) => streets::measure(&mut map, f, shift, &mapped, &mut sr),
        (_, _, Some(a), Some(_)) => streets::measure(&mut map, a, rr.aerial_shift_m, &mapped, &mut sr),
        _ => {}
    }
    Ok(Observed { map, osm, proj, classes, grids, crowns, walled, report, rr, br, pr, streets: sr, overture_added, roof_homes, real_lots, osm_fences: fences_before_lidar, tree_origins })
}

/// Build a map from every source given: the OSM import, then real lot lines and assessor storeys, then what
/// the aerial photo shows, then the fill for what no data shows, then passages and routes.
pub fn build_from_sources(name: &str, lat: f64, lon: f64, size: f64, seed: u64, src: &Sources) -> Result<(MapData, SourcesReport), MapgenError> {
    let Observed { mut map, classes, grids, crowns, walled, report, rr, mut br, pr, streets: mut sr, overture_added, roof_homes, tree_origins, .. } = stages(name, lat, lon, size, seed, src, false)?;
    lots::alley_aprons(&mut map);
    lots::street_drives(&mut map);
    let opts = fill::FillOptions { observed: classes.is_some(), classes: classes.as_ref(), lidar: grids.as_ref(), walled, hedged: fill::hedged_at(lat, lon), desert: fill::desert_at(lat, lon), privacy_fenced: fill::privacy_fenced_at(lat, lon) };
    let filled = fill::fill_with(&mut map, seed, &opts);
    fill::drop_fences_in_hedges(&mut map);
    fill::open_driveways(&mut map);
    fill::cut_fences_in_buildings(&mut map);
    lots::front_boundaries_with(&mut map, seed, grids.as_ref());
    passages::open_passages(&mut map);
    passages::open_houses(&mut map);
    brands::add_dumpsters(&mut map, &mut br);
    features::add_features_with(&mut map, seed, &crowns, &tree_origins);
    let (palm_street, palm_yard) = lots::palm_share_at(lat, lon);
    lots::make_palms(&mut map, palm_street, palm_yard);
    streets::park(&mut map, seed, &mut sr);
    let bays = bays::add_bays(&mut map, seed);
    let planted = planting::add_planting(&mut map, seed);
    let mut furniture = street_furniture::add_street_furniture(&mut map, seed);
    furniture.tall_unseen_dropped = street_furniture::drop_unseen_tall_props(&mut map, grids.as_ref());
    if let Some(pts) = src.street_points {
        furniture.city_points = street_furniture::use_city_points(&mut map, pts, &build::Projection::with_size(lat, lon, size));
    }
    let inside = interior::add_interiors(&mut map, seed);
    map.spawn = open_ground_spawn(&map);
    map.validate().map_err(|e| MapgenError::Invalid(format!("{e:?}")))?;
    Ok((map, SourcesReport { build: report, real: rr, fill: filled, interior: inside, streets: sr, porches: pr, brands: br, overture_buildings_added: overture_added, roof_homes, bays, planting: planted, furniture }))
}

/// Where a new animal starts: the walkable spot nearest the centre of the map that lies in the largest
/// connected stretch of open ground. The centre itself can be a walled-in courtyard (the Berlin extract's was:
/// 344 free square metres, no water or food within reach, so every run died of thirst), or a pocket cut off
/// from most of the neighbourhood by buildings and water.
pub fn open_ground_spawn(map: &MapData) -> sim::map::Vec2 {
    use sim::map::Vec2;
    let mut m = map.clone();
    m.build_index();
    let (w, h) = (m.width.floor() as i32, m.height.floor() as i32);
    if w <= 0 || h <= 0 {
        return map.spawn;
    }
    let centre = |x: i32, y: i32| Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
    let idx = |x: i32, y: i32| (y * w + x) as usize;
    let mut label = vec![u32::MAX; (w * h) as usize];
    let mut sizes: Vec<u32> = Vec::new();
    let mut stack: Vec<(i32, i32)> = Vec::new();
    for sy in 0..h {
        for sx in 0..w {
            if label[idx(sx, sy)] != u32::MAX || m.is_blocked(centre(sx, sy)) {
                continue;
            }
            let id = sizes.len() as u32;
            let mut n = 0u32;
            label[idx(sx, sy)] = id;
            stack.push((sx, sy));
            while let Some((x, y)) = stack.pop() {
                n += 1;
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= w || ny >= h || label[idx(nx, ny)] != u32::MAX || m.is_blocked(centre(nx, ny)) {
                        continue;
                    }
                    label[idx(nx, ny)] = id;
                    stack.push((nx, ny));
                }
            }
            sizes.push(n);
        }
    }
    let Some(big) = sizes.iter().enumerate().max_by_key(|(i, n)| (**n, std::cmp::Reverse(*i))).map(|(i, _)| i as u32) else {
        return map.spawn;
    };
    // Keep the original spawn if it is already in the big stretch.
    let (ox, oy) = (map.spawn.x.floor() as i32, map.spawn.y.floor() as i32);
    if ox >= 0 && oy >= 0 && ox < w && oy < h && label[idx(ox, oy)] == big && !m.is_blocked(map.spawn) {
        return map.spawn;
    }
    let (cx, cy) = (m.width / 2.0, m.height / 2.0);
    let mut best: Option<(f32, Vec2)> = None;
    for y in 0..h {
        for x in 0..w {
            if label[idx(x, y)] == big {
                let p = centre(x, y);
                let d = (p.x - cx).powi(2) + (p.y - cy).powi(2);
                if best.map_or(true, |(bd, _)| d < bd) {
                    best = Some((d, p));
                }
            }
        }
    }
    best.map_or(map.spawn, |(_, p)| p)
}

/// Where downloaded and derived data lives (caches, preset extracts, test fixtures, pictures): never inside the
/// repository, which holds code only. `URBAN_LIFE_DATA` if set, else the platform's local data folder
/// (`%LOCALAPPDATA%\urban_life` on Windows, `$XDG_DATA_HOME/urban_life` or `~/.local/share/urban_life` elsewhere).
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("URBAN_LIFE_DATA").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    if cfg!(windows) {
        if let Some(d) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(d).join("urban_life");
        }
    }
    if let Some(d) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(d).join("urban_life");
    }
    if let Some(h) = std::env::var_os("HOME") {
        return PathBuf::from(h).join(".local").join("share").join("urban_life");
    }
    std::env::temp_dir().join("urban_life")
}

/// The download cache: `<data_dir>/cache`.
pub fn cache_dir() -> PathBuf {
    data_dir().join("cache")
}

/// Load a bundled map by name: `test-map` or one of [`presets::PRESETS`]. Works offline.
pub fn load_bundled(name: &str) -> Result<MapData, MapgenError> {
    load_bundled_seeded(name, fill::DEFAULT_SEED)
}

/// As [`load_bundled`] with an explicit seed for the procedural fill.
pub fn load_bundled_seeded(name: &str, seed: u64) -> Result<MapData, MapgenError> {
    load_bundled_sized(name, seed, SIZE_M, &cache_dir())
}

/// As [`load_bundled_seeded`] for a square of `size` metres a side. Up to [`BUNDLED_SIZE_M`] the bundled
/// extract is cropped (offline); a larger square needs the Overpass data for that size, which is read
/// from `cache_dir` or fetched once and cached there.
pub fn load_bundled_sized(name: &str, seed: u64, size: f64, cache_dir: &Path) -> Result<MapData, MapgenError> {
    if name == TEST_MAP_NAME {
        let mut m = sim::map::test_map();
        interior::add_interiors(&mut m, seed);
        return Ok(m);
    }
    if let Some(f) = usfixtures::find(name) {
        // The US test neighbourhoods are built from their saved sources (OSM, parcels, NAIP) at their own size.
        return usfixtures::build(f, seed).map(|(m, _, _)| m);
    }
    let p = presets::find(name).ok_or_else(|| MapgenError::UnknownMap(name.to_string()))?;
    let json = if size > BUNDLED_SIZE_M {
        fetch::fetch_cached_sized(p.lat, p.lon, size, cache_dir).map_err(MapgenError::Fetch)?
    } else {
        presets::osm_json(p)?
    };
    let pois = presets::pois_json(p);
    build_from_overpass_json_places(p.name, p.lat, p.lon, &json, pois.as_deref(), seed, size).map(|(m, _, _)| m)
}

/// Build a map for any lat/lon. Uses the cache in `cache_dir`; fetches from Overpass only on a miss.
pub fn map_for_latlon(lat: f64, lon: f64, cache_dir: &Path) -> Result<MapData, MapgenError> {
    let text = fetch::fetch_cached(lat, lon, cache_dir).map_err(MapgenError::Fetch)?;
    let name = format!("osm_{lat:.4}_{lon:.4}");
    build_from_overpass_json(&name, lat, lon, &text).map(|(m, _)| m)
}

/// (south, west, north, east) in degrees of the square of `size` metres centred on (lat, lon): the box the
/// menu draws and hands to the sandbox.
pub fn square_bbox(lat: f64, lon: f64, size: f64) -> (f64, f64, f64, f64) {
    build::Projection::with_size(lat, lon, size).bbox()
}

/// Inverse of [`square_bbox`]: (lat, lon, size in metres) of a square box.
pub fn bbox_square((s, w, n, e): (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    let (lat, lon) = ((s + n) / 2.0, (w + e) / 2.0);
    let ky = build::Projection::with_size(lat, lon, 1.0).bbox();
    let size = (n - s) / (ky.2 - ky.0);
    (lat, lon, size, (e - w) / (ky.3 - ky.1))
}

/// Build the map for a box (south, west, north, east): its centre and side come from the box, the data from
/// the cache (an exact extract or a saved area that covers it) or Overpass. The box must be square to within
/// 2 m and 200..800 m a side.
pub fn load_area(bbox: (f64, f64, f64, f64), seed: u64, cache_dir: &Path) -> Result<MapData, MapgenError> {
    let (lat, lon, h, w) = bbox_square(bbox);
    if !(h.is_finite() && w.is_finite()) || (h - w).abs() > 2.0 {
        return Err(MapgenError::BadPlace(format!("the box is not square ({h:.0} m by {w:.0} m)")));
    }
    let size = h.round();
    // Every source is tried wherever it covers the place, each on its own (see `gather.rs`).
    let g = gather::gather(lat, lon, size, cache_dir)?;
    build_from_sources(&format!("osm_{lat:.5}_{lon:.5}"), lat, lon, size, seed, &g.sources()).map(|(m, _)| m)
}

/// As [`load_area`], with what each stage did (`SourcesReport::real.lots` says how many lots are real parcels).
pub fn load_area_report(bbox: (f64, f64, f64, f64), seed: u64, cache_dir: &Path) -> Result<(MapData, SourcesReport), MapgenError> {
    let (lat, lon, h, w) = bbox_square(bbox);
    if !(h.is_finite() && w.is_finite()) || (h - w).abs() > 2.0 {
        return Err(MapgenError::BadPlace(format!("the box is not square ({h:.0} m by {w:.0} m)")));
    }
    let size = h.round();
    let g = gather::gather(lat, lon, size, cache_dir)?;
    build_from_sources(&format!("osm_{lat:.5}_{lon:.5}"), lat, lon, size, seed, &g.sources())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_and_bbox_are_inverse() {
        let b = square_bbox(43.55, -80.25, 800.0);
        let (lat, lon, h, w) = bbox_square(b);
        assert!((lat - 43.55).abs() < 1e-9 && (lon + 80.25).abs() < 1e-9);
        assert!((h - 800.0).abs() < 1e-6 && (w - 800.0).abs() < 1e-6);
    }

    #[test]
    fn loads_test_map_and_rejects_unknown() {
        let m = load_bundled(TEST_MAP_NAME).unwrap();
        m.validate().unwrap();
        assert!(matches!(load_bundled("atlantis"), Err(MapgenError::UnknownMap(_))));
    }

    #[test]
    fn rejects_bad_latlon() {
        assert!(matches!(build_from_overpass_json("x", 123.0, 0.0, "{}"), Err(MapgenError::BadPlace(_))));
    }
}
