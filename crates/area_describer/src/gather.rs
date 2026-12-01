
use crate::{aerial, atp, brands, build, fetch, lidar, net, ortho, overture, parcels, Sources};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{mpsc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Map,
    Lots,
    Imagery,
    Elevation,
    Places,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Map => "map",
            Kind::Lots => "lots",
            Kind::Imagery => "imagery",
            Kind::Elevation => "elevation",
            Kind::Places => "places",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Waiting,
    Loading,
    Loaded,
    Cached,
    Unavailable,
    Skipped,
}

pub type Report<'a> = dyn FnMut(&str, Status) + 'a;

#[derive(Clone, Debug)]
pub struct Note {
    pub kind: Kind,
    pub source: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Default)]
pub struct Gathered {
    pub overpass: String,
    pub parcels: Option<Vec<parcels::Parcel>>,
    pub aerial: Option<aerial::Aerial>,
    pub fine: Option<aerial::Aerial>,
    pub lidar: Option<lidar::Cloud>,
    pub places: Option<Vec<brands::Place>>,
    pub buildings: Option<Vec<overture::Footprint>>,
    pub layers: Vec<crate::found::Found>,
    pub cover: Option<crate::cover::Cover>,
    pub canopy: Option<crate::regional::Canopy>,
    pub fr_buildings: Option<Vec<crate::fr_buildings::FrBuilding>>,
    pub ch: Option<crate::swiss::Registers>,
    pub de: Option<crate::de::Registers>,
    pub lod2: Option<Vec<crate::scene::Building>>,
    pub british_buildings: Option<Vec<overture::Footprint>>,
    pub notes: Vec<Note>,
}

impl Gathered {
    pub fn sources(&self) -> Sources<'_> {
        Sources {
            overpass: &self.overpass,
            parcels: self.parcels.as_deref(),
            aerial: self.aerial.as_ref(),
            lidar: self.lidar.as_ref(),
            fine: self.fine.as_ref(),
            places: self.places.as_deref(),
            buildings: self.buildings.as_deref(),
            layers: &self.layers,
            cover: self.cover.as_ref(),
            canopy: self.canopy.as_ref(),
            fr_buildings: self.fr_buildings.as_deref(),
            ch: self.ch.as_ref(),
            de: self.de.as_ref(),
            lod2: self.lod2.as_deref(),
            british_buildings: self.british_buildings.as_deref(),
        }
    }

    fn note(&mut self, kind: Kind, source: &str, r: Result<String, String>) {
        let (ok, detail) = match r {
            Ok(d) => (true, d),
            Err(e) => (false, e),
        };
        eprintln!("area_describer: {} {source}: {}{detail}", kind.name(), if ok { "" } else { "none, " });
        self.notes.push(Note { kind, source: source.to_string(), ok, detail });
    }
    fn merge(&mut self, other: Gathered) {
        if !other.overpass.is_empty() { self.overpass = other.overpass; }
        if other.parcels.is_some() { self.parcels = other.parcels; }
        if other.aerial.is_some() { self.aerial = other.aerial; }
        if other.fine.is_some() { self.fine = other.fine; }
        if other.lidar.is_some() { self.lidar = other.lidar; }
        if let Some(p) = other.places { self.places.get_or_insert_with(Vec::new).extend(p); }
        if let Some(b) = other.buildings { self.buildings.get_or_insert_with(Vec::new).extend(b); }
        self.layers.extend(other.layers);
        if other.cover.is_some() { self.cover = other.cover; }
        if other.canopy.is_some() { self.canopy = other.canopy; }
        if other.fr_buildings.is_some() { self.fr_buildings = other.fr_buildings; }
        if other.ch.is_some() { self.ch = other.ch; }
        if other.de.is_some() { self.de = other.de; }
        if other.lod2.is_some() { self.lod2 = other.lod2; }
        if other.british_buildings.is_some() { self.british_buildings = other.british_buildings; }
        self.notes.extend(other.notes);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Chain {
    Parcels,
    Aerial,
    Fine,
    Elevation,
}

struct Source<'a> {
    kind: Kind,
    name: &'static str,
    chain: Option<Chain>,
    run: Box<dyn FnOnce(&mut Gathered) -> Result<String, String> + Send + 'a>,
}

struct Plan<'a>(Vec<Source<'a>>);

impl<'a> Plan<'a> {
    fn add(&mut self, kind: Kind, name: &'static str, run: impl FnOnce(&mut Gathered) -> Result<String, String> + Send + 'a) {
        self.0.push(Source { kind, name, chain: None, run: Box::new(run) });
    }

    fn add_chain(&mut self, chain: Chain, kind: Kind, name: &'static str, run: impl FnOnce(&mut Gathered) -> Result<String, String> + Send + 'a) {
        self.0.push(Source { kind, name, chain: Some(chain), run: Box::new(run) });
    }
}

fn photo_detail(a: &aerial::Aerial) -> String {
    format!("{} at {:.2} m/px{}", a.date, a.m_per_px(), if a.has_nir() { ", with near-infrared" } else { "" })
}

fn plan<'a>(lat: f64, lon: f64, proj: &'a build::Projection, cache: &'a Path) -> Plan<'a> {
    let (sq, size) = (proj.bbox(), proj.size);
    let in_us = in_us(lat, lon);
    let mut plan = Plan(Vec::new());
    plan.add(Kind::Map, "OpenStreetMap", move |g| {
        let text = fetch::fetch_cached(lat, lon, size, cache)?;
        let pois = brands::pois(&crate::osm::parse(&text)?);
        g.note(Kind::Places, "OSM shops and amenities", Ok(format!("{} places", pois.len())));
        g.places = Some(pois);
        g.overpass = text;
        Ok(osm_counts(&g.overpass))
    });
    type Models = fn(&build::Projection, &Path) -> Result<Vec<crate::scene::Building>, String>;
    let models: [(&str, fn(f64, f64) -> bool, Models); 3] = [
        ("Bavaria LoD2", crate::bavaria::covers, crate::bavaria::fetch),
        ("Saxony LoD2", crate::regional::in_saxony, crate::regional::saxon_models),
        ("3DBAG LoD2", crate::bag3d::covers, crate::bag3d::fetch),
    ];
    for (name, _, fetch) in models.into_iter().filter(|m| m.1(lat, lon)) {
        plan.add(Kind::Map, name, move |g| {
            let v = g.lod2.insert(fetch(proj, cache)?);
            Ok(format!("{} building models", v.len()))
        });
    }
    if crate::os_openmap::covers(lat, lon) {
        plan.add(Kind::Map, "OS OpenMap Local", move |g| {
            let v = g.british_buildings.insert(crate::os_openmap::fetch(proj, cache)?);
            Ok(format!("{} generalised building outlines", v.len()))
        });
        plan.add(Kind::Map, "OS OpenMap Local and Open Greenspace", move |g| {
            let f = crate::os_openmap::ground(proj, cache)?;
            let counts = f.counts();
            g.layers.push(f);
            Ok(counts)
        });
    }
    plan.add(Kind::Map, "Overture buildings", move |g| {
        let v = g.buildings.insert(overture::fetch_buildings(sq, cache)?);
        let ml = v.iter().filter(|f| !f.source.contains("OpenStreetMap")).count();
        Ok(format!("{} footprints ({ml} not from OSM)", v.len()))
    });
    if in_us {
        plan.add(Kind::Map, "FEMA USA Structures", move |g| {
            let v = crate::us_structures::fetch_cached(sq, cache)?;
            let detail = format!("{} footprints", v.len());
            g.buildings.get_or_insert_with(Vec::new).extend(v);
            Ok(detail)
        });
    }
    for p in parcels::providers_for(lat, lon).into_iter().chain(crate::catalogue::covering(lat, lon).map(|r| &r.provider)) {
        plan.add_chain(Chain::Parcels, Kind::Lots, p.title, move |g| {
            let v = parcels::parse(p, &parcels::fetch_cached(p, sq, cache)?);
            if v.is_empty() {
                return Err("no parcels in the square".into());
            }
            let extra: Vec<&str> = [v.iter().any(|q| q.storeys.is_some()).then_some("storeys"), v.iter().any(|q| q.year_built.is_some()).then_some("year built")].into_iter().flatten().collect();
            let extra = if extra.is_empty() { String::new() } else { format!(", with {}", extra.join(" and ")) };
            Ok(format!("{} parcels{extra}", g.parcels.insert(v).len()))
        });
    }
    if crate::ea_lidar::covers(lat, lon) {
        plan.add_chain(Chain::Parcels, Kind::Lots, "HMLR INSPIRE freehold index", move |g| {
            let v = g.parcels.insert(crate::hmlr::fetch(proj, cache)?);
            Ok(format!("{} indicative polygons, not surveyed physical boundaries", v.len()))
        });
    }
    if crate::fr_buildings::covers(lat, lon) {
        plan.add(Kind::Map, "IGN BD TOPO buildings", move |g| {
            let v = g.fr_buildings.insert(crate::fr_buildings::fetch_cached(sq, cache)?);
            Ok(format!("{} buildings, {} with wall material", v.len(), v.iter().filter(|b| b.wall.is_some()).count()))
        });
    }
    if crate::swiss::covers(lat, lon) {
        plan.add(Kind::Map, "AV cadastral survey and GWR", move |g| {
            let r = g.ch.insert(crate::swiss::fetch_registers(sq, cache)?);
            Ok(format!("{} buildings, {} pools, {} shelters, {} register entries", r.buildings.len(), r.pools.len(), r.shelters.len(), r.gwr.len()))
        });
    }
    if let Some(st) = crate::de::state_at(lat, lon) {
        plan.add(Kind::Map, "ALKIS vereinfacht", move |g| {
            let r = crate::de::fetch_registers(st, proj, cache)?;
            if r.buildings.is_empty() && r.parcels.is_empty() {
                return Err("no cadastre features in the square".into());
            }
            let r = g.de.insert(r);
            Ok(format!("{} parcels, {} buildings, {} land-use pieces", r.parcels.len(), r.buildings.len(), r.land_use.len()))
        });
    }
    for l in crate::layers::LAYERS.iter().filter(|l| (l.covers)(lat, lon)) {
        let shared = crate::layers::LAYERS.iter().filter(|o| o.title == l.title).count() > 1;
        plan.add(Kind::Map, if shared { l.id } else { l.title }, move |g| {
            let f = crate::layers::read(l, sq, proj, cache)?;
            let counts = f.counts();
            g.layers.push(f);
            Ok(counts)
        });
    }
    for r in crate::catalogue::covering(lat, lon) {
        plan.add(Kind::Map, r.provider.id, move |g| {
            let f = crate::catalogue::read(r, sq, proj, cache)?;
            let counts = f.counts();
            g.layers.push(f);
            Ok(counts)
        });
    }
    for a in crate::catalogue::assets_covering(lat, lon) {
        plan.add(Kind::Map, a.id, move |g| {
            let f = crate::catalogue::read_asset(a, sq, proj, cache)?;
            let counts = f.counts();
            g.layers.push(f);
            Ok(counts)
        });
    }
    if let Some(tok) = crate::streetlevel::token() {
        plan.add(Kind::Map, "Mapillary street-level features", move |g| {
            let f = crate::streetlevel::fetch(sq, proj, cache, &tok)?;
            let counts = f.counts();
            g.layers.push(f);
            Ok(counts)
        });
    }
    if in_us || crate::fr_buildings::covers(lat, lon) {
        plan.add(Kind::Map, "Ground cover", move |g| Ok(g.cover.insert(crate::cover::fetch(lat, lon, proj, cache)?).title.into()));
    }
    if crate::ea_lidar::covers(lat, lon) && !crate::regional::in_wales(lat, lon) && !crate::regional::in_scotland(lat, lon) {
        plan.add(Kind::Elevation, "EA Vegetation Object Model 2022", move |g| {
            g.canopy = Some(crate::regional::canopy(proj, cache)?);
            Ok("canopy height".into())
        });
    }
    if in_us {
        plan.add_chain(Chain::Aerial, Kind::Imagery, "NAIP", move |g| Ok(photo_detail(g.aerial.insert(aerial::fetch_cached(sq, size, cache)?))));
    }
    if crate::ea_lidar::covers(lat, lon) {
        plan.add_chain(Chain::Aerial, Kind::Imagery, "Environment Agency Vertical Aerial Photography", move |g| {
            Ok(format!("{}, RGB only", photo_detail(g.aerial.insert(crate::ea_aerial::fetch_cached(sq, proj, cache)?))))
        });
    }
    for p in crate::imagery::providers_for(lat, lon) {
        plan.add_chain(Chain::Aerial, Kind::Imagery, p.name, move |g| {
            let mut a = crate::imagery::fetch(p, sq, size, cache)?;
            let dated = match crate::de::state_at(lat, lon) {
                _ if p.name.starts_with("SWISSIMAGE") => Some(crate::swiss::photo_year(lat, lon, cache)),
                Some(st) if p.name.starts_with("NRW DOP") => Some(crate::de::photo_date(st, lat, lon, cache)),
                _ => None,
            };
            match dated {
                Some(Ok(d)) => a.date = d,
                Some(Err(e)) => eprintln!("area_describer: {e}"),
                None => {}
            }
            Ok(photo_detail(g.aerial.insert(a)))
        });
    }
    if ortho::covers(lat, lon) {
        plan.add_chain(Chain::Fine, Kind::Imagery, "MassGIS 15 cm", move |g| Ok(photo_detail(g.fine.insert(ortho::fetch_cached(sq, size, cache)?))));
    }
    for p in crate::imagery::sharp_for(lat, lon) {
        plan.add_chain(Chain::Fine, Kind::Imagery, p.name, move |g| {
            let mut a = crate::imagery::fetch(p, sq, size, cache)?;
            a.items = p.attribution.into();
            Ok(photo_detail(g.fine.insert(a)))
        });
    }
    type Cloud<'a> = Box<dyn FnOnce() -> Result<lidar::Cloud, String> + Send + 'a>;
    let cloud: Option<(&str, Cloud<'a>)> = if in_us {
        Some(("USGS 3DEP LiDAR", Box::new(move || lidar::fetch_cached(sq, proj, cache))))
    } else if crate::ign_lidar::covers(lat, lon) {
        Some(("IGN LiDAR HD", Box::new(move || crate::ign_lidar::fetch_cached(sq, proj, cache))))
    } else if crate::swiss::covers(lat, lon) {
        Some(("swissSURFACE3D", Box::new(move || crate::swiss::fetch_cached(sq, proj, cache))))
    } else if let Some(st) = crate::de::state_at(lat, lon).filter(|s| s.lidar_tile.is_some()) {
        Some(("3D-Messdaten (Geobasis NRW)", Box::new(move || crate::de::fetch_cached(st, sq, proj, cache))))
    } else if crate::regional::in_scotland(lat, lon) {
        Some(("Scottish Public Sector LiDAR", Box::new(move || crate::regional::scotland(proj, cache))))
    } else if crate::bag3d::covers(lat, lon) {
        Some(("AHN5", Box::new(move || crate::regional::ahn5(proj, cache))))
    } else if crate::ea_lidar::covers(lat, lon) && !crate::regional::in_wales(lat, lon) {
        Some(("Environment Agency National LIDAR Programme", Box::new(move || crate::ea_lidar::fetch_cached(sq, proj, cache))))
    } else {
        None
    };
    if let Some((name, fetch)) = cloud {
        plan.add_chain(Chain::Elevation, Kind::Elevation, name, move |g| {
            let c = g.lidar.insert(fetch()?);
            Ok(format!("{} ({}), {} points kept of {}", c.work_unit, c.year, c.points.len(), c.raw_points))
        });
    }
    type Surface = fn(&build::Projection, &Path) -> Result<lidar::Cloud, String>;
    let surfaces: [(&str, fn(f64, f64) -> bool, Surface); 3] = [
        ("Bavaria DOM20/DGM1", crate::bavaria::covers, crate::bavaria::elevation),
        ("Saxony DOM1/DGM1", crate::regional::in_saxony, crate::regional::saxony),
        ("Welsh Government LiDAR 1 m", crate::regional::in_wales, crate::regional::wales),
    ];
    for (name, _, fetch) in surfaces.into_iter().filter(|s| s.1(lat, lon)) {
        plan.add_chain(Chain::Elevation, Kind::Elevation, name, move |g| Ok(format!("{} samples", g.lidar.insert(fetch(proj, cache)?).points.len())));
    }
    for p in crate::elevation::providers_for(lat, lon) {
        plan.add_chain(Chain::Elevation, Kind::Elevation, p.name, move |g| {
            let c = g.lidar.insert(crate::elevation::fetch_cloud(p, proj, cache)?);
            Ok(format!("surface + terrain rasters ({} m cells, {}), {} points", p.cell_m, p.year, c.points.len()))
        });
    }
    type Places = fn((f64, f64, f64, f64), &Path) -> Result<Vec<atp::BrandPoint>, String>;
    let places: [(&str, Places); 2] = [("AllThePlaces", atp::fetch_cached), ("Overture places", overture::fetch_cached)];
    for (name, fetch) in places {
        plan.add(Kind::Places, name, move |g| {
            let points: Vec<brands::Place> = fetch(sq, cache)?.iter().filter_map(brands::from_brand_point).collect();
            let detail = format!("{} chain points", points.len());
            g.places.get_or_insert_with(Vec::new).extend(points);
            Ok(detail)
        });
    }
    plan
}

pub fn step<T>(report: &mut Report, name: &str, run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    report(name, Status::Loading);
    let before = net::requests();
    let result = run();
    report(name, match &result {
        Err(_) => Status::Unavailable,
        Ok(_) if net::requests() > before => Status::Loaded,
        Ok(_) => Status::Cached,
    });
    result
}

pub fn gather(lat: f64, lon: f64, size: f64, cache_dir: &Path, report: &mut Report) -> Gathered {
    let proj = build::Projection::with_size(lat, lon, size);
    let plan = plan(lat, lon, &proj, cache_dir).0;
    for name in plan.iter().map(|s| s.name).chain(crate::ENRICHMENTS.map(|e| e.0)) {
        report(name, Status::Waiting);
    }
    let mut g = run_plan(plan, report);
    if g.parcels.is_none() {
        if let Some(r) = g.de.as_ref().filter(|r| !r.parcels.is_empty()) {
            let n = r.parcels.len();
            g.parcels = Some(crate::de::parcels(r));
            g.note(Kind::Lots, "ALKIS vereinfacht", Ok(format!("{n} parcels")));
        }
    }
    if let (Some(a), Some(f)) = (&g.aerial, &mut g.fine) {
        if !f.has_nir() && a.has_nir() {
            f.nir = crate::imagery::resample(&a.nir, a.w, a.h, 1, f.w);
        }
    }
    g
}

fn run_plan(plan: Vec<Source<'_>>, report: &mut Report) -> Gathered {
    let total = plan.len();
    let mut units: Vec<Vec<(usize, Source)>> = Vec::new();
    let mut chain_slot: [Option<usize>; 4] = [None; 4];
    for (idx, src) in plan.into_iter().enumerate() {
        match src.chain {
            None => units.push(vec![(idx, src)]),
            Some(c) => {
                let slot = c as usize;
                let u = *chain_slot[slot].get_or_insert_with(|| {
                    units.push(Vec::new());
                    units.len() - 1
                });
                units[u].push((idx, src));
            }
        }
    }
    enum Event {
        Status(&'static str, Status),
        Done(usize, Kind, &'static str, Result<String, String>, Gathered),
    }
    let workers = units.len().min(12);
    let queue = Mutex::new(VecDeque::from(units));
    let mut done: Vec<Option<(Kind, &'static str, Result<String, String>, Gathered)>> = (0..total).map(|_| None).collect();
    std::thread::scope(|s| {
        let (tx, rx) = mpsc::channel::<Event>();
        for _ in 0..workers {
            let tx = tx.clone();
            let queue = &queue;
            s.spawn(move || loop {
                let Some(unit) = queue.lock().unwrap().pop_front() else { break };
                let mut filled = false;
                for (idx, src) in unit {
                    if src.chain.is_some() && filled {
                        let _ = tx.send(Event::Status(src.name, Status::Skipped));
                        continue;
                    }
                    let _ = tx.send(Event::Status(src.name, Status::Loading));
                    let before = net::requests();
                    let mut local = Gathered::default();
                    let result = (src.run)(&mut local);
                    let status = match &result {
                        Err(_) => Status::Unavailable,
                        Ok(_) if net::requests() > before => Status::Loaded,
                        Ok(_) => Status::Cached,
                    };
                    if result.is_ok() { filled = true; }
                    let _ = tx.send(Event::Status(src.name, status));
                    let _ = tx.send(Event::Done(idx, src.kind, src.name, result, local));
                }
            });
        }
        drop(tx);
        for ev in rx {
            match ev {
                Event::Status(name, status) => report(name, status),
                Event::Done(idx, kind, name, result, local) => done[idx] = Some((kind, name, result, local)),
            }
        }
    });
    let mut g = Gathered::default();
    for (kind, name, result, local) in done.into_iter().flatten() {
        g.merge(local);
        g.note(kind, name, result);
    }
    g
}

pub fn in_us(lat: f64, lon: f64) -> bool {
    let boxes = [(24.4, -125.0, 49.4, -66.9), (51.0, -170.0, 71.5, -129.9), (18.8, -160.3, 22.3, -154.7), (17.8, -67.4, 18.6, -65.2)];
    boxes.iter().any(|&(s, w, n, e)| (s..=n).contains(&lat) && (w..=e).contains(&lon)) && !in_canada_by_us(lat, lon)
}

pub fn in_canada_by_us(lat: f64, lon: f64) -> bool {
    let between = |a: f64, b: f64| (a..b).contains(&lon);
    (between(-125.0, -95.15) && lat > 49.0)
        || (between(-95.15, -89.5) && lat > 48.0 + (-89.5 - lon) / 5.65)
        || (between(-89.5, -84.5) && lat > 48.0)
        || (between(-84.5, -82.4) && lat > 46.3)
        || (between(-82.4, -79.8) && lat > 42.3)
        || (between(-79.8, -79.05) && lat > 43.0)
        || (between(-79.05, -76.5) && lat > 43.6)
        || (between(-76.5, -74.7) && lat > 44.1 + (lon + 76.5) * 0.5)
        || (between(-74.7, -71.5) && lat > 45.01)
}

fn osm_counts(text: &str) -> String {
    let c = |needle: &str| text.matches(needle).count();
    format!(
        "{} buildings ({} with levels, {} with height), {} barriers, {} mapped trees, {} pools",
        c("\"building\":"),
        c("\"building:levels\":"),
        c("\"height\":"),
        c("\"barrier\":"),
        c("\"natural\": \"tree\"") + c("\"natural\":\"tree\""),
        c("\"swimming_pool\""),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_planned_source_has_its_own_name() {
        for p in crate::presets::PRESETS {
            let proj = build::Projection::with_size(p.lat, p.lon, 600.0);
            let mut names: Vec<&str> = plan(p.lat, p.lon, &proj, Path::new("")).0.iter().map(|s| s.name).chain(crate::ENRICHMENTS.map(|e| e.0)).collect();
            let all = names.len();
            names.sort();
            names.dedup();
            assert_eq!(names.len(), all, "{}", p.name);
        }
    }

    #[test]
    fn independent_sources_run_in_parallel_while_fallbacks_stay_ordered() {
        use std::sync::{Arc, Barrier};
        let barrier = Arc::new(Barrier::new(2));
        let b1 = barrier.clone();
        let b2 = barrier.clone();
        let mut p = Plan(Vec::new());
        p.add(Kind::Map, "first", move |_| {
            b1.wait();
            Ok("one".into())
        });
        p.add_chain(Chain::Parcels, Kind::Lots, "lot-a", move |_| {
            b2.wait();
            Ok("primary".into())
        });
        p.add_chain(Chain::Parcels, Kind::Lots, "lot-b", |_| Ok("fallback".into()));
        let mut statuses = Vec::new();
        let g = run_plan(p.0, &mut |name, status| statuses.push((name.to_string(), status)));
        let names: Vec<&str> = g.notes.iter().map(|n| n.source.as_str()).collect();
        assert_eq!(names, ["first", "lot-a"]);
        assert!(statuses.contains(&("lot-b".into(), Status::Skipped)));
    }
}
