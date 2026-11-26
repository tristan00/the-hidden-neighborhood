//! Fetch every source that covers a map square, each on its own: a source that does not cover the place, or fails,
//! only leaves its part to generation. Nothing depends on anything else being there (in particular the photo and the
//! elevation data do not need lot lines). [`gather`] returns the data plus one [`Note`] per source saying what it
//! gave or why it gave nothing; `area_describer sources LAT LON` prints them.

use crate::{aerial, atp, brands, build, fetch, lidar, ortho, overture, parcels, Error, Sources};
use std::path::Path;

/// What a source is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Buildings, streets, water, mapped fences and trees (OSM).
    Map,
    /// Lot lines (cadastre, tax parcels).
    Lots,
    /// An aerial photo of the square.
    Imagery,
    /// Heights: a LiDAR point cloud or a surface + terrain model.
    Elevation,
    /// Shops, food and brands.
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

/// One source's outcome for a square.
#[derive(Clone, Debug)]
pub struct Note {
    pub kind: Kind,
    pub source: String,
    /// It gave data.
    pub ok: bool,
    /// What it gave (counts, resolution, date) or why it gave nothing.
    pub detail: String,
}

/// Everything fetched for a square.
pub struct Gathered {
    pub lat: f64,
    pub lon: f64,
    pub size: f64,
    pub overpass: String,
    pub parcels: Option<Vec<parcels::Parcel>>,
    pub aerial: Option<aerial::Aerial>,
    pub fine: Option<aerial::Aerial>,
    pub lidar: Option<lidar::Cloud>,
    pub places: Option<Vec<brands::Place>>,
    pub buildings: Option<Vec<overture::Footprint>>,
    pub street_points: Option<Vec<(crate::scene::PropKind, crate::osm::LatLon)>>,
    pub fr_buildings: Option<Vec<crate::fr_buildings::FrBuilding>>,
    /// Switzerland's cadastral survey and building register ([`crate::swiss`]).
    pub ch: Option<crate::swiss::Registers>,
    /// Germany's cadastre ([`crate::de`]).
    pub de: Option<crate::de::Registers>,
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
            street_points: self.street_points.as_deref(),
            fr_buildings: self.fr_buildings.as_deref(),
            ch: self.ch.as_ref(),
            de: self.de.as_ref(),
        }
    }

    /// The best outcome per kind: `(kind, ok, "source: detail")`.
    pub fn coverage(&self) -> Vec<(Kind, bool, String)> {
        [Kind::Map, Kind::Lots, Kind::Imagery, Kind::Elevation, Kind::Places]
            .into_iter()
            .map(|k| {
                let mine: Vec<&Note> = self.notes.iter().filter(|n| n.kind == k).collect();
                match mine.iter().find(|n| n.ok) {
                    Some(n) => (k, true, format!("{}: {}", n.source, n.detail)),
                    None => (k, false, mine.iter().map(|n| format!("{}: {}", n.source, n.detail)).collect::<Vec<_>>().join("; ")),
                }
            })
            .collect()
    }

    fn note(&mut self, kind: Kind, source: &str, r: Result<String, String>) {
        let (ok, detail) = match r {
            Ok(d) => (true, d),
            Err(e) => (false, e),
        };
        if !ok {
            eprintln!("area_describer: {} from {source}: none ({detail})", kind.name());
        }
        self.notes.push(Note { kind, source: source.to_string(), ok, detail });
    }
}

/// Fetch (or read from `cache_dir`) every source for the square of `size` metres centred on (lat, lon). Only OSM is
/// required; every other source is tried wherever its coverage could include the place.
pub fn gather(lat: f64, lon: f64, size: f64, cache_dir: &Path) -> Result<Gathered, Error> {
    gather_with(lat, lon, size, cache_dir, true)
}

/// As [`gather`]; `point_clouds` false skips the USGS 3DEP point cloud (minutes per square: a survey of many places
/// takes its heights and roofs from building datasets instead). Raster surface models elsewhere are still read.
pub fn gather_with(lat: f64, lon: f64, size: f64, cache_dir: &Path, point_clouds: bool) -> Result<Gathered, Error> {
    let overpass = fetch::fetch_cached_sized(lat, lon, size, cache_dir).map_err(Error::Fetch)?;
    let mut g = Gathered { lat, lon, size, overpass, parcels: None, aerial: None, fine: None, lidar: None, places: None, buildings: None, street_points: None, fr_buildings: None, ch: None, de: None, notes: Vec::new() };
    let osm_detail = osm_counts(&g.overpass);
    g.note(Kind::Map, "OpenStreetMap", Ok(osm_detail));
    let proj = build::Projection::with_size(lat, lon, size);
    let sq = proj.bbox();
    // Footprints OSM lacks (most of a suburb in some places): Overture's buildings, OSM conflated with ML footprints.
    match overture::fetch_buildings(sq, cache_dir) {
        Ok(v) => {
            let ml = v.iter().filter(|f| !f.source.contains("OpenStreetMap")).count();
            g.note(Kind::Map, "Overture buildings", Ok(format!("{} footprints ({} not from OSM)", v.len(), ml)));
            g.buildings = Some(v);
        }
        Err(e) => g.note(Kind::Map, "Overture buildings", Err(e)),
    }
    // US: FEMA's structure footprints, for buildings neither OSM nor Overture has (added after Overture's).
    if in_us(lat, lon) {
        match crate::us_structures::fetch_cached(sq, cache_dir) {
            Ok(v) => {
                g.note(Kind::Map, "FEMA USA Structures", Ok(format!("{} footprints", v.len())));
                g.buildings.get_or_insert_with(Vec::new).extend(v);
            }
            Err(e) => g.note(Kind::Map, "FEMA USA Structures", Err(e)),
        }
    }

    // Lot lines.
    let services = parcels::providers_for(lat, lon);
    if services.is_empty() {
        g.note(Kind::Lots, "parcel services", Err("no lot-line service covers this place".into()));
    }
    // City and county services first; the first that has parcels in the square wins.
    for p in services {
        let r = parcels::fetch_cached(p, sq, cache_dir).and_then(|t| parcels::parse(p, &t));
        match r {
            Ok(v) if !v.is_empty() => {
                let extra = [v.iter().any(|q| q.storeys.is_some()).then_some("storeys"), v.iter().any(|q| q.year_built.is_some()).then_some("year built")]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>();
                let extra = if extra.is_empty() { String::new() } else { format!(", with {}", extra.join(" and ")) };
                g.note(Kind::Lots, p.title, Ok(format!("{} parcels{extra}", v.len())));
                g.parcels = Some(v);
                break;
            }
            Ok(_) => g.note(Kind::Lots, p.title, Err("no parcels in the square".into())),
            Err(e) => g.note(Kind::Lots, p.title, Err(e)),
        }
    }

    // France's building register.
    if crate::fr_buildings::covers(lat, lon) {
        match crate::fr_buildings::fetch_cached(sq, cache_dir) {
            Ok(v) => {
                g.note(Kind::Map, "IGN BD TOPO buildings", Ok(format!("{} buildings, {} with wall material", v.len(), v.iter().filter(|b| b.wall.is_some()).count())));
                g.fr_buildings = Some(v);
            }
            Err(e) => g.note(Kind::Map, "IGN BD TOPO buildings", Err(e)),
        }
    }

    // Switzerland's cadastral survey (buildings, pools, shelters) and building register.
    if crate::swiss::covers(lat, lon) {
        match crate::swiss::fetch_registers(sq, cache_dir) {
            Ok(r) => {
                g.note(Kind::Map, "AV cadastral survey and GWR", Ok(format!("{} buildings, {} pools, {} shelters, {} register entries", r.buildings.len(), r.pools.len(), r.shelters.len(), r.gwr.len())));
                g.ch = Some(r);
            }
            Err(e) => g.note(Kind::Map, "AV cadastral survey and GWR", Err(e)),
        }
    }

    // Germany: the state's cadastre (ALKIS vereinfacht): parcels where no parcel service had them, building functions,
    // land use.
    if let Some(st) = crate::de::state_at(lat, lon) {
        match crate::de::fetch_registers(st, sq, cache_dir) {
            Ok(r) if !r.buildings.is_empty() || !r.parcels.is_empty() => {
                g.note(Kind::Map, "ALKIS vereinfacht", Ok(format!("{} parcels, {} buildings, {} land-use pieces", r.parcels.len(), r.buildings.len(), r.land_use.len())));
                if g.parcels.is_none() && !r.parcels.is_empty() {
                    g.note(Kind::Lots, "ALKIS vereinfacht", Ok(format!("{} parcels", r.parcels.len())));
                    g.parcels = Some(crate::de::parcels(&r));
                }
                g.de = Some(r);
            }
            Ok(_) => g.note(Kind::Map, "ALKIS vereinfacht", Err("no cadastre features in the square".into())),
            Err(e) => g.note(Kind::Map, "ALKIS vereinfacht", Err(e)),
        }
    }

    // Street lights and hydrants the city records.
    for l in crate::city_points::layers_for(lat, lon) {
        match crate::city_points::fetch_cached(l, sq, cache_dir) {
            Ok(v) => {
                g.note(Kind::Map, l.title, Ok(format!("{} points", v.len())));
                g.street_points.get_or_insert_with(Vec::new).extend(v.into_iter().map(|p| (l.kind, p)));
            }
            Err(e) => g.note(Kind::Map, l.title, Err(e)),
        }
    }

    // Aerial photos. NAIP and 3DEP cover the US only: elsewhere no request is made (and offline fixtures stay offline).
    let in_us = in_us(lat, lon);
    let photo = if in_us { aerial::fetch_cached(sq, size, cache_dir) } else { Err("NAIP covers the US only".into()) };
    g.note(Kind::Imagery, "NAIP", photo.as_ref().map(|a| format!("{} at {:.2} m/px{}", a.date, a.m_per_px(), if a.has_nir() { ", with near-infrared" } else { "" })).map_err(|e| e.clone()));
    g.aerial = photo.ok();
    if g.aerial.is_none() {
        // Outside NAIP: national, state or city orthophotos (`imagery.rs`).
        match crate::imagery::fetch_any(lat, lon, sq, size, cache_dir) {
            Ok((mut a, p)) => {
                if p.name.starts_with("SWISSIMAGE") {
                    match crate::swiss::photo_year(lat, lon, cache_dir) {
                        Ok(y) => a.date = y,
                        Err(e) => eprintln!("area_describer: {e}"),
                    }
                }
                if p.name.starts_with("NRW DOP") {
                    if let Some(st) = crate::de::state_at(lat, lon) {
                        match crate::de::photo_date(st, lat, lon, cache_dir) {
                            Ok(d) => a.date = d,
                            Err(e) => eprintln!("area_describer: {e}"),
                        }
                    }
                }
                g.note(Kind::Imagery, p.name, Ok(format!("{} at {:.2} m/px{}", a.date, a.m_per_px(), if a.has_nir() { ", with near-infrared" } else { "" })));
                g.aerial = Some(a);
            }
            Err(e) => g.note(Kind::Imagery, "orthophoto services", Err(e)),
        }
    }
    if ortho::covers(lat, lon) {
        let fine = ortho::fetch_cached(sq, size, cache_dir);
        g.note(Kind::Imagery, "MassGIS 15 cm", fine.as_ref().map(|a| format!("{} at {:.2} m/px", a.date, a.m_per_px())).map_err(|e| e.clone()));
        g.fine = fine.ok();
    }

    // Elevation.
    let cloud = if !point_clouds {
        Err("skipped (survey without point clouds)".into())
    } else if in_us {
        lidar::fetch_cached(sq, &proj, cache_dir)
    } else if crate::ign_lidar::covers(lat, lon) {
        crate::ign_lidar::fetch_cached(sq, &proj, cache_dir)
    } else if crate::swiss::covers(lat, lon) {
        crate::swiss::fetch_cached(sq, &proj, cache_dir)
    } else if let Some(st) = crate::de::state_at(lat, lon).filter(|s| s.lidar_tile.is_some()) {
        crate::de::fetch_cached(st, sq, &proj, cache_dir)
    } else {
        Err("no national point cloud is read here (3DEP in the US, IGN LiDAR HD in France, swissSURFACE3D in Switzerland)".into())
    };
    g.note(
        Kind::Elevation,
        if crate::ign_lidar::covers(lat, lon) {
            "IGN LiDAR HD"
        } else if crate::swiss::covers(lat, lon) {
            "swissSURFACE3D"
        } else if crate::de::state_at(lat, lon).is_some_and(|s| s.lidar_tile.is_some()) {
            "3D-Messdaten (Geobasis NRW)"
        } else {
            "USGS 3DEP LiDAR"
        },
        cloud.as_ref().map(|c| format!("{} ({}), {} points kept of {}", c.work_unit, c.year, c.points.len(), c.raw_points)).map_err(|e| e.clone()),
    );
    g.lidar = cloud.ok();
    if g.lidar.is_none() && (point_clouds || !in_us) {
        // Outside 3DEP: a national or state surface + terrain model, read as a cloud (`elevation.rs`).
        match crate::elevation::fetch_cloud(lat, lon, &proj, cache_dir) {
            Ok((c, p)) => {
                g.note(Kind::Elevation, p.name, Ok(format!("surface + terrain rasters ({} m cells, {}), {} points", p.cell_m, p.year, c.points.len())));
                g.lidar = Some(c);
            }
            Err(e) => g.note(Kind::Elevation, "surface/terrain rasters", Err(e)),
        }
    }

    // Shops and brands: OSM, then the chain databases.
    let mut places = match brands::fetch_pois_cached(sq, cache_dir).and_then(|t| brands::parse_pois(&t)) {
        Ok(p) => {
            g.note(Kind::Places, "OSM shops and amenities", Ok(format!("{} places", p.len())));
            Some(p)
        }
        Err(e) => {
            g.note(Kind::Places, "OSM shops and amenities", Err(e));
            None
        }
    };
    for (name, fetched) in [("AllThePlaces", atp::fetch_cached(sq, cache_dir)), ("Overture places", overture::fetch_cached(sq, cache_dir))] {
        match fetched {
            Ok(v) => {
                let pts: Vec<brands::Place> = v.iter().filter_map(brands::from_brand_point).collect();
                g.note(Kind::Places, name, Ok(format!("{} chain points", pts.len())));
                places.get_or_insert_with(Vec::new).extend(pts);
            }
            Err(e) => g.note(Kind::Places, name, Err(e)),
        }
    }
    g.places = places;
    Ok(g)
}

/// The contiguous US, Alaska, Hawaii and Puerto Rico (NAIP and 3DEP coverage, coarsely).
pub fn in_us(lat: f64, lon: f64) -> bool {
    let boxes = [(24.4, -125.0, 49.4, -66.9), (51.0, -170.0, 71.5, -129.9), (18.8, -160.3, 22.3, -154.7), (17.8, -67.4, 18.6, -65.2)];
    // The Canadian side of the 49th parallel east of the Great Lakes dips below 49.4: those boxes overlap Canada, and
    // a request there just comes back empty.
    boxes.iter().any(|&(s, w, n, e)| (s..=n).contains(&lat) && (w..=e).contains(&lon))
}

/// A quick count of what the OSM answer holds that the map uses.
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
