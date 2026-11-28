
mod aerial;
mod atp;
mod bavaria;
mod bag3d;
mod borders;
mod brand_colour;
mod brands;
mod build;
mod city_points;
mod curbs;
mod crs;
mod de;
mod detect;
mod detect_fine;
mod elevation;
mod ea_lidar;
mod ea_aerial;
mod ecw;
mod export;
mod fetch;
mod fr_buildings;
mod hmlr;
pub mod gather;
pub mod geocode;
mod ign_lidar;
mod imagery;
mod json;
mod lidar;
mod lots;
mod models;
mod net;
mod nsi;
mod observations;
mod os_openmap;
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
mod roof_audit;
pub use roof_audit::audit as audit_roof_heights;
pub use roof_audit::canopy as audit_canopy;
mod scene;
mod sides;
mod streets;
mod surface;
mod terrain;
mod tree_inventory;
mod swiss;
pub mod tiles;
mod us_structures;
mod zip_stream;

use scene::{Scene, Source, Vec2};
use std::fmt;
use std::path::{Path, PathBuf};

pub const MIN_SIZE_M: f64 = 200.0;
pub const MAX_SIZE_M: f64 = 800.0;
pub const DEFAULT_SIZE_M: f64 = 600.0;

pub const OSM_ATTRIBUTION: &str =
    "Map data \u{a9} OpenStreetMap contributors, available under the Open Database Licence (ODbL) - openstreetmap.org/copyright";

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    BadPlace(String),
    Store(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadPlace(m) => write!(f, "bad place: {m}"),
            Error::Store(m) => write!(f, "cannot store the description: {m}"),
        }
    }
}
impl std::error::Error for Error {}

pub struct Sources<'a> {
    pub overpass: &'a str,
    pub parcels: Option<&'a [parcels::Parcel]>,
    pub aerial: Option<&'a aerial::Aerial>,
    pub lidar: Option<&'a lidar::Cloud>,
    pub fine: Option<&'a aerial::Aerial>,
    pub places: Option<&'a [brands::Place]>,
    pub buildings: Option<&'a [overture::Footprint]>,
    pub street_points: Option<&'a [(scene::PropKind, osm::LatLon)]>,
    pub fr_buildings: Option<&'a [fr_buildings::FrBuilding]>,
    pub ch: Option<&'a swiss::Registers>,
    pub de: Option<&'a de::Registers>,
    pub lod2: Option<&'a [scene::Building]>,
    pub british_buildings: Option<&'a [overture::Footprint]>,
    pub curbs: Option<&'a [curbs::Curb]>,
    pub sidewalks: Option<&'a [curbs::Curb]>,
}

pub fn describe(lat: f64, lon: f64, size: f64, cache_dir: &Path) -> Result<area::Area, Error> {
    let g = gather::gather(lat, lon, size, cache_dir)?;
    let mut a = describe_from(lat, lon, size, &g.sources())?;
    enrich(&mut a, cache_dir, &[("signage", add_signage), ("brands", add_brands), ("brand colours", add_brand_colours), ("tree inventory", tree_inventory::enrich)]);
    Ok(a)
}

type Enrichment = fn(&mut area::Area, &Path) -> Result<usize, String>;

fn enrich(a: &mut area::Area, cache_dir: &Path, steps: &[(&str, Enrichment)]) {
    for (name, step) in steps {
        if let Err(e) = step(a, cache_dir) {
            eprintln!("area_describer: {name}: {e}; keeping available data");
        }
    }
}

/// The store of finished descriptions (`<data_dir>/areas`).
pub fn store() -> area::store::Store {
    area::store::Store::at(areas_dir())
}

/// Describes the square and saves the finished description in the store, the only way one gets there.
pub fn describe_into_store(lat: f64, lon: f64, size: f64, cache_dir: &Path) -> Result<area::Area, Error> {
    let a = describe(lat, lon, size, cache_dir)?;
    store().put(&a).map_err(Error::Store)?;
    Ok(a)
}

pub fn describe_from(lat: f64, lon: f64, size: f64, src: &Sources) -> Result<area::Area, Error> {
    let o = observe(lat, lon, size, src)?;
    Ok(export::export(&o, lat, lon, size))
}

pub struct Observed {
    pub scene: Scene,
    pub crowns: Vec<(Vec2, f32, f32)>,
    pub sides: Vec<Vec<sides::SideRun>>,
    pub photo: bool,
    pub elevation: Option<area::Elevation>,
    pub recorded: Vec<area::FixtureKind>,
    pub fixtures: Vec<area::Fixture>,
    pub terrain: Option<area::Terrain>,
    pub trees_seen: bool,
}

pub fn observe(lat: f64, lon: f64, size: f64, src: &Sources) -> Result<Observed, Error> {
    if !(MIN_SIZE_M..=MAX_SIZE_M).contains(&size) {
        return Err(Error::BadPlace(format!("size {size} m is outside {MIN_SIZE_M}..{MAX_SIZE_M} m")));
    }
    if !(lat.is_finite() && lon.is_finite() && (-85.0..=85.0).contains(&lat) && (-180.0..=180.0).contains(&lon)) {
        return Err(Error::BadPlace(format!("lat/lon out of range: {lat}, {lon}")));
    }
    let mut osm = osm::parse(src.overpass).unwrap_or_else(|e| {
        eprintln!("area_describer: OSM: {e}; continuing with other sources");
        osm::Osm::default()
    });
    if let Some(r) = src.ch {
        swiss::apply_to_osm(&mut osm, r);
        overture::add_missing_buildings(&mut osm, &swiss::footprints(r));
    }
    if let Some(r) = src.de {
        de::apply_to_osm(&mut osm, r);
        overture::add_missing_buildings(&mut osm, &de::footprints(r));
    }
    if let Some(buildings) = src.british_buildings { overture::add_missing_buildings(&mut osm, buildings); }
    if let Some(fps) = src.buildings {
        overture::add_missing_buildings(&mut osm, fps);
    }
    let proj = build::Projection::with_size(lat, lon, size);
    let region = region::region_code(lat, lon);
    let grids_raw = src.lidar.filter(|_| src.ch.is_none() && src.de.is_none() && src.lod2.is_none()).map(lidar::Grids::new);
    if let (Some(g), Some(c)) = (&grids_raw, src.lidar) {
        let veg = src.aerial.filter(|a| c.raster && (a.size - size).abs() < 0.5).map(|a| detect::veg_cells(g, a));
        roof_homes::add_roof_homes(&mut osm, g, &proj, region, veg.as_deref());
    }
    drop(grids_raw);
    let mut m = build::build_scene(&osm, &proj, region, &attribution(src, lat, lon));
    if let Some(lines) = src.curbs {
        if curbs::apply(&mut m, lines, false) > 0 { m.attribution.push_str("; curb-to-curb street widths from NYC OTI 2022 Planimetric Curbs (NYC Open Data)"); }
    }
    if let Some(lines) = src.sidewalks {
        if curbs::apply(&mut m, lines, true) > 0 { m.attribution.push_str("; mapped footway widths from NYC OTI 2022 Sidewalks (NYC Open Data; small planting openings omitted by source)"); }
    }
    if let Some(models) = src.lod2 { bavaria::apply(&mut m, models); }
    real::drop_duplicate_buildings(&mut m);
    let mut tree_origins: Vec<(Vec2, Source)> = trees_of(&m).into_iter().map(|p| (p, Source::Osm)).collect();
    if let Some(p) = src.places {
        brands::apply(&mut m, p, &proj);
    }
    if let Some(p) = src.parcels {
        real::apply_lots(&mut m, p, &proj);
        if let Some(c) = src.lidar.filter(|_| p.iter().any(|p| p.surveyed)) {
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
        if src.ch.is_none() && p.iter().any(|p| p.surveyed) {
            real::split_rows(&mut m);
        }
        if p.iter().any(|p| p.surveyed) { real::join_home_halves(&mut m); }
    }
    lots::synth_lots(&mut m);
    let photo = src.aerial.filter(|a| (a.size - size).abs() < 0.5);
    let (classes, mut crowns) = match photo {
        Some(a) => {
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
    let fit = m.photo.clone();
    match (src.fine, fit.fine_shift_m, photo) {
        (Some(f), Some(shift), _) => streets::measure(&mut m, f, shift, &mapped),
        (_, _, Some(a)) => streets::measure(&mut m, a, fit.shift_m, &mapped),
        _ => {}
    }
    let sides = sides::lot_sides(&m, grids.as_ref(), classes.as_ref());
    let feature_image = match (src.fine, m.photo.fine_shift_m) { (Some(image), Some(shift)) => Some((image, shift)), _ => photo.map(|image| (image, m.photo.shift_m)) };
    if let Some((image, shift)) = feature_image {
        for feature in m.yard_objects.iter_mut().filter(|f| matches!(f.kind, scene::YardKind::Pool | scene::YardKind::Patio | scene::YardKind::Deck)) {
            feature.colour = observations::feature_colour(image, &feature.outline, shift);
        }
    }
    let elevation = grids.as_ref().map(|g| {
        if g.raster {
            area::Elevation::Raster
        } else if g.density >= 6.0 {
            area::Elevation::DenseCloud
        } else {
            area::Elevation::Cloud
        }
    });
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
                fixtures.push(area::Fixture { kind: k, position: p, height_m: None, speed_limit_kph: None, direction_deg: None });
                if !recorded.contains(&k) {
                    recorded.push(k);
                }
            }
        }
    }
    let terrain = src.lidar.and_then(terrain::observed);
    let trees_seen = src.lidar.is_some_and(terrain::trees_seen) || photo.is_some_and(|p| p.has_nir() && aerial::nodata_share(p) < 0.01);
    Ok(Observed { scene: m, crowns, sides, photo: photo.is_some(), elevation, recorded, fixtures, terrain, trees_seen })
}

fn trees_of(m: &Scene) -> Vec<Vec2> {
    m.props.iter().filter(|p| p.kind == scene::PropKind::Tree).map(|p| p.pos).collect()
}

fn note_new(origins: &mut Vec<(Vec2, Source)>, now: Vec<Vec2>, src: Source) {
    let known = |origins: &Vec<(Vec2, Source)>, p: &Vec2| origins.iter().any(|(q, _)| (q.x - p.x).abs() < 0.01 && (q.y - p.y).abs() < 0.01);
    let fresh: Vec<Vec2> = now.into_iter().filter(|p| !known(origins, p)).collect();
    origins.extend(fresh.into_iter().map(|p| (p, src)));
}

fn attribution(src: &Sources, lat: f64, lon: f64) -> String {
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
            None if ph.items.starts_with("EA Vertical Aerial Photography") => a.push_str(&format!("; RGB imagery from Environment Agency Vertical Aerial Photography {} (Open Government Licence v3)", ph.date)),
            None => a.push_str(&format!("; yards from NAIP imagery {} (USDA FPAC, public domain)", ph.date)),
        }
    }
    if let Some(f) = src.fine {
        a.push_str(&format!("; yard details from MassGIS 15 cm imagery {} (courtesy of MassGIS)", f.date));
    }
    if let Some(c) = src.lidar {
        a.push_str(&format!("; elevation observations from {}", c.attribution()));
    }
    if src.lod2.is_some() {
        a.push_str(if bag3d::covers(lat, lon) { "; building and roof geometry from 3DBAG (3D geoinformation TU Delft/3DGI; CC BY4), BAG construction year, AHN elevations in NAP" } else { "; roof heights and outlines from LoD2, Bayerische Vermessungsverwaltung (CC BY4)" });
    }
    if src.british_buildings.is_some() { a.push_str("; generalised building outlines from OS OpenMap Local, Crown copyright and database right, Ordnance Survey (Open Government Licence v3); OSTN15 transformation"); }
    a
}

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

pub fn cache_dir() -> PathBuf {
    data_dir().join("cache")
}

pub fn areas_dir() -> PathBuf {
    data_dir().join("areas")
}

pub fn square_bbox(lat: f64, lon: f64, size: f64) -> (f64, f64, f64, f64) {
    build::Projection::with_size(lat, lon, size).bbox()
}

pub fn bbox_square((s, w, n, e): (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    let (lat, lon) = ((s + n) / 2.0, (w + e) / 2.0);
    let ky = build::Projection::with_size(lat, lon, 1.0).bbox();
    ((lat), lon, (n - s) / (ky.2 - ky.0), (e - w) / (ky.3 - ky.1))
}

pub fn add_signage(a: &mut area::Area, cache_dir: &std::path::Path) -> Result<usize, String> {
    let (lat, lon, size) = (a.place.lat, a.place.lon, a.place.size_m as f64);
    let text = fetch::fetch_signage_cached(lat, lon, size, cache_dir)?;
    let osm = osm::parse(&text)?;
    let proj = build::Projection::with_size(lat, lon, size);
    a.fixtures.retain(|f| !f.kind.is_signage());
    for n in &osm.nodes {
        let tag = |k: &str| n.tags.get(k).map(String::as_str);
        let sign = observations::speed_sign(&n.tags);
        let kind = match tag("highway") {
            Some("stop") => area::FixtureKind::StopSign,
            Some("give_way") => area::FixtureKind::GiveWay,
            Some("traffic_signals") => area::FixtureKind::TrafficSignals,
            Some("crossing") if matches!(tag("crossing"), Some("marked" | "zebra" | "uncontrolled" | "traffic_signals")) || matches!(tag("crossing_ref"), Some("zebra")) => area::FixtureKind::Crossing,
            Some("street_lamp") => area::FixtureKind::StreetLight,
            _ if tag("power") == Some("pole") => area::FixtureKind::UtilityPole,
            _ if tag("emergency") == Some("fire_hydrant") => area::FixtureKind::Hydrant,
            _ if sign.is_some() => sign.unwrap().0,
            _ => continue,
        };
        let (x, y) = proj.project(n.pos);
        let (x, y) = (x as f32, y as f32);
        if x < 0.0 || y < 0.0 || x > size as f32 || y > size as f32 {
            continue;
        }
        let position = area::Vec2::new(x, y);
        if a.fixtures.iter().any(|f| f.kind == kind && (f.position.x - x).hypot(f.position.y - y) < 1.0) { continue; }
        let height_m = tag("height").and_then(build::metres).filter(|h| *h < 100.0).map(|h| h as f32);
        let direction_deg = tag("direction").and_then(|s| s.parse::<f32>().ok()).filter(|d| d.is_finite()).map(|d| d.rem_euclid(360.0));
        a.fixtures.push(area::Fixture { kind, position, height_m, speed_limit_kph: sign.map(|s| s.1), direction_deg });
        if !a.known.fixtures.contains(&kind) { a.known.fixtures.push(kind); }
    }
    Ok(a.fixtures.iter().filter(|f| f.kind.is_signage()).count())
}

pub fn add_brands(a: &mut area::Area, cache_dir: &std::path::Path) -> Result<usize, String> {
    if let Some(c) = export::country(a.place.lat, a.place.lon) {
        a.place.country = Some(c);
    }
    let merged = nsi::merge_big_stores(a);
    Ok(merged + nsi::add_brands(a, cache_dir)? + nsi::merge_big_stores(a))
}

pub fn add_brand_colours(a: &mut area::Area, cache_dir: &std::path::Path) -> Result<usize, String> {
    brand_colour::add_brand_colours(a, cache_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources(overpass: &str) -> Sources<'_> {
        Sources { overpass, parcels: None, aerial: None, lidar: None, fine: None, places: None, buildings: None, street_points: None, fr_buildings: None, ch: None, de: None, lod2: None, british_buildings: None, curbs: None, sidewalks: None }
    }

    #[test]
    fn no_sources_still_produces_a_storable_area() {
        let a = describe_from(51.0, 0.0, 200.0, &sources("")).unwrap();
        assert!(a.streets.is_empty() && a.properties.is_empty() && a.buildings.is_empty());
        assert!(!a.known.lot_lines && !a.known.yards && a.known.elevation.is_none());
        let dir = std::env::temp_dir().join(format!("urban_life_partial_area_{}", std::process::id()));
        let store = area::store::Store::at(&dir);
        let path = store.put(&a).unwrap();
        assert_eq!(store.load(area::store::Key::of(&a)).unwrap().to_json(), a.to_json());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn malformed_osm_keeps_independent_source_data() {
        let points = [(scene::PropKind::Streetlamp, (51.0, 0.0))];
        let mut src = sources("{broken");
        src.street_points = Some(&points);
        let a = describe_from(51.0, 0.0, 200.0, &src).unwrap();
        assert_eq!(a.fixtures.len(), 1);
        assert_eq!(a.fixtures[0].kind, area::FixtureKind::StreetLight);
        assert_eq!(a.known.fixtures, vec![area::FixtureKind::StreetLight]);
    }

    #[test]
    fn mapped_levels_total_height_and_eaves_are_independent_observations() {
        for (tags, eave, ridge, shape) in [
            (r#""building:levels":"2.5""#, None, None, None),
            (r#""height":"9","roof:shape":"gambrel""#, None, Some(9.0), Some(area::RoofShape::Gambrel)),
            (r#""height":"9","roof:shape":"gambrel","roof:height":"3""#, Some(6.0), Some(9.0), Some(area::RoofShape::Gambrel)),
            (r#""height":"9","roof:shape":"flat""#, Some(9.0), Some(9.0), Some(area::RoofShape::Flat)),
        ] {
            let text = format!(r#"{{"elements":[{{"type":"way","id":1,"tags":{{"building":"house",{tags}}},"geometry":[{{"lat":51.0,"lon":0.0}},{{"lat":51.0001,"lon":0.0}},{{"lat":51.0001,"lon":0.0002}},{{"lat":51.0,"lon":0.0002}},{{"lat":51.0,"lon":0.0}}]}}]}}"#);
            let a = describe_from(51.0, 0.0, 200.0, &sources(&text)).unwrap();
            let b = a.buildings.iter().chain(a.properties.iter().flat_map(|p| &p.buildings)).next().unwrap();
            assert_eq!((b.eaves_m, b.ridge_m, b.roof.shape), (eave, ridge, shape));
            if tags.contains("building:levels") { assert_eq!(b.storeys, Some(2.5)); }
        }
    }

    #[test]
    fn unmapped_width_is_unknown_and_numeric_width_survives_roundtrip() {
        for (tag, expected) in [("", None), (",\"width\":\"8.25\"", Some(8.25))] {
            let text = format!(r#"{{"elements":[{{"type":"way","id":1,"tags":{{"highway":"residential"{tag}}},"geometry":[{{"lat":51.0,"lon":-0.0002}},{{"lat":51.0,"lon":0.0002}}]}}]}}"#);
            let a = describe_from(51.0, 0.0, 200.0, &sources(&text)).unwrap();
            assert_eq!(a.streets[0].width_m, expected);
            assert_eq!(area::Area::from_json(&a.to_json()).unwrap().streets[0].width_m, expected);
        }
    }

    #[test]
    fn enrichment_failures_keep_partial_work_and_run_later_steps() {
        let mut a = describe_from(51.0, 0.0, 200.0, &sources(r#"{"elements":[]}"#)).unwrap();
        enrich(&mut a, Path::new("."), &[
            ("failed", |a, _| {
                a.fixtures.push(area::Fixture { kind: area::FixtureKind::StopSign, position: area::Vec2::new(10.0, 20.0), height_m: None, speed_limit_kph: None, direction_deg: None });
                Err("source unavailable".into())
            }),
            ("later", |a, _| {
                a.fixtures.push(area::Fixture { kind: area::FixtureKind::Crossing, position: area::Vec2::new(30.0, 40.0), height_m: None, speed_limit_kph: None, direction_deg: None });
                Ok(1)
            }),
        ]);
        assert_eq!(a.fixtures.iter().map(|f| f.kind).collect::<Vec<_>>(), vec![area::FixtureKind::StopSign, area::FixtureKind::Crossing]);
        assert!(area::Area::from_json(&a.to_json()).is_ok());
    }
}
