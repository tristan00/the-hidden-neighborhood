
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
mod civic;
mod climate;
mod cog;
mod curbs;
mod cover;
mod cross;
mod crs;
mod de;
mod dem;
mod demographics;
mod detect;
mod detect_fine;
mod ecology;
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
mod traffic;
mod transit;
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
    pub demographics: Option<&'a area::Demographics>,
    pub climate: Option<&'a area::Climate>,
    pub ecology: Option<&'a area::Ecology>,
    pub transit: &'a [area::TransitLine],
    pub civic: Option<&'a area::Civic>,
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

fn validate_place(lat: f64, lon: f64, size: f64) -> Result<(), Error> {
    if !(MIN_SIZE_M..=MAX_SIZE_M).contains(&size) {
        return Err(Error::BadPlace(format!("size {size} m is outside {MIN_SIZE_M}..{MAX_SIZE_M} m")));
    }
    if !(lat.is_finite() && lon.is_finite() && (-85.0..=85.0).contains(&lat) && (-180.0..=180.0).contains(&lon)) {
        return Err(Error::BadPlace(format!("lat/lon out of range: {lat}, {lon}")));
    }
    Ok(())
}

pub fn describe_with(http: &net::HttpClient, lat: f64, lon: f64, size: f64, on_event: &mut EventSink<'_>) -> Result<area::Area, Error> {
    validate_place(lat, lon, size)?;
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
    pub demographics: Option<area::Demographics>,
    pub climate: Option<area::Climate>,
    pub ecology: Option<area::Ecology>,
    pub transit: Vec<area::TransitLine>,
    pub civic: Option<area::Civic>,
}

pub fn observe(lat: f64, lon: f64, size: f64, src: &Sources) -> Result<Observed, Error> {
    observe_with(lat, lon, size, src, &mut |_| ())
}

pub fn observe_with(lat: f64, lon: f64, size: f64, src: &Sources, on_stage: &mut dyn FnMut(Stage)) -> Result<Observed, Error> {
    validate_place(lat, lon, size)?;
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
        for f in fps.iter_mut().filter(|f| f.source.contains("OpenStreetMap")) {
            for p in f.ring.iter_mut().chain(f.holes.iter_mut().flatten()) {
                *p = (p.0 + moved.0, p.1 + moved.1);
            }
        }
        overture::add_missing_buildings(&mut osm, &fps);
    }
    let region = region::region_code(lat, lon);
    let details = found::osm(&osm, &proj);
    let mut m = build::build_scene(&osm, &proj, region, &attribution(src, lat, lon));
    curbs::apply(&mut m, src.layers);
    reconcile::widths(&mut m, src.layers);
    if let Some(models) = src.lod2 { bavaria::apply(&mut m, models); }
    if let Some(c) = src.cover.filter(|c| !c.complete && !c.coarse) {
        curbs::from_cover(&mut m, &|p| c.at(p.x as f64, p.y as f64) == cover::Kind::Paved);
    }
    real::drop_duplicate_buildings(&mut m);
    let photo = src.aerial.filter(|a| (a.size - size).abs() < 0.5);
    let aligned_lidar = src.lidar.filter(|c| c.has_surface()).map(|c| {
        let g0 = lidar::Grids::new(c);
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
    if src.ch.is_none() && src.de.is_none() && src.lod2.is_none() && src.british_buildings.is_none() && src.fr_buildings.is_none() {
        if let Some((c, g)) = &aligned_lidar {
            let rail_land: Vec<Vec<Vec2>> = osm
                .ways
                .iter()
                .filter(|w| w.tags.get("landuse").is_some_and(|v| v == "railway") && w.geom.len() >= 4)
                .map(|w| w.geom.iter().map(|&p| build::v2(proj.project(p))).collect())
                .collect();
            let veg = photo.filter(|_| c.raster).map(|a| detect::veg_cells(g, a));
            roof_homes::add_roof_homes(&mut m, g, &rail_land, region, veg.as_deref());
        }
    }
    let shifted_places: Vec<brands::Place>;
    let places = match src.places {
        Some(p) if moved != (0.0, 0.0) => {
            shifted_places = p
                .iter()
                .cloned()
                .map(|mut q| {
                    if q.source == authority::SourceKind::Osm {
                        q.lat += moved.0;
                        q.lon += moved.1;
                    }
                    q
                })
                .collect();
            shifted_places.as_slice()
        }
        Some(p) => p,
        None => {
            shifted_places = brands::pois(&osm);
            shifted_places.as_slice()
        }
    };
    if !places.is_empty() {
        brands::apply(&mut m, places, &proj);
    }
    if let Some(p) = src.parcels {
        real::apply_lots(&mut m, p, &proj);
        if let Some((_, g)) = aligned_lidar.as_ref().filter(|_| p.iter().any(|p| p.surveyed)) {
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
    let ndsm = aligned_lidar.as_ref().map(|(_, g)| models::Ndsm::from_grids(g));
    let sharp = src.fine.filter(|f| (f.size - size).abs() < 0.5);
    let (reg_photo, reg_sharp) = register_imagery(photo, sharp, &m);
    let registered = reg_sharp.as_ref().or(reg_photo.as_ref()).map(|(a, _)| a);
    let yard = registered.and_then(|a| yard::classify(&m, a, ndsm.as_ref()));
    if let Some(y) = &yard {
        m.yard_objects.retain(|o| o.kind != scene::YardKind::Driveway || o.source == authority::SourceKind::Osm);
        eprintln!("area_describer: yard model redrew {} of {} buildings", y.redraw(&mut m.buildings), m.buildings.len());
    }
    if src.parcels.is_some_and(|p| p.iter().any(|p| p.surveyed)) {
        real::split_rows(&mut m);
        real::join_home_halves(&mut m);
    }
    let (n, planes) = planes::input(&m, registered, ndsm.as_ref());
    lot_net::fill_lots(&mut m, n, &planes);
    let fine_img = registered.is_some_and(|a| a.m_per_px().max(a.m_per_px_y()) <= FINE_MPP);
    let ground = fine_img.then(|| ground::classify(n, &planes)).flatten();
    curbs::sections(&mut m, src.layers);
    let sections = match (&ground, registered) {
        (Some(g), Some(_)) => cross::measure(&m, g),
        _ => Vec::new(),
    };
    streets::from_osm_sidewalks(&mut m);
    priors::fill_streets(&mut m, &sections, lat, lon, export::in_us(lat, lon), src.climate);
    on_stage(Stage::Buildings);
    let (classes, mut crowns) = match reg_photo.as_ref().or(reg_sharp.as_ref()) {
        Some((a, shift)) => {
            let fine = reg_sharp.as_ref().map(|(s, _)| s).or_else(|| reg_photo.as_ref().map(|(p, _)| p).filter(|p| p.m_per_px().max(p.m_per_px_y()) <= 0.35));
            let (c, t) = real::apply_aerial(&mut m, a, *shift, fine, build::tile_roofs_common(lat, lon), ground.as_ref(), src.cover, yard.as_ref().filter(|y| y.is_sharp()));
            (Some(c), t)
        }
        None => (None, Vec::new()),
    };
    let country = match export::country(lat, lon) {
        Some("CH") => models::Country::Ch,
        Some("DE") => models::Country::De,
        Some("FR") => models::Country::Fr,
        Some("NL") => models::Country::Nl,
        Some("US") => models::Country::Us,
        _ if src.ch.is_some() => models::Country::Ch,
        _ if src.de.is_some() => models::Country::De,
        _ if src.fr_buildings.is_some() => models::Country::Fr,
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
    let roof_rgb = priors::sample_roof_rgb(registered, &m.buildings);
    on_stage(Stage::YardsAndGround);
    let yard = yard.or_else(|| yard::classify_coarse(&m, registered, ndsm.as_ref()));
    if let Some(c) = src.canopy {
        let mapped: Vec<Vec2> = m.observed_trees.iter().map(|t| t.position).collect();
        let doubted: Vec<Vec2> = trees_of(&m).into_iter().filter(|p| !mapped.iter().any(|q| (q.x - p.x).hypot(q.y - p.y) < 0.1) && !c.holds_tree(*p)).collect();
        if doubted.len() * 100 <= trees_of(&m).len() * 15 {
            m.props.retain(|p| p.kind != scene::PropKind::Tree || !doubted.contains(&p.pos));
        }
        if grids.is_none() {
            for p in trees_of(&m) {
                let h = c.height_at(p);
                if h >= 2.0 {
                    match crowns.iter_mut().find(|q| (q.0.x - p.x).abs() < 0.01 && (q.0.y - p.y).abs() < 0.01) {
                        Some(q) if q.2 <= 0.0 => q.2 = h,
                        None => crowns.push((p, (h * 0.32).clamp(1.8, 6.0), h)),
                        _ => {}
                    }
                }
            }
        }
    }
    let sides = sides::lot_sides(&m, grids);
    let elevation = grids.map(|g| {
        if g.raster {
            area::Elevation::Raster
        } else if g.density >= 6.0 {
            area::Elevation::DenseCloud
        } else {
            area::Elevation::Cloud
        }
    }).or_else(|| src.lidar.map(|_| area::Elevation::Raster));
    let leaves = src.cover.filter(|c| c.complete);
    let shift = m.photo.shift_m;
    let leaf = |p: Vec2| leaves.and_then(|c| c.leaf(Vec2::new(p.x - shift.0 as f32, p.y - shift.1 as f32)));
    let leaves: Vec<(Vec2, area::LeafType)> = trees_of(&m).into_iter().filter_map(|p| Some((p, leaf(p)?))).collect();
    let lidar_cloud = aligned_lidar.as_ref().map(|(c, _)| c).or(src.lidar);
    let terrain = lidar_cloud.and_then(terrain::observed);
    streams::lay(&mut m, terrain.as_ref());
    let trees_seen = lidar_cloud.is_some_and(terrain::trees_seen) || photo.or(sharp).is_some_and(|p| p.has_nir() && aerial::nodata_share(p) < 0.01);
    let objects_seen = yard.as_ref().is_some_and(yard::Yard::is_sharp);
    let mut yard = yard.map(|y| y.found(&m));
    priors::enrich_aerial_surfaces(registered, &mut m.yard_objects, yard.as_mut(), lat, lon, export::in_us(lat, lon), src.climate);
    Ok(Observed {
        scene: m,
        crowns,
        sides,
        photo: photo.or(sharp).is_some(),
        elevation,
        leaves,
        osm: details,
        yard,
        objects_seen,
        terrain,
        trees_seen,
        roof_rgb,
        demographics: src.demographics.cloned(),
        climate: src.climate.cloned(),
        ecology: src.ecology.cloned(),
        transit: src.transit.to_vec(),
        civic: src.civic.cloned(),
    })
}

fn register_imagery(
    photo: Option<&aerial::Aerial>,
    sharp: Option<&aerial::Aerial>,
    m: &Scene,
) -> (Option<(aerial::Aerial, (i64, i64))>, Option<(aerial::Aerial, (i64, i64))>) {
    let reg_photo = photo.map(|a| detect::register(a, m));
    let mut reg_sharp = sharp.map(|a| detect::register(a, m));
    if let (Some((p, _)), Some((s, _))) = (&reg_photo, &mut reg_sharp) {
        if !s.has_nir() && p.has_nir() {
            s.nir = crate::raster::resample_u8(&p.nir, p.w, p.h, 1, s.w, s.h);
        }
    }
    (reg_photo, reg_sharp)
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
    if let Some(c) = src.canopy {
        a.push_str(&format!("; {}", c.title));
    }
    if let Some(d) = src.demographics {
        a.push_str(&format!("; demographics: {}", d.source));
    }
    if let Some(c) = src.climate {
        a.push_str(&format!("; climate: {}", c.source));
    }
    if let Some(e) = src.ecology {
        a.push_str(&format!("; ecology: {}", e.source));
    }
    if let Some(c) = src.civic {
        a.push_str(&format!("; civic: {}", c.source));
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
        a.place.country = Some(c.to_string());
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
        Sources { overpass, parcels: None, aerial: None, lidar: None, fine: None, places: None, buildings: None, layers: &[], cover: None, canopy: None, fr_buildings: None, ch: None, de: None, lod2: None, british_buildings: None, demographics: None, climate: None, ecology: None, transit: &[], civic: None }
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
            assert_eq!(b.ridge_m, ridge);
            assert_eq!(b.eaves_m, eave);
            assert_eq!(b.roof.shape, shape);
            let eff_eave = b.eaves_m.or(b.modelled.eaves_m);
            let eff_ridge = b.ridge_m.or(b.modelled.ridge_m);
            let eff_shape = b.roof.shape.or(b.modelled.roof_shape);
            assert!(eff_ridge.is_some_and(|r| eff_eave.is_none_or(|e| r >= e)));
            assert!(eff_eave.is_some_and(|v| ridge.is_none_or(|r| v <= r)));
            assert!(eff_shape.is_some());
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

    #[test]
    fn overture_ml_source_never_beats_lidar_and_empty_source_is_not_register() {
        let proj = build::Projection::with_size(51.0, 0.0, 200.0);
        let ring: Vec<_> = [(90.0, 90.0), (104.0, 90.0), (104.0, 102.0), (90.0, 102.0)]
            .into_iter()
            .map(|(x, y)| proj.unproject(x, y))
            .collect();
        let fps = [overture::Footprint {
            ring,
            height_m: Some(14.0),
            roof_shape: "flat".into(),
            source: String::new(),
            ..Default::default()
        }];
        let mut points = Vec::new();
        for iy in 0..80 {
            for ix in 0..80 {
                let (x, y) = (80.0 + ix as f32 * 0.5, 80.0 + iy as f32 * 0.5);
                points.push(lidar::Point { x, y, z: 100.0, class: lidar::class::GROUND, ret: 1, nret: 1 });
                if (90.0..=104.0).contains(&x) && (90.0..=102.0).contains(&y) {
                    let h = 6.0 + (3.0 - (y - 96.0).abs() * 0.5).max(0.0);
                    points.push(lidar::Point { x, y, z: 100.0 + h, class: lidar::class::BUILDING, ret: 1, nret: 1 });
                }
            }
        }
        let cloud = lidar::Cloud { raw_points: points.len() as u64, points, size: 200.0, work_unit: String::new(), year: 2022, date: String::new(), raster: false };
        let mut src = sources(r#"{"elements":[]}"#);
        src.buildings = Some(&fps);
        src.lidar = Some(&cloud);
        let obs = observe(51.0, 0.0, 200.0, &src).unwrap();
        let b = &obs.scene.buildings[0];
        assert_eq!(b.source, authority::SourceKind::Overture);
        assert_eq!(b.roof.source, authority::SourceKind::Sensor);
        assert!(b.ridge.value.is_some_and(|r| r < 11.0), "{:?}", b.ridge.value);
        assert_ne!(b.roof.shape, scene::RoofShape::Flat);
    }

    #[test]
    fn aligned_lidar_feeds_terrain_and_roof_homes_after_registration() {
        let proj = build::Projection::with_size(51.0, 0.0, 200.0);
        let way_json = |id: i64, x0: f64, y0: f64, x1: f64, y1: f64| {
            let pts: Vec<String> = [(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]
                .into_iter()
                .map(|(x, y)| {
                    let (la, lo) = proj.unproject(x, y);
                    format!(r#"{{"lat":{la:.8},"lon":{lo:.8}}}"#)
                })
                .collect();
            format!(r#"{{"type":"way","id":{id},"tags":{{"building":"house"}},"geometry":[{}]}}"#, pts.join(","))
        };
        let osm_text = format!(r#"{{"elements":[{},{},{}]}}"#, way_json(1, 40.0, 40.0, 52.0, 50.0), way_json(2, 80.0, 40.0, 92.0, 50.0), way_json(3, 120.0, 40.0, 132.0, 50.0));
        let shift_x = 2.0f32;
        let mut points = Vec::new();
        for iy in 0..400 {
            for ix in 0..400 {
                let (x, y) = (ix as f32 * 0.5 + 0.25, iy as f32 * 0.5 + 0.25);
                let ground_z = if (x - shift_x - 150.0).abs() < 1.2 { 110.0 } else { 100.0 };
                points.push(lidar::Point { x, y, z: ground_z, class: lidar::class::GROUND, ret: 1, nret: 1 });
                let on_mapped = [40.0, 80.0, 120.0].iter().any(|&bx| (bx + shift_x..=bx + 12.0 + shift_x).contains(&x) && (40.0..=50.0).contains(&y));
                let on_unmapped = (60.0 + shift_x..=69.0 + shift_x).contains(&x) && (120.0..=128.0).contains(&y);
                if on_mapped || on_unmapped {
                    points.push(lidar::Point { x, y, z: ground_z + 6.0, class: lidar::class::BUILDING, ret: 1, nret: 1 });
                }
            }
        }
        let cloud = lidar::Cloud { raw_points: points.len() as u64, points, size: 200.0, work_unit: String::new(), year: 2022, date: String::new(), raster: false };
        let mut src = sources(&osm_text);
        src.lidar = Some(&cloud);
        let a = describe_from(51.0, 0.0, 200.0, &src).unwrap();
        let t = a.terrain.as_ref().unwrap();
        let z_aligned = t.sample(Vec2::new(150.0, 100.0)).unwrap();
        let z_unaligned = t.sample(Vec2::new(152.0, 100.0)).unwrap();
        assert!(z_aligned > z_unaligned + 5.0, "terrain not aligned: z_aligned={z_aligned}, z_unaligned={z_unaligned}");
        let added = a.all_buildings().find(|b| area::geom::centroid(&b.footprint).y > 100.0).unwrap();
        let cx = area::geom::centroid(&added.footprint).x;
        assert!((cx - 64.5).abs() < 0.8, "roof_home unaligned: cx={cx}");
    }

    #[test]
    fn osm_places_shift_with_register_alignment() {
        let proj = build::Projection::with_size(52.0, 0.0, 200.0);
        let box_ll = |x: f64, y: f64| [(0.0, 0.0), (8.0, 0.0), (8.0, 10.0), (0.0, 10.0), (0.0, 0.0)].map(|(dx, dy)| proj.unproject(x + dx, y + dy)).to_vec();
        let reference: Vec<overture::Footprint> = (0..20)
            .map(|i| overture::Footprint { ring: box_ll(10.0 + (i % 5) as f64 * 35.0, 10.0 + (i / 5) as f64 * 40.0), ..Default::default() })
            .collect();
        let shifted_ways: Vec<String> = (0..20)
            .map(|i| {
                let ring = box_ll(13.0 + (i % 5) as f64 * 35.0, 10.0 + (i / 5) as f64 * 40.0);
                let g: Vec<String> = ring.iter().map(|(la, lo)| format!(r#"{{"lat":{la:.8},"lon":{lo:.8}}}"#)).collect();
                format!(r#"{{"type":"way","id":{},"tags":{{"building":"commercial"}},"geometry":[{}]}}"#, i + 1, g.join(","))
            })
            .collect();
        let osm_text = format!(r#"{{"elements":[{}]}}"#, shifted_ways.join(","));
        let (poi_lat, poi_lon) = proj.unproject(17.0, 15.0);
        let places = [brands::Place {
            lat: poi_lat,
            lon: poi_lon,
            name: "Corner Cafe".into(),
            brand: String::new(),
            brand_wikidata: String::new(),
            category: "amenity=cafe".into(),
            opening_hours: String::new(),
            source: authority::SourceKind::Osm,
            cuisine: None,
            drive_through: false,
            outdoor_seating: false,
            takeaway: false,
            is_node: true,
        }];
        let mut src = sources(&osm_text);
        src.british_buildings = Some(&reference);
        src.places = Some(&places);
        let a = describe_from(52.0, 0.0, 200.0, &src).unwrap();
        assert_eq!(a.businesses.len(), 1);
        let ent = a.businesses[0].entrance.unwrap();
        assert!((ent.x - 14.0).abs() <= 0.6, "unshifted POI entrance: {ent:?}");
    }

    #[test]
    fn registered_nir_splicing_aligns_independently_shifted_non_square_fine_imagery() {
        let size = 100.0f64;
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        let inside = |x: f32, y: f32, b: [f32; 4]| x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3];
        let b0 = [20.0, 20.0, 36.0, 36.0];
        let b1 = [60.0, 56.0, 76.0, 72.0];
        let spot = [44.0, 76.0, 48.0, 80.0];
        let mut scene = Scene { width: size as f32, height: size as f32, ..Default::default() };
        scene.buildings.push(scene::Building::new(scene::BuildingKind::House, rect(b0[0], b0[1], b0[2], b0[3]), 6.0));
        scene.buildings.push(scene::Building::new(scene::BuildingKind::House, rect(b1[0], b1[1], b1[2], b1[3]), 6.0));

        let (pw, ph) = (100usize, 100usize);
        let (pdx, pdy) = (3i64, -2i64);
        let mut prgb = vec![0u8; pw * ph * 3];
        let mut pnir = vec![0u8; pw * ph];
        for sr in 0..ph {
            for sc in 0..pw {
                let x = ((sc as i64 - pdx) as f64 + 0.5) / pw as f64 * size;
                let y = (1.0 - ((sr as i64 - pdy) as f64 + 0.5) / ph as f64) * size;
                let (x, y) = (x as f32, y as f32);
                let i = sr * pw + sc;
                if inside(x, y, b0) || inside(x, y, b1) {
                    prgb[i * 3..i * 3 + 3].copy_from_slice(&[140, 140, 140]);
                    pnir[i] = 40;
                } else {
                    prgb[i * 3..i * 3 + 3].copy_from_slice(&[40, 140, 40]);
                    pnir[i] = if inside(x, y, spot) { 250 } else { 100 };
                }
            }
        }
        let photo = aerial::Aerial { w: pw, h: ph, size, rgb: prgb, nir: pnir, date: "2022".into(), items: "NAIP".into() };

        let (fw, fh) = (200usize, 150usize);
        let (fdx, fdy) = (-4i64, 3i64);
        let mut frgb = vec![0u8; fw * fh * 3];
        for sr in 0..fh {
            for sc in 0..fw {
                let x = ((sc as i64 - fdx) as f64 + 0.5) / fw as f64 * size;
                let y = (1.0 - ((sr as i64 - fdy) as f64 + 0.5) / fh as f64) * size;
                let (x, y) = (x as f32, y as f32);
                let i = sr * fw + sc;
                let px = if inside(x, y, b0) || inside(x, y, b1) { [140, 140, 140] } else { [40, 180, 40] };
                frgb[i * 3..i * 3 + 3].copy_from_slice(&px);
            }
        }
        let fine = aerial::Aerial { w: fw, h: fh, size, rgb: frgb, nir: vec![0; fw * fh], date: "2023".into(), items: "Fine".into() };

        let (reg_p, reg_f) = register_imagery(Some(&photo), Some(&fine), &scene);
        let (_, p_shift) = reg_p.unwrap();
        let (s, f_shift) = reg_f.unwrap();
        assert_eq!(p_shift, (pdx, pdy));
        assert_eq!(f_shift, (fdx, fdy));
        assert_eq!(s.nir.len(), fw * fh);
        let nir_at = |x: f64, y: f64| {
            let (c, r) = s.px(x, y).unwrap();
            s.nir[r * s.w + c]
        };
        assert!(nir_at(46.0, 78.0) >= 240, "aligned hotspot NIR: {}", nir_at(46.0, 78.0));
        assert!(nir_at(49.5, 80.5) <= 120, "unaligned photo-shifted NIR: {}", nir_at(49.5, 80.5));
        assert!(nir_at(42.5, 74.5) <= 120, "unaligned fine-shifted NIR: {}", nir_at(42.5, 74.5));
        let (c0, r0) = s.px(28.0, 28.0).unwrap();
        let (c1, r1) = s.px(68.0, 64.0).unwrap();
        assert_eq!(s.rgb_at(c0, r0), [140, 140, 140]);
        assert_eq!(s.rgb_at(c1, r1), [140, 140, 140]);
    }

    #[test]
    fn non_square_aerial_maps_y_and_area_across_photo_planes_detect_and_detect_fine() {
        let size = 100.0f64;
        let (w, h) = (400usize, 200usize);
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)];
        let inside = |x: f32, y: f32, b: [f32; 4]| x >= b[0] && x <= b[2] && y >= b[1] && y <= b[3];
        let marker = [10.0, 16.0, 14.0, 20.0];
        let pool = [20.0, 12.0, 28.0, 18.0];
        let bed = [45.0, 15.0, 49.0, 16.5];
        let house = [60.0, 12.0, 76.0, 24.0];
        let tree_c = Vec2::new(24.0, 50.0);
        let mut scene = Scene { width: size as f32, height: size as f32, ..Default::default() };
        scene.lots.push(scene::Lot { outline: rect(0.0, 0.0, 100.0, 100.0), year_built: 0, storeys: 2.0, surveyed: true, residential: true });
        scene.buildings.push(scene::Building::new(scene::BuildingKind::House, rect(house[0], house[1], house[2], house[3]), 6.0));
        let mut rgb = vec![0u8; w * h * 3];
        let mut nir = vec![0u8; w * h];
        for r in 0..h {
            for c in 0..w {
                let x = ((c as f64 + 0.5) / w as f64 * size) as f32;
                let y = ((1.0 - (r as f64 + 0.5) / h as f64) * size) as f32;
                let i = r * w + c;
                let (px, n) = if inside(x, y, house) {
                    ([210, 110, 75], 40)
                } else if inside(x, y, pool) {
                    ([40, 170, 220], 10)
                } else if inside(x, y, bed) {
                    ([65, 50, 40], 50)
                } else if inside(x, y, marker) {
                    ([240, 30, 30], 240)
                } else if (x - tree_c.x).hypot(y - tree_c.y) <= 3.0 {
                    ([30, 80, 30], 175)
                } else {
                    ([70, 145, 70], 170)
                };
                rgb[i * 3..i * 3 + 3].copy_from_slice(&px);
                nir[i] = n;
            }
        }
        let img = aerial::Aerial { w, h, size, rgb, nir, date: "2024".into(), items: "Fine".into() };
        assert!((img.m_per_px() - 0.25).abs() < 1e-9);
        assert!((img.m_per_px_y() - 0.50).abs() < 1e-9);

        let n = 200usize;
        let k = n * n;
        let p = planes::photo_planes(n, 0.5, &img);
        assert!(p[164 * n + 24] >= 220);
        assert!(p[3 * k + 164 * n + 24] >= 220);
        assert!(p[100 * n + 24] <= 90);

        let d = detect::detect(&img, (2, -3), &scene, None, None);
        assert!((d.classes.shift_m.0 - (-0.5)).abs() < 1e-9);
        assert!((d.classes.shift_m.1 - (-1.5)).abs() < 1e-9);
        let (roof_rgb, _) = d.roof_rgb[0].expect("roof colour sampled on non-square raster");
        assert!(detect::terracotta(roof_rgb), "unexpected roof rgb {roof_rgb:?}");
        let detected_pool = d.objects.iter().find(|o| o.kind == scene::YardKind::Pool).expect("pool detected");
        let pc = area::geom::centroid(&detected_pool.outline);
        let pa = area::geom::signed_area(&detected_pool.outline).abs();
        assert!((pc.x - 24.0).abs() < 1.0 && (pc.y - 15.0).abs() < 1.0, "pool centroid {pc:?}");
        assert!((pa - 48.0).abs() < 10.0, "pool area {pa}");
        let (tp, tr) = d.trees.iter().copied().find(|(p, _)| (p.x - tree_c.x).hypot(p.y - tree_c.y) < 0.8).expect("tree top detected");
        assert!((tp.x - tree_c.x).hypot(tp.y - tree_c.y) < 0.8, "tree pos {tp:?}");
        assert!((tr - 3.6).abs() < 0.5, "non-square tree crown radius {tr}");

        let fine_objs = detect_fine::detect(&img, &scene);
        let detected_bed = fine_objs.iter().find(|o| o.kind == scene::YardKind::RaisedBed).expect("raised bed detected");
        let bc = area::geom::centroid(&detected_bed.outline);
        let ba = area::geom::signed_area(&detected_bed.outline).abs();
        assert!((bc.x - 47.0).abs() < 0.6 && (bc.y - 15.75).abs() < 0.6, "bed centroid {bc:?}");
        assert!((ba - 6.0).abs() < 1.5, "bed area {ba}");
    }

    #[test]
    fn describe_with_validates_place_before_fetching() {
        let http = net::HttpClient::new(net::NetPolicy::default());
        let mut events = Vec::new();
        let err = describe_with(&http, 95.0, 0.0, 400.0, &mut |ev| events.push(format!("{ev:?}"))).unwrap_err();
        assert!(matches!(err, Error::BadPlace(_)));
        assert!(events.is_empty());
        let err = describe_with(&http, 42.0, -71.0, 10.0, &mut |ev| events.push(format!("{ev:?}"))).unwrap_err();
        assert!(matches!(err, Error::BadPlace(_)));
        assert!(events.is_empty());
    }

    #[test]
    fn bare_earth_dem_sets_raster_terrain_without_deleting_buildings() {
        let proj = build::Projection::with_size(-43.5, 172.6, 200.0);
        let ring = [(30.0, 30.0), (42.0, 30.0), (42.0, 40.0), (30.0, 40.0), (30.0, 30.0)]
            .map(|(x, y)| {
                let (la, lo) = proj.unproject(x, y);
                format!(r#"{{"lat":{la:.8},"lon":{lo:.8}}}"#)
            })
            .join(",");
        let osm_text = format!(r#"{{"elements":[{{"type":"way","id":1,"tags":{{"building":"house"}},"geometry":[{ring}]}}]}}"#);
        let mut points = Vec::new();
        for iy in 0..=40 {
            for ix in 0..=40 {
                let (x, y) = (ix as f32 * 5.0, iy as f32 * 5.0);
                points.push(lidar::Point { x, y, z: 50.0 + x * 0.05, class: lidar::class::GROUND, ret: 1, nret: 1 });
            }
        }
        let cloud = lidar::Cloud { raw_points: points.len() as u64, points, size: 200.0, work_unit: "AWS_Terrarium_DEM".into(), year: 0, date: String::new(), raster: true };
        assert!(!cloud.has_surface());
        let mut src = sources(&osm_text);
        src.lidar = Some(&cloud);
        let a = describe_from(-43.5, 172.6, 200.0, &src).unwrap();
        assert_eq!(a.known.elevation, Some(area::Elevation::Raster));
        assert_eq!(a.all_buildings().count(), 1);
        let t = a.terrain.as_ref().unwrap();
        let z0 = t.sample(Vec2::new(10.0, 100.0)).unwrap();
        let z1 = t.sample(Vec2::new(190.0, 100.0)).unwrap();
        assert!(z1 > z0 + 7.0, "expected sloped bare-earth DEM terrain: z0={z0}, z1={z1}");
    }
}
