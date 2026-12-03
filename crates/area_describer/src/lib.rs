
mod aerial;
mod align;
mod atp;
pub mod authority;
mod bavaria;
mod bag3d;
mod borders;
mod brand_colour;
mod brands;
mod build;
mod catalogue;
mod curbs;
mod cover;
mod cross;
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
mod found;
mod fr_buildings;
mod ground;
mod hmlr;
pub mod gather;
pub mod geocode;
mod ign_lidar;
mod imagery;
mod layers;
mod lidar;
mod lot_net;
mod models;
pub mod net;
mod nsi;
mod observations;
mod os_openmap;
mod ortho;
mod osm;
mod osmxml;
mod overture;
mod parcels;
mod partition;
mod planes;
mod porches;
pub mod presets;
mod priors;
mod raster;
mod real;
pub mod reconcile;
pub mod region;
mod regional;
mod roles;
mod roof_homes;
mod roof_audit;
mod roof_faces;
pub use roof_audit::audit as audit_roof_heights;
pub use roof_audit::canopy as audit_canopy;
mod scene;
mod sides;
mod streetlevel;
mod streets;
mod streams;
mod terrain;
mod unet;
mod util;
mod swiss;
pub mod tiles;
mod us_structures;
mod zip;
mod yard;

pub use area::{areas_dir, data_dir, DEFAULT_SIZE_M, MAX_SIZE_M, MIN_SIZE_M};
use gather::Report;
use scene::{Scene, Vec2};
use std::fmt;

const FINE_MPP: f64 = 0.25;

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
    pub layers: &'a [found::Found],
    pub cover: Option<&'a cover::Cover>,
    pub canopy: Option<&'a regional::Canopy>,
    pub fr_buildings: Option<&'a [fr_buildings::FrBuilding]>,
    pub ch: Option<&'a swiss::Registers>,
    pub de: Option<&'a de::Registers>,
    pub lod2: Option<&'a [scene::Building]>,
    pub british_buildings: Option<&'a [overture::Footprint]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    FetchData,
    StreetsAndLots,
    Buildings,
    YardsAndGround,
    Businesses,
}

impl Stage {
    pub const ALL: [Stage; 5] = [
        Stage::FetchData,
        Stage::StreetsAndLots,
        Stage::Buildings,
        Stage::YardsAndGround,
        Stage::Businesses,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event<'a> {
    Stage(Stage),
    Source(&'a str, gather::Status),
}

pub type EventSink<'a> = dyn FnMut(Event<'_>) + 'a;

pub fn describe_with(http: &net::HttpClient, lat: f64, lon: f64, size: f64, on_event: &mut EventSink<'_>) -> Result<area::Area, Error> {
    on_event(Event::Stage(Stage::FetchData));
    let g = gather::gather_with(http, lat, lon, size, &mut |name, status| on_event(Event::Source(name, status)));
    let mut a = describe_from_with(lat, lon, size, &g.sources(), &mut |s| on_event(Event::Stage(s)))?;
    on_event(Event::Stage(Stage::Businesses));
    enrich(http, &mut a, &ENRICHMENTS, &mut |name, status| on_event(Event::Source(name, status)));
    Ok(a)
}

pub fn describe(lat: f64, lon: f64, size: f64, report: &mut Report) -> Result<area::Area, Error> {
    let http = net::HttpClient::new(net::NetPolicy::default());
    describe_with(&http, lat, lon, size, &mut |ev| if let Event::Source(name, status) = ev { report(name, status); })
}

type Enrichment = fn(&net::HttpClient, &mut area::Area) -> Result<usize, String>;

const ENRICHMENTS: [(&str, Enrichment); 2] = [("Name Suggestion Index", add_brands_with), ("Wikidata brand colours", add_brand_colours_with)];

fn enrich(http: &net::HttpClient, a: &mut area::Area, steps: &[(&str, Enrichment)], report: &mut Report) {
    for (name, run) in steps {
        if let Err(e) = gather::step(report, name, || run(http, a)) {
            eprintln!("area_describer: {name}: {e}; keeping available data");
        }
    }
}

pub fn store() -> area::store::Store {
    area::store::Store::default_areas()
}

pub fn describe_into_store_with(http: &net::HttpClient, store: &area::store::Store, lat: f64, lon: f64, size: f64, on_event: &mut EventSink<'_>) -> Result<area::Area, Error> {
    let a = describe_with(http, lat, lon, size, on_event)?;
    store.put(&a).map_err(Error::Store)?;
    Ok(a)
}

pub fn describe_into_store(lat: f64, lon: f64, size: f64, report: &mut Report) -> Result<area::Area, Error> {
    let http = net::HttpClient::new(net::NetPolicy::default());
    describe_into_store_with(&http, &store(), lat, lon, size, &mut |ev| if let Event::Source(name, status) = ev { report(name, status); })
}

pub fn describe_from_with(lat: f64, lon: f64, size: f64, src: &Sources, on_stage: &mut dyn FnMut(Stage)) -> Result<area::Area, Error> {
    let o = observe_with(lat, lon, size, src, on_stage)?;
    Ok(export::export(&o, lat, lon, size, src.layers))
}

pub fn describe_from(lat: f64, lon: f64, size: f64, src: &Sources) -> Result<area::Area, Error> {
    describe_from_with(lat, lon, size, src, &mut |_| ())
}

pub struct Observed {
    pub scene: Scene,
    pub crowns: Vec<(Vec2, f32, f32)>,
    pub sides: Vec<Vec<sides::SideRun>>,
    pub photo: bool,
    pub elevation: Option<area::Elevation>,
    pub leaves: Vec<(Vec2, area::LeafType)>,
    pub osm: found::Found,
    pub yard: Option<found::Found>,
    pub objects_seen: bool,
    pub terrain: Option<area::Terrain>,
    pub trees_seen: bool,
    pub roof_rgb: Vec<[f32; 3]>,
}

pub fn observe(lat: f64, lon: f64, size: f64, src: &Sources) -> Result<Observed, Error> {
    observe_with(lat, lon, size, src, &mut |_| ())
}

pub fn observe_with(lat: f64, lon: f64, size: f64, src: &Sources, on_stage: &mut dyn FnMut(Stage)) -> Result<Observed, Error> {
    if !(MIN_SIZE_M..=MAX_SIZE_M).contains(&size) {
        return Err(Error::BadPlace(format!("size {size} m is outside {MIN_SIZE_M}..{MAX_SIZE_M} m")));
    }
    if !(lat.is_finite() && lon.is_finite() && (-85.0..=85.0).contains(&lat) && (-180.0..=180.0).contains(&lon)) {
        return Err(Error::BadPlace(format!("lat/lon out of range: {lat}, {lon}")));
    }
    on_stage(Stage::StreetsAndLots);
    let mut osm = osm::parse(src.overpass).unwrap_or_else(|e| {
        eprintln!("area_describer: OSM: {e}; continuing with other sources");
        osm::Osm::default()
    });
    let proj = build::Projection::with_size(lat, lon, size);
    let moved = align::to_register(&mut osm, src.british_buildings.unwrap_or(&[]), &proj);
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
        let mut fps = fps.to_vec();
        for p in fps.iter_mut().filter(|f| f.source.contains("OpenStreetMap")).flat_map(|f| &mut f.ring) {
            *p = (p.0 + moved.0, p.1 + moved.1);
        }
        overture::add_missing_buildings(&mut osm, &fps);
    }
    let region = region::region_code(lat, lon);
    let grids_raw = src.lidar.map(lidar::Grids::new);
    if src.ch.is_none() && src.de.is_none() && src.lod2.is_none() && src.british_buildings.is_none() && src.fr_buildings.is_none() {
        if let (Some(g), Some(c)) = (&grids_raw, src.lidar) {
            let veg = src.aerial.filter(|a| c.raster && (a.size - size).abs() < 0.5).map(|a| detect::veg_cells(g, a));
            roof_homes::add_roof_homes(&mut osm, g, &proj, region, veg.as_deref());
        }
    }
    let details = found::osm(&osm, &proj);
    let mut m = build::build_scene(&osm, &proj, region, &attribution(src, lat, lon));
    curbs::apply(&mut m, src.layers);
    reconcile::widths(&mut m, src.layers);
    if let Some(models) = src.lod2 { bavaria::apply(&mut m, models); }
    if let Some(c) = src.cover.filter(|c| !c.complete) {
        curbs::from_cover(&mut m, &|p| c.at(p.x as f64, p.y as f64) == cover::Kind::Paved);
    }
    real::drop_duplicate_buildings(&mut m);
    match src.places {
        Some(p) => brands::apply(&mut m, p, &proj),
        None => {
            let p = brands::pois(&osm);
            if !p.is_empty() {
                brands::apply(&mut m, &p, &proj);
            }
        }
    }
    if let Some(p) = src.parcels {
        real::apply_lots(&mut m, p, &proj);
        if let Some(g) = grids_raw.as_ref().filter(|_| p.iter().any(|p| p.surveyed)) {
            let n = m.lots.len();
            real::register_lots(&mut m, n, g);
        }
        if let Some(fr) = src.fr_buildings {
            let n = m.lots.len();
            fr_buildings::apply(&mut m, fr, &proj, n);
        }
        if let Some(ch) = src.ch {
            let n = m.lots.len();
            swiss::mark_lots(&mut m, ch, &proj, n);
        }
    }
    roles::apply(&mut m);
    build::mark_terraces(&mut m);
    let photo = src.aerial.filter(|a| (a.size - size).abs() < 0.5);
    let aligned_lidar = src.lidar.zip(grids_raw).map(|(c, g0)| {
        let houses: Vec<&[Vec2]> = m.buildings.iter().filter(|b| !matches!(b.kind, scene::BuildingKind::Shed)).map(|b| b.footprint.as_slice()).collect();
        let shift = lidar::registration(&g0, &houses, 3.0);
        eprintln!("area_describer: elevation registration {:.2},{:.2} m", shift.x, shift.y);
        let mut cloud = c.clone();
        if shift.x == 0.0 && shift.y == 0.0 {
            (cloud, g0)
        } else {
            cloud.translate(Vec2::new(-shift.x, -shift.y));
            let g = lidar::Grids::new(&cloud);
            (cloud, g)
        }
    });
    let ndsm = aligned_lidar.as_ref().map(|(_, g)| models::Ndsm::from_grids(g));
    let sharp = src.fine.filter(|f| (f.size - size).abs() < 0.5);
    let registered = sharp.or(photo).map(|a| detect::register(a, &m).0);
    let yard = registered.as_ref().and_then(|a| yard::classify(&m, a, ndsm.as_ref()));
    if let Some(y) = &yard {
        m.yard_objects.retain(|o| o.kind != scene::YardKind::Driveway);
        eprintln!("area_describer: yard model redrew {} of {} buildings", y.redraw(&mut m.buildings), m.buildings.len());
    }
    if src.parcels.is_some_and(|p| p.iter().any(|p| p.surveyed)) {
        real::split_rows(&mut m);
        real::join_home_halves(&mut m);
    }
    let (n, planes) = planes::input(&m, registered.as_ref(), ndsm.as_ref());
    lot_net::fill_lots(&mut m, n, &planes);
    let ground = registered.as_ref().and_then(|_| ground::classify(n, &planes));
    curbs::sections(&mut m, src.layers);
    let sections = match (&ground, &registered) {
        (Some(g), Some(a)) if a.m_per_px() <= FINE_MPP => cross::measure(&m, g),
        (_, Some(a)) => {
            streets::measure(&mut m, a, (0.0, 0.0));
            Vec::new()
        }
        _ => Vec::new(),
    };
    streets::from_osm_sidewalks(&mut m);
    priors::fill_streets(&mut m, &sections, lat, lon, gather::in_us(lat, lon));
    on_stage(Stage::Buildings);
    let (classes, mut crowns) = match photo.or(sharp) {
        Some(a) => {
            let fine = sharp.or_else(|| photo.filter(|p| p.m_per_px() <= 0.35));
            let (c, t) = real::apply_aerial(&mut m, a, fine, build::tile_roofs_common(lat, lon), ground.as_ref(), src.cover, yard.as_ref().filter(|y| y.is_sharp()));
            (Some(c), t)
        }
        None => (None, Vec::new()),
    };
    let country = match export::country(lat, lon).as_deref() {
        Some("CH") => models::Country::Ch,
        Some("DE") => models::Country::De,
        Some("FR") => models::Country::Fr,
        Some("NL") => models::Country::Nl,
        Some("US") => models::Country::Us,
        _ if src.ch.is_some() => models::Country::Ch,
        _ if src.de.is_some() => models::Country::De,
        _ if src.fr_buildings.is_some() => models::Country::Fr,
        _ if borders::in_netherlands(lat, lon) => models::Country::Nl,
        _ if gather::in_us(lat, lon) => models::Country::Us,
        _ => models::Country::Other,
    };
    let grids = aligned_lidar.as_ref().map(|(c, g)| {
        real::apply_lidar(&mut m, c, g, &mut crowns, classes.as_ref(), country);
        g
    });
    real::retype_common_outbuildings(&mut m);
    if let Some(g) = grids {
        porches::measure_porches(&mut m, g);
    }
    let roof_rgb = priors::sample_roof_rgb(registered.as_ref(), &m.buildings);
    on_stage(Stage::YardsAndGround);
    let yard = yard.or_else(|| yard::classify_coarse(&m, registered.as_ref(), ndsm.as_ref()));
    if let Some(c) = src.canopy {
        let mapped: Vec<Vec2> = m.observed_trees.iter().map(|t| t.position).collect();
        let doubted: Vec<Vec2> = trees_of(&m).into_iter().filter(|p| !mapped.iter().any(|q| (q.x - p.x).hypot(q.y - p.y) < 0.1) && !c.holds_tree(*p)).collect();
        if doubted.len() * 100 <= trees_of(&m).len() * 15 {
            m.props.retain(|p| p.kind != scene::PropKind::Tree || !doubted.contains(&p.pos));
        }
    }
    let sides = sides::lot_sides(&m, grids, classes.as_ref());
    let elevation = grids.map(|g| {
        if g.raster {
            area::Elevation::Raster
        } else if g.density >= 6.0 {
            area::Elevation::DenseCloud
        } else {
            area::Elevation::Cloud
        }
    });
    let leaves = src.cover.filter(|c| c.complete);
    let shift = m.photo.shift_m;
    let leaf = |p: Vec2| leaves.and_then(|c| c.leaf(Vec2::new(p.x - shift.0 as f32, p.y - shift.1 as f32)));
    let leaves: Vec<(Vec2, area::LeafType)> = trees_of(&m).into_iter().filter_map(|p| Some((p, leaf(p)?))).collect();
    let terrain = src.lidar.and_then(terrain::observed);
    streams::lay(&mut m, terrain.as_ref());
    let trees_seen = src.lidar.is_some_and(terrain::trees_seen) || photo.or(sharp).is_some_and(|p| p.has_nir() && aerial::nodata_share(p) < 0.01);
    let objects_seen = yard.as_ref().is_some_and(yard::Yard::is_sharp);
    let mut yard = yard.map(|y| y.found(&m));
    priors::enrich_aerial_surfaces(registered.as_ref(), &mut m.yard_objects, yard.as_mut(), lat, lon, gather::in_us(lat, lon));
    Ok(Observed { scene: m, crowns, sides, photo: photo.or(sharp).is_some(), elevation, leaves, osm: details, yard, objects_seen, terrain, trees_seen, roof_rgb })
}

fn trees_of(m: &Scene) -> Vec<Vec2> {
    m.props.iter().filter(|p| p.kind == scene::PropKind::Tree).map(|p| p.pos).collect()
}

fn attribution(src: &Sources, lat: f64, lon: f64) -> String {
    let mut a = OSM_ATTRIBUTION.to_string();
    if src.buildings.is_some() {
        a.push_str("; buildings OSM lacks: Overture Maps Foundation (ODbL; ML footprints from Microsoft and Google)");
    }
    if src.ch.is_some() {
        a.push_str("; buildings, pools and building classes: Amtliche Vermessung (geodienste.ch) and GWR (Federal Statistical Office)");
    }
    if let Some(r) = src.de {
        a.push_str(&format!("; buildings, parcels and land use: {}", r.title));
    }
    if let Some(p) = src.parcels.and_then(|v| v.first()) {
        a.push_str(&format!("; lot lines: {}", p.source));
    }
    if let Some(ph) = src.aerial {
        match imagery::providers().iter().find(|p| p.name == ph.items) {
            Some(p) => a.push_str(&format!("; yards from {} {}", p.attribution, ph.date)),
            None if ph.items.starts_with("EA Vertical Aerial Photography") => a.push_str(&format!("; RGB imagery from Environment Agency Vertical Aerial Photography {} (Open Government Licence v3)", ph.date)),
            None => a.push_str(&format!("; yards from NAIP imagery {} (USDA FPAC, public domain)", ph.date)),
        }
    }
    if let Some(c) = src.cover {
        a.push_str(&format!("; {}", c.title));
    }
    if let Some(f) = src.fine {
        a.push_str(&format!("; yard details from {} ({})", f.items, f.date));
    }
    if let Some(c) = src.lidar {
        a.push_str(&format!("; elevation observations from {}", c.attribution()));
    }
    if src.canopy.is_some() {
        a.push_str("; canopy from the Vegetation Object Model 2022, Environment Agency (Open Government Licence v3)");
    }
    if src.lod2.is_some() {
        a.push_str(if bag3d::covers(lat, lon) {
            "; building and roof geometry from 3DBAG (3D geoinformation TU Delft/3DGI; CC BY4), BAG construction year, AHN elevations in NAP"
        } else if regional::in_saxony(lat, lon) {
            "; roof heights and outlines from LoD2, Landesamt fuer Geobasisinformation Sachsen (dl-de/by-2-0)"
        } else {
            "; roof heights and outlines from LoD2, Bayerische Vermessungsverwaltung (CC BY4)"
        });
    }
    if src.british_buildings.is_some() { a.push_str("; generalised building outlines from OS OpenMap Local, Crown copyright and database right, Ordnance Survey (Open Government Licence v3); OSTN15 transformation"); }
    a
}

pub fn heights_with(http: &net::HttpClient, lat: f64, lon: f64, size: f64, cell: f64) -> Result<Vec<f32>, String> {
    let proj = build::Projection::with_size(lat, lon, size);
    let nd = models::Ndsm::of(&lidar::fetch(http, proj.bbox(), &proj)?, &Scene::default());
    let n = (size / cell).round() as usize;
    Ok((0..n * n).map(|i| {
        let (x, y) = (((i % n) as f64 * cell + cell * 0.5) as f32, (size - (i / n) as f64 * cell - cell * 0.5) as f32);
        if nd.seen(x, y) { nd.at(x, y) } else { f32::NAN }
    }).collect())
}

pub fn heights(lat: f64, lon: f64, size: f64, cell: f64) -> Result<Vec<f32>, String> {
    heights_with(&net::HttpClient::new(net::NetPolicy::default()), lat, lon, size, cell)
}

pub fn square_bbox(lat: f64, lon: f64, size: f64) -> (f64, f64, f64, f64) {
    build::Projection::with_size(lat, lon, size).bbox()
}

pub fn bbox_square((s, w, n, e): (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    let (lat, lon) = ((s + n) / 2.0, (w + e) / 2.0);
    let ky = build::Projection::with_size(lat, lon, 1.0).bbox();
    ((lat), lon, (n - s) / (ky.2 - ky.0), (e - w) / (ky.3 - ky.1))
}

pub fn add_brands_with(http: &net::HttpClient, a: &mut area::Area) -> Result<usize, String> {
    if let Some(c) = export::country(a.place.lat, a.place.lon) {
        a.place.country = Some(c);
    }
    let merged = nsi::merge_big_stores(a);
    Ok(merged + nsi::add_brands(http, a)? + nsi::merge_big_stores(a))
}

pub fn add_brands(a: &mut area::Area) -> Result<usize, String> {
    add_brands_with(&net::HttpClient::new(net::NetPolicy::default()), a)
}

pub fn add_brand_colours_with(http: &net::HttpClient, a: &mut area::Area) -> Result<usize, String> {
    brand_colour::add_brand_colours(http, a)
}

pub fn add_brand_colours(a: &mut area::Area) -> Result<usize, String> {
    add_brand_colours_with(&net::HttpClient::new(net::NetPolicy::default()), a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources(overpass: &str) -> Sources<'_> {
        Sources { overpass, parcels: None, aerial: None, lidar: None, fine: None, places: None, buildings: None, layers: &[], cover: None, canopy: None, fr_buildings: None, ch: None, de: None, lod2: None, british_buildings: None }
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
        let layers = [found::Found { fixtures: vec![area::Fixture::at(area::FixtureKind::StreetLight, area::Vec2::new(100.0, 100.0))], complete: vec![area::FixtureKind::StreetLight], ..Default::default() }];
        let mut src = sources("{broken");
        src.layers = &layers;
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
            if let Some(r) = ridge { assert_eq!(b.ridge_m, Some(r)); } else { assert!(b.ridge_m.is_some_and(|r| b.eaves_m.is_none_or(|e| r >= e))); }
            if let Some(e) = eave { assert_eq!(b.eaves_m, Some(e)); } else { assert!(b.eaves_m.is_some_and(|v| ridge.is_none_or(|r| v < r))); }
            if let Some(s) = shape { assert_eq!(b.roof.shape, Some(s)); } else { assert!(b.roof.shape.is_some()); }
            if tags.contains("building:levels") { assert_eq!(b.storeys, Some(2.5)); }
        }
    }

    #[test]
    fn unmapped_width_is_modelled_and_numeric_width_survives_roundtrip() {
        for (tag, expected, modelled) in [("", None, true), (",\"width\":\"8.25\"", Some(8.25), false)] {
            let text = format!(r#"{{"elements":[{{"type":"way","id":1,"tags":{{"highway":"residential"{tag}}},"geometry":[{{"lat":51.0,"lon":-0.0002}},{{"lat":51.0,"lon":0.0002}}]}}]}}"#);
            let a = describe_from(51.0, 0.0, 200.0, &sources(&text)).unwrap();
            assert_eq!(a.streets[0].width_modelled, modelled);
            if let Some(w) = expected {
                assert_eq!(a.streets[0].width_m, Some(w));
            } else {
                assert!(a.streets[0].width_m.is_some_and(|w| (2.5..=20.0).contains(&w)));
            }
            assert_eq!(area::Area::from_json(&a.to_json()).unwrap().streets[0].width_m, a.streets[0].width_m);
        }
    }

    #[test]
    fn enrichment_failures_keep_partial_work_and_run_later_steps() {
        let http = net::HttpClient::new(net::NetPolicy::default());
        let mut a = describe_from(51.0, 0.0, 200.0, &sources(r#"{"elements":[]}"#)).unwrap();
        let mut seen = Vec::new();
        enrich(&http, &mut a, &[
            ("failed", |_, a| {
                a.fixtures.push(area::Fixture::at(area::FixtureKind::StopSign, area::Vec2::new(10.0, 20.0)));
                Err("source unavailable".into())
            }),
            ("later", |_, a| {
                a.fixtures.push(area::Fixture::at(area::FixtureKind::Crossing, area::Vec2::new(30.0, 40.0)));
                Ok(1)
            }),
            ("fetching", |http, _| http.hold("http://example.invalid").map(|_| 0)),
        ], &mut |name, status| seen.push(format!("{name} {status:?}")));
        assert_eq!(seen, ["failed Loading", "failed Unavailable", "later Loading", "later Loaded", "fetching Loading", "fetching Loaded"]);
        assert_eq!(a.fixtures.iter().map(|f| f.kind).collect::<Vec<_>>(), vec![area::FixtureKind::StopSign, area::FixtureKind::Crossing]);
        assert!(area::Area::from_json(&a.to_json()).is_ok());
    }

    #[test]
    fn stage_listener_reports_consolidation_order() {
        let mut seen = Vec::new();
        let _ = describe_from_with(51.0, 0.0, 200.0, &sources(r#"{"elements":[]}"#), &mut |s| seen.push(s)).unwrap();
        assert_eq!(seen, vec![Stage::StreetsAndLots, Stage::Buildings, Stage::YardsAndGround]);
    }

    #[test]
    fn business_osm_tags_and_palette_roundtrip() {
        let text = r#"{"elements":[
            {"type":"way","id":1,"tags":{"building":"commercial"},"geometry":[{"lat":51.0,"lon":0.0},{"lat":51.0001,"lon":0.0},{"lat":51.0001,"lon":0.0002},{"lat":51.0,"lon":0.0002},{"lat":51.0,"lon":0.0}]},
            {"type":"node","id":2,"lat":51.00005,"lon":0.0001,"tags":{"amenity":"fast_food","name":"Mario's","cuisine":"pizza;pasta","drive_through":"yes","outdoor_seating":"yes","takeaway":"only"}}
        ]}"#;
        let mut a = describe_from(51.0, 0.0, 200.0, &sources(text)).unwrap();
        assert_eq!(a.businesses.len(), 1);
        let b = &mut a.businesses[0];
        assert_eq!(b.cuisine.as_deref(), Some("pizza"));
        assert!(b.drive_through && b.outdoor_seating && b.takeaway);
        assert!(b.entrance.is_some());
        let mut px = vec![[220, 30, 30, 255]; 40];
        px.extend(vec![[250, 210, 20, 255]; 25]);
        let (p, s) = brand_colour::palette(&px).unwrap();
        b.brand_colour = Some(p);
        b.secondary_colour = s;
        assert!(b.secondary_colour.is_some());
        let rt = area::Area::from_json(&a.to_json()).unwrap();
        assert_eq!(rt.businesses[0], a.businesses[0]);
    }
}
