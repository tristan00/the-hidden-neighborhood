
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
