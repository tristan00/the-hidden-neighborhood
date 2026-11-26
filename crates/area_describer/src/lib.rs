//! Describe a real place from the world's open data: [`describe`] gathers every source that covers a square (OSM,
//! building footprints, parcels, registers, an aerial photo, a point cloud or surface model, businesses, city
//! records), reads what each shows, and returns an [`area::Area`]: its streets, ground, properties (lot, buildings,
//! yard) and what stands outside them. Nothing is invented for play; what no source shows is left unknown.
//!
//! The work happens on a flat [`scene::Scene`] where each item keeps its source, so a later source can confirm or
//! correct an earlier one; [`export`] then groups it into properties and drops the sources.

mod aerial;
mod atp;
mod borders;
mod brands;
mod build;
mod city_points;
mod crs;
mod de;
mod detect;
mod detect_fine;
mod elevation;
mod export;
mod fetch;
mod fr_buildings;
pub mod gather;
pub mod geocode;
mod ign_lidar;
mod imagery;
mod json;
mod lidar;
mod lots;
mod models;
mod net;
mod ortho;
mod osm;
mod osmxml;
mod overture;
mod parcels;
mod porches;
pub mod presets;
mod real;
pub mod region;
mod roof_homes;
mod scene;
mod sides;
mod streets;
mod surface;
mod swiss;
pub mod tiles;
mod us_structures;

use scene::{Scene, Source, Vec2};
use std::fmt;
use std::path::{Path, PathBuf};

/// The smallest and largest square a description covers, metres.
pub const MIN_SIZE_M: f64 = 200.0;
pub const MAX_SIZE_M: f64 = 800.0;
/// The square a preset or a place picked without a size covers.
pub const DEFAULT_SIZE_M: f64 = 600.0;

pub const OSM_ATTRIBUTION: &str =
    "Map data \u{a9} OpenStreetMap contributors, available under the Open Database Licence (ODbL) - openstreetmap.org/copyright";

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    BadPlace(String),
    /// The OSM data could not be parsed.
    Parse(String),
    /// Network or cache failure.
    Fetch(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadPlace(m) => write!(f, "bad place: {m}"),
            Error::Parse(m) => write!(f, "cannot parse OSM data: {m}"),
            Error::Fetch(m) => write!(f, "cannot fetch OSM data: {m}"),
        }
    }
}
impl std::error::Error for Error {}

/// Everything a description can be made from. Only the OSM extract is required.
pub struct Sources<'a> {
    /// Overpass JSON.
    pub overpass: &'a str,
    /// Tax parcels (lot lines, assessor storeys).
    pub parcels: Option<&'a [parcels::Parcel]>,
    /// An aerial photo of exactly the square.
    pub aerial: Option<&'a aerial::Aerial>,
    /// A point cloud of the square (or a surface model as one), in square metres.
    pub lidar: Option<&'a lidar::Cloud>,
    /// A sharper (15 cm, leaf-off) photo of the square, on the same grid as `aerial` (MassGIS).
    pub fine: Option<&'a aerial::Aerial>,
    /// Businesses: OSM shops and amenities, chain points.
    pub places: Option<&'a [brands::Place]>,
    /// Building footprints OSM may lack (Overture, FEMA).
    pub buildings: Option<&'a [overture::Footprint]>,
    /// Street lights and hydrants a city records.
    pub street_points: Option<&'a [(scene::PropKind, osm::LatLon)]>,
    /// France's building register (BD TOPO).
    pub fr_buildings: Option<&'a [fr_buildings::FrBuilding]>,
    /// Switzerland's cadastral survey and building register.
    pub ch: Option<&'a swiss::Registers>,
    /// Germany's cadastre (ALKIS).
    pub de: Option<&'a de::Registers>,
}

/// Describe the square of `size` metres centred on (lat, lon), fetching what `cache_dir` does not hold.
pub fn describe(lat: f64, lon: f64, size: f64, cache_dir: &Path) -> Result<area::Area, Error> {
    let g = gather::gather(lat, lon, size, cache_dir)?;
    describe_from(lat, lon, size, &g.sources())
}

/// Describe the square from sources already in hand.
pub fn describe_from(lat: f64, lon: f64, size: f64, src: &Sources) -> Result<area::Area, Error> {
    let o = observe(lat, lon, size, src)?;
    Ok(export::export(&o, lat, lon, size))
}

/// The scene as the sources show it, with what the exporter needs beside it.
pub struct Observed {
    pub scene: Scene,
    /// Tree crowns measured or seen: (position, crown radius, height; 0 = not measured).
    pub crowns: Vec<(Vec2, f32, f32)>,
    /// Each lot's sides with what stands on them.
    pub sides: Vec<Vec<sides::SideRun>>,
    pub photo: bool,
    pub elevation: Option<area::Elevation>,
    pub recorded: Vec<area::FixtureKind>,
    pub fixtures: Vec<area::Fixture>,
}

pub fn observe(lat: f64, lon: f64, size: f64, src: &Sources) -> Result<Observed, Error> {
    if !(MIN_SIZE_M..=MAX_SIZE_M).contains(&size) {
        return Err(Error::BadPlace(format!("size {size} m is outside {MIN_SIZE_M}..{MAX_SIZE_M} m")));
    }
    if !(lat.is_finite() && lon.is_finite() && (-85.0..=85.0).contains(&lat) && (-180.0..=180.0).contains(&lon)) {
        return Err(Error::BadPlace(format!("lat/lon out of range: {lat}, {lon}")));
    }
    let mut osm = osm::parse(src.overpass).map_err(Error::Parse)?;
    // Registers first: Switzerland's classes on OSM's buildings and the survey's buildings OSM lacks, Germany's
    // cadastre functions and buildings, then the footprint datasets (here OSM's own conflated with ML footprints).
    if let Some(r) = src.ch {
        swiss::apply_to_osm(&mut osm, r);
        overture::add_missing_buildings(&mut osm, &swiss::footprints(r));
    }
    if let Some(r) = src.de {
        de::apply_to_osm(&mut osm, r);
        overture::add_missing_buildings(&mut osm, &de::footprints(r));
    }
    if let Some(fps) = src.buildings {
        overture::add_missing_buildings(&mut osm, fps);
    }
    let proj = build::Projection::with_size(lat, lon, size);
    let region = region::region_code(lat, lon);
    // Roofs the elevation survey shows that no map has: buildings from the survey (not where a cadastre outlines
    // every building).
    let grids_raw = src.lidar.filter(|_| src.ch.is_none() && src.de.is_none()).map(lidar::Grids::new);
    if let (Some(g), Some(c)) = (&grids_raw, src.lidar) {
        let veg = src.aerial.filter(|a| c.raster && (a.size - size).abs() < 0.5).map(|a| detect::veg_cells(g, a));
        roof_homes::add_roof_homes(&mut osm, g, &proj, region, veg.as_deref());
    }
    drop(grids_raw);
    let mut m = build::build_scene(&osm, &proj, region, &attribution(src));
    real::drop_duplicate_buildings(&mut m);
    // Tree origins, by position: each stage's new trees are its own.
    let mut tree_origins: Vec<(Vec2, Source)> = trees_of(&m).into_iter().map(|p| (p, Source::Osm)).collect();
    if let Some(p) = src.places {
        brands::apply(&mut m, p, &proj);
    }
    if let Some(p) = src.parcels {
        real::apply_lots(&mut m, p, &proj);
        if let Some(c) = src.lidar {
            let n = m.lots.len();
            real::register_lots(&mut m, n, c);
        }
        if let Some(fr) = src.fr_buildings {
            let n = m.lots.len();
            fr_buildings::apply(&mut m, fr, &proj, n);
        }
        if let Some(ch) = src.ch {
            let n = m.lots.len();
            swiss::mark_lots(&mut m, ch, &proj, n);
        }
        // Townhouse rows mapped as one footprint: one building per home (not where a cadastral survey outlines
        // every unit, as the Swiss AV does).
        if src.ch.is_none() {
            real::split_rows(&mut m);
        }
        real::join_home_halves(&mut m);
    }
    // No parcel register here, or a row's homes share one: lot lines estimated from the street layout.
    lots::synth_lots(&mut m);
    let photo = src.aerial.filter(|a| (a.size - size).abs() < 0.5);
    let (classes, mut crowns) = match photo {
        Some(a) => {
            // The ground model reads the height above ground too, from the cloud registered as apply_lidar will.
            let ndsm = src.lidar.map(|c| models::Ndsm::of(c, &m));
            let (c, t) = real::apply_aerial(&mut m, a, src.fine.filter(|f| (f.size - size).abs() < 0.5), build::tile_roofs_common(lat, lon), ndsm.as_ref());
            (Some(c), t)
        }
        None => (None, Vec::new()),
    };
    note_new(&mut tree_origins, trees_of(&m), Source::Aerial);
    let country = if src.ch.is_some() {
        models::Country::Ch
    } else if src.de.is_some() {
        models::Country::De
    } else if src.fr_buildings.is_some() {
        models::Country::Fr
    } else if borders::in_netherlands(lat, lon) {
        models::Country::Nl
    } else if gather::in_us(lat, lon) {
        models::Country::Us
    } else {
        models::Country::Other
    };
    let grids = src.lidar.map(|c| real::apply_lidar(&mut m, c, &mut crowns, classes.as_ref(), country));
    real::retype_common_outbuildings(&mut m);
    note_new(&mut tree_origins, trees_of(&m), Source::Lidar);
    if let Some(g) = &grids {
        porches::measure_porches(&mut m, g);
    }
    let mapped = streets::from_osm_sidewalks(&mut m);
    // Streets are measured on the leaf-off 15 cm photo where there is one (summer canopy hides them in NAIP).
    let fit = m.photo.clone();
    match (src.fine, fit.fine_shift_m, photo) {
        (Some(f), Some(shift), _) => streets::measure(&mut m, f, shift, &mapped),
        (_, _, Some(a)) => streets::measure(&mut m, a, fit.shift_m, &mapped),
        _ => {}
    }
    let sides = sides::lot_sides(&m, grids.as_ref(), classes.as_ref());
    let elevation = grids.as_ref().map(|g| {
        if g.raster {
            area::Elevation::Raster
        } else if g.density >= 6.0 {
            area::Elevation::DenseCloud
        } else {
            area::Elevation::Cloud
        }
    });
    // Recorded street furniture: a city's points replace any of their kind.
    let mut recorded = Vec::new();
    let mut fixtures = Vec::new();
    if let Some(pts) = src.street_points {
        for (kind, ll) in pts {
            let k = match kind {
                scene::PropKind::Streetlamp => area::FixtureKind::StreetLight,
                scene::PropKind::Hydrant => area::FixtureKind::Hydrant,
                _ => continue,
            };
            let (x, y) = proj.project(*ll);
            let p = Vec2::new(x as f32, y as f32);
            if m.in_bounds(p) {
                fixtures.push(area::Fixture { kind: k, position: p });
                if !recorded.contains(&k) {
                    recorded.push(k);
                }
            }
        }
    }
    Ok(Observed { scene: m, crowns, sides, photo: photo.is_some(), elevation, recorded, fixtures })
}

fn trees_of(m: &Scene) -> Vec<Vec2> {
    m.props.iter().filter(|p| p.kind == scene::PropKind::Tree).map(|p| p.pos).collect()
}

fn note_new(origins: &mut Vec<(Vec2, Source)>, now: Vec<Vec2>, src: Source) {
    let known = |origins: &Vec<(Vec2, Source)>, p: &Vec2| origins.iter().any(|(q, _)| (q.x - p.x).abs() < 0.01 && (q.y - p.y).abs() < 0.01);
    let fresh: Vec<Vec2> = now.into_iter().filter(|p| !known(origins, p)).collect();
    origins.extend(fresh.into_iter().map(|p| (p, src)));
}

fn attribution(src: &Sources) -> String {
    let mut a = OSM_ATTRIBUTION.to_string();
    if src.buildings.is_some() {
        a.push_str("; buildings OSM lacks: Overture Maps Foundation (ODbL; ML footprints from Microsoft and Google)");
    }
    if src.ch.is_some() {
        a.push_str("; buildings, pools and building classes: Amtliche Vermessung (geodienste.ch) and GWR (Federal Statistical Office)");
    }
    if src.de.is_some() {
        a.push_str("; buildings, parcels and land use: ALKIS, Geobasis NRW (dl-de/zero-2-0)");
    }
    if let Some(p) = src.parcels.and_then(|v| v.first()) {
        a.push_str(&format!("; lot lines: {}", p.source));
    }
    if let Some(ph) = src.aerial {
        match imagery::PROVIDERS.iter().find(|p| p.name == ph.items) {
            Some(p) => a.push_str(&format!("; yards from {} {}", p.attribution, ph.date)),
            None => a.push_str(&format!("; yards from NAIP imagery {} (USDA FPAC, public domain)", ph.date)),
        }
    }
    if let Some(f) = src.fine {
        a.push_str(&format!("; yard details from MassGIS 15 cm imagery {} (courtesy of MassGIS)", f.date));
    }
    if let Some(c) = src.lidar {
        match elevation::PROVIDERS.iter().find(|p| p.name == c.work_unit) {
            Some(p) => a.push_str(&format!("; roofs, trees and fences from {}", p.attribution)),
            None if c.work_unit == "IGN_LiDAR_HD" => a.push_str("; roofs, trees and fences from IGN LiDAR HD (Licence Ouverte 2.0)"),
            None if c.work_unit == "swissSURFACE3D" => a.push_str("; roofs, trees and fences from swissSURFACE3D, swisstopo (Open Government Data)"),
            None if c.work_unit == "NRW_3D_Messdaten" => a.push_str("; roofs, trees and fences from 3D-Messdaten, Geobasis NRW (dl-de/zero-2-0)"),
            None => a.push_str("; roofs, trees and fences from USGS 3DEP LiDAR (public domain)"),
        }
    }
    a
}

/// Where downloaded and derived data lives: `URBAN_LIFE_DATA` if set, else the platform's local data folder
/// (`%LOCALAPPDATA%\urban_life` on Windows, `$XDG_DATA_HOME/urban_life` or `~/.local/share/urban_life`).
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

/// Where stored descriptions are kept: `<data_dir>/areas`.
pub fn areas_dir() -> PathBuf {
    data_dir().join("areas")
}

/// The stored description of a square, described and saved on first use: `<data_dir>/areas/<lat>_<lon>_<size>.json`.
pub fn describe_cached(lat: f64, lon: f64, size: f64, cache_dir: &Path) -> Result<area::Area, Error> {
    let path = areas_dir().join(format!("{lat:.5}_{lon:.5}_{size:.0}.json"));
    if let Some(mut a) = std::fs::read_to_string(&path).ok().and_then(|t| area::Area::from_json(&t).ok()) {
        // Stored before street names were kept: name them from the place's OSM extract, and store that.
        let unnamed = a.streets.iter().any(|s| matches!(s.kind, area::StreetKind::Road | area::StreetKind::Service) && s.name.is_some());
        let mut changed = !unnamed && a.streets.iter().any(|s| matches!(s.kind, area::StreetKind::Road)) && add_street_names(&mut a, cache_dir).unwrap_or(0) > 0;
        // Stored before signage was kept: the mapped stop signs, signals and crossings.
        if !a.fixtures.iter().any(|f| f.kind.is_signage()) {
            changed |= add_signage(&mut a, cache_dir).unwrap_or(0) > 0;
        }
        if changed {
            let text = a.to_json();
            let _ = std::fs::write(&path, &text);
            return area::Area::from_json(&text).map_err(|e| Error::Parse(format!("stored description: {e}")));
        }
        return Ok(a);
    }
    let mut a = describe(lat, lon, size, cache_dir)?;
    // The mapped traffic control (a separate small query; a place without network keeps what it has).
    let _ = add_signage(&mut a, cache_dir);
    let _ = std::fs::create_dir_all(areas_dir());
    // Hand back what was stored (JSON rounds to the centimetre), not the description in memory: the first run of a
    // place and every later one must build the same map, or a log from the first never replays (`soak --twice` on
    // toronto-annex and london-hackney: map hash mismatch).
    let text = a.to_json();
    let _ = std::fs::write(&path, &text);
    area::Area::from_json(&text).map_err(|e| Error::Parse(format!("stored description: {e}")))
}

/// (south, west, north, east) in degrees of the square of `size` metres centred on (lat, lon).
pub fn square_bbox(lat: f64, lon: f64, size: f64) -> (f64, f64, f64, f64) {
    build::Projection::with_size(lat, lon, size).bbox()
}

/// Inverse of [`square_bbox`]: (lat, lon, height m, width m) of a box.
pub fn bbox_square((s, w, n, e): (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    let (lat, lon) = ((s + n) / 2.0, (w + e) / 2.0);
    let ky = build::Projection::with_size(lat, lon, 1.0).bbox();
    ((lat), lon, (n - s) / (ky.2 - ky.0), (e - w) / (ky.3 - ky.1))
}

/// Give every road, service road and alley of `a` that has no name the name OSM gives the way it lies along (the
/// place's OpenStreetMap extract, from the cache, else fetched): a named highway within 4 m of the street's middle,
/// running the same way. Returns how many streets got a name. For descriptions stored before names were kept; a fresh
/// description has them already.
pub fn add_street_names(a: &mut area::Area, cache_dir: &std::path::Path) -> Result<usize, String> {
    let (lat, lon, size) = (a.place.lat, a.place.lon, a.place.size_m as f64);
    let text = fetch::fetch_cached_sized(lat, lon, size, cache_dir)?;
    let osm = osm::parse(&text)?;
    let proj = build::Projection::with_size(lat, lon, size);
    let named: Vec<(String, Vec<(f32, f32)>)> = osm
        .ways
        .iter()
        .filter(|w| w.tags.contains_key("highway") && w.geom.len() >= 2)
        .filter_map(|w| {
            let n = w.tags.get("name").filter(|n| !n.trim().is_empty())?;
            Some((n.clone(), w.geom.iter().map(|&g| {
                let (x, y) = proj.project(g);
                (x as f32, y as f32)
            }).collect()))
        })
        .collect();
    let seg_d = |p: (f32, f32), a: (f32, f32), b: (f32, f32)| -> (f32, (f32, f32)) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = (dx * dx + dy * dy).max(1e-6);
        let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0);
        let q = (a.0 + dx * t, a.1 + dy * t);
        (((p.0 - q.0).powi(2) + (p.1 - q.1).powi(2)).sqrt(), (dx / l2.sqrt(), dy / l2.sqrt()))
    };
    let mut n = 0;
    for st in a.streets.iter_mut() {
        if st.name.is_some() || !matches!(st.kind, area::StreetKind::Road | area::StreetKind::Service | area::StreetKind::Alley) || st.line.len() < 2 {
            continue;
        }
        // The middle of the street's longest segment, and its direction.
        let (k, _) = st.line.windows(2).enumerate().map(|(k, w)| (k, (w[1].x - w[0].x).hypot(w[1].y - w[0].y))).fold((0, 0.0), |b, x| if x.1 > b.1 { x } else { b });
        let (a0, b0) = (st.line[k], st.line[k + 1]);
        let mid = ((a0.x + b0.x) * 0.5, (a0.y + b0.y) * 0.5);
        let len = (b0.x - a0.x).hypot(b0.y - a0.y).max(1e-3);
        let dir = ((b0.x - a0.x) / len, (b0.y - a0.y) / len);
        let best = named
            .iter()
            .flat_map(|(name, g)| g.windows(2).map(move |w| (name, w[0], w[1])))
            .map(|(name, p, q)| {
                let (d, u) = seg_d(mid, p, q);
                (d, (u.0 * dir.0 + u.1 * dir.1).abs(), name)
            })
            .filter(|(d, along, _)| *d <= 4.0 && *along >= 0.8)
            .min_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((_, _, name)) = best {
            st.name = Some(name.clone());
            n += 1;
        }
    }
    Ok(n)
}

/// Add the traffic control OpenStreetMap records at points to `a`'s fixtures: stop and give-way signs, traffic
/// signals, marked crossings (the place's signage extract, from the cache, else fetched). Any signage fixtures already
/// there are replaced. Returns how many there are now.
pub fn add_signage(a: &mut area::Area, cache_dir: &std::path::Path) -> Result<usize, String> {
    let (lat, lon, size) = (a.place.lat, a.place.lon, a.place.size_m as f64);
    let text = fetch::fetch_signage_cached(lat, lon, size, cache_dir)?;
    let osm = osm::parse(&text)?;
    let proj = build::Projection::with_size(lat, lon, size);
    a.fixtures.retain(|f| !f.kind.is_signage());
    for n in &osm.nodes {
        let tag = |k: &str| n.tags.get(k).map(String::as_str);
        let kind = match tag("highway") {
            Some("stop") => area::FixtureKind::StopSign,
            Some("give_way") => area::FixtureKind::GiveWay,
            Some("traffic_signals") => area::FixtureKind::TrafficSignals,
            Some("crossing") if matches!(tag("crossing"), Some("marked" | "zebra" | "uncontrolled" | "traffic_signals")) || matches!(tag("crossing_ref"), Some("zebra")) => area::FixtureKind::Crossing,
            _ => continue,
        };
        let (x, y) = proj.project(n.pos);
        let (x, y) = (x as f32, y as f32);
        // The description's frame: metres from the south-west corner.
        if x < 0.0 || y < 0.0 || x > size as f32 || y > size as f32 {
            continue;
        }
        a.fixtures.push(area::Fixture { kind, position: area::Vec2::new(x, y) });
    }
    Ok(a.fixtures.iter().filter(|f| f.kind.is_signage()).count())
}
